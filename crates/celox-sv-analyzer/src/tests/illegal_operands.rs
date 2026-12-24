//! Operands and nets of types the operator or the net does not take.
use super::*;

#[test]
fn rejects_nets_of_strings_and_class_handles() {
    for (body, name, data_type) in [
        ("wire string x;", "x", "type `string`"),
        ("class C; endclass wire C x;", "x", "a handle type"),
        ("wire event e;", "e", "a handle type"),
        ("wire chandle h;", "h", "type `chandle`"),
    ] {
        let source = format!("module test; {body} initial $display(\"x\"); endmodule");
        let error = analyze_source(&source, Path::new("nets.sv")).unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::IllegalNetDataType { name: n, data_type: t } if n == name && t == &data_type
            ),
            "{body}: {error}"
        );
    }
    for body in [
        "wire logic [3:0] x;",
        "wire integer x;",
        "typedef struct packed { logic a; } S; wire S x;",
        "wire logic x [2];",
    ] {
        let source = format!("module test; {body} endmodule");
        analyze_source(&source, Path::new("nets.sv"))
            .unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

/// Wildcard equality and concatenation take integral operands (IEEE
/// 1800-2023 11.3, Table 11-1).
#[test]
fn rejects_real_operands_of_integral_operators() {
    for (body, operator) in [
        ("parameter weq1 = 2'b01 ==? 0.0;", "==?"),
        ("parameter wneq2 = 0.0 !=? 2'b01;", "!=?"),
        (
            "parameter real r = 1.0; initial if (2'b01 ==? r) $display(\"x\");",
            "==?",
        ),
        (
            "parameter real rpar1 = 1.0; parameter real rpar2 = 2.0; parameter real rparb = {rpar1, rpar2};",
            "{}",
        ),
        ("parameter real rpar = {2.0, 1.0};", "{}"),
    ] {
        let source = format!("module top; {body} endmodule");
        let error = analyze_source(&source, Path::new("operands.sv")).unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::IllegalOperand { operator: o, operand: "real" } if o == operator
            ),
            "{body}: {error}"
        );
    }
    for body in [
        "parameter weq = 2'b01 ==? 2'b0x;",
        "parameter real r = 1.5; parameter int i = r > 1.0;",
        "parameter c = {2'b01, 3'd2};",
        "real ra [2] = {1.0, 2.0};",
        "parameter string s = {\"a\", \"b\"};",
        "initial #1.5 $display(\"x\");",
    ] {
        let source = format!("module top; {body} endmodule");
        analyze_source(&source, Path::new("operands.sv"))
            .unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

/// A replication of zero copies has no size: it appears only in a
/// concatenation with an operand of positive size (IEEE 1800-2023
/// 11.4.12.1).
#[test]
fn rejects_zero_replications_alone_in_a_concatenation() {
    for body in [
        "initial lat = {{2{{0{sign_bit}}}}, 16'h0001};",
        "parameter P = 32; initial lat = {{{32-P{1'b1}}}, 1'b0};",
    ] {
        let source = format!("module test; reg [31:0] lat; wire sign_bit = 1'b1; {body} endmodule");
        let error = analyze_source(&source, Path::new("replications.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidReplication(_)),
            "{body}: {error}"
        );
    }
    for body in [
        "parameter P = 32; initial lat = {{32-P{1'b1}}, 32'h1};",
        "initial lat = {{0{sign_bit}}, 32'h1};",
        "initial lat = {2{16'h1}};",
    ] {
        let source = format!("module test; reg [31:0] lat; wire sign_bit = 1'b1; {body} endmodule");
        analyze_source(&source, Path::new("replications.sv"))
            .unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

#[test]
fn array_queries_diagnose_dynamically_sized_array_type_identifiers() {
    for (function, operand, declaration) in [
        ("$left", "words", "typedef int words[];"),
        ("$right", "(words)", "typedef byte words[$:5];"),
        ("$low", "words", "typedef byte words[int];"),
        ("$high", "P::queue_t", ""),
        ("$increment", "words", "typedef P::queue_t words;"),
        ("$size", "T", ""),
        ("$dimensions", "P::queue_t", ""),
        ("$dimensions", "(label_t)", "typedef string label_t;"),
        ("$unpacked_dimensions", "P::label_t", ""),
        ("$dimensions", "C::S", "class C; typedef string S; endclass"),
        ("$size", "C::Q", "class C; typedef int Q[$]; endclass"),
        (
            "$dimensions",
            "C#(byte)::Q",
            "class C #(type E = int); typedef E Q[]; endclass",
        ),
        (
            "$unpacked_dimensions",
            "words",
            "typedef logic [7:0] words[string];",
        ),
    ] {
        let source = format!(
            "package P; typedef int queue_t[$]; typedef string label_t; endpackage
             module Top #(parameter type T = P::queue_t);
               {declaration}
               localparam int N = {function}({operand});
             endmodule"
        );
        let error = analyze_source(&source, Path::new("array_query_types.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidSystemTfCall { name, detail }
                if name == function && detail.contains("dynamically sized array type identifier")),
            "{function}({operand}): {error}"
        );
    }
}

#[test]
fn array_queries_distinguish_type_identifiers_from_variables() {
    let source = r#"
        package P; typedef int words[$]; words saved; endpackage
        module Top;
          import P::*;
          words values;
          typedef struct { string label; } row_t;
          typedef row_t grid_t[2];
          int n;
          function int inner(bit [3:0] words);
            return $size(words);
          endfunction
          typedef string label_t;
          typedef string labels_t[2];
          label_t label_value;
          function int label_rank(string label_t);
            return $dimensions(label_t);
          endfunction
          initial n = inner(3) + $size(values) + $dimensions(P::saved) + $dimensions(grid_t)
                    + label_rank("abc") + $dimensions(label_value) + $dimensions(labels_t);
        endmodule
    "#;
    analyze_source(source, Path::new("array_query_variables.sv")).unwrap();
}

#[test]
fn bound_queries_require_integral_associative_indices() {
    for (index, function) in [
        ("string", "$right"),
        ("C", "$low"),
        ("C", "$size"),
        ("chandle", "$high"),
    ] {
        let source = format!(
            "module Top; class C; endclass int m[{index}];
             initial $display(\"%d\", {function}(m)); endmodule"
        );
        let error = analyze_source(&source, Path::new("associative_bound.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidSystemTfCall { name, detail }
                if name == function && detail.contains("integral index")),
            "{function}: {error}"
        );
    }
}

#[test]
fn string_bounds_require_a_value_and_cannot_supply_a_constant() {
    for (body, function) in [
        ("string s; localparam int N = $size(s);", "$size"),
        ("string s; localparam int N = $left(s);", "$left"),
        ("initial $display(\"%d\", $right(string));", "$right"),
        ("initial $display(\"%d\", $high(P::text_t));", "$high"),
    ] {
        let source =
            format!("package P; typedef string text_t; endpackage module Top; {body} endmodule");
        let error = analyze_source(&source, Path::new("string_bounds.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidSystemTfCall { name, .. }
            if name == function),
            "{body}: {error}"
        );
    }
}

#[test]
fn a_container_dimension_selector_must_be_integral() {
    for ty in ["real", "string", "chandle"] {
        let source = format!(
            "module Top; int q[$]; {ty} n; initial $display(\"%d\", $size(q, n)); endmodule"
        );
        let error = analyze_source(&source, Path::new("selector.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidSystemTfCall { name, detail }
             if name == "$size" && detail.contains("dimension selector must be integral")),
            "{error}"
        );
    }
}

#[test]
fn specify_mintypmax_rejects_illegal_real_operands_in_each_arm() {
    for value in ["(1.0 ==? 1):2:3", "1:(1.0 !=? 2):3", "1:2:(~3.0)"] {
        for module in [
            format!("module Top; specparam D = {value}; endmodule"),
            format!("module Top; specify specparam D = {value}; endspecify endmodule"),
            format!(
                "module Top(input wire a, output wire y); assign y=a; specify (a=>y)=({value}); endspecify endmodule"
            ),
        ] {
            let error = analyze_source(&module, Path::new("timing.sv")).unwrap_err();
            assert!(
                matches!(
                    error.source_error(),
                    AnalyzerError::IllegalOperand {
                        operand: "real",
                        ..
                    }
                ),
                "{module}: {error}"
            );
        }
    }
}

#[test]
fn procedural_imports_hide_only_the_names_bound_in_their_block() {
    for body in [
        "initial begin import p::OTHER; y=D; end",
        "initial begin begin import p::D; y=D; end y=D; end",
        "initial begin import q::*; y=D; end",
    ] {
        let source = format!(
            "package p; parameter D=2, OTHER=3; endpackage package q; parameter OTHER=4; endpackage module Top(output int y); {body} specparam D=7; endmodule"
        );
        let error = analyze_source(&source, Path::new("imports.sv")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("referenced before its declaration"),
            "{body}: {error}"
        );
    }
}

#[test]
fn private_specparam_data_queries_use_the_declaring_block() {
    let module =
        "module Top; specify specparam [3:0] A=1; specparam B=$bits(A); endspecify endmodule";
    analyze_source(module, Path::new("private-bits.sv")).unwrap();
    for scope in [
        "specify specparam C=$bits(A); endspecify",
        "localparam C=$bits(A);",
    ] {
        let invalid = module.replace("endmodule", &format!("{scope} endmodule"));
        assert!(
            analyze_source(&invalid, Path::new("private-bits.sv")).is_err(),
            "{scope}"
        );
    }
}

#[test]
fn private_specparam_shapes_hide_enclosing_variables() {
    let module = "module Top; real D; specify specparam D=2, E=~D; endspecify endmodule";
    analyze_source(module, Path::new("private-types.sv")).unwrap();
    let module = "module Top; int D; specify specparam D=2.5, E=~D; endspecify endmodule";
    let error = analyze_source(module, Path::new("private-types.sv")).unwrap_err();
    assert!(
        matches!(
            error.source_error(),
            AnalyzerError::IllegalOperand {
                operand: "real",
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn procedural_typedef_names_hide_specparams_in_data_queries() {
    let module = "module Top(output int y); initial begin typedef byte D; y=$bits(D); end specparam D=7; endmodule";
    analyze_source(module, Path::new("local-type.sv")).unwrap();
    let escaped = "module Top(output int y); initial begin begin typedef byte D; y=$bits(D); end y=D; end specparam D=7; endmodule";
    let error = analyze_source(escaped, Path::new("local-type.sv")).unwrap_err();
    assert!(
        matches!(error.source_error(), AnalyzerError::InvalidSpecparamUse { name, reason: "referenced before its declaration" } if name == "D"),
        "{error}"
    );
}

#[test]
fn private_specparams_reject_simulation_state_in_evaluated_arms() {
    for value in ["$time()", "$realtime:2:3", "1:2:$time()", "$bits($time())"] {
        let module = format!("module Top; specify specparam D={value}; endspecify endmodule");
        let result = analyze_source(&module, Path::new("constant-call.sv"));
        if value.starts_with("$bits") {
            result.unwrap();
        } else {
            let error = result.unwrap_err();
            assert!(
                matches!(error.source_error(), AnalyzerError::InvalidSystemTfCall { detail, .. } if detail == "not permitted in a constant-value expression"),
                "{module}: {error}"
            );
        }
    }
}

#[test]
fn class_members_shadow_a_later_module_specparam_only_in_the_class_scope() {
    for class in [
        "class C; int D; function int f(); return D; endfunction endclass",
        "class C; function int D(); return 4; endfunction function int f(); return D(); endfunction endclass",
        "class Base; int D; endclass class C extends Base; function int f(); return D; endfunction endclass",
        "class C; function int f(); return D(); endfunction function int D(); return 4; endfunction endclass",
        "class Base; localparam D=2; endclass class C extends Base; function int f(); return D; endfunction endclass",
        "class Base; typedef enum {D=2} E; endclass class C extends Base; function int f(); return D; endfunction endclass",
        "class Base; typedef byte D; endclass class C extends Base; function int f(); return $bits(D); endfunction endclass",
        "class Base #(int D=2); endclass class Mid extends Base #(4); endclass class C extends Mid; function int f(); return D; endfunction endclass",
        "class C; int D; extern function int f(); endclass function int C::f(); return D; endfunction",
    ] {
        let source = format!("module Top; {class} specparam D=7; endmodule");
        analyze_source(&source, Path::new("shadow.sv")).unwrap_or_else(|e| panic!("{source}: {e}"));
        let source = format!("module Top; {class} int value=D; specparam D=7; endmodule");
        let error = analyze_source(&source, Path::new("shadow.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidSpecparamUse { name, .. } if name=="D"),
            "{source}: {error}"
        );
    }
    let package_base = "package pkg; class B; localparam D=4; endclass endpackage module Top; class C extends pkg::B; function int f(); return D; endfunction endclass specparam D=7; endmodule";
    analyze_source(package_base, Path::new("shadow.sv")).unwrap();
    let no_member = "module Top; class B; endclass class C extends B; function int f(); return D; endfunction endclass specparam D=7; endmodule";
    let error = analyze_source(no_member, Path::new("shadow.sv")).unwrap_err();
    assert!(
        matches!(error.source_error(), AnalyzerError::InvalidSpecparamUse { name, .. } if name == "D"),
        "{error}"
    );
}

#[test]
fn private_specparam_calls_validate_omitted_formals_in_each_arm() {
    let source = |value: &str| {
        format!(
            "module Top; integer a; function integer f(integer x=a); f=x; endfunction specify specparam D={value}; endspecify endmodule"
        )
    };
    for value in ["f():2:3", "1:f():3", "1:2:f()"] {
        let error = analyze_source(&source(value), Path::new("default.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::NonConstantExpression {name, ..} if name=="a"),
            "{value}: {error}"
        );
    }
    let valid = source("1:2:f()").replace("x=a", "x=9");
    analyze_source(&valid, Path::new("default.sv")).unwrap();
    analyze_source(&source("1:2:$bits(f())"), Path::new("default.sv")).unwrap();
}

#[test]
fn timing_replications_of_zero_need_a_positive_sibling() {
    for value in [
        "1:2:{0{1'b1}}",
        "{0{1'b1}}:2:3",
        "1:(1+{0{1'b1}}):3",
        "1:2:{{0{1'b1}},{0{1'b1}}}",
    ] {
        let source = format!("module Top; specify specparam D={value}; endspecify endmodule");
        let error = analyze_source(&source, Path::new("replica.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidReplication(_)),
            "{value}: {error}"
        );
    }
    let source = "module Top; specify specparam D=1:2:{{0{1'b1}},3'd4}; endspecify endmodule";
    analyze_source(source, Path::new("replica.sv")).unwrap();
    for (guard, valid) in [("{0{a}}", false), ("{{0{a}}, b}", true)] {
        let source = format!(
            "module Top(input wire a,b, output wire y); assign y=a; specify if ({guard}) (a=>y)=3; endspecify endmodule"
        );
        let result = analyze_source(&source, Path::new("guard.sv"));
        if valid {
            result.unwrap();
        } else {
            assert!(matches!(
                result.unwrap_err().source_error(),
                AnalyzerError::InvalidReplication(_)
            ));
        }
    }
}

#[test]
fn package_qualifiers_do_not_read_same_named_timing_constants() {
    for body in [
        "specparam p=7; localparam X=p::D;",
        "localparam X=p::D; specparam p=7;",
        "specparam p=7; logic [p::D:0] x;",
        "specify specparam X=p::D, p=7; endspecify",
        "specify specparam p=7; specparam [p::D:0] X=1; endspecify",
    ] {
        let source = format!("package p; parameter D=2; endpackage module Top; {body} endmodule");
        analyze_source(&source, Path::new("qualifier.sv"))
            .unwrap_or_else(|e| panic!("{body}: {e}"));
    }
    for body in [
        "specparam p=7; localparam X=p;",
        "specparam p=7; logic [p::D+p:0] x;",
        "specify specparam X=p::D+p, p=7; endspecify",
        "specify specparam p=7; specparam [p:0] X=1; endspecify",
    ] {
        let source = format!("package p; parameter D=2; endpackage module Top; {body} endmodule");
        let error = analyze_source(&source, Path::new("qualifier.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidSpecparamUse { name, .. } if name == "p"),
            "{body}: {error}"
        );
    }
}

#[test]
fn specify_array_pattern_keys_read_the_declaration_visible_in_the_block() {
    let analyze = |body: &str| {
        let source = format!("module Top; typedef logic [1:0] A; {body} endmodule");
        analyze_source(&source, Path::new("timing-pattern.sv"))
    };
    for valid in [
        "specify specparam D=0, V=A'{D:1'b1, default:1'b0}; endspecify specparam D=8;",
        "specparam D=0; specify specparam V=A'{D:1'b1, default:1'b0}; endspecify",
        "typedef struct packed {logic D;} S; specify specparam V=S'{D:1'b1}; endspecify specparam D=1;",
    ] {
        analyze(valid).unwrap_or_else(|e| panic!("{valid}: {e}"));
    }
    let out_of_bounds =
        "specparam D=0; specify specparam D=8, V=A'{D:1'b1, default:1'b0}; endspecify";
    assert!(
        analyze(out_of_bounds)
            .unwrap_err()
            .to_string()
            .contains("index outside the target")
    );
    for invalid in [
        "specify specparam V=A'{D:1'b1, default:1'b0}; endspecify specparam D=1;",
        "specify specparam V=A'{D:1'b1, default:1'b0}, D=0; endspecify",
        "specify specparam D=0; endspecify specify specparam V=A'{D:1'b1, default:1'b0}; endspecify specparam D=1;",
    ] {
        let error = analyze(invalid).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::InvalidSpecparamUse { name, reason: "referenced before its declaration" } if name == "D"),
            "{invalid}: {error}"
        );
    }
}

#[test]
fn module_path_delay_checks_the_qualified_item_even_when_its_package_names_a_specparam() {
    for timing in [
        "specparam p=7; specify (a=>y)=(p::D); endspecify",
        "specify specparam p=7; (a=>y)=(1:2:p::D); endspecify",
        "specify (a=>y)=(p::D); endspecify",
    ] {
        let source = format!(
            "package p; parameter D=2; endpackage module Top(input wire a, output wire y); assign y=a; {timing} endmodule"
        );
        let error = analyze_source(&source, Path::new("path.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::NonConstantExpression { construct, name } if construct.contains("module path delay") && name == "p::D"),
            "{timing}: {error}"
        );
    }
    let nested = "package p; class C; localparam D=2; endclass endpackage module Top(input wire a, output wire y); assign y=a; specify (a=>y)=p::C::D; endspecify endmodule";
    let error = analyze_source(nested, Path::new("path.sv")).unwrap_err();
    assert!(
        matches!(error.source_error(), AnalyzerError::NonConstantExpression { name, .. } if name == "p::C::D"),
        "{error}"
    );
    let source = "package p; typedef logic [3:0] T; endpackage module Top(input wire a, output wire y); assign y=a; specify (a=>y)=p::T'(17); endspecify endmodule";
    analyze_source(source, Path::new("path.sv")).unwrap();
    let type_as_value = source.replace("p::T'(17)", "p::T");
    assert!(analyze_source(&type_as_value, Path::new("path.sv")).is_err());
    let local_cast = "module Top(input wire a, output wire y); typedef logic [3:0] T; assign y=a; specify (a=>y)=T'(17); endspecify endmodule";
    analyze_source(local_cast, Path::new("path.sv")).unwrap();
    let type_as_value = local_cast.replace("T'(17)", "T");
    assert!(analyze_source(&type_as_value, Path::new("path.sv")).is_err());
    let parameter_width = local_cast.replace("typedef logic [3:0] T;", "localparam T=4;");
    let error = analyze_source(&parameter_width, Path::new("path.sv")).unwrap_err();
    assert!(
        matches!(error.source_error(), AnalyzerError::NonConstantExpression { name, .. } if name=="T"),
        "{error}"
    );
    let source = "package p; parameter D=2; endpackage module Top(input wire a, output wire y); assign y=a; specify specparam p=p::D; (a=>y)=p; endspecify endmodule";
    analyze_source(source, Path::new("path.sv")).unwrap();
}

#[test]
fn module_path_delay_pattern_keys_follow_the_target_type() {
    let analyze = |decls: &str, delay: &str| {
        let source = format!(
            "module Top(input wire a, output wire y);
            typedef struct packed {{logic D;}} S; typedef logic [1:0] A;
            {decls} assign y=a; specify (a=>y)={delay}; endspecify endmodule"
        );
        analyze_source(&source, Path::new("path-pattern.sv"))
    };
    analyze("", "S'{D:1'b1}").unwrap();
    analyze("", "2 + S'{D:1'b1}").unwrap();
    analyze("specparam D=0;", "A'{D:1'b1, default:1'b0}").unwrap();
    for delay in ["A'{D:1'b1, default:1'b0}", "S'{D:D}"] {
        let err = analyze("localparam D=0;", delay).unwrap_err();
        assert!(
            matches!(err.source_error(), AnalyzerError::NonConstantExpression { name, .. } if name == "D"),
            "{delay}: {err}"
        );
    }
}
