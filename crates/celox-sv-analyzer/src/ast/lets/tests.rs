use std::path::Path;

use celox_sv_syntax::{DataTypeKind, Declarations, ExprKind};

use crate::source_tree::parse_source;

fn expand(source: &str) -> Result<Declarations, String> {
    parse_source(source, Path::new("lets.sv"))
        .map(|tree| tree.into_declarations())
        .map_err(|error| error.to_string())
}

fn expanded(source: &str) -> Declarations {
    expand(source).unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// The calls of `f` and the names `f` left in the expressions of `tree`.
fn calls_of_f(tree: &Declarations) -> usize {
    let callees = tree
        .expression_nodes()
        .filter_map(|(_, node)| match &node.kind {
            ExprKind::Call { expression, .. } => Some(*expression),
            _ => None,
        })
        .collect::<Vec<_>>();
    callees
        .into_iter()
        .filter(|callee| matches!(&tree.expression(*callee).kind, ExprKind::Name(name) if name.value() == "f"))
        .count()
}

/// A `let` of a module is expanded where it is called, with positional,
/// named, empty and default actuals; one called before its declaration, one
/// that calls itself, a call with an unknown or repeated formal or too many
/// actuals, and duplicate declarations or a `let` in an unsupported scope
/// are rejected (IEEE 1800-2023 11.12, 13.5.4).
#[test]
fn let_calls_expand_and_bind_their_actuals() {
    for source in [
        "module M; logic a; let f(x, y = 1) = x + y; initial a = f(.x(a)); endmodule",
        "module M; logic a; let f(x, y = 1) = x + y; initial a = f(a, ); endmodule",
        "module M; logic a; let f(x = 0) = x; initial a = f(.x()); endmodule",
        "module M; logic a; let f = a; initial a = f; endmodule",
        "module M; (* keep *) let f(x) = x; initial $display(f(1)); endmodule",
        "module M; function automatic int g(int i); let f(x) = i + x; return f(1); endfunction endmodule",
        "module M; initial begin int a; let f = a; begin int b; $display(f); end end endmodule",
        "module M; if (1) begin : g let f(x) = x; initial $display(f(3)); end endmodule",
    ] {
        assert_eq!(calls_of_f(&expanded(source)), 0, "{source}");
    }
    for (source, message) in [
        (
            "module M; initial $display(f(1)); let f(x) = x; endmodule",
            "used before its declaration",
        ),
        (
            "module M; let f(x) = f(x) + 1; initial $display(f(1)); endmodule",
            "calls itself",
        ),
        (
            "module M; let f(x) = x; initial $display(f(.y(1))); endmodule",
            "no formal named `y`",
        ),
        (
            "module M; let f(x) = x; initial $display(f(1, 2)); endmodule",
            "2 actuals for 1 formals",
        ),
        (
            "module M; let f(x = 1) = x; initial $display(f(.x(), .x(2))); endmodule",
            "formal `x` is bound twice",
        ),
        (
            "module M; let f(x) = x; initial $display(f()); endmodule",
            "no actual for formal `x`",
        ),
        ("package P; let f(x) = x; endpackage", "outside a module"),
        (
            "module M; if (1) begin : g let f(x) = x; let f = 1; end endmodule",
            "declared twice in the same scope",
        ),
    ] {
        let error = expand(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert!(error.contains(message), "{source}: {error}");
    }
}

/// A call captures signals and parameters of its declaring module when the caller shadows
/// them. A hidden local or genvar with no qualified binding is diagnosed.
/// A sibling scope or nested module does not hide names in the caller.
#[test]
fn let_bodies_resolve_their_names_where_they_are_declared() {
    for source in [
        "module M; logic a; let f = a; initial begin int a; $display(f); end endmodule",
        "module M; logic a; let f(x) = x + a; function int g(int a); return f(1); endfunction endmodule",
        "module M; logic a; let f = a; initial begin int a; end initial $display(f); endmodule",
        "module M; logic a; let f = a; module N; logic a; endmodule initial $display(f); endmodule",
        "module M; localparam int i = 5; let f = i; for (genvar i = 0; i < 2; i++) begin : g \
         initial $display(f); end endmodule",
        "module M; localparam int i = 5; let f = i; for (genvar i = 0; i < 2; i++) begin : g end \
         initial $display(f); endmodule",
    ] {
        assert_eq!(calls_of_f(&expanded(source)), 0, "{source}");
    }
    let source =
        "module M; initial begin int a; let f = a; begin int a; $display(f); end end endmodule";
    let error = expand(source).expect_err("the call shadows the captured procedural variable");
    assert!(error.contains("declares again"), "{source}: {error}");
    let tree = expanded(
        "module M; let f(x) = x + 1; initial begin int f; f = 2; end \
         module N; function int f(int x); return x; endfunction initial $display(f(1)); endmodule \
         endmodule",
    );
    assert_eq!(calls_of_f(&tree), 1);
}

#[test]
fn a_generate_parameter_hiding_a_let_is_a_free_name() {
    let source = "module M(output int y); let f = 1; \
        if (1) begin : outer_scope localparam int f = 2; let g = f; \
            if (1) begin : inner_scope localparam int f = 3; assign y = g; end \
        end endmodule";
    let error = expand(source).expect_err("capturing the inner f changes g");
    assert!(error.contains("whose body names `f`"), "{error}");
}

#[test]
fn a_hidden_let_adds_no_free_names_to_its_shadow() {
    let tree = expanded(
        "module M(output int y); localparam int x = 1; let f = x; \
         if (1) begin : outer_scope localparam int f = 2; let g = f; \
             if (1) begin : inner_scope localparam int x = 3; assign y = g; end \
         end endmodule",
    );
    let assign = tree.assign_statements[0].tokens;
    assert!(tree.expression_nodes().any(|(_, node)| {
        assign.start <= node.tokens.start && node.tokens.end <= assign.end
            && matches!(node.kind, ExprKind::Group(inner)
                if matches!(&tree.expression(inner).kind, ExprKind::Name(name) if name.value() == "f"))
    }));
}

/// What follows the name of a covergroup is not the module's to bind: a
/// formal, a coverpoint or a cross item of the name of a `let` is no call
/// of it, whether the `let` is declared before or after the covergroup
/// (IEEE 1800-2023 19.3, 19.6.1), and stays the name it is.
#[test]
fn names_inside_covergroups_are_no_let_calls() {
    for (source, names) in [
        (
            "module M; logic clk; logic [3:0] a, b, t; let f(x, y) = x + y; \
             assign t = f(a, b); \
             covergroup cg(int f) @(posedge clk); coverpoint a { bins lo = {[0:f]}; } endgroup \
             endmodule",
            1,
        ),
        (
            "module M; logic clk; logic [3:0] a, b, t; \
             covergroup cg @(posedge clk); f: coverpoint a; hi: coverpoint b; \
             x: cross f, hi { bins s = x with (f + hi < 4); } endgroup \
             let f = a + b; assign t = f; endmodule",
            // The cross item and the name in the `with` expression.
            2,
        ),
        (
            "module M; logic [3:0] a, b, t; let f = a + b; assign t = f; \
             covergroup cg(int f); coverpoint a iff (a < f) { bins lo = {[0:f]}; } endgroup \
             endmodule",
            2,
        ),
    ] {
        let tree = expanded(source);
        let covergroup = &tree.covergroups[0];
        let kept = tree
            .expression_nodes()
            .filter(|(_, node)| {
                covergroup.header.end <= node.tokens.start
                    && node.tokens.end <= covergroup.tokens.end
                    && matches!(&node.kind, ExprKind::Name(name) if name.value() == "f")
            })
            .count();
        assert_eq!(kept, names, "{source}");
        // The call or the name outside the covergroup is expanded: it is
        // the parenthesized body.
        let assign = tree.assign_statements[0].tokens;
        assert!(
            tree.expression_nodes().any(|(_, node)| {
                assign.start <= node.tokens.start
                    && node.tokens.end <= assign.end
                    && matches!(&node.kind, ExprKind::Group(_))
            }),
            "{source}"
        );
    }
    // Unshadowed `let` calls inside covergroups now expand (IEEE 1800-2023 11.12).
    let unshadowed = "module M; logic [3:0] a, t; let f(x) = x + 1; assign t = f(a); \
                      covergroup cg; coverpoint f(a) { bins lo = {f(0)}; } endgroup endmodule";
    let tree = expanded(unshadowed);
    assert_eq!(calls_of_f(&tree), 0, "{unshadowed}");
    let covergroup = &tree.covergroups[0];
    let groups = tree
        .expression_nodes()
        .filter(|(_, node)| {
            covergroup.header.end <= node.tokens.start
                && node.tokens.end <= covergroup.tokens.end
                && matches!(&node.kind, ExprKind::Group(_))
        })
        .count();
    assert!(
        groups >= 2,
        "expected expanded let groups inside covergroup, got {groups}"
    );
}

/// A formal used in a type operator is replaced there too: the expansion's
/// `type(...)` operand is the actual (11.12).
#[test]
fn let_formals_are_replaced_inside_type_operators() {
    let tree = expanded(
        "module M; logic [7:0] a; let same(x) = type(x) == type(logic [7:0]); \
         initial $display(same(a)); endmodule",
    );
    let operands = tree
        .types
        .iter()
        .filter_map(|data_type| match data_type.kind {
            DataTypeKind::TypeOf(operand) => Some(&tree.expression(operand).kind),
            _ => None,
        })
        .collect::<Vec<_>>();
    // The declaration's own operand, and the call's: the parenthesized `a`.
    assert!(
        operands
            .iter()
            .any(|kind| matches!(kind, ExprKind::Name(name) if name.value() == "x"))
    );
    assert!(operands.iter().any(|kind| matches!(kind,
        ExprKind::Group(inner) if matches!(&tree.expression(*inner).kind, ExprKind::Name(name) if name.value() == "a"))));
}

/// A deep body expands without the thread's stack.
#[test]
fn deep_let_bodies_expand_iteratively() {
    let depth = 50_000;
    let source = format!(
        "module M; logic a; let f(x) = {}x{}; initial $display(f(a)); endmodule",
        "(".repeat(depth),
        ")".repeat(depth)
    );
    let expanded = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || parse_source(&source, Path::new("deep_let.sv")).is_ok())
        .unwrap()
        .join()
        .unwrap();
    assert!(expanded);
}

#[test]
fn nested_let_formals_preserve_the_inner_declarations_bindings() {
    let ir = crate::analyze_source(
        "module M; localparam int P = 7; let f = P; let h(P) = f + P; \
         localparam int X = h(3); endmodule",
        Path::new("nested_let.sv"),
    )
    .unwrap();
    let x = ir.modules()[0]
        .parameters()
        .iter()
        .find(|p| p.name() == "X")
        .unwrap();
    assert_eq!(x.resolved_value(), Some(10));
}

#[test]
fn captured_parameters_are_available_in_dependent_initializers() {
    let ir = crate::analyze_source(
        "module M #(parameter int P = 3); let f = P; \
         function automatic int width(input int P); return f; endfunction \
         let count(P) = f; localparam X = {width(0){1'b1}}, Y = {count(0){1'b1}}; endmodule",
        Path::new("let_replication_count.sv"),
    )
    .unwrap();
    let x = ir.modules()[0]
        .parameters()
        .iter()
        .find(|p| p.name() == "X")
        .unwrap();
    assert_eq!(x.resolved_value(), Some(7));
    let y = ir.modules()[0]
        .parameters()
        .iter()
        .find(|p| p.name() == "Y")
        .unwrap();
    assert_eq!(y.resolved_value(), Some(7));
}
