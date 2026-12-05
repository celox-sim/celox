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
            matches!(&error, AnalyzerError::InvalidSystemTfCall { name, detail }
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
            matches!(&error, AnalyzerError::InvalidSystemTfCall { name, detail }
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
