use super::*;

mod end_labels;

fn parse(code: &str) -> Declarations {
    Declarations::parse(code, Path::new("headers.sv")).unwrap()
}

mod illegal_items;

#[test]
fn line_mappings_inside_expressions_do_not_split_the_grammar() {
    let source = r#"`default_nettype none
module M;
    int data = sum(1,
`line 90 "args.svh" 1
        next() +
`line 8 "caller.sv" 2
        3);
endmodule
`resetall"#;
    let path = Path::new("main.sv");
    for syntax in [
        parse(source),
        Declarations::parse_indexed(source, path, |_| true)
            .unwrap()
            .unwrap(),
    ] {
        let directives: Vec<_> = syntax
            .directives
            .iter()
            .map(|range| syntax.token_text(*range))
            .collect();
        assert_eq!(
            directives,
            [
                "`default_nettype none",
                "`line 90 \"args.svh\" 1",
                "`line 8 \"caller.sv\" 2",
                "`resetall"
            ]
        );
        let next = syntax
            .token_slice()
            .iter()
            .find(|t| t.text == "next")
            .unwrap();
        let (file, line, _) = syntax.sources.logical_location(next.origin.spelling);
        assert_eq!((file, line), (Path::new("args.svh"), 90));
    }
}

#[test]
fn specify_block_keeps_error_limits_with_their_own_parameters() {
    let syntax = parse(
        "module M; specify
            pulsestyle_onevent q, r;
            specparam PATHPULSE$=(2), PATHPULSE$a$q=(0,3), PATHPULSE$a$r=(1,4);
        endspecify endmodule",
    );
    let BodyItemKind::Specify(block) = &syntax.body_item(syntax.units[0].items[0]).kind else {
        panic!("expected a specify block");
    };
    let fields = &syntax
        .parameter_declaration(block.declarations[0])
        .parameters;
    let [
        PulseControl::Style {
            on_detect: false,
            outputs,
            ..
        },
        PulseControl::ErrorLimit {
            parameter: q,
            value: q_error,
        },
        PulseControl::ErrorLimit {
            parameter: r,
            value: r_error,
        },
    ] = block.pulse_controls.as_slice()
    else {
        panic!("expected a style and two independent error limits")
    };
    assert_eq!(outputs.len(), 2);
    assert_eq!(fields[1].id, *q);
    assert_eq!(fields[2].id, *r);
    assert_ne!(q_error, r_error);
}

#[test]
fn specify_block_preserves_directives_between_items() {
    let syntax = parse(
        r#"module M; specify
        `line 20 "generated.sv" 0
        specparam A = 1;
        `pragma generated
        specparam B = A;
        `line 40 "module.sv" 0
        endspecify endmodule"#,
    );
    assert_eq!(syntax.directives.len(), 3);
    let BodyItemKind::Specify(block) = &syntax.body_item(syntax.units[0].items[0]).kind else {
        panic!("expected a specify block");
    };
    assert_eq!(block.declarations.len(), 2);
}

#[test]
fn checker_scopes_capture_native_control_and_procedure_ownership_without_leaking_items() {
    let syntax = parse(
        "module M;checker C(input logic a=1);logic x;property P;a;endproperty if(a)begin:g final begin end end else always_latch begin end checker D;initial;endchecker:D endchecker:C wire w;endmodule",
    );
    let BodyItemKind::Unconverted { category, items } =
        &syntax.body_item(syntax.units[0].items[0]).kind
    else {
        panic!()
    };
    assert_eq!(category, "checker");
    assert!(
        matches!(&syntax.body_item(items[0]).kind,BodyItemKind::Unconverted{category,..} if category=="logic")
    );
    assert!(
        matches!(&syntax.body_item(items[1]).kind,BodyItemKind::Unconverted{category,..} if category=="property")
    );
    let BodyItemKind::Conditional {
        then_body,
        otherwise: Some(otherwise),
        ..
    } = syntax.body_item(items[2]).kind
    else {
        panic!()
    };
    let BodyItemKind::Block {
        items: then_items, ..
    } = &syntax.body_item(then_body).kind
    else {
        panic!()
    };
    let BodyItemKind::Procedure(id) = syntax.body_item(then_items[0]).kind else {
        panic!()
    };
    assert_eq!(syntax.procedure(id).kind, ProcedureKind::Final);
    assert!(
        syntax
            .token_text(syntax.procedure(id).tokens)
            .starts_with("final")
    );
    let BodyItemKind::Procedure(id) = syntax.body_item(otherwise).kind else {
        panic!()
    };
    assert_eq!(syntax.procedure(id).kind, ProcedureKind::AlwaysLatch);
    let BodyItemKind::Unconverted {
        category,
        items: nested,
    } = &syntax.body_item(items[3]).kind
    else {
        panic!()
    };
    assert_eq!(category, "checker");
    let BodyItemKind::Procedure(id) = syntax.body_item(nested[0]).kind else {
        panic!()
    };
    assert_eq!(syntax.procedure(id).kind, ProcedureKind::Initial);
    assert_eq!(syntax.units[0].items.len(), 2);
    assert!(syntax.data_declarations.is_empty());
    assert_eq!(syntax.net_declarations.len(), 1);
}

#[test]
fn procedural_checker_instantiations_are_distinct_from_local_declarations() {
    let source = r#"
        checker Observe(logic flag, event clk = $inferred_clock);
            assert property (@clk flag);
        endchecker
        module Top(input logic clk, en);
            typedef logic Bit;
            always @(posedge clk) begin
                Bit flags[2];
                flags[0] = en;
                if (en) begin
                    Observe ck(flags[0]);
                end
                flags[1] = flags[0];
            end
        endmodule
    "#;
    let path = Path::new("checker.sv");
    for instance in [
        "Observe ck(flags[0]);",
        "$unit::Observe ck(.flag(flags[0]), .clk(posedge clk));",
        "pkg::Observe ck[1:0](.flag(en), .*);",
    ] {
        let code = source.replace("Observe ck(flags[0]);", instance);
        Declarations::parse_syntax(&code, path).unwrap_or_else(|e| panic!("{code}: {e}"));
    }
    let error = Declarations::parse(source, path).unwrap_err();
    assert_eq!(error.kind, ParseErrorKind::UnsupportedSyntax);
    assert!(
        error
            .to_string()
            .contains("procedural checker instantiation")
    );
}

#[test]
fn malformed_procedural_checker_instances_are_rejected() {
    for statement in [
        "C ck(.a(1), 2);",
        "C ck(.a(1 + ));",
        "C ck(.*, .*);",
        "C ck[]();",
        "C ck(), other();",
        "C #(1) ck();",
        "C ck(1)",
        "fork if (x) C ck(1); join_none",
        "int ck(1);",
    ] {
        let code = format!("module Top; initial begin {statement} end endmodule");
        assert!(
            Declarations::parse_syntax(&code, Path::new("checker.sv")).is_err(),
            "{code}"
        );
    }
}

#[test]
fn malformed_checker_boundaries_and_captured_controls_are_rejected() {
    for source in [
        "module M;checker C(input logic a];endchecker endmodule",
        "module M;checker C;if()final begin end endchecker endmodule",
        "module M;checker C;if(1)begin final begin end endchecker endmodule",
        "module M;checker C;endchecker endchecker endmodule",
    ] {
        assert!(
            Declarations::parse(source, Path::new("checker-boundary.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn deep_checker_scope_and_control_arenas_parse_clone_and_drop_on_the_default_stack() {
    let source = format!(
        "module M;{}{}final begin end {}endmodule",
        "checker C;".repeat(10_000),
        "if(1)".repeat(10_000),
        "endchecker ".repeat(10_000)
    );
    let syntax = parse(&source);
    let copy = syntax.clone();
    assert_eq!(syntax.procedures.len(), 1);
    assert_eq!(syntax.units[0].items.len(), 1);
    drop(syntax);
    drop(copy);
}

#[test]
fn opaque_randsequence_owns_code_blocks_and_assignment_event_payloads() {
    let syntax = parse(
        "module M;initial randsequence(main) main:leaf({1'b0,1'b1}) {x=2;};leaf(int a):{x<=repeat(2)@(posedge clk iff a)1;};endsequence endmodule",
    );
    let root = syntax.procedures[0].body;
    let StatementKind::Unconverted {
        category, items, ..
    } = &syntax.statement(root).kind
    else {
        panic!()
    };
    assert_eq!(category, "randsequence");
    assert_eq!(items.len(), 2);
    let StatementKind::Block {
        items: statements, ..
    } = &syntax.statement(items[1]).kind
    else {
        panic!()
    };
    let StatementKind::Assignment {
        timing: Some(range),
        timing_control: Some(event),
        repeat_count: Some(count),
        nonblocking: true,
        ..
    } = syntax.statement(statements[0]).kind
    else {
        panic!()
    };
    assert!(syntax.token_text(range).starts_with("repeat(2)@"));
    assert!(matches!(&syntax.expression(count).kind, ExprKind::Literal(value) if value == "2"));
    let TimingControlKind::Event(EventControl::Items(events)) = &syntax.timing_control(event).kind
    else {
        panic!()
    };
    assert_eq!(events[0].edge, TimingEdge::Pos);
    assert!(events[0].iff.is_some());
    assert_eq!(
        syntax.statement(root).kind.children().collect::<Vec<_>>(),
        *items
    );
}

#[test]
fn randsequence_productions_are_read_with_their_code_blocks() {
    // IEEE 1800-2023 18.17, A.6.12: the productions of a randsequence, its
    // code blocks the statement's items in order.
    let syntax = parse(
        "module M;initial randsequence(top)
            top : a b := 2 {x=1;} | rand join (0.5) a b | if (c) a else b;
            a : repeat (3) b | case (s) 0, 1 : a; default : b; endcase;
            int b(int v) : {x=v;} add(v + 1);
          endsequence endmodule",
    );
    let root = syntax.procedures[0].body;
    let StatementKind::Unconverted { items, .. } = &syntax.statement(root).kind else {
        panic!()
    };
    let randsequence = syntax.randsequence(root).expect("the productions parse");
    assert_eq!(randsequence.main.as_ref().unwrap().spelling, "top");
    let names = randsequence
        .productions
        .iter()
        .map(|production| production.name.spelling.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["top", "a", "b"]);
    let top = &randsequence.productions[0].rules;
    assert_eq!(top.len(), 3);
    assert!(matches!(
        top[0].items.as_slice(),
        [RsProd::Item(_), RsProd::Item(_)]
    ));
    assert!(top[0].weight.is_some());
    assert_eq!(top[0].weight_code, Some(items[0]));
    assert!(matches!(top[1].join, Some(Some(_))));
    assert!(matches!(
        top[2].items.as_slice(),
        [RsProd::If {
            otherwise: Some(_),
            ..
        }]
    ));
    let a = &randsequence.productions[1].rules;
    assert!(matches!(a[0].items.as_slice(), [RsProd::Repeat { .. }]));
    let [RsProd::Case { items: cases, .. }] = a[1].items.as_slice() else {
        panic!()
    };
    assert_eq!(cases[0].labels.len(), 2);
    assert!(cases[1].labels.is_empty());
    let b = &randsequence.productions[2];
    assert!(matches!(
        &syntax.data_type(b.return_type.unwrap()).kind,
        DataTypeKind::Builtin(name) if name == "int"
    ));
    let [formal] = b.formals.as_deref().unwrap() else {
        panic!()
    };
    assert_eq!(formal.name.as_ref().unwrap().spelling, "v");
    assert_eq!(syntax.token_text(formal.tokens), "int v");
    let [RsProd::Code(code), RsProd::Item(call)] = b.rules[0].items.as_slice() else {
        panic!()
    };
    assert_eq!(*code, items[1]);
    assert!(matches!(
        syntax.expression(*call).kind,
        ExprKind::Call { .. }
    ));
}

#[test]
fn randsequence_weights_follow_their_grammar() {
    // IEEE 1800-2023 A.6.12: rs_weight_specification ::= integral_number |
    // ps_identifier | ( expression ).
    for weight in ["3", "8'h10", "W", "p::W", "(1 + 1)", "(W * 2)"] {
        let syntax = parse(&format!(
            "module M;initial randsequence() top : a := {weight} | b; a : {{}}; b : {{}}; endsequence endmodule"
        ));
        let root = syntax.procedures[0].body;
        let randsequence = syntax.randsequence(root).expect(weight);
        let rules = &randsequence.productions[0].rules;
        assert_eq!(rules.len(), 2, "{weight}");
        assert!(rules[0].weight.is_some(), "{weight}");
    }
    for weight in ["1 + 1", "-1", "'1", "1.5", "f(1)", "a.b", "a[0]"] {
        let source = format!(
            "module M;initial randsequence() top : a := {weight} | b; a : {{}}; b : {{}}; endsequence endmodule"
        );
        assert!(
            Declarations::parse(&source, Path::new("weight.sv")).is_err(),
            "{weight}"
        );
    }
}

#[test]
fn randsequence_productions_are_read_past_directives_and_need_an_item() {
    // A compiler directive among the productions is skipped as elsewhere
    // (22.12), not read as a production's result type; an
    // rs_production_list has at least one rs_prod (A.6.12).
    let syntax = parse(
        "module M;initial randsequence() top : a b;
            `line 7 \"other.sv\" 0
            a : {x=1;};
            `celldefine
            b : a | a;
          endsequence endmodule",
    );
    let root = syntax.procedures[0].body;
    let randsequence = syntax.randsequence(root).expect("the productions parse");
    let names = randsequence
        .productions
        .iter()
        .map(|production| {
            assert!(production.return_type.is_none());
            production.name.spelling.as_str()
        })
        .collect::<Vec<_>>();
    assert_eq!(names, ["top", "a", "b"]);
    assert_eq!(randsequence.productions[2].rules.len(), 2);
    for productions in ["main : a | ; a : {};", "main : ;", "main : | a; a : {};"] {
        let source = format!("module M;initial randsequence() {productions} endsequence endmodule");
        assert!(
            Declarations::parse(&source, Path::new("empty.sv")).is_err(),
            "{productions}"
        );
    }
}

#[test]
fn deeply_nested_opaque_code_blocks_parse_clone_and_drop_without_native_stack_recursion() {
    let source = format!(
        "module M;initial {}x=1;{}endmodule",
        "randsequence(main)main:{".repeat(10_000),
        "};endsequence ".repeat(10_000)
    );
    let syntax = parse(&source);
    let copy = syntax.clone();
    assert_eq!(syntax.procedures.len(), 1);
    drop(syntax);
    drop(copy);
}

fn default<'a>(syntax: &'a Declarations, parameter: &Parameter) -> &'a Expr {
    let ParameterKind::Value {
        default: Some(value),
        ..
    } = &parameter.kind
    else {
        panic!("expected a default value")
    };
    syntax.expression(*value)
}

fn parameter_type<'a>(syntax: &'a Declarations, parameter: &Parameter) -> &'a DataType {
    let ParameterKind::Type { default: Some(id) } = parameter.kind else {
        panic!("expected type default")
    };
    syntax.data_type(id)
}

#[test]
fn delimited_operands_keep_names_literals_and_continuations() {
    let source = r#"module M #(parameter N=1_024, A=N, B=9 'd 17, C="0", D=N[0]+1,
        E=N?A:B, F='x)(input bit [N:0] x, output bit y); assign y=x[0]; endmodule"#;
    let indexed = Declarations::parse_indexed(source, Path::new("ports.sv"), |_| true)
        .unwrap()
        .unwrap();
    for syntax in [parse(source), indexed] {
        let p = syntax.units[0].parameters.as_ref().unwrap();
        for (i, expected) in [(0, "1_024"), (2, "9'd17"), (3, "\"0\""), (6, "'x")] {
            assert!(
                matches!(&default(&syntax,&p[i]).kind,ExprKind::Literal(t) if t==expected),
                "{i}"
            );
        }
        assert!(matches!(&default(&syntax,&p[1]).kind,ExprKind::Name(n) if n.spelling=="N"));
        assert!(
            matches!(&default(&syntax,&p[4]).kind,ExprKind::Binary{operator,..} if operator=="+")
        );
    }
    for bad in ["1bad", "always", "8'h"] {
        let text = format!("module M #(parameter P={bad}); endmodule");
        assert!(
            Declarations::parse(&text, Path::new("bad.sv")).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn expression_precedence_and_associativity_are_structural() {
    let syntax = parse("module M #(parameter A=-2**3**2, B=1+2*3<<4, C=a?b:c?d:e); endmodule");
    let parameters = syntax.units[0].parameters.as_ref().unwrap();
    let ExprKind::Binary {
        left,
        operator,
        right,
    } = &default(&syntax, &parameters[0]).kind
    else {
        panic!()
    };
    assert_eq!(operator, "**");
    assert!(matches!(syntax.expression(*right).kind,ExprKind::Literal(ref value) if value=="2"));
    let ExprKind::Binary { left, operator, .. } = &syntax.expression(*left).kind else {
        panic!()
    };
    assert_eq!(operator, "**");
    assert!(
        matches!(syntax.expression(*left).kind,ExprKind::Unary {ref operator,..} if operator=="-")
    );
    let ExprKind::Binary { left, operator, .. } = &default(&syntax, &parameters[1]).kind else {
        panic!()
    };
    assert_eq!(operator, "<<");
    assert!(
        matches!(syntax.expression(*left).kind,ExprKind::Binary {ref operator,..} if operator=="+")
    );
    assert!(
        matches!(&default(&syntax, &parameters[2]).kind,ExprKind::Conditional {else_expression,..} if matches!(syntax.expression(*else_expression).kind,ExprKind::Conditional {..}))
    );
}

#[test]
fn types_dimensions_and_local_parameter_inheritance_are_owned() {
    let syntax = parse(
        "module M #(parameter type T=logic[7:0], localparam type L=T, type K=int, parameter T A[2]='{1,2})(input T [1:0] x, y, Bus.master bus, interface.slave generic); endmodule",
    );
    let unit = &syntax.units[0];
    assert_eq!(
        unit.overridable_parameters()
            .map(|p| p.name.value())
            .collect::<Vec<_>>(),
        ["T", "A"]
    );
    let parameters = unit.parameters.as_ref().unwrap();
    assert!(parameters[1].local && parameters[2].local);
    assert!(
        parameter_type(&syntax, &parameters[0])
            .packed_dimensions
            .len()
            == 1
    );
    assert_eq!(
        syntax
            .data_type(unit.ports[0].data_type.unwrap())
            .packed_dimensions
            .len(),
        1
    );
    assert_eq!(unit.ports[1].data_type, unit.ports[0].data_type);
    assert_eq!(
        unit.interface_references(&syntax)
            .map(Name::value)
            .collect::<Vec<_>>(),
        ["Bus"]
    );
    assert!(
        matches!(&syntax.data_type(unit.ports[3].data_type.unwrap()).kind,DataTypeKind::Interface{name:None,modport:Some(name)} if name.value()=="slave")
    );
}

#[test]
fn casts_patterns_structs_enums_and_real_literals_keep_nodes() {
    let syntax = parse(
        "module M #(parameter type T=struct packed {logic [3:0] a; int b;}, type E=enum logic[1:0]{ZERO,ONE=1}, parameter real R=1.25e-3, parameter int P[2]='{default:int'(f(1,2))}, Q[2]='{2{3}}); endmodule",
    );
    let parameters = syntax.units[0].parameters.as_ref().unwrap();
    assert!(
        matches!(&parameter_type(&syntax,&parameters[0]).kind,DataTypeKind::Struct{fields,..} if fields.len()==2)
    );
    assert!(
        matches!(&parameter_type(&syntax,&parameters[1]).kind,DataTypeKind::Enum{items,..} if items.len()==2)
    );
    assert!(
        matches!(&default(&syntax, &parameters[2]).kind,ExprKind::Literal(value) if value=="1.25e-3")
    );
    assert!(
        matches!(&default(&syntax, &parameters[3]).kind,ExprKind::Pattern{items,..} if items[0].key.is_some() && matches!(syntax.expression(items[0].value).kind,ExprKind::Cast{..}))
    );
    assert!(
        matches!(&default(&syntax, &parameters[4]).kind,ExprKind::Pattern{items,..} if matches!(syntax.expression(items[0].value).kind,ExprKind::Replication{..}))
    );
}

#[test]
fn direct_body_parameters_exclude_nested_scopes_and_header_localizes_them() {
    let syntax = parse(
        "module M; parameter A=1; function int f(); parameter HIDDEN=2; endfunction generate if(1) begin parameter G=3; end endgenerate if(1) parameter C=4; parameter B=5; module N; parameter X=6; endmodule endmodule module E #(); parameter L=7; endmodule",
    );
    assert_eq!(
        syntax.units[0]
            .overridable_parameters()
            .map(|p| p.name.value())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
    assert_eq!(
        syntax
            .unit(syntax.units[0].children[0])
            .overridable_parameters()
            .map(|p| p.name.value())
            .collect::<Vec<_>>(),
        ["X"]
    );
    assert_eq!(syntax.units[1].overridable_parameters().count(), 0);
    assert!(syntax.units[1].body_parameters[0].local);
}

#[test]
fn macro_headers_retain_original_spelling_and_expansion_chain() {
    let syntax =
        parse("`define PORT(W) input logic [W-1:0] payload\nmodule M(`PORT(8)); endmodule");
    let PortKind::Named(name) = &syntax.units[0].ports[0].kind else {
        panic!()
    };
    assert_eq!(name.value(), "payload");
    assert!(name.origin.expansion.is_some());
    let range = syntax.units[0].ports[0].tokens.range();
    assert!(syntax.tokens[range].iter().any(|token| token.text == "8"));
}

#[test]
fn nonansi_external_and_wildcard_units_are_explicit() {
    let syntax = parse(
        "extern module E(input int x); module N(a,.b({x,y})); output a; inout x, y; endmodule : N module W(.*); endmodule interface Bus; endinterface",
    );
    assert!(syntax.units[0].external);
    assert_eq!(syntax.units[1].port_style, PortStyle::NonAnsi);
    assert_eq!(syntax.units[1].end_label.as_ref().unwrap().value(), "N");
    assert_eq!(syntax.units[2].port_style, PortStyle::Wildcard);
    assert_eq!(syntax.units[3].kind, UnitKind::Interface);
}

#[test]
fn malformed_headers_fail_without_accepting_a_partial_header() {
    for code in [
        "module M #(parameter A=); endmodule",
        "module M(input logic [3:0 x); endmodule",
        "module M(input int x) endmodule",
        "module M;",
    ] {
        assert!(
            Declarations::parse(code, Path::new("bad.sv")).is_err(),
            "{code}"
        );
    }
    assert!(parse("").units.is_empty());
}

#[test]
fn compiler_directives_and_numeric_forms_preserve_header_boundaries() {
    let syntax = parse(
        "`timescale 1ns / 1ps module M #(parameter A=8 /*gap*/ 'h FF, B=2.5ns, parameter type V=virtual interface Bus.master)(input int x); endmodule",
    );
    let parameters = syntax.units[0].parameters.as_ref().unwrap();
    assert!(
        matches!(&default(&syntax, &parameters[0]).kind,ExprKind::Literal(value) if value=="8'hFF")
    );
    assert!(
        matches!(&default(&syntax, &parameters[1]).kind,ExprKind::Literal(value) if value=="2.5ns")
    );
    assert!(matches!(
        parameter_type(&syntax, &parameters[2]).kind,
        DataTypeKind::VirtualInterface { .. }
    ));
}

#[test]
fn expression_steps_have_bounded_inline_storage() {
    // The expression worklist accepts one million continuations. A deep
    // expression should not reserve a field or enum item per operator.
    let bytes = std::mem::size_of::<expressions::Job>();
    assert!(
        bytes <= 12 * std::mem::size_of::<usize>(),
        "expression step occupies {bytes} bytes"
    );
}

#[test]
fn deep_and_long_expressions_parse_clone_and_drop_on_the_default_stack() {
    let depth = 10_000;
    for expression in [
        format!("{}1{}", "(".repeat(depth), ")".repeat(depth)),
        format!("{}1", "!".repeat(depth)),
        vec!["1"; depth].join("->"),
        format!("{}1", "1?1:".repeat(depth)),
        vec!["1"; depth * 2].join("+"),
        format!("{}1{}", "f(".repeat(depth), ")".repeat(depth)),
        format!("{}1{}", "int'(".repeat(depth), ")".repeat(depth)),
        format!("{}1{}", "'{".repeat(depth), "}".repeat(depth)),
    ] {
        let syntax = parse(&format!("module M #(parameter A={expression}); endmodule"));
        assert!(syntax.expressions.len() >= depth);
        let copy = syntax.clone();
        assert_eq!(copy.expressions.len(), syntax.expressions.len());
        // Both the arena and its clone are dropped on this ordinary test thread.
    }
    let invalid = format!(
        "module M #(parameter A={}1{}); endmodule",
        "(".repeat(depth),
        ")".repeat(depth - 1)
    );
    assert!(Declarations::parse(&invalid, Path::new("deep-invalid.sv")).is_err());
}

// Arenas grow with the source: a compilation unit of a large design holds
// millions of expression nodes, and ids past any fixed count stay valid.
#[test]
fn expression_arena_grows_with_the_source() {
    let terms = 600_000;
    let syntax = parse(&format!(
        "module M; int x; initial x = {}; initial x = 42; endmodule",
        vec!["1"; terms].join("+")
    ));
    assert!(syntax.expressions.len() > 1_000_000);
    let last = ExprId(syntax.expressions.len() - 1);
    let range = syntax.expression(last).tokens;
    assert!(range.start < range.end);
}

#[test]
fn mintypmax_preserves_all_three_operands() {
    let syntax = parse("module M #(parameter A=1:2:3, B=(4:5:6)); endmodule");
    let parameters = syntax.units[0].parameters.as_ref().unwrap();
    assert!(matches!(
        default(&syntax, &parameters[0]).kind,
        ExprKind::MinTypMax { .. }
    ));
    let ExprKind::Group(inner) = default(&syntax, &parameters[1]).kind else {
        panic!()
    };
    assert!(matches!(
        syntax.expression(inner).kind,
        ExprKind::MinTypMax { .. }
    ));
}

#[test]
fn deeply_nested_types_and_units_use_flat_arenas() {
    let depth = 2_000;
    let syntax = parse(&format!(
        "module M #(parameter type T={}logic{}); endmodule",
        "struct packed {".repeat(depth),
        " value;}".repeat(depth)
    ));
    assert!(syntax.types.len() > depth);
    drop(syntax.clone());
    let boundary = parse(&format!(
        "module M #(parameter type T={}int{}); endmodule",
        "type(logic[$bits(".repeat(depth),
        "):0])".repeat(depth)
    ));
    assert!(boundary.types.len() > depth);
    let syntax = parse(&format!(
        "{}{}",
        (0..depth)
            .map(|i| format!("module M{i};"))
            .collect::<String>(),
        "endmodule ".repeat(depth)
    ));
    assert_eq!(syntax.all_units().count(), depth);
    drop(syntax.clone());
}

#[test]
fn const_ref_inheritance_and_body_scope_boundaries_are_explicit() {
    let syntax = parse(
        "module M(const ref int a,b); typedef interface class Forward; interface class C; parameter HIDDEN=1; endclass default clocking cb; parameter LOCAL=2; endmodule",
    );
    assert!(
        syntax.units[0]
            .ports
            .iter()
            .all(|port| port.constant && port.direction == Some(Direction::Ref))
    );
    assert_eq!(
        syntax.units[0]
            .body_parameters
            .iter()
            .map(|parameter| parameter.name.value())
            .collect::<Vec<_>>(),
        ["LOCAL"]
    );
}

#[test]
fn dpi_body_prototypes_keep_native_types_defaults_and_macro_origins() {
    let syntax = parse(
        "`define ARG input int unsigned value\nimport \"DPI-C\" function void unit_call(); package P; import \"DPI-C\" pure c_add = function shortint signed add(`ARG, input logic flag); endpackage module M; if(1) begin:g import \"DPI-C\" context task t(output byte q[] = '{1}); end export \"DPI-C\" c_export = function local_f; endmodule",
    );
    assert_eq!(syntax.dpi_declarations.len(), 4);
    let add = &syntax.dpi_declarations[1];
    assert_eq!(add.property, Some(DpiProperty::Pure));
    assert_eq!(add.c_name.as_ref().unwrap().value(), "c_add");
    assert_eq!(syntax.data_type(add.ports[0].data_type).signed, Some(false));
    assert!(
        add.ports[0]
            .name
            .as_ref()
            .unwrap()
            .origin
            .expansion
            .is_some()
    );
    assert_eq!(syntax.units[0].dpi_declarations.len(), 1);
    let task = &syntax.dpi_declarations[2];
    assert_eq!(task.kind, DpiKind::Task);
    assert_eq!(task.ports[0].dimensions.len(), 1);
    assert!(task.ports[0].default.is_some());
    assert!(!syntax.dpi_declarations[3].import);
}

#[test]
fn streaming_with_attaches_to_the_whole_stream_expression() {
    let syntax = parse("module M #(parameter P={<<{a+b with[3:0],c}}); endmodule");
    let parameters = syntax.units[0].parameters.as_ref().unwrap();
    let ExprKind::Streaming { expressions, .. } = &default(&syntax, &parameters[0]).kind else {
        panic!()
    };
    assert_eq!(expressions.len(), 2);
    let ExprKind::StreamSelect {
        expression,
        dimension,
    } = &syntax.expression(expressions[0]).kind
    else {
        panic!()
    };
    assert!(matches!(
        syntax.expression(*expression).kind,
        ExprKind::Binary { .. }
    ));
    assert!(matches!(dimension.kind, DimensionKind::Range { .. }));
}

#[test]
fn dpi_linkage_and_prototype_grammar_rejects_invalid_forms_in_every_scope() {
    for declaration in [
        r#"import "foreign" function int f();"#,
        r#"export "foreign" function f;"#,
        r#"export "DPI-C" pure function f;"#,
        r#"export "DPI-C" context task t;"#,
        r#"import "DPI-C" pure task t();"#,
        r#"export "DPI-C" function f();"#,
        r#"export "DPI-C" task t(input int x);"#,
        r#"import "DPI-C" c$name = function int f();"#,
        r#"import "DPI-C" \c-name = function int f();"#,
        r#"import "DPI-C" function int f(input int = 1);"#,
        r#"import "DPI-C" function int f(input int []);"#,
        r#"import "DPI-C" function int [3:0] f();"#,
        r#"import "DPI-C" function int f(input int [3:0] x);"#,
        r#"import "DPI-C" function int f(input void x);"#,
        r#"import "DPI-C" function real signed f();"#,
    ] {
        for source in [
            declaration.to_owned(),
            format!("module M; {declaration} endmodule"),
            format!("package P; {declaration} endpackage"),
            format!("module M; if(1) begin:g {declaration} end endmodule"),
        ] {
            let error =
                Declarations::parse(&source, Path::new("invalid-dpi.sv")).expect_err(&source);
            assert_eq!(error.kind, ParseErrorKind::MalformedHeader, "{source}");
        }
    }
}

#[test]
fn dpi_valid_but_semantically_unsupported_forms_remain_native_syntax() {
    for declaration in [
        r#"import "DPI" function int f;"#,
        r#"import "DPI-C" context function int f();"#,
        r#"import "DPI-C" \begin = function int f();"#,
        r#"import "DPI-C" context task t(input int x);"#,
        r#"export "DPI-C" c_name = function \local.name ;"#,
        r#"export "DPI-C" task t;"#,
        r#"import "DPI-C" function int f(input int, input named_type);"#,
        r#"import "DPI-C" function int f(const ref int x, output byte q[] = '{1});"#,
        r#"import "DPI-C" function int f(input logic [3:0]);"#,
        // implicit_data_type and the optional identifier can both be empty.
        r#"import "DPI-C" function int f(,);"#,
    ] {
        let syntax = parse(declaration);
        assert_eq!(syntax.dpi_declarations.len(), 1, "{declaration}");
    }
}

#[test]
fn dpi_prototype_bounds_keep_the_explicit_stack_contract() {
    let bound = format!("{}7{}", "(".repeat(10_000), ")".repeat(10_000));
    let syntax = parse(&format!(
        "module M; import \"DPI-C\" function int f(input logic[{bound}:0] value); endmodule"
    ));
    let port = &syntax.dpi_declarations[0].ports[0];
    assert_eq!(syntax.data_type(port.data_type).packed_dimensions.len(), 1);
    drop(syntax.clone());
}

#[test]
fn package_bindings_preserve_header_body_scope_and_macro_origins() {
    let syntax = parse(concat!(
        "`define USE(p) import p::T, p::*;\n",
        "import Root::item; package P; export *::*; endpackage ",
        "module M `USE(P) (); if(1) begin : g import P::T; end ",
        "import \"DPI-C\" function int f(); endmodule ",
        "package Q; export P::T, P::*; endpackage"
    ));
    assert_eq!(syntax.package_bindings.len(), 5);
    let module = &syntax.units[1];
    assert_eq!(module.imports.len(), 1);
    assert_eq!(module.package_bindings.len(), 2);
    let header = syntax.package_binding(module.package_bindings[0]);
    assert_eq!(header.kind, PackageBindingKind::Import);
    let PackageBindingItemKind::Named { package, name } = &header.items[0].kind else {
        panic!()
    };
    assert_eq!(package.spelling, "P");
    assert_eq!(name.spelling, "T");
    assert!(name.origin.expansion.is_some());
    assert!(matches!(
        header.items[1].kind,
        PackageBindingItemKind::Wildcard(_)
    ));
    assert!(matches!(
        syntax.package_bindings[1].items[0].kind,
        PackageBindingItemKind::All
    ));
    assert_eq!(syntax.dpi_declarations.len(), 1);

    let syntax = parse(r"package Q; import \p.q ::\t.x ; export \p.q ::*; endpackage");
    let PackageBindingItemKind::Named { package, name } = &syntax.package_bindings[0].items[0].kind
    else {
        panic!()
    };
    assert_eq!(package.spelling, r"\p.q");
    assert_eq!(name.spelling, r"\t.x");
}

#[test]
fn malformed_package_bindings_never_accept_a_partial_declaration() {
    for declaration in [
        "import p;",
        "import p::;",
        "import p::x,;",
        "import *::*;",
        "export *::* , p::x;",
        "export p::x, *::*;",
        "export *::x;",
        "import p::x endmodule",
        "export p::* unexpected;",
    ] {
        assert!(
            Declarations::parse(
                &format!("module M; {declaration} endmodule"),
                Path::new("invalid.sv")
            )
            .is_err(),
            "{declaration}"
        );
    }
}

#[test]
fn long_package_item_lists_clone_and_drop_without_recursive_ownership() {
    let items = (0..20_000)
        .map(|i| format!("p::item{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let syntax = parse(&format!("module M; import {items}; endmodule"));
    assert_eq!(syntax.package_bindings[0].items.len(), 20_000);
    drop(syntax.clone());
}

#[test]
fn modport_subroutine_imports_and_exports_are_not_package_bindings() {
    let syntax = parse("interface I; import p::T; modport m(import set, export get); endinterface");
    assert_eq!(syntax.package_bindings.len(), 1);
}

#[test]
fn atomic_body_declarations_finish_conditional_and_prototype_state() {
    for declaration in ["import p::*;", "import \"DPI-C\" function int f();"] {
        let syntax = parse(&format!(
            "module M; if(1) {declaration} parameter int N=1; \
             function int local_function(); localparam HIDDEN=2; endfunction endmodule"
        ));
        let names = syntax.units[0]
            .overridable_parameters()
            .map(|parameter| parameter.name.spelling.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["N"], "{declaration}");
    }
}

#[test]
fn typedef_nodes_preserve_forward_interface_and_aggregate_structure() {
    let syntax = parse(concat!(
        "typedef class C; typedef interface class I; typedef enum E; typedef F; ",
        "module M; typedef bus[2].word View; ",
        "typedef struct { rand bit a,b; randc byte c; int d; } Record; ",
        "typedef logic [7:0] Bytes[2]; endmodule"
    ));
    assert_eq!(syntax.type_aliases.len(), 7);
    assert!(matches!(
        syntax.type_aliases[0].target,
        TypeAliasTarget::Forward(Some(ForwardType::Class))
    ));
    assert!(matches!(
        syntax.type_aliases[1].target,
        TypeAliasTarget::Forward(Some(ForwardType::InterfaceClass))
    ));
    assert!(matches!(
        syntax.type_aliases[3].target,
        TypeAliasTarget::Forward(None)
    ));
    let TypeAliasTarget::InterfaceMember(reference) = syntax.type_aliases[4].target else {
        panic!()
    };
    assert!(matches!(
        syntax.expression(reference).kind,
        ExprKind::Member { .. }
    ));
    let TypeAliasTarget::DataType(data) = syntax.type_aliases[5].target else {
        panic!()
    };
    let DataTypeKind::Struct { fields, .. } = &syntax.data_type(data).kind else {
        panic!()
    };
    assert_eq!(fields.len(), 4);
    assert_eq!(fields[0].random, Some(RandomQualifier::Rand));
    assert_eq!(fields[1].random, Some(RandomQualifier::Rand));
    assert_eq!(fields[2].random, Some(RandomQualifier::Randc));
    assert_eq!(fields[3].random, None);
    assert_eq!(syntax.type_aliases[6].dimensions.len(), 1);
    assert_eq!(syntax.units[0].type_aliases.len(), 3);
}

#[test]
fn typedef_macro_origins_and_deep_type_bounds_survive_clone_and_drop() {
    let syntax =
        parse("`define WORD(name) typedef logic[7:0] name;\nmodule M; `WORD(Word) endmodule");
    assert!(syntax.type_aliases[0].name.origin.expansion.is_some());
    let bound = format!("{}7{}", "(".repeat(10_000), ")".repeat(10_000));
    let syntax = parse(&format!(
        "module M; typedef logic[{bound}:0] Word; endmodule"
    ));
    drop(syntax.clone());
    let nested = format!(
        "{}bit value;{}}} T;",
        "struct packed {".repeat(2000),
        "} value;".repeat(1999)
    );
    let syntax = parse(&format!("module M; typedef {nested} endmodule"));
    assert!(syntax.types.len() >= 2000);
    drop(syntax.clone());
}

#[test]
fn malformed_typedefs_fail_at_the_original_source() {
    for declaration in [
        "typedef ;",
        "typedef logic;",
        "typedef logic[7:] T;",
        "typedef struct { bit a } T;",
        "typedef logic T[2] extra;",
        "typedef bus[0].T ;",
    ] {
        assert!(
            Declarations::parse(
                &format!("module M; {declaration} endmodule"),
                Path::new("bad-typedef.sv")
            )
            .is_err(),
            "{declaration}"
        );
    }
}

#[test]
fn time_syntax_preserves_atomic_declarations_directives_and_expansion_origins() {
    let syntax = parse(concat!(
        "`define SETTING 10.00 ns\n",
        "`timescale 10ns / 1ps\n",
        "timeunit 1 ns; timeprecision 1 ps; ",
        "module M; timeprecision 1ps; timeunit `SETTING / 1ps; endmodule\n",
        "`resetall\n"
    ));
    assert_eq!(syntax.time_declarations.len(), 4);
    assert_eq!(syntax.units[0].time_declarations.len(), 2);
    let value = syntax.time_declarations[3].unit.as_ref().unwrap();
    assert_eq!(value.magnitude, "10.00");
    assert_eq!(value.unit, "ns");
    assert!(syntax.tokens[value.tokens.start].origin.expansion.is_some());
    assert_eq!(syntax.time_directives.len(), 2);
    let TimeDirectiveKind::Scale { unit, precision } = &syntax.time_directives[0].kind else {
        panic!()
    };
    assert_eq!((&*unit.magnitude, &*unit.unit), ("10", "ns"));
    assert_eq!((&*precision.magnitude, &*precision.unit), ("1", "ps"));
    assert!(matches!(
        syntax.time_directives[1].kind,
        TimeDirectiveKind::Reset
    ));
}

#[test]
fn malformed_time_syntax_never_consumes_following_source() {
    for declaration in [
        "timeunit;",
        "timeunit 1;",
        "timeprecision 1ns/1ps;",
        "timeunit 1ns/;",
        "timeprecision 1qq;",
        "timeunit 1ns extra;",
    ] {
        assert!(
            Declarations::parse(
                &format!("module M; {declaration} parameter int N=1; endmodule"),
                Path::new("bad-time.sv")
            )
            .is_err(),
            "{declaration}"
        );
    }
    for directive in ["`timescale 1ns 1ps", "`timescale 1ns/1"] {
        assert!(
            Declarations::parse(
                &format!("{directive} module M; endmodule"),
                Path::new("bad-directive.sv")
            )
            .is_err(),
            "{directive}"
        );
    }
}

#[test]
fn parameter_statements_retain_nested_scopes_and_direct_metadata_projection() {
    let source = r#"
        localparam ROOT=5;
        module M #(parameter WIDTH=3);
          parameter DIRECT=WIDTH+1;
          if(1) begin:g localparam G=ROOT*2; end
          function int f(); localparam H=7; return H; endfunction
          class C #(parameter X=8); localparam Z=X+1; endclass
        endmodule
        class Ignored #(parameter N=3); localparam K=4; endclass
    "#;
    let syntax = Declarations::parse(source, Path::new("parameter-statements.sv")).unwrap();
    let names = syntax
        .parameter_declarations
        .iter()
        .flat_map(|declaration| {
            declaration
                .parameters
                .iter()
                .map(|parameter| parameter.name.value())
        })
        .collect::<Vec<_>>();
    assert_eq!(names, ["ROOT", "DIRECT", "G", "H", "X", "Z", "N", "K"]);
    assert_eq!(syntax.units[0].parameter_declarations.len(), 4);
    assert_eq!(
        syntax.units[0]
            .body_parameters
            .iter()
            .map(|parameter| parameter.name.value())
            .collect::<Vec<_>>(),
        ["DIRECT"]
    );
    assert!(syntax.units[0].body_parameters[0].local);
    assert!(!syntax.parameter_declarations[1].parameters[0].local);
    for declaration in &syntax.parameter_declarations {
        let text = syntax.token_text(declaration.tokens);
        assert!(text.ends_with(';') || (text.starts_with('(') && text.ends_with(')')));
    }
}

#[test]
fn malformed_body_parameter_statement_cannot_consume_following_syntax() {
    for source in [
        "module M; if(1) begin localparam X=1 end endmodule",
        "module M; function int f(); localparam X=; endfunction endmodule",
        "localparam X=1 module M; endmodule",
    ] {
        assert!(
            Declarations::parse(source, Path::new("bad-parameter.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn assign_syntax_preserves_strength_delay_lists_and_expression_nodes() {
    let source = r#"
        `define VALUE(x) ((x)+1)
        module M(input logic a,b,output logic x,y);
          assign (strong1,pull0) #(1:2:3,4,5) x=`VALUE(a)*2,y=b?{a,b}:2'b00;
          initial begin assign x=a; end
        endmodule
    "#;
    let syntax = Declarations::parse(source, Path::new("assign-nodes.sv")).unwrap();
    assert_eq!(syntax.assign_statements.len(), 2);
    let statement = &syntax.assign_statements[0];
    let strength = statement.strength.as_ref().unwrap();
    assert_eq!((&*strength.first, &*strength.second), ("strong1", "pull0"));
    let delay = statement.delay.as_ref().unwrap();
    assert!(delay.parenthesized);
    assert_eq!(delay.values.len(), 3);
    assert!(matches!(
        syntax.expression(delay.values[0]).kind,
        ExprKind::MinTypMax { .. }
    ));
    assert_eq!(statement.assignments.len(), 2);
    assert!(
        matches!(&syntax.expression(statement.assignments[0].right).kind,ExprKind::Binary {operator,..} if operator=="*")
    );
    assert!(matches!(
        &syntax.expression(statement.assignments[1].right).kind,
        ExprKind::Conditional { .. }
    ));
    assert!(
        syntax.tokens[syntax
            .expression(statement.assignments[0].right)
            .tokens
            .range()]
        .iter()
        .any(|token| token.origin.expansion.is_some())
    );
    assert!(syntax.assign_statements[1].strength.is_none());
    assert!(syntax.assign_statements[1].delay.is_none());
}

#[test]
fn malformed_assign_syntax_stops_at_its_own_statement() {
    for source in [
        "module M; assign =1; endmodule",
        "module M; assign x=; endmodule",
        "module M; assign x=1,y=; endmodule",
        "module M; assign #(1,2,3,4) x=1; endmodule",
        "module M; assign x=1 endmodule",
    ] {
        assert!(
            Declarations::parse(source, Path::new("bad-assign.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn assignment_and_tagged_expressions_keep_valid_unsupported_syntax() {
    let syntax = Declarations::parse(
        "module M; assign a=(b+=1),c=tagged Value (b+1),d=tagged Empty; endmodule",
        Path::new("unsupported-expression-nodes.sv"),
    )
    .unwrap();
    let assignments = &syntax.assign_statements[0].assignments;
    assert!(
        matches!(&syntax.expression(assignments[0].right).kind,ExprKind::Assignment {operator,..} if operator=="+=")
    );
    assert!(
        matches!(&syntax.expression(assignments[1].right).kind,ExprKind::Tagged {member,value:Some(_)} if member.value()=="Value")
    );
    assert!(
        matches!(&syntax.expression(assignments[2].right).kind,ExprKind::Tagged {member,value:None} if member.value()=="Empty")
    );
    for source in [
        "module M; assign 7=8; endmodule",
        "module M; assign a=(1+=2); endmodule",
    ] {
        assert!(Declarations::parse(source, Path::new("bad-lvalue.sv")).is_err());
    }
}

#[test]
fn procedural_control_syntax_uses_flat_nodes_and_retains_nested_declarations() {
    let source = r#"
      module M(input logic a,b,output logic y);
        always_comb begin : body
          localparam K=3;
          if(a) y=b;
          else if(b) y=0;
          else begin : fallback y=1; end : fallback
          case(y) 0,1: y=~a; default: y=b; endcase
          for(int i=0;i<K;i++) y^=a;
          do y=b; while(a);
        end : body
        initial begin repeat(2) #1 y=0; wait(a) y=1; void'($bits(a)); end
      endmodule
    "#;
    let syntax = Declarations::parse(source, Path::new("procedural-nodes.sv")).unwrap();
    assert_eq!(syntax.procedures.len(), 2);
    assert_eq!(syntax.units[0].procedures.len(), 2);
    assert_eq!(syntax.parameter_declarations.len(), 1);
    assert!(syntax.units[0].body_parameters.is_empty());
    let StatementKind::Block {
        label,
        end_label,
        items,
    } = &syntax.statement(syntax.procedures[0].body).kind
    else {
        panic!("procedure block")
    };
    assert_eq!(label.as_ref().unwrap().value(), "body");
    assert_eq!(end_label.as_ref().unwrap().value(), "body");
    let StatementKind::Conditional {
        branches,
        otherwise,
    } = &syntax.statement(items[1]).kind
    else {
        panic!("conditional chain")
    };
    assert_eq!(branches.len(), 2);
    assert!(otherwise.is_some());
    assert!(syntax.statements.iter().any(|statement| matches!(
        statement.kind,
        StatementKind::Loop {
            kind: LoopSyntax::DoWhile(_),
            ..
        }
    )));
}

#[test]
fn raw_statement_leaves_reject_eof_with_unclosed_delimiters() {
    for body in ["force y=(a;", "let identity(x)=(x;", "C value=new(a;"] {
        let source = format!("module M;initial begin {body} end endmodule");
        assert!(
            Declarations::parse(&source, Path::new("unclosed-raw-statement.sv")).is_err(),
            "{body}"
        );
    }
}

#[test]
fn wildcard_event_controls_are_contextual_attribute_delimiters() {
    for control in ["@*", "@ *", "@(*)", "@ (*)", "@( *)", "@( * )"] {
        let syntax = Declarations::parse(
            &format!("module M; always {control} (* keep = 1 *) y=a; endmodule"),
            Path::new("wildcard.sv"),
        )
        .unwrap();
        let StatementKind::Timing { body, .. } = syntax.statement(syntax.procedures[0].body).kind
        else {
            panic!("timing control")
        };
        assert!(syntax.statement(body).attributes.is_some());
        let [value] = syntax.attribute_values() else {
            panic!("one attribute value after {control}")
        };
        assert_eq!(syntax.token_text(*value), "1");
        assert!(matches!(
            syntax.statement(body).kind,
            StatementKind::Assignment { .. }
        ));
    }
}

#[test]
fn deep_procedural_syntax_parse_clone_and_drop_uses_the_default_stack() {
    for (prefix, suffix) in [
        ("begin ", " end"),
        ("if(a) ", ""),
        ("case(a) 0:", " endcase"),
        ("for(int i=0;;i++) ", ""),
    ] {
        let source = format!(
            "module M; initial {}y=1;{} endmodule",
            prefix.repeat(10_000),
            suffix.repeat(10_000)
        );
        let syntax = Declarations::parse(&source, Path::new("deep-statements.sv")).unwrap();
        assert_eq!(syntax.statements.len(), 10_001);
        drop(syntax.clone());
        drop(syntax);
    }
    let malformed = format!("module M; initial {}y=; endmodule", "if(a) ".repeat(10_000));
    assert!(Declarations::parse(&malformed, Path::new("deep-malformed.sv")).is_err());
}

#[test]
fn for_headers_retain_typed_groups_empty_clauses_and_ordered_updates() {
    let syntax = parse(
        "module M; initial begin for(var int i=a,j=b,logic[3:0] k=0;i<n;i+=2,j--,++k) y=i; for(a=0,b[2]=1;;a*=2) ; for(;;) ; end endmodule",
    );
    let headers = syntax
        .statements
        .iter()
        .filter_map(|statement| match &statement.kind {
            StatementKind::Loop {
                kind: LoopSyntax::For(header),
                ..
            } => Some(header),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(headers.len(), 3);
    let ForInitialization::Declarations(groups) = headers[0].initialization.as_ref().unwrap()
    else {
        panic!("typed initialization")
    };
    assert_eq!(groups.len(), 2);
    assert!(groups[0].var);
    assert_eq!(
        groups[0]
            .variables
            .iter()
            .map(|value| value.name.value())
            .collect::<Vec<_>>(),
        ["i", "j"]
    );
    assert_eq!(groups[1].variables[0].name.value(), "k");
    assert!(headers[0].condition.is_some());
    assert_eq!(headers[0].steps.len(), 3);
    assert!(matches!(headers[0].steps[0],ForStep::Assignment {ref operator,..} if operator=="+="));
    assert!(
        matches!(headers[1].initialization,Some(ForInitialization::Assignments(ref values)) if values.len()==2)
    );
    assert!(headers[1].condition.is_none());
    assert!(
        headers[2].initialization.is_none()
            && headers[2].condition.is_none()
            && headers[2].steps.is_empty()
    );
    for header in [
        "int i=;i<2;i++",
        "int i=0,j;i<2;i++",
        "i<=2;;",
        "int i=0;i<2;7+=1",
    ] {
        assert!(
            Declarations::parse(
                &format!("module M;initial for({header}) ; endmodule"),
                Path::new("bad-for.sv")
            )
            .is_err(),
            "{header}"
        );
    }
}

#[test]
fn local_variable_nodes_preserve_qualifiers_dimensions_and_macro_origins() {
    let syntax = parse(
        r#"
      `define ID \local.k
      module M;initial begin
        const var automatic logic[7:0] `ID [2]='{1,2},other[2]='{3,4};
        var signed[3:0] value=1;
        var implicit_value=0;
        static T[1:0] pair;
      end endmodule
    "#,
    );
    let declarations = syntax
        .statements
        .iter()
        .filter_map(|statement| match &statement.kind {
            StatementKind::Declaration(LocalDeclaration::Variables(value)) => Some(value),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(declarations.len(), 4);
    assert!(declarations[0].constant && declarations[0].var);
    assert_eq!(declarations[0].lifetime.as_deref(), Some("automatic"));
    assert_eq!(declarations[0].variables[0].name.value(), "local.k");
    assert!(declarations[0].variables[0].name.origin.expansion.is_some());
    assert_eq!(declarations[0].variables[0].dimensions.len(), 1);
    assert!(declarations[0].variables[0].value.is_some());
    let signed = syntax.data_type(declarations[1].data_type);
    assert!(matches!(signed.kind, DataTypeKind::Implicit));
    assert_eq!(signed.signed, Some(true));
    assert_eq!(signed.packed_dimensions.len(), 1);
    assert!(matches!(
        syntax.data_type(declarations[2].data_type).kind,
        DataTypeKind::Implicit
    ));
    assert_eq!(declarations[3].lifetime.as_deref(), Some("static"));
    for body in ["logic value=;", "logic value[);", "logic value,;"] {
        assert!(
            Declarations::parse(
                &format!("module M;initial begin {body} end endmodule"),
                Path::new("bad-local.sv")
            )
            .is_err(),
            "{body}"
        );
    }
}

#[test]
fn deep_local_declarations_clone_and_drop_through_flat_statement_arenas() {
    let source = format!(
        "module M;initial {} ;{} endmodule",
        "begin int x=0; ".repeat(10_000),
        "end ".repeat(10_000)
    );
    let syntax = parse(&source);
    assert_eq!(syntax.statements.len(), 20_001);
    drop(syntax.clone());
    drop(syntax);
}

#[test]
fn subroutine_headers_and_ordered_bodies_preserve_authored_structure() {
    let syntax = parse(
        r#"
      `define NAME sum
      package P;
        function automatic logic signed[7:0] `NAME(input logic[3:0] a,b=1+2,output var bit[7:0] result);
          const int bias=2; result=a+b+bias; return result;
        endfunction:sum
        task drive; input logic[3:0] a,b; output logic[3:0] c; c=a+b; endtask:drive
        function [3:0] f; f=3; endfunction
      endpackage
      class C; extern function int method(input int a); function new(int a);super.new(a);endfunction endclass
    "#,
    );
    assert_eq!(syntax.subroutines.len(), 5);
    let sum = &syntax.subroutines[0];
    assert_eq!(sum.kind, SubroutineKind::Function);
    assert_eq!(sum.name.value(), "sum");
    assert!(sum.name.origin.expansion.is_some());
    assert_eq!(sum.lifetime.as_deref(), Some("automatic"));
    let ports = sum.ports.as_ref().unwrap();
    assert_eq!(ports.len(), 3);
    assert_eq!(ports[1].name.as_ref().unwrap().value(), "b");
    assert!(
        matches!(syntax.expression(ports[1].default.unwrap()).kind,ExprKind::Binary{ref operator,..} if operator=="+")
    );
    assert!(ports[2].variable);
    assert_eq!(ports[2].direction, Some(Direction::Output));
    assert_eq!(sum.items.len(), 3);
    assert!(matches!(
        syntax.statement(sum.items[0]).kind,
        StatementKind::Declaration(LocalDeclaration::Variables(_))
    ));
    assert_eq!(sum.end_label.as_ref().unwrap().value(), "sum");
    assert_eq!(syntax.subroutines[1].port_declarations.len(), 2);
    assert!(syntax.subroutines[3].prototype);
    assert!(syntax.subroutines[3].items.is_empty());
    assert_eq!(syntax.subroutines[4].kind, SubroutineKind::Constructor);
    assert_eq!(syntax.units[0].subroutines.len(), 3);
}

#[test]
fn malformed_subroutines_do_not_consume_later_source_or_accept_partial_headers() {
    for code in [
        "function int f(input int);endfunction",
        "function int f(input int a=);endfunction",
        "function int f();return (1;endfunction",
        "task t;input a,;endtask",
        "function int f();f=1;",
        "function int f();begin endfunction",
    ] {
        assert!(
            Declarations::parse(code, Path::new("bad-subroutine.sv")).is_err(),
            "{code}"
        );
    }
    let syntax = parse(
        "class C;covergroup cg with function sample(input int x);endgroup function int f();return 1;endfunction endclass",
    );
    assert_eq!(syntax.subroutines.len(), 1);
    assert_eq!(syntax.subroutines[0].name.value(), "f");
    let syntax = parse(
        "checker C(input logic a);assert property(a);endchecker function int f();return 1;endfunction module M;endmodule",
    );
    assert_eq!(syntax.subroutines.len(), 1);
    assert_eq!(syntax.subroutines[0].name.value(), "f");
}

#[test]
fn deep_subroutine_types_and_bodies_clone_and_drop_on_the_default_stack() {
    let depth = 10_000;
    let source = format!(
        "module M;function logic[{}1{}:0] f(input int a={}1{});{}return a;{}endfunction endmodule",
        "(".repeat(depth),
        ")".repeat(depth),
        "(".repeat(depth),
        ")".repeat(depth),
        "begin ".repeat(depth),
        "end ".repeat(depth)
    );
    let syntax = parse(&source);
    assert_eq!(syntax.subroutines.len(), 1);
    assert_eq!(syntax.statements.len(), depth + 1);
    drop(syntax.clone());
    drop(syntax);
}

#[test]
fn body_data_items_preserve_boundaries_types_initializers_and_generate_scopes() {
    let syntax = parse(
        r#"
        module M(a);
          input logic a; wire logic n; Child c[2](); alias n=a; defparam c.P=1;
          (* keep=1 *) logic[7:0] x=1,y[3];
          if(1) begin:g int z; end:g
          int q;
          function int f(); int local_value; return local_value; endfunction
          generate for(genvar i=0;i<2;i++) begin:h int v; end endgenerate
          case(1) 1:logic selected; default:logic other; endcase
        endmodule
    "#,
    );
    let names = syntax
        .data_declarations
        .iter()
        .map(|declaration| {
            let DataDeclaration::Variables(declaration) = declaration else {
                panic!()
            };
            declaration
                .variables
                .iter()
                .map(|variable| variable.name.value())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            vec!["x", "y"],
            vec!["z"],
            vec!["q"],
            vec!["v"],
            vec!["selected"],
            vec!["other"]
        ]
    );
    assert_eq!(syntax.units[0].data_declarations.len(), 6);
    let DataDeclaration::Variables(first) = &syntax.data_declarations[0] else {
        panic!()
    };
    assert!(first.variables[0].value.is_some());
    assert_eq!(first.variables[1].dimensions.len(), 1);
    assert_eq!(syntax.data_type(first.data_type).packed_dimensions.len(), 1);
    assert!(syntax.token_text(first.tokens).starts_with("logic[7:0]"));
}

#[test]
fn body_alias_variables_and_constructed_forms_have_distinct_nodes() {
    let syntax = parse(
        "module M;typedef logic[7:0] T; T a=1,b[3]; C object=new(); int dynamic_array[]=new[3];endmodule",
    );
    assert!(
        matches!(&syntax.data_declarations[0],DataDeclaration::Variables(value) if value.variables.len()==2)
    );
    assert!(matches!(
        syntax.data_declarations[1],
        DataDeclaration::Constructed(_)
    ));
    assert!(matches!(
        syntax.data_declarations[2],
        DataDeclaration::Constructed(_)
    ));
}

#[test]
fn generate_body_items_retain_control_blocks_labels_and_singleton_arms() {
    let syntax = parse(
        "module M;generate if(A) begin:t logic x;end:t else if(B) logic y;else logic z;for(genvar i=0;i<2;i++) begin:g Child c();end:g case(X)1,2:begin:q int v;end default:;endcase endgenerate endmodule",
    );
    let BodyItemKind::Region(items) = &syntax.body_item(syntax.units[0].items[0]).kind else {
        panic!()
    };
    assert_eq!(items.len(), 3);
    let BodyItemKind::Conditional {
        then_body,
        otherwise: Some(otherwise),
        ..
    } = &syntax.body_item(items[0]).kind
    else {
        panic!()
    };
    assert!(
        matches!(&syntax.body_item(*then_body).kind,BodyItemKind::Block{label:Some(name),end_label:Some(end),items,..}if name.value()=="t"&&end.value()=="t"&&items.len()==1)
    );
    assert!(matches!(
        syntax.body_item(*otherwise).kind,
        BodyItemKind::Conditional {
            otherwise: Some(_),
            ..
        }
    ));
    let BodyItemKind::Loop {
        declared,
        variable,
        step,
        body,
        ..
    } = &syntax.body_item(items[1]).kind
    else {
        panic!()
    };
    assert!(*declared);
    assert_eq!(variable.value(), "i");
    assert!(matches!(step, ForStep::Expression(_)));
    assert!(
        matches!(&syntax.body_item(*body).kind,BodyItemKind::Block{label:Some(name),..}if name.value()=="g")
    );
    let BodyItemKind::Case { arms, .. } = &syntax.body_item(items[2]).kind else {
        panic!()
    };
    assert_eq!(arms[0].labels.len(), 2);
    assert!(arms[1].labels.is_empty());
    assert!(arms[1].colon);
}

#[test]
fn deep_generate_bodies_parse_clone_and_drop_on_the_default_stack() {
    for blocks in [false, true] {
        let prefix = if blocks { "if(1) begin:g " } else { "if(1) " };
        let suffix = if blocks {
            "end ".repeat(10_000)
        } else {
            String::new()
        };
        let syntax = parse(&format!(
            "module M;{}logic x;{suffix}endmodule",
            prefix.repeat(10_000)
        ));
        assert_eq!(
            syntax.body_items.len(),
            if blocks { 20_001 } else { 10_001 }
        );
        assert_eq!(syntax.units[0].items.len(), 1);
        drop(syntax.clone());
        drop(syntax);
    }
}

#[test]
fn deep_generate_blocks_declare_implicit_nets_on_the_default_stack() {
    let syntax = parse(&format!(
        "module M;logic a;{}assign x=a;{}endmodule",
        "if(1) begin:g ".repeat(10_000),
        "end ".repeat(10_000)
    ));
    let nets: Vec<_> = syntax
        .net_declarations
        .iter()
        .flat_map(|net| &net.variables)
        .map(|variable| variable.name.value())
        .collect();
    assert_eq!(nets, ["x"]);
}

#[test]
fn continuous_assignment_targets_declare_implicit_nets_in_their_scope() {
    let syntax = parse(
        "module M(input a);wire d;assign {p,q[0]}=a;assign d=a;\
         if(1) begin:g assign w=a;assign p=a; end endmodule",
    );
    let names = |items: &[BodyItemId]| -> Vec<String> {
        items
            .iter()
            .filter_map(|&item| match syntax.body_item(item).kind {
                BodyItemKind::Net(id) => Some(
                    syntax.net_declarations[id.0].variables[0]
                        .name
                        .value()
                        .to_string(),
                ),
                _ => None,
            })
            .collect()
    };
    let unit = &syntax.units[0];
    assert_eq!(names(&unit.items), ["p", "q", "d"]);
    let block = unit
        .items
        .iter()
        .find_map(|&item| match &syntax.body_item(item).kind {
            BodyItemKind::Conditional { then_body, .. } => Some(*then_body),
            _ => None,
        })
        .unwrap();
    let BodyItemKind::Block { items, .. } = &syntax.body_item(block).kind else {
        panic!("generate block");
    };
    assert_eq!(names(items), ["w"]);
}

#[test]
fn ordinary_net_declarations_retain_qualifiers_types_dimensions_and_values() {
    let code = "module M;wire signed[7:0] a[2:1],b=3+2;trireg(small)scalared[3:0]c;tri(strong0,weak1)vectored logic[4:0]#(1:2:3,4,5)d;wire T[3:0]#1 e;C child();if(1)begin:g uwire bit q;end endmodule interface I;tri t;endinterface";
    let native = Declarations::parse(code, Path::new("nets.sv")).unwrap();
    assert_eq!(native.net_declarations.len(), 6);
    let a = &native.net_declarations[0];
    assert_eq!(a.net_type, "wire");
    let ty = native.data_type(a.data_type);
    assert!(matches!(ty.kind, DataTypeKind::Implicit));
    assert_eq!(ty.signed, Some(true));
    assert_eq!(ty.packed_dimensions.len(), 1);
    assert_eq!(a.variables.len(), 2);
    assert_eq!(a.variables[0].dimensions.len(), 1);
    assert!(a.variables[1].value.is_some());
    assert!(
        matches!(native.net_declarations[1].strength, Some(NetStrength::Charge { ref name, .. }) if name == "small")
    );
    let d = &native.net_declarations[2];
    assert_eq!(d.vector.as_deref(), Some("vectored"));
    assert!(matches!(d.strength, Some(NetStrength::Drive(_))));
    assert_eq!(d.delay.as_ref().unwrap().values.len(), 3);
    assert_eq!(native.units[0].net_declarations.len(), 5);
    for code in [
        "module M;wire a=;endmodule",
        "module M;wire[7:0 a;endmodule",
        "module M;tri(small,large)a;endmodule",
        "module M;wire#(1,2,3,4)a;endmodule",
    ] {
        assert!(
            Declarations::parse(code, Path::new("bad-net.sv")).is_err(),
            "{code}"
        );
    }
}

#[test]
fn property_and_sequence_instances_accept_event_actuals() {
    let path = Path::new("events.sv");
    for call in [
        "p(negedge clk2, , posedge clk1, a)",
        "(p(posedge clk))",
        "((p(.clk(posedge clk or negedge rst)))) ##1 b",
        "(p(posedge clk).triggered) && a",
        "((P::s(.c(negedge clk)).matched)) || a",
        "(f(p(.clk(posedge clk or negedge rst)).triggered)) && a",
        "((p(posedge clk).triggered) ##1 b) ##1 c",
        "p(.clk(posedge clk, negedge rst))",
        "(s(posedge clk).triggered, x = 1)",
        "(a && s(.clk(posedge clk or negedge rst)).matched, x = 1)",
        "p(posedge clk).triggered && a",
        "a && p(posedge clk).triggered",
        "f(p(.c(negedge clk)).matched)",
        "p(.x(edge clk), .y((negedge rst, posedge clk)))",
        "p(posedge clk or negedge rst, a)",
        "P::s(.x(posedge clk)) ##1 b",
    ] {
        let source = format!("module M; assert property ({call}); endmodule");
        Declarations::parse_syntax(&source, path).unwrap_or_else(|e| panic!("{source}: {e}"));
        // Do not silently discard the edge when constructing an executable tree.
        let error = Declarations::parse(&source, path).unwrap_err();
        assert_eq!(
            error.kind,
            ParseErrorKind::UnsupportedSyntax,
            "{source}: {error}"
        );
    }
}

#[test]
fn malformed_events_and_edges_in_ordinary_calls_are_rejected() {
    for statement in [
        "assert property (p(posedge));",
        "assert property (p(negedge , a));",
        "assert property (p(.clk(edge)));",
        "assert property (p(posedge clk or ));",
        "assert property (p(posedge clk + ));",
        "assert property ($rose(posedge clk));",
        "assert property (a && f(posedge clk));",
        "assert property (f(g(posedge clk)));",
        "assert property ((f(g(posedge clk))) && a);",
        "assert property ((f(g(.c(negedge clk)))) || a);",
        "assert property ((p(posedge clk).foo) && a);",
        "assert property ((p(posedge clk)) && a);",
        "assert property (a && f(posedge clk).foo);",
        "assert property (f(posedge clk) && a);",
        "assert property (p(.clk(posedge clk,)));",
        "assert property ((s(posedge).triggered, x = 1));",
        "assert property ((f(g(posedge clk)).triggered, x = 1));",
        "assert property ((s(posedge clk).triggered, x = ));",
        "initial f(posedge clk);",
    ] {
        let source = format!("module M; {statement} endmodule");
        assert!(
            Declarations::parse_syntax(&source, Path::new("bad-events.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn checker_actuals_accept_clocked_sequences_and_properties_in_syntax_only_mode() {
    let source = r#"
        module M(input logic a, b, clk);
            global clocking cb @(clk); endclocking
            C ordered(@($global_clock) a[*1:$] ##1 b, a);
            D grouped(@(clk) (a |-> b), a);
            D nested(@(clk) ((a |=> b)), b);
            D negated(@(clk) not a, a);
            D bounded(@(clk) (a until b), b);
            C qualified(@top.g[0].cb a, @P::cb b);
            C named(.s(@(posedge clk) a ##1 b), .p(@(clk) a |=> b));
        endmodule
        checker C(sequence s, property p); endchecker
        checker D(property p, logic en); endchecker
    "#;
    let path = Path::new("checker-actual.sv");
    Declarations::parse_syntax(source, path).unwrap();
    // The regular parser must reject the actual itself, even with no
    // checker declaration in the compilation unit to trigger expansion.
    let error = Declarations::parse("module M; C c(@(clk) a ##1 b); endmodule", path).unwrap_err();
    assert_eq!(error.kind, ParseErrorKind::UnsupportedSyntax);
}

#[test]
fn malformed_clocked_checker_actuals_are_rejected_in_syntax_only_mode() {
    for actual in [
        "@(clk)",
        "@(*) a",
        "@1 a",
        "@cb[0] a",
        "@(clk) disable iff (rst) a",
        "@(clk) a[*1:] ##1 b",
        "@(clk) a ##1",
        "@(clk) a |=>",
        "@(clk) (a |->), a",
        "@(clk) (a |-> b), a +",
        "@(clk) (a |=> b, a)",
    ] {
        let source =
            format!("module M; C c({actual}); endmodule checker C(property p); endchecker");
        assert!(
            Declarations::parse_syntax(&source, Path::new("bad-checker-actual.sv")).is_err(),
            "{actual}"
        );
    }
}

#[test]
fn instance_syntax_retains_parameters_arrays_and_connection_forms() {
    let native = Declarations::parse("module M;C#(.N(1:2:3),.T(logic[7:0]),.E())a[3:0](.x(foo+1),.y,.z(),.*),b(.x(2));D#(int,4)c(,(* keep=1 *)foo,);typedef int T;T v[2];and gate_(a,b,c);modport mp(input a);if(1)C g();endmodule", Path::new("native-instances.sv")).unwrap();
    assert_eq!(native.instantiations.len(), 3);
    let c = &native.instantiations[0];
    assert_eq!(c.name.spelling, "C");
    assert_eq!(c.parameters.as_ref().unwrap().len(), 3);
    let arguments = c.parameters.as_ref().unwrap();
    assert!(matches!(
        native.expression(arguments[0].value.unwrap()).kind,
        ExprKind::MinTypMax { .. }
    ));
    assert!(matches!(
        native.expression(arguments[1].value.unwrap()).kind,
        ExprKind::Type(_)
    ));
    assert!(arguments[2].value.is_none());
    assert_eq!(c.instances.len(), 2);
    assert_eq!(c.instances[0].dimensions.len(), 1);
    assert!(matches!(
        c.instances[0].connections[0].kind,
        InstanceConnectionKind::Named {
            value: ConnectionValue::Expression(_),
            ..
        }
    ));
    assert!(matches!(
        c.instances[0].connections[1].kind,
        InstanceConnectionKind::Named {
            value: ConnectionValue::Implicit,
            ..
        }
    ));
    assert!(matches!(
        c.instances[0].connections[2].kind,
        InstanceConnectionKind::Named {
            value: ConnectionValue::Empty,
            ..
        }
    ));
    assert!(matches!(
        c.instances[0].connections[3].kind,
        InstanceConnectionKind::Wildcard
    ));
    assert_eq!(native.instantiations[1].instances[0].connections.len(), 3);
    for code in [
        "module M;C x(.a(1),2);endmodule",
        "module M;C#(1,.N(2))x();endmodule",
        "module M;C x(.a(;endmodule",
        "module M;C x[3:0](1,,;endmodule",
    ] {
        assert!(
            Declarations::parse(code, Path::new("bad-instance.sv")).is_err(),
            "{code}"
        );
    }
}

#[test]
fn timing_controls_have_typed_delay_events_edges_and_iff_operands() {
    let syntax = parse(
        "module M;initial begin #12; #(1:2+3:4); #tick; @done; @(*); @((posedge a or negedge b),edge c,d iff en,((a+b)&&c)); end endmodule",
    );
    assert_eq!(syntax.timing_controls.len(), 6);
    assert!(matches!(
        syntax.timing_controls[0].kind,
        TimingControlKind::Delay {
            parenthesized: false,
            ..
        }
    ));
    let TimingControlKind::Delay {
        value,
        parenthesized: true,
    } = syntax.timing_controls[1].kind
    else {
        panic!()
    };
    let ExprKind::Group(value) = syntax.expression(value).kind else {
        panic!()
    };
    assert!(matches!(
        syntax.expression(value).kind,
        ExprKind::MinTypMax { .. }
    ));
    assert!(matches!(
        syntax.timing_controls[3].kind,
        TimingControlKind::Event(EventControl::Named(_))
    ));
    assert!(matches!(
        syntax.timing_controls[4].kind,
        TimingControlKind::Event(EventControl::Wildcard)
    ));
    let TimingControlKind::Event(EventControl::Items(items)) = &syntax.timing_controls[5].kind
    else {
        panic!()
    };
    assert_eq!(
        items.iter().map(|item| item.edge).collect::<Vec<_>>(),
        [
            TimingEdge::Pos,
            TimingEdge::Neg,
            TimingEdge::Both,
            TimingEdge::Any,
            TimingEdge::Any
        ]
    );
    assert!(items[3].iff.is_some());
    let mut expression = items[4].expression;
    while let ExprKind::Group(inner) = syntax.expression(expression).kind {
        expression = inner;
    }
    assert!(
        matches!(&syntax.expression(expression).kind,ExprKind::Binary{operator,..}if operator=="&&")
    );
    let control = &syntax.timing_controls[5];
    assert!(items.iter().all(
        |item| item.tokens.start > control.tokens.start && item.tokens.end < control.tokens.end
    ));
}
#[test]
fn malformed_timing_operands_do_not_become_opaque_acceptance() {
    for control in [
        "@(posedge)",
        "@(a or)",
        "@(a iff)",
        "#()",
        "@((a or b)",
        "@(a,)",
    ] {
        let source = format!("module M;initial {control};endmodule");
        assert!(
            Declarations::parse(&source, Path::new("bad-timing.sv")).is_err(),
            "{control}"
        );
    }
}
#[test]
fn deep_event_groups_unions_and_delay_expressions_use_flat_arenas() {
    let depth = 10_000;
    for event in [
        format!("{}a{}", "(".repeat(depth), ")".repeat(depth)),
        format!(
            "{}posedge a or negedge b{}",
            "(".repeat(depth),
            ")".repeat(depth)
        ),
        std::iter::repeat_n("posedge a", depth)
            .collect::<Vec<_>>()
            .join(","),
    ] {
        let syntax = parse(&format!("module M;initial @({event});endmodule"));
        let TimingControlKind::Event(EventControl::Items(items)) = &syntax.timing_controls[0].kind
        else {
            panic!()
        };
        assert_eq!(
            items.len(),
            if event.contains(',') {
                depth
            } else if event.contains("negedge") {
                2
            } else {
                1
            }
        );
        let copied = syntax.clone();
        drop(syntax);
        drop(copied);
    }
    let syntax = parse(&format!(
        "module M;initial #({}1{});endmodule",
        "(".repeat(depth),
        ")".repeat(depth)
    ));
    drop(syntax.clone());
    drop(syntax);
}

#[test]
fn foreach_headers_retain_native_array_paths_and_optional_index_slots() {
    for (array, expected) in [
        ("a", vec![None, Some("j"), None]),
        ("pkg::a", vec![Some("i"), None]),
        ("$unit::a", vec![Some("i"), None]),
        ("$root.top.g[1+2][3].a", vec![Some("i"), None]),
        ("C#(int,4)::a", vec![Some("i"), None]),
    ] {
        let variables = if expected.len() == 3 { ",j," } else { "i," };
        let syntax = parse(&format!(
            "module M;initial foreach({array}[{variables}]) begin end endmodule"
        ));
        let header = syntax
            .statements
            .iter()
            .find_map(|stmt| match &stmt.kind {
                StatementKind::Loop {
                    kind: LoopSyntax::Foreach(header),
                    ..
                } => Some(header),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            header
                .variables
                .iter()
                .map(|name| name.as_ref().map(|name| name.spelling.as_str()))
                .collect::<Vec<_>>(),
            expected
        );
        assert!(header.tokens.start <= syntax.expression(header.array).tokens.start);
        assert!(syntax.expression(header.array).tokens.end < header.tokens.end);
        assert!(matches!(
            syntax.expression(header.array).kind,
            ExprKind::Name(_) | ExprKind::Member { .. }
        ));
    }
    let syntax = parse("module M;initial foreach(a[]) begin end endmodule");
    let header = syntax
        .statements
        .iter()
        .find_map(|stmt| match &stmt.kind {
            StatementKind::Loop {
                kind: LoopSyntax::Foreach(header),
                ..
            } => Some(header),
            _ => None,
        })
        .unwrap();
    assert_eq!(header.variables, [None]);
}
#[test]
fn malformed_foreach_headers_have_no_opaque_acceptance_path() {
    for header in [
        "a",
        "a[i+1]",
        "a[f()]",
        "a[0][i]",
        "a[i,j].b[k]",
        "a[(i)]",
        "a[i",
        "a[i]tail",
    ] {
        let source = format!("module M;initial foreach({header}) begin end endmodule");
        assert!(
            Declarations::parse(&source, Path::new("bad-foreach.sv")).is_err(),
            "{header}"
        );
    }
}
#[test]
fn deep_foreach_statements_and_long_slot_lists_parse_clone_and_drop_on_default_stack() {
    let depth = 10_000;
    let syntax = parse(&format!(
        "module M;initial {}begin end endmodule",
        "foreach(a[i]) ".repeat(depth)
    ));
    assert_eq!(
        syntax
            .statements
            .iter()
            .filter(|stmt| matches!(
                stmt.kind,
                StatementKind::Loop {
                    kind: LoopSyntax::Foreach(_),
                    ..
                }
            ))
            .count(),
        depth
    );
    drop(syntax.clone());
    drop(syntax);
    let syntax = parse(&format!(
        "module M;initial foreach(a[{}]) begin end endmodule",
        ",".repeat(depth)
    ));
    let header = syntax
        .statements
        .iter()
        .find_map(|stmt| match &stmt.kind {
            StatementKind::Loop {
                kind: LoopSyntax::Foreach(header),
                ..
            } => Some(header),
            _ => None,
        })
        .unwrap();
    assert_eq!(header.variables.len(), depth + 1);
    drop(syntax.clone());
    drop(syntax);
}

/// `expect ( property_spec ) action_block` (IEEE 1800-2023 16.17) has no
/// deferral and no `property` or `sequence` keyword.
#[test]
fn expect_takes_only_a_parenthesized_property_spec() {
    for statement in [
        "expect property (@(posedge clk) a);",
        "expect sequence (@(posedge clk) a);",
        "expect #0 (@(posedge clk) a);",
        "expect final (@(posedge clk) a);",
    ] {
        let source = format!("module M; initial {statement} endmodule");
        let error = Declarations::parse(&source, Path::new("expect.sv")).expect_err(statement);
        assert!(
            error.to_string().contains("expect takes"),
            "{statement}: {error}"
        );
    }
}
#[test]
fn assertion_headers_distinguish_typed_immediate_predicates_from_property_boundaries() {
    let syntax = parse(
        "module M;initial begin assert(a+1);assume #0(b);cover final(c);assert property(@(posedge clk)a|->b|->c);cover sequence(a##1b);expect(a);end endmodule",
    );
    let headers = syntax
        .statements
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            StatementKind::Assertion { header, .. } => Some(header),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(headers.len(), 6);
    for (header, expected) in headers.iter().take(3).zip([
        None,
        Some(AssertionDeferral::Zero),
        Some(AssertionDeferral::Final),
    ]) {
        let AssertionHeader::Immediate {
            condition,
            deferred,
            tokens,
        } = header
        else {
            panic!()
        };
        assert_eq!(*deferred, expected);
        let expression = syntax.expression(*condition);
        assert!(tokens.start < expression.tokens.start && expression.tokens.end < tokens.end);
    }
    assert!(
        headers[3..5]
            .iter()
            .all(|header| matches!(header, AssertionHeader::Unconverted(_)))
    );
    // `expect (property_spec)` takes a property without `property` (16.17).
    assert!(matches!(
        headers[5],
        AssertionHeader::Concurrent {
            module_item: false,
            ..
        }
    ));
}
#[test]
fn malformed_immediate_predicates_cannot_use_an_opaque_header_path() {
    for assertion in [
        "assert();",
        "assert(a+);",
        "assume(a,b);",
        "assert #1(a);",
        "assert #0 final(a);",
        "cover final;",
    ] {
        let source = format!("module M;initial {assertion} endmodule");
        assert!(
            Declarations::parse(&source, Path::new("bad-assertion.sv")).is_err(),
            "{assertion}"
        );
    }
}
#[test]
fn deep_immediate_assertion_actions_and_predicates_parse_clone_and_drop_on_default_stack() {
    let depth = 10_000;
    let syntax = parse(&format!(
        "module M;initial {};endmodule",
        "assert(a) ".repeat(depth)
    ));
    assert_eq!(
        syntax
            .statements
            .iter()
            .filter(|stmt| matches!(
                stmt.kind,
                StatementKind::Assertion {
                    header: AssertionHeader::Immediate { .. },
                    ..
                }
            ))
            .count(),
        depth
    );
    drop(syntax.clone());
    drop(syntax);
    let syntax = parse(&format!(
        "module M;initial assert({}a{});endmodule",
        "(".repeat(depth),
        ")".repeat(depth)
    ));
    drop(syntax.clone());
    drop(syntax);
}

#[test]
fn native_statement_children_follow_authored_order_and_reach_each_body_once() {
    let syntax = parse(
        "module M;initial begin if(a) begin y=1;end else case(a) 1:y=2;default:fork y=3;y=4;join_none endcase repeat(2) @(a) wait(a);assert(a) y=1;else y=2;wait_order(a,b) y=3;else y=4;end endmodule",
    );
    let mut pending = vec![syntax.procedures[0].body];
    let mut seen = vec![false; syntax.statements.len()];
    while let Some(id) = pending.pop() {
        assert!(!seen[id.0]);
        seen[id.0] = true;
        let statement = syntax.statement(id);
        let children = statement.kind.children().collect::<Vec<_>>();
        assert!(
            children
                .windows(2)
                .all(|pair| syntax.statement(pair[0]).tokens.start
                    < syntax.statement(pair[1]).tokens.start)
        );
        for child in &children {
            let tokens = syntax.statement(*child).tokens;
            assert!(statement.tokens.start < tokens.start && tokens.end <= statement.tokens.end);
        }
        pending.extend(children);
    }
    assert!(seen.into_iter().all(|seen| seen));
}

#[test]
fn opaque_class_members_keep_explicit_nested_owners_in_units_and_sources() {
    for source in [
        "module M;class C;function int f();return 1;endfunction class D;task t;endtask endclass:D endclass:C endmodule",
        "class C;function int f();return 1;endfunction class D;task t;endtask endclass:D endclass:C module M;endmodule",
    ] {
        let syntax = parse(source);
        let class = if source.starts_with("module") {
            syntax.units[0].items[0]
        } else {
            let SourceItemKind::Declaration(id) = syntax.source_items[0].kind else {
                panic!()
            };
            id
        };
        let BodyItemKind::Unconverted { items, .. } = &syntax.body_item(class).kind else {
            panic!()
        };
        assert_eq!(items.len(), 2);
        let BodyItemKind::Subroutine(f) = syntax.body_item(items[0]).kind else {
            panic!()
        };
        assert_eq!(syntax.subroutine(f).name.spelling, "f");
        let BodyItemKind::Unconverted { items, category } = &syntax.body_item(items[1]).kind else {
            panic!()
        };
        assert_eq!(category, "class");
        let BodyItemKind::Subroutine(t) = syntax.body_item(items[0]).kind else {
            panic!()
        };
        assert_eq!(syntax.subroutine(t).name.spelling, "t");
    }
}

#[test]
fn builtin_datatype_suffixes_are_validated_in_nested_and_ordinary_contexts() {
    for datatype in [
        "byte",
        "shortint",
        "int",
        "longint",
        "integer",
        "time",
        "shortreal",
        "real",
        "realtime",
        "string",
        "chandle",
        "event",
        "void",
    ] {
        let invalid = format!("{datatype} [3:0]");
        for source in [
            format!("module M; {invalid} x; endmodule"),
            format!("typedef {invalid} T;"),
            format!("typedef struct packed {{ {invalid} x; }} T;"),
            format!("module M #(parameter type T={invalid}); endmodule"),
            format!("module M; function {invalid} f(); endfunction endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-type.sv")).is_err(),
                "{source}"
            );
        }
    }
    for datatype in [
        "shortreal",
        "real",
        "realtime",
        "string",
        "chandle",
        "event",
        "void",
    ] {
        for signing in ["signed", "unsigned"] {
            let source = format!("typedef struct {{ {datatype} {signing} x; }} T;");
            assert!(
                Declarations::parse(&source, Path::new("invalid-type.sv")).is_err(),
                "{source}"
            );
        }
    }
}

#[test]
fn builtin_type_grammar_keeps_signing_vectors_and_unpacked_declarators() {
    for datatype in ["byte", "shortint", "int", "longint", "integer", "time"] {
        for signing in ["", "signed", "unsigned"] {
            parse(&format!("module M; {datatype} {signing} x[3:0]; endmodule"));
            parse(&format!("typedef struct {{ {datatype} {signing} x; }} T;"));
        }
    }
    for datatype in ["bit", "logic", "reg"] {
        for signing in ["", "signed", "unsigned"] {
            parse(&format!("typedef {datatype} {signing} [3:0][1:0] T;"));
            parse(&format!("typedef {datatype} {signing} [] T;"));
        }
    }
    for datatype in [
        "shortreal",
        "real",
        "realtime",
        "string",
        "chandle",
        "event",
    ] {
        parse(&format!("module M; {datatype} x[3:0]; endmodule"));
        parse(&format!("typedef struct {{ {datatype} x[3:0]; }} T;"));
    }
    parse("module M; function void f(); endfunction endmodule");
}

#[test]
fn malformed_attribute_lists_and_values_are_not_opaque_acceptance() {
    for attribute in [
        "(* *)",
        "(* , keep *)",
        "(* keep, *)",
        "(* keep other *)",
        "(* keep = *)",
        "(* keep = 1 + *)",
        "(* keep = (1 *)",
        "(* keep = 1; other = 2 *)",
        "(* keep = 1, = 2 *)",
        "(* keep = (x = 1) *)",
        "(* keep = x++ *)",
        "(* keep = 1 + (* nested *) 2 *)",
    ] {
        for source in [
            format!("{attribute} module M; endmodule"),
            format!("module M; {attribute} logic x; endmodule"),
            format!("module M; initial {attribute} x=1; endmodule"),
            format!("typedef struct {{ {attribute} int x; }} T;"),
            format!("module M #(parameter P=1 + {attribute} 2); endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-attribute.sv")).is_err(),
                "{source}"
            );
        }
    }
}

#[test]
fn attributes_keep_lists_symbols_strings_and_operator_placement() {
    let attribute = r#"(* flag, name="value", value=1+(2*3), symbol=unknown, escaped=\identifier.with.dots  *) (* again *)"#;
    for source in [
        format!("{attribute} module M; endmodule"),
        format!("module M; {attribute} logic x; endmodule"),
        format!("module M; initial {attribute} x=1; endmodule"),
        format!("typedef struct {{ {attribute} int x; }} T;"),
        format!("module M #(parameter P=1 + {attribute} 2); endmodule"),
    ] {
        let syntax = parse(&source);
        let values = syntax
            .attribute_values()
            .iter()
            .map(|&range| syntax.token_text(range))
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            [r#""value""#, "1+(2*3)", "unknown", r"\identifier.with.dots"]
        );
    }
}

#[test]
fn repeated_expressions_keep_operand_ranges_with_and_without_attributes() {
    let syntax = parse(
        "module M; initial begin
           x = a + (* attr = 1 *) b * c;
           y = x inside {1, [2:4]};
           z = a inside (* set_attr *) {7};
           w = b + c;
         end endmodule",
    );
    let right = syntax
        .expressions
        .iter()
        .filter_map(|e| match &e.kind {
            ExprKind::Binary { right, .. } => {
                Some(syntax.token_text(syntax.expression(*right).tokens))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(right, ["c", "b * c", "{1, [2:4]}", "{7}", "c"]);
}

#[test]
fn attributed_calls_keep_the_callee_and_optional_arguments() {
    let syntax = parse(
        "module M; initial x = pkg::f (* first *) (* second=2 *) (1, 2);
         initial y = obj.f (* flag *) + 1; endmodule",
    );
    let calls: Vec<_> = syntax
        .expressions
        .iter()
        .filter_map(|expr| {
            let ExprKind::Call {
                expression,
                arguments,
            } = &expr.kind
            else {
                return None;
            };
            Some((
                syntax.token_text(syntax.expression(*expression).tokens),
                arguments.len(),
            ))
        })
        .collect();
    assert_eq!(calls, [("pkg::f".into(), 2), ("obj.f".into(), 0)]);
    for callee in ["1", "$time", "f()"] {
        let source = format!("module M; initial x = {callee} (* flag *); endmodule");
        assert!(Declarations::parse(&source, Path::new("invalid-call.sv")).is_err());
    }
}

#[test]
fn deeply_grouped_attribute_values_use_the_expression_worklist() {
    let value = format!("{}1{}", "(".repeat(10_000), ")".repeat(10_000));
    let syntax = parse(&format!("(* keep={value} *) module M; endmodule"));
    drop(syntax.clone());
    drop(syntax);
}

#[test]
fn datatype_contexts_reject_general_dimension_and_signing_grammar() {
    for datatype in [
        "logic [4]",
        "logic [*]",
        "logic [$]",
        "logic [0+:4]",
        "T signed",
        "type(x) unsigned",
        "type(x) [3:0]",
        "enum {A} signed",
        "struct signed {int x;}",
        "struct packed {int x;} unsigned",
        "struct tagged {int x;}",
        "struct soft {int x;}",
        "union soft signed {int x;}",
        "union soft tagged {int x;}",
        "union tagged soft {int x;}",
        "struct packed {}",
        "union {}",
        "enum real {A}",
        "enum struct packed {int x;} {A}",
        "enum logic[1:0][1:0] {A}",
        "enum P::T {A}",
        "enum {A[N]}",
        "enum {A[1+1]}",
        "enum {A[(2)]}",
        "enum {A[2][3]}",
        "enum {A[1.5]}",
        "enum {A[2ns]}",
        "enum {A['1]}",
        "enum {A[-1:2]}",
    ] {
        let source = format!("typedef {datatype} Result;");
        assert!(
            Declarations::parse(&source, Path::new("invalid-type-context.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn datatype_contexts_preserve_enum_ranges_and_aggregate_qualifiers() {
    for datatype in [
        "logic [3:0]",
        "T [3:0][]",
        "type(x)",
        "struct {int x;}",
        "struct packed signed {logic[3:0] x;}",
        "union packed unsigned {int x; bit[31:0] y;}",
        "union tagged {int x; void nothing;}",
        "union soft {int x; bit y;}",
        "union soft packed signed {int x; bit y;}",
        "enum {A}",
        "enum int unsigned {A}",
        "enum logic [3:0] {A}",
        "enum T [3:0] {A}",
        "enum {A[2], B[1:3], C[4'h2], D['d2]}",
    ] {
        parse(&format!("typedef {datatype} Result;"));
    }
}

#[test]
fn reserved_keywords_cannot_supply_declaration_or_expression_identifiers() {
    for source in [
        "module module; endmodule",
        "module M; logic always; endmodule",
        "typedef logic while;",
        "module M #(parameter if=1); endmodule",
        "module M; initial x=module; endmodule",
        "package P; import module::*; endpackage",
        "(* module *) module M; endmodule",
        "module M; function int if(); endfunction endmodule",
    ] {
        assert!(
            Declarations::parse(source, Path::new("invalid-keyword.sv")).is_err(),
            "{source}"
        );
    }
}

/// A word the `begin_keywords` version does not reserve is an identifier
/// wherever an identifier may appear, not only where a declaration names
/// it (22.14): as a statement's target, an operand, a port, a net, a
/// parameter and a generate block's name.
#[test]
fn unreserved_keywords_are_identifiers_everywhere() {
    let tree = parse(
        "`begin_keywords \"1364-2005\"
module M(input bit, output reg [1:0] var);
  wire byte = bit;
  localparam string = 2;
  integer int, expect, do;
  task t; input bit; begin int = bit; end endtask
  generate for (genvar i = 0; i < 2; i = i + 1) begin : logic wire w = byte; end endgenerate
  initial begin
    var <= #2 2'b01;
    expect = int + string;
    do[1:0] = logic[1].w;
    for (int = 0; int < 2; int = int + 1) expect = expect;
  end
endmodule
`end_keywords",
    );
    assert!(
        tree.tokens
            .iter()
            .filter(|token| token.text == "\\bit")
            .all(|token| token.kind == crate::TokenKind::EscapedIdentifier)
    );
    for source in [
        "`begin_keywords \"1364-2005\" `end_keywords module M; logic bit; endmodule",
        "`begin_keywords \"1800-2005\" module M; logic bit; endmodule `end_keywords",
    ] {
        assert!(
            Declarations::parse(source, Path::new("reserved.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn keyword_directive_scopes_and_escaped_identifiers_preserve_names() {
    parse("module \\module ; logic \\always ; assign \\always =1; endmodule");
    parse("`begin_keywords \"1364-1995\" module logic; reg checker; endmodule `end_keywords");
    parse(
        "`begin_keywords \"1364-2001-noconfig\" module config; wire library; endmodule `end_keywords",
    );
    parse("`begin_keywords \"1800-2005\" module checker; logic nettype; endmodule `end_keywords");
    parse("`begin_keywords \"1800-2009\" module nettype; logic soft; endmodule `end_keywords");
    parse(
        "`begin_keywords \"1364-1995\" module logic; endmodule `begin_keywords \"1800-2005\" module checker; endmodule `end_keywords module logic; endmodule `end_keywords",
    );
    for version in [
        "1364-1995",
        "1364-2001-noconfig",
        "1364-2001",
        "1364-2005",
        "1800-2005",
        "1800-2009",
        "1800-2012",
        "1800-2017",
        "1800-2023",
    ] {
        parse(&format!(
            "`begin_keywords \"{version}\" module M; endmodule `end_keywords"
        ));
    }
    for source in [
        "`begin_keywords \"1800-2005\" module logic; endmodule `end_keywords",
        "`begin_keywords \"1800-2012\" module nettype; endmodule `end_keywords",
        "`begin_keywords \"1364-2001\" module config; endmodule `end_keywords",
        "`begin_keywords \"1364-1995\" module logic; endmodule `end_keywords module logic; endmodule",
        "`begin_keywords \"not-a-version\" module M; endmodule",
    ] {
        assert!(
            Declarations::parse(source, Path::new("invalid-keyword-scope.sv")).is_err(),
            "{source}"
        );
    }
    parse("class C; function new(); super.new(); endfunction:new endclass");
    parse("module M; initial begin x=this.x; y=super.x; z=a.and(); q=a.unique(); end endmodule");
}

#[test]
fn bare_identifiers_are_not_source_or_module_declarations() {
    parse("var source_value; module M; var value; initial begin var local_value; end endmodule");
    for source in [
        "bogus;",
        "\\bogus ;",
        "module M; nonsense; endmodule",
        "package P; nonsense; endpackage",
        "module M; if(1) begin:g nonsense; end endmodule",
    ] {
        assert!(
            Declarations::parse(source, Path::new("invalid-bare-declaration.sv")).is_err(),
            "{source}"
        );
    }
    parse("class C; typedef int T; T value; endclass module M; endmodule");
    parse("module M; checker C; T value; endchecker endmodule");
    parse("typedef int T; T value; module M; T x; endmodule");
}

#[test]
fn constant_grammar_operands_exclude_assignment_and_increment_operators() {
    for expression in [
        "(x=1)",
        "++x",
        "x++",
        "1+(x+=2)",
        "1 ? x++ : 2",
        "'{(x=1)}",
        "{x++}",
        "int'(x++)",
    ] {
        for source in [
            format!("module M #(parameter P={expression}); endmodule"),
            format!("module M; localparam P={expression}; endmodule"),
            format!("typedef logic [{expression}:0] T;"),
            format!("typedef enum {{A={expression}}} T;"),
            format!("(* keep={expression} *) module M; endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-constant-operator.sv")).is_err(),
                "{source}"
            );
        }
    }
    // The grammar of call arguments/type references remains ordinary expression,
    // independent of later constant evaluation or unsupported-feature checks.
    parse("module M #(parameter P=f(x++), Q=$bits((x=1)), R=type(x++)); endmodule");
    parse("(* keep=$bits((x=1)) *) module M; endmodule");
    parse("module M; initial begin x++; x=(y=1); end endmodule");
    parse("module M; Child #(.P((x=1))) child(); endmodule");
}

#[test]
fn class_headers_validate_names_parameters_and_inheritance_without_rejecting_unused_classes() {
    for header in [
        "class C",
        "virtual class C",
        "class automatic C",
        "class static C",
        "class C#(parameter N=3, type T=logic[2:0])",
        "class C extends P::Base#(.N(3))() implements P::I#(3), J",
        "class C extends Base(1, .x(2))",
        "interface class I#(type T=int) extends P::Base#(T), Other",
    ] {
        parse(&format!("{header}; endclass module M; endmodule"));
        parse(&format!("module M; {header}; endclass endmodule"));
    }
    for header in [
        "class",
        "class module",
        "class C extends",
        "class C extends int",
        "class C extends Base[3:0]",
        "class C implements",
        "class C implements int",
        "class C implements I,",
        "class C#(parameter N=)",
        "class C extends Base(1, .x()) implements I,",
        "interface class I extends A()",
    ] {
        for source in [
            format!("{header}; endclass module M; endmodule"),
            format!("module M; {header}; endclass endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-class-header.sv")).is_err(),
                "{source}"
            );
        }
    }
}

#[test]
fn numeric_literal_grammar_rejects_invalid_digits_and_empty_based_values() {
    for literal in [
        "8'hxyz", "2'b2", "8'o8", "8'd12x", "'h", "'sh", "'d_1", "8'b_1", "8'dxx", "8'dx1", "0'h1",
        "01'h1", "1e3ns",
    ] {
        let source = format!("module M #(parameter P={literal}); endmodule");
        assert!(
            Declarations::parse(&source, Path::new("invalid-number.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn numeric_literal_grammar_keeps_integer_real_time_and_macro_base_spellings() {
    for literal in [
        "0",
        "01",
        "1_000",
        "1_",
        "8'hff",
        "8 'h ff",
        "'shff",
        "8'sB 1x_z?",
        "'d x___",
        "'dx",
        "'dz",
        "'d?",
        "'b10?x",
        "'0",
        "'1",
        "'X",
        "'Z",
        "1.25",
        "1.2e-3",
        "1E+3",
        "1_2.3_4E5_6",
        "1ns",
        "1.25ns",
    ] {
        parse(&format!("module M #(parameter P={literal}); endmodule"));
    }
    parse("`define BASE 'h ff\nmodule M #(parameter P=8 `BASE); endmodule");
    for (definitions, literal) in [
        ("`define W 4", "5'd`W"),
        ("`define V ff", "8'h`V"),
        ("`define V 1x", "'sb`V"),
        ("`define V 0f", "8'h`V"),
    ] {
        parse(&format!(
            "{definitions}\nmodule M #(parameter P={literal}); endmodule"
        ));
    }
}

#[test]
fn expression_statements_require_calls_or_incdec_with_lvalues() {
    for statement in [
        "3;",
        "1+2;",
        "(f());",
        "f()();",
        "f[0];",
        "void'(3);",
        "int'(f());",
        "this;",
        "++3;",
        "3++;",
        "f()++;",
        "++(x+1);",
    ] {
        let source = format!("module M; initial {statement} endmodule");
        assert!(
            Declarations::parse(&source, Path::new("invalid-expression-statement.sv")).is_err(),
            "{source}"
        );
    }
    for statement in [
        "f;",
        "f();",
        "$finish;",
        "$display(\"x\");",
        "obj.f;",
        "obj[0].f();",
        "f().method();",
        "super.new();",
        "x++;",
        "++x;",
        "void'(f());",
        "void'(f);",
    ] {
        parse(&format!("module M; initial {statement} endmodule"));
    }
    for expression in ["++3", "3++", "f()++"] {
        let source = format!("module M; assign x={expression}; endmodule");
        assert!(
            Declarations::parse(&source, Path::new("invalid-incdec-lvalue.sv")).is_err(),
            "{source}"
        );
    }
}

#[test]
fn unknown_identifier_declarations_cannot_use_the_balanced_item_scanner() {
    for declaration in [
        "nonsense + ;",
        "nonsense();",
        "nonsense = 1;",
        "nonsense . field;",
        "\\nonsense + ;",
    ] {
        for source in [
            declaration.to_owned(),
            format!("module M; {declaration} endmodule"),
            format!("package P; {declaration} endpackage"),
            format!("module M; if(1) begin:g {declaration} end endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-unknown-item.sv")).is_err(),
                "{source}"
            );
        }
    }
    parse(
        "typedef int T; T value; module M; T x; Other child(); if(1) begin:g Other child(); end endmodule",
    );
}

#[test]
fn compiler_directive_operands_validate_values_without_consuming_following_source() {
    for net in [
        "wire", "tri", "tri0", "tri1", "wand", "triand", "wor", "trior", "trireg", "uwire", "none",
    ] {
        parse(&format!("`default_nettype {net} module M; endmodule"));
    }
    for pull in ["pull0", "pull1"] {
        parse(&format!(
            "`unconnected_drive {pull} module M; endmodule `nounconnected_drive"
        ));
    }
    for directive in [
        "`default_nettype nonsense",
        "`default_nettype 1",
        "`default_nettype \"wire\"",
        "`default_nettype",
        "`unconnected_drive nonsense",
        "`unconnected_drive tri0",
        "`unconnected_drive",
    ] {
        assert!(
            Declarations::parse(
                &format!("{directive}\nmodule M; endmodule"),
                Path::new("invalid-directive-value.sv")
            )
            .is_err(),
            "{directive}"
        );
    }
}

#[test]
fn declaration_dimensions_distinguish_variable_arrays_from_unpacked_constant_shapes() {
    for dimension in ["[0+:4]", "[x++]", "[(x=1)]", "[$:x++]"] {
        for source in [
            format!("typedef int T{dimension};"),
            format!("typedef struct {{ int x{dimension}; }} T;"),
            format!("module M; int x{dimension}; endmodule"),
            format!("module M; function int f(input int x{dimension}); endfunction endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-variable-dimension.sv")).is_err(),
                "{source}"
            );
        }
    }
    for dimension in ["[]", "[*]", "[$]", "[int]", "[$:3]"] {
        for source in [
            format!("module M #(parameter P{dimension}=1); endmodule"),
            format!("module M; wire w{dimension}; endmodule"),
            format!("module M; Other child{dimension}(); endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-unpacked-dimension.sv")).is_err(),
                "{source}"
            );
        }
        parse(&format!("typedef int T{dimension};"));
    }
    parse(
        "module M #(parameter P[2][3:0]='{default:0}); wire w[2]; Other child[3:0](); initial y=x[0+:4]; endmodule",
    );
}

#[test]
fn constructed_declarations_validate_types_dimensions_and_allocation_operands() {
    for declaration in [
        "int a[]=new[+];",
        "int a[]=new[];",
        "int a[]=new[2:0];",
        "int a[]=new[2](1,2);",
        "C x=new(+);",
        "C x=new other+;",
        "int a[0+:4][];",
        "int [3:0] a[];",
    ] {
        for source in [
            format!("module M; {declaration} endmodule"),
            format!("module M; initial begin {declaration} end endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-constructed-declaration.sv"))
                    .is_err(),
                "{source}"
            );
        }
    }
    for declaration in [
        "int a[];",
        "int a[]=new[2];",
        "int a[]=new[2](old_array);",
        "C x=new;",
        "C x=new();",
        "C x=new(1,.x(2));",
        "C x=new old_object;",
        "C x=P::C::new();",
    ] {
        let syntax = parse(&format!("module M; {declaration} endmodule"));
        assert!(
            matches!(syntax.data_declarations[0], DataDeclaration::Constructed(_)),
            "{declaration}"
        );
    }
}

#[test]
fn class_properties_retain_constructed_declarations_and_initializers() {
    let syntax = parse(
        "module M; class Cell; endclass class Store; int data[] = new[2]; int q[$], map[string]; Cell child = new; endclass endmodule",
    );
    let properties = &syntax.classes[1].properties;
    let names = properties
        .iter()
        .flat_map(|property| &property.declaration.variables)
        .map(|variable| variable.name.spelling.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["data", "q", "map", "child"]);
    let data = &properties[0].declaration.variables[0];
    assert!(matches!(data.dimensions[0].kind, DimensionKind::Unsized));
    assert!(matches!(
        syntax.expression(data.value.unwrap()).kind,
        ExprKind::Select { .. }
    ));
    assert!(properties[2].declaration.variables[0].value.is_some());
}

#[test]
fn class_property_payloads_validate_while_opaque_nonproperty_items_keep_boundaries() {
    let members = "rand protected int x=1; static const int y=2; const protected static int z=3; C object=new old_object; int data[]=new[2]; constraint c { x > 0; } int after_constraint=1; extern constraint forward; nettype int N with resolver; covergroup cg; coverpoint x; endgroup int after_covergroup=2; virtual function int f(); return x; endfunction extern function int g(); function new(); super.new(); endfunction";
    parse(&format!("class C; {members} endclass module M; endmodule"));
    parse(&format!("module M; class C; {members} endclass endmodule"));
    for declaration in [
        "int x=+;",
        "logic[3] x;",
        "C object=new(+);",
        "invalid;",
        "T x[x++];",
        "(* keep=1+ *) int x;",
        "constraint c { x > 0; } int x=+;",
        "signed [3:0] x;",
    ] {
        for source in [
            format!("class C; {declaration} endclass module M; endmodule"),
            format!("module M; class C; {declaration} endclass endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-class-property.sv")).is_err(),
                "{source}"
            );
        }
    }
}

#[test]
fn solve_before_keeps_its_ordered_variables() {
    let tree = parse(
        "class C; rand int a, b; rand byte q[$]; constraint c { solve a, q.size() before b; a < b; } endclass",
    );
    let expressions = tree.classes[0].constraints[0].expressions.as_ref().unwrap();
    assert_eq!(expressions.len(), 2);
    let ExprKind::SolveBefore { before, after } = &tree.expression(expressions[0]).kind else {
        panic!("a solve before");
    };
    assert_eq!((before.len(), after.len()), (2, 1));
}

#[test]
fn constraint_declarations_validate_control_sets_ranges_and_prototypes() {
    for declaration in [
        "constraint c;",
        "extern constraint c;",
        "pure static constraint c;",
        "static constraint c {}",
        "constraint c { solve this.x, y[0] before z; soft x inside {[0:3],7}; unique {x,y[0],[1:3]}; disable soft this.x; }",
        "constraint c { x dist {1:=2, [2:4]:/3}; if(x) {y>0; z<3;} else y==0; foreach(this.array[i,]) array[i]>0; }",
        "constraint c { x -> { y>0; if(z) q>0; } a <-> b; a -> b -> c; soft a -> b; }",
    ] {
        parse(&format!(
            "class C; {declaration} int after=1; endclass module M; endmodule"
        ));
        parse(&format!(
            "module M; class C; {declaration} int after=1; endclass endmodule"
        ));
    }
    for declaration in [
        "constraint c {x==;}",
        "constraint c {solve x before ;}",
        "constraint c {solve x+1 before y;}",
        "constraint c {unique {};}",
        "constraint c {unique {[1]};}",
        "constraint c {x dist {};}",
        "constraint c {x dist {1:=};}",
        "constraint c {disable x;}",
        "constraint c {if() x;}",
        "constraint c {x -> {y+;}}",
        "constraint c {foreach(a[i+1]) x;}",
        "extern constraint c {}",
        "constraint c {if(x) {solve a before b;}}",
        "constraint c {;}",
        "constraint c {x dist {1,};}",
    ] {
        for source in [
            format!("class C; {declaration} endclass module M; endmodule"),
            format!("module M; class C; {declaration} endclass endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-constraint.sv")).is_err(),
                "{source}"
            );
        }
    }
}

#[test]
fn deep_constraint_sets_and_conditionals_use_native_worklists() {
    parse("class C; constraint c { `default_nettype none x>0; } endclass module M; endmodule");

    let depth = 10_000;
    for body in [
        format!("{}x>0;{}", "if(x){".repeat(depth), "}".repeat(depth)),
        format!("{}x>0;", "x -> ".repeat(depth)),
    ] {
        let syntax = parse(&format!(
            "class C; constraint c {{{body}}} endclass module M; endmodule"
        ));
        drop(syntax.clone());
    }
    parse("class C; function void f(); foreach(this.super.array[i]) x++; endfunction endclass");
}

#[test]
fn checker_formal_prefixes_validate_names_types_dimensions_and_directions() {
    for header in [
        "checker C",
        "checker C()",
        "checker C(input logic a=1, output bit b)",
        "checker C(a, input signed[3:0] b, P::T x[3])",
        "checker C(input property p=a |-> ##1 b, sequence s=(a ##1 b), untyped x=posedge clk)",
    ] {
        parse(&format!("{header}; endchecker module M; endmodule"));
        parse(&format!("module M; {header}; endchecker endmodule"));
    }
    for header in [
        "checker C(input +)",
        "checker C(input int)",
        "checker C(,)",
        "checker C(input logic a,)",
        "checker C(inout logic a)",
        "checker C(ref int a)",
        "checker C(input logic a=)",
        "checker C(input logic a[0+:4])",
        "checker C(input int[3:0] a)",
        "checker C(input logic a=(1])",
        "checker C(input logic a=1;)",
    ] {
        for source in [
            format!("{header}; endchecker module M; endmodule"),
            format!("module M; {header}; endchecker endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-checker-formal.sv")).is_err(),
                "{source}"
            );
        }
    }
}

/// The items of a covergroup are typed nodes of its declaration (IEEE
/// 1800-2023 19.3); a function of a cross body is no subroutine of the
/// scope around the covergroup.
#[test]
fn covergroup_headers_and_items_parse_without_leaking_cross_body_functions() {
    for (coverage, items) in [
        ("covergroup cg; coverpoint x; endgroup", vec!["coverpoint"]),
        (
            "covergroup cg; option: coverpoint x; type_option: cross a,b; endgroup",
            vec!["coverpoint option", "cross type_option"],
        ),
        (
            "covergroup cg(input int x) @(posedge clk or negedge rst); option.per_instance=1; type_option.weight=2; cp: coverpoint x iff(enable) { bins b[]={0,[1:3]}; bins transition=(1=>2[*3]); } cx: cross cp,other iff(enable) { bins all=binsof(cp) intersect {0}; function int helper(); typedef int T; return 1; endfunction } endgroup:cg",
            vec![
                "option per_instance",
                "type_option weight",
                "coverpoint cp",
                "cross cx",
            ],
        ),
        (
            "covergroup cg with function sample(input int x); logic[3:0] cp: coverpoint x; endgroup",
            vec!["coverpoint cp"],
        ),
        ("covergroup cg @P::cb; cross a,b; endgroup", vec!["cross"]),
        (
            "covergroup cg @@(begin M.task_name or end P::C::f); coverpoint x; endgroup",
            vec!["coverpoint"],
        ),
    ] {
        let label = |label: &Option<Name>| {
            label
                .as_ref()
                .map_or(String::new(), |label| format!(" {}", label.value()))
        };
        for source in [
            format!(
                "class C; {coverage} endclass function int global_f(); return 1; endfunction module M; endmodule"
            ),
            format!("module M; class C; {coverage} endclass endmodule"),
        ] {
            let source = parse(&source);
            let [covergroup] = source.covergroups.as_slice() else {
                panic!("{coverage}")
            };
            assert_eq!(covergroup.name.value(), "cg", "{coverage}");
            assert_eq!(
                source.classes[0].covergroups,
                [CovergroupId(0)],
                "{coverage}"
            );
            let parsed = covergroup
                .items
                .iter()
                .map(|item| match item {
                    CoverageItem::Option(option) => format!(
                        "{} {}",
                        if option.type_option {
                            "type_option"
                        } else {
                            "option"
                        },
                        option.member.value()
                    ),
                    CoverageItem::Coverpoint(point) => {
                        format!("coverpoint{}", label(&point.label))
                    }
                    CoverageItem::Cross(cross) => format!("cross{}", label(&cross.label)),
                })
                .collect::<Vec<_>>();
            assert_eq!(parsed, items, "{coverage}");
            // The function of the cross body is none of the scope's.
            let subroutines = source
                .subroutines
                .iter()
                .map(|subroutine| subroutine.name.value())
                .collect::<Vec<_>>();
            assert!(
                subroutines.is_empty() || subroutines == ["global_f"],
                "{coverage}"
            );
        }
        let source = parse(&format!(
            "class C; {coverage} endclass function int global_f(); return 1; endfunction module M; endmodule"
        ));
        assert_eq!(source.subroutines.len(), 1, "{coverage}");
    }
    for coverage in [
        "covergroup ; endgroup",
        "covergroup cg with function wrong(); endgroup",
        "covergroup cg @(*); endgroup",
        "covergroup cg; coverpoint ; endgroup",
        "covergroup cg; cp: coverpoint x+; endgroup",
        "covergroup cg; cross x; endgroup",
        "covergroup cg; coverpoint x iff(); endgroup",
        "covergroup cg; option.weight=; endgroup",
        "covergroup cg; type_option.weight=x++; endgroup",
        "covergroup cg; logic[3] cp:coverpoint x; endgroup",
        "covergroup cg @@(begin); endgroup",
        "covergroup cg; nonsense; endgroup",
    ] {
        for source in [
            format!("{coverage} module M; endmodule"),
            format!("module M; class C; {coverage} endclass endmodule"),
        ] {
            assert!(
                Declarations::parse(&source, Path::new("invalid-coverage-prefix.sv")).is_err(),
                "{source}"
            );
        }
    }
}

#[test]
fn class_header_defaults_keep_captured_native_ownership() {
    for source in [
        "class C#(parameter P=3, type T=int); localparam Q=P+1; endclass module M; endmodule",
        "module M; class C#(parameter P=3, type T=int); localparam Q=P+1; endclass endmodule",
    ] {
        let syntax = parse(source);
        let class = if let SourceItemKind::Declaration(id) = syntax.source_items[0].kind {
            id
        } else {
            syntax.units[0].items[0]
        };
        let BodyItemKind::Unconverted { items, .. } = &syntax.body_item(class).kind else {
            panic!("class owner missing")
        };
        let BodyItemKind::Parameter(header) = syntax.body_item(items[0]).kind else {
            panic!("header parameter owner missing")
        };
        let header = syntax.parameter_declaration(header);
        assert_eq!(header.parameters.len(), 2);
        assert_eq!(header.parameters[0].name.value(), "P");
        assert!(matches!(
            header.parameters[0].kind,
            ParameterKind::Value {
                default: Some(_),
                ..
            }
        ));
        assert_eq!(syntax.units[0].parameters, None);
        assert_eq!(items.len(), 2);
        // The class records its parameter port list and body parameters.
        let class = &syntax.classes[0];
        let BodyItemKind::Parameter(body) = syntax.body_item(items[1]).kind else {
            panic!("body parameter owner missing")
        };
        assert!(
            matches!(class.parameter_ports, Some(id) if syntax.parameter_declaration(id) == header)
        );
        assert_eq!(class.parameters, [body]);
        assert!(class.type_aliases.is_empty());
    }
}

#[test]
fn class_body_typedefs_and_parameters_belong_to_their_class() {
    for source in [
        "class C; typedef int count_t; parameter int N = 2; function int f(); localparam L = 1; return L; endfunction endclass module M; endmodule",
        "module M; class C; typedef int count_t; parameter int N = 2; function int f(); localparam L = 1; return L; endfunction endclass endmodule",
    ] {
        let syntax = parse(source);
        let class = &syntax.classes[0];
        assert_eq!(class.parameter_ports, None);
        assert_eq!(class.type_aliases.len(), 1);
        assert_eq!(
            syntax.type_alias(class.type_aliases[0]).name.value(),
            "count_t"
        );
        // A parameter of a method is not one of the class.
        assert_eq!(class.parameters.len(), 1);
        assert_eq!(
            syntax.parameter_declaration(class.parameters[0]).parameters[0]
                .name
                .value(),
            "N"
        );
    }
}

#[test]
fn constructed_declarations_retain_ordinary_sibling_operands() {
    let syntax = parse(
        "module M; int dynamic_array[]=new[2],ordinary=3; initial begin int local_array[]=new[4],local_value=7; end endmodule",
    );
    let DataDeclaration::Constructed(body) = &syntax.data_declarations[0] else {
        panic!()
    };
    assert_eq!(
        body.variables
            .iter()
            .map(|variable| variable.name.spelling.as_str())
            .collect::<Vec<_>>(),
        ["dynamic_array", "ordinary"]
    );
    assert!(
        matches!(&syntax.expression(body.variables[1].value.unwrap()).kind,ExprKind::Literal(value) if value=="3")
    );
    let local = syntax
        .statements
        .iter()
        .find_map(|statement| match &statement.kind {
            StatementKind::Declaration(LocalDeclaration::Constructed(local)) => Some(local),
            _ => None,
        })
        .unwrap();
    assert_eq!(local.variables[1].name.spelling, "local_value");
    assert!(
        matches!(&syntax.expression(local.variables[1].value.unwrap()).kind,ExprKind::Literal(value) if value=="7")
    );
}

#[test]
fn parameter_identity_survives_owner_metadata_clones_and_distinguishes_namesakes() {
    let syntax = parse(
        "module A #(parameter type T, parameter P=1); localparam Q=2; endmodule module B #(parameter type T); localparam Q=3; endmodule",
    );
    let mut ids = fxhash::FxHashSet::default();
    for unit in &syntax.units {
        for parameter in unit.parameters.iter().flatten() {
            assert!(ids.insert(parameter.id));
        }
        for parameter in &unit.body_parameters {
            assert!(ids.insert(parameter.id));
            let owned = syntax
                .parameter_declarations
                .iter()
                .flat_map(|declaration| &declaration.parameters)
                .find(|owned| owned.id == parameter.id)
                .unwrap();
            assert_eq!(owned, parameter);
        }
    }
    assert_eq!(ids.len(), 5);
}

#[test]
fn resetall_is_only_legal_outside_design_elements() {
    assert!(
        Declarations::parse(
            "`resetall\nmodule M; endmodule\n`resetall",
            Path::new("reset.sv")
        )
        .is_ok()
    );
    assert!(Declarations::parse("module M; `resetall\nendmodule", Path::new("reset.sv")).is_err());
}

#[test]
fn based_literal_expression_values_are_compact_without_losing_source_tokens() {
    let native = parse("`define W 4\nmodule M; initial x=5'd`W; endmodule");
    assert!(
        native.expressions.iter().any(
            |expression| matches!(&expression.kind, ExprKind::Literal(text) if text == "5'd4")
        )
    );
    for (authored, value) in [("'h x", "'hx"), ("8'd 6", "8'd6"), ("4 'h f", "4'hf")] {
        let source = format!("module M; initial x={authored}; endmodule");
        let native = parse(&source);
        assert!(native.expressions.iter().any(
            |expression| matches!(&expression.kind, ExprKind::Literal(text) if text == value)
        ));
        assert_eq!(
            native
                .tokens
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>(),
            source
        );
    }
}

#[test]
fn specparam_retains_its_body_item_boundary() {
    let native = parse("module M; specparam delay=50; endmodule");
    let BodyItemKind::Parameter(id) = native.body_item(native.units[0].items[0]).kind else {
        panic!("expected a parameter declaration");
    };
    let declaration = native.parameter_declaration(id);
    assert!(declaration.specparam);
    assert_eq!(declaration.parameters[0].name.value(), "delay");
}

#[test]
fn full_module_path_keeps_the_authored_terminal_lists() {
    let native =
        parse("module M; specify if (en) (a, b, c *> y, z) = (2, 3); endspecify endmodule");
    let BodyItemKind::Specify(block) = &native.body_item(native.units[0].items[0]).kind else {
        panic!("expected a specify block");
    };
    let [path] = block.paths.as_slice() else {
        panic!("expected a single declaration");
    };
    assert!(matches!(path.condition, ModulePathCondition::If(_)));
    assert_eq!(
        path.sources
            .iter()
            .map(|terminal| terminal.name.value())
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    assert_eq!(
        path.destinations
            .iter()
            .map(|terminal| terminal.name.value())
            .collect::<Vec<_>>(),
        ["y", "z"]
    );
    assert_eq!(path.delays.len(), 2);
}

#[test]
fn path_terminal_selections_preserve_the_connection_operator() {
    let native = parse(
        "module M; specify
         (a[3:2] => y[0:1])=1;
         (a[0], b *> y[1], z[1 +: 2])=2;
         endspecify endmodule",
    );
    let BodyItemKind::Specify(block) = &native.body_item(native.units[0].items[0]).kind else {
        panic!("expected a specify block");
    };
    let [parallel, full] = block.paths.as_slice() else {
        panic!()
    };
    assert!(parallel.parallel);
    assert!(!full.parallel);
    assert!(matches!(
        parallel.sources[0].select.as_ref().unwrap().kind,
        DimensionKind::Range { .. }
    ));
    assert!(matches!(
        full.sources[0].select.as_ref().unwrap().kind,
        DimensionKind::Index(_)
    ));
    assert!(full.sources[1].select.is_none());
    assert!(matches!(
        full.destinations[1].select.as_ref().unwrap().kind,
        DimensionKind::Indexed { .. }
    ));
}

#[test]
fn edge_sensitive_module_paths_keep_their_trigger_and_data_source() {
    let native = parse(
        "module M; specify
           if (en) (posedge c => (q +: d)) = (1,2);
           (negedge rst => (q -: 1'b1)) = 3;
           (edge c, rst *> (q, z - : en?d:alt)) = 4;
           (c => (q : d)) = 5;
           (posedge c => q) = 6;
         endspecify endmodule",
    );
    let BodyItemKind::Specify(block) = &native.body_item(native.units[0].items[0]).kind else {
        panic!("expected a specify block");
    };
    let [clk, reset, both, any, bare] = block.paths.as_slice() else {
        panic!("expected five module paths");
    };
    assert!(matches!(clk.condition, ModulePathCondition::If(_)));
    assert_eq!(both.sources.len(), 2);
    assert_eq!(both.destinations.len(), 2);
    for (path, edge, data) in [
        (clk, TimingEdge::Pos, "d"),
        (reset, TimingEdge::Neg, "1'b1"),
        (both, TimingEdge::Both, "en?d:alt"),
        (any, TimingEdge::Any, "d"),
    ] {
        assert_eq!(path.edge, edge);
        let expression = native.expression(path.data_source.unwrap());
        assert_eq!(native.token_text(expression.tokens), data);
    }
    assert_eq!(bare.edge, TimingEdge::Pos);
    assert!(bare.data_source.is_none());
}

#[test]
fn malformed_edge_sensitive_module_paths_are_errors() {
    for path in [
        "(posedge c => (q + d))",
        "(negedge c => (q -: ))",
        "(edge c => (q, z : d))",
        "ifnone (posedge c => q)",
        "ifnone (c => (q : d))",
    ] {
        let code = format!("module M; specify {path}=3; endspecify endmodule");
        assert!(
            Declarations::parse(&code, Path::new("path.sv")).is_err(),
            "{path}"
        );
    }
}

#[test]
fn simple_path_polarity_preserves_terminal_lists() {
    for path in [
        "a+=>y",
        "a-=>y",
        "a + => y",
        "a- =>y",
        "a,b + *> y",
        "a -*> y,z",
    ] {
        let native = parse(&format!(
            "module M; specify ({path})=3; endspecify endmodule"
        ));
        let BodyItemKind::Specify(block) = &native.body_item(native.units[0].items[0]).kind else {
            panic!("expected a specify block");
        };
        assert_eq!(block.paths.len(), 1, "{path}");
        assert_eq!(
            block.paths[0].sources.len(),
            1 + usize::from(path.contains(",b"))
        );
        assert_eq!(
            block.paths[0].destinations.len(),
            1 + usize::from(path.contains(",z"))
        );
    }
}

#[test]
fn module_path_lists_retain_unsupported_terminal_diagnostics() {
    for path in ["a,b.p *> y", "a *> y,z.p"] {
        let native = parse(&format!(
            "module M; specify ({path})=3; endspecify endmodule"
        ));
        let BodyItemKind::Specify(block) = &native.body_item(native.units[0].items[0]).kind else {
            panic!("expected a specify block");
        };
        assert!(block.paths.is_empty(), "{path}");
        assert!(
            block
                .unsupported
                .as_deref()
                .is_some_and(|why| why.contains("terminal")),
            "{path}"
        );
    }
}

#[test]
fn polarized_parallel_paths_require_an_intact_arrow() {
    for path in ["a += > y", "a -=/* split */> y"] {
        let code = format!("module M; specify ({path})=3; endspecify endmodule");
        let error = Declarations::parse(&code, Path::new("path.sv")).unwrap_err();
        assert_eq!(error.kind, ParseErrorKind::MalformedHeader, "{code}");
    }
}

#[test]
fn module_path_terminal_lists_require_full_connections_and_nonempty_items() {
    for path in ["a, b => y", "a => y, z", "a, *> y", "a *> y,", "a,, b *> y"] {
        let code = format!("module M; specify ({path})=3; endspecify endmodule");
        let error = Declarations::parse(&code, Path::new("path.sv")).unwrap_err();
        assert_eq!(error.kind, ParseErrorKind::MalformedHeader, "{code}");
        if path.contains("=>") {
            assert!(
                error.to_string().contains("parallel module paths"),
                "{error}"
            );
        }
    }
}

#[test]
fn module_path_delay_lists_allow_outer_parentheses_or_bare_expressions() {
    let native = parse(
        "module M(input a, output y); assign y=a; specify (a=>y)=(1+2)*3,5; endspecify endmodule",
    );
    let BodyItemKind::Specify(block) = &native.body_item(native.units[0].items[1]).kind else {
        panic!("expected a specify block");
    };
    assert_eq!(block.paths[0].delays.len(), 2);
    assert_eq!(
        native.token_text(native.expression(block.paths[0].delays[0]).tokens),
        "(1+2)*3"
    );
}

#[test]
/// A deferred assertion as a module item is an `always_comb` procedure
/// (IEEE 1800-2023 16.4.3), never a `final` one.
fn module_deferred_assertions_become_always_comb_procedures() {
    for keyword in ["assert", "assume", "cover"] {
        for deferral in ["#0", "final"] {
            let native = parse(&format!("module M; {keyword} {deferral} (1); endmodule"));
            let [procedure] = &native.procedures[..] else {
                panic!("{:?}", native.procedures)
            };
            assert_eq!(procedure.kind, ProcedureKind::AlwaysComb);
            assert!(matches!(
                &native.statement(procedure.body).kind,
                StatementKind::Assertion { keyword: k, .. } if k == keyword
            ));
        }
    }
}

#[test]
fn class_declarations_record_names_bases_properties_and_method_qualifiers() {
    for wrap in [
        ("module M;", "endmodule"),
        ("package P;", "endpackage"),
        ("", ""),
    ] {
        let syntax = parse(&format!(
            "{} virtual class B; int b; pure virtual function int f(); endclass \
             class C extends B(3); static int count = 1; local logic [3:0] x, y; \
             function new(int v); x = v; endfunction \
             virtual function int f(); return x; endfunction \
             static task t(); endtask extern function void g(); endclass:C {}",
            wrap.0, wrap.1
        ));
        let [base, class] = &syntax.classes[..] else {
            panic!("{wrap:?}: {:?}", syntax.classes)
        };
        assert_eq!(base.name.spelling, "B");
        assert!(base.virtual_class && base.base.is_none());
        assert!(base.methods[0].qualifiers.is_pure && base.methods[0].qualifiers.is_virtual);
        assert_eq!(class.name.spelling, "C");
        assert!(!class.virtual_class);
        let extends = class.base.as_ref().unwrap();
        assert_eq!(extends.arguments.as_ref().unwrap().len(), 1);
        assert_eq!(class.properties.len(), 2);
        assert!(class.properties[0].qualifiers.is_static);
        assert!(class.properties[1].qualifiers.local);
        assert_eq!(class.properties[1].declaration.variables.len(), 2);
        let methods: Vec<_> = class
            .methods
            .iter()
            .map(|method| {
                let subroutine = syntax.subroutine(method.subroutine);
                (subroutine.name.spelling.as_str(), method.qualifiers)
            })
            .collect();
        assert_eq!(methods.len(), 4);
        assert_eq!(methods[0].0, "new");
        assert!(methods[1].1.is_virtual && !methods[1].1.is_static);
        assert!(methods[2].1.is_static);
        assert!(methods[3].1.is_extern);
        let text = syntax.token_text(class.tokens);
        assert!(
            text.starts_with("class C") && text.ends_with("endclass"),
            "{text}"
        );
    }
}

#[test]
fn shallow_copies_are_expressions_of_their_own() {
    let syntax = parse(
        "module M; class C; endclass C a, b; initial begin b = new a; end C c = new a; C d = new; endmodule",
    );
    let copies = syntax
        .expressions
        .iter()
        .filter_map(|expression| match expression.kind {
            ExprKind::Copy(source) => Some(source),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(copies.len(), 2);
    for source in copies {
        assert!(
            matches!(&syntax.expression(source).kind, ExprKind::Name(name) if name.value() == "a")
        );
    }
}

#[test]
fn class_random_qualifiers_and_constraints_are_preserved() {
    let syntax = parse(
        "class C; rand bit x; randc bit y; extern constraint limits; endclass module M; endmodule",
    );
    let class = &syntax.classes[0];
    assert!(class.has_constraints);
    assert!(class.properties[0].qualifiers.rand);
    assert!(!class.properties[0].qualifiers.randc);
    assert!(class.properties[1].qualifiers.randc);
    assert!(!class.properties[1].qualifiers.rand);
}

#[test]
fn non_ansi_port_declarations_fold_into_the_header() {
    let syntax = parse(
        "module M(a, b, q);\n input [7:0] a;\n input wire b;\n output reg [7:0] q;\n \
         wire [7:0] a;\n always @(posedge b) q <= a;\nendmodule\n",
    );
    let unit = &syntax.units[0];
    assert_eq!(unit.port_style, PortStyle::Ansi);
    let ports: Vec<_> = unit
        .ports
        .iter()
        .map(|port| (port.direction, port.net_type.as_deref(), port.variable))
        .collect();
    assert_eq!(
        ports,
        [
            (Some(Direction::Input), Some("wire"), false),
            (Some(Direction::Input), Some("wire"), false),
            (Some(Direction::Output), None, false),
        ]
    );
    // The port declarations and the completing net declaration are gone
    // from the body.
    assert!(unit.net_declarations.is_empty());
    assert_eq!(unit.items.len(), 1);
}

#[test]
fn non_ansi_subroutine_ports_take_variable_declarations() {
    let syntax = parse(
        "module M;\n task t;\n output x;\n input signed [3:0] y;\n int x;\n \
         reg [3:0] z, y;\n x = y;\n endtask\nendmodule\n",
    );
    let task = &syntax.subroutines[0];
    let ports: Vec<_> = task
        .port_declarations
        .iter()
        .flat_map(|declaration| &declaration.ports)
        .map(|port| {
            let r#type = syntax.data_type(port.data_type);
            (
                r#type.kind.clone(),
                r#type.signed,
                r#type.packed_dimensions.len(),
            )
        })
        .collect();
    assert_eq!(
        ports,
        [
            (DataTypeKind::Builtin("int".into()), None, 0),
            (DataTypeKind::Builtin("reg".into()), Some(true), 1),
        ]
    );
    // `int x;` is gone from the body; `reg z` stays as the only declarator.
    assert_eq!(task.items.len(), 2);
    let StatementKind::Declaration(LocalDeclaration::Variables(declaration)) =
        &syntax.statement(task.items[0]).kind
    else {
        panic!()
    };
    assert_eq!(declaration.variables.len(), 1);
    assert_eq!(declaration.variables[0].name.value(), "z");
}

#[test]
fn non_ansi_subroutine_ports_take_packed_types_from_the_body() {
    let syntax = parse(
        "module M; task t; input a, b; reg signed [7:0] a, b; endtask
         function [3:0] f; input p; logic [3:0] p; f = p; endfunction endmodule",
    );
    for (subroutine, count, signed) in [
        (&syntax.subroutines[0], 2, Some(true)),
        (&syntax.subroutines[1], 1, None),
    ] {
        let ports = &subroutine.port_declarations[0].ports;
        assert_eq!(ports.len(), count);
        for port in ports {
            let ty = syntax.data_type(port.data_type);
            assert_eq!(ty.packed_dimensions.len(), 1);
            assert_eq!(ty.signed, signed);
            assert!(port.declared_type.is_none());
        }
    }
    // The module port rule in 23.2.2.1 still requires matching ranges.
    assert!(
        Declarations::parse(
            "module M(l); output l; reg [4:0] l; endmodule",
            Path::new("bad.sv")
        )
        .is_err()
    );
}

#[test]
fn non_ansi_subroutine_port_redeclarations_keep_their_rules() {
    for body in [
        // A range on the port declaration only.
        "input [7:0] l; integer l;",
        "input [7:0] l; reg l;",
        // An initializer or unpacked dimensions on the variable declaration.
        "input l; int l = 1;",
        "input l; int l [2];",
    ] {
        let code = format!("module M; task t; {body} endtask endmodule");
        assert!(
            Declarations::parse(&code, Path::new("bad.sv")).is_err(),
            "{body}"
        );
    }
    // A port declaration with a data type is complete; the variable
    // declaration stays a second declaration of the name.
    let syntax = parse("module M; task t; input int l; int l; endtask endmodule");
    assert_eq!(syntax.subroutines[0].items.len(), 1);
}

#[test]
fn port_declarations_need_a_list_of_ports() {
    for code in [
        "module M; input x; endmodule",
        "module M(input a); output b; endmodule",
        "interface I(); inout c; endinterface",
    ] {
        assert!(
            Declarations::parse(code, Path::new("bad.sv")).is_err(),
            "{code}"
        );
    }
    // A subroutine of such a design element keeps its non-ANSI formals.
    parse("module M; task t; input x; endtask endmodule");
}

#[test]
fn non_ansi_port_expressions_become_explicit_ports() {
    let syntax = parse(
        "module M(a[7:4], a[3:0], , .e({c, d}), f, f);\n input [7:0] a;\n \
         output c;\n output reg [1:0] d;\n input f;\nendmodule\n",
    );
    let unit = &syntax.units[0];
    assert_eq!(unit.port_style, PortStyle::Ansi);
    let ports: Vec<_> = unit
        .ports
        .iter()
        .map(|port| match &port.kind {
            PortKind::Explicit { name, expression } => (
                name.value().to_string(),
                expression.is_some(),
                port.direction,
            ),
            PortKind::Named(name) => (name.value().to_string(), false, port.direction),
            kind => panic!("{kind:?}"),
        })
        .collect();
    assert_eq!(
        ports,
        [
            ("%port1".into(), true, Some(Direction::Input)),
            ("%port2".into(), true, Some(Direction::Input)),
            ("%port3".into(), false, Some(Direction::Input)),
            ("e".into(), true, Some(Direction::Output)),
            ("%port5".into(), true, Some(Direction::Input)),
            ("%port6".into(), true, Some(Direction::Input)),
        ]
    );
    // The port declarations declare the objects: nets, and the variable
    // of the output of a data type (23.2.2.3).
    assert_eq!(unit.net_declarations.len(), 3);
    assert_eq!(unit.data_declarations.len(), 1);
    // The first port of an output that a port expression reads too keeps
    // its name; the ports of an input that several drive do not.
    let syntax = parse("module M(y, y[0], a, a); output [1:0] y; input a; endmodule");
    let kinds: Vec<_> = syntax.units[0]
        .ports
        .iter()
        .map(|port| matches!(port.kind, PortKind::Named(_)))
        .collect();
    assert_eq!(kinds, [true, false, false, false]);
    // An inout port expression keeps the non-ANSI form.
    let syntax = parse("module M(a, a); inout a; endmodule");
    assert_eq!(syntax.units[0].port_style, PortStyle::NonAnsi);
}

#[test]
fn ansi_and_non_ansi_ref_and_const_ref_ports() {
    let ansi = parse(
        "module M(const ref logic [7:0] a, b, input logic c, ref var int d, ref [3:0] e); endmodule",
    );
    let ports = &ansi.units[0].ports;
    assert_eq!(ports.len(), 5);
    assert_eq!(
        ports
            .iter()
            .map(|p| (p.direction, p.constant, p.variable))
            .collect::<Vec<_>>(),
        vec![
            (Some(Direction::Ref), true, false),
            (Some(Direction::Ref), true, false),
            (Some(Direction::Input), false, false),
            (Some(Direction::Ref), false, true),
            (Some(Direction::Ref), false, false),
        ]
    );

    let non_ansi = parse(
        "module M(a, b, c, d);
            const ref logic [7:0] a;
            ref int b;
            ref [3:0] c;
            logic [3:0] c;
            ref d;
            int d;
        endmodule",
    );
    let unit = &non_ansi.units[0];
    assert_eq!(unit.port_style, PortStyle::Ansi);
    assert_eq!(unit.ports.len(), 4);
    assert_eq!(
        unit.ports
            .iter()
            .map(|p| (p.direction, p.constant))
            .collect::<Vec<_>>(),
        vec![
            (Some(Direction::Ref), true),
            (Some(Direction::Ref), false),
            (Some(Direction::Ref), false),
            (Some(Direction::Ref), false),
        ]
    );

    for bad in [
        "module M(ref wire a); endmodule",
        "module M(const ref wire a); endmodule",
        "module M(a); ref wire a; endmodule",
        "module M(a); const ref wire a; endmodule",
        "module M(a); ref a; wire a; endmodule",
        "module M(const int a); endmodule",
    ] {
        assert!(
            Declarations::parse(bad, Path::new("bad.sv")).is_err(),
            "expected parse failure for: {bad}"
        );
    }
}

#[test]
fn array_method_with_expressions_parse_in_values_and_statements() {
    parse(
        "module M; int a[3], q[$]; initial begin
         q = a.find(i) with ((i > 0) && check(i));
         q = a.find with (item inside {[1:3]}).unique;
         a.sort() with (item);
         a.rsort with (-item);
         q = a.find(i, position) with (position() == 1);
         q = a.find(, position) with (position() == 1);
         void'(a.find() with (item > 0));
         q = a.find with (item > 0)[0];
         end endmodule",
    );
}

#[test]
fn array_method_with_preserves_iterator_predicate_and_chaining() {
    let syntax = parse("module M; initial q = a.find(i) with (i > 0).unique; endmodule");
    let (id, expression, predicate) = syntax
        .expressions
        .iter()
        .enumerate()
        .find_map(|(id, node)| {
            if let ExprKind::ArrayMethodWith {
                expression,
                predicate,
            } = node.kind
            {
                Some((ExprId(id), expression, predicate))
            } else {
                None
            }
        })
        .unwrap();
    let ExprKind::Call {
        expression: method,
        arguments,
    } = &syntax.expression(expression).kind
    else {
        panic!()
    };
    assert!(
        matches!(&syntax.expression(*method).kind, ExprKind::Member { name, .. } if name.spelling == "find")
    );
    assert!(
        matches!(&syntax.expression(arguments[0].value.unwrap()).kind, ExprKind::Name(name) if name.spelling == "i")
    );
    assert!(
        matches!(&syntax.expression(predicate).kind, ExprKind::Binary { operator, .. } if operator == ">")
    );
    assert_eq!(
        syntax.token_text(syntax.expression(id).tokens),
        "a.find(i) with (i > 0)"
    );
    assert!(syntax.expressions.iter().any(|node| matches!(&node.kind, ExprKind::Member { expression, name, .. } if *expression == id && name.spelling == "unique")));
}

#[test]
fn malformed_array_method_with_is_rejected() {
    for expression in [
        "a.find with ()",
        "a.find with (item > 0",
        "f() with (item)",
        "a.find(1) with (item)",
        "a.find(i,j,k) with (item)",
        "a.find(.i(x)) with (item)",
        "a.find with (item) with (item)",
        "a.find with { item > 0; }",
    ] {
        assert!(
            Declarations::parse(
                &format!("module M; initial q = {expression}; endmodule"),
                Path::new("invalid.sv")
            )
            .is_err(),
            "{expression}"
        );
    }
}

#[test]
fn soft_constraint_arrows_associate_right_to_left() {
    let tree = parse(
        "class C; rand bit a, b, c; constraint k { soft a <-> b -> c; soft a -> b <-> c; } endclass",
    );
    let items = tree.classes[0].constraints[0].expressions.as_ref().unwrap();
    assert_eq!(items.len(), 2);
    for (&id, (outer, inner)) in items.iter().zip([("<->", "||"), ("||", "<->")]) {
        let ExprKind::SoftConstraint { expression } = tree.expression(id).kind else {
            panic!("a soft constraint");
        };
        let ExprKind::Binary {
            operator, right, ..
        } = &tree.expression(expression).kind
        else {
            panic!("a binary expression");
        };
        assert_eq!(operator, outer);
        assert!(matches!(&tree.expression(*right).kind,
                ExprKind::Binary { operator, .. } if operator == inner));
    }
}

#[test]
fn constraints_retain_simple_expressions_and_mark_other_forms() {
    let tree = parse(
        "class C; rand int x; constraint a { x > 0; x < 3; } constraint b { if (x) x == 1; } constraint c { soft x == 1; } constraint d { if (1) {} } endclass",
    );
    let blocks = &tree.classes[0].constraints;
    assert_eq!(blocks[0].name.spelling, "a");
    assert_eq!(blocks[0].expressions.as_ref().unwrap().len(), 2);
    let guarded = blocks[1].expressions.as_ref().unwrap();
    assert_eq!(guarded.len(), 1);
    assert!(
        matches!(&tree.expression(guarded[0]).kind, ExprKind::Binary { operator, .. } if operator == "||")
    );
    // A soft constraint and `disable soft` are retained (18.5.13).
    let soft = blocks[2].expressions.as_ref().unwrap();
    assert!(matches!(
        &tree.expression(soft[0]).kind,
        ExprKind::SoftConstraint { .. }
    ));
    assert!(blocks[3].expressions.as_ref().unwrap().is_empty());
    let tree = parse(
        "class C; rand bit p; rand int x; constraint e { p -> soft x == 1; if (p) soft x == 2; soft p -> x == 3; disable soft x; } endclass",
    );
    let retained = tree.classes[0].constraints[0].expressions.as_ref().unwrap();
    assert_eq!(retained.len(), 4);
    for &guarded in &retained[..3] {
        let ExprKind::SoftConstraint { expression } = tree.expression(guarded).kind else {
            panic!("a soft constraint");
        };
        assert!(
            matches!(&tree.expression(expression).kind, ExprKind::Binary { operator, .. } if operator == "||")
        );
    }
    assert!(matches!(
        tree.expression(retained[3]).kind,
        ExprKind::DisableSoft {
            condition: None,
            ..
        }
    ));
    // A guarded `disable soft` keeps the condition under which it applies.
    let tree = parse(
        "class C; rand bit p; rand int x; constraint e { if (p) disable soft x; p -> disable soft x; } endclass",
    );
    let retained = tree.classes[0].constraints[0].expressions.as_ref().unwrap();
    assert_eq!(retained.len(), 2);
    for &guarded in retained {
        assert!(matches!(
            tree.expression(guarded).kind,
            ExprKind::DisableSoft {
                condition: Some(_),
                ..
            }
        ));
    }
}

#[test]
fn external_constraints_track_unsupported_definitions_and_static_prototypes() {
    // An unsupported external body still defines the constraint, so a
    // second external block for it is a duplicate (18.5.1).
    assert!(
        Declarations::parse(
            "class C; rand int x; extern constraint c; endclass constraint C::c { solve x before x; } constraint C::c { x > 0; }",
            Path::new("duplicate_external.sv")
        )
        .is_err()
    );
    // A static prototype completed externally stays static, with its
    // expressions (18.5.10, 18.5.11).
    let tree = parse(
        "class C; rand int x; extern static constraint c; endclass constraint C::c { x > 0; }",
    );
    let block = &tree.classes[0].constraints[0];
    assert!(block.defined);
    assert!(block.is_static);
    assert_eq!(block.expressions.as_ref().map(Vec::len), Some(1));
}

/// A restricted constraint block keeps its identifier list, which may be
/// empty; an array method's `with (...)` stays a predicate (IEEE 1800-2023
/// 18.7, 7.12).
#[test]
fn restricted_inline_constraints_keep_their_identifier_lists() {
    let restricted = |source: &str| {
        let syntax = parse(source);
        syntax
            .expression_nodes()
            .find_map(|(_, node)| match &node.kind {
                ExprKind::RandomizeWith { restricted, .. } => {
                    Some(restricted.as_ref().map(|names| {
                        names
                            .iter()
                            .map(|name| name.value().to_owned())
                            .collect::<Vec<_>>()
                    }))
                }
                _ => None,
            })
            .expect("a randomize with")
    };
    assert_eq!(
        restricted("module M; initial ok = obj.randomize() with (x, y) { x < y; }; endmodule"),
        Some(vec!["x".to_owned(), "y".to_owned()])
    );
    assert_eq!(
        restricted("module M; initial ok = obj.randomize() with () { x < 1; }; endmodule"),
        Some(Vec::new())
    );
    assert_eq!(
        restricted("module M; initial ok = obj.randomize() with { x < 1; }; endmodule"),
        None
    );
    let syntax = parse("module M; initial n = q.sum() with (item * 2); endmodule");
    assert!(
        syntax
            .expression_nodes()
            .any(|(_, node)| matches!(node.kind, ExprKind::ArrayMethodWith { .. }))
    );
    assert!(
        Declarations::parse(
            "module M; initial ok = obj.randomize() with (x) x < 1; endmodule",
            Path::new("restricted.sv")
        )
        .is_err()
    );
}

#[test]
fn inline_constraints_retain_ownership_and_bound_nested_calls() {
    let syntax =
        parse("module M; initial obj.randomize() with { if (x) y == 1; else y == 2; }; endmodule");
    assert!(
        syntax
            .expression_nodes()
            .any(|(_, node)| matches!(&node.kind,
        ExprKind::RandomizeWith { constraints: Some(values), .. } if values.len() == 2))
    );
    let source = format!(
        "module M; initial {}1;{} endmodule",
        "obj.randomize() with { ".repeat(100),
        " };".repeat(100)
    );
    assert!(
        Declarations::parse(&source, Path::new("nested_inline.sv"))
            .unwrap_err()
            .to_string()
            .contains("inline constraint nesting limit")
    );
}

#[test]
fn virtual_method_visibility_order_preserves_class_members() {
    for qualifiers in [
        "virtual protected",
        "protected virtual",
        "virtual local",
        "local virtual",
    ] {
        let body = format!(
            "class C; {qualifiers} function int f(); return 1; endfunction {qualifiers} task t(); endtask virtual interface bus vif; int after; endclass"
        );
        for source in [
            format!("{body} module M; endmodule"),
            format!("module M; {body} endmodule"),
            format!("package P; {body} endpackage module M; endmodule"),
        ] {
            let syntax = parse(&source);
            let class = &syntax.classes[0];
            assert_eq!(class.methods.len(), 2, "{source}");
            for method in &class.methods {
                assert!(method.qualifiers.is_virtual);
                assert_eq!(
                    method.qualifiers.protected,
                    qualifiers.contains("protected")
                );
                assert_eq!(method.qualifiers.local, qualifiers.contains("local"));
            }
            assert_eq!(class.properties.len(), 2, "{source}");
            assert!(!class.properties[0].qualifiers.is_virtual);
            assert!(matches!(
                syntax
                    .data_type(class.properties[0].declaration.data_type)
                    .kind,
                DataTypeKind::VirtualInterface { .. }
            ));
        }
    }
}

#[test]
fn intra_assignment_delays_have_native_operands() {
    let syntax =
        parse("module M; bit a,b; int d; initial a = #1.25 b; initial a = #(d+1) b; endmodule");
    for (index, parenthesized) in [false, true].into_iter().enumerate() {
        let StatementKind::Assignment {
            timing_control: Some(control),
            repeat_count: None,
            ..
        } = syntax.statement(syntax.procedures[index].body).kind
        else {
            panic!()
        };
        let TimingControlKind::Delay {
            value,
            parenthesized: actual,
        } = syntax.timing_control(control).kind
        else {
            panic!()
        };
        assert_eq!(actual, parenthesized);
        assert_eq!(
            syntax.token_text(syntax.expression(value).tokens),
            if parenthesized { "(d+1)" } else { "1.25" }
        );
    }
}

#[test]
fn bare_decimal_delays_leave_based_literals_to_the_assignment_rhs() {
    let syntax = parse(
        "module M;
         initial a = #9_7 'd 3;
         initial a <= #(5 'd 3) 'h f;
         initial a = #2 5 'h f;
         endmodule",
    );
    for (procedure, (delay, rhs)) in
        syntax
            .procedures
            .iter()
            .zip([("9_7", "'d3"), ("(5 'd 3)", "'hf"), ("2", "5'hf")])
    {
        let StatementKind::Assignment {
            timing_control: Some(control),
            right,
            ..
        } = syntax.statement(procedure.body).kind
        else {
            panic!()
        };
        let TimingControlKind::Delay { value, .. } = syntax.timing_control(control).kind else {
            panic!()
        };
        assert_eq!(syntax.token_text(syntax.expression(value).tokens), delay);
        assert!(matches!(&syntax.expression(right).kind, ExprKind::Literal(value) if value == rhs));
    }
}

#[test]
fn cycle_delays_keep_the_count_separate_from_the_statement() {
    let syntax =
        parse("module M; initial begin #1; ##8 'd2 ++i; ##n; ##(n+1) begin i=1; end end endmodule");
    let controls = &syntax.timing_controls;
    assert_eq!(controls.len(), 4);
    assert_eq!(controls[0].cycle_delay(&syntax), None);
    let count = |index: usize| {
        &syntax
            .expression(controls[index].cycle_delay(&syntax).unwrap())
            .kind
    };
    assert!(matches!(count(1), ExprKind::Literal(n) if n == "8'd2"));
    assert!(matches!(count(2), ExprKind::Name(n) if n.spelling == "n"));
    assert!(matches!(count(3), ExprKind::Binary { operator, .. } if operator == "+"));
    for atom in ["##", "##()", "##1.5", "##-1", "##(n + )"] {
        let input = format!("module M; initial {atom}; endmodule");
        assert!(
            Declarations::parse(&input, Path::new("cycle.sv")).is_err(),
            "{atom}"
        );
    }
}

#[test]
fn cycle_delay_numbers_leave_an_unsized_drive_rhs() {
    let syntax = parse(
        "module M;
         initial cb.q <= ##1 'h2a;
         initial cb.q <= ##0 'd 7;
         initial cb.q <= ##2 'h3 * a;
         initial cb.q <= ##8 'd2 -1;
         initial ##8 'd2;
         endmodule",
    );
    for (procedure, (count, rhs)) in syntax.procedures.iter().zip([
        ("1", "'h2a"),
        ("0", "'d 7"),
        ("2", "'h3 * a"),
        ("8'd2", "-1"),
    ]) {
        let StatementKind::Assignment {
            right,
            timing_control: Some(control),
            ..
        } = syntax.statement(procedure.body).kind
        else {
            panic!()
        };
        let value = syntax.timing_control(control).cycle_delay(&syntax).unwrap();
        assert!(matches!(&syntax.expression(value).kind, ExprKind::Literal(n) if n == count));
        assert_eq!(syntax.token_text(syntax.expression(right).tokens), rhs);
    }
    let count = syntax.timing_controls[4].cycle_delay(&syntax).unwrap();
    assert!(matches!(&syntax.expression(count).kind, ExprKind::Literal(n) if n == "8'd2"));
}

#[test]
fn clocking_drive_cycle_delay_keeps_a_sized_integral_number() {
    let syntax = parse("module M; initial cb.q <= ##8 'd2 value; endmodule");
    let StatementKind::Assignment {
        right,
        timing_control: Some(control),
        ..
    } = syntax.statement(syntax.procedures[0].body).kind
    else {
        panic!()
    };
    assert_eq!(syntax.token_text(syntax.expression(right).tokens), "value");
    let count = syntax.timing_control(control).cycle_delay(&syntax).unwrap();
    assert!(matches!(&syntax.expression(count).kind, ExprKind::Literal(value) if value == "8'd2"));
}

#[test]
fn identifier_delays_leave_parentheses_to_the_delayed_expression() {
    // `#Tp (c) ? a : b`: the delay value is the identifier, also with a
    // package scope (IEEE 1800-2023 A.2.2.3, A.9.3), the parentheses begin
    // the conditional.
    let syntax = parse(
        "package P; parameter Tp = 1; endpackage
         module M; parameter Tp = 1; bit a, c;
         initial a <= #Tp (c) ? 1 : 0;
         initial a <= #P::Tp (c) ? 1 : 0;
         initial a <= #$unit::Tq (c) ? 1 : 0;
         endmodule",
    );
    for (index, delay) in ["Tp", "P::Tp", "$unit::Tq"].into_iter().enumerate() {
        let StatementKind::Assignment {
            timing_control: Some(control),
            right,
            ..
        } = syntax.statement(syntax.procedures[index].body).kind
        else {
            panic!()
        };
        let TimingControlKind::Delay { value, .. } = syntax.timing_control(control).kind else {
            panic!()
        };
        assert_eq!(syntax.token_text(syntax.expression(value).tokens), delay);
        assert!(matches!(
            syntax.expression(right).kind,
            ExprKind::Conditional { .. }
        ));
    }
}

#[test]
fn timing_controls_leave_parentheses_to_the_controlled_expression() {
    // `#1 (a | b)`, `#(1) (a | b)` and `@e (a | b)`: a delay value or event
    // name takes no arguments (IEEE 1800-2023 A.2.2.3, A.6.5).
    let syntax = parse(
        "module M; bit [3:0] a, b, q; event e;
         initial q <= #1 (a | b);
         initial q = #(1) (a | b) & 4'h3;
         initial q = @e (a | b);
         initial q = #1 f(a);
         endmodule",
    );
    for (index, control) in ["#1", "#(1)", "@e", "#1"].into_iter().enumerate() {
        let StatementKind::Assignment {
            timing_control: Some(id),
            right,
            ..
        } = syntax.statement(syntax.procedures[index].body).kind
        else {
            panic!()
        };
        assert_eq!(syntax.token_text(syntax.timing_control(id).tokens), control);
        let call = matches!(syntax.expression(right).kind, ExprKind::Call { .. });
        assert_eq!(call, index == 3);
    }
}

#[test]
fn default_disable_follows_lexical_scopes_and_explicit_clauses() {
    let syntax = parse(
        "module M(input bit clk, rst, other, a);
            always @(posedge clk) assert property (a);
            if (1) begin : g
                assert property (@(posedge clk) a);
                if (1) begin : h
                    assert property (@(posedge clk) a);
                    default disable iff other;
                end
            end
            module N;
                assert property (@(posedge clk) a);
            endmodule
            assert property (@(posedge clk) disable iff (0) a);
            property p; disable iff (other) a; endproperty
            assert property (@(posedge clk) p);
            default disable iff rst;
        endmodule",
    );
    let conditions: Vec<_> = syntax
        .statements
        .iter()
        .filter_map(|statement| {
            let StatementKind::Assertion {
                header: AssertionHeader::Concurrent { property, .. },
                ..
            } = statement.kind
            else {
                return None;
            };
            Some(syntax.token_text(syntax.expression(property.disable.unwrap()).tokens))
        })
        .collect();
    assert_eq!(conditions, ["rst", "rst", "other", "rst", "0", "other"]);
}

#[test]
fn default_disable_checks_lexical_references_in_generate_blocks_and_loops() {
    for nested in [
        "if (1) begin : g bit rst; assert property (@(posedge clk) 1); end",
        "for (genvar rst = 0; rst < 1; ++rst) begin : g assert property (@(posedge clk) 1); end",
    ] {
        let source = format!(
            "module M(input bit clk);
                struct packed {{ bit rst; }} state;
                default disable iff state.rst;
                {nested}
            endmodule"
        );
        assert_eq!(substituted(&source)[1], "state.rst");
    }
}

#[test]
fn default_disable_is_not_shadowed_by_sibling_generate_scopes() {
    for sibling in [
        "for (genvar rst = 0; rst < 1; ++rst) begin : g wire x = rst; end",
        "for (genvar rst = 0; rst < 1; ++rst) wire x = rst;",
        "if (1) wire x = rst;",
        "for (genvar i = 0; i < 1; ++i) if (1) begin : rst wire x; end",
    ] {
        let source = format!(
            "module M(input bit clk, rst);
                default disable iff rst;
                if (1) begin : outer
                    {sibling}
                    assert property (@(posedge clk) 1);
                end
            endmodule"
        );
        assert_eq!(substituted(&source)[1], "rst", "{sibling}");
    }
}

#[test]
fn nested_default_disables_reject_duplicates_and_unsafe_rebinding() {
    for source in [
        "module M; if (1) begin : g default disable iff a; default disable iff b; end endmodule",
        "module M(input bit clk, rst); default disable iff rst;
            if (1) begin : g bit rst; assert property (@(posedge clk) 0); end endmodule",
        "module M(input bit clk, rst); default disable iff rst;
            if (1) begin : outer
                for (genvar rst = 0; rst < 1; ++rst) assert property (@(posedge clk) 0);
            end endmodule",
        "module M(input bit clk); struct packed { bit rst; } state;
            default disable iff state.rst;
            if (1) begin : g bit state; assert property (@(posedge clk) 0); end endmodule",
        "module M(input bit clk, i, input bit [1:0] rst); default disable iff rst[i];
            for (genvar i = 0; i < 2; ++i) begin : g assert property (@(posedge clk) 0); end endmodule",
    ] {
        let error = Declarations::parse(source, Path::new("headers.sv")).unwrap_err();
        assert!(error.to_string().contains("default disable iff"), "{error}");
    }
}

#[test]
fn clocked_overlapped_implication_retains_both_boolean_operands() {
    let syntax = parse(
        "module M; p: assert property (@(posedge clk) disable iff (reset) (a && ready) |-> b == 3) else $error; endmodule",
    );
    let (antecedent, condition) = syntax
        .statements
        .iter()
        .find_map(|stmt| match &stmt.kind {
            StatementKind::Assertion {
                header:
                    AssertionHeader::Concurrent {
                        property:
                            PropertySpec {
                                antecedent: Some(antecedent),
                                condition,
                                ..
                            },
                        module_item: true,
                        ..
                    },
                ..
            } => Some((*antecedent, *condition)),
            _ => None,
        })
        .unwrap();
    assert!(syntax.expression(antecedent).tokens.end < syntax.expression(condition).tokens.start);
    for property in [
        "a |=> b[*2]",
        "a |-> b[*2]",
        "a[->1] ##1 b",
        "a ##1 b[=2]",
        "(a |-> b)",
        "(((a) |=> b))",
    ] {
        let syntax = parse(&format!(
            "module M; assert property (@(posedge clk) {property}); endmodule"
        ));
        assert!(
            syntax.statements.iter().any(|stmt| matches!(
                stmt.kind,
                StatementKind::Assertion {
                    header: AssertionHeader::Concurrent { .. },
                    ..
                }
            )),
            "{property}"
        );
    }
    for property in ["a |-> b |-> c", "a ##1 b[+]", "(a |-> b) iff c"] {
        let syntax = parse(&format!(
            "module M; assert property (@(posedge clk) {property}); endmodule"
        ));
        assert!(
            syntax.statements.iter().any(|stmt| matches!(
                &stmt.kind,
                StatementKind::Assertion {
                    header: AssertionHeader::Unconverted(_),
                    ..
                }
            )),
            "{property}"
        );
    }
}

/// The substituted property of the only concurrent assertion in `source`, as
/// text: clock, disable condition, antecedent and condition.
fn substituted(source: &str) -> [String; 4] {
    let syntax = parse(source);
    let property = syntax
        .statements
        .iter()
        .find_map(|stmt| match &stmt.kind {
            StatementKind::Assertion {
                header: AssertionHeader::Concurrent { property, .. },
                ..
            } => Some(*property),
            _ => None,
        })
        .unwrap();
    let expression = |id: Option<ExprId>| {
        id.map_or(String::new(), |id| {
            syntax.token_text(syntax.expression(id).tokens).to_owned()
        })
    };
    // The assertion waits for its substituted leading clock.
    let wrapped = syntax.procedures.iter().find_map(|procedure| {
        match syntax.statement(procedure.body).kind {
            StatementKind::Timing { control, .. } => Some(control),
            _ => None,
        }
    });
    assert_eq!(wrapped, property.clock, "{source}");
    [
        property.clock.map_or(String::new(), |clock| {
            syntax
                .token_text(syntax.timing_control(clock).tokens)
                .to_owned()
        }),
        expression(property.disable),
        expression(property.antecedent),
        expression(Some(property.condition)),
    ]
}

#[test]
fn property_default_arguments_resolve_in_the_enclosing_scope() {
    // 16.8 and 16.12 resolve b's default in M, even when a formal has
    // the same name. An explicit actual still overrides that default.
    for (actuals, condition) in [("1'b1", "a"), ("1'b1, 1'b0", "1'b0")] {
        let source = format!(
            "module M(input bit clk, a);
                property p(a, b = a); b; endproperty
                assert property (@(posedge clk) p({actuals}));
            endmodule"
        );
        assert_eq!(substituted(&source)[3], condition);
    }
}

#[test]
fn named_sequence_and_property_instances_are_substituted() {
    let s = |values: [&str; 4]| values.map(str::to_owned);
    // A property, declared after the assertion (IEEE 1800-2023 16.12).
    assert_eq!(
        substituted(
            "module M; assert property (p) else $error; property p; @(posedge clk) disable iff (rst) a; endproperty endmodule"
        ),
        s(["@(posedge clk)", "rst", "", "a"])
    );
    // The assertion's clock before a property with `disable iff`: the
    // instance is still the whole property_spec (16.12.1).
    assert_eq!(
        substituted(
            "module M; property p; disable iff (rst) a; endproperty assert property (@(posedge clk) p); endmodule"
        ),
        s(["@(posedge clk)", "rst", "", "a"])
    );
    assert_eq!(
        substituted(
            "module M; property p; @(posedge clk) disable iff (r) a; endproperty assert property (@(posedge clk) p); endmodule"
        ),
        s(["@(posedge clk)", "r", "", "a"])
    );
    assert_eq!(
        substituted(
            "module M; property p; @(posedge clk) disable iff (r) ((a |-> b)); endproperty assert property (p); endmodule"
        ),
        s(["@(posedge clk)", "r", "a", "b"])
    );
    // Event operators in a declaration's clock (IEEE 1800-2023 9.4.2).
    assert_eq!(
        substituted(
            "module M; property p; @(posedge clk or negedge rst) disable iff (!rst) a; endproperty assert property (p); endmodule"
        ),
        s(["@(posedge clk or negedge rst)", "!rst", "", "a"])
    );
    assert_eq!(
        substituted(
            "module M; sequence s; @(posedge clk iff en) a; endsequence assert property (s); endmodule"
        ),
        s(["@(posedge clk iff en)", "", "", "a"])
    );
    // A clocked sequence, the assertion adding `disable iff`.
    assert_eq!(
        substituted(
            "module M; sequence s; @(negedge clk) $fell(x); endsequence : s assert property (disable iff (r) s); endmodule"
        ),
        s(["@(negedge clk)", "r", "", "$fell(x)"])
    );
    // An unclocked property takes the assertion's clock; its own leading
    // clock would override it (16.16.1).
    assert_eq!(
        substituted(
            "module M; property p; a |-> b; endproperty assert property (@(posedge clk) p); endmodule"
        ),
        s(["@(posedge clk)", "", "a", "b"])
    );
    assert_eq!(
        substituted(
            "module M; property p; @(negedge c) a; endproperty assert property (@(posedge clk) (p)); endmodule"
        ),
        s(["@(negedge c)", "", "", "a"])
    );
    // Sequences as antecedent and consequent, through another instance.
    assert_eq!(
        substituted(
            "module M; sequence go; @(posedge clk) req; endsequence sequence done; ack; endsequence property q; done; endproperty assert property (go |-> q); endmodule"
        ),
        s(["@(posedge clk)", "", "req", "ack"])
    );
    // A name that is not a declaration of the scope stays as written.
    assert_eq!(
        substituted("module M; logic p; assert property (@(posedge clk) p); endmodule"),
        s(["@(posedge clk)", "", "", "p"])
    );
}

#[test]
fn until_properties_of_boolean_operands_parse_into_their_form() {
    // IEEE 1800-2023 16.12.12: the four forms, as a property and as the
    // consequent of an implication, which an until binds tighter than
    // (Table 16-3).
    for (property, strong, overlapping, antecedent, next) in [
        ("a until b", false, false, false, false),
        ("a s_until b", true, false, false, false),
        ("c |-> a until_with b", false, true, true, false),
        ("c |=> a s_until_with b", true, true, true, true),
        ("(a until b)", false, false, false, false),
        ("c |-> ((a s_until b))", true, false, true, false),
    ] {
        let syntax = parse(&format!(
            "module M; property p; @(posedge clk) disable iff (r) {property}; endproperty endmodule"
        ));
        let [declaration] = syntax.assertion_declarations.as_slice() else {
            panic!("{property}")
        };
        let body = declaration.body;
        let until = body.until.unwrap_or_else(|| panic!("{property}"));
        assert_eq!(
            (
                until.strong,
                until.overlapping,
                body.antecedent.is_some(),
                until.next
            ),
            (strong, overlapping, antecedent, next),
            "{property}"
        );
        assert!(body.clock.is_some() && body.disable.is_some(), "{property}");
        let text = |id| {
            syntax.tokens[syntax.expression(id).tokens.range()]
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>()
        };
        assert_eq!(
            (text(body.condition), text(until.release)),
            ("a".into(), "b".into())
        );
    }
}

#[test]
fn until_consequent_preserves_the_antecedent_window() {
    for (delay, implication, next) in [("##[*]", "|=>", true), ("##[+]", "|->", false)] {
        let syntax = parse(&format!(
            "module M; property p; @(posedge clk) a {delay} b {implication} (c until d); endproperty endmodule"
        ));
        let spec = syntax.assertion_declarations[0].body;
        assert_eq!(spec.until.unwrap().next, next);
        assert!(spec.antecedent.is_none());
        let sequence = syntax.sequence(spec.sequence.unwrap());
        assert!(matches!(
            sequence.antecedent,
            Some(SequenceExpr::Concat {
                delay: CycleDelay { max: None, .. },
                ..
            })
        ));
        assert_eq!(sequence.consequent.boolean(), Some(spec.condition));
    }
}

#[test]
fn property_negation_binds_below_concatenation_and_above_or() {
    for (operand, count, sequence) in [
        ("not a", 1, false),
        ("not (not a)", 2, false),
        ("(not a ##1 b)", 1, true),
        ("not (a or b)", 1, true),
    ] {
        let syntax = parse(&format!(
            "module M; property p; {operand}; endproperty endmodule"
        ));
        let [declaration] = syntax.assertion_declarations.as_slice() else {
            panic!("{operand}")
        };
        let body = declaration.body;
        assert_eq!(body.negations, count, "{operand}");
        assert_eq!(body.sequence.is_some(), sequence, "{operand}");
    }
    // Do not silently read this as `not (a or b)`.
    let error = Declarations::parse(
        "module M; assert property (@(posedge clk) not a or b); endmodule",
        Path::new("precedence.sv"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("compound property"), "{error}");
}

#[test]
fn named_assertion_declarations_outside_the_subset_keep_their_boundary() {
    for declaration in [
        "sequence s; a ##1 b[+]; endsequence",
        "sequence s(x); x; endsequence",
        "sequence s; disable iff (r) a; endsequence",
        "sequence s; a |-> b; endsequence",
        "property p; a ##1 b until c; endproperty",
        "property p; @(posedge clk or negedge rst) a within b; endproperty",
        "property p; a; endproperty : q",
    ] {
        let syntax = parse(&format!("module M; {declaration} endmodule"));
        assert!(syntax.assertion_declarations.is_empty(), "{declaration}");
    }
    // Assertions with property operators outside the subset stay opaque,
    // also after a clock using event operators.
    for property in [
        "a within b",
        "@(posedge clk or negedge rst) a within b",
        "@(posedge clk) a |-> b |-> c",
    ] {
        let syntax = parse(&format!(
            "module M; assert property ({property}); endmodule"
        ));
        assert!(
            syntax.statements.iter().all(|stmt| !matches!(
                stmt.kind,
                StatementKind::Assertion {
                    header: AssertionHeader::Concurrent { .. },
                    ..
                }
            )),
            "{property}"
        );
    }
    let syntax = parse(
        "module M; property p; @(posedge clk) disable iff (r) a |-> b; endproperty endmodule",
    );
    let [declaration] = syntax.assertion_declarations.as_slice() else {
        panic!()
    };
    assert_eq!(declaration.kind, AssertionDeclarationKind::Property);
    assert_eq!(declaration.name.value(), "p");
}

/// A sequence is a tree of its operators (IEEE 1800-2023 16.7, 16.9.7):
/// `or` binds looser than a cycle delay, which may be a range, also leading
/// one, and a parenthesized sequence is an operand.
#[test]
fn sequences_keep_their_operators() {
    fn show(syntax: &Declarations, expr: &SequenceExpr<CycleDelayBound>) -> String {
        let bound = |bound| match bound {
            CycleDelayBound::Ticks(ticks) => ticks.to_string(),
            CycleDelayBound::Expression(id) => {
                syntax.token_text(syntax.expression(id).tokens).to_owned()
            }
        };
        match expr {
            SequenceExpr::Boolean(boolean) => syntax
                .token_text(syntax.expression(boolean.expression).tokens)
                .to_owned(),
            SequenceExpr::Concat { left, delay, right } => format!(
                "({}##[{}:{}] {})",
                left.as_deref()
                    .map(|left| format!("{} ", show(syntax, left)))
                    .unwrap_or_default(),
                bound(delay.min),
                delay.max.map_or_else(|| "$".to_owned(), bound),
                show(syntax, right)
            ),
            SequenceExpr::Or(left, right) => {
                format!("({} or {})", show(syntax, left), show(syntax, right))
            }
            SequenceExpr::And(left, right) => {
                format!("({} and {})", show(syntax, left), show(syntax, right))
            }
            SequenceExpr::Intersect(left, right) => {
                format!("({} intersect {})", show(syntax, left), show(syntax, right))
            }
            SequenceExpr::Throughout {
                condition,
                sequence,
            } => format!(
                "({} throughout {})",
                syntax.token_text(syntax.expression(condition.expression).tokens),
                show(syntax, sequence)
            ),
            SequenceExpr::Repeat { sequence, range } => format!(
                "{}{}",
                show(syntax, sequence),
                syntax.token_text(range.tokens)
            ),
            SequenceExpr::Clocked { clock, sequence } => format!(
                "({} {})",
                syntax.token_text(syntax.timing_control(*clock).tokens),
                show(syntax, sequence)
            ),
        }
    }
    let shown = |source: &str| {
        let syntax = parse(source);
        let property = syntax
            .statements
            .iter()
            .find_map(|stmt| match &stmt.kind {
                StatementKind::Assertion {
                    header: AssertionHeader::Concurrent { property, .. },
                    ..
                } => Some(*property),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{source}"));
        let id = property.sequence.unwrap_or_else(|| panic!("{source}"));
        show(&syntax, &syntax.sequence(id).consequent)
    };
    assert_eq!(
        shown(
            "module M; sequence s; @(posedge clk) (a ##1 b) or c ##[2:3] d or ##[0:1] e; endsequence assert property (s); endmodule"
        ),
        "(((a ##[1:1] b) or (c ##[2:3] d)) or (##[0:1] e))"
    );
    assert_eq!(
        shown(
            "module M; assert property (@(posedge clk) a ##1 (b or c ##2 d) ##[1:4] e); endmodule"
        ),
        "((a ##[1:1] (b or (c ##[2:2] d))) ##[1:4] e)"
    );
    assert_eq!(
        shown(
            "module M; sequence s; a ##1 b[0][*2] ##1 c; endsequence assert property (@(posedge c) s); endmodule"
        ),
        "((a ##[1:1] b[0][*2]) ##[1:1] c)"
    );
    assert_eq!(
        shown("module M; assert property (@(posedge clk) a |-> ##[1:$] b); endmodule"),
        "(##[1:$] b)"
    );
    assert_eq!(
        shown(
            "module M; sequence s; a ##N (b or c); endsequence assert property (@(posedge clk) s ##[LO:HI+1] d); endmodule"
        ),
        "((a ##[N:N] (b or c)) ##[LO:HI+1] d)"
    );
    assert_eq!(
        shown("module M; assert property (@(posedge clk) a ##[*] b ##[+] c); endmodule"),
        "((a ##[0:$] b) ##[1:$] c)"
    );
    assert_eq!(
        shown("module M; assert property (@(posedge clk) a ##$clog2(N) (b or c)); endmodule"),
        "(a ##[$clog2(N):$clog2(N)] (b or c))"
    );
    for delay in ["##(1:2:3)", "##[0:(1:2:3)+1]"] {
        let source = format!("module M; assert property (@(posedge clk) a {delay} b); endmodule");
        let error = Declarations::parse(&source, Path::new("delay.sv")).unwrap_err();
        assert!(
            error.to_string().contains("min:typ:max"),
            "{delay}: {error}"
        );
    }
    // Redundant parentheses around a sequence.
    assert_eq!(
        shown("module M; assert property (@(posedge clk) ((a or b)) ##1 (((c ##1 d)))); endmodule"),
        "((a or b) ##[1:1] (c ##[1:1] d))"
    );
    // `intersect` binds tighter than `and`, which binds tighter than `or`.
    assert_eq!(
        shown(
            "module M; assert property (@(posedge clk) a or b and c ##1 d intersect e ##[0:2] f or ((g and h) ##0 i)); endmodule"
        ),
        "((a or (b and ((c ##[1:1] d) intersect (e ##[0:2] f)))) or ((g and h) ##[0:0] i))"
    );
    // `throughout` binds looser than `##` and tighter than `intersect`,
    // to the right.
    assert_eq!(
        shown(
            "module M; assert property (@(posedge clk) a throughout b throughout c ##1 d intersect e); endmodule"
        ),
        "((a throughout (b throughout (c ##[1:1] d))) intersect e)"
    );
    // A clocking event clocks the rest of the sequence (16.13); one written
    // as the clock around it is no clock change (16.13.1).
    assert_eq!(
        shown("module M; assert property (@(posedge c0) a ##1 @(posedge c1) b ##1 c); endmodule"),
        "(a ##[1:1] (@(posedge c1) (b ##[1:1] c)))"
    );
    assert_eq!(
        shown("module M; assert property (@(posedge c0) a ##1 @(posedge c0) b); endmodule"),
        "(a ##[1:1] b)"
    );
    // Clock identity follows the bound actual, including in a guard or select.
    for (outer, inner, actual, changed) in [
        ("posedge c", "posedge c", "d", true),
        ("posedge d", "posedge c", "d", false),
        ("posedge d", "negedge c", "d", true),
        ("posedge clk iff c", "posedge clk iff c", "d", true),
        ("posedge clk iff d", "posedge clk iff c", "d", false),
        ("posedge clk[c]", "posedge clk[c]", "d", true),
        ("posedge clk[d]", "posedge clk[c]", "d", false),
        ("posedge f(.i(d))", "posedge f(.i(c))", "d", false),
        ("posedge f(.j(d))", "posedge f(.i(c))", "d", true),
    ] {
        let source = format!(
            "module M; property p(c); 1 ##1 @({inner}) 0; endproperty
             assert property (@({outer}) p({actual})); endmodule"
        );
        assert_eq!(shown(&source).contains('@'), changed, "{source}");
    }
    // A clocked subsequence in parentheses of its own is a sequence too.
    assert_eq!(
        shown("module M; assert property (@(posedge c0) a ##1 (@(posedge c1) b)); endmodule"),
        "(a ##[1:1] (@(posedge c1) b))"
    );
    assert_eq!(
        shown(
            "module M; assert property (@(posedge c0) a ##1 ((@(posedge c1) b ##1 c))); endmodule"
        ),
        "(a ##[1:1] (@(posedge c1) (b ##[1:1] c)))"
    );
    // A named sequence in a sequence is its body, clocked as the assertion
    // or leading it with its clock (16.8, 16.16.1).
    assert_eq!(
        shown(
            "module M; sequence s; @(posedge clk) a ##2 b; endsequence assert property (@(posedge clk) g throughout s); endmodule"
        ),
        "(g throughout (a ##[2:2] b))"
    );
    assert_eq!(
        shown(
            "module M; sequence s; @(posedge clk) a ##2 b; endsequence assert property (s or c ##1 d); endmodule"
        ),
        "((a ##[2:2] b) or (c ##[1:1] d))"
    );
    // So is one written with its optional empty argument list.
    assert_eq!(
        shown(
            "module M; sequence s; @(posedge clk) a ##2 b; endsequence assert property (@(posedge clk) g throughout s()); endmodule"
        ),
        "(g throughout (a ##[2:2] b))"
    );
    // A local variable of a sequence hides a named sequence of its name in
    // the sequence (16.10): `x` stays the variable.
    assert_eq!(
        shown(
            "module M; sequence x; @(posedge clk) a ##2 b; endsequence sequence t; int x; @(posedge clk) (x == 0) ##1 x; endsequence assert property (@(posedge clk) t); endmodule"
        ),
        "((x == 0) ##[1:1] x)"
    );
}

/// A sequence over cycles keeps its steps, their delays and match items,
/// and the local variables of its declaration (IEEE 1800-2023 16.7, 16.10).
#[test]
fn sequences_over_cycles_keep_steps_and_local_variables() {
    let sequence = |source: &str| {
        let syntax = parse(source);
        let property = syntax
            .statements
            .iter()
            .find_map(|stmt| match &stmt.kind {
                StatementKind::Assertion {
                    header: AssertionHeader::Concurrent { property, .. },
                    ..
                } => Some(*property),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{source}"));
        let id = property.sequence.unwrap_or_else(|| panic!("{source}"));
        let sequence = syntax.sequence(id).clone();
        // The steps of a linear sequence, each with its delay.
        fn linear(expr: &SequenceExpr<CycleDelayBound>) -> Vec<(u32, SequenceBoolean)> {
            match expr {
                SequenceExpr::Boolean(boolean) => vec![(0, boolean.clone())],
                SequenceExpr::Concat { left, delay, right } => {
                    assert_eq!(Some(delay.min), delay.max, "a fixed delay");
                    let mut steps = left.as_deref().map(linear).unwrap_or_default();
                    let mut right = linear(right);
                    let CycleDelayBound::Ticks(ticks) = delay.min else {
                        panic!("a decimal delay")
                    };
                    right[0].0 += ticks;
                    steps.extend(right);
                    steps
                }
                SequenceExpr::Or(..)
                | SequenceExpr::And(..)
                | SequenceExpr::Intersect(..)
                | SequenceExpr::Throughout { .. }
                | SequenceExpr::Repeat { .. }
                | SequenceExpr::Clocked { .. } => panic!("a linear sequence"),
            }
        }
        let steps = |expr: &SequenceExpr<CycleDelayBound>| {
            linear(expr)
                .into_iter()
                .map(|(delay, step)| {
                    let items = step
                        .items
                        .iter()
                        .map(|item| match item {
                            SequenceMatchItem::Assign {
                                target,
                                operator,
                                value,
                            } => format!(
                                "{}{}{}",
                                syntax.token_text(syntax.expression(*target).tokens),
                                operator,
                                value.map_or(String::new(), |value| syntax
                                    .token_text(syntax.expression(value).tokens)
                                    .to_owned())
                            ),
                            SequenceMatchItem::Call(call) => syntax
                                .token_text(syntax.expression(*call).tokens)
                                .to_owned(),
                        })
                        .collect::<Vec<_>>();
                    format!(
                        "{}:{}{}",
                        delay,
                        syntax.token_text(syntax.expression(step.expression).tokens),
                        items
                            .iter()
                            .map(|item| format!(",{item}"))
                            .collect::<String>()
                    )
                })
                .collect::<Vec<_>>()
        };
        let locals = sequence
            .locals
            .iter()
            .flat_map(|local| local.names.iter().map(|name| name.spelling.clone()))
            .collect::<Vec<_>>();
        (
            sequence.antecedent.as_ref().map(steps),
            steps(&sequence.consequent),
            locals,
        )
    };
    let strings = |values: &[&str]| {
        values
            .iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sequence(
            "module M; sequence s; int x, y; @(posedge clk) (v, x = in, $display(x)) ##4 (out == x + 4); endsequence assert property (s); endmodule"
        ),
        (
            None,
            strings(&["0:v,x=in,$display(x)", "4:(out == x + 4)"]),
            strings(&["x", "y"])
        )
    );
    // Operator assignments, increments and selects of locals (16.10).
    assert_eq!(
        sequence(
            "module M; sequence s; int x; @(posedge clk) (v, x &= in, x++, --x, x[0] = 1) ##1 x; endsequence assert property (s); endmodule"
        ),
        (
            None,
            strings(&["0:v,x&=in,x++,x--,x[0]=1", "1:x"]),
            strings(&["x"])
        )
    );
    // `|=>` is `|-> ##1` (16.12.7).
    assert_eq!(
        sequence("module M; assert property (@(posedge clk) a ##2 b |=> c ##1 d); endmodule"),
        (
            Some(strings(&["0:a", "2:b"])),
            strings(&["1:c", "1:d"]),
            Vec::new()
        )
    );
    assert_eq!(
        sequence("module M; assert property (@(posedge clk) ##3 a); endmodule"),
        (None, strings(&["3:a"]), Vec::new())
    );
    // A parenthesized sequence, also after a delay.
    assert_eq!(
        sequence(
            "module M; assert property (@(posedge clk) (a ##1 b) |-> ##2 (c ##1 d)); endmodule"
        ),
        (
            Some(strings(&["0:a", "1:b"])),
            strings(&["2:c", "1:d"]),
            Vec::new()
        )
    );
    // `|=>` is `|-> ##1`.
    assert_eq!(
        sequence("module M; assert property (@(posedge clk) a |=> ##2 b); endmodule"),
        (Some(strings(&["0:a"])), strings(&["3:b"]), Vec::new())
    );
}

/// Substitution follows a chain of declarations on an explicit stack, and
/// resolves each declaration once.
#[test]
fn long_named_assertion_chains_substitute_without_recursion() {
    let count = 100_000;
    let mut source = String::from("module M; assert property (@(posedge clk) p0);");
    for index in 0..count {
        source.push_str(&format!(" property p{index}; p{}; endproperty", index + 1));
    }
    source.push_str(&format!(" property p{count}; a; endproperty endmodule"));
    assert_eq!(
        substituted(&source),
        ["@(posedge clk)", "", "", "a"].map(str::to_owned)
    );
}

#[test]
fn named_assertion_instances_follow_clock_and_disable_rules() {
    for (source, expected) in [
        (
            "module M; property p; disable iff (r) a; endproperty assert property (@(posedge clk) not not p); endmodule",
            "has `disable iff` and is instantiated in a property expression",
        ),
        (
            "module M; property p; disable iff (r) a; endproperty assert property (@(posedge clk) c |-> p); endmodule",
            "has `disable iff` and is instantiated in a property expression",
        ),
        (
            "module M; property p; disable iff (r) a; endproperty assert property (disable iff (q) p); endmodule",
            "has `disable iff` and is instantiated in a property expression",
        ),
        (
            "module M; property p; a; endproperty assert property (@(posedge clk) p |-> b); endmodule",
            "is the antecedent of an implication",
        ),
        (
            "module M; sequence s; @(negedge clk) b; endsequence assert property (@(posedge clk) a |-> s); endmodule",
            "multiclocked property",
        ),
        (
            "module M; property p; a |-> b; endproperty assert property (@(posedge clk) c |-> p); endmodule",
            "as the consequent of an implication",
        ),
        (
            "module M; property p; q; endproperty property q; p; endproperty assert property (@(posedge clk) p); endmodule",
            "instantiates itself",
        ),
        (
            "module M; property p; a; endproperty property p; b; endproperty endmodule",
            "is declared twice",
        ),
    ] {
        let error = Declarations::parse(source, std::path::Path::new("named.sv"))
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{source}: {error}");
    }
}

mod parameter_values;

/// Only an abstract or interface class declares pure virtual methods (IEEE
/// 1800-2023 8.21, 8.26), also when nothing uses the class.
#[test]
fn pure_virtual_methods_need_an_abstract_class() {
    for class in [
        "class C; pure virtual task t; endclass",
        "class C; int x; pure virtual function int f(int a); endclass",
    ] {
        let error = Declarations::parse(
            &format!("{class} module M; endmodule"),
            std::path::Path::new("pure.sv"),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("pure virtual method in class `C`, which is not declared `virtual`"),
            "{class}: {error}"
        );
    }
    for class in [
        "virtual class C; pure virtual task t; endclass",
        "interface class I; pure virtual function int f(); endclass",
        "class C; virtual task t; endtask extern virtual function int f(); endclass",
    ] {
        parse(&format!("{class} module M; endmodule"));
    }
}

/// `var` before a data type declares a variable at module level as it does
/// in a procedure, also with a type operator (IEEE 1800-2023 6.8, 6.23); a
/// keyword never names the module of an instance.
#[test]
fn var_declarations_with_type_operators_are_no_instances() {
    for item in [
        "var type(a + b) d;",
        "var type(real) d;",
        "var logic [3:0] d;",
    ] {
        let syntax = parse(&format!("module top(); real a, b; {item} endmodule"));
        assert!(syntax.instantiations.is_empty(), "{item}");
        assert!(
            syntax.data_declarations.iter().any(|declaration| matches!(
                declaration,
                DataDeclaration::Variables(variables) if variables.var
            )),
            "{item}"
        );
    }
}

#[test]
fn external_constraints_complete_the_scoped_nested_class() {
    let syntax = parse(
        "class Outer2; class Inner; rand int x; constraint range; endclass endclass \
         class Outer1; class Inner; rand int x; constraint range; endclass endclass \
         constraint Outer2::Inner::range { x < 10; } \
         constraint Outer1::Inner::range { x > 100; x < 1000; } \
         module M; endmodule",
    );
    let inners: Vec<_> = syntax
        .classes
        .iter()
        .filter(|class| class.name.spelling == "Inner")
        .collect();
    assert_eq!(inners.len(), 2);
    // Classes finish innermost first: Outer2's Inner, then Outer1's.
    assert_eq!(
        inners[0].constraints[0].expressions.as_ref().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        inners[1].constraints[0].expressions.as_ref().map(Vec::len),
        Some(2)
    );
}

#[test]
fn external_constraints_resolve_unqualified_names_in_their_lexical_scope() {
    // The block sits in package `P`, so `C` is the package class, not the
    // later nested `Outer::C` (18.5.1).
    let syntax = parse(
        "package P; \
         class C; rand int x; extern constraint c; endclass \
         class Outer; class C; rand int x; extern constraint c; endclass endclass \
         constraint C::c { x > 0; } \
         endpackage",
    );
    let classes: Vec<_> = syntax
        .classes
        .iter()
        .filter(|class| class.name.spelling == "C")
        .collect();
    assert_eq!(classes.len(), 2);
    // The package class finishes first, the nested one second.
    assert!(classes[0].constraints[0].expressions.is_some());
    assert!(classes[1].constraints[0].expressions.is_none());
}

/// The parser records the names that covergroups (IEEE 1800-2023 19.3) and
/// user-defined nettypes (6.6.7) declare: a covergroup is a body item of
/// its own kind, a nettype declaration stays unconverted.
#[test]
fn covergroup_and_nettype_declarations_record_their_names() {
    let syntax = parse(
        "module M; bit x; covergroup cg @(posedge x); Label: coverpoint x; endgroup \
         nettype logic [3:0] wide with resolve; nettype wide alias_t; endmodule",
    );
    let covergroups = syntax
        .covergroups
        .iter()
        .map(|declaration| declaration.name.value())
        .collect::<Vec<_>>();
    assert_eq!(covergroups, ["cg"]);
    let items = syntax.units[0]
        .items
        .iter()
        .map(|item| match &syntax.body_item(*item).kind {
            BodyItemKind::Covergroup(id) => syntax.covergroup(*id).name.value(),
            BodyItemKind::Unconverted { category, .. } => category.as_str(),
            _ => "",
        })
        .collect::<Vec<_>>();
    assert_eq!(items, ["", "cg", "nettype", "nettype"]);
    let nettypes = syntax
        .nettypes
        .iter()
        .map(|declaration| declaration.name.value())
        .collect::<Vec<_>>();
    assert_eq!(nettypes, ["wide", "alias_t"]);
}

#[test]
fn defparam_keeps_each_hierarchical_name_and_value() {
    let syntax = parse(
        r#"
        module M;
          defparam a.P = 1, g[2].u.Q = 3 + 4;
          if (1) begin : b
            defparam $root.M.a.R = 5;
          end
        endmodule
    "#,
    );
    let unit = &syntax.units[0];
    let BodyItemKind::Defparam(assignments) = &syntax.body_item(unit.items[0]).kind else {
        panic!("{:?}", syntax.body_item(unit.items[0]).kind)
    };
    let names = |assignment: &DefparamAssignment| {
        assignment
            .path
            .iter()
            .map(|segment| (segment.name.value().to_string(), segment.index.is_some()))
            .collect::<Vec<_>>()
    };
    assert_eq!(assignments.len(), 2);
    assert!(!assignments[0].rooted);
    assert_eq!(
        names(&assignments[0]),
        [("a".to_string(), false), ("P".to_string(), false)]
    );
    assert_eq!(
        names(&assignments[1]),
        [
            ("g".to_string(), true),
            ("u".to_string(), false),
            ("Q".to_string(), false)
        ]
    );
    assert!(matches!(
        syntax.expression(assignments[1].value).kind,
        ExprKind::Binary { .. }
    ));
    // In a generate block, and from `$root`.
    let nested = syntax
        .body_items
        .iter()
        .filter_map(|item| match &item.kind {
            BodyItemKind::Defparam(assignments) => Some(assignments),
            _ => None,
        })
        .nth(1)
        .expect("the generate block has a defparam");
    assert!(nested[0].rooted);
    assert_eq!(names(&nested[0]).len(), 3);
}

#[test]
fn procedural_continuous_assignments_keep_their_target_and_value() {
    // 10.6.1: `assign variable_assignment;` and `deassign variable_lvalue;`.
    let syntax = parse("module M; initial begin assign q = d; deassign q; end endmodule");
    let kinds: Vec<_> = syntax
        .statements
        .iter()
        .filter_map(|statement| match statement.kind {
            StatementKind::ProceduralAssign(id) => {
                let [assignment] = syntax.assign_statement(id).assignments.as_slice() else {
                    panic!("one assignment");
                };
                Some((assignment.left, Some(assignment.right)))
            }
            StatementKind::ProceduralDeassign(target) => Some((target, None)),
            _ => None,
        })
        .collect();
    let name = |id: ExprId| match &syntax.expression(id).kind {
        ExprKind::Name(name) => name.spelling.clone(),
        kind => panic!("{kind:?}"),
    };
    let [(assigned, Some(value)), (deassigned, None)] = kinds.as_slice() else {
        panic!("{kinds:?}");
    };
    assert_eq!(
        [name(*assigned), name(*value), name(*deassigned)],
        ["q", "d", "q"]
    );
    // The target of a `deassign` is a variable lvalue.
    assert!(
        Declarations::parse(
            "module M; initial deassign 1 + q; endmodule",
            Path::new("deassign.sv")
        )
        .is_err()
    );
}

/// A `let` declaration is recorded with its formals, their types and
/// defaults, and its body, from its attributes on; its calls stay call
/// expressions (IEEE 1800-2023 11.12).
#[test]
fn let_declarations_are_recorded_and_calls_stay_calls() {
    let tree = parse(
        "module M; logic a; (* keep *) let f(bit [1:0] x, untyped y = 1) = x + y; \
         initial a = f(.x(a)); endmodule",
    );
    let [declaration] = tree.lets.as_slice() else {
        panic!("one `let`: {:?}", tree.lets);
    };
    assert_eq!(declaration.name.value(), "f");
    let ports = declaration
        .ports
        .iter()
        .map(|port| {
            (
                port.name.value(),
                port.data_type.is_some(),
                port.default.is_some(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(ports, [("x", true, false), ("y", false, true)]);
    assert!(matches!(
        tree.expression(declaration.body).kind,
        ExprKind::Binary { .. }
    ));
    let start = &tree.tokens[declaration.tokens.start..];
    assert_eq!(
        start.iter().find(|token| !token.is_trivia()).unwrap().text,
        "(*"
    );
    assert!(tree.expression_nodes().any(|(_, node)| matches!(
        &node.kind,
        ExprKind::Call { expression, .. }
            if matches!(&tree.expression(*expression).kind, ExprKind::Name(name) if name.value() == "f")
    )));
}

#[test]
fn syntax_only_checks_package_let_argument_order() {
    let check = |args: &str| {
        let source = format!(
            "package P; let f(x, y = 1) = x && y; endpackage \
             module M; import P::*; initial if (f({args})) ; endmodule"
        );
        Declarations::parse_syntax(&source, Path::new("let.sv"))
    };
    check(".y(0), .x(1)").unwrap();
    check("1, .y()").unwrap();
    for args in [".x(1), 0", ".x(1),", ".x(1), , .y(0)"] {
        assert!(check(args).is_err(), "accepted f({args})");
    }
}

mod declaration_names;

#[test]
fn default_clock_resolves_named_consequents_and_transparent_generate_regions() {
    for clock in [
        "generate default clocking @(posedge clk); endclocking endgenerate",
        "generate clocking cb @(posedge clk); endclocking endgenerate default clocking cb;",
    ] {
        let source = format!(
            "module M(input bit clk, other, a, b);
            {clock}
            property p; @(posedge clk) b; endproperty
            sequence s; @(posedge clk) b; endsequence
            property nested; a |-> p; endproperty
            sequence different; @(posedge other) a; endsequence
            assert property (a |-> p);
            assert property (a ##1 s);
            assert property (nested);
            assert property (different ##1 b);
            endmodule"
        );
        let parsed = parse(&source);
        let leading: Vec<_> = parsed
            .procedures
            .iter()
            .map(|proc| {
                let StatementKind::Timing { control, .. } = parsed.statement(proc.body).kind else {
                    panic!("module assertion did not inherit its clock");
                };
                parsed.token_text(parsed.timing_control(control).tokens)
            })
            .collect();
        assert_eq!(
            leading,
            [
                "@(posedge clk)",
                "@(posedge clk)",
                "@(posedge clk)",
                "@(posedge other)"
            ]
        );
    }
}

#[test]
fn nested_clock_requirements_follow_the_leading_instance() {
    let source = |edge| {
        format!(
            "module M(input bit clk, a, b);
         default clocking @(posedge clk); endclocking
         sequence lead; @(negedge clk) a; endsequence
         sequence operand; @({edge} clk) b; endsequence
         sequence tail; a ##1 operand; endsequence
         sequence nested; tail; endsequence
         assert property (lead ##1 nested);
         endmodule"
        )
    };
    let parsed = parse(&source("negedge"));
    let StatementKind::Timing { control, .. } = parsed.statement(parsed.procedures[0].body).kind
    else {
        panic!("missing leading clock");
    };
    assert_eq!(
        parsed.token_text(parsed.timing_control(control).tokens),
        "@(negedge clk)"
    );
    let error = Declarations::parse(&source("posedge"), Path::new("assertion.sv")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("instance `operand` has its own clocking event"),
        "{error}"
    );
}

#[test]
fn parameterized_class_static_properties_are_variable_lvalues() {
    let syntax = parse(
        "module top;
         class Box #(type T = int);
           static int count = 5;
           static int arr[2];
         endclass
         initial begin
           Box#(int)::count = 42;
           Box#(int)::count += 1;
           Box#(int)::count++;
           ++Box#(int)::count;
           Box#(int)::arr[0] = 7;
           P::Box#(int)::count = 3;
         end
         endmodule",
    );
    assert_eq!(syntax.procedures.len(), 1);
    for invalid in [
        "module top; initial Box#(int) = 1; endmodule",
        "module top; initial Box#(int)++; endmodule",
        "module top; initial Box#(int)[0] = 1; endmodule",
        "module top; initial Box#(int).x = 1; endmodule",
    ] {
        assert!(
            Declarations::parse(invalid, Path::new("bad_lvalue.sv")).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn external_constraints_require_same_lexical_scope_as_class() {
    // Package-qualified and unqualified external constraints inside the same
    // package are valid (IEEE 1800-2023 18.5.1).
    let syntax = parse(
        "package P;
           class C;
             rand int x;
             constraint c1;
             constraint c2;
           endclass
           constraint C::c1 { x > 0; }
           constraint P::C::c2 { x < 10; }
         endpackage",
    );
    assert!(syntax.classes[0].constraints[0].defined);
    assert!(syntax.classes[0].constraints[1].defined);

    // External constraints in a different package, at $unit, or in another
    // module must be rejected (IEEE 1800-2023 18.5.1).
    for invalid in [
        "package P; class C; rand int x; constraint c; endclass endpackage \
         package Q; constraint P::C::c { x == 7; } endpackage",
        "package P; class C; rand int x; constraint c; endclass endpackage \
         constraint P::C::c { x == 7; }",
        "package P; class C; rand int x; constraint c; endclass endpackage \
         module M; constraint P::C::c { x == 7; } endmodule",
        "module M1; class C; rand int x; constraint c; endclass endmodule \
         module M2; constraint C::c { x == 7; } endmodule",
    ] {
        assert!(
            Declarations::parse(invalid, Path::new("bad_ext_constraint.sv")).is_err(),
            "{invalid}"
        );
    }
}
