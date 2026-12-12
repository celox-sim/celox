//! SystemVerilog DPI-C types, formal binding and combinational activation.
use celox::{Simulation, Simulator, SimulatorBuilder};
use num_bigint::BigUint;
use std::path::Path;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

fn design(source: &'static str) -> SimulatorBuilder<'static, Simulation> {
    Simulation::from_sv_sources(vec![(source, Path::new("dpi_types.sv"))], "Top")
}

extern "C" fn add(x: i32, y: i32) -> i32 {
    x.wrapping_add(y)
}

#[test]
fn typedefs_enums_and_packed_aggregates_have_their_declared_c_types() {
    extern "C" fn unpack(byte: u8, code: i32, pair: *const u32, word: *const [u32; 2]) -> i32 {
        // SAFETY: the declarations pass one canonical word of each kind.
        let (pair, [value, mask]) = unsafe { (*pair, *word) };
        (u32::from(byte) + code as u32 + (pair & 0xff) + (value & 0xff) + (mask & 0xff)) as i32
    }
    let mut sim = unsafe {
        design(
            r#"
            module Top(output int y);
                typedef byte unsigned octet;
                typedef enum int { A=1, B=2 } code_t;
                typedef struct packed {bit [3:0] hi; bit [3:0] lo;} pair_t;
                typedef union packed {logic [7:0] bits; logic [1:0][3:0] nibbles;} word_t;
                typedef int result_t;
                import "DPI-C" function result_t unpack(octet, code_t, pair_t p, word_t w);
                initial begin
                    pair_t pair;
                    word_t word;
                    pair.hi = 4'h2;
                    pair.lo = 4'h3;
                    word.bits = 8'h45;
                    y = unpack(8'hfe, B, pair, word);
                end
            endmodule
        "#,
        )
        .dpi_function("unpack", unpack as *const ())
    }
    .build_interpreter()
    .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(
        sim.get(sim.signal("y")),
        BigUint::from(254 + 2 + 0x23 + 0x45u32)
    );
}

#[test]
fn unnamed_formals_and_inherited_types() {
    let mut sim = unsafe {
        design(
            r#"
            module Top(output int y);
                import "DPI-C" pure \begin = function int positional(input int, int);
                import "DPI-C" pure \begin = function int named(int a, b);
                initial y = named(.b(300), .a(positional(400,500)));
            endmodule
        "#,
        )
        .dpi_function("begin", add as *const ())
    }
    .build_interpreter()
    .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("y")), BigUint::from(1200u32));
}

#[test]
#[expect(
    clippy::disallowed_types,
    reason = "the C callback records its arguments across simulator threads"
)]
fn combinational_activations_call_c_in_expression_and_statement_order() {
    static RECORDED: AtomicI32 = AtomicI32::new(0);
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn record(x: i32) {
        RECORDED.store(x, Ordering::SeqCst);
        CALLS.fetch_add(1, Ordering::SeqCst);
    }
    let mut sim = unsafe {
        Simulator::from_sv_sources(
            vec![(
                r#"
            module Top(input int a, input int b, output int y, output int z);
                import "DPI-C" pure function int add(input int x, input int y);
                import "DPI-C" function void record(input int x);
                function automatic int f(input int v);
                    record(v);
                    return add(v,1);
                endfunction
                assign y = f(a);
                always_comb begin
                    z = add(y, b);
                    record(z);
                end
            endmodule
        "#,
                Path::new("dpi_comb.sv"),
            )],
            "Top",
        )
        .dpi_function("add", add as *const ())
        .dpi_function("record", record as *const ())
    }
    .build_interpreter()
    .unwrap();
    let (a, b, y, z) = (
        sim.signal("a"),
        sim.signal("b"),
        sim.signal("y"),
        sim.signal("z"),
    );
    sim.modify(|io| {
        io.set(a, 11u32);
        io.set(b, 3u32);
    })
    .unwrap();
    assert_eq!(sim.get(y), BigUint::from(12u32));
    assert_eq!(sim.get(z), BigUint::from(15u32));
    let previous = CALLS.load(Ordering::SeqCst);
    sim.modify(|io| io.set(b, 9u32)).unwrap();
    assert_eq!(sim.get(z), BigUint::from(21u32));
    assert_eq!(RECORDED.load(Ordering::SeqCst), 21);
    assert_eq!(CALLS.load(Ordering::SeqCst), previous + 1);
}

#[test]
fn defaults_bind_in_the_declaration_scope_and_run_only_when_omitted() {
    extern "C" fn write(x: i32, y: *mut i32) {
        // SAFETY: the DPI output formal is backed by a writable int.
        unsafe { *y = x }
    }
    let mut sim = unsafe {
        design(
            r#"
            module Top(output int first, second, third, calls, copied);
                int bias;
                function automatic int next();
                    calls++;
                    return bias + calls;
                endfunction
                import "DPI-C" function int add(input int a=next(), input int b=2);
                import "DPI-C" function void write(input int x, output int y=copied);
                initial begin
                    calls = 0;
                    bias = 10;
                    first = add();
                    second = add(.b(9), .a(3));
                    bias = 20;
                    third = add(,4);
                    write(third);
                end
            endmodule
        "#,
        )
        .dpi_function("add", add as *const ())
        .dpi_function("write", write as *const ())
    }
    .build_interpreter()
    .unwrap();
    sim.run_until(0).unwrap();
    let outputs =
        ["first", "second", "third", "calls", "copied"].map(|name| sim.get(sim.signal(name)));
    assert_eq!(outputs, [13u32, 12, 26, 2, 26].map(BigUint::from));
}

#[test]
fn missing_required_arguments_still_fail() {
    let Err(error) = unsafe {
        design(
            r#"
            module Top(output int y);
                import "DPI-C" function int add(input int x=2, input int y);
                initial y = add();
            endmodule
        "#,
        )
        .dpi_function("add", add as *const ())
    }
    .build_interpreter() else {
        panic!("the second formal is required");
    };
    assert!(error.to_string().contains("argument"), "{error}");
}

#[test]
fn typedef_array_dimensions_follow_the_formal_dimensions() {
    extern "C" fn sum(values: *const i32) -> i32 {
        // SAFETY: the formal is two rows of three ints.
        let values = unsafe { std::slice::from_raw_parts(values, 6) };
        values
            .iter()
            .enumerate()
            .map(|(i, value)| (i as i32 + 1) * value)
            .sum()
    }
    let mut sim = unsafe {
        design(
            r#"
            module Top(output int y);
                typedef int row_t[-1:1];
                import "DPI-C" function int sum(input row_t rows[2]);
                row_t data[2];
                initial begin
                    data[0][-1] = 1;
                    data[0][0] = 2;
                    data[0][1] = 3;
                    data[1][-1] = 4;
                    data[1][0] = 5;
                    data[1][1] = 6;
                    y = sum(data);
                end
            endmodule
        "#,
        )
        .dpi_function("sum", sum as *const ())
    }
    .build_interpreter()
    .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("y")), BigUint::from(91u32));
}

#[test]
fn defaults_preserve_an_open_arrays_actual_shape() {
    extern "C" fn inspect(values: *const std::ffi::c_void, bias: i32) -> i32 {
        if values.is_null() { 0 } else { bias }
    }
    // SAFETY: inspect takes a non-null svOpenArrayHandle and an int.
    let mut sim = unsafe {
        design(
            r#"
            module Top(output int y);
                import "DPI-C" function int inspect(input int data[], input int bias=19);
                int x[4:1];
                initial y = inspect(x);
            endmodule
        "#,
        )
        .dpi_function("inspect", inspect as *const ())
    }
    .build_interpreter()
    .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("y")), BigUint::from(19u32));
}
