//! Unpacked structures (IEEE 1800-2023 7.2).

use super::*;

sv_backends! {

    fn comb_reads_observe_all_child_record_rows_after_one_settle(sim) {
        @setup {
            let source = r#"
                typedef struct { int n = 7; } item_t;
                module Child(input int x, output item_t row[2]);
                    always_comb row = '{'{n: x}, '{n: 0}};
                endmodule
                module Partial(input int x, output item_t row[2]);
                    always_comb row[0].n = x;
                endmodule
                module Top(input int x, output int result, untouched, copied);
                    item_t dst[3][2];
                    Child a(x, dst[0]);
                    Partial b(x + 1, dst[1]);
                    always_comb result = dst[0][0].n + dst[1][0].n;
                    always_comb untouched = dst[1][1].n;
                    always_comb copied = dst[2][0].n;
                    always_comb dst[2] = dst[0];
                endmodule
            "#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("row_order.sv"))], "Top");
        let input = sim.signal("x");
        for x in [1u32, 22, 4] {
            sim.modify(|io| io.set(input, x)).unwrap();
            assert_eq!(sim.get(sim.signal("result")), BigUint::from(2 * x + 1));
            assert_eq!(sim.get(sim.signal("untouched")), BigUint::from(7u32));
            assert_eq!(sim.get(sim.signal("copied")), BigUint::from(x));
        }
    }

    fn nba_stages_real_struct_members_at_their_own_precision(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output logic [63:0] wide_bits, output logic [31:0] narrow_bits);
                struct { real wide; shortreal narrow; } s;
                initial begin
                    s.wide <= 1.5;
                    s.narrow <= -2.25;
                    #1;
                    wide_bits = $realtobits(s.wide);
                    narrow_bits = $shortrealtobits(s.narrow);
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("real_nba.sv"))], "Top");
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("wide_bits")), BigUint::from(1.5f64.to_bits()));
        assert_eq!(sim.get(sim.signal("narrow_bits")), BigUint::from((-2.25f32).to_bits()));
    }

    fn edge_nba_masks_cover_every_bit_of_real_members(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output logic [63:0] wide_bits, output logic [31:0] narrow_bits);
                struct { real wide; shortreal narrow; } s;
                bit clk;
                initial #1 clk=1;
                always @(posedge clk) begin
                    s.wide = -7.0;
                    s.narrow = 4.5;
                    s.wide <= 1.5;
                    s.narrow <= -2.25;
                end
                assign wide_bits = $realtobits(s.wide);
                assign narrow_bits = $shortrealtobits(s.narrow);
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("edge_real_nba.sv"))], "Top");
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("wide_bits")), BigUint::from(1.5f64.to_bits()));
        assert_eq!(sim.get(sim.signal("narrow_bits")), BigUint::from((-2.25f32).to_bits()));
    }

    fn comb_output_and_inout_copy_the_bits_of_a_single_real_member(sim) {
        @setup {
            let source = r#"module Top(input int i, output logic [63:0] filled, bumped);
                typedef struct { real v; } S;
                S dst;
                function automatic void fill(input int value, output S s);
                    s = '{value + 0.5};
                endfunction
                function automatic void bump(inout S s);
                    s.v = s.v + 0.25;
                endfunction
                always_comb begin
                    fill(i, dst);
                    filled = $realtobits(dst.v);
                    bump(dst);
                    bumped = $realtobits(dst.v);
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("real_output.sv"))], "Top");
        let input = sim.signal("i");
        for value in [1u8, 7] {
            sim.modify(|io| io.set(input, value)).unwrap();
            assert_eq!(sim.get(sim.signal("filled")), BigUint::from((f64::from(value) + 0.5).to_bits()));
            assert_eq!(sim.get(sim.signal("bumped")), BigUint::from((f64::from(value) + 0.75).to_bits()));
        }
    }

    fn unpacked_struct_top_level_member_ports(sim) {
        @setup {
            let source = r#"
                typedef struct { bit [7:0] a; bit [3:0] b; } pair_t;
                module Top(input pair_t i, output pair_t o, output bit same);
                    always_comb begin
                        o = i;
                        o.b = i.b + 1;
                    end
                    assign same = i == o;
                endmodule
            "#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct_ports.sv"))], "Top");
        let ia = sim.signal("i.a");
        let ib = sim.signal("i.b");
        let oa = sim.signal("o.a");
        let ob = sim.signal("o.b");
        let same = sim.signal("same");
        for (a, b) in [(0x12u8, 3u8), (0xfe, 15)] {
            sim.modify(|io| { io.set(ia, a); io.set(ib, b); }).unwrap();
            assert_eq!(sim.get(oa), BigUint::from(a));
            assert_eq!(sim.get(ob), BigUint::from((b + 1) & 15));
            assert_eq!(sim.get(same), BigUint::from(0u8));
        }
    }

    fn structure_properties_hide_module_variables(sim) {
        @setup {
            let source = r#"module Top(output int value);
                typedef struct { int a; int b; } pair_t;
                int p;
                class C;
                    pair_t p;
                    function int first();
                        p.a = 7;
                        return p.a;
                    endfunction
                endclass
                initial begin
                    C c;
                    c = new;
                    p = 3;
                    value = c.first() * 10 + p;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(73u8));
    }

    fn structure_properties_in_for_headers_and_method_precedence(sim) {
        @setup {
            let source = r#"module Top(output int value);
                typedef struct { int a; int b; } pair_t;
                function int get();
                    return 5;
                endfunction
                class H;
                    pair_t p;
                    function pair_t get();
                        return '{4, 2};
                    endfunction
                    function int run();
                        int n;
                        for (p = '{0, 0}; p.a < 3; p = '{p.a + 1, p.b + 2}) n++;
                        p = get();
                        return n * 100 + p.a * 10 + p.b;
                    endfunction
                endclass
                initial begin
                    H h;
                    h = new;
                    value = h.run();
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(342u16));
    }

    fn container_elements_with_packed_and_process_members(sim) {
        @setup {
            let source = r#"module Top(output bit [3:0] code, output bit [7:0] header,
                    output bit null_process, output int changes);
                timeunit 1ps / 1ps;
                typedef struct packed { bit [3:0] code; bit [3:0] kind; } header_t;
                typedef struct { header_t header; string s; } element_t;
                typedef struct { process p; logic flag; } waiter_t;
                typedef struct { string name; bit flag; } entry_t;
                entry_t q[$];
                initial begin
                    element_t r[$];
                    waiter_t w[];
                    r.push_back('{8'hA5, "a"});
                    code = r[0].header.code;
                    header = r[0].header;
                    w = new[1];
                    null_process = w[0].p == null;
                    q.push_back('{"x", 0});
                    #1 q[0] = '{"x", 1};
                end
                initial begin
                    @(q[0].flag);
                    changes = 1;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top")
            .four_state(true);
        sim.run_until(5).unwrap();
        for (name, value) in [("code", 0xau8), ("header", 0xa5), ("null_process", 1), ("changes", 1)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    fn constructors_in_structure_patterns(sim) {
        @setup {
            let source = r#"module Top(output bit ok);
                class Node;
                    string n;
                    function new();
                        n = "made";
                    endfunction
                endclass
                typedef struct { Node n; int k; } handle_t;
                initial begin
                    handle_t h;
                    h = '{n: new(), k: 1};
                    ok = h.n.n == "made" && h.k == 1;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let ok = sim.signal("ok");
        assert_eq!(sim.get(ok), BigUint::from(1u8));
    }
    fn static_task_structure_arguments_are_shared(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output int first, output int second);
                typedef struct { int a; string s; } row_t;
                task show(input row_t r, output int seen);
                    #2 seen = r.a * 10 + r.s.len();
                endtask
                initial show('{1, "x"}, first);
                initial #1 show('{2, "yy"}, second);
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(4).unwrap();
        let (first, second) = (sim.signal("first"), sim.signal("second"));
        assert_eq!(sim.get(first), BigUint::from(22u8));
        assert_eq!(sim.get(second), BigUint::from(22u8));
    }
    fn unknown_record_members_and_properties_are_not_folded(sim) {
        @setup {
            let source = r#"module Top(output int value);
                typedef struct { string name; logic flag; } row_t;
                class H;
                    logic f;
                endclass
                initial begin
                    row_t q[$];
                    row_t d[];
                    H h;
                    h = new;
                    q.push_back('{name: "a", flag: 'x});
                    value = 0;
                    if (q[0].flag || !q[0].flag) value += 1;
                    else value += 10;
                    if (h.f || !h.f) value += 100;
                    else value += 1000;
                    d = new[2];
                    if ((d[0] == d[1]) || (d[0] != d[1])) value += 10000;
                    else value += 100000;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top")
            .four_state(true);
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(101010u32));
    }
    fn equal_record_updates_preserve_event_waits(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output bit done, output int changes);
                typedef struct { string name; int value; } row_t;
                row_t q[$], d[];
                int count, before_count;
                initial begin
                    q.push_back('{"a", 1});
                    d = new[1];
                    #1 before_count = count;
                    d[0] = d[0];
                    d[0] = '{default: 0, name: ""};
                    q[0] = q[0];
                    q[0] = '{{"a"}, 1};
                    #1 q = '{'{"a", 1}};
                    #1 done = count == before_count;
                    q[0] = '{"b", 1};
                    #1 changes = count - before_count;
                end
                always @(q or d) count = count + 1;
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(4).unwrap();
        let (done, changes) = (sim.signal("done"), sim.signal("changes"));
        assert_eq!(sim.get(done), BigUint::from(1u8));
        assert_eq!(sim.get(changes), BigUint::from(1u8));
    }
    fn static_nested_string_initializers(sim) {
        @setup {
            let source = r#"module Top(output int n);
                typedef struct { string s; } in_t;
                typedef struct { in_t i; } out_t;
                initial repeat (2) begin
                    static out_t o = '{'{"abc"}};
                    n = n * 10 + o.i.s.len();
                    o.i.s = {o.i.s, "d"};
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let n = sim.signal("n");
        assert_eq!(sim.get(n), BigUint::from(34u8));
    }
    fn explicit_static_structures_of_repeating_processes(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output int out);
                typedef struct { int a; string s; } row_t;
                int source = 5;
                logic clk = 0;
                always #1 clk = ~clk;
                always @(posedge clk) begin
                    static row_t r = '{a: source, s: "x"};
                    r.a++;
                    out = r.a * 10 + r.s.len();
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(4).unwrap();
        let out = sim.signal("out");
        assert_eq!(sim.get(out), BigUint::from(71u8));
    }
    fn enumeration_methods_of_container_element_members(sim) {
        @setup {
            let source = r#"module Top(output bit done);
                typedef enum { STARTED, FINISHED } state_e;
                typedef struct { state_e state; string tag; } rec_t;
                typedef struct { state_e state; int n; } flat_t;
                initial begin
                    rec_t m[int];
                    flat_t q[$];
                    string s;
                    m[2] = '{STARTED, "x"};
                    q.push_back('{FINISHED, 3});
                    s = {m[2].state.name(), " ", q[0].state.name, " ", m[2].state.next().name()};
                    done = s == "STARTED FINISHED FINISHED" && q[0].state.prev() == STARTED;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let done = sim.signal("done");
        assert_eq!(sim.get(done), BigUint::from(1u8));
    }
    fn property_bound_structure_references_forward_and_capture(sim) {
        @setup {
            let source = r#"module Top(output int value);
                typedef struct { int a; string s; } pair_t;
                class H;
                    pair_t p;
                endclass
                int arr[2];
                function automatic void set_pair(output pair_t p);
                    p = '{7, "s"};
                endfunction
                function automatic void bump_pair(inout pair_t p);
                    p.a++;
                    p.s = {p.s, "!"};
                endfunction
                function automatic void forward(ref pair_t r);
                    set_pair(r);
                    bump_pair(r);
                endfunction
                function automatic void place(ref pair_t r);
                    {r.a, arr[r.a]} = {32'd1, 32'd7};
                endfunction
                initial begin
                    H h;
                    pair_t v;
                    h = new;
                    forward(h.p);
                    forward(v);
                    value = h.p.a * 1000 + v.a * 100 + h.p.s.len() * 10 + v.s.len();
                    h.p.a = 0;
                    place(h.p);
                    value = value * 100 + h.p.a * 10 + arr[0] + arr[1];
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(882217u32));
    }
    fn redeclared_structure_properties_hide_their_members(sim) {
        @setup {
            let source = r#"module Top(output int value);
                typedef struct { int a; int b; } pair_t;
                typedef struct { int a; } one_t;
                class Base;
                    pair_t p;
                endclass
                class Derived extends Base;
                    one_t p;
                    function int sum();
                        return p.a * 100 + super.p.a * 10 + super.p.b;
                    endfunction
                endclass
                initial begin
                    Derived d;
                    Base b;
                    d = new;
                    b = d;
                    d.p.a = 1;
                    b.p = '{2, 3};
                    value = d.sum() * 10 + d.p.a;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(1231u16));
    }
    fn structure_members_of_class_typedefs(sim) {
        @setup {
            let source = r#"module Top(output int value);
                class Base;
                    typedef enum { NEVER, STARTED, FINISHED } rs_e;
                endclass
                class C extends Base;
                    typedef bit [3:0] nibble_t;
                    typedef struct { rs_e state; nibble_t n; bit ret_val; } st_t;
                    st_t m[string];
                    function int f();
                        st_t s;
                        s.state = rs_e'(2);
                        s.n = 4'h9;
                        s.ret_val = 1;
                        m["a"] = s;
                        return m["a"].state * 100 + m["a"].n * 10 + m["a"].ret_val;
                    endfunction
                endclass
                initial begin
                    C c;
                    c = new;
                    value = c.f();
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(291u16));
    }
    fn structure_defaults_descend_to_members_of_their_type(sim) {
        @setup {
            let source = r#"module Top(output int value);
                typedef struct { int n; string s; } A;
                typedef struct { A x; A z; } B;
                typedef struct { B b; A y; } C;
                initial begin
                    A a;
                    C c;
                    a = '{3, "abc"};
                    c = '{default: a};
                    value = c.b.x.n * 1000 + c.b.z.s.len() * 100 + c.y.n * 10;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(3330u16));
    }
    fn queue_pops_without_parentheses_are_whole_elements(sim) {
        @setup {
            let source = r#"module Top(output int value);
                typedef struct { int a; string s; } row_t;
                initial begin
                    row_t q[$];
                    row_t r;
                    q = '{'{1, "a"}, '{2, "bb"}, '{3, "ccc"}};
                    r = q.pop_front;
                    value = r.a * 10 + r.s.len();
                    r = q.pop_back;
                    value = value * 100 + r.a * 10 + r.s.len() + q.size() * 1000;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(2133u16));
    }
    fn equal_four_state_record_updates_preserve_event_waits(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            module Top(output bit done);
                typedef struct { string name; logic flag; } row_t;
                row_t d[];
                int count, before_count;
                initial begin
                    d = new[1];
                    #1 before_count = count;
                    d[0] = d[0];
                    #1 done = count == before_count && $isunknown(d[0].flag);
                end
                always @(d) count = count + 1;
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("struct.sv"))], "Top")
            .four_state(true);
        sim.run_until(3).unwrap();
        let done = sim.signal("done");
        assert_eq!(sim.get(done), BigUint::from(1u8));
    }
}

#[test]
fn unsupported_and_illegal_uses_are_rejected() {
    let types = "typedef struct { int a; bit b; } i_t; typedef struct { int a; string s; } s_t;";
    for (body, want) in [
        (
            "i_t v; initial v = 5;",
            "is not assignment compatible with `struct Top::i_t`",
        ),
        ("i_t v; int x; initial x = v;", "not of its type"),
        (
            "function int f(int x); return x; endfunction i_t v; initial $display(\"%0d\", f(v));",
            "not of its type",
        ),
        (
            "typedef struct { int a; bit b; } j_t; typedef struct { i_t m; } o_t; o_t o; initial o = '{m: j_t'{1, 0}};",
            "not assignment compatible",
        ),
        ("i_t v; s_t w; initial v = w;", "not assignment compatible"),
        (
            "class A; endclass class B; endclass typedef struct { A node; } r_t; r_t r; B b; initial r = '{node: b};",
            "assignment pattern member",
        ),
        (
            "typedef struct { int a; bit b; } j_t; i_t v; initial v = j_t'{1, 0};",
            "not assignment compatible",
        ),
        (
            "typedef struct { int a; bit b; } j_t; function int f(i_t r); return r.a; endfunction j_t w; initial $display(\"%0d\", f(w));",
            "not assignment compatible",
        ),
        (
            "function int f(i_t r); return r.a; endfunction initial $display(\"%0d\", f(5));",
            "not assignment compatible",
        ),
        (
            "function i_t f(); return 5; endfunction",
            "not assignment compatible",
        ),
        (
            "i_t v; int x; initial x = v + 1;",
            "applied to an unpacked structure",
        ),
        (
            "i_t v; initial $display(\"%0d\", v[3]);",
            "applied to an unpacked structure",
        ),
        (
            "i_t v; s_t w; bit x; initial x = v == w;",
            "comparing an unpacked structure",
        ),
        (
            "i_t v; initial v = '{1, 2, 3};",
            "3 items for 2 structure members",
        ),
        ("i_t v; initial v.nope = 1;", "structure member `v.nope`"),
        (
            "i_t v; initial v += v;",
            "operator `+=` on an unpacked structure",
        ),
        (
            "parameter i_t P = '{1, 0};",
            "parameter of unpacked structure type",
        ),
        (
            "typedef struct { int a; int w[$]; } c_t; c_t q[$], r[$]; bit x; initial x = q === r;",
            "comparison of dynamic containers of unpacked structures with dynamic container members",
        ),
        (
            "i_t q[$]; initial q.sort();",
            "sorting unpacked structures requires a with expression",
        ),
        (
            "typedef struct { bit [15:8] hi; string s; } h_t; h_t q[$]; bit x; initial x = q[0].hi[8];",
            "select of a container element member that is not declared [N-1:0]",
        ),
        (
            "typedef struct { s_t inner; } n_t; n_t q[$]; s_t i; initial i = q.pop_front().inner;",
            "structure member with several members of an element read with a side effect",
        ),
        (
            "typedef struct { s_t inner; } n_t; n_t q[$]; s_t i; initial i = q[$urandom_range(0, 1)].inner;",
            "structure member with several members of an element read with a side effect",
        ),
        (
            "class C; static i_t v; endclass",
            "static class property of unpacked structure type",
        ),
        (
            "class C; rand i_t v; endclass",
            "random class property of unpacked structure type",
        ),
        (
            "class C; i_t v; endclass C c; initial begin c = new; c.v += c.v; end",
            "operator `+=` on an unpacked structure",
        ),
        (
            "class C; i_t v; endclass C c; i_t w; initial begin c = new; c.v <= w; end",
            "nonblocking assignment to a class property",
        ),
        (
            "class C; i_t v; endclass C cs[2]; int k; i_t w; function int f(); k = k + 1; return k; endfunction initial w = cs[f()].v;",
            "whole unpacked structure property read through a receiver with a side effect",
        ),
        (
            "class C; i_t v; endclass C cs[$]; int k[$]; i_t w; initial w = cs[k.pop_front()].v;",
            "whole unpacked structure property read through a receiver with a side effect",
        ),
        (
            "typedef struct { int a; bit b; } j_t; function automatic void f(ref i_t r); r.a++; endfunction j_t v; initial f(v);",
            "not equivalent",
        ),
        (
            "typedef struct { int a; bit b; } j_t; function automatic void f(ref i_t q[$]); endfunction j_t v[$]; initial f(v);",
            "not equivalent",
        ),
        (
            "function automatic void f(const ref i_t r); r = '{1, 0}; endfunction i_t v; initial f(v);",
            "const ref argument cannot be",
        ),
        (
            "function automatic void f(const ref i_t r); r.a = 1; endfunction i_t v; initial f(v);",
            "const ref argument cannot be",
        ),
        (
            "function automatic void g(ref int x); endfunction function automatic void f(const ref i_t r); g(r.a); endfunction i_t v; initial f(v);",
            "const ref argument cannot be",
        ),
        (
            "function automatic void f(ref i_t r); endfunction i_t q[$]; initial f(q[0]);",
            "ref argument of `f` bound to an element of a dynamic array",
        ),
        (
            "class C; i_t v; endclass C cs[$]; function automatic void f(ref i_t r); endfunction initial f(cs[$urandom_range(0, 1)].v);",
            "whole unpacked structure property read through a receiver with a side effect",
        ),
        (
            "class B; i_t p; endclass class D extends B; int p; endclass D d; int x; initial begin d = new; x = d.p.a; end",
            "structure member `d.p.a`",
        ),
        (
            "class B; i_t p; endclass typedef struct { int a; } one_t; class D extends B; one_t p; endclass D d; bit x; initial begin d = new; x = d.p.b; end",
            "structure member `d.p.b`",
        ),
        (
            "typedef struct { int a; int b; } array_t; array_t v[2]; initial v[0] += v[1];",
            "operator `+=` on an unpacked structure",
        ),
        (
            "typedef struct { int a; int b; } array_t; array_t v[2]; initial v[0]++;",
            "increment or decrement of an unpacked structure",
        ),
        (
            "typedef struct { int a; int b; } array_t; array_t v[2]; initial v[0][0] = 1;",
            "operator, select or cast applied to an unpacked structure",
        ),
        (
            "typedef struct { int a; int b; } array_t; array_t v[2]; assign v[0][0] = 1;",
            "operator, select or cast applied to an unpacked structure",
        ),
        (
            "typedef struct { int a; int b; } array_t; array_t v[2]; typedef struct { int a; int b; } other_t; other_t x; initial v[0] = x;",
            "unpacked structure",
        ),
        (
            "typedef struct packed { i_t x; } p_t; p_t v;",
            "unsupported packed struct member",
        ),
        (
            "typedef union { string a; bit b; } u_t; u_t u;",
            "unpacked struct, union",
        ),
        (
            "function i_t g(); return '{1, 0}; endfunction function void f(); static i_t v = g(); endfunction",
            "initializer of a static variable of unpacked structure type",
        ),
    ] {
        let source = format!("module Top; {types} {body} endmodule");
        let Err(error) = Simulator::from_sv_sources(vec![(&source, Path::new("struct.sv"))], "Top")
            .build_cranelift()
        else {
            panic!("`{body}` must be rejected");
        };
        let error = crate::unwrap_diagnostic_lines(&error.to_string());
        assert!(error.contains(want), "`{body}`: {error}");
    }
}

#[test]
fn record_array_output_still_conflicts_with_an_explicit_write() {
    for declaration in ["row_t a[3] = b;", "row_t a[3]; initial a = b;"] {
        let source = format!(
            r#"
            typedef struct {{ int n = 7; }} row_t;
            module Child(output row_t rows[3]); endmodule
            module Top; row_t b[3]; {declaration} Child child(a); endmodule
            "#,
        );
        let error =
            Simulator::from_sv_sources(vec![(&source, Path::new("multiple_drivers.sv"))], "Top")
                .build_native()
                .expect_err("a variable driven by an output cannot also be written procedurally")
                .to_string();
        assert!(
            error.contains("procedural initialization"),
            "{declaration}: {error}"
        );
    }
}

#[test]
fn fixed_record_array_ports_check_element_identity_and_dimensions() {
    for actual in ["other_t a[3]", "row_t a[2]", "row_t a[1][3]", "int a"] {
        let source = format!(
            r#"
            typedef struct {{ int n = 7; }} row_t;
            typedef struct {{ int n = 7; }} other_t;
            module Child(input var row_t rows[4:2]); endmodule
            module Top; {actual}; Child child(.rows(a)); endmodule
            "#,
        );
        let error =
            Simulator::from_sv_sources(vec![(&source, Path::new("record_ports.sv"))], "Top")
                .build_native()
                .expect_err("an incompatible record array must fail")
                .to_string();
        assert!(error.contains("unpacked structure"), "{actual}: {error}");
        let error = celox::Simulation::from_sv_sources(
            vec![(&source, Path::new("record_ports.sv"))],
            "Top",
        )
        .build_interpreter()
        .map(|_| ())
        .expect_err("the direct plan must check both the shape and the element type")
        .to_string();
        assert!(error.contains("unpacked structure"), "{actual}: {error}");
    }
}

#[test]
fn record_port_rows_keep_their_nominal_type_and_remaining_dimensions() {
    for (actual, connection) in [
        ("other_t a[2][3]", "Child u[1:0](a)"),
        ("other_t a[2][3]", "Child u[1:0](.*)"),
        ("other_t a[2][3]", "Child u(a[1])"),
        ("row_t a[2][1][3]", "Child u(a[1])"),
    ] {
        let source = format!(
            r#"
            typedef struct {{ int n; int m; }} row_t;
            typedef struct {{ int n; int m; }} other_t;
            module Child(input row_t a[4:2]); endmodule
            module Top; {actual}; {connection}; endmodule
            "#,
        );
        let error = Simulator::from_sv_sources(vec![(&source, Path::new("record_rows.sv"))], "Top")
            .build_native()
            .expect_err("selecting a row must preserve the array's type")
            .to_string();
        assert!(error.contains("unpacked structure"), "{source}: {error}");
    }
}

#[test]
fn unpacked_struct_port_connections_check_nominal_types_and_expressions() {
    for (actual, declarations) in [
        (
            "wrong",
            "typedef struct { bit [7:0] a; } other_t; other_t wrong;",
        ),
        (
            "'{default: wrong}",
            "typedef struct { bit [7:0] a; } other_t; other_t wrong;",
        ),
        (
            "'{a: wrong}",
            "typedef struct { bit [7:0] a; } other_t; other_t wrong;",
        ),
        ("0", "row_t i;"),
        ("i == i", "row_t i;"),
        ("{i}", "row_t i;"),
    ] {
        let source = format!(
            r#"
            typedef struct {{ bit [7:0] a; }} row_t;
            module Child(input row_t i); endmodule
            module Top; {declarations} Child child(.i({actual})); endmodule
        "#
        );
        let error =
            Simulator::from_sv_sources(vec![(&source, Path::new("struct_ports.sv"))], "Top")
                .build_native()
                .expect_err("an incompatible structure connection must fail")
                .to_string();
        assert!(error.contains("unpacked structure"), "{actual}: {error}");
    }
}

#[test]
fn member_initial_value_boundaries_are_explicit() {
    for (source, want) in [
        (
            "module Top; int runtime_value; struct { int value = runtime_value; } row; endmodule",
            "nonconstant or unresolved unpacked structure member initial value",
        ),
        (
            "module Top; struct packed { int value = 3; } row; endmodule",
            "unsupported packed struct member",
        ),
        (
            "typedef struct { int value = 3; } row_t; module Top(input row_t row); endmodule",
            "unpacked structure member initial values on a port",
        ),
        (
            "module Top; typedef enum { A, B } e_t; struct { e_t value = A; } row; endmodule",
            "unsupported unpacked structure member initial value type",
        ),
        (
            "module Top; struct { string value = \"initial\"; } row; endmodule",
            "unsupported unpacked structure member initial value type",
        ),
    ] {
        let Err(error) =
            Simulator::from_sv_sources(vec![(source, Path::new("defaults.sv"))], "Top")
                .build_cranelift()
        else {
            panic!("expected unsupported: {source}");
        };
        assert!(error.to_string().contains(want), "{source}: {error}");
    }
}

#[test]
fn fixed_array_pattern_rows_require_compatible_arrays() {
    for body in [
        "other_t a[2]; row_t b[2][2]; initial b = '{a, a};",
        "other_t a[2]; row_t b[2][2]; initial b = '{default: a};",
        "row_t a[3]; row_t b[2][2]; initial b = '{a, a};",
        "row_t a[3]; row_t b[2][2]; initial b = '{default: a};",
    ] {
        let source = format!(
            "module Top; typedef struct {{ int x; }} row_t; \
            typedef struct {{ int x; }} other_t; {body} endmodule"
        );
        let Err(error) =
            Simulator::from_sv_sources(vec![(&source, Path::new("struct_rows.sv"))], "Top")
                .build_cranelift()
        else {
            panic!("incompatible array pattern item accepted: {body}")
        };
        let error = error.to_string();
        assert!(error.contains("unpacked array"), "{body}: {error}");
    }
}

#[test]
fn integral_array_member_boundaries_are_explicit() {
    let source = "typedef struct { int values[2]; } t;
        module Top; class C; t value; endclass C c; endmodule";
    Simulator::from_sv_sources(vec![(source, Path::new("array_members.sv"))], "Top")
        .build_cranelift()
        .expect("array member of a class record");

    for (body, expected) in [
        (
            "module Top(input t value); endmodule",
            "array members on a port",
        ),
        (
            "module Top; function automatic void f(ref t value); endfunction endmodule",
            "array members in subroutine interfaces",
        ),
    ] {
        let source = format!("typedef struct {{ int values[2]; }} t; {body}");
        let Err(error) =
            Simulator::from_sv_sources(vec![(&source, Path::new("array_members.sv"))], "Top")
                .build_cranelift()
        else {
            panic!("unsupported interface accepted: {source}")
        };
        assert!(error.to_string().contains(expected), "{source}: {error}");
    }
    for fields in [
        "string values[0];",
        "int values[0];",
        "int values[2] = '{1, 2};",
    ] {
        let source = format!("module Top; typedef struct {{ {fields} }} t; t value; endmodule");
        assert!(
            Simulator::from_sv_sources(vec![(&source, Path::new("array_members.sv"))], "Top")
                .build_cranelift()
                .is_err(),
            "unsupported member accepted: {source}"
        );
    }
}

#[test]
fn integral_array_members_require_compatible_array_values() {
    for body in [
        "bit [7:0] bad[3]; initial rows[0].values = bad;",
        "bit [6:0] bad[2]; initial rows[0].values = bad;",
        "typedef struct { bit [7:0] values[3]; } other_t; other_t other[2]; initial rows[0].values = other[1].values;",
    ] {
        for dimension in ["[2]", "[]", "[$]"] {
            let source = format!(
                "module Top; typedef struct {{ bit [7:0] values[2]; }} t; t rows{dimension}; {body} endmodule"
            );
            let Err(error) =
                Simulator::from_sv_sources(vec![(&source, Path::new("array_members.sv"))], "Top")
                    .build_cranelift()
            else {
                panic!("incompatible member array accepted: {source}")
            };
            assert!(
                error.to_string().contains("unpacked array"),
                "{source}: {error}"
            );
        }
    }
}

#[test]
fn integral_array_member_defaults_require_compatible_values() {
    for member in ["bit [7:0] a[3];", "bit [6:0] a[2];"] {
        let source = format!(
            "module Top; typedef struct {{ bit [7:0] a[2]; }} target_t; \
             typedef struct {{ {member} }} source_t; target_t dst; source_t src; \
             initial dst = '{{default: src.a}}; endmodule"
        );
        let Err(error) =
            Simulator::from_sv_sources(vec![(&source, Path::new("array_defaults.sv"))], "Top")
                .build_cranelift()
        else {
            panic!("incompatible array-valued default accepted: {source}")
        };
        assert!(
            error.to_string().contains("unpacked array"),
            "{source}: {error}"
        );
    }
}

sv_backends! {
    // A `return` in a named block that a `disable` names copies the members
    // of an unpacked structure output back, as one outside the block does
    // (IEEE 1800-2023 9.6.2, 13.5).
    fn return_in_disabled_block_copies_structure_outputs(sim) {
        @setup { let source = r#"
module Top(output int a, output int b, output int kept, output bit [1:0] results);
    typedef struct { int a; int b; } pair_t;
    function automatic bit fill(output pair_t p, input int x);
        begin : body
            p.a = x;
            if (x < 0) disable body;
            p.b = x + 1;
            return 1;
        end
        p.b = -1;
        return 0;
    endfunction
    pair_t first, second;
    initial begin
        results[0] = fill(first, 4);
        results[1] = fill(second, -7);
        a = first.a;
        b = first.b;
        kept = second.b;
    end
endmodule
"#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("return_in_disabled_block.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("a")), 4u32.into());
        assert_eq!(sim.get(sim.signal("b")), 5u32.into());
        assert_eq!(sim.get(sim.signal("kept")), 0xffff_ffffu32.into());
        assert_eq!(sim.get(sim.signal("results")), 1u8.into());
    }
}

sv_backends! {
    fn container_members_hold_values(sim) {
        @setup {
            // A dynamic array, queue or associative array member (IEEE
            // 1800-2023 7.2, 7.4) is a container of its own: its methods,
            // elements and patterns work as a variable's, and an assignment
            // of the structure, a container element holding it, a formal and
            // a function result copy its value (7.2.1, 7.6, 13.5).
            let source = r#"module Top(output int sizes, output int copies,
                                    output int patterns, output int calls);
                typedef struct { string arg; string args[$]; int d[]; int m[string]; } p_t;
                typedef struct { int tag; p_t inner; } n_t;
                class K; p_t s; endclass
                p_t q[$];
                n_t n;
                K k;
                function automatic int poke(p_t v); v.args[0] = "f"; return v.args.size(); endfunction
                function automatic p_t make();
                    p_t r;
                    r.args.push_back("r0");
                    r.args.push_back("r1");
                    return r;
                endfunction
                initial begin
                    p_t t, t2, t3, t4;
                    t.args.push_back("a");
                    t.args.push_back("b");
                    t.d = new[3];
                    t.d[2] = 7;
                    t.m["k"] = 5;
                    sizes = t.args.size() * 1000 + t.d.size() * 100 + t.d[2] * 10 + t.m.size();
                    // Copies keep their own containers.
                    t2 = t;
                    t2.args[0] = "z";
                    t2.m["k"] = 6;
                    q.push_back(t);
                    t.args[1] = "y";
                    t3 = q[0];
                    t3.args.push_back("w");
                    k = new;
                    k.s = t;
                    k.s.args[0] = "c";
                    n.inner = t;
                    n.inner.args[0] = "N";
                    copies = (t.args[0] == "a") + 2 * (t2.args[0] == "z") + 4 * (t.m["k"] == 5)
                        + 8 * (q[0].args[1] == "b") + 16 * (q[0].args.size() == 2)
                        + 32 * (k.s.args[0] == "c") + 64 * (n.inner.args[0] == "N")
                        + 128 * (t.args[0] == "a") + 256 * (t == t) + 512 * (t != t2);
                    // Patterns give container members their values.
                    t3 = '{arg: "x", args: '{"m", "n"}, d: '{1, 2}, m: t.m};
                    q.push_back('{"p", {t.args, "e"}, t.d, t.m});
                    patterns = (t3.args[1] == "n") + 2 * (t3.d.size() == 2) + 4 * (t3.m["k"] == 5)
                        + 8 * (q[1].args.size() == 3) + 16 * (q[$].args[$] == "e");
                    foreach (q[1].args[i]) patterns += 100;
                    t4 = make();
                    calls = poke(t) * 10 + (t.args[0] == "a") + 100 * (t4.args[1] == "r1");
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("container_members.sv"))], "Top");
        sim.run_until(0).unwrap();
        let sizes = sim.signal("sizes");
        assert_eq!(sim.get(sizes), BigUint::from(2371u32));
        let copies = sim.signal("copies");
        assert_eq!(sim.get(copies), BigUint::from(1023u32));
        let patterns = sim.signal("patterns");
        assert_eq!(sim.get(patterns), BigUint::from(331u32));
        let calls = sim.signal("calls");
        assert_eq!(sim.get(calls), BigUint::from(121u32));
    }
}

sv_backends! {
    fn static_queues_of_structures_with_queue_members(sim) {
        @setup {
            // UVM 1.2's `uvm_component::m_uvm_applied_cl_action`: a static
            // queue property of structures with a string queue member,
            // filled from a local structure and updated by member.
            let source = r#"module Top(output int value);
                class C;
                    typedef struct { string arg; string args[$]; int unsigned used; } parsed_t;
                    static parsed_t applied[$];
                    static function void add(string s);
                        string a[$];
                        parsed_t t;
                        a.push_back(s);
                        a.push_back("y");
                        t.args = a;
                        t.arg = s;
                        applied.push_back(t);
                    endfunction
                    static function int use_all();
                        int total;
                        foreach (applied[i]) begin
                            string args[$] = applied[i].args;
                            applied[i].used++;
                            total += args.size() * 100 + applied[i].used * 10 + (args[0] == applied[i].arg);
                        end
                        return total;
                    endfunction
                endclass
                initial begin
                    C::add("one");
                    C::add("two");
                    void'(C::use_all());
                    value = C::use_all();
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("static_struct_queue.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(442u32));
    }
}

sv_backends! {
    fn associative_members_take_wildcard_and_class_indices(sim) {
        @setup {
            // An associative array member indexed by `*` or by a class
            // (IEEE 1800-2023 7.8.1, 7.8.5) is a container member too.
            let source = r#"module Top(output int value);
                class O; endclass
                typedef struct { int w[*]; int c[O]; } s_t;
                s_t x;
                O a, b;
                initial begin
                    a = new;
                    b = new;
                    x.w[3] = 4;
                    x.w[70000] = 5;
                    x.c[a] = 6;
                    x.c[b] = 7;
                    value = x.w[3] * 1000 + x.w[70000] * 100 + x.c[a] * 10 + x.c[b]
                        + 10000 * (x.w.num() + x.c.num());
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("associative_members.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(44_567u32));
    }
}

sv_backends! {
    fn structures_holding_containers_index_associative_arrays_by_value(sim) {
        @setup {
            // A structure with a container member is a legal associative
            // array index (IEEE 1800-2023 7.8.5): equal values name one entry,
            // and the stored index is a copy the variable no longer changes.
            let source = r#"module Top(output int value);
                typedef struct { byte b; int items[*]; } key_t;
                int map[key_t];
                key_t a, b, c;
                initial begin
                    a.b = 1;
                    a.items[3] = 7;
                    b = a;
                    c.b = 1;
                    c.items[3] = 8;
                    map[a] = 10;
                    map[c] = 20;
                    map[b] += 5;
                    a.items[3] = 9;
                    value = map.num() * 10000 + map.exists(a) * 1000 + map[b] * 10 + map[c] / 10;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("structure_indices.sv"))], "Top");
        sim.run_until(0).unwrap();
        let value = sim.signal("value");
        assert_eq!(sim.get(value), BigUint::from(20_152u32));
    }
}

#[test]
fn container_members_of_container_elements_are_read_only() {
    // Equal elements of a container may share the record that holds their
    // container member, which a write would change in place for all of
    // them: such a member is read, compared and copied, but its updates stay
    // unsupported.
    let declarations = "typedef struct { int items[$]; } s_t; s_t q[$]; s_t e;";
    let read = format!(
        "module Top(output int value, output bit same);
            {declarations} s_t f;
            initial begin
                e.items.push_back(5);
                q.push_back(e);
                q.push_back(e);
                f.items.push_back(5);
                value = q[0].items.size() * 10 + q[1].items[0];
                same = q[0] == q[1] && q[1] == f && !(q[0] != f);
            end
        endmodule"
    );
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(read.as_str(), Path::new("read.sv"))], "Top")
            .build()
            .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("value")), BigUint::from(15u32));
    assert_eq!(sim.get(sim.signal("same")), BigUint::from(1u32));
    for update in [
        "q[0].items.push_back(2);",
        "q[0].items[0] = 3;",
        "q[0].items = {1, 2};",
        "q[0].items.delete();",
    ] {
        let source = format!(
            "module Top; {declarations}
                initial begin q.push_back(e); q.push_back(e); {update} end
            endmodule"
        );
        let error = match celox::Simulation::from_sv_sources(
            vec![(source.as_str(), Path::new("update.sv"))],
            "Top",
        )
        .build()
        {
            Err(error) => format!("{error:?}"),
            Ok(_) => panic!("{update} accepted"),
        };
        assert!(
            error.contains("update of a container member of a structure element of a container"),
            "{update}: {error}"
        );
    }
}

#[test]
fn structures_holding_containers_are_no_ports() {
    // A port carries the bits of a structure, not the heap handle of a
    // dynamic array, queue or associative array member, also one of a
    // nested structure.
    for (types, port) in [
        ("typedef struct { int values[$]; } s_t;", "input s_t p"),
        ("typedef struct { int values[$]; } s_t;", "output s_t p"),
        (
            "typedef struct { int m[string]; } i_t; typedef struct { bit b; i_t inner; } s_t;",
            "input s_t p",
        ),
    ] {
        let source = format!("{types} module Top({port}); endmodule");
        let error = match celox::Simulation::from_sv_sources(
            vec![(source.as_str(), Path::new("port.sv"))],
            "Top",
        )
        .build()
        {
            Err(error) => format!("{error:?}"),
            Ok(_) => panic!("{types} {port} accepted"),
        };
        assert!(
            error.contains(
                "unpacked structure with a dynamic array, queue or associative array member on a port"
            ),
            "{port}: {error}"
        );
    }
}

// Unpacked dimensions on the declarator make the variable an unpacked array
// (IEEE 1800-2023 7.4): `int a[2]` and `s_t s[2]` are arrays, of `int` and
// of the structure, assignable to arrays of the same shape (7.6).
#[test]
fn declarator_dimensions_make_arrays_of_scalars_and_structures() {
    let source = "module Top;
        typedef struct {int x; int y;} s_t;
        int a[2], b[2];
        s_t s[2], t[2];
        initial begin
            a = '{3, 4};
            b = a;
            s[0] = '{x: 1, y: 2};
            s[1].x = b[1];
            s[1].y = $size(s);
            t = s;
            $display(\"%0d %0d %0d %0d %0d\", b[0], $size(b), t[0].y, t[1].x, t[1].y);
        end
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["3 2 2 4 2"]
    );
}

#[test]
fn structure_properties_of_class_specializations_take_their_own_member_defaults() {
    // IEEE 1800-2023 8.25: each specialization of a parameterized class
    // declares its own types, so a member default that reads a parameter
    // (7.2.2) has that specialization's value.
    let source = "module Top;
        class C #(int P = 0);
            struct {int a = P; int b = P + 1;} s;
            typedef struct {int a = P * 10;} t_t;
            t_t t;
        endclass
        initial begin
            C #(1) one;
            C #(2) two;
            C #(2)::t_t x;
            one = new;
            two = new;
            x = two.t;
            $display(\"%0d %0d %0d %0d %0d %0d %0d\", one.s.a, one.s.b, one.t.a, two.s.a, two.s.b, two.t.a, x.a);
        end
    endmodule";
    assert_eq!(
        super::hierarchical_references::displayed(source),
        ["1 2 10 2 3 20 20"]
    );
}

#[test]
fn structure_types_of_distinct_class_specializations_do_not_match() {
    // IEEE 1800-2023 6.22.1 d: a typedef of a structure matches only within
    // the scope of its identifier, and each specialization of a
    // parameterized class is a scope of its own (8.25); unpacked structures
    // that do not match are not equivalent (6.22.2) and so not assignment
    // compatible (6.22.3), nor is a port connected to one (23.3.3.7).
    // `d_t` has the same members in every specialization; only the
    // specialization tells its types apart.
    let package = "package p;
        class C #(int W = 1);
            typedef struct {bit [W-1:0] a;} t_t;
            typedef struct {int a;} d_t;
        endclass
    endpackage
    ";
    for ty in ["t_t", "d_t"] {
        let assignment = format!(
            "{package}module Top;
                p::C#(4)::{ty} x;
                p::C#(8)::{ty} y;
                initial y = x;
            endmodule"
        );
        let connection = format!(
            "{package}module Sub(input p::C#(8)::{ty} i);
            endmodule
            module Top;
                p::C#(4)::{ty} x;
                Sub s(.i(x));
            endmodule"
        );
        for (source, expected) in [
            (
                assignment,
                format!(
                    "`struct p::C#(W=4)::{ty}` is not assignment compatible with `struct p::C#(W=8)::{ty}`"
                ),
            ),
            (
                connection,
                "port `i` requires a variable of the same unpacked structure type".to_owned(),
            ),
        ] {
            let result = Simulator::from_sv_sources(vec![(&source, Path::new("spec.sv"))], "Top")
                .build_cranelift();
            let Err(error) = result else {
                panic!("a structure of another specialization accepted: {source}")
            };
            assert!(
                format!("{error:?}").contains(&expected),
                "{source}: {error:?}"
            );
        }
    }
    // A specialization's own type matches itself across the hierarchy.
    let same = format!(
        "{package}module Sub(input p::C#(4)::t_t i, input p::C#(4)::d_t d, output int o);
            assign o = i.a * 100 + d.a;
        endmodule
        module Top;
            p::C#(4)::t_t x;
            p::C#(4)::d_t d;
            int o;
            Sub s(.i(x), .d(d), .o(o));
            initial begin
                x.a = 4'd9;
                d.a = 4;
                #1 $display(\"%0d\", o);
            end
        endmodule"
    );
    assert_eq!(super::hierarchical_references::displayed(&same), ["904"]);
}
