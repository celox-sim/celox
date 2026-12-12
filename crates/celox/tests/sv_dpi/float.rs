//! Typed DPI-C calls that cannot use the direct SIR integer ABI.
use super::*;

extern "C" fn mix(a: f64, b: f32, c: i32, d: u8) -> f64 {
    a * f64::from(b) + f64::from(c) + f64::from(d)
}

extern "C" fn single(a: f64) -> f32 {
    (a * 0.5) as f32
}

extern "C" fn negative_zero() -> f64 {
    -0.0
}

unsafe extern "C" fn exchange(a: *mut f32, b: *mut f64) {
    // SAFETY: the simulation supplies live shortreal and real arguments.
    unsafe {
        *b = f64::from(*a) + 0.25;
        *a *= 2.0;
    }
}

#[allow(clippy::too_many_arguments)]
extern "C" fn wide(
    a: i32,
    b: i32,
    c: i32,
    d: i32,
    e: i32,
    f: i32,
    g: i32,
    h: i32,
    i: i32,
    j: i32,
    k: i32,
    l: i32,
    m: i32,
    n: i32,
    o: i32,
    p: i32,
    q: i32,
    r: i8,
) -> i32 {
    a + b + c + d + e + f + g + h + i + j + k + l + m + n + o + p + 2 * q + 3 * i32::from(r)
}

dpi_backends! {
    fn typed_calls(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, input real x, output real y,
                           output shortreal narrow, output bit [63:0] zero_bits);
                    import "DPI-C" function real mix(
                        input real a, input shortreal b, input int c, input logic d);
                    import "DPI-C" function shortreal single(input real a);
                    import "DPI-C" function real negative_zero();
                    always_ff @(posedge clk) begin
                        y = mix(x, 1.5, -2, 1'bx) + 0.5;
                        narrow = single(mix(3, 1.25, 1, 1'b1));
                        zero_bits = $realtobits(negative_zero());
                    end
                endmodule
            "#)
            .dpi_function("mix", mix as *const ())
            .dpi_function("single", single as *const ())
            .dpi_function("negative_zero", negative_zero as *const ())
            .four_state(true)
        };
        let x = sim.signal("x");
        sim.modify(|io| io.set(x, 2.25f64.to_bits())).unwrap();
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("y")), BigUint::from(4.875f64.to_bits()));
        assert_eq!(sim.get(sim.signal("narrow")), BigUint::from(2.875f32.to_bits()));
        assert_eq!(sim.get(sim.signal("zero_bits")), BigUint::from((-0.0f64).to_bits()));
    }

    fn floating_copy_in_and_out(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output shortreal a, output real b, output int y);
                    import "DPI-C" function void exchange(inout shortreal x, output real z);
                    import "DPI-C" function int dpi_add(input int x, input int z);
                    always_ff @(posedge clk) begin
                        a = -1.75;
                        exchange(a, b);
                        y = dpi_add(a, b);
                    end
                endmodule
            "#)
            .dpi_function("exchange", exchange as *const ())
            .dpi_function("dpi_add", dpi_add as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("a")), BigUint::from((-3.5f32).to_bits()));
        assert_eq!(sim.get(sim.signal("b")), BigUint::from((-1.5f64).to_bits()));
        assert_eq!(sim.get(sim.signal("y")), BigUint::from((-6i32) as u32));
    }

    fn beyond_sir_argument_limit(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int y);
                    import "DPI-C" function int wide(
                        input int a, input int b, input int c, input int d, input int e,
                        input int f, input int g, input int h, input int i, input int j,
                        input int k, input int l, input int m, input int n, input int o,
                        input int p, input int q, input byte r);
                    always_ff @(posedge clk)
                        y = wide(1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,-18);
                endmodule
            "#)
            .dpi_function("wide", wide as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("y")), BigUint::from(116u32));
    }
}

#[repr(C)]
struct Inner {
    flag: u8,
    gain: f64,
    delta: i16,
}

#[repr(C)]
struct Record {
    start: u8,
    inner: Inner,
    data: [i32; 2],
    state: [[u32; 2]; 2],
}

unsafe extern "C" fn update(record: *mut Record) -> i32 {
    // SAFETY: the record has the native C layout of the SV formal below.
    let record = unsafe { &mut *record };
    let ok = record.start == 13
        && record.inner.flag == 1
        && record.inner.gain == 2.25
        && record.inner.delta == -5
        && record.data == [12, 9]
        && record.state[0] == [0xff, 0xff]
        && record.state[1][0] & 1 == 1
        && record.state[1][1] & 1 == 0;
    record.inner.gain = -7.75;
    record.inner.delta = 21;
    record.data = [30, 35];
    record.state = [[0x09, 0x08], [0, 0]];
    i32::from(ok)
}

#[repr(C)]
struct Sample {
    value: f64,
}

unsafe extern "C" fn scale(sample: *mut Sample) {
    // SAFETY: the argument points to one temporary C struct.
    unsafe { (*sample).value *= -2.0 }
}

#[repr(C)]
struct Pair {
    prefix: u8,
    number: i32,
}

unsafe extern "C" fn swap(records: *mut [Pair; 2]) {
    // SAFETY: the formal contains exactly two C records.
    unsafe { (*records).swap(0, 1) }
}

dpi_backends! {
    fn single_field_record(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output real y);
                    typedef struct { real value; } sample_t;
                    import "DPI-C" function void scale(inout sample_t sample);
                    sample_t s;
                    always_ff @(posedge clk) begin
                        s.value = 2.25;
                        scale(s);
                        y = s.value;
                    end
                endmodule
            "#).dpi_function("scale", scale as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("y")), BigUint::from((-4.5f64).to_bits()));
    }

    fn unpacked_record_copy_in_and_out(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int ok, output real gain, output int sum, output logic [32:0] state);
                    typedef struct { bit flag; real gain; shortint delta; } inner_t;
                    typedef struct {
                        byte unsigned start;
                        inner_t inner;
                        int data[2];
                        logic [32:0] state;
                    } record_t;
                    import "DPI-C" function int update(inout record_t p);
                    record_t r;
                    always_ff @(posedge clk) begin
                        r.start = 13;
                        r.inner.flag = 1;
                        r.inner.gain = 2.25;
                        r.inner.delta = -5;
                        r.data[0] = 12;
                        r.data[1] = 9;
                        r.state = {1'b1, 24'd0, 8'hxx};
                        ok = update(r);
                        gain = r.inner.gain;
                        sum = r.inner.delta + r.data[0] + r.data[1];
                        state = r.state;
                    end
                endmodule
            "#)
            .dpi_function("update", update as *const ())
            .four_state(true)
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u32));
        assert_eq!(sim.get(sim.signal("gain")), BigUint::from((-7.75f64).to_bits()));
        assert_eq!(sim.get(sim.signal("sum")), BigUint::from(86u32));
        assert_eq!(sim.get_four_state(sim.signal("state")), (BigUint::from(9u32),BigUint::from(8u32)));
    }

    fn fixed_array_of_records(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int y);
                    typedef struct { byte unsigned prefix; int number; } pair_t;
                    import "DPI-C" function void swap(inout pair_t records[2]);
                    pair_t p[2];
                    always_ff @(posedge clk) begin
                        p[0].prefix = 1;
                        p[0].number = 11;
                        p[1].prefix = 2;
                        p[1].number = 33;
                        swap(p);
                        y = 100*p[0].prefix + p[0].number + p[1].number;
                    end
                endmodule
            "#)
            .dpi_function("swap", swap as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("y")), BigUint::from(244u32));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn links_distinct_floating_abis_from_a_shared_library() {
    let source = r#"
        module Top(input bit clk, output real value);
            import "DPI-C" function real ldexp(input real x, input int exponent);
            import "DPI-C" function shortreal fabsf(input shortreal x);
            always_ff @(posedge clk) value <= ldexp(fabsf(-1.5), 3);
        endmodule
    "#;
    // SAFETY: libm exports double ldexp(double, int) and float fabsf(float).
    let mut sim = unsafe { builder(source).dpi_library("libm.so.6") }
        .build_interpreter()
        .unwrap();
    sim.tick(sim.event("clk")).unwrap();
    assert_eq!(
        sim.get(sim.signal("value")),
        BigUint::from(12.0f64.to_bits())
    );
}
