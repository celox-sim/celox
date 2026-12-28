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
fn missing_export_in_a_scope_with_interfaces_is_still_rejected() {
    let Err(error) = design(
        r#"interface Bus;
            int value;
        endinterface
        module Top;
            Bus b();
            export "DPI-C" function missing;
            function automatic int read();
                return b.value;
            endfunction
        endmodule"#,
    )
    .build_interpreter() else {
        panic!("an export requires a definition");
    };
    assert!(
        error.to_string().contains("DPI-C export of `missing`"),
        "{error}"
    );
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

#[cfg(unix)]
#[test]
fn empty_dpi_sources_keep_differential_checks_enabled() {
    let model = celox::DpiSources::default();
    let builder = design("module Top(output int value); initial #1 value = 1; endmodule")
        .scheduler_mode(celox::SchedulerMode::Differential);
    // SAFETY: the empty model loads no native code.
    let mut sim = unsafe { builder.dpi_sources(&model) }
        .unwrap()
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    let stats = sim.scheduler_stats();
    assert_eq!(stats.unchecked, None);
    assert!(stats.checked_steps > 0);
}

#[cfg(unix)]
#[test]
fn changed_record_layout_is_rejected_before_any_native_copy() {
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("model.c");
    std::fs::write(
        &native,
        r#"#include "sv_dpi.h"
void edit(payload_t *data) { data->lanes[0]++; }"#,
    )
    .unwrap();
    let mut sources = vec![(
        String::from(
            r#"module Top #(parameter int N = 2);
            typedef struct { int lanes[N]; } payload_t;
            import "DPI-C" context function void edit(inout payload_t data);
            payload_t p;
            initial begin
                p.lanes[0] = 41;
                edit(p);
                if (p.lanes[0] != 42) $fatal(1, "record stride");
            end
        endmodule"#,
        ),
        dir.path().join("top.sv"),
    )];
    let model = celox::DpiSources::prepare(&mut sources, &[native], &[], &[]).unwrap();
    let (sv, path) = &sources[0];
    let original = Simulation::from_sv_sources(vec![(sv, path)], "Top");
    // SAFETY: model.c implements the prototype generated for N = 2.
    unsafe { original.dpi_sources(&model) }
        .unwrap()
        .build_interpreter()
        .unwrap()
        .run_until(0)
        .unwrap();
    let builder = Simulation::from_sv_sources(vec![(sv, path)], "Top").param("N", 1);
    // SAFETY: model.c uses the generated prototype. Only the link is
    // tested, so no callback runs with a different instance layout.
    let error = unsafe { builder.dpi_sources(&model) }
        .unwrap()
        .build_interpreter()
        .expect_err("the compiled helper expects a different record size");
    assert!(
        error
            .to_string()
            .contains("record layout changed after preparation"),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn prepared_dpi_state_is_not_shared_with_differential_shadows() {
    use celox::SchedulerMode;

    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("counter.c");
    std::fs::write(
        &native,
        "int next_count(void) { static int n; return ++n; }",
    )
    .unwrap();
    let mut sources = vec![(
        String::from(
            r#"`timescale 1ns/1ns
            module Top(output int value);
                import "DPI-C" context function int next_count();
                initial begin
                    #1 value = next_count();
                    #1 value = next_count();
                end
            endmodule"#,
        ),
        dir.path().join("counter.sv"),
    )];
    let model = celox::DpiSources::prepare(&mut sources, &[native], &[], &[]).unwrap();
    for mode in [SchedulerMode::Differential, SchedulerMode::DifferentialRuns] {
        let (sv, path) = &sources[0];
        let builder = Simulation::from_sv_sources(vec![(sv, path)], "Top").scheduler_mode(mode);
        // SAFETY: counter.c implements the prepared next_count prototype.
        let mut sim = unsafe { builder.dpi_sources(&model) }
            .unwrap()
            .build_interpreter()
            .unwrap();
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("value")), BigUint::from(2u32));
        let stats = sim.scheduler_stats();
        assert_eq!(stats.checked_steps, 0);
        assert!(
            stats
                .unchecked
                .is_some_and(|reason| reason.contains("DPI-C"))
        );
    }
}

#[cfg(unix)]
#[test]
fn suspended_dpi_imports_prevent_saving_or_replacing_the_running_stack() {
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("model.c");
    std::fs::write(
        &native,
        r#"#include "sv_dpi.h"
int drive(void) { return delayed(); }"#,
    )
    .unwrap();
    let mut sources = vec![(
        String::from(
            r#"`timescale 1ns/1ns
            module Top(output int value);
                import "DPI-C" context task drive();
                export "DPI-C" task delayed;
                task automatic delayed();
                    #4;
                    value += 40;
                endtask
                initial begin
                    #2;
                    drive();
                    value += 2;
                end
            endmodule"#,
        ),
        "model.sv".into(),
    )];
    let model = celox::DpiSources::prepare(&mut sources, &[native], &[], &[]).unwrap();
    let (sv, path) = &sources[0];
    let build = || {
        let builder = Simulation::from_sv_sources(vec![(sv, path)], "Top");
        // SAFETY: model.c implements drive and calls only the declared delayed.
        unsafe { builder.dpi_sources(&model) }
            .unwrap()
            .build_interpreter()
            .unwrap()
    };
    let mut sim = build();
    let mut idle = build();
    sim.run_until(1).unwrap();
    let checkpoint = sim.checkpoint().unwrap();
    sim.run_until(3).unwrap();
    // Another instance on the same thread owns a different worker list.
    idle.run_until(1).unwrap();
    let idle_state = idle.checkpoint().unwrap();
    idle.restore(&idle_state).unwrap();
    assert!(matches!(
        sim.checkpoint(),
        Err(celox::CheckpointError::ExternalSystemTasks)
    ));
    assert!(matches!(
        sim.save_state(),
        Err(celox::StateError::Checkpoint(
            celox::CheckpointError::ExternalSystemTasks
        ))
    ));
    assert!(matches!(
        sim.restore(&checkpoint),
        Err(celox::CheckpointError::ExternalSystemTasks)
    ));
    // Even checking a replacement image must wait for the native worker.
    assert!(matches!(
        sim.load_state(&celox::StateFile::default()),
        Err(celox::StateError::Checkpoint(
            celox::CheckpointError::ExternalSystemTasks
        ))
    ));
    sim.run_until(6).unwrap();
    assert_eq!(sim.get(sim.signal("value")), BigUint::from(42u32));
    sim.checkpoint().unwrap();
    sim.restore(&checkpoint).unwrap();
    sim.run_until(6).unwrap();
    assert_eq!(sim.get(sim.signal("value")), BigUint::from(42u32));
}

#[cfg(unix)]
#[test]
fn prepared_c_sources_give_each_simulation_its_own_callbacks() {
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("model.c");
    std::fs::write(
        &native,
        r#"#include "sv_dpi.h"
static int count;
int visit(void) {
    ++count;
    return add(count);
}"#,
    )
    .unwrap();
    check_callback_isolation(&[native], &[]);
}

#[cfg(unix)]
#[test]
fn prepared_cpp_sources_give_each_simulation_its_own_callbacks() {
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("model.cpp");
    std::fs::write(
        &native,
        r#"#include "sv_dpi.h"
template<class T> struct Counter { static T count; };
template<class T> T Counter<T>::count;
inline int next_count() {
    static int local;
    return ++local == ++Counter<int>::count ? local : -1;
}
extern "C" int visit(void) { return add(next_count()); }"#,
    )
    .unwrap();
    check_callback_isolation(&[native], &[]);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn prepared_dpi_library_gives_each_simulation_its_own_callbacks() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("model.c");
    let library = dir.path().join("model.so");
    std::fs::write(
        &source,
        r#"
void *svGetScope(void);
int add(int);
static int count;
int visit(void) {
    return svGetScope() ? add(++count) : -1;
}"#,
    )
    .unwrap();
    let output = std::process::Command::new("cc")
        .args(["-fPIC", "-shared", "-Wl,-soname,model.so", "-o"])
        .arg(&library)
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    check_callback_isolation(&[], &[library]);
}

#[cfg(unix)]
fn check_callback_isolation(native: &[std::path::PathBuf], libraries: &[std::path::PathBuf]) {
    let mut sources = vec![(
        String::from(
            r#"`timescale 1ns/1ns
            module Top(output int value);
                import "DPI-C" context function int visit();
                function automatic int add(input int x); return x + 40; endfunction
                export "DPI-C" function add;
                initial begin
                    #1 value = visit();
                    #1 value = visit();
                end
            endmodule"#,
        ),
        "model.sv".into(),
    )];
    let model = celox::DpiSources::prepare(&mut sources, native, &[], libraries).unwrap();
    let build = || {
        let (sv, path) = &sources[0];
        let builder = Simulation::from_sv_sources(vec![(sv, path)], "Top");
        // SAFETY: Each model implements visit and only calls the declared add.
        unsafe { builder.dpi_sources(&model) }
            .unwrap()
            .build_interpreter()
            .unwrap()
    };
    let mut first = build();
    let mut second = build();
    drop(model);
    first.run_until(1).unwrap();
    second.run_until(1).unwrap();
    assert_eq!(first.get(first.signal("value")), BigUint::from(41u32));
    assert_eq!(second.get(second.signal("value")), BigUint::from(41u32));
    drop(first);
    second.run_until(2).unwrap();
    assert_eq!(second.get(second.signal("value")), BigUint::from(42u32));
}
