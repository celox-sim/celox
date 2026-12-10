use super::*;

sv_backends! {
    // Union overlay reads keep the selected member's state domain in both
    // fixed-size streams and streams that also contain a dynamic operand.
    fn stream_union_member_state_and_operand_evaluation(sim) {
        @setup { let source = r#"
module Top(output bit ok);
    typedef union { bit [7:0] first; logic [7:0] other; } U;
    typedef U Pair[2];
    Pair items;
    int calls;
    function automatic Pair read_pair();
        calls++;
        return items;
    endfunction
    typedef union { byte data[2]; bit [15:0] other; } Word;
    Word words[2];
    int next_calls, i, j;
    byte lanes[2];
    function automatic int next_index();
        return next_calls++;
    endfunction
    logic [7:0] fixed_bits;
    logic [15:0] dynamic_bits;
    byte tail_[];
    initial begin
        items[0].other = 8'bxz01_1010;
        fixed_bits = {>>{items[0]}};
        tail_ = new[1]; tail_[0] = 8'h57;
        dynamic_bits = {>>{items[0], tail_}};
        ok = fixed_bits === 8'h1a && dynamic_bits === 16'h1a57;
        fixed_bits = {>>{read_pair() with [2]}};
        ok &= fixed_bits === 0 && calls == 1;
        {>>{words[next_index()]}} = 16'hABCD;
        ok &= next_calls == 1 && words[0].data[0] == 8'hab && words[0].data[1] == 8'hcd;
        tail_ = new[2]; tail_[0] = 8'h12; tail_[1] = 8'h34;
        {>>{words[next_index()]}} = {>>{tail_}};
        ok &= next_calls == 2 && words[1].data[0] == 8'h12 && words[1].data[1] == 8'h34;
        {>>{items[j], i, lanes[i]}} = 48'hAA00000001BB;
        ok &= i == 1 && lanes[0] == 8'hbb && lanes[1] == 0;
    end
endmodule
"#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("union_stream.sv"))], "Top").four_state(true);
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), 1u32.into());
    }

    // An unpacked union is no bit-stream type (IEEE 1800-2023 6.24.3), so
    // `$cast` assigns nothing between one and a vector of its width, and its
    // type name is not that of a packed union (20.6.1). Verilator and
    // Icarus do not take these calls on an unpacked union, so the case is
    // not a shared one.
    fn unpacked_union_is_no_bit_stream(sim) {
        @setup { let source = r#"
module Top(output int to_vector, to_union, output bit [7:0] raw, wide, output bit named);
    typedef union { bit [7:0] v1; bit [3:0] v2; } u_t;
    u_t u;
    initial begin
        u.v1 = 8'hab;
        raw = 8'h11;
        to_vector = $cast(raw, u);
        to_union = $cast(u, raw);
        wide = u.v1;
        named = $typename(u_t) == "union{bit[7:0] v1;bit[3:0] v2;}Top.u_t";
    end
endmodule
"#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("unpacked_union_is_no_bit_stream.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("to_vector")), 0u32.into());
        assert_eq!(sim.get(sim.signal("to_union")), 0u32.into());
        assert_eq!(sim.get(sim.signal("raw")), 0x11u32.into());
        assert_eq!(sim.get(sim.signal("wide")), 0xabu32.into());
        assert_eq!(sim.get(sim.signal("named")), 1u32.into());
    }
}

/// An unpacked union is not an integral value (IEEE 1800-2023 7.3, unlike
/// a packed union): only assignment from its own type, the conditional
/// operator and the equality operators take a whole value of it.
#[test]
fn unpacked_union_whole_value_uses_are_rejected() {
    let types = "typedef union { bit [7:0] v1; bit [3:0] v2; } u_t; \
                 typedef union { bit [7:0] w1; bit [3:0] w2; } w_t;";
    let mut failures = Vec::new();
    for (body, want) in [
        ("u_t u; initial u = 8'd5;", "not of its type"),
        (
            "u_t values[2]; int x; initial x = values.sum();",
            "array reduction of unpacked union",
        ),
        (
            "u_t values[2]; initial void'(values.min());",
            "unpacked union",
        ),
        (
            "u_t values[2]; initial void'(values.max());",
            "unpacked union",
        ),
        ("u_t u; int x; initial x = u;", "not of its type"),
        (
            "class Box; u_t value; endclass Box b; w_t w; initial begin b = new; b.value = w; end",
            "unpacked union",
        ),
        (
            "typedef union { int n = 1; int a[2] = 4; } invalid_t; invalid_t v;",
            "initializer of union member",
        ),
        ("u_t u; w_t w; initial u = w;", "not of its type"),
        (
            "u_t u; int x; initial x = u + 1;",
            "applied to an unpacked union",
        ),
        (
            "u_t u; initial $display(\"%0d\", u[3]);",
            "applied to an unpacked union",
        ),
        (
            "u_t u; bit [8:0] x; initial x = {u, 1'b0};",
            "applied to an unpacked union",
        ),
        (
            "u_t u; w_t w; bit x; initial x = u == w;",
            "comparing an unpacked union",
        ),
        (
            "u_t u; initial u = '{v1: 8'd5};",
            "a union cannot be the target of an assignment pattern",
        ),
        (
            "u_t u; initial u++;",
            "increment or decrement of an unpacked union",
        ),
        (
            "u_t u; initial u += u;",
            "operator `+=` on an unpacked union",
        ),
        (
            "u_t a[2]; int x; initial x = a[0] + 1;",
            "applied to an unpacked union",
        ),
        (
            "bit sel, x; u_t u; initial x = (sel ? u : 8'd0) == 8'd0;",
            "conditional operands of different types",
        ),
        (
            "bit sel, x; u_t u; w_t w; initial x = (sel ? w : u) === u;",
            "conditional operands of different types",
        ),
        ("u_t [3:0] x;", "packed array of an unpacked union"),
        (
            "typedef union { string s; bit [7:0] b; } s_t; s_t x;",
            "unpacked struct, union",
        ),
        (
            "class C; endclass typedef union { C c; bit b; } c_t; c_t x;",
            "unpacked struct, union",
        ),
        (
            "typedef union { event e; bit b; } e_t; e_t x;",
            "unpacked struct, union",
        ),
        (
            "u_t u; int x; initial if (u) x = 1;",
            "used as a value of another type",
        ),
        (
            "u_t u; int x; initial x = u ? 1 : 2;",
            "used as a value of another type",
        ),
        (
            "u_t u; initial while (u) u.v1 = 0;",
            "used as a value of another type",
        ),
        (
            "u_t u; int a; initial for (int i = 0; u; i++) a = 1;",
            "used as a value of another type",
        ),
        (
            "u_t u; int a; initial case (u) default: a = 1; endcase",
            "used as a value of another type",
        ),
        (
            "u_t u; int a; initial repeat (u) a++;",
            "used as a value of another type",
        ),
        (
            "u_t u; logic clk; int a, b; initial a = repeat (u) @(posedge clk) b;",
            "used as a value of another type",
        ),
        (
            "u_t u; int a; initial #(u) a = 1;",
            "used as a value of another type",
        ),
        (
            "u_t u; bit [7:0] m[256]; int a; initial a = m[u];",
            "used as a value of another type",
        ),
        (
            "u_t u; int x; initial x = $countones(u);",
            "used as a value of another type",
        ),
        (
            "u_t u; int x; initial x = $signed(u);",
            "used as a value of another type",
        ),
        (
            "u_t u; initial $display(\"%0d\", u);",
            "used as a value of another type",
        ),
        (
            "typedef struct { bit [7:0] payload; } s_t; s_t s; u_t u; initial s = '{payload: u};",
            "used as a value of another type",
        ),
        (
            "bit [7:0] arr[2]; u_t u; initial arr = '{u, u};",
            "used as a value of another type",
        ),
        (
            "u_t u; bit x; initial {u, x} = 9'd0;",
            "target of a concatenation assignment",
        ),
        (
            "typedef union { bit v; } o_t; o_t u; initial u = '{v: 1'b1};",
            "a union cannot be the target of an assignment pattern",
        ),
        (
            "u_t u; initial u[0] = 1'b1;",
            "applied to an unpacked union",
        ),
        (
            "u_t u; initial u[3:0] = 4'd1;",
            "applied to an unpacked union",
        ),
        (
            "u_t arr[2]; u_t u; initial arr = u;",
            "used as a value of another type",
        ),
        (
            "u_t a[2], c; initial a = '{c, c};",
            "used as a value of another type",
        ),
        (
            "u_t c; initial wait (c) ;",
            "used as a value of another type",
        ),
        (
            "u_t c; int a; always @(c) a = 1;",
            "used as a value of another type",
        ),
        (
            "u_t u; initial u = {>>{8'hA5}};",
            "streaming concatenation into an unpacked union",
        ),
        ("u_t q[$];", "dynamic container of unpacked unions"),
        ("u_t d[];", "dynamic container of unpacked unions"),
        ("u_t m[int];", "dynamic container of unpacked unions"),
        (
            "typedef struct { u_t m; int k; } s_t; s_t s;",
            "unpacked struct, union",
        ),
        ("u_t arr[2]; initial arr[0] = 8'd5;", "not of its type"),
        ("u_t arr[2]; assign arr[0] = 8'd5;", "not of its type"),
        ("u_t arr[2]; w_t w; initial arr[0] = w;", "not of its type"),
        (
            "w_t w; function u_t f(u_t x = w); return x; endfunction u_t u; initial u = f();",
            "not of its type",
        ),
        (
            "function void f(u_t x); endfunction w_t w; initial f(w);",
            "not of its type",
        ),
        (
            "class C; function u_t get(); u_t t; return t; endfunction endclass",
            "interface of a class method",
        ),
    ] {
        let source = format!("module Top; {types} {body} endmodule");
        let Err(error) = Simulator::from_sv_sources(vec![(&source, Path::new("union.sv"))], "Top")
            .build_cranelift()
        else {
            failures.push(format!("`{body}` was accepted"));
            continue;
        };
        if !error.to_string().contains(want) {
            failures.push(format!("`{body}`: got {error}, expected {want}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A member of an unpacked union is written as a member of a packed one
/// is, also where the union has a single member: an enumerated member
/// takes a value of its base type.
#[test]
fn single_member_union_is_written_as_a_union_member() {
    for members in ["e_t e;", "e_t e; bit [31:0] b;"] {
        let source = format!(
            "module Top(output logic [31:0] y);
                typedef enum {{ A, B }} e_t;
                typedef union {{ {members} }} eu_t;
                eu_t u;
                always_comb begin u.e = 1; y = u.e; end
            endmodule"
        );
        let mut sim = Simulator::from_sv_sources(vec![(&source, Path::new("union.sv"))], "Top")
            .build_cranelift()
            .unwrap_or_else(|error| panic!("`{members}`: {error}"));
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(sim.signal("y")), 1u32.into(), "{members}");
    }
}

/// A port preserves the nominal identity of its union type.
#[test]
fn unpacked_union_ports_reject_incompatible_values() {
    for connection in ["8'd5", "wrong", "array_value"] {
        let want = "systemverilog unpacked union port";
        let source = format!(
            "package p; typedef union {{ bit [7:0] v1; bit [3:0] v2; }} u_t; endpackage \
             module Sub(input p::u_t x); endmodule \
             module Top; union {{ bit [7:0] a; bit [3:0] b; }} wrong; p::u_t array_value[2]; Sub s(.x({connection})); endmodule"
        );
        let Err(error) = Simulator::from_sv_sources(vec![(&source, Path::new("union.sv"))], "Top")
            .build_cranelift()
        else {
            panic!("a connection of `{connection}` to an unpacked union port must be rejected");
        };
        assert!(
            error.to_string().contains(want),
            "`{connection}`: got {error}, want ..{want}.."
        );
    }
}

/// A signal of an interface is a variable of the scope that names it, so
/// one of a union type is a whole union there: it is assigned to a union of
/// its type and no operand. A variable of another module is read as a
/// vector by the scope that names it, so a hierarchical reference to a
/// union is rejected, and a virtual interface is no member of a union.
#[test]
fn unpacked_unions_of_other_scopes() {
    let design = |top: &str| {
        format!(
            "package p; typedef union {{ bit [7:0] v1; bit [3:0] v2; }} u_t; endpackage
             interface I; import p::*; u_t u, values[2]; always_comb begin u.v1 = 8'd9; values[0].v1 = 8'd37; end endinterface
             module Sub; import p::*; u_t u; always_comb u.v1 = 8'd5; endmodule
             module Top(output logic [7:0] y); import p::*; {top} endmodule"
        )
    };
    let build = |top: &str| {
        Simulator::from_sv_sources(vec![(&design(top), Path::new("union.sv"))], "Top")
            .build_cranelift()
    };
    let mut sim = build("I i(); u_t c; always_comb begin c = i.u; y = c.v1; end")
        .unwrap_or_else(|error| panic!("{error}"));
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 9u8.into());
    let mut sim = build("I i(); u_t c; always_comb begin c = i.values[0]; y = c.v1; end").unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 37u8.into());
    let mut sim = build("Sub s(); always_comb y = s.u.v1;").unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 5u8.into());
    for (top, want) in [
        ("I i(); always_comb y = i.values[0];", "not of its type"),
        (
            "I i(); always_comb y = i.u + 8'd1;",
            "applied to an unpacked union",
        ),
        (
            "Sub s(); always_comb y = s.u + 8'd1;",
            "hierarchical reference `s.u` to an unpacked union",
        ),
        (
            "typedef union { virtual I v; bit b; } v_t; v_t x; assign y = 8'd0;",
            "unpacked struct, union",
        ),
    ] {
        let Err(error) = build(top) else {
            panic!("`{top}` must be rejected");
        };
        assert!(
            error.to_string().contains(want),
            "`{top}`: got {error}, want ..{want}.."
        );
    }
}

/// The type of a union is its declaration with the types its members have
/// there (IEEE 1800-2023 6.22.1): elaborations of one declaration whose
/// member is another enumeration are other types, and one whose member is
/// the same enumeration is the same type through a function and an
/// interface.
#[test]
fn union_types_tell_apart_enumerated_members() {
    let design = |top: &str| {
        format!(
            "package p;
                typedef enum logic [1:0] {{ A, B }} ab_t;
                typedef enum logic [1:0] {{ C, D }} cd_t;
             endpackage
             package other; typedef enum logic [1:0] {{ A, B }} same_values_t; endpackage
             interface I #(type T = p::ab_t); typedef union {{ T e; logic [1:0] raw; }} u_t; u_t u;
                always_comb u.raw = 2'd1;
             endinterface
             module Top(output logic [1:0] y); import p::*; {top} endmodule"
        )
    };
    let build = |top: &str| {
        Simulator::from_sv_sources(vec![(&design(top), Path::new("union.sv"))], "Top")
            .build_cranelift()
    };
    let mut sim = build(
        "typedef union { ab_t e; logic [1:0] raw; } l_t;
         l_t a, b;
         function automatic l_t pass(l_t x); return x; endfunction
         always_comb begin a.raw = 2'd1; b = pass(a); y = b.raw; end",
    )
    .unwrap_or_else(|error| panic!("{error}"));
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 1u8.into());
    let mut sim = build("I #(ab_t) i(); I #(ab_t) j(); bit same; always_comb begin same = i.u == j.u; y = {1'b0, same}; end")
        .unwrap_or_else(|error| panic!("{error}"));
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 1u8.into());
    for other in ["cd_t", "other::same_values_t"] {
        let Err(error) = build(&format!(
            "I #(ab_t) i(); I #({other}) j(); bit same; always_comb begin same = i.u == j.u; y = {{1'b0, same}}; end"
        )) else {
            panic!("unions of other enumerations must not compare");
        };
        assert!(
            error.to_string().contains("comparing an unpacked union"),
            "{error}"
        );
    }
}

#[test]
fn unpacked_union_formal_default_uses_its_declared_type() {
    let source = "module Top(output bit [7:0] y);
        typedef union { bit [7:0] data; int value; } u_t;
        u_t u, result;
        function automatic u_t pick(u_t arg = u); return arg; endfunction
        always_comb begin u.data = 8'hb3; result = pick(); y = result.data; end
    endmodule";
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("default.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 0xb3u8.into());
}

#[test]
fn package_qualified_unions_keep_their_declared_type() {
    let build = |statement: &str| {
        let source = format!(
            "package p;
                typedef union {{ bit [7:0] data; int value; }} u_t;
                u_t item;
             endpackage
             module Top(output bit [7:0] y);
                p::u_t source, copy;
                function automatic p::u_t pass(p::u_t arg); return arg; endfunction
                initial begin {statement} end
             endmodule"
        );
        celox::Simulation::from_sv_sources(vec![(&source, Path::new("package.sv"))], "Top").build()
    };
    let mut sim = build(
        "source.data = 8'hc7; p::item = source; copy = p::item; copy = pass(copy); y = copy.data;",
    )
    .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("y")), 0xc7u8.into());
    let Err(error) = build("y = p::item;") else {
        panic!("a whole package union cannot be assigned to an integer");
    };
    assert!(error.to_string().contains("not of its type"), "{error}");
}

#[test]
fn array_of_unions_function_result_preserves_elements() {
    let source = "module Top(output bit [7:0] y);
        typedef union { bit [7:0] data; int value; } u_t;
        typedef u_t array_t[2];
        array_t src, dst;
        function automatic array_t pass(array_t arg); return arg; endfunction
        initial begin
            src[0].data = 8'h3d;
            src[1].data = 8'h81;
            dst = pass(src);
            y = dst[0].data ^ dst[1].data;
        end
    endmodule";
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("array.sv"))], "Top")
        .build()
        .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("y")), 0xbcu8.into());
}

#[test]
fn instance_array_distributes_the_declared_union_element_type() {
    let source = r#"
package p;
    typedef union { real r; logic [128:0] wide; } U;
    typedef union { real r; logic [128:0] wide; } V;
endpackage
module Child(input var p::U u, output logic [128:0] bits_);
    assign bits_ = u.wide;
endmodule
module Top(output wire [128:0] a, b, src_a, src_b);
    p::U u[2];
    logic [128:0] bits_[2];
    Child children[2](.u(u), .bits_(bits_));
    initial begin
        u[0].wide = 129'h1_00000000_00000000_00000000_000000ab;
        u[1].wide = 42;
    end
    assign a = bits_[0]; assign b = bits_[1];
    assign src_a = u[0].wide; assign src_b = u[1].wide;
endmodule
"#;
    let build = |source: &str| {
        celox::Simulation::from_sv_sources(vec![(source, Path::new("instance_array.sv"))], "Top")
            .build_cranelift()
    };
    for ports in [".u(u), .bits_(bits_)", ".u, .bits_", ".*", "u, bits_"] {
        let source = source.replace(".u(u), .bits_(bits_)", ports);
        let mut sim = build(&source).unwrap();
        sim.run_until(1).unwrap();
        let expected = (BigUint::from(1u8) << 128usize) | BigUint::from(0xabu8);
        for (name, want) in [
            ("src_a", expected.clone()),
            ("src_b", 42u32.into()),
            ("a", expected),
            ("b", 42u32.into()),
        ] {
            assert_eq!(sim.get(sim.signal(name)), want, "{name}");
        }
        let invalid = source.replace("p::U u[2]", "p::V u[2]");
        let Err(error) = build(&invalid) else {
            panic!("unrelated union types must be rejected");
        };
        assert!(
            error
                .to_string()
                .contains("systemverilog unpacked union port"),
            "{error}"
        );
    }
}

#[test]
fn query_of_union_result_checks_actuals_without_running_the_function() {
    let source = r#"
module Top(output int width_, calls);
    typedef union { bit [130:0] wide; int other; } U;
    function automatic U make(input int n);
        U u;
        calls++;
        u.other = n;
        return u;
    endfunction
    initial width_ = $bits(make(9));
endmodule
"#;
    let build = |source: &str| {
        celox::Simulation::from_sv_sources(vec![(source, Path::new("query.sv"))], "Top").build()
    };
    let mut sim = build(source).unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("width_")), 131u32.into());
    assert_eq!(sim.get(sim.signal("calls")), 0u32.into());
    let Err(error) = build(&source.replace("make(9)", "make(undeclared_name)")) else {
        panic!("a query must check the unevaluated argument");
    };
    assert!(error.to_string().contains("undeclared_name"), "{error}");
}

#[test]
fn union_port_reads_a_static_class_property() {
    let source = r#"
package p;
    typedef union { bit [7:0] a; int b; } U;
    class Box; static U value; endclass
endpackage
module Child(input var p::U u, output int y);
    always_comb y = u.b;
endmodule
module Top(output int y);
    import p::*;
    U tmp;
    initial begin tmp.b = 31; Box::value = tmp; end
    Child c(.u(Box::value), .y);
endmodule
"#;
    let build = |source: &str| {
        celox::Simulation::from_sv_sources(vec![(source, Path::new("static_property.sv"))], "Top")
            .build()
    };
    let mut sim = build(source).unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("y")), 31u32.into());

    // References to members of dynamic variables are procedural (6.21).
    let dynamic = source
        .replace("static U value", "U value")
        .replace("U tmp;", "Box box_ = new; U tmp;")
        .replace("Box::value", "box_.value");
    let Err(error) = build(&dynamic) else {
        panic!("a module port cannot reference an instance property");
    };
    assert!(
        error.to_string().contains("non-static class property"),
        "{error}"
    );
}
