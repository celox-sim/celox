//! Constant expressions: part-select bounds (IEEE 1800-2023 11.5.1) and
//! parameter values (6.20.2).
use super::*;

fn module(body: &str) -> Result<Ir, AnalyzerError> {
    let source = format!(
        "module top(input wire [2:0] N, input wire [7:0] In, output reg [7:0] Out); \
         {body} endmodule"
    );
    analyze_source(&source, Path::new("selects.sv"))
}

#[test]
fn attribute_values_require_constants_in_the_selected_scope() {
    for (body, variable) in [
        ("integer x; (* attr = x *) initial Out = x;", "x"),
        ("(* flag, attr = $clog2(N + 1) *) initial Out = 1;", "N"),
        ("initial (* attr = In[0] *) Out = 2;", "In"),
    ] {
        let error = module(body).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::NonConstantExpression { construct, name }
                if construct == "an attribute value" && name == variable),
            "{body}: {error}"
        );
    }
    for body in [
        "parameter P = 3; (* flag, attr = P+1, width = $bits(In) *) initial Out = P;",
        "initial begin localparam N = 2; (* attr = N *) Out = N; end",
        "always @(*) Out = In; (* attr = 1 *) wire t;",
    ] {
        module(body).unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

#[test]
fn attribute_values_can_select_class_parameters_through_handles() {
    for body in [
        "class C; parameter int P = 3; endclass C c; (* attr = c.P *) wire w;",
        "class C #(parameter int P = 3); endclass C #(6) c; (* attr = c.P + 1 *) wire w;",
    ] {
        module(body).unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

#[test]
fn attribute_values_still_reject_class_property_reads() {
    let error = module(
        "class C; parameter int P = 3; int data; endclass C c;
         (* attr = c.P + c.data *) wire w;",
    )
    .unwrap_err();
    assert!(
        matches!(error.source_error(), AnalyzerError::NonConstantExpression { construct, name }
            if construct == "an attribute value" && name == "c"),
        "{error}"
    );
}

#[test]
fn rejects_part_selects_with_variable_bounds() {
    for body in [
        "wire [7:0] A; assign A[7:1] = In[7:N];",
        "wire [7:0] A; assign A[7:1] = In[N:1];",
        "initial Out[7:N] = In[7:1];",
        "initial Out[N:0] = In[7:1];",
        "reg [15:0] m, a; always @(posedge In[0]) begin m = 1; a[15*m:0] = 1; end",
    ] {
        let error = module(body).unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::NonConstantExpression { construct, .. }
                    if construct == "a bound of a part-select"
            ),
            "{body}: {error}"
        );
    }
}

/// A method of an object is no constant function (IEEE 1800-2023 13.4.3):
/// it is no operand of a constant expression of code that runs at
/// simulation time, such as a bound of a part-select (11.5.1).
#[test]
fn rejects_constant_operands_that_call_methods_of_objects() {
    for (statement, construct) in [
        ("r = v[obj.f(3):0];", "a bound of a part-select"),
        ("r = v[7:obj.f(4)];", "a bound of a part-select"),
        (
            "r = v[1 +: obj.f(2)];",
            "the width of an indexed part-select",
        ),
        ("r = {obj.f(2){2'b01}};", "the count of a replication"),
        (
            "r = {<<obj.f(4){8'h12}};",
            "the slice size of a streaming concatenation",
        ),
    ] {
        let source = format!(
            "class K; function int f(int a); return a; endfunction endclass
            module Top(output int r);
                logic [7:0] v = 8'h5a;
                K obj;
                initial begin obj = new; {statement} end
            endmodule"
        );
        let error = analyze_source(&source, Path::new("methods.sv")).unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::NonConstantMethodCall { construct: c, name }
                    if c == construct && name == "obj.f"
            ),
            "{statement}: {error}"
        );
    }
    // A built-in method whose result depends on its variable's value reads
    // the variable (11.5.1).
    for statement in ["r = v[t.len():0];", "r = v[7:t.len()];"] {
        let source = format!(
            "module Top(output int r);
                logic [7:0] v = 8'h5a;
                string t = \"abc\";
                initial r = {statement}
            endmodule"
        );
        let source = source.replace("r = r = ", "r = ");
        let error = analyze_source(&source, Path::new("methods.sv")).unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::NonConstantExpression { name, .. } if name == "t"
            ),
            "{statement}: {error}"
        );
    }
    // A slice of a queue has variable bounds (7.10.1), and the start of an
    // indexed part-select a variable position, which a method gives too. A
    // built-in method of an enum is constant (6.19.5), also `next` and
    // `prev` of a constant, and `num`, `first` and `last` of any enum
    // value; a data query does not evaluate its operand (20.6), nor does a
    // type operator (6.23); and a replication of strings may have a
    // variable count (11.4.12.2), also of a conditional of strings.
    for statement in [
        "q2 = q[obj.f(0):obj.f(1)];",
        "r = v[obj.f(1) +: 2];",
        "r = v[e.num():0];",
        "r = v[e.last():e.first()];",
        "r = v[1 +: $bits(obj.g())];",
        "r = v[p.next():0];",
        "r = v[e.next().num():0];",
        "r = v[e.next().prev().last():e.first()];",
        "r = {<<type(obj.g()){v}};",
        "r = v[p.next().prev():0];",
        "s = {obj.f(2){t}};",
        "s = {obj.f(2){flag ? s : t}};",
    ] {
        let source = format!(
            "class K;
                function int f(int a); return a; endfunction
                function bit [1:0] g(); return 0; endfunction
            endclass
            module Top(output int r);
                typedef enum {{A, B, C}} e_t;
                localparam string S = \"abc\";
                logic [7:0] v = 8'h5a;
                int q[$] = '{{1, 2, 3}};
                int q2[$];
                e_t e;
                localparam e_t p = B;
                bit flag = 1;
                string s, t = \"ab\";
                K obj;
                initial begin obj = new; {statement} end
            endmodule"
        );
        analyze_source(&source, Path::new("methods.sv"))
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
}

#[test]
fn accepts_part_selects_with_constant_bounds() {
    for body in [
        "localparam L = 3; initial Out[L:0] = In[7:L+1];",
        "parameter P = 2; initial Out[P*2+1:P] = In[3:0];",
        "for (genvar i = 0; i < 2; i++) begin : g assign Out[i*4+3:i*4] = In[i*4+3:i*4]; end",
        "initial Out[N +: 2] = In[1:0];",
        "initial Out[N] = In[N];",
        "function automatic [3:0] f(input [7:0] v); localparam W = 4; return v[W-1:0]; endfunction \
         initial Out[3:0] = f(In);",
    ] {
        module(body).unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

/// A parameter value is a constant expression (IEEE 1800-2023 6.20.2,
/// 11.2.1), also through the defaults of a constant function call (13.4.3).
#[test]
fn rejects_parameter_values_that_read_variables() {
    for (body, construct, name) in [
        (
            "integer Value1; parameter Value2 = Value1;",
            "the value of parameter `value2`",
            "value1",
        ),
        (
            "integer a; integer b; function integer k(integer i, integer j = a+b); k = i + j; endfunction \
             localparam integer result = k(3);",
            "the default of argument `j` of function `k`",
            "a",
        ),
    ] {
        let source = format!("module test(); {body} endmodule");
        let error = analyze_source(&source, Path::new("parameters.sv")).unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::NonConstantExpression { construct: c, name: n }
                    if c.to_lowercase().starts_with(construct) && n.to_lowercase() == name
            ),
            "{body}: {error}"
        );
    }
    for body in [
        "integer v; localparam W = $bits(v);",
        "localparam A = 2; parameter B = A * 3;",
        "integer a; function automatic [3:0] f(integer j = a); return j; endfunction \
         localparam W = $bits(f());",
        // A pattern key names a member, not the variable of that name.
        "typedef struct packed { logic [7:0] opcode; } e_t; logic [7:0] opcode; \
         localparam e_t ENTRY = '{opcode: 8'h40};",
        "integer a; function integer k(integer i, integer j = a); k = i + j; endfunction \
         localparam integer result = k(3, 4);",
        "integer a; function integer k(integer i, integer j = 1); k = i + j; endfunction \
         localparam integer result = k(3); initial a = k(a);",
    ] {
        let source = format!("module test(); {body} endmodule");
        analyze_source(&source, Path::new("parameters.sv"))
            .unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

/// No constant value satisfies a parameter that depends on itself.
#[test]
fn rejects_parameters_that_depend_on_their_own_value() {
    for body in [
        "parameter PARAMB = PARAMB + 6;",
        "parameter PARAMB = PARAMA; parameter PARAMA = PARAMB;",
        "parameter real PARAMB = PARAMB + 1.0;",
        "parameter A = C; localparam B = A; localparam C = B + 1;",
    ] {
        let source = format!("module top; {body} initial $display(\"x\"); endmodule");
        let error = analyze_source(&source, Path::new("parameters.sv")).unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::CircularParameter { .. }
            ),
            "{body}: {error}"
        );
    }
    for body in [
        "parameter A = 1; parameter B = A + A;",
        "parameter B = A; parameter A = 3;",
        // A data query does not evaluate its operand.
        "parameter int A = $bits(B), B = $bits(A);",
        // A pattern key names a member, not the parameter of that name.
        "typedef struct packed { logic [3:0] A; } T; parameter T X = '{A: 1}; parameter A = X.A;",
        "parameter A = 1; if (1) begin : g localparam A2 = A; end",
    ] {
        let source = format!("module top; {body} endmodule");
        analyze_source(&source, Path::new("parameters.sv"))
            .unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

#[test]
fn constant_calls_in_later_indices_of_interface_arrays_are_scanned() {
    // Each index of an element of a multidimensional interface array is a
    // constant expression (IEEE 1800-2023 23.6), also past the first, so the
    // scan of the constant calls lowers its function. A caller of the
    // analyzer gets no second analysis with every function lowered.
    let source = "interface Cell;
            int value;
        endinterface
        module Top(output int y);
            function automatic int pick();
                int r = 0;
                for (int i = 0; i < 1; i++) r++;
                return r;
            endfunction
            Cell grid[2][2]();
            initial #1 y = grid[0][pick()].value;
        endmodule";
    analyze_source(source, Path::new("grid.sv")).unwrap();
}

#[test]
fn rejects_type_operands_whose_dimensions_call_methods_of_objects() {
    // A type operator does not evaluate its operand (IEEE 1800-2023 6.23),
    // but the dimensions of a type are constant expressions.
    let source = "class K;
            function int f(int a); return a; endfunction
        endclass
        module Top(output int r);
            logic [7:0] v = 8'h5a;
            K obj;
            initial begin obj = new; r = {<<type(logic [obj.f(1):0]){v}}; end
        endmodule";
    let error = analyze_source(source, Path::new("methods.sv")).unwrap_err();
    assert!(error.to_string().contains("obj.f"), "{error}");
}
