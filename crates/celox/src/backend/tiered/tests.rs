#![allow(
    clippy::disallowed_types,
    reason = "test-only: gates and counters shared with the background compile thread"
)]
use super::*;
use crate::backend::native::NativeBackend;
use crate::{CodegenError, RuntimeEvent, Simulator, SimulatorBuilder, SimulatorErrorKind};
use std::sync::atomic::{AtomicBool, Ordering};

/// Two-stage pipeline: `q` trails `d` by two clock edges.
const PIPELINE: &str = r#"
module Top (
    clk: input clock,
    rst: input reset,
    d: input logic<8>,
    q: output logic<8>,
) {
    var stage1: logic<8>;
    var stage2: logic<8>;
    always_ff (clk, rst) {
        if_reset {
            stage1 = 0;
            stage2 = 0;
        } else {
            stage1 = d;
            stage2 = stage1;
        }
    }
    assign q = stage2;
}
"#;

struct Gate(Arc<AtomicBool>);

impl Gate {
    fn closed() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    fn open(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn wait_for_gate_or_cancel(
    gate: &AtomicBool,
    cancel: &CompileCancel,
) -> Result<(), SimulatorError> {
    while !gate.load(Ordering::Acquire) {
        if cancel.is_cancelled() {
            return Err(super::super::compile_cancel::cancelled_error());
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(())
}

/// Compile through the Cranelift tier behind a gate. The native tier is
/// covered end-to-end by the public `build_tiered` integration tests on
/// native hosts; gating lets these unit tests pin promotion timing.
fn build_gated(gate: &Gate) -> Simulator<TieredBackend> {
    let worker_gate = gate.0.clone();
    SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            {
                let image = NativeBackend::compile_image(laid_out, options)?;
                let shared = unsafe { SharedNativeCode::from_image(image)? };
                Ok(CompiledCode::Native(Arc::new(shared)))
            }
        })
        .unwrap()
}

/// Drive the pipeline through a reset and an input sweep, recording `q`
/// after every tick. Identical inputs must produce identical outputs no
/// matter when (or whether) promotion lands, because both tiers are
/// bit-exact.
fn drive(sim: &mut Simulator<TieredBackend>, inputs: &[u8]) -> Vec<u8> {
    let clk = sim.event("clk");
    let rst = sim.signal("rst");
    let d = sim.signal("d");

    sim.modify(|io| {
        io.set(rst, 0u8);
        io.set(d, inputs[0]);
    })
    .unwrap();
    sim.tick(clk).unwrap();
    sim.tick(clk).unwrap();
    sim.modify(|io| io.set(rst, 1u8)).unwrap();

    let mut observed = Vec::new();
    for &value in inputs {
        sim.modify(|io| io.set(d, value)).unwrap();
        sim.tick(clk).unwrap();
        sim.tick(clk).unwrap();
        observed.push(sim.get_as::<u8>(sim.signal("q")));
    }
    observed
}

fn reference_outputs(inputs: &[u8]) -> Vec<u8> {
    // Each iteration ticks twice before sampling, which fully absorbs
    // the pipeline's two-cycle latency: the sampled output equals the
    // current input.
    inputs.to_vec()
}

#[test_case::test_case(false; "optimizing")]
#[test_case::test_case(true; "baseline")]
fn unpacked_array_works_across_promotion_on_strided_layout(baseline: bool) {
    // On native-default hosts this runs the interpreter against an
    // element-strided layout, exercising strided element addressing and
    // plane-sized state before and after promotion.
    let code = r#"
module Top (
    clk: input clock,
    we: input logic,
    waddr: input logic<3>,
    wdata: input logic<8>,
    raddr: input logic<3>,
    q: output logic<8>,
) {
    var mem: logic<8>[8];
    always_ff (clk) {
        if we {
            mem[waddr] = wdata;
        }
    }
    assign q = mem[raddr];
}
"#;
    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(code, "Top")
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            {
                let mut options = options.clone();
                options.x86_options.baseline = baseline;
                options.x86_options.diagnostics.verify_mir_passes = true;
                options.x86_options.diagnostics.verify_regalloc = true;
                let image = NativeBackend::compile_image(laid_out, &options)?;
                let shared = unsafe { SharedNativeCode::from_image(image)? };
                Ok(CompiledCode::Native(Arc::new(shared)))
            }
        })
        .unwrap();
    let clk = sim.event("clk");
    let we = sim.signal("we");
    let waddr = sim.signal("waddr");
    let wdata = sim.signal("wdata");
    let raddr = sim.signal("raddr");
    let q = sim.signal("q");

    // Fill every element while still interpreted.
    for i in 0..8u8 {
        sim.modify(|io| {
            io.set(we, 1u8);
            io.set(waddr, i);
            io.set(wdata, i * 7 + 1);
        })
        .unwrap();
        sim.tick(clk).unwrap();
    }
    sim.modify(|io| io.set(we, 0u8)).unwrap();

    let read_back = |sim: &mut Simulator<TieredBackend>, index: u8| -> u8 {
        sim.modify(|io| io.set(raddr, index)).unwrap();
        sim.get_as::<u8>(q)
    };

    // Verify interpreted results...
    for i in 0..8u8 {
        assert_eq!(read_back(&mut sim, i), i * 7 + 1);
    }

    // ...release the worker and promote...
    gate.open();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.is_compiled());

    // ...and confirm the whole array survived the memory handoff.
    for i in 0..8u8 {
        assert_eq!(read_back(&mut sim, i), i * 7 + 1, "element {i}");
    }

    // Writes keep working on the compiled tier too.
    sim.modify(|io| {
        io.set(we, 1u8);
        io.set(waddr, 3u8);
        io.set(wdata, 250u8);
    })
    .unwrap();
    sim.tick(clk).unwrap();
    sim.modify(|io| io.set(we, 0u8)).unwrap();
    assert_eq!(read_back(&mut sim, 3), 250u8);
}

/// Four-state dynamically-indexed array through native promotion.
///
/// Exercises element-strided addressing, sparse commit, and mask plane
/// handling across the tier boundary.
#[test_case::test_case(false; "optimizing")]
#[test_case::test_case(true; "baseline")]
fn four_state_unpacked_array_planes_initialize_and_survive_promotion(baseline: bool) {
    let code = r#"
module Top (
    clk: input clock,
    we: input logic,
    waddr: input logic<2>,
    wdata: input logic<8>,
    raddr: input logic<2>,
    q: output logic<8>,
) {
    var mem: logic<8>[4];
    always_ff (clk) {
        if we {
            mem[waddr] = wdata;
        }
    }
    assign q = mem[raddr];
}
"#;
    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(code, "Top")
        .four_state(true)
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            let mut options = options.clone();
            options.x86_options.baseline = baseline;
            options.x86_options.diagnostics.verify_mir_passes = true;
            options.x86_options.diagnostics.verify_regalloc = true;
            let image = NativeBackend::compile_image(laid_out, &options)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            Ok(CompiledCode::Native(Arc::new(shared)))
        })
        .unwrap();
    let clk = sim.event("clk");
    let we = sim.signal("we");
    let waddr = sim.signal("waddr");
    let wdata = sim.signal("wdata");
    let raddr = sim.signal("raddr");
    let q = sim.signal("q");

    // Write all elements on the interpreted tier.
    for i in 0..4u8 {
        sim.modify(|io| {
            io.set(we, 1u8);
            io.set(waddr, i);
            io.set(wdata, i * 60 + 5);
        })
        .unwrap();
        sim.tick(clk).unwrap();
    }
    sim.modify(|io| io.set(we, 0u8)).unwrap();

    // Verify interpreted-tier self-consistency.
    for i in 0..4u8 {
        sim.modify(|io| io.set(raddr, i)).unwrap();
        assert_eq!(sim.get_as::<u8>(q), i * 60 + 5);
    }

    // Promote to native tier.
    gate.open();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(sim.is_compiled());

    // Verify all elements survived promotion and are readable on native.
    for i in 0..4u8 {
        sim.modify(|io| io.set(raddr, i)).unwrap();
        assert_eq!(
            sim.get_as::<u8>(q),
            i * 60 + 5,
            "element {i} after native promotion"
        );
    }

    // Writes keep working on the native tier.
    sim.modify(|io| {
        io.set(we, 1u8);
        io.set(waddr, 2u8);
        io.set(wdata, 200u8);
    })
    .unwrap();
    sim.tick(clk).unwrap();
    sim.modify(|io| io.set(we, 0u8)).unwrap();
    sim.modify(|io| io.set(raddr, 2u8)).unwrap();
    assert_eq!(sim.get_as::<u8>(q), 200u8, "native-tier write");

    // Exercise the mask plane too: baseline lowering must preserve X/Z
    // bits when a dynamic store is committed and read through the array.
    sim.modify(|io| {
        io.set(we, 1u8);
        io.set_four_state(wdata, 0xa5u8.into(), 0x3cu8.into());
    })
    .unwrap();
    sim.tick(clk).unwrap();
    sim.modify(|io| io.set(we, 0u8)).unwrap();
    assert_eq!(sim.get_four_state(q), (0xa5u8.into(), 0x3cu8.into()));
}

/// Compare Packed-mode interpreter vs ElementStrided-mode interpreter
/// (no promotion). If these differ, the strided addressing formula is
/// wrong independent of any tier transition.
#[test]
fn strided_interp_matches_packed_interp_for_four_state_array() {
    let code = r#"
module Top (
    clk: input clock,
    we: input logic,
    waddr: input logic<2>,
    wdata: input logic<8>,
    raddr: input logic<2>,
    q: output logic<8>,
) {
    var mem: logic<8>[4];
    always_ff (clk) {
        if we {
            mem[waddr] = wdata;
        }
    }
    assign q = mem[raddr];
}
"#;
    // VCD explicitly requests the packed compatibility layout.
    let packed_trace = tempfile::tempdir().unwrap();
    let mut packed_sim = SimulatorBuilder::<Simulator>::new(code, "Top")
        .vcd(packed_trace.path().join("packed.vcd"))
        .four_state(true)
        .build_interpreter()
        .unwrap();

    // Strided: ElementStrided interpreter via gated tiered (never promotes).
    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let mut strided_sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(code, "Top")
        .four_state(true)
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            {
                let image = NativeBackend::compile_image(laid_out, options)?;
                let shared = unsafe { SharedNativeCode::from_image(image)? };
                Ok(CompiledCode::Native(Arc::new(shared)))
            }
        })
        .unwrap();

    let packed_clk = packed_sim.event("clk");
    let strided_clk = strided_sim.event("clk");
    let packed_we = packed_sim.signal("we");
    let strided_we = strided_sim.signal("we");
    let packed_waddr = packed_sim.signal("waddr");
    let strided_waddr = strided_sim.signal("waddr");
    let packed_wdata = packed_sim.signal("wdata");
    let strided_wdata = strided_sim.signal("wdata");
    let packed_raddr = packed_sim.signal("raddr");
    let strided_raddr = strided_sim.signal("raddr");

    // Write identical data to both simulators.
    for i in 0..4u8 {
        // Drive packed
        packed_sim
            .modify(|io| {
                io.set(packed_we, 1u8);
                io.set(packed_waddr, i);
                io.set(packed_wdata, i * 60 + 5);
            })
            .unwrap();
        packed_sim.tick(packed_clk).unwrap();
        // Drive strided
        strided_sim
            .modify(|io| {
                io.set(strided_we, 1u8);
                io.set(strided_waddr, i);
                io.set(strided_wdata, i * 60 + 5);
            })
            .unwrap();
        strided_sim.tick(strided_clk).unwrap();
    }
    packed_sim.modify(|io| io.set(packed_we, 0u8)).unwrap();
    strided_sim.modify(|io| io.set(strided_we, 0u8)).unwrap();

    // Read back and compare.
    for i in 0..4u8 {
        packed_sim.modify(|io| io.set(packed_raddr, i)).unwrap();
        strided_sim.modify(|io| io.set(strided_raddr, i)).unwrap();
        let pv = packed_sim.get_as::<u8>(packed_sim.signal("q"));
        let sv = strided_sim.get_as::<u8>(strided_sim.signal("q"));
        assert_eq!(
            pv, sv,
            "element {i} diverges between Packed and ElementStrided interp"
        );
    }
}

/// SV unpacked arrays start unknown through packed initial values, take
/// element writes and whole-array NBA commits, and read back whole: the
/// element-strided interpreter, the packed interpreter and native agree.
#[test]
fn strided_sv_arrays_initialize_commit_and_read_like_packed_ones() {
    const SOURCE: &str = r#"
            module Top (
                input logic clk, input logic we,
                input logic [2:0] wi, input logic [12:0] wd, input logic [2:0] ri,
                output logic [12:0] q
            );
                logic [12:0] mem [8];
                always_ff @(posedge clk) if (we) mem[wi] <= wd;
                assign q = mem[ri];
            endmodule
        "#;
    fn run<B: crate::backend::SimBackend>(
        mut sim: Simulator<B>,
    ) -> (bool, Vec<(num_bigint::BigUint, num_bigint::BigUint)>) {
        let strided = sim.signal_layout(sim.signal("mem")).array_layout.is_some();
        let (clk, we, wi, wd, ri, q, mem) = (
            sim.event("clk"),
            sim.signal("we"),
            sim.signal("wi"),
            sim.signal("wd"),
            sim.signal("ri"),
            sim.signal("q"),
            sim.signal("mem"),
        );
        let mut seen = vec![sim.get_four_state(mem)];
        for step in 0..12u16 {
            sim.modify(|io| {
                io.set(we, u8::from(step % 4 != 3));
                io.set(wi, (step * 5 % 8) as u8);
                io.set(wd, step.wrapping_mul(0x9e5) & 0x1fff);
            })
            .unwrap();
            sim.tick(clk).unwrap();
            for index in 0..8u8 {
                sim.modify(|io| io.set(ri, index)).unwrap();
                seen.push(sim.get_four_state(q));
            }
            seen.push(sim.get_four_state(mem));
        }
        (strided, seen)
    }
    let builder = || {
        Simulator::from_sv_sources(
            vec![(SOURCE, std::path::Path::new("strided_array.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let packed_trace = tempfile::tempdir().unwrap();
    let (strided, reference) = run(builder()
        .vcd(packed_trace.path().join("packed.vcd"))
        .build_interpreter()
        .unwrap());
    assert!(!strided, "VCD requests packed storage");
    let (strided, interpreted) = run(builder().build_interpreter().unwrap());
    assert!(strided, "the standalone interpreter stores arrays strided");
    assert_eq!(interpreted, reference);
    // Every element starts unknown.
    assert_eq!(
        reference[0].1,
        (num_bigint::BigUint::from(1u8) << (13 * 8)) - 1u8
    );
    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let (strided, interpreted) = run(builder()
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            let image = NativeBackend::compile_image(laid_out, options)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            Ok(CompiledCode::Native(Arc::new(shared)))
        })
        .unwrap());
    assert!(strided, "the tiered interpreter stores the array strided");
    assert_eq!(interpreted, reference);
    let (strided, native) = run(builder().build_native().unwrap());
    assert!(strided, "native stores the array strided");
    assert_eq!(native, reference);
}

#[test]
fn outputs_match_reference_when_promotion_never_happens() {
    let inputs: Vec<u8> = (10..40).collect();
    let gate = Gate::closed();
    let mut sim = build_gated(&gate);
    let observed = drive(&mut sim, &inputs);
    assert_eq!(observed, reference_outputs(&inputs));
    assert!(!sim.is_compiled());
    assert!(sim.promotion_error().is_none(), "gate still closed");
}

#[test]
fn outputs_match_reference_when_promotion_lands_mid_run() {
    let inputs: Vec<u8> = (10..40).collect();
    let gate = Gate::closed();
    let mut sim = build_gated(&gate);

    let clk = sim.event("clk");
    let rst = sim.signal("rst");
    let d = sim.signal("d");
    sim.modify(|io| {
        io.set(rst, 0u8);
        io.set(d, inputs[0]);
    })
    .unwrap();
    sim.tick(clk).unwrap();
    sim.tick(clk).unwrap();
    sim.modify(|io| io.set(rst, 1u8)).unwrap();

    // Run the first half strictly interpreted.
    let mut observed = Vec::new();
    for &value in &inputs[..inputs.len() / 2] {
        sim.modify(|io| io.set(d, value)).unwrap();
        sim.tick(clk).unwrap();
        sim.tick(clk).unwrap();
        observed.push(sim.get_as::<u8>(sim.signal("q")));
    }

    // Release the worker; the next safe points adopt the compiled tier.
    gate.open();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        // Hold the input steady so any extra ticks are unobservable.
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.is_compiled());
    assert!(sim.promotion_error().is_none());

    for &value in &inputs[inputs.len() / 2..] {
        sim.modify(|io| io.set(d, value)).unwrap();
        sim.tick(clk).unwrap();
        sim.tick(clk).unwrap();
        observed.push(sim.get_as::<u8>(sim.signal("q")));
    }

    assert_eq!(observed, reference_outputs(&inputs));
}

#[test]
fn waveform_activity_survives_promotion_before_dump() {
    for expose_raw in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("promotion.vcd");
        let gate = Gate::closed();
        let worker_gate = gate.0.clone();
        let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
            .vcd(&path)
            .build_tiered_with_compiler(move |laid_out, options, cancel| {
                wait_for_gate_or_cancel(&worker_gate, cancel)?;
                let image = NativeBackend::compile_image(laid_out, options)?;
                let shared = unsafe { SharedNativeCode::from_image(image)? };
                Ok(CompiledCode::Native(Arc::new(shared)))
            })
            .unwrap();
        let descs = sim.build_vcd_descs(false);
        let mut reference = crate::VcdWriter::from_writer(Vec::new(), &descs);
        let dump = |sim: &mut Simulator<TieredBackend>,
                    reference: &mut crate::VcdWriter<Vec<u8>>,
                    time| {
            sim.dump(time);
            let (ptr, size) = sim.memory_as_ptr();
            reference
                .dump(time, unsafe { std::slice::from_raw_parts(ptr, size) })
                .unwrap();
        };
        let clk = sim.event("clk");
        let rst = sim.signal("rst");
        let d = sim.signal("d");
        sim.set(rst, 0u8);
        sim.tick(clk).unwrap();
        dump(&mut sim, &mut reference, 0);
        let raw = expose_raw.then(|| {
            let (ptr, size) = sim.memory_as_ptr();
            // Snapshot before exposing a pointer, then restore the full image.
            let snapshot = unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec();
            let (ptr, _) = sim.memory_as_mut_ptr();
            unsafe {
                std::ptr::copy_nonoverlapping(snapshot.as_ptr(), ptr, size);
            }
            ptr
        });
        sim.set(rst, 1u8);
        sim.set(d, 0xa5u8);
        sim.tick(clk).unwrap();
        sim.tick(clk).unwrap();
        assert!(!sim.is_compiled());
        // Leave interpreted writes pending while the compiled tier is adopted.
        gate.open();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !sim.is_compiled() && std::time::Instant::now() < deadline {
            sim.tick(clk).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(sim.is_compiled(), "{:?}", sim.promotion_error());
        dump(&mut sim, &mut reference, 1);
        let before = sim.vcd_statistics().unwrap().comparisons;
        let d_offset = sim.signal_layout(d).offset;
        if let Some(raw) = raw {
            // Reuse the pointer obtained while interpreting, without exposing
            // a new pointer from the compiled backend or notifying a setter.
            unsafe {
                *raw.add(d_offset) = 0x3c;
            }
        }
        dump(&mut sim, &mut reference, 2);
        assert_eq!(
            sim.vcd_statistics().unwrap().comparisons,
            before + if expose_raw { descs.len() as u64 } else { 0 }
        );
        sim.flush_vcd().unwrap();
        let parse = |bytes: Vec<u8>| {
            let mut parser = vcd::Parser::new(bytes.as_slice());
            parser.parse_header().unwrap();
            parser.map(Result::unwrap).collect::<Vec<_>>()
        };
        assert_eq!(
            parse(std::fs::read(path).unwrap()),
            parse(reference.into_inner().unwrap())
        );
    }
}

#[test]
fn compilation_failure_keeps_the_interpreter() {
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .build_tiered_with_compiler(|_, _, _| {
            Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError))
        })
        .unwrap();

    let inputs: Vec<u8> = (10..20).collect();
    let observed = drive(&mut sim, &inputs);
    assert_eq!(observed, reference_outputs(&inputs));
    assert!(!sim.is_compiled());

    // The worker reports its failure through the channel; keep polling
    // safe points until it lands (thread start may lag under load).
    let clk = sim.event("clk");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while sim.promotion_error().is_none() && std::time::Instant::now() < deadline {
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.promotion_error().is_some());
}

#[test]
fn runtime_events_stay_continuous_across_promotion() {
    let code = r#"
module Top (
    clk: input clock,
    cnt: output logic<8>,
) {
    var c: logic<8>;
    always_ff (clk) {
        c = c + 1;
        $display("tick %0d", c);
    }
    assign cnt = c;
}
"#;
    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(code, "Top")
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            {
                let image = NativeBackend::compile_image(laid_out, options)?;
                let shared = unsafe { SharedNativeCode::from_image(image)? };
                Ok(CompiledCode::Native(Arc::new(shared)))
            }
        })
        .unwrap();
    let clk = sim.event("clk");

    // Five interpreted ticks emit tick 0..4 (display observes the
    // pre-increment value).
    for _ in 0..5 {
        sim.tick(clk).unwrap();
    }
    let pre = sim.drain_runtime_events();
    assert_eq!(pre.len(), 5);
    for (index, event) in pre.iter().enumerate() {
        let RuntimeEvent::Display { message } = event else {
            panic!("unexpected event {event:?}");
        };
        assert_eq!(
            std::str::from_utf8(message).unwrap(),
            format!("tick {index}")
        );
    }

    gate.open();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.is_compiled());
    // Discard the unbounded wait-loop events.
    let _ = sim.drain_runtime_events();

    // Eight compiled-tier ticks continue the counter seamlessly.
    const POST_TICKS: u32 = 8;
    for _ in 0..POST_TICKS {
        sim.tick(clk).unwrap();
    }
    let base = sim
        .get_as::<u8>(sim.signal("cnt"))
        .wrapping_sub(POST_TICKS as u8);
    let post = sim.drain_runtime_events();
    assert_eq!(post.len(), POST_TICKS as usize);
    for (index, event) in post.iter().enumerate() {
        let RuntimeEvent::Display { message } = event else {
            panic!("unexpected event {event:?}");
        };
        assert_eq!(
            std::str::from_utf8(message).unwrap(),
            format!("tick {}", base.wrapping_add(index as u8))
        );
    }
}

/// Explicit cancellation unwinds background compilation and leaves the
/// interpreter as the permanent tier, with the cancellation retrievable
/// through `promotion_error`.
#[test]
fn cancel_background_compilation_stays_on_the_interpreter() {
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .build_tiered_with_compiler(|laid_out, options, cancel| {
            while !cancel.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let image = NativeBackend::compile_image_with_cancel(laid_out, options, cancel)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            Ok(CompiledCode::Native(Arc::new(shared)))
        })
        .unwrap();

    assert!(sim.cancel_background_compilation());

    let clk = sim.event("clk");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while sim.promotion_error().is_none() && std::time::Instant::now() < deadline {
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!sim.is_compiled());
    match sim.promotion_error() {
        Some(error) => assert!(matches!(
            error.kind(),
            SimulatorErrorKind::Codegen(CodegenError::Cancelled)
        )),
        None => panic!("cancellation was not reported through promotion_error"),
    }

    // The interpreted tier keeps producing correct results afterwards.
    let inputs: Vec<u8> = (0..8).collect();
    assert_eq!(drive(&mut sim, &inputs), reference_outputs(&inputs));
}

/// Dropping the simulator cancels and joins the worker before returning.
#[test]
fn drop_cancels_pending_background_compilation() {
    let saw_cancel = Arc::new(AtomicBool::new(false));
    let worker_saw_cancel = Arc::clone(&saw_cancel);
    let sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .build_tiered_with_compiler(move |_laid_out, _options, cancel| {
            while !cancel.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            worker_saw_cancel.store(true, Ordering::SeqCst);
            Err(SimulatorError::new(SimulatorErrorKind::Codegen(
                CodegenError::Cancelled,
            )))
        })
        .unwrap();
    drop(sim);
    assert!(saw_cancel.load(Ordering::Acquire));
}

/// `TierPromotion::Never` never spawns the background worker and keeps
/// the simulation interpreted permanently without recording an error.
#[test]
fn tier_promotion_never_skips_background_compilation() {
    let invoked = Arc::new(AtomicBool::new(false));
    let worker_invoked = Arc::clone(&invoked);
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .tier_promotion(crate::TierPromotion::Never)
        .build_tiered_with_compiler(move |_laid_out, _options, _cancel| {
            worker_invoked.store(true, Ordering::SeqCst);
            Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError))
        })
        .unwrap();

    // Give a hypothetical worker ample time to start; the policy must
    // have prevented the spawn entirely.
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(!invoked.load(Ordering::SeqCst));
    assert!(!sim.is_compiled());
    assert!(sim.promotion_error().is_none());
    let before = sim.tiered_execution_stats();
    assert_eq!(before.tier, TieredExecutionTier::Interpreter);
    assert_eq!(before.promotion, TieredPromotionStatus::Disabled);
    assert_eq!(before.compiled_evaluations, 0);

    // The interpreted tier still produces correct results.
    let inputs: Vec<u8> = (0..8).collect();
    assert_eq!(drive(&mut sim, &inputs), reference_outputs(&inputs));
    let after = sim.tiered_execution_stats();
    assert!(after.interpreted_evaluations > before.interpreted_evaluations);
    assert_eq!(after.compiled_evaluations, 0);
}

/// `TierPromotion::AfterSteps` lets background compilation finish but
/// defers adoption until the interpreter crosses the step threshold.
#[test]
fn tier_promotion_after_steps_defers_adoption() {
    const THRESHOLD: u64 = 1000;
    let sim_build: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .tier_promotion(crate::TierPromotion::AfterSteps(THRESHOLD))
        .build_tiered_with_compiler(|laid_out, options, _cancel| {
            let image = NativeBackend::compile_image(laid_out, options)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            Ok(CompiledCode::Native(Arc::new(shared)))
        })
        .unwrap();
    let mut sim = sim_build;
    let clk = sim.event("clk");
    let initial = sim.tiered_execution_stats();
    assert!(initial.interpreted_evaluations < THRESHOLD);

    // A handful of ticks stay far below the threshold; even once the
    // compiled tier is ready, adoption must not land.
    for _ in 0..4 {
        sim.tick(clk).unwrap();
    }
    assert!(
        !sim.is_compiled(),
        "adopted before the interpreted-step threshold"
    );

    // Crossing the threshold lets subsequent safe points adopt.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.is_compiled());
    assert!(sim.promotion_error().is_none());
    let promoted = sim.tiered_execution_stats();
    assert_eq!(promoted.tier, TieredExecutionTier::Compiled);
    assert_eq!(promoted.promotion, TieredPromotionStatus::Promoted);
    assert!(promoted.interpreted_evaluations >= THRESHOLD);
    assert_eq!(
        promoted.promoted_after_interpreted_evaluations,
        Some(promoted.interpreted_evaluations)
    );
    assert!(promoted.threshold_deferrals > 0);

    sim.tick(clk).unwrap();
    assert!(sim.tiered_execution_stats().compiled_evaluations > promoted.compiled_evaluations);
}

/// Promoting to the Cranelift tier must report an image requirement that
/// covers adoption's resize target (a MemorySpilled plan grows the layout
/// beyond the interpreter's semantic state), and the growth must stay
/// within the reserved arena so the live image never moves.
#[test]
#[cfg(feature = "cranelift")]
fn cranelift_promotion_covers_its_image_requirement_without_moving_the_image() {
    use std::sync::Mutex;

    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let observed: Arc<Mutex<Option<(usize, usize)>>> = Arc::new(Mutex::new(None));
    let worker_observed = observed.clone();

    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            let shared = Arc::new(JitBackend::compile(laid_out, options, None)?);
            let code = CompiledCode::Cranelift(Arc::clone(&shared));
            // (adoption resize target in words, reported requirement)
            *worker_observed.lock().unwrap() = Some((
                shared.layout.merged_total_size.div_ceil(8),
                code.required_image_words(),
            ));
            Ok(code)
        })
        .unwrap();

    let clk = sim.event("clk");
    for _ in 0..2 {
        sim.tick(clk).unwrap();
    }
    let (base_before, _) = sim.memory_as_ptr();

    gate.open();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        sim.tick(clk).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.is_compiled());
    assert!(sim.promotion_error().is_none());

    let (adopt_target, required) = observed.lock().unwrap().expect("compiler ran");
    assert!(
        required >= adopt_target,
        "required_image_words ({required}) must cover the Cranelift \
             adoption resize target ({adopt_target})"
    );

    let (base_after, _) = sim.memory_as_ptr();
    assert_eq!(
        base_before, base_after,
        "promotion must not move the live memory image"
    );
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
fn build_gated_two_stage(
    baseline_gate: &Gate,
    upgrade_gate: &Gate,
    fail_upgrade: bool,
) -> (Simulator<TieredBackend>, mpsc::Receiver<()>) {
    // Reuse the existing test builder to obtain the finalized layout;
    // the temporary backend never compiles or executes generated code.
    let (layout_sender, layout_receiver) = mpsc::channel();
    let code = PIPELINE.replace(
        "assign q = stage2;",
        "always_comb { q = stage2; $display(\"q %0d\", q); }",
    );
    let mut sim = SimulatorBuilder::<Simulator>::new(&code, "Top")
        .build_tiered_with_compiler(move |laid_out, options, _| {
            layout_sender
                .send((laid_out.clone(), options.clone()))
                .unwrap();
            Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError))
        })
        .unwrap();
    let (laid_out, mut baseline_options) = layout_receiver
        .recv_timeout(Duration::from_secs(60))
        .unwrap();
    let mut optimizing_options = baseline_options.clone();
    baseline_options.x86_options.baseline = true;
    optimizing_options.x86_options.baseline = false;
    let worker_baseline_gate = baseline_gate.0.clone();
    let worker_upgrade_gate = upgrade_gate.0.clone();
    let (baseline_ready_sender, baseline_ready_receiver) = mpsc::channel();
    sim.backend = TieredBackend::with_two_stage_compiler(
        &Arc::new(laid_out),
        &baseline_options,
        optimizing_options,
        true,
        move |laid_out, options, cancel| {
            if options.x86_options.baseline {
                wait_for_gate_or_cancel(&worker_baseline_gate, cancel)?;
            } else {
                // Entering stage two proves the baseline is already queued.
                baseline_ready_sender.send(()).unwrap();
                wait_for_gate_or_cancel(&worker_upgrade_gate, cancel)?;
                if fail_upgrade {
                    return Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError));
                }
            }
            let image = NativeBackend::compile_image_with_cancel(laid_out, options, cancel)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            if !options.x86_options.baseline {
                baseline_ready_sender.send(()).unwrap();
            }
            Ok(CompiledCode::Native(Arc::new(shared)))
        },
    );
    (sim, baseline_ready_receiver)
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
fn build_lazy_derived_test(
    fail_stage: Option<usize>,
) -> (Simulator<TieredBackend>, [Gate; 3], mpsc::Receiver<usize>) {
    let source = r#"
            module Top(clk: input '_ clock, rst: input '_ reset,
                       q: output logic<8>, b: output logic<8>) {
                always_ff (clk, rst) {
                    if_reset { q = 0; } else { q += 1; }
                }
                let divided: '_ clock = q[1];
                always_ff (divided, rst) {
                    if_reset { b = 0; } else { b += 1; }
                }
            }
        "#;
    let (layout_sender, layout_receiver) = mpsc::channel();
    let mut sim = SimulatorBuilder::<Simulator>::new(source, "Top")
        .four_state(false)
        .build_tiered_with_compiler(move |laid_out, options, _| {
            layout_sender
                .send((laid_out.clone(), options.clone()))
                .unwrap();
            Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError))
        })
        .unwrap();
    let (laid_out, mut baseline_options) = layout_receiver
        .recv_timeout(Duration::from_secs(60))
        .unwrap();
    assert!(!laid_out.runtime.runtime_schema.derived_edges.is_empty());
    // The derived-edge image expands its units from deferred recipes.
    assert_eq!(
        laid_out.deferred_derived_edges.len(),
        2 * laid_out.runtime.runtime_schema.derived_edges.len()
    );
    let mut optimizing_options = baseline_options.clone();
    baseline_options.x86_options.baseline = true;
    optimizing_options.x86_options.baseline = false;
    let gates = [Gate::closed(), Gate::closed(), Gate::closed()];
    let worker_gates = gates.each_ref().map(|gate| gate.0.clone());
    let (stages, receiver) = mpsc::channel();
    sim.backend = TieredBackend::with_two_stage_compiler(
        &Arc::new(laid_out),
        &baseline_options,
        optimizing_options,
        true,
        move |program, options, cancel| {
            let stage = if options.x86_options.baseline {
                0
            } else if program.runtime.runtime_schema.derived_edges.is_empty() {
                1
            } else {
                2
            };
            stages.send(stage).unwrap();
            wait_for_gate_or_cancel(&worker_gates[stage], cancel)?;
            if fail_stage == Some(stage) {
                return Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError));
            }
            let image = NativeBackend::compile_image_with_cancel(program, options, cancel)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            Ok(CompiledCode::Native(Arc::new(shared)))
        },
    );
    let rst = sim.signal("rst");
    let q = sim.signal("q");
    let b = sim.signal("b");
    sim.set(rst, 1u8);
    sim.set(q, 1u8);
    sim.set(b, 9u8);
    sim.eval_comb().unwrap();
    assert_eq!(receiver.recv_timeout(Duration::from_secs(60)).unwrap(), 0);
    (sim, gates, receiver)
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
fn adopt_lazy_core(
    sim: &mut Simulator<TieredBackend>,
    gates: &[Gate; 3],
    stages: &mpsc::Receiver<usize>,
) {
    gates[0].open();
    assert_eq!(stages.recv_timeout(Duration::from_secs(60)).unwrap(), 1);
    sim.backend.maybe_promote();
    let baseline = adopted_native_code(&sim.backend);
    let base = sim.backend.memory_as_ptr().0;
    gates[1].open();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        sim.backend.maybe_upgrade();
        if !Arc::ptr_eq(&baseline, &adopted_native_code(&sim.backend)) {
            break;
        }
        assert!(Instant::now() < deadline, "optimized core was not adopted");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!sim.backend.derived_edges_live);
    assert_eq!(sim.backend.memory_as_ptr().0, base);
    assert_eq!(stages.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert_eq!(sim.get_as::<u8>(sim.signal("q")), 1);
    assert_eq!(sim.get_as::<u8>(sim.signal("b")), 9);
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn native_lazy_derived_adopts_core_then_requested_edge_units() {
    let (mut sim, gates, stages) = build_lazy_derived_test(None);
    adopt_lazy_core(&mut sim, &gates, &stages);
    let core = adopted_native_code(&sim.backend);
    let base = sim.backend.memory_as_ptr().0;
    sim.backend.request_derived_edge_units();
    assert!(!sim.backend.runs_derived_edge_units());
    assert_eq!(stages.recv_timeout(Duration::from_secs(60)).unwrap(), 2);
    gates[2].open();
    sim.backend.compiler_worker.take().unwrap().join().unwrap();
    sim.backend.maybe_upgrade();
    assert!(sim.backend.derived_edges_live);
    assert!(!Arc::ptr_eq(&core, &adopted_native_code(&sim.backend)));
    assert_eq!(sim.backend.memory_as_ptr().0, base);
    let clk = sim.event("clk");
    sim.edge(clk, celox_runtime::Edge::Rising).unwrap();
    assert_eq!(sim.get_as::<u8>(sim.signal("q")), 2);
    assert_eq!(sim.get_as::<u8>(sim.signal("b")), 10);
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn native_lazy_derived_early_request_keeps_two_stage_path() {
    let (mut sim, gates, stages) = build_lazy_derived_test(None);
    sim.backend.request_derived_edge_units();
    assert!(!sim.backend.runs_derived_edge_units());
    gates[0].open();
    assert_eq!(stages.recv_timeout(Duration::from_secs(60)).unwrap(), 2);
    sim.backend.maybe_promote();
    gates[2].open();
    sim.backend.compiler_worker.take().unwrap().join().unwrap();
    sim.backend.maybe_upgrade();
    assert!(sim.backend.derived_edges_live);
    let clk = sim.event("clk");
    sim.edge(clk, celox_runtime::Edge::Rising).unwrap();
    assert_eq!(sim.get_as::<u8>(sim.signal("q")), 2);
    assert_eq!(sim.get_as::<u8>(sim.signal("b")), 10);
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn native_lazy_derived_cancel_wakes_idle_compiler_and_keeps_core() {
    let (mut sim, gates, stages) = build_lazy_derived_test(None);
    adopt_lazy_core(&mut sim, &gates, &stages);
    let core = adopted_native_code(&sim.backend);
    assert!(sim.backend.cancel_background_compilation());
    sim.backend.compiler_worker.take().unwrap().join().unwrap();
    let clk = sim.event("clk");
    sim.edge(clk, celox_runtime::Edge::Rising).unwrap();
    assert!(Arc::ptr_eq(&core, &adopted_native_code(&sim.backend)));
    assert_eq!(sim.get_as::<u8>(sim.signal("q")), 2);
    assert_eq!(sim.get_as::<u8>(sim.signal("b")), 10);
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn native_lazy_derived_failed_edge_compilation_keeps_core() {
    let (mut sim, gates, stages) = build_lazy_derived_test(Some(2));
    adopt_lazy_core(&mut sim, &gates, &stages);
    let core = adopted_native_code(&sim.backend);
    sim.backend.request_derived_edge_units();
    assert!(!sim.backend.runs_derived_edge_units());
    assert_eq!(stages.recv_timeout(Duration::from_secs(60)).unwrap(), 2);
    gates[2].open();
    sim.backend.compiler_worker.take().unwrap().join().unwrap();
    sim.backend.maybe_upgrade();
    assert!(!sim.backend.derived_edges_live);
    assert!(Arc::ptr_eq(&core, &adopted_native_code(&sim.backend)));
    let clk = sim.event("clk");
    sim.edge(clk, celox_runtime::Edge::Rising).unwrap();
    assert_eq!(sim.get_as::<u8>(sim.signal("q")), 2);
    assert_eq!(sim.get_as::<u8>(sim.signal("b")), 10);
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn native_lazy_derived_drop_wakes_idle_compiler() {
    let (mut sim, gates, stages) = build_lazy_derived_test(None);
    adopt_lazy_core(&mut sim, &gates, &stages);
    let worker = sim.backend.compiler_worker.take().unwrap();
    drop(sim);
    worker.join().unwrap();
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
fn adopted_native_code(backend: &TieredBackend) -> Arc<SharedNativeCode> {
    let Phase::Compiled(CompiledTier::Native(native)) = &backend.phase else {
        panic!("native code was not adopted");
    };
    native.shared_code()
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn native_two_stage_preserves_live_pipeline_across_split_apply() {
    let baseline_gate = Gate::closed();
    let upgrade_gate = Gate::closed();
    let (mut sim, baseline_ready) = build_gated_two_stage(&baseline_gate, &upgrade_gate, false);
    let clk = sim.event("clk");
    let rst = sim.signal_layout(sim.signal("rst"));
    let d = sim.signal_layout(sim.signal("d"));
    let q = sim.signal_layout(sim.signal("q"));
    let backend = &mut sim.backend;
    let base = backend.memory_as_ptr().0;
    let events: Vec<_> = backend
        .id_to_event_slice()
        .iter()
        .map(|e| (e.addr(), e.id()))
        .collect();
    backend.set(rst, 0u8);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.set(rst, 1u8);
    backend.set(d, 17u8);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(q), 0);

    baseline_gate.open();
    baseline_ready
        .recv_timeout(Duration::from_secs(60))
        .unwrap();
    backend.maybe_promote();
    let baseline = adopted_native_code(backend);
    assert_eq!(backend.memory_as_ptr().0, base);

    // The second edge must retain stage1=17 from interpreted execution,
    // rather than producing d=29 or resetting the pipeline on adoption.
    backend.set(d, 29u8);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(q), 17, "after2");

    let eval = backend.resolve_eval_only_event(&clk.addr()).unwrap();
    let apply = backend.resolve_apply_event(&clk.addr()).unwrap();
    backend.set(d, 43u8);
    backend.eval_only_ff_at(eval).unwrap();
    upgrade_gate.open();
    // Joining proves the optimizing result is queued, without advancing
    // the simulation by an unbounded number of clock edges.
    backend.compiler_worker.take().unwrap().join().unwrap();
    backend.maybe_upgrade();
    assert!(Arc::ptr_eq(&baseline, &adopted_native_code(backend)));
    assert_eq!(backend.memory_as_ptr().0, base);
    backend.apply_ff_at(apply).unwrap();
    assert!(Arc::ptr_eq(&baseline, &adopted_native_code(backend)));

    // Keep a capture queued and its flag enabled across code replacement.
    backend.set_comb_capture_event_enabled(&[true]);
    let capture_start = crate::simulator::runtime_event_write_seq_for_backend(backend);
    if let Phase::Compiled(compiled) = &mut backend.phase {
        compiled.eval_comb().unwrap();
    }
    assert_eq!(backend.get_as::<u8>(q), 29);
    let event_buffer = backend.runtime_event_buffer().unwrap();
    let (buffer_ptr, buffer_size) = backend.runtime_event_buffer_as_ptr();
    let queued = unsafe { std::slice::from_raw_parts(buffer_ptr, buffer_size) }.to_vec();
    let before = crate::simulator::runtime_event_write_seq_for_backend(backend);
    assert_eq!(before, capture_start + 1);
    // Capture emission may consume its enable flag. Re-arm it before
    // replacement to prove the next image uses the same live flags.
    backend.set_comb_capture_event_enabled(&[true]);
    backend.clear_triggered_bits();
    backend.mark_triggered_bit(clk.id());
    let triggered = backend.get_triggered_bits();
    backend.maybe_upgrade();
    assert!(!Arc::ptr_eq(&baseline, &adopted_native_code(backend)));
    assert_eq!(backend.memory_as_ptr().0, base);
    assert_eq!(backend.get_as::<u8>(q), 29);
    assert_eq!(backend.get_triggered_bits(), triggered);
    assert_eq!(
        backend.runtime_event_buffer_as_ptr(),
        (buffer_ptr, buffer_size)
    );
    assert!(Arc::ptr_eq(
        &event_buffer,
        &backend.runtime_event_buffer().unwrap()
    ));
    assert_eq!(
        unsafe { std::slice::from_raw_parts(buffer_ptr, buffer_size) },
        queued
    );
    assert_eq!(
        backend
            .id_to_event_slice()
            .iter()
            .map(|e| (e.addr(), e.id()))
            .collect::<Vec<_>>(),
        events
    );
    for (addr, id) in events {
        assert_eq!(backend.resolve_event(&addr).id(), id);
    }

    backend.eval_comb().unwrap();
    assert_eq!(
        crate::simulator::runtime_event_write_seq_for_backend(backend),
        before + 1
    );
    backend.set_comb_capture_event_enabled(&[false]);
    backend.eval_comb().unwrap();
    assert_eq!(
        crate::simulator::runtime_event_write_seq_for_backend(backend),
        before + 1
    );
    // Handles resolved before either replacement still address the right
    // event, and the next edge observes stage1=43 from baseline execution.
    backend.set(d, 61u8);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(q), 43);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(q), 61);
    assert_eq!(backend.memory_as_ptr().0, base);
}

/// A design without derived edges compiles a baseline and an optimizing
/// image, and the timing names them so.
#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn timing_names_the_stages_of_an_edge_free_two_stage_build() {
    let baseline_gate = Gate::closed();
    let upgrade_gate = Gate::closed();
    let (mut sim, _baseline_ready) = build_gated_two_stage(&baseline_gate, &upgrade_gate, false);
    let backend = &mut sim.backend;
    backend.start_execution_timing();
    baseline_gate.open();
    upgrade_gate.open();
    backend.compiler_worker.take().unwrap().join().unwrap();
    backend.maybe_promote();
    backend.maybe_upgrade();
    let timing = backend.finish_execution_timing().unwrap();
    let kinds: Vec<_> = timing.compiles().map(|stage| stage.kind).collect();
    assert_eq!(
        kinds,
        [TieredCompileKind::Baseline, TieredCompileKind::Optimizing]
    );
    assert!(timing.compiles().all(|stage| stage.completed));
    assert!(timing.promotion().is_some());
    assert!(timing.upgrade().is_some());
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test_case::test_case(false; "cancelled")]
#[test_case::test_case(true; "failed")]
fn unsuccessful_optimization_keeps_baseline_code(fail_upgrade: bool) {
    let baseline_gate = Gate::closed();
    let upgrade_gate = Gate::closed();
    let (mut sim, baseline_ready) =
        build_gated_two_stage(&baseline_gate, &upgrade_gate, fail_upgrade);
    let clk = sim.event("clk");
    let rst = sim.signal_layout(sim.signal("rst"));
    let d = sim.signal_layout(sim.signal("d"));
    let q = sim.signal_layout(sim.signal("q"));
    let backend = &mut sim.backend;
    backend.set(rst, 0u8);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.set(rst, 1u8);
    backend.set(d, 37u8);
    backend.eval_apply_ff_at(clk).unwrap();
    baseline_gate.open();
    baseline_ready
        .recv_timeout(Duration::from_secs(60))
        .unwrap();
    backend.maybe_promote();
    let baseline = adopted_native_code(backend);
    let base = backend.memory_as_ptr().0;
    upgrade_gate.open();
    backend.compiler_worker.take().unwrap().join().unwrap();
    if fail_upgrade {
        backend.maybe_upgrade();
    } else {
        assert!(backend.cancel_background_compilation());
    }
    assert!(!backend.cancel_background_compilation());
    backend.set(d, 53u8);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.eval_comb().unwrap();
    assert!(Arc::ptr_eq(&baseline, &adopted_native_code(backend)));
    assert_eq!(backend.get_as::<u8>(q), 37);
    backend.eval_apply_ff_at(clk).unwrap();
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(q), 53);
    assert_eq!(backend.memory_as_ptr().0, base);
    assert_eq!(
        backend.execution_stats().promotion,
        TieredPromotionStatus::Promoted
    );
    assert!(backend.promotion_error().is_none());
}

/// `y = a` with a unit appended to the settle by [`call_factorial`].
const FACTORIAL: &str = r#"
module Top (
    a: input logic<32>,
    y: output logic<32>,
) {
    assign y = a;
}
"#;

/// Append the function unit `fact(n, fp)` and a combinational unit that
/// stores `fact(a)` to `y`. `fact` gets its own frame's offset `fp` as an
/// argument and calls itself in the frame after it.
fn call_factorial(sir: &mut crate::ir::SirProgram) {
    use crate::ir::{BasicBlock, SIRValue};
    use celox_sir::{
        BinaryOp, BlockId, ExecutionUnit, FrameLayout, FrameSlot, FunctionId, FunctionUnit,
        RegisterId, RegisterType, SIRInstruction, SIROffset, SIRTerminator,
    };
    let comb = sir
        .updates
        .observe
        .iter()
        .flat_map(|unit| unit.blocks.values());
    let accesses = comb
        .flat_map(|block| &block.instructions)
        .collect::<Vec<_>>();
    let input = accesses
        .iter()
        .find_map(|instruction| match instruction {
            SIRInstruction::Load(_, addr, ..) => Some(*addr),
            _ => None,
        })
        .expect("the settle reads `a`");
    let output = accesses
        .iter()
        .find_map(|instruction| match instruction {
            SIRInstruction::Store(addr, ..) => Some(*addr),
            _ => None,
        })
        .expect("the settle writes `y`");
    let slot = |index: u32| crate::ir::RegionedAbsoluteAddr {
        region: celox_design::FRAME_REGION,
        instance_id: celox_design::InstanceId(0),
        var_id: celox_design::StateObjectId(index),
    };
    let reg = RegisterId;
    let bits = |width| RegisterType::Bit {
        width,
        signed: false,
    };
    let load = |dst, addr| SIRInstruction::Load(reg(dst), addr, SIROffset::Static(0), 32);
    let store =
        |addr, src| SIRInstruction::Store(addr, SIROffset::Static(0), 32, reg(src), vec![], vec![]);
    let call = |frame, args: Vec<(usize, usize)>, dst| SIRInstruction::Call {
        function: FunctionId(0),
        frame: reg(frame),
        args: args
            .into_iter()
            .map(|(slot, arg)| (slot, reg(arg)))
            .collect(),
        outputs: vec![2],
        dst: Some(reg(dst)),
        effects: Default::default(),
    };
    let block = |id, instructions, terminator| {
        (
            BlockId(id),
            BasicBlock {
                id: BlockId(id),
                params: vec![],
                instructions,
                terminator,
            },
        )
    };
    let unit = ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks: [
            block(
                0,
                vec![
                    load(0, slot(0)),
                    SIRInstruction::Imm(reg(1), SIRValue::new(2u8)),
                    SIRInstruction::Binary(reg(2), reg(0), BinaryOp::LtU, reg(1)),
                ],
                SIRTerminator::Branch {
                    cond: reg(2),
                    true_block: (BlockId(1), vec![]),
                    false_block: (BlockId(2), vec![]),
                },
            ),
            block(
                1,
                vec![
                    SIRInstruction::Imm(reg(3), SIRValue::new(1u8)),
                    store(slot(2), 3),
                ],
                SIRTerminator::Return,
            ),
            block(
                2,
                vec![
                    load(4, slot(1)),
                    SIRInstruction::Imm(reg(5), SIRValue::new(12u8)),
                    SIRInstruction::Binary(reg(6), reg(4), BinaryOp::Add, reg(5)),
                    SIRInstruction::Imm(reg(7), SIRValue::new(1u8)),
                    SIRInstruction::Binary(reg(8), reg(0), BinaryOp::Sub, reg(7)),
                    call(6, vec![(0, 8), (1, 6)], 9),
                    SIRInstruction::Binary(reg(10), reg(0), BinaryOp::Mul, reg(9)),
                    store(slot(2), 10),
                ],
                SIRTerminator::Return,
            ),
        ]
        .into_iter()
        .collect(),
        register_map: (0..=10)
            .map(|id| (reg(id), bits(if id == 2 { 1 } else { 32 })))
            .collect(),
    };
    sir.functions.push(FunctionUnit {
        unit,
        frame: FrameLayout {
            size: 12,
            slots: (0..3)
                .map(|index| FrameSlot {
                    addr: slot(index),
                    offset: index as usize * 4,
                    width: 32,
                    four_state: false,
                    handle: false,
                    element_width: None,
                })
                .collect(),
        },
        effects: Default::default(),
    });
    sir.updates.observe.push(ExecutionUnit {
        entry_block_id: BlockId(0),
        blocks: [block(
            0,
            vec![
                load(0, input),
                SIRInstruction::Imm(reg(1), SIRValue::new(0u8)),
                call(1, vec![(0, 0), (1, 1)], 2),
                store(output, 2),
            ],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: (0..=2).map(|id| (reg(id), bits(32))).collect(),
    });
    sir.summarize_calls();
}

#[test]
fn native_runs_function_units() {
    let mut sim = SimulatorBuilder::<Simulator>::new(FACTORIAL, "Top")
        .transform_sir(call_factorial)
        .build_native()
        .unwrap();
    let a = sim.signal("a");
    let y = sim.signal("y");
    for (n, factorial) in [(1u32, 1u32), (5, 120), (10, 3_628_800)] {
        sim.modify(|io| io.set(a, n)).unwrap();
        assert_eq!(sim.get_as::<u32>(y), factorial, "fact({n})");
    }
}

#[test_case::test_case(false; "optimizing")]
#[test_case::test_case(true; "baseline")]
fn promotes_a_program_with_function_units(baseline: bool) {
    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(FACTORIAL, "Top")
        .transform_sir(call_factorial)
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            let mut options = options.clone();
            options.x86_options.baseline = baseline;
            options.x86_options.diagnostics.verify_mir_passes = true;
            options.x86_options.diagnostics.verify_regalloc = true;
            let image = NativeBackend::compile_image(laid_out, &options)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            Ok(CompiledCode::Native(Arc::new(shared)))
        })
        .unwrap();
    let a = sim.signal("a");
    let y = sim.signal("y");
    // Interpreted...
    sim.modify(|io| io.set(a, 5u32)).unwrap();
    assert_eq!(sim.get_as::<u32>(y), 120);
    assert!(!sim.is_compiled());
    // ...promoted at a settle, where no call runs...
    gate.open();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut n = 0u32;
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        n = (n + 1) % 8;
        sim.modify(|io| io.set(a, n)).unwrap();
        sim.get_as::<u32>(y);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.is_compiled(), "{:?}", sim.backend.promotion_error());
    // ...and compiled, on the state image the interpreter left.
    for (n, factorial) in [(6u32, 720u32), (1, 1), (12, 479_001_600)] {
        sim.modify(|io| io.set(a, n)).unwrap();
        assert_eq!(sim.get_as::<u32>(y), factorial, "fact({n})");
    }
}

/// A compiled testbench inlines the compiled scheduler, whose larger
/// bodies the native image calls as scheduler callees. While the tiered
/// backend is still interpreting (promotion gated off), running the
/// testbench must execute those callees in the interpreter instead of
/// dispatching their placeholder indices through the DPI table.
#[test]
fn interpreted_testbench_runs_outlined_scheduler_callees() {
    use std::fmt::Write as _;
    let mut code = String::from(
        "module Dut (clk: input clock, q0: output logic<32>, q127: output logic<32>) {\n",
    );
    for index in 0..128 {
        let _ = writeln!(code, "    var c{index}: logic<32>;");
    }
    code.push_str("    always_ff (clk) {\n");
    for index in 0..128 {
        let _ = writeln!(
            code,
            "        c{index} = c{index} + 32'd1 + (c{} >> 3);",
            (index + 1) % 128
        );
    }
    code.push_str("    }\n");
    for index in 0..128 {
        let _ = writeln!(
            code,
            "    var w{index}: logic<32>; assign w{index} = c{index} ^ (c{} << 2);",
            (index + 7) % 128
        );
    }
    code.push_str("    assign q0 = w0; assign q127 = w127;\n}\n");
    code.push_str(
        r#"
#[test(Top)]
module Top {
    inst clk: $tb::clock_gen #(period: 2);
    var q0: logic<32>;
    var q127: logic<32>;
    inst dut: Dut (clk: clk, q0: q0, q127: q127);
    initial {
        clk.next(4);
        $assert(q0 != 32'd0 && q127 != 32'd0, "counters must advance: q0=%d q127=%d", q0, q127);
        $finish();
    }
}
"#,
    );
    let gate = Gate::closed();
    let worker_gate = gate.0.clone();
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(&code, "Top")
        .direct_jit(false)
        .build_tiered_with_compiler(move |laid_out, options, cancel| {
            wait_for_gate_or_cancel(&worker_gate, cancel)?;
            let image = NativeBackend::compile_image(laid_out, options)?;
            let shared = unsafe { SharedNativeCode::from_image(image)? };
            Ok(CompiledCode::Native(Arc::new(shared)))
        })
        .unwrap();
    assert!(!sim.is_compiled());
    let tb = crate::testbench::compile_initial_testbench(&sim).unwrap();
    assert_eq!(
        crate::testbench::run_compiled_testbench_to_finish(&mut sim, &tb),
        crate::TestResult::Pass
    );
    assert!(!sim.is_compiled());
}

/// The images of a program with function units leave the units out: one
/// set of units, compiled at their first call, serves the baseline image
/// and the optimizing one, which compile each unit once. The optimizing
/// stage waits until the baseline image ran the units.
#[cfg(lazy_native_functions)]
#[test]
fn both_images_of_a_program_with_function_units_share_its_lazy_units() {
    // The program and options of the default build.
    let (layout_sender, layout_receiver) = mpsc::channel();
    let mut sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(FACTORIAL, "Top")
        .transform_sir(call_factorial)
        .build_tiered_with_compiler(move |laid_out, options, _| {
            layout_sender
                .send((laid_out.clone(), options.clone()))
                .unwrap();
            Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError))
        })
        .unwrap();
    let (laid_out, mut baseline_options) = layout_receiver
        .recv_timeout(Duration::from_secs(60))
        .unwrap();
    let mut optimizing_options = baseline_options.clone();
    baseline_options.x86_options.baseline = true;
    optimizing_options.x86_options.baseline = false;
    let program = Arc::new(laid_out);
    let mut images = LazyUnitImages::new(&program, &optimizing_options).unwrap();
    let upgrade_gate = Gate::closed();
    let worker_gate = upgrade_gate.0.clone();
    let stage_program = Arc::clone(&program);
    sim.backend = TieredBackend::with_two_stage_compiler(
        &program,
        &baseline_options,
        optimizing_options,
        false,
        move |laid_out, options, cancel| {
            // A program without derived edges or fused domains, which the
            // baseline stage would change, compiles itself in both stages:
            // no copy.
            assert!(
                std::ptr::eq(laid_out, &*stage_program),
                "the stage compiles the program itself"
            );
            if !options.x86_options.baseline {
                wait_for_gate_or_cancel(&worker_gate, cancel)?;
            }
            images.compile(laid_out, options, cancel)
        },
    );
    let a = sim.signal("a");
    let y = sim.signal("y");
    sim.modify(|io| io.set(a, 5u32)).unwrap();
    assert_eq!(sim.get_as::<u32>(y), 120);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let mut n = 0u32;
    while !sim.is_compiled() && std::time::Instant::now() < deadline {
        n = (n + 1) % 8;
        sim.modify(|io| io.set(a, n)).unwrap();
        sim.get_as::<u32>(y);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(sim.is_compiled(), "{:?}", sim.backend.promotion_error());
    let no_unit_code = |code: &SharedNativeCode| {
        code.program_image()
            .code_entries()
            .iter()
            .all(|entry| !entry.name.starts_with("function["))
    };
    // The optimizing stage waits: this is the baseline image.
    let baseline = adopted_native_code(&sim.backend);
    assert!(no_unit_code(&baseline), "the baseline image holds no unit");
    for (n, factorial) in [(6u32, 720u32), (1, 1), (12, 479_001_600)] {
        sim.modify(|io| io.set(a, n)).unwrap();
        assert_eq!(sim.get_as::<u32>(y), factorial, "fact({n})");
    }
    upgrade_gate.open();
    sim.backend.wait_for_images_for_test();
    sim.modify(|io| io.set(a, 7u32)).unwrap();
    assert_eq!(sim.get_as::<u32>(y), 5040);
    let optimizing = adopted_native_code(&sim.backend);
    assert!(
        !Arc::ptr_eq(&baseline, &optimizing),
        "the optimizing image replaced it"
    );
    assert!(
        no_unit_code(&optimizing),
        "the optimizing image holds no unit"
    );
    let (baseline_units, units) = (
        baseline.lazy_functions().unwrap(),
        optimizing.lazy_functions().unwrap(),
    );
    assert!(std::ptr::eq(baseline_units, units), "one set of units");
    for (n, factorial) in [(10u32, 3_628_800u32), (3, 6)] {
        sim.modify(|io| io.set(a, n)).unwrap();
        assert_eq!(sim.get_as::<u32>(y), factorial, "fact({n})");
    }
    assert!(units.compiled() <= 1, "each unit compiles once");
}

/// Tasks suspended in function units while the tiered backend interprets
/// resume in the native image's code after it is adopted, and the run
/// writes what a native run writes, in two and four states.
#[cfg(lazy_native_functions)]
#[test_case::test_case(false; "two-state")]
#[test_case::test_case(true; "four-state")]
fn calls_suspended_before_adoption_resume_in_native_code(four_state: bool) {
    let source = |output: &std::path::Path| {
        format!(
            r#"
    module Top;
        timeunit 1ns; timeprecision 1ns;
        integer file;
        int seen = 0;
        int a, b;
        task automatic inner(input int id, output int r);
            int x = id * 3;
            #(id) x += 1;
            #(4 + id) r = x + seen;
        endtask
        task automatic outer(input int id, output int r);
            int got;
            inner(id, got);
            #1 r = got + $time;
        endtask
        initial begin
            file = $fopen("{}", "w");
            fork
                outer(1, a);
                outer(2, b);
                #5 seen = 10;
            join
            $fdisplay(file, "%0t a %0d b %0d", $time, a, b);
            $fclose(file);
            $finish;
        end
    endmodule
    "#,
            output.display()
        )
    };
    fn builder(source: &str, four_state: bool) -> crate::SimulatorBuilder<'_, crate::Simulation> {
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("adopt.sv"))], "Top")
            .force_out_of_line_calls()
            .four_state(four_state)
    }
    let dir = tempfile::tempdir().unwrap();
    let native_output = dir.path().join("native.txt");
    let native_source = source(&native_output);
    let mut native = builder(&native_source, four_state).build_native().unwrap();
    native.run_until(100).unwrap();
    drop(native);
    let native_output = std::fs::read_to_string(native_output).unwrap();
    assert_eq!(native_output, "9 a 21 b 26\n");

    let tiered_output = dir.path().join("tiered.txt");
    let tiered_source = source(&tiered_output);
    let mut tiered = builder(&tiered_source, four_state)
        .tier_promotion(crate::TierPromotion::AfterSteps(u64::MAX))
        .build_tiered()
        .unwrap();
    // Both calls must suspend inside the interpreter even when the images are ready.
    tiered.simulator.backend.wait_for_images_for_test();
    tiered.run_until(3).unwrap();
    assert!(!tiered.simulator.backend.is_compiled());
    // The next safe point can now adopt the images while the calls are suspended.
    tiered.simulator.backend.promotion_threshold = 0;
    tiered.run_until(100).unwrap();
    assert!(
        tiered.simulator.backend.is_compiled(),
        "{:?}",
        tiered.simulator.backend.promotion_error()
    );
    let units = adopted_native_code(&tiered.simulator.backend);
    let units = units.lazy_functions().unwrap();
    assert!(
        units.interpreted_calls() + units.compiled() > 0,
        "native image ran the units"
    );
    drop(tiered);
    assert_eq!(
        std::fs::read_to_string(tiered_output).unwrap(),
        native_output
    );
}

/// A chain of task calls suspended at a delay, and a recursive one, adopted
/// by the compiled tier at each time of the run: the frames the interpreter
/// holds when the image is adopted, those the runtime put back for the
/// process to run next included, move with the image.
#[test_case::test_case(false; "two-state")]
#[test_case::test_case(true; "four-state")]
fn frames_the_interpreter_holds_at_adoption_move_with_the_image(four_state: bool) {
    const CHAIN: &str = r#"`timescale 1ns/1ns
module Top(output int a);
    task automatic k0(output int sum);
        int s0;
        s0 = 3;
        #2;
        #2;
        sum = s0;
    endtask
    task automatic k1(output int sum);
        int below = 0;
        int s0;
        s0 = 33;
        #2;
        k0(below);
        #2;
        sum = below + s0;
    endtask
    task automatic k2(output int sum);
        int below = 0;
        int s0;
        s0 = 63;
        #2;
        k1(below);
        #2;
        sum = below + s0;
    endtask
    initial k2(a);
endmodule
"#;
    const RECURSIVE: &str = r#"`timescale 1ns/1ns
module Top(output int a);
    task automatic keep(int depth, output int sum);
        int own;
        int below = 0;
        own = depth * 30 + 3;
        #2;
        if (depth > 0) keep(depth - 1, below);
        #2;
        sum = below + own;
    endtask
    int two = 2;
    initial keep(two, a);
endmodule
"#;
    for source in [CHAIN, RECURSIVE] {
        // The chain runs until 12.
        for adoption in 0..12u64 {
            let mut sim = crate::Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("adopt.sv"))],
                "Top",
            )
            .force_out_of_line_calls()
            .four_state(four_state)
            .build_tiered()
            .unwrap();
            sim.run_until(adoption).unwrap();
            sim.simulator.backend.wait_for_images_for_test();
            sim.run_until(20).unwrap();
            assert!(sim.simulator.backend.is_compiled(), "adopted at {adoption}");
            let a = sim.signal("a");
            assert_eq!(
                sim.get_four_state(a),
                (99u32.into(), 0u32.into()),
                "adopted at {adoption}"
            );
        }
    }
}

/// An interpreter backend built for a program the caller shares, as the
/// tiered backend builds its own, runs the program's function units, not a
/// copy of them; one built for a borrowed program copies them.
#[test]
fn a_shared_interpreter_runs_the_programs_own_function_units() {
    let (layout_sender, layout_receiver) = mpsc::channel();
    let _sim: Simulator<TieredBackend> = SimulatorBuilder::<Simulator>::new(FACTORIAL, "Top")
        .transform_sir(call_factorial)
        .build_tiered_with_compiler(move |laid_out, options, _| {
            layout_sender
                .send((laid_out.clone(), options.clone()))
                .unwrap();
            Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError))
        })
        .unwrap();
    let (laid_out, options) = layout_receiver
        .recv_timeout(Duration::from_secs(60))
        .unwrap();
    let program = Arc::new(laid_out);
    assert!(!program.sir.functions.is_empty());
    let shared = InterpBackend::new_shared(&program, &options).unwrap();
    assert!(std::ptr::eq(
        shared.function_units_for_test(),
        &program.sir.functions[..]
    ));
    let copied = InterpBackend::new(&program, &options).unwrap();
    assert!(!std::ptr::eq(
        copied.function_units_for_test(),
        &program.sir.functions[..]
    ));
    assert_eq!(
        copied.function_units_for_test().len(),
        program.sir.functions.len()
    );
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_reserves_scratch_in_the_first_allocation() {
    let scratch = crate::backend::hotspot::SCRATCH_BYTES / 8;
    for (tiered, policy, spare) in [
        (false, crate::TierPromotion::Always, 0),
        (true, crate::TierPromotion::Never, 0),
        (true, crate::TierPromotion::AfterSteps(64), scratch),
        (true, crate::TierPromotion::Always, scratch),
    ] {
        let options = SimulatorOptions {
            tier_promotion: policy,
            ..Default::default()
        };
        let plan = celox_frontend_core::direct::Plan {
            name: "Top".into(),
            ..Default::default()
        };
        let (interp, runtime) = InterpBackend::direct(plan, &options, false, tiered).unwrap();
        let words = interp.image_word_len();
        assert_eq!(words, interp.layout().merged_total_size.div_ceil(8));
        assert_eq!(interp.image_word_capacity(), words + spare);
        if tiered {
            let pointer = interp.memory_as_ptr();
            let backend = TieredBackend::from_interpreter(interp, &options, Arc::new(runtime));
            assert_eq!(backend.memory_as_ptr(), pointer);
        }
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_compiles_the_scheduler_after_startup() {
    let source = "`timescale 1ns/1ns
module Top(output logic [15:0] y);
  bit clk;
  bit [15:0] q;
  always #5 clk = ~clk;
  always_ff @(posedge clk)
    if (q == 16'd39) q <= 16'd0;
    else q <= q + 16'd1;
  assign y = q ^ 16'h5a5a;
endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("direct.sv"))], "Top")
            .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    assert!(sim.simulator.backend.is_direct());
    assert!(sim.simulator.backend.deferred_hotspots.is_some());
    let saved = sim.checkpoint().unwrap();
    let ptr = sim.simulator.backend.memory_as_ptr().0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    let mut time = 0;
    while sim.scheduler_stats().compiled_slots < 100 {
        time += 163;
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        assert_eq!(
            sim.get_four_state(sim.signal("y")),
            reference.get_four_state(reference.signal("y")),
            "time={time}"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "{:?} scheduler {:?} {:?}",
            sim.hotspot_stats(),
            sim.simulator
                .backend
                .published_schedule()
                .and_then(|s| s.scheduler.as_ref()),
            sim.simulator.backend.promotion_error()
        );
    }
    assert!(
        sim.scheduler_stats()
            .kernels
            .contains(&crate::KernelSchedule::Compiled)
    );
    assert_eq!(ptr, sim.simulator.backend.memory_as_ptr().0);
    sim.restore(&saved).unwrap();
    sim.run_until(time).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("y")),
        reference.get_four_state(reference.signal("y"))
    );
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_preserves_simultaneous_register_samples() {
    let code = "module Top(clk: input clock,d: input logic<8>, q: output logic<8>) {
        var stage: logic<8>;
        always_ff(clk) {stage=d; q=stage;}
    }";
    let mut sim = SimulatorBuilder::<Simulator>::new(code, "Top")
        .build_tiered()
        .unwrap();
    assert!(sim.backend.is_direct());
    let start = std::time::Instant::now();
    let clk = sim.event("clk");
    let d = sim.signal("d");
    let q = sim.signal("q");
    let mut last = 0u8;
    for i in (1..=255u8).cycle() {
        sim.set(d, i);
        sim.tick(clk).unwrap();
        assert_eq!(sim.get_as::<u8>(q), last);
        last = i;
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls > 256 {
            break;
        }
        assert!(start.elapsed().as_secs() < 8, "{stats:?}");
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_runs_host_clocks_without_a_settle_entry() {
    let source = "module Top(input bit clk, output bit [15:0] q);
        always_ff @(posedge clk) q <= q + 16'd1;
    endmodule";
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("clock.sv"))], "Top")
            .build_tiered()
            .unwrap();
    assert!(sim.simulator.backend.is_direct());
    sim.add_clock("clk", 10, 5);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    let mut time = 0;
    while sim.scheduler_stats().compiled_slots < 100 {
        time += 2000;
        sim.run_until(time).unwrap();
        assert_eq!(
            sim.simulator.get_as::<u16>(sim.signal("q")),
            (time / 10) as u16
        );
        assert!(
            std::time::Instant::now() < deadline,
            "{:?} {:?}",
            sim.hotspot_stats(),
            sim.scheduler_stats()
        );
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_cancellation_before_warmup_keeps_the_live_interpreter() {
    let mut sim = SimulatorBuilder::<Simulator>::new(PIPELINE, "Top")
        .build_tiered()
        .unwrap();
    assert!(sim.backend.is_direct());
    assert!(sim.cancel_background_compilation());
    let inputs: Vec<_> = (0..128).collect();
    assert_eq!(drive(&mut sim, &inputs), reference_outputs(&inputs));
    assert!(!sim.cancel_background_compilation());
    assert!(sim.hotspot_stats().is_none());
    assert!(sim.backend.is_direct());
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_compiles_division_in_the_scheduler() {
    let source = "`timescale 1ns/1ns
        module Top(input bit [15:0] divisor, output bit [15:0] quotient);
            bit clk;
            bit [15:0] q;
            always #5 clk = ~clk;
            always_ff @(posedge clk) q <= q + 16'd1;
            assign quotient = q / divisor;
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("divide.sv"))],
        "Top",
    )
    .build_tiered()
    .unwrap();
    let divisor = sim.signal("divisor");
    let quotient = sim.signal("quotient");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    let mut cycles = 0u64;
    while sim.scheduler_stats().compiled_slots < 256 {
        let d = (cycles % 7 + 1) as u16;
        sim.modify(|io| io.set(divisor, d)).unwrap();
        cycles += 100;
        sim.run_until(10 * cycles).unwrap();
        assert_eq!(sim.get(quotient), ((cycles as u16) / d).into());
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    assert!(sim.simulator.backend.is_direct());
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_compiles_variable_delay_and_indexed_nba() {
    let source = "`timescale 1ns/1ns
        module Top(output bit [7:0] q, output bit [7:0] count);
          bit [7:0] delay = 2;
          initial forever begin
            #(delay) count = count + 1;
            q[count[2:0]] <= ~q[count[2:0]];
            delay = 1 + (count % 3);
          end
        endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("dynamic.sv"))],
            "Top",
        )
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 0;
    let saved = sim.checkpoint().unwrap();
    while sim
        .hotspot_stats()
        .is_none_or(|stats| stats.compiled_calls < 256)
    {
        time += 113;
        assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        for name in ["q", "count"] {
            assert_eq!(
                sim.get(sim.signal(name)),
                reference.get(reference.signal(name)),
                "{name} at {time}"
            );
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    assert!(sim.simulator.backend.is_direct());
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
    sim.restore(&saved).unwrap();
    sim.run_until(time).unwrap();
    assert_eq!(
        sim.get(sim.signal("q")),
        reference.get(reference.signal("q"))
    );
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_suppresses_unknown_clocked_guards_and_write_indices() {
    let source = "`timescale 1ns/1ns
        module Top(input logic enable, input logic [1:0] index, input bit data,
                   output logic q, output logic [3:0] lanes);
            bit clk;
            always #1 clk = ~clk;
            always_ff @(posedge clk) begin
                if (enable) q <= 1'b1;
                else q <= 1'b0;
            end
            always @(posedge clk) lanes[index] = data;
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("unknown_guards.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let (enable, index, data, q, lanes) = (
        sim.signal("enable"),
        sim.signal("index"),
        sim.signal("data"),
        sim.signal("q"),
        sim.signal("lanes"),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 0;
    loop {
        let compiled = sim.scheduler_stats().compiled_slots >= 256;
        // Clear all lanes, then try to set one using each unknown encoding.
        for (pos, mask) in [(0u8, 0u8), (1, 0), (2, 0), (3, 0), (1, 1), (0, 1)] {
            sim.modify(|io| {
                io.set_four_state(enable, (pos & 1).into(), mask.into());
                io.set_four_state(index, pos.into(), mask.into());
                io.set(data, mask);
            })
            .unwrap();
            time += 32;
            sim.run_until(time).unwrap();
            let taken = u8::from(mask == 0 && pos & 1 != 0);
            assert_eq!(sim.get_four_state(q), (taken.into(), 0u8.into()));
            if mask != 0 {
                assert_eq!(sim.get_four_state(lanes), (0u8.into(), 0u8.into()));
            }
        }
        if compiled {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_compiles_signed_part_selects_in_the_scheduler() {
    let source = "`timescale 1ns/1ns
        module Top(input logic signed [5:0] pos, output logic [3:0] y);
            bit clk;
            bit [7:0] q;
            always #5 clk = ~clk;
            always_ff @(posedge clk) q <= q + 1;
            assign y = q[pos+:4];
        endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("slice.sv"))], "Top")
            .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 0;
    while sim.scheduler_stats().compiled_slots < 512 {
        for n in [0u8, 2, 5, 7, 8, 31, 32, 60, 61, 63] {
            let pos = sim.signal("pos");
            sim.modify(|io| io.set(pos, n)).unwrap();
            let other = reference.signal("pos");
            reference.modify(|io| io.set(other, n)).unwrap();
            time += 35;
            sim.run_until(time).unwrap();
            reference.run_until(time).unwrap();
            assert_eq!(
                sim.get_four_state(sim.signal("y")),
                reference.get_four_state(reference.signal("y")),
                "{n} at {time}"
            );
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_inlines_automatic_function_in_clocked_design() {
    let source = "`timescale 1ns/1ns
        module Top(output bit [7:0] y);
            bit clk;
            bit [7:0] q;
            function automatic bit [7:0] transform(input bit [7:0] x);
              if(x[0]) return x + 8'd3;
              return x ^ 8'hf0;
            endfunction
            always #1 clk = ~clk;
            always_ff @(posedge clk) q <= q + 8'd1;
            assign y = transform(q);
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("function.sv"))],
        "Top",
    )
    .build_tiered()
    .unwrap();
    let mut cycles = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while sim.scheduler_stats().compiled_slots < 512 {
        cycles += 99;
        sim.run_until(2 * cycles).unwrap();
        let x = cycles as u8;
        let y = if x & 1 != 0 {
            x.wrapping_add(3)
        } else {
            x ^ 0xf0
        };
        assert_eq!(sim.get(sim.signal("y")), y.into());
        let stats = sim.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries, 0);
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_keeps_loop_exits_inside_the_compiled_entry() {
    let source = "module Top(input bit [7:0] d, output int y);
        always_comb begin
            y = 0;
            for (int i=0; i<d; i++) begin
                if (i == 3) continue;
                if (i == 7) break;
                y += i;
            end
        end
    endmodule";
    let mut sim =
        Simulator::from_sv_sources(vec![(source, std::path::Path::new("branches.sv"))], "Top")
            .build_tiered()
            .unwrap();
    let d = sim.signal("d");
    let y = sim.signal("y");
    let start = std::time::Instant::now();
    for n in (0..12u8).cycle() {
        sim.modify(|io| io.set(d, n)).unwrap();
        let expected: u8 = (0..n.min(7)).filter(|&i| i != 3).sum();
        assert_eq!(sim.get_as::<u32>(y), u32::from(expected), "input {n}");
        let stats = sim.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries, 0, "{stats:?}");
        if stats.compiled_calls > 256 {
            break;
        }
        assert!(start.elapsed().as_secs() < 15, "{stats:?}");
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
#[test]
fn direct_tier_schedules_variable_delays_and_treats_unknown_as_zero() {
    let source = "`timescale 1ns/1ns
        module Top(output bit [15:0] q);
            logic [3:0] delay = 2;
            initial forever begin
                #(delay) q = q + 1;
                delay = (q % 3 == 0) ? 4'bx001 : 2;
            end
        endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("variable_delay.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let start = std::time::Instant::now();
    let mut until = 0;
    while sim.scheduler_stats().compiled_slots < 256 {
        until += 103;
        sim.run_until(until).unwrap();
        reference.run_until(until).unwrap();
        assert_eq!(
            sim.get(sim.signal("q")),
            reference.get(reference.signal("q")),
            "at {until}"
        );
        let stats = sim.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries, 0, "{stats:?}");
        assert!(start.elapsed().as_secs() < 15, "{stats:?}");
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_stops_at_a_fatal_runtime_call() {
    let source = r#"module Top(input bit [7:0] d, output bit [7:0] y);
        always_comb begin
            if (d == 255) $fatal(1, "bad input");
            y = d;
        end
    endmodule"#;
    let mut sim =
        Simulator::from_sv_sources(vec![(source, std::path::Path::new("fatal.sv"))], "Top")
            .build_tiered()
            .unwrap();
    let d = sim.signal("d");
    let y = sim.signal("y");
    let start = std::time::Instant::now();
    for n in (1..=100u8).cycle() {
        sim.modify(|io| io.set(d, n)).unwrap();
        assert_eq!(sim.get_as::<u8>(y), n);
        let stats = sim.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries, 0, "{stats:?}");
        if stats.compiled_calls > 32 {
            sim.modify(|io| io.set(d, 255u8)).unwrap();
            let err = sim.eval_comb().unwrap_err();
            assert!(err.to_string().contains("bad input"), "{err}");
            let y_slot = sim.signal_layout(y);
            assert_eq!(sim.backend.get_as::<u8>(y_slot), n);
            break;
        }
        assert!(start.elapsed().as_secs() < 15, "{stats:?}");
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_preserves_observer_order_across_delta_cycles() {
    let source = r#"module Top(a: input logic, y: output logic<2>) {
        var x: logic<3>;
        always_comb {
            x[0] = a;
            $display("lanes=%0d", x[2:1]);
            y = x[2:1];
        }
        assign x[1] = x[0];
        assign x[2] = x[1];
    }"#;
    let mut sim = Simulator::builder(source, "Top").build_tiered().unwrap();
    let mut reference = Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    let a = sim.signal("a");
    let y = sim.signal("y");
    let input = reference.signal("a");
    let _ = sim.drain_runtime_events();
    let _ = reference.drain_runtime_events();
    let start = std::time::Instant::now();
    for n in [1u8, 0].into_iter().cycle() {
        sim.modify(|io| io.set(a, n)).unwrap();
        reference.modify(|io| io.set(input, n)).unwrap();
        assert_eq!(sim.get_as::<u8>(y), n * 3);
        let events = sim.drain_runtime_events();
        assert_eq!(events.len(), 3);
        assert_eq!(events, reference.drain_runtime_events());
        let stats = sim.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries, 0, "{stats:?}");
        if stats.compiled_calls > 128 {
            break;
        }
        assert!(start.elapsed().as_secs() < 15, "{stats:?}");
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_normalizes_shared_z_only_on_ambiguous_selection() {
    let source = "`timescale 1ns/1ns
        module Top(input logic [1:0] sel, input logic [129:0] a, b, output logic [129:0] y);
            bit clk;
            always #5 clk = ~clk;
            assign y = sel ? a : b;
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("conditional.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let (sel, a, b, y) = (
        sim.signal("sel"),
        sim.signal("a"),
        sim.signal("b"),
        sim.signal("y"),
    );
    let z = (num_bigint::BigUint::from(1u8) << 129usize) | num_bigint::BigUint::from(4u8);
    sim.modify(|io| {
        io.set_four_state(a, 1u8.into(), z.clone());
        io.set_four_state(b, 0u8.into(), z.clone());
    })
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 0;
    loop {
        let compiled = sim.scheduler_stats().compiled_slots > 100;
        for (payload, mask) in [(0u8, 0u8), (1, 2), (0, 1), (2, 2)] {
            sim.modify(|io| io.set_four_state(sel, payload.into(), mask.into()))
                .unwrap();
            time += 43;
            sim.run_until(time).unwrap();
            let expected = if payload == 1 {
                (1u8.into(), z.clone())
            } else if mask == 0 {
                (0u8.into(), z.clone())
            } else {
                let unknown = &z | num_bigint::BigUint::from(1u8);
                (unknown.clone(), unknown)
            };
            assert_eq!(sim.get_four_state(y), expected);
        }
        if compiled {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_fifo_samples_guards_and_ram_addresses_before_publishing() {
    let source = concat!(
        "`timescale 1fs/1fs\n",
        include_str!("../../../testdata/verilator/Fifo.sv"),
        r#"
        module Bench(output wire [4:0] used, output wire empty, full, output wire [7:0] data);
            bit clk, rst;
            bit [4:0] phase;
            always #5 clk = ~clk;
            always_ff @(posedge clk) begin
                rst <= 1;
                if (rst) phase <= phase + 5'd1;
            end
            Top dut(clk, rst, !phase[4], {4'h0,phase[3:0]}, phase[4], data, empty, full, used);
        endmodule
        "#
    );
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("fifo.sv"))],
        "Bench",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    assert!(sim.simulator.backend.is_direct());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut n = 0u64;
    while sim.scheduler_stats().compiled_slots < 128 {
        n += 1;
        sim.run_until(10 * n).unwrap();
        let phase = (n - 1) % 32;
        let used = phase.min(32 - phase);
        for (name, value) in [
            ("used", used),
            ("empty", u64::from(used == 0)),
            ("full", u64::from(used == 16)),
            ("data", phase.saturating_sub(16)),
        ] {
            if name != "data" || used != 0 {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    (value.into(), 0u8.into()),
                    "{name} at edge {n}"
                );
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.simulator.backend.promotion_error()
        );
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[test]
fn direct_memory_file_and_independent_byte_writers_in_child() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("program.hex");
    std::fs::write(&path, "1234 abcd 5678 9abc\n").unwrap();
    let source = format!(
        r#"
        `timescale 1ns/1ns
        module Ram(input bit clk, input bit [1:0] addr, output wire [15:0] y);
            bit [15:0] mem [0:3];
            string path;
            initial begin
                path = "{}";
                $readmemh(path,mem,0,3);
            end
            always @(posedge clk) if (addr==1) mem[addr][7:0] <= 8'h55;
            always @(posedge clk) if (addr==2) mem[addr][15:8] <= 8'hee;
            assign y=mem[addr];
        endmodule
        module Top(output wire [15:0] y);
            bit clk;
            bit [1:0] addr;
            always #5 clk=~clk;
            always @(posedge clk) addr<=addr+1;
            Ram ram(clk,addr,y);
        endmodule
        "#,
        path.display()
    );
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(&source, std::path::Path::new("ram.sv"))], "Top")
            .four_state(false)
            .build_interpreter()
            .unwrap();
    for (n, value) in [0x1234u64, 0xabcd, 0x5678, 0x9abc, 0x1234, 0xab55, 0xee78]
        .into_iter()
        .enumerate()
    {
        sim.run_until(10 * n as u64 + 1).unwrap();
        assert_eq!(
            sim.get_four_state(sim.signal("y")),
            (value.into(), 0u8.into()),
            "edge {n}"
        );
    }
}

#[test]
fn direct_timed_feedback_settles_before_downstream_logic() {
    let source = "`timescale 1ns/1ns
        module Top(output wire [2:0] y);
            bit select;
            always #5 select = ~select;
            wire a, b;
            assign a = select ? b : 1'b0;
            assign b = select ? 1'b1 : a;
            assign y = {a,b,a^b};
        endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("feedback.sv"))],
            "Top",
        )
        .four_state(false)
    };
    let mut interpreter = make().build_interpreter().unwrap();
    let mut tiered = make().build_tiered().unwrap();
    for n in 0..256u64 {
        let time = 5 * n + 1;
        let expected = 6 * (n % 2);
        interpreter.run_until(time).unwrap();
        tiered.run_until(time).unwrap();
        assert_eq!(
            interpreter.get_four_state(interpreter.signal("y")),
            (expected.into(), 0u8.into())
        );
        assert_eq!(
            tiered.get_four_state(tiered.signal("y")),
            (expected.into(), 0u8.into())
        );
    }
}

#[test]
fn direct_unaligned_ram_updates_preserve_other_bits_and_unknowns() {
    let source = "`timescale 1ns/1ns
        module Top(output wire [12:0] y, z);
            logic [12:0] mem [0:1023];
            bit [9:0] addr;
            initial begin
                addr = 10'd1023;
                mem[0] = 13'h1abc;
                mem[1023] = 13'h1234;
                #2 mem[addr][7:3] = 5'b1x001;
                #2 mem[addr][6] = 1'b0;
            end
            assign y = mem[addr];
            assign z = mem[0];
        endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("unaligned.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut interpreter = make().build_interpreter().unwrap();
    let mut tiered = make().build_tiered().unwrap();
    for (time, value, mask) in [(1, 0x1234u64, 0u64), (3, 0x12cc, 0x40), (5, 0x128c, 0)] {
        interpreter.run_until(time).unwrap();
        tiered.run_until(time).unwrap();
        for (name, val, bits) in [("y", value, mask), ("z", 0x1abc, 0)] {
            assert_eq!(
                interpreter.get_four_state(interpreter.signal(name)),
                (val.into(), bits.into())
            );
            assert_eq!(
                tiered.get_four_state(tiered.signal(name)),
                (val.into(), bits.into())
            );
        }
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_scheduler_refreshes_samples_within_multi_slot_runs() {
    let src = r#"`timescale 1ns/1ns
        module Top(output bit [31:0] sampled);
            bit clk;
            bit [31:0] count;
            always #1 clk = ~clk;
            always_ff @(posedge clk) begin
                count <= count + 1;
                sampled <= $sampled(count);
            end
        endmodule"#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("sampled.sv"))], "Top")
            .build_tiered()
            .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut end = 0u64;
    while sim.scheduler_stats().compiled_slots < 64 {
        end += 128;
        sim.run_until(end).unwrap();
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let before = sim.scheduler_stats();
    end += 512;
    sim.run_until(end).unwrap();
    assert_eq!(sim.get(sim.signal("sampled")), (end / 2 - 1).into());
    let after = sim.scheduler_stats();
    assert_eq!(after.compiled_slots - before.compiled_slots, 512);
    assert!(after.compiled_runs - before.compiled_runs < 512);
}

#[test]
fn direct_scheduler_runs_between_memory_file_requests() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("image.hex");
    std::fs::write(&path, "1234 abcd\n").unwrap();
    let src = format!(
        r#"`timescale 1fs/1fs
        module Top(output wire [15:0] y, output bit [31:0] edges);
            bit clk;
            bit [15:0] mem [0:2047];
            initial begin
                $readmemh("{}",mem,0,1);
                #1000002;
                $readmemh("{}",mem,0,1);
            end
            always #1 clk = !clk;
            always @(posedge clk) edges <= edges + 1;
            assign y = mem[edges[10:0]];
        endmodule"#,
        path.display(),
        path.display()
    );
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(&src, std::path::Path::new("mixed.sv"))], "Top")
            .four_state(false)
            .build_tiered()
            .unwrap();
    assert!(sim.simulator.backend.is_direct());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut n = 0u64;
    while sim.scheduler_stats().compiled_slots < 64 {
        n += 1;
        sim.run_until(2 * n).unwrap();
        assert_eq!(sim.get(sim.signal("edges")), n.into());
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.scheduler_stats()
        );
    }
    assert!(n < 500000);
    std::fs::write(&path, "5678 fedc\n").unwrap();
    for (n, y) in [
        (499712, 0x1234u16),
        (499713, 0xabcd),
        (501760, 0x5678),
        (501761, 0xfedc),
    ] {
        sim.run_until(2 * n).unwrap();
        assert_eq!(sim.get(sim.signal("edges")), n.into());
        assert_eq!(sim.get(sim.signal("y")), y.into());
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[test]
fn direct_tier_preserves_cascaded_process_edges_across_inactive_regions() {
    // The source domain is already scheduled when the process drives src.
    // The #0 continuation advances the stable levels before NBA publication.
    let src = r#"`timescale 1fs/1fs
        module Top(output bit [31:0] root, a, b);
            bit clk, src, enable = 1;
            wire first = src & enable;
            wire second = first & enable;
            always #1 clk = !clk;
            always @(clk) src = clk;
            always @(posedge clk) #0;
            always @(posedge clk) root <= root + 1;
            always @(posedge first) a <= a + 1;
            always @(posedge second) b <= b + 1;
        endmodule"#;
    for four_state in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src, std::path::Path::new("cascade.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build_tiered()
        .unwrap();
        assert!(sim.simulator.backend.is_direct());
        for edges in [1u32, 50, 4096] {
            sim.run_until(2 * u64::from(edges)).unwrap();
            for name in ["root", "a", "b"] {
                assert_eq!(
                    sim.get(sim.signal(name)),
                    edges.into(),
                    "{name}, four_state={four_state}"
                );
            }
        }
    }
}

#[test]
fn direct_tier_reads_the_clock_copy_that_woke_a_process() {
    // On every falling edge both delay kernels are ready. The next
    // activation must see the same clock value that its wait observed.
    let src = r#"`timescale 1fs/1fs
        module Top(output bit [31:0] edges);
            bit clk, other, value;
            wire copy_clk = clk;
            always #1 clk = !clk;
            always #2 other = !other;
            always @(copy_clk or other) begin
                case (other)
                    0: value = copy_clk;
                    default: value = copy_clk;
                endcase
            end
            always @(posedge value) edges <= edges + 1;
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("clock_copy.sv"))],
        "Top",
    )
    .four_state(false)
    .build_tiered()
    .unwrap();
    assert!(sim.simulator.backend.is_direct());
    for n in [50u32, 4096] {
        sim.run_until(2 * u64::from(n)).unwrap();
        assert_eq!(sim.get(sim.signal("edges")), n.into());
    }
}

#[test]
fn direct_scheduler_splits_dynamic_memory_bits_at_the_physical_stride() {
    for width in [7usize, 65, 184] {
        let top = width - 1;
        let src = format!(
            r#"`timescale 1fs/1fs
            module Top(output wire [{top}:0] a,b,c,d);
                bit clk;
                bit [4:0] phase;
                logic [1:0] word_ix;
                integer lane;
                logic [{top}:0] mem[3:0];
                always #1 clk = !clk;
                always @(negedge clk) begin
                    phase = phase + 1;
                    word_ix = phase[1:0];
                    case(phase[4:2])
                        0: lane=0;
                        1: lane={top};
                        2: lane={width};
                        3: lane=-1;
                        4: lane='x;
                        5: lane='z;
                        6: begin lane=1; word_ix='x; end
                        default: lane={top}/2;
                    endcase
                end
                always @(posedge clk) begin
                    mem[word_ix][lane] <= phase[4] ? 1'bz : phase[0];
                end
                assign a=mem[0];assign b=mem[1];assign c=mem[2];assign d=mem[3];
            endmodule"#
        );
        let build = || {
            crate::Simulation::from_sv_sources(
                vec![(src.as_str(), std::path::Path::new("memory_bit.sv"))],
                "Top",
            )
            .four_state(true)
        };
        let mut sim = build().build_tiered().unwrap();
        let mut plain = build().build_interpreter().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut time = 0;
        while sim.scheduler_stats().compiled_slots < 128 {
            time += 128;
            sim.run_until(time).unwrap();
            assert!(
                std::time::Instant::now() < deadline,
                "width={width} {:?}",
                sim.scheduler_stats()
            );
        }
        let before = sim.scheduler_stats();
        for tick in 0..=32 {
            sim.run_until(time + 2 * tick).unwrap();
            plain.run_until(time + 2 * tick).unwrap();
            for name in ["a", "b", "c", "d"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    plain.get_four_state(plain.signal(name)),
                    "{name} width={width} tick={tick}"
                );
            }
        }
        assert_eq!(
            sim.scheduler_stats().compiled_slots - before.compiled_slots,
            64
        );
    }
}

#[test]
fn direct_clock_samples_associative_bytes_with_missing_and_unknown_keys() {
    let source = r#"`timescale 1fs/1fs
        module Top(input logic [7:0] base,
                   output logic [127:0] data,output logic [15:0] present);
            bit clk;
            integer i;
            logic [7:0] mem[logic [7:0]];
            initial begin
                mem[0]=8'hzz;
                mem[1]=8'hx2;
                mem[7]=8'h42;
                mem[15]=8'hff;
            end
            always #1 clk=!clk;
            always @(posedge clk) begin
                for(i=0;i<128/8;i++) begin
                    data[i*8+:8] <= mem.exists(base+i) ? mem[base+i] : 8'h55;
                    present[i] <= mem.exists(base+i);
                end
            end
        endmodule"#;
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("sample_mem.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut plain = make().build_interpreter().unwrap();
    let base = sim.signal("base");
    let input = plain.signal("base");
    sim.simulator.set(base, 0u8);
    plain.simulator.set(input, 0u8);
    let mut time = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while sim.scheduler_stats().compiled_slots < 64 {
        time += 128;
        sim.run_until(time).unwrap();
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.scheduler_stats()
        );
    }
    plain.run_until(time).unwrap();
    let before = sim.scheduler_stats();
    for (key, invalid) in [
        (0u8, 0u8),
        (7, 0),
        (1, 1),
        (0, 128),
        (250, 0),
        (1, 0),
        (0, 0),
    ] {
        sim.simulator
            .set_four_state(base, key.into(), invalid.into());
        plain
            .simulator
            .set_four_state(input, key.into(), invalid.into());
        time += 2;
        sim.run_until(time).unwrap();
        plain.run_until(time).unwrap();
        for name in ["data", "present"] {
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                plain.get_four_state(plain.signal(name)),
                "{name} key={key} mask={invalid}"
            );
        }
        if invalid != 0 || key == 0 {
            let valid = if invalid == 0 { 0x8083u16 } else { 0 };
            assert_eq!(
                sim.get_four_state(sim.signal("present")),
                (valid.into(), 0u8.into())
            );
        }
    }
    assert_eq!(
        sim.scheduler_stats().compiled_slots - before.compiled_slots,
        14
    );
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[test]
fn direct_scheduler_replays_counted_masked_writes_in_iteration_order() {
    for width in [7usize, 65, 184] {
        let top = width - 1;
        let src = format!(
            r#"`timescale 1fs/1fs
            module Top(output wire [{top}:0] a,b,c,d,output wire [31:0] progress);
                bit clk;
                bit [3:0] phase;
                logic [1:0] ix;
                integer i;
                logic [{top}:0] mask,data;
                logic [{top}:0] mem[3:0];
                always #1 clk=!clk;
                always @(negedge clk) begin
                    phase=phase+1;
                    ix=phase[1:0];
                    case (phase[3:2])
                        0: begin mask='1; data='0; end
                        1: begin mask='1; data='z; end
                        2: begin mask='x; data='1; end
                        3: begin mask='1; data='1; ix='x; end
                    endcase
                    mask[3]=1'b0;
                    mask[5]=1'bz;
                    data[2]=1'bx;
                end
                always @(posedge clk) begin
                    if(phase!=0) begin
                        mem[ix][2] <= 1'b0;
                        for(i=0;i<{width};i++) begin
                            if(mask[i]) mem[ix][i]<=data[i];
                        end
                        mem[ix][1] <= 1'b1;
                    end
                end
                assign a=mem[0];assign b=mem[1];assign c=mem[2];assign d=mem[3];
                assign progress=i;
            endmodule"#
        );
        let build = || {
            crate::Simulation::from_sv_sources(
                vec![(src.as_str(), std::path::Path::new("masked_loop.sv"))],
                "Top",
            )
            .four_state(true)
        };
        let mut sim = build().build_tiered().unwrap();
        let mut plain = build().build_interpreter().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut time = 0;
        while sim.scheduler_stats().compiled_slots < 128 {
            time += 128;
            sim.run_until(time).unwrap();
            assert!(
                std::time::Instant::now() < deadline,
                "width={width} {:?}",
                sim.scheduler_stats()
            );
        }
        let before = sim.scheduler_stats();
        for tick in 0..=32 {
            sim.run_until(time + tick).unwrap();
            plain.run_until(time + tick).unwrap();
            for name in ["a", "b", "c", "d", "progress"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    plain.get_four_state(plain.signal(name)),
                    "{name} width={width} tick={tick}"
                );
            }
        }
        assert_eq!(
            sim.scheduler_stats().compiled_slots - before.compiled_slots,
            32
        );
    }
}

#[test]
fn direct_scheduler_samples_signed_subscripts_on_three_bit_elements() {
    let src = r#"`timescale 1fs/1fs
        module Top(output wire [2:0] q, output wire [2:0] reversed);
            bit clk;
            bit [3:0] phase;
            integer index;
            logic [2:0] up [0:7], down [7:0];
            always #1 clk = !clk;
            always @(negedge clk) begin
                phase = phase + 1;
                case (phase)
                    8: index = -1;
                    9: index = 8;
                   10: index = 'x;
                   11: index = 'z;
                   default: index = {28'b0,phase};
                endcase
            end
            initial index=0;
            always @(posedge clk) begin
                up[index] <= phase[3] ? 3'h7 : phase[2:0];
                down[index] <= phase[3] ? 3'h0 : ~phase[2:0];
            end
            assign q = up[index];
            assign reversed = down[index];
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("signed_element.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    assert!(sim.simulator.backend.is_direct());
    let mut time = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while sim.scheduler_stats().compiled_slots < 256 {
        time += 256;
        sim.run_until(time).unwrap();
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.scheduler_stats()
        );
    }
    for tick in 0..24u64 {
        sim.run_until(time + tick * 2).unwrap();
        let phase = tick % 16;
        for (name, inv) in [("q", 0u64), ("reversed", 7)] {
            let want = if phase < 8 {
                (phase ^ inv, 0u8)
            } else {
                (7, 7)
            };
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                (want.0.into(), want.1.into()),
                "{name} phase {phase}"
            );
        }
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[test]
fn direct_scheduler_reads_single_bit_elements_and_rejects_missing_addresses() {
    let source = r#"`timescale 1fs/1fs
        module Top(output wire q);
            bit clk;
            bit [2:0] phase;
            wire [2:0] addr = phase == 5 ? 3'b0x1 : phase == 6 ? 3'b00z : phase;
            logic mem [0:3];
            always #1 clk = !clk;
            always @(posedge clk) begin
                phase <= phase + 1;
                mem[addr] <= phase < 4 ? phase[0] : !phase[0];
            end
            assign q = mem[addr];
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("bit_ram.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    assert!(sim.simulator.backend.is_direct());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut time = 0;
    while sim.scheduler_stats().compiled_slots < 256 {
        time += 256;
        sim.run_until(time).unwrap();
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.scheduler_stats()
        );
    }
    for phase in 0..12u64 {
        sim.run_until(time + 2 * phase).unwrap();
        let expected = if phase % 8 < 4 {
            (phase & 1, 0u8)
        } else {
            (1, 1)
        };
        assert_eq!(
            sim.get_four_state(sim.signal("q")),
            (expected.0.into(), expected.1.into()),
            "phase {phase}"
        );
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[test]
fn direct_scheduler_bounds_unaligned_ram_lanes() {
    let src = r#"`timescale 1fs/1fs
        module Top(output wire [12:0] y);
            bit clk;
            bit [10:0] addr;
            bit [12:0] mem[0:1024];
            always #1 clk = !clk;
            always @(posedge clk) begin
                mem[addr][11:4] <= addr <= 1024 ? 8'h57 : 8'had;
                addr <= addr + 1;
            end
            assign y = mem[addr];
        endmodule"#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("lanes.sv"))], "Top")
            .four_state(false)
            .build_tiered()
            .unwrap();
    assert!(sim.simulator.backend.is_direct());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut time = 0;
    while sim.scheduler_stats().compiled_slots < 4096 {
        time += 4096;
        sim.run_until(time).unwrap();
        assert_eq!(sim.get(sim.signal("y")), 0x570u32.into());
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.scheduler_stats()
        );
    }
    for (delta, value) in [(2048, 0x570u32), (2050, 0), (4094, 0), (4096, 0x570)] {
        sim.run_until(time + delta).unwrap();
        assert_eq!(sim.get(sim.signal("y")), value.into());
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[test]
fn direct_tier_resamples_combinational_inputs_when_rearming_shared_indices() {
    // Both blocks wake together. The second input follows the first
    // block's output through a continuous assignment during the rearm.
    let src = r#"`timescale 1fs/1fs
        module Top(output bit a, b);
            bit [3:0] req;
            integer j;
            wire [3:0] ready = {4{a}};
            always @(*) begin
                a = 0;
                for (j=0; j<4; j=j+1) a = a | req[j];
            end
            always @(*) begin
                b = 0;
                for (j=0; j<4; j=j+1) b = b | (req[j] & ready[j]);
            end
            always #2 req = req ^ 4'h8;
        endmodule"#;
    for four_state in [false, true] {
        let make = || {
            crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("rearm.sv"))], "Top")
                .four_state(four_state)
        };
        let mut interpreter = make().build_interpreter().unwrap();
        let mut tiered = make().build_tiered().unwrap();
        assert!(tiered.simulator.backend.is_direct());
        for i in [1u64, 2, 3, 512, 513, 1025] {
            interpreter.run_until(2 * i + 1).unwrap();
            tiered.run_until(2 * i + 1).unwrap();
            for name in ["a", "b"] {
                assert_eq!(
                    interpreter.get(interpreter.signal(name)),
                    (i % 2).into(),
                    "interp {name} at {i}"
                );
                assert_eq!(
                    tiered.get(tiered.signal(name)),
                    (i % 2).into(),
                    "tiered {name} at {i}"
                );
            }
        }
    }
}

#[test]
fn direct_tier_observes_source_edges_and_delayed_publications() {
    // Trigger a large fan-out of independent NBAs and a blocking counter.
    // The derived clock must see the source update even when the clock
    // generator was the only ready process in the active queue.
    let mut src = String::from(
        r#"`timescale 1fs/1fs
        module Top(output bit [31:0] sampled, observed);
            bit clk;
            wire derived = clk;
            int unsigned count;
            always #2 clk = ~clk;
            always @(posedge derived) sampled = count;
            always @(posedge clk) count = count + 1;
    "#,
    );
    for i in 0..40 {
        src.push_str(&format!(
            "bit q{i}; always @(posedge clk) q{i} <= #1 ~q{i};\n"
        ));
    }
    src.push_str("always @(posedge q39) observed = observed + 1; endmodule");
    for four_state in [false, true] {
        let make = || {
            crate::Simulation::from_sv_sources(
                vec![(&*src, std::path::Path::new("listeners.sv"))],
                "Top",
            )
            .four_state(four_state)
        };
        let mut interpreter = make().build_interpreter().unwrap();
        let mut tiered = make().build_tiered().unwrap();
        assert!(tiered.simulator.backend.is_direct());
        for n in [0u64, 1, 17, 255, 512] {
            for delta in [0, 1] {
                let time = 4 * n + 2 + delta;
                interpreter.run_until(time).unwrap();
                tiered.run_until(time).unwrap();
                for (name, expected) in [("sampled", n + 1), ("observed", (n + delta).div_ceil(2))]
                {
                    assert_eq!(
                        interpreter.get(interpreter.signal(name)),
                        expected.into(),
                        "interp {name} at {time}"
                    );
                    assert_eq!(
                        tiered.get(tiered.signal(name)),
                        expected.into(),
                        "tiered {name} at {time}"
                    );
                }
            }
        }
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_keeps_each_sample_until_its_own_publication() {
    let src = r#"module Top(input bit clk, input logic [7:0] d, output logic [7:0] q);
        always_ff @(posedge clk) q <= d;
    endmodule"#;
    for four_state in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src, std::path::Path::new("ordered_samples.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build_tiered()
        .unwrap();
        let clk = sim.simulator.event("clk");
        let d = sim.signal("d");
        let q = sim.signal("q");
        let start = std::time::Instant::now();
        loop {
            for value in [0x2au8, 0x53, 0x84] {
                sim.simulator.set(d, value);
                sim.simulator.backend.eval_only_ff_at(clk).unwrap();
            }
            sim.simulator.set(d, 0xffu8);
            for value in [0x2au8, 0x53, 0x84] {
                sim.simulator.backend.apply_ff_at(clk).unwrap();
                assert_eq!(sim.simulator.get_as::<u8>(q), value);
            }
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls > 100 {
                assert!(stats.compiled_entries >= 2, "{stats:?}");
                break;
            }
            assert!(start.elapsed().as_secs() < 8, "{stats:?}");
        }
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_packed_logic_preserves_each_unknown_and_high_impedance_bit() {
    let src = r#"module Top(input logic gate, input logic [5:0] d,
          output logic [3:0] lanes, output logic [3:0] broadcast,
          output logic [3:0] reversed, output logic [3:0] raw);
          assign lanes = { !gate && !d[4], !gate && !d[3],
                           !gate && !d[2], !gate && !d[1] };
          assign broadcast = {gate,gate,gate,gate};
          assign reversed = {d[1],d[2],d[3],d[4]};
          assign raw = {d[4],d[3],d[2],d[1]};
    endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("packed_logic.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let gate = sim.signal("gate");
    let d = sim.signal("d");
    let start = std::time::Instant::now();
    loop {
        for (g, m) in [(0u8, 0u8), (0, 1), (1, 0), (1, 1)] {
            sim.simulator.set_four_state(gate, g.into(), m.into());
            // The selected bits are 0 1 X Z, followed by Z X 1 0.
            for (v, x) in [(6u8, 3u8), (6, 12)] {
                sim.simulator
                    .set_four_state(d, (v << 1).into(), (x << 1).into());
                sim.simulator.eval_comb().unwrap();
                let mut check = |name: &str, v: u8, x: u8| {
                    assert_eq!(
                        sim.get_four_state(sim.signal(name)),
                        (v.into(), x.into()),
                        "{name} gate={g}/{m}"
                    );
                };
                check("raw", v, x);
                check("reversed", v.reverse_bits() >> 4, x.reverse_bits() >> 4);
                check("broadcast", g * 15, m * 15);
                let possible = if (g, m) == (1, 0) { 0 } else { (!v | x) & 15 };
                check(
                    "lanes",
                    possible,
                    if m != 0 { possible } else { possible & x },
                );
            }
        }
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls > 100 {
            assert_eq!(stats.failed_entries, 0);
            break;
        }
        assert!(start.elapsed().as_secs() < 10, "{stats:?}");
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_loads_unaligned_lanes_of_a_wide_packed_bus() {
    let src = "module Top(input logic [10239:0] bus, output logic [19:0] lanes);
        assign lanes = {bus[10239:10230],bus[4102:4093]};
    endmodule";
    for four_state in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src, std::path::Path::new("packed_bus.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build_tiered()
        .unwrap();
        let bus = sim.signal("bus");
        let lanes = sim.signal("lanes");
        let start = std::time::Instant::now();
        for i in 0u32.. {
            let bits = (i.wrapping_mul(0x351a1) ^ 0x538ed) & 0xfffff;
            let x = if four_state { bits & 0x55aaa } else { 0 };
            let pack = |v: u32| {
                (num_bigint::BigUint::from(v >> 10) << 10230usize)
                    | (num_bigint::BigUint::from(v & 1023) << 4093usize)
            };
            sim.simulator.set_four_state(bus, pack(bits), pack(x));
            sim.simulator.eval_comb().unwrap();
            assert_eq!(sim.get_four_state(lanes), (bits.into(), x.into()));
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls > 100 {
                assert_eq!(stats.failed_entries, 0);
                break;
            }
            assert!(start.elapsed().as_secs() < 8, "{stats:?}");
        }
    }
}

#[test]
fn direct_partial_write_keeps_neighboring_data_and_mask_bits() {
    let src = r#"module Top(input bit clk, input logic [63:0] d, input logic [5:0] at,
        input logic [7:0] divisor, output logic [79:0] q, output logic [7:0] result);
        always_ff @(posedge clk) q[at +: 64] <= d;
        assign result = (q[7:0] + 8'd1) / divisor;
    endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("narrow_lanes.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let clk = sim.simulator.event("clk");
    let d = sim.signal("d");
    let at = sim.signal("at");
    let q = sim.signal("q");
    let divisor = sim.signal("divisor");
    let result = sim.signal("result");
    let mut data = 0x2c31_1234_5678_9abc_def0u128;
    let mut mask = 0x8000_0000_0000_0000_0100u128;
    sim.simulator.set_four_state(q, data.into(), mask.into());
    for (lsb, value, unknown) in [
        (7u8, 0x8123456789abcdefu64, 0x8000000000000010u64),
        (3, 0, 0),
        (17, u64::MAX, 0xaaaa),
    ] {
        sim.simulator.set(at, lsb);
        sim.simulator
            .set_four_state(d, value.into(), unknown.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        let keep = !(u128::from(u64::MAX) << lsb);
        let merge =
            |old: u128, word: u64| ((old & keep) | (u128::from(word) << lsb)) & ((1u128 << 80) - 1);
        data = merge(data, value);
        mask = merge(mask, unknown);
        assert_eq!(sim.get_four_state(q), (data.into(), mask.into()));
    }
    for (den, answer, x) in [(0u8, 255u8, 255u8), (1, 1, 0)] {
        sim.simulator.set(divisor, den);
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(result), (answer.into(), x.into()));
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_samples_clocked_loops_before_publishing() {
    let source = "`timescale 1ns/1ns
        module Top(input logic enable, input logic [7:0] d,
                   output logic [7:0] q, output integer i);
            bit clk;
            always #1 clk = ~clk;
            Counter dut(clk, enable, d, q, i);
        endmodule
        module Counter(input bit clk, input logic enable, input logic [7:0] d,
                       output logic [7:0] q, output integer i);
            always_ff @(posedge clk) begin
                i = 1;
                if (enable && i == 1) begin
                    for (i = 0; i < 8; i = i + 1) q[i] <= d[i];
                end else begin
                    q <= 8'h35;
                end
            end
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("iterator.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 0;
    let (enable, d, q, i) = (
        sim.signal("enable"),
        sim.signal("d"),
        sim.signal("q"),
        sim.signal("i"),
    );
    while sim.scheduler_stats().compiled_slots < 512 {
        for (level, x) in [(1u8, 0u8), (0, 0), (1, 1)] {
            sim.modify(|io| {
                io.set_four_state(enable, level.into(), x.into());
                io.set_four_state(d, 0xadu8.into(), 0x18u8.into());
            })
            .unwrap();
            time += 2;
            sim.run_until(time).unwrap();
            let taken = level == 1 && x == 0;
            let (bits, mask) = if taken {
                (0xadu8, 0x18u8)
            } else {
                (0x35u8, 0u8)
            };
            assert_eq!(sim.get_four_state(q), (bits.into(), mask.into()));
            assert_eq!(
                sim.get_four_state(i),
                (if taken { 8u8 } else { 1u8 }.into(), 0u8.into())
            );
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
}

#[cfg(hotspot_jit)]
#[test]
fn direct_tier_copies_wide_four_state_buses_in_the_scheduler() {
    let source = "`timescale 1ns/1ns
        module Top(input logic [4608:0] data, output logic [4608:0] out, output bit q);
            bit clk;
            always #1 clk = ~clk;
            always_ff @(posedge clk) q <= ~q;
            assign out = data;
        endmodule";
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("bus.sv"))], "Top")
            .four_state(true)
            .build_tiered()
            .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let (data, out) = (sim.signal("data"), sim.signal("out"));
    let mut time = 0;
    while sim.scheduler_stats().compiled_slots < 512 {
        let bits = (BigUint::from(1u8) << 4608usize) | BigUint::from(time);
        let mask = (BigUint::from(3u8) << 4095usize) | BigUint::from(time + 1u64);
        sim.modify(|io| io.set_four_state(data, bits.clone(), mask.clone()))
            .unwrap();
        time += 2;
        sim.run_until(time).unwrap();
        assert_eq!(sim.get_four_state(out), (bits, mask));
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
}

#[test]
fn direct_comb_tracks_host_bytes_and_retained_views_across_passes() {
    use crate::backend::SimBackend;

    let mut src = String::from("module Top(input logic [63:0] d");
    for n in 0..80 {
        src.push_str(&format!(", output logic [63:0] y{n}"));
    }
    src.push_str(");");
    for n in 0..80 {
        src.push_str(&format!("assign y{n} = d;"));
    }
    src.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src.as_str(), std::path::Path::new("host_bytes.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let input = sim.simulator.signal("d");
    let output = sim.signal("y63");
    sim.simulator.set_four_state(input, 0u8.into(), 0u8.into());
    sim.simulator.eval_comb().unwrap();
    let saved = sim.checkpoint().unwrap();

    // A single host write straddles the value and mask planes.
    let input_offset = sim.signal_layout(input).offset;
    sim.simulator
        .backend
        .write_memory(input_offset + 7, &[0x45, 0x22]);
    sim.simulator.eval_comb().unwrap();
    assert_eq!(
        sim.get_four_state(output),
        ((0x45u64 << 56).into(), 0x22u8.into())
    );
    sim.restore(&saved).unwrap();
    sim.simulator.eval_comb().unwrap();
    assert_eq!(sim.get_four_state(output), (0u8.into(), 0u8.into()));

    let (base, len) = sim.simulator.memory_as_mut_ptr();
    assert!(input_offset + 8 < len);
    for value in [3u8, 0x42, 0] {
        // SAFETY: this live simulator owns the image. The in-bounds
        // writes are between calls, with no concurrent execution.
        unsafe {
            *base.add(input_offset) = value;
            *base.add(input_offset + 8) = value ^ 0x55;
        }
        sim.simulator.eval_comb().unwrap();
        assert_eq!(
            sim.get_four_state(output),
            (value.into(), (value ^ 0x55).into())
        );
    }
}

#[test]
fn direct_comb_snapshot_tracks_mask_changes_and_destination_overrides() {
    // Enough independent drivers to enable snapshots. A packed signal
    // crosses a word boundary, and only its mask changes on the second pass.
    let mut src = String::from("module Top(input logic [72:0] data");
    for n in 0..72 {
        src.push_str(&format!(", output logic [72:0] y{n}"));
    }
    src.push_str(");");
    for n in 0..72 {
        src.push_str(&format!("assign y{n} = data;"));
    }
    src.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src.as_str(), std::path::Path::new("snapshot.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let input = sim.signal("data");
    let output = sim.signal("y37");
    let data = (1u128 << 72) | 0x531;
    for mask in [0u128, 1 << 71, 1 << 63, 7, 0] {
        sim.simulator
            .set_four_state(input, data.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(output), (data.into(), mask.into()));
        sim.simulator.set_four_state(output, 0u8.into(), 0u8.into());
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(output), (data.into(), mask.into()));
    }
}

#[test]
fn direct_comb_dirty_chain_propagates_across_bitmap_words() {
    let mut source = String::from("module Top(input logic [7:0] data, output logic [7:0] result);");
    source.push_str("wire [7:0] s0 = data;");
    for i in 1..=143 {
        source.push_str(&format!("wire [7:0] s{i} = s{} ^ 8'h81;", i - 1));
    }
    source.push_str("assign result = s143; endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("chain.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let input = sim.signal("data");
    let output = sim.signal("result");
    for byte in [0u8, 128, 3, 3, 0] {
        sim.simulator.set_four_state(input, byte.into(), 0u8.into());
        sim.simulator.eval_comb().unwrap();
        assert_eq!(
            sim.get_four_state(output),
            ((byte ^ 0x81).into(), 0u8.into())
        );
    }
}

#[test]
fn direct_wait_tracks_comb_writes_across_blocks_and_raw_access() {
    check_wait_fanout(70);
}

#[test]
fn direct_wait_tracks_comb_writes_in_a_single_word() {
    check_wait_fanout(8);
}

fn check_wait_fanout(processes: usize) {
    use crate::backend::SimBackend;
    use num_bigint::BigUint;
    let mut source =
        String::from("`timescale 1ns/1ns\nmodule Top(input bit gate, input logic [69:0] d);");
    // Keep the same sparse driver cache and vary the number of waiters.
    for i in 0..70 {
        source.push_str(&format!("wire line{i} = d[{i}] & gate; "));
        if processes == 70 || i < 5 || matches!(i, 63 | 64 | 69) {
            source.push_str(&format!(
                "bit [7:0] count{i}; initial forever begin @(posedge line{i}); count{i}++; end "
            ));
        }
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("wait_fanout.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let gate = sim.signal("gate");
    let data = sim.signal("d");
    let n = sim.simulator.program.runtime_schema.processes.len();
    assert_eq!(n, processes);
    let mut pending = vec![0; n.div_ceil(64)];
    assert!(sim.simulator.backend.take_wait_changes(&mut pending, n));
    assert!(pending.iter().all(|&mask| mask == u64::MAX));
    pending.fill(0);
    assert!(sim.simulator.backend.take_wait_changes(&mut pending, n));
    assert!(pending.iter().all(|&mask| mask == 0));
    sim.modify(|io| {
        io.set(gate, 0u8);
        io.set(data, 0u8);
    })
    .unwrap();
    sim.run_until(1).unwrap();
    sim.modify(|io| {
        io.set(gate, 1u8);
        io.set_four_state(data, 1u8.into(), BigUint::from(1u8) << 69usize);
    })
    .unwrap();
    sim.run_until(2).unwrap();
    let save = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.modify(|io| io.set_four_state(data, (BigUint::from(1u8) << 69usize) + 1u8, 0u8.into()))
            .unwrap();
        sim.run_until(3).unwrap();
        for (i, count) in [(0, 1u8), (1, 0), (63, 0), (64, 0), (69, 2)] {
            assert_eq!(sim.get(sim.signal(&format!("count{i}"))), count.into());
        }
        sim.restore(&save).unwrap();
    }
    // The next mutation bypasses the host setter. Exposure invalidates
    // the index even if another host write has already been recorded.
    let data_offset = sim.signal_layout(data).offset;
    let (base, len) = sim.memory_as_mut_ptr();
    assert!(!sim.simulator.backend.take_wait_changes(&mut pending, n));
    assert!(data_offset < len);
    // SAFETY: single in-bounds write between calls on the live simulator.
    unsafe {
        *base.add(data_offset) = 3;
    }
    sim.note_raw_writes();
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("count1")), 1u8.into());
}

#[test]
fn direct_level_wait_preserves_the_initial_delay_and_rearms_after_restore() {
    use crate::backend::SimBackend;
    let sv = r#"
        `timescale 1ns/1ns
        module Top(input logic a, b, input logic [7:0] data,
                   output logic [7:0] q, output logic second, queued);
            bit [7:0] marker;
            always @(a or b)
                if (a) q = data;
                else q = marker;
            always @(a) begin #0; second = a; end
            always @(b) queued <= b;
            initial marker = 8'h5a;
        endmodule
    "#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(sv, std::path::Path::new("level_wait.sv"))],
        "Top",
    )
    .four_state(false)
    .build_interpreter()
    .unwrap();
    let backend = &sim.simulator.backend;
    assert!(!backend.process_rearms_first_wait(0));
    assert!(backend.process_rearms_after_initial_delay(0));
    for i in 1..=3 {
        assert!(!backend.process_rearms_after_initial_delay(i));
    }
    let (a, b, data, q) = (
        sim.signal("a"),
        sim.signal("b"),
        sim.signal("data"),
        sim.signal("q"),
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(q), 0x5au8.into());
    let saved = sim.checkpoint().unwrap();
    for x in [0x31u8, 0x62] {
        sim.modify(|io| {
            io.set(data, x);
            io.set(a, 1u8);
        })
        .unwrap();
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(q), x.into());
        sim.modify(|io| io.set(data, !x)).unwrap();
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(q), x.into());
        sim.modify(|io| io.set(b, 1u8)).unwrap();
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(q), (!x).into());
        assert_eq!(sim.get(sim.signal("second")), 1u8.into());
        assert_eq!(sim.get(sim.signal("queued")), 1u8.into());
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_wait_rearms_only_static_single_wait_loops() {
    use crate::backend::SimBackend;
    let sv = r#"
        `timescale 1ns/1ns
        module Top(input bit clk, gate, data, extra, output bit q);
            always @(posedge clk or negedge gate or posedge extra)
                if (!gate) q = 0;
                else if (data) q = ~q;
            bit a, b;
            always begin @(posedge clk); @(negedge clk); a = ~a; end
            always begin @(posedge clk); #1; b = ~b; end
        endmodule
    "#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(sv, std::path::Path::new("rearm.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    let backend = &sim.simulator.backend;
    assert!(backend.process_rearms_first_wait(0));
    assert!(!backend.process_rearms_first_wait(1));
    assert!(!backend.process_rearms_first_wait(2));
    assert!(!backend.process_rearms_first_wait(3));
    let clk = sim.signal("clk");
    let gate = sim.signal("gate");
    let data = sim.signal("data");
    let q = sim.signal("q");
    sim.modify(|io| {
        io.set(clk, 0u8);
        io.set(gate, 1u8);
        io.set(data, 0u8);
    })
    .unwrap();
    sim.run_until(1).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        for (step, (clock, enable, d, expected)) in [
            (1u8, 1u8, 0u8, 0u8),
            (0, 1, 1, 0),
            (1, 1, 1, 1),
            (1, 0, 1, 0),
            (0, 1, 1, 0),
            (1, 1, 1, 1),
            (0, 1, 1, 1),
            (1, 1, 1, 0),
        ]
        .into_iter()
        .enumerate()
        {
            sim.modify(|io| {
                io.set(clk, clock);
                io.set(gate, enable);
                io.set(data, d);
            })
            .unwrap();
            sim.run_until((step + 2) as u64).unwrap();
            assert_eq!(sim.get(q), expected.into(), "step {step}");
        }
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_wait_scan_handles_mixed_widths_and_host_edges_after_rearm() {
    for high_bit in [69, 1030] {
        check_wait_width(high_bit);
    }
}

// Include an input larger than the raw wait scan indexes. Its waiter
// also has a host-driven term after it in the sensitivity list.
fn check_wait_width(high_bit: usize) {
    let mut source = format!(
        "`timescale 1ns/1ns\nmodule Top(input logic clk, input logic [2:0] x, input logic [{high_bit}:0] bus);"
    );
    for i in 0..66 {
        source.push_str(&format!(
            "bit [7:0] count{i}; initial forever begin @(posedge clk or bus or x); count{i}++; end "
        ));
    }
    source
        .push_str("bit [7:0] falls; initial forever begin @(negedge clk); falls++; end endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("host_edges.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let clk = sim.signal("clk");
    let x = sim.signal("x");
    let bus = sim.signal("bus");
    sim.modify(|io| {
        io.set(clk, 0u8);
        io.set(x, 0u8);
        io.set(bus, 0u8);
    })
    .unwrap();
    sim.run_until(1).unwrap();
    for time in [2, 3, 4] {
        sim.modify(|io| io.set(x, time as u8)).unwrap();
        sim.run_until(time).unwrap();
    }
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        for (time, (gate, masks, high, count)) in [
            (1u8, 0u8, 0u8, 4u8),
            (0, 0, 0, 4), // Falling only: advance the baseline without waking.
            (1, 0, 0, 5),
            (1, 2, 0, 6), // Mask only, on the narrow input.
            (1, 2, 1, 7), // Mask only, beyond the first word.
            (1, 2, 1, 7),
            (1, 0, 0, 8), // Two terms wake the same waiter once.
        ]
        .into_iter()
        .enumerate()
        {
            sim.modify(|io| {
                io.set(clk, gate);
                io.set_four_state(x, 4u8.into(), masks.into());
                io.set_four_state(bus, 0u8.into(), num_bigint::BigUint::from(high) << high_bit);
            })
            .unwrap();
            sim.run_until(time as u64 + 5).unwrap();
            for i in [0, 31, 63, 64, 65] {
                assert_eq!(
                    sim.get(sim.signal(&format!("count{i}"))),
                    count.into(),
                    "step {time} process {i}"
                );
            }
        }
        for (step, (data, mask, rises, falls)) in [
            (0u8, 0u8, 8u8, 2u8),
            (0, 0, 8, 2), // No new changes since the last observation.
            (0, 1, 9, 2),
            (1, 1, 9, 2), // Z and X are both unknown.
            (0, 0, 9, 3),
            (1, 0, 10, 3),
            (1, 1, 10, 4),
            (1, 0, 11, 4),
        ]
        .into_iter()
        .enumerate()
        {
            sim.modify(|io| io.set_four_state(clk, data.into(), mask.into()))
                .unwrap();
            sim.run_until(step as u64 + 12).unwrap();
            assert_eq!(sim.get(sim.signal("count65")), rises.into());
            assert_eq!(sim.get(sim.signal("falls")), falls.into());
        }
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_counted_domains_detect_pulses_after_quiet_scans_and_restore() {
    let mut source = String::from("`timescale 1ns/1ns\nmodule Top;");
    // Each pulse ends at its old level. Its counter is the only record
    // of the edge when the domain samples, even after idle rounds.
    for i in 0..64 {
        let period = 2 + i % 5;
        source.push_str(&format!(
            "bit clk{i}; bit [7:0] q{i};
             initial forever begin #{period}; clk{i} = 1; clk{i} = 0; end
             always_ff @(posedge clk{i}) q{i} <= q{i} + 8'd1; "
        ));
    }
    source.push_str("endmodule");
    for four_state in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("counters.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build_interpreter()
        .unwrap();
        sim.run_until(5).unwrap();
        let saved = sim.checkpoint().unwrap();
        for _ in 0..2 {
            sim.run_until(19).unwrap();
            for i in 0..64 {
                let expected: u8 = 19 / (2 + i % 5);
                assert_eq!(sim.get(sim.signal(&format!("q{i}"))), expected.into());
            }
            sim.restore(&saved).unwrap();
        }
    }
}

#[test]
fn direct_wait_scan_rearms_shared_edges_after_checkpoint_restore() {
    for count in [8, 70] {
        let mut source =
            String::from("`timescale 1ns/1ns\nmodule Top; bit clk; always #2 clk = ~clk;");
        for i in 0..count {
            source.push_str(&format!(
                "bit [7:0] count{i}; initial forever begin @(posedge clk); count{i}++; end "
            ));
        }
        source.push_str("endmodule");
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("scan.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        sim.run_until(5).unwrap();
        let saved = sim.checkpoint().unwrap();
        for _ in 0..2 {
            sim.run_until(19).unwrap();
            for i in 0..count {
                assert_eq!(sim.get(sim.signal(&format!("count{i}"))), 5u8.into());
            }
            sim.restore(&saved).unwrap();
        }
    }
}

#[test]
fn direct_observed_word_tracks_partial_changes_and_gated_pulses_after_restore() {
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(
            r#"`timescale 1ns/1ns
            module Top;
                logic [63:0] bus = '0;
                bit enabled;
                int changes, edges, gated;
                initial forever begin @(bus); changes++; end
                initial forever begin @(posedge bus); edges++; end
                initial forever begin @(posedge bus iff enabled); gated++; end
                initial begin
                    #2 bus[63] = 1'bx;
                    #1 bus[63] = 1'bz;
                    #1 enabled = 1; bus[0] = 1; bus[0] = 0; enabled = 0;
                    #1 bus = 64'h8000_0000_0000_0001;
                    #1 bus[63] = 1;
                end
            endmodule"#,
            std::path::Path::new("observed_word.sv"),
        )],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    sim.run_until(1).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        for (time, changes, edges, gated) in [
            (2, 1u32, 0u32, 0u32),
            (3, 2, 0, 0),
            (4, 3, 1, 1),
            (5, 4, 2, 1),
            (6, 4, 2, 1),
        ] {
            sim.run_until(time).unwrap();
            for (name, expected) in [("changes", changes), ("edges", edges), ("gated", gated)] {
                assert_eq!(
                    sim.get(sim.signal(name)),
                    expected.into(),
                    "time {time} {name}"
                );
            }
            if time == 4 {
                // The zero-duration pulse must not disturb the upper Z bit.
                assert_eq!(sim.get_four_state(sim.signal("bus")).1, (1u64 << 63).into());
            }
        }
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_narrow_samples_clip_both_planes_before_publication() {
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(
            r#"module Top(input bit clk, input logic [7:0] d, input logic signed [5:0] pos,
                         output logic [7:0] q, part, output bit [7:0] two);
                always_ff @(posedge clk) begin
                    q <= d;
                    part[pos +: 8] <= d;
                    two <= d;
                end
            endmodule"#,
            std::path::Path::new("narrow_samples.sv"),
        )],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let clk = sim.simulator.event("clk");
    let (d, pos, q, part, two) = (
        sim.signal("d"),
        sim.signal("pos"),
        sim.signal("q"),
        sim.signal("part"),
        sim.signal("two"),
    );
    sim.simulator
        .set_four_state(d, 0xb6u8.into(), 0x3cu8.into());
    sim.simulator.set(pos, 62u8); // -2 in six bits
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    // Only the low six bits of part are sampled. Preserve the high bits
    // written after sampling and ignore later changes of both operands.
    sim.simulator.set(pos, 0u8);
    sim.simulator.set(d, 0u8);
    sim.simulator.set(part, 0xc0u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0xb6u8.into(), 0x3cu8.into()));
    assert_eq!(sim.get_four_state(part), (0xedu8.into(), 0x0fu8.into()));
    assert_eq!(sim.get_four_state(two), (0x82u8.into(), 0u8.into()));
}

#[test]
fn direct_index_words_clip_negative_and_merge_unknown_coordinates() {
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(
            r#"module Top(input logic [7:0] data, input logic signed [5:0] pos,
                         input logic sel, output logic [3:0] part);
            assign part = data[(sel ? pos : 6'sd2) +: 4];
        endmodule"#,
            std::path::Path::new("coordinates.sv"),
        )],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let (data, pos, sel, part) = (
        sim.signal("data"),
        sim.signal("pos"),
        sim.signal("sel"),
        sim.signal("part"),
    );
    sim.simulator
        .set_four_state(data, 0xa5u8.into(), 0u8.into());
    for (index, unknown, expected, mask) in [
        (2u8, 1u8, 9u8, 0u8),
        (3, 1, 15, 15),
        (62, 0, 7, 3),
        (6, 0, 14, 12),
        (32, 0, 15, 15),
    ] {
        sim.simulator.set_four_state(pos, index.into(), 0u8.into());
        sim.simulator
            .set_four_state(sel, 1u8.into(), unknown.into());
        sim.simulator.eval_comb().unwrap();
        assert_eq!(
            sim.get_four_state(part),
            (expected.into(), mask.into()),
            "index {index}"
        );
    }
}

#[cfg(all(
    hotspot_jit,
    target_os = "linux",
    target_arch = "x86_64",
    not(feature = "arm64-codegen")
))]
#[test]
fn direct_scheduler_optimizes_large_first_image_without_resetting_time() {
    let mut src =
        String::from("`timescale 1ns/1ns\nmodule Top(input logic [7:0] data,output bit [7:0] q");
    for i in 0..384 {
        src.push_str(&format!(", output logic [7:0] y{i}"));
    }
    src.push_str("); bit clk; always #1 clk=~clk; always_ff @(posedge clk) q<=q+8'd1;");
    for i in 0..384 {
        src.push_str(&format!(
            "assign y{i}=((data ^ q) + 9'd{i}) * (q | 9'd{i}) ^ (data - 9'd{i});"
        ));
    }
    src.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("stages.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut end = 0;
    while sim.scheduler_stats().compiled_slots == 0 {
        end += 11;
        sim.run_until(end).unwrap();
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    assert_eq!(sim.simulator.backend.compiled_scheduler_budget(), 4096);
    // Both images compute the same values. Comparing outputs alone
    // cannot tell whether the ordinal cache still calls the first one.
    let first = sim
        .simulator
        .backend
        .interp_for_test()
        .scheduler_image_for_test();
    assert!(first.upgrade().is_some());
    // Both prepared calls with a slot observer and ordinary calls must
    // contribute to the 128 Ki-slot threshold. Neither part alone suffices.
    struct Observe;
    impl crate::SlotObserver<TieredBackend> for Observe {
        fn before_domains(&mut self, _: &mut crate::SlotIo<'_, TieredBackend>, _: u64) {}
        fn end_of_slot(&mut self, _: &mut crate::SlotIo<'_, TieredBackend>, _: u64) {}
    }
    sim.observe_slots(Box::new(Observe), &[]);
    let start = sim.scheduler_stats().compiled_slots;
    end += 4096;
    sim.run_until(end).unwrap();
    assert_eq!(sim.scheduler_stats().compiled_slots - start, 4096);
    sim.stop_observing_slots().unwrap();
    end += 132_000 - 4096;
    sim.run_until(end).unwrap();
    // A new reference run needs only the residual period of the 8-bit
    // free-running counter. Keep its clock in phase as well.
    let mut reference_end = end % 512;
    let mut reference = make().build_interpreter().unwrap();
    reference.run_until(reference_end).unwrap();
    let before = sim.scheduler_stats();
    sim.simulator
        .backend
        .interp_for_test()
        .wait_for_scheduler_stages_for_test(2);
    for mask in [0u8, 0x80, 0] {
        let input = sim.signal("data");
        sim.modify(|io| io.set_four_state(input, 23u8.into(), mask.into()))
            .unwrap();
        reference
            .simulator
            .set_four_state(reference.signal("data"), 23u8.into(), mask.into());
        end += 9;
        sim.run_until(end).unwrap();
        reference_end += 9;
        reference.run_until(reference_end).unwrap();
        for name in ["q", "y0", "y127", "y255"] {
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                reference.get_four_state(reference.signal(name))
            );
        }
    }
    assert!(
        first.upgrade().is_none(),
        "the first scheduler is still retained after replacement"
    );
    assert!(sim.scheduler_stats().compiled_slots > before.compiled_slots);
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[cfg(hotspot_jit)]
#[test]
fn direct_scheduler_rechecks_long_waits_on_publication_and_reentry() {
    let mut source = String::from(
        "`timescale 1ns/1ns
        module Top(input logic ext, output bit [31:0] wakes);
        bit clk, pending;
        bit [7:0] q;
        always #2 clk <= ~clk;
        always_ff @(posedge clk) q <= q + 1;
        always #17 pending <= #1 ~pending;
        ",
    );
    for i in 0..72 {
        source.push_str(&format!("wire w{i} = q == 8'd{i};\n"));
    }
    source.push_str("initial forever begin @(ext or pending");
    for i in 0..72 {
        source.push_str(&format!(" or w{i}"));
    }
    source.push_str("); wakes++; end endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("long_wait.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut time = 0;
    while sim.scheduler_stats().compiled_slots < 100 {
        time += 971;
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        assert_eq!(
            sim.get(sim.signal("wakes")),
            reference.get(reference.signal("wakes"))
        );
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    // The clock, delayed NBA and long wait must all run in the same
    // scheduler. A compiled waiter alone cannot advance time.
    assert_eq!(
        sim.scheduler_stats().kernels,
        vec![crate::KernelSchedule::Compiled; 3]
    );
    let saved = sim.checkpoint().unwrap();
    let saved_reference = reference.checkpoint().unwrap();
    let before = sim.get(sim.signal("wakes"));
    for _ in 0..2 {
        for (i, mask) in [0u8, 1, 0].into_iter().enumerate() {
            sim.simulator
                .set_four_state(sim.signal("ext"), 1u8.into(), mask.into());
            reference
                .simulator
                .set_four_state(reference.signal("ext"), 1u8.into(), mask.into());
            let end = time + (i as u64 + 1) * 1111;
            sim.run_until(end).unwrap();
            reference.run_until(end).unwrap();
            let wakes = sim.get(sim.signal("wakes"));
            assert!(wakes > before);
            assert_eq!(wakes, reference.get(reference.signal("wakes")));
        }
        sim.restore(&saved).unwrap();
        reference.restore(&saved_reference).unwrap();
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
}

#[cfg(hotspot_jit)]
#[test]
fn direct_sparse_drivers_compile_without_running_cold_fanout() {
    let mut src = String::from(
        "module Top(input logic [7:0] data, input logic cold,
         input logic choose, input logic [7:0] other,
         output logic [7:0] result, output logic [7:0] selected);
         wire [7:0] mid = data ^ 8'h5a;
         assign result = mid & 8'hf3;
         assign selected = choose ? data : other;",
    );
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("sparse.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let data = sim.signal("data");
    let result = sim.signal("result");
    let choose = sim.signal("choose");
    let other = sim.signal("other");
    let selected = sim.signal("selected");
    // The two branches agree on Z. An ambiguous integral conditional
    // yields X on that bit, both before and after scalar compilation.
    for port in [other, data] {
        sim.simulator
            .set_four_state(port, 0u8.into(), 0xffu8.into());
    }
    sim.simulator.set_four_state(choose, 1u8.into(), 1u8.into());
    sim.simulator.eval_comb().unwrap();
    assert_eq!(sim.get_four_state(selected), (0xffu8.into(), 0xffu8.into()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        for value in 0..=255u8 {
            sim.simulator.set(data, value);
            sim.simulator.eval_comb().unwrap();
            assert_eq!(sim.simulator.get_as::<u8>(result), (value ^ 0x5a) & 0xf3);
        }
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_entries >= 3 {
            assert_eq!(stats.compiled_entries, 3, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    // Installing the direct plan is asynchronous. Check the published
    // tier once all three assignments have been selected, independent of how
    // many settle passes elapsed before installation.
    #[cfg(target_arch = "x86_64")]
    {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected a sparse interpreter");
        };
        assert_eq!(interp.scalar_driver_count(), 3);
    }
    sim.simulator
        .set_four_state(data, 0u8.into(), 0xffu8.into());
    for (value, mask, want) in [(1u8, 1u8, 0xffu8), (0, 1, 0xff), (0, 0, 0), (1, 0, 0)] {
        sim.simulator
            .set_four_state(choose, value.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(selected), (want.into(), 0xffu8.into()));
    }
    let mut reference = make().build_interpreter().unwrap();
    let before = sim.hotspot_stats().unwrap().compiled_calls;
    for mask in [0x00u8, 0x81, 0xff, 0x00] {
        sim.simulator
            .set_four_state(data, 0x35u8.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        reference
            .simulator
            .set_four_state(reference.signal("data"), 0x35u8.into(), mask.into());
        reference.simulator.eval_comb().unwrap();
        assert_eq!(
            sim.get_four_state(result),
            reference.get_four_state(reference.signal("result"))
        );
    }
    assert_eq!(sim.hotspot_stats().unwrap().compiled_calls - before, 12);
    sim.simulator.eval_comb().unwrap();
    assert_eq!(sim.hotspot_stats().unwrap().compiled_calls - before, 12);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
#[test]
fn direct_two_state_driver_pages_only_touch_the_payload() {
    let mut src = String::from(
        "module Top(input logic [7:0] d, input logic cold, output logic [7:0] tap, output logic mixed",
    );
    for i in 0..144 {
        src.push_str(&format!(",output logic [7:0] y{i}"));
    }
    src.push_str("); assign tap=y77; assign mixed=~d[d[3:0]];");
    for i in 0..144 {
        let input = if i < 80 { "d" } else { "tap" };
        src.push_str(&format!("assign y{i} = ({input} ^ 8'd{i}) + 8'd7;"));
    }
    for i in 0..4096 {
        src.push_str(&format!("wire w{i}=cold;"));
    }
    src.push_str("endmodule");
    let create = || {
        crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("planes.sv"))],
            "Top",
        )
        .four_state(false)
    };
    let mut sim = create().build_tiered().unwrap();
    let mut reference = create().build_interpreter().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut value = 0u8;
    loop {
        value = value.wrapping_add(37);
        sim.simulator.set(sim.signal("d"), value);
        sim.simulator.eval_comb().unwrap();
        let tap = (value ^ 77).wrapping_add(7);
        assert_eq!(sim.simulator.get_as::<u8>(sim.signal("tap")), tap);
        assert_eq!(
            sim.simulator.get_as::<u8>(sim.signal("y143")),
            (tap ^ 143).wrapping_add(7)
        );
        if let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase
            && let (passes, expressions) = interp.scheduled_passes()
            && passes > 8
            && expressions >= 145
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let saved = sim.checkpoint().unwrap();
    for value in [0u8, 255, 1, 7, 8, 0xaa, 0x55] {
        if value == 7 {
            sim.restore(&saved).unwrap();
        }
        sim.simulator.set(sim.signal("d"), value);
        sim.simulator.eval_comb().unwrap();
        reference.simulator.set(reference.signal("d"), value);
        reference.simulator.eval_comb().unwrap();
        for i in 0..144 {
            let name = format!("y{i}");
            let input = if i < 80 {
                value
            } else {
                (value ^ 77).wrapping_add(7)
            };
            assert_eq!(
                sim.simulator.get_as::<u8>(sim.signal(&name)),
                (input ^ i).wrapping_add(7),
                "{name} d={value}"
            );
        }
        assert_eq!(
            sim.get_four_state(sim.signal("mixed")),
            reference.get_four_state(reference.signal("mixed"))
        );
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
#[test]
fn direct_sparse_scheduler_preserves_intervening_drivers_and_restores() {
    let mut src = String::from(
        "module Top(input logic [7:0] data,input bit cold,output logic [7:0] quotient, output logic [7:0] probe",
    );
    for i in 0..140 {
        src.push_str(&format!(", output logic [7:0] y{i}"));
    }
    src.push_str(");assign probe=y69;");
    for i in 0..140 {
        if i == 70 {
            // The pass can scan past an idle cycle. A change to just
            // one member of the next cycle must settle the whole group
            // before the non-scalar division or its consumers execute.
            src.push_str(
                "wire [7:0] c1, c2, a, b;
                 assign c1 = cold ? c2 : 8'd5;
                 assign c2 = c1;
                 assign a = cold ? b : y69;
                 assign b = a;
                 assign quotient = b / c2;",
            );
        }
        let input = if i < 70 { "data" } else { "quotient" };
        src.push_str(&format!("assign y{i} = ({input} ^ 8'd{i}) + 8'd7;"));
    }
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = cold;"));
    }
    for i in 0..64 {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("scheduled.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let data = sim.signal("data");
    let output = sim.signal("y139");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut value = 0u8;
    loop {
        value = value.wrapping_add(19);
        sim.simulator.set(data, value);
        sim.simulator.eval_comb().unwrap();
        let quotient = (value ^ 69).wrapping_add(7) / 5;
        assert_eq!(
            sim.simulator.get_as::<u8>(output),
            (quotient ^ 139).wrapping_add(7)
        );
        if let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase
            && let (passes, expressions) = interp.scheduled_passes()
            && passes > 8
            && expressions >= 140
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let saved = sim.checkpoint().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    for (value, mask) in [(0x35u8, 0x10u8), (0xc2, 0), (0, 0xff), (0x87, 0)] {
        sim.simulator
            .set_four_state(data, value.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        reference
            .simulator
            .set_four_state(reference.signal("data"), value.into(), mask.into());
        reference.simulator.eval_comb().unwrap();
        for name in [
            "y0", "y63", "y69", "probe", "quotient", "y70", "y127", "y139",
        ] {
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                reference.get_four_state(reference.signal(name)),
                "{name}"
            );
        }
    }
    sim.restore(&saved).unwrap();
    sim.simulator.set(data, 77u8);
    sim.simulator.eval_comb().unwrap();
    assert_eq!(
        sim.simulator.get_as::<u8>(output),
        (((77u8 ^ 69).wrapping_add(7) / 5) ^ 139).wrapping_add(7)
    );
}

#[cfg(hotspot_jit)]
#[test]
fn direct_sparse_edges_plan_split_and_combined_entries_independently() {
    let mut src = String::from(
        "module Top(input bit clk, input bit cold, input logic [7:0] d, output logic [7:0] q);
        always_ff @(posedge clk) q <= d + 8'd1;",
    );
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    for split_first in [true, false] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("sparse_edges.sv"))],
            "Top",
        )
        .four_state(true)
        .build_tiered()
        .unwrap();
        let clk = sim.simulator.event("clk");
        let d = sim.signal("d");
        let q = sim.signal("q");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut entries = 0;
        for split in [split_first, !split_first] {
            entries += if split { 2 } else { 1 };
            loop {
                sim.simulator.set(d, 0x2au8);
                if split {
                    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
                    sim.simulator.set(d, 0xaau8);
                    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
                    sim.simulator.set(d, 0xffu8);
                    sim.simulator.backend.apply_ff_at(clk).unwrap();
                    assert_eq!(sim.simulator.get_as::<u8>(q), 0x2b);
                    sim.simulator.backend.apply_ff_at(clk).unwrap();
                    assert_eq!(sim.simulator.get_as::<u8>(q), 0xab);
                } else {
                    sim.simulator.backend.eval_apply_ff_at(clk).unwrap();
                    assert_eq!(sim.simulator.get_as::<u8>(q), 0x2b);
                }
                let stats = sim.hotspot_stats().unwrap();
                if stats.compiled_entries == entries {
                    let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
                        panic!("expected sparse scheduling")
                    };
                    // An unpublished combined entry must not request a split
                    // plan while waiting for its own compilation to finish.
                    assert_eq!(
                        interp.requested_edge_plans(),
                        if split == split_first { 1 } else { 2 }
                    );
                    let before = stats.compiled_calls;
                    for byte in [0x2du8, 0x3e, 0x4f] {
                        sim.simulator.set(d, byte);
                        if split {
                            sim.simulator.backend.eval_only_ff_at(clk).unwrap();
                            sim.simulator.backend.apply_ff_at(clk).unwrap();
                        } else {
                            sim.simulator.backend.eval_apply_ff_at(clk).unwrap();
                        }
                        assert_eq!(sim.simulator.get_as::<u8>(q), byte + 1);
                    }
                    assert_eq!(
                        sim.hotspot_stats().unwrap().compiled_calls - before,
                        if split { 6 } else { 3 }
                    );
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "{stats:?}");
            }
        }
        assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_process_runs_the_body_only_on_wakeup() {
    let mut source = String::from(
        "
        `timescale 1ns/1ns
        module Top(input logic cold, input logic [1:0] sel, input logic [7:0] data,
                   output logic [7:0] result, output logic [11:0] part);
          bit clk;
          logic [7:0] tmp;
          always #1 clk = ~clk;
          always @(posedge clk) begin
              if (sel) tmp = data;
              else tmp = ~data;
              result = tmp ^ 8'h5a;
              part[11:10] = sel;
              part[9:2] = part[11:4];
              part[1:0] = tmp[1:0];
          end
    ",
    );
    for i in 0..4096 {
        source.push_str(&format!("wire cold{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    source.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("event_body.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let result = sim.signal("result");
    let expected = reference.signal("result");
    let part = sim.signal("part");
    let expected_part = reference.signal("part");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 0;
    loop {
        for (data, mask) in [(0u8, 0u8), (1, 1), (2, 1), (0, 3), (3, 0)] {
            let v = (time as u8).wrapping_mul(7);
            sim.simulator.set(sim.signal("data"), v);
            reference.simulator.set(reference.signal("data"), v);
            sim.simulator
                .set_four_state(sim.signal("sel"), data.into(), mask.into());
            reference
                .simulator
                .set_four_state(reference.signal("sel"), data.into(), mask.into());
            time += 2;
            sim.run_until(time).unwrap();
            reference.run_until(time).unwrap();
            assert_eq!(
                sim.get_four_state(part),
                reference.get_four_state(expected_part)
            );
            assert_eq!(
                sim.get_four_state(result),
                reference.get_four_state(expected)
            );
        }
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        if interp.scalar_processes() > 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let checkpoint = sim.checkpoint().unwrap();
    let before = sim.hotspot_stats().unwrap().compiled_calls;
    for _ in 0..2 {
        sim.restore(&checkpoint).unwrap();
        sim.simulator.set(sim.signal("data"), 0xa7u8);
        sim.run_until(time + 20).unwrap();
        assert_eq!(sim.simulator.get_as::<u8>(result), 0xfd);
    }
    assert!(sim.hotspot_stats().unwrap().compiled_calls >= before + 20);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
#[test]
fn direct_dense_driver_page_respects_feedback_boundaries() {
    let mut src = String::from(
        "`timescale 1ns/1ns
         module Top(input bit clk, input logic [7:0] d, output logic [7:0] y);
         bit cold; always #10 cold = ~cold;
         logic [7:0] q0; always_ff @(posedge clk) q0 <= d;",
    );
    for i in 1..72 {
        src.push_str(&format!(
            "logic [7:0] q{i}; always_ff @(posedge clk) q{i} <= q{};",
            i - 1
        ));
    }
    for i in 0..96 {
        let input = if i < 48 { "d" } else { "quotient" };
        if i == 48 {
            src.push_str(
                "wire [7:0] a, b;
                          assign a = cold ? b : w47;
                          assign b = cold ? d : a;
                          wire [7:0] quotient = b / 8'd5;",
            );
        }
        src.push_str(&format!("wire [7:0] w{i} = {input} ^ 8'd{i};"));
    }
    src.push_str("assign y = w95; endmodule");
    for cancel in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("dense_drivers.sv"))],
            "Top",
        )
        .four_state(true)
        .build_tiered()
        .unwrap();
        let d = sim.signal("d");
        let y = sim.signal("y");
        sim.simulator.backend.start_deferred_hotspots();
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected a direct scheduler")
        };
        interp.wait_for_warmup();
        if cancel {
            assert!(sim.simulator.cancel_background_compilation());
        }
        for value in [0xaau8, 0x4f, 0x08] {
            sim.simulator.set(d, value);
            sim.simulator.eval_comb().unwrap();
            assert_eq!(sim.simulator.get_as::<u8>(y), ((value ^ 47) / 5) ^ 95);
        }
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected a direct scheduler")
        };
        let (passes, expressions) = interp.scheduled_passes();
        if cancel {
            assert_eq!((passes, expressions), (0, 0));
        } else {
            assert!(
                passes > 0 && expressions == 96,
                "{passes} passes, {expressions} expressions"
            );
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
#[test]
fn direct_dense_warmup_installs_whole_transitions_only_at_an_idle_edge() {
    let mut src =
        String::from("module Top(input bit clk, input logic [7:0] d, output logic [7:0] q0, q1);");
    for i in 2..72 {
        src.push_str(&format!("logic [7:0] q{i};"));
    }
    src.push_str("always_ff @(posedge clk) begin q0 <= d;");
    for i in 1..72 {
        src.push_str(&format!("q{i} <= q{};", i - 1));
    }
    src.push_str("end endmodule");
    for cancel in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("dense_warmup.sv"))],
            "Top",
        )
        .four_state(true)
        .build_tiered()
        .unwrap();
        let clk = sim.simulator.event("clk");
        let d = sim.signal("d");
        let q0 = sim.signal("q0");
        let q1 = sim.signal("q1");
        sim.simulator.backend.start_deferred_hotspots();
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected direct execution")
        };
        interp.wait_for_warmup();
        if cancel {
            assert!(sim.simulator.cancel_background_compilation());
        }
        let before = sim.hotspot_stats().unwrap();
        sim.simulator.set(q0, 0x34u8);
        sim.simulator
            .set_four_state(d, 0x83u8.into(), 0x18u8.into());
        sim.simulator.backend.eval_apply_ff_at(clk).unwrap();
        assert_eq!(sim.get_four_state(q0), (0x83u8.into(), 0x18u8.into()));
        assert_eq!(sim.simulator.get_as::<u8>(q1), 0x34);
        let after = sim.hotspot_stats().unwrap();
        assert_eq!(
            after.compiled_calls - before.compiled_calls,
            if cancel { 0 } else { 2 }
        );
        // With an outstanding sample, a combined request must publish
        // the older value and leave the new sample in the queue.
        sim.simulator.set(d, 0xacu8);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(d, 0xefu8);
        sim.simulator.backend.eval_apply_ff_at(clk).unwrap();
        assert_eq!(sim.simulator.get_as::<u8>(q0), 0xac);
        assert_eq!(sim.get_four_state(q1), (0x83u8.into(), 0x18u8.into()));
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.simulator.get_as::<u8>(q0), 0xef);
        assert_eq!(sim.get_four_state(q1), (0x83u8.into(), 0x18u8.into()));
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
#[test]
fn direct_sparse_warmup_respects_promotion_policy() {
    check_sparse_warmup(64);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
#[test]
fn direct_sparse_warmup_depends_on_fanout_even_with_few_processes() {
    check_sparse_warmup(0);
    check_sparse_warmup(1);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
fn check_sparse_warmup(processes: usize) {
    use crate::TierPromotion::{Always, Never};
    let mut src = String::from(
        "module Top(input bit clk, input bit cold, input logic d, output logic q);
        always_ff @(posedge clk) q <= d;",
    );
    for i in 0..4096 {
        src.push_str(&format!("wire w{i}=~cold;"));
    }
    for i in 0..processes {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    src.push_str("endmodule");
    for (policy, four_state, deferred, started) in [
        (Always, true, false, true),
        (Always, false, true, false),
        (Never, true, false, false),
    ] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("sparse_warmup.sv"))],
            "Top",
        )
        .four_state(four_state)
        .tier_promotion(policy)
        .build_tiered()
        .unwrap();
        let backend = &sim.simulator.backend;
        assert!(backend.is_direct(), "{policy:?} four_state={four_state}");
        assert_eq!(backend.deferred_hotspots.is_some(), deferred, "{policy:?}");
        assert_eq!(
            backend.hotspot_stats().is_some(),
            started || deferred,
            "{policy:?}"
        );
        assert_eq!(
            sim.simulator.cancel_background_compilation(),
            started || deferred
        );
        assert!(!sim.simulator.cancel_background_compilation());
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_scalar_edges_keep_the_guard_and_merge_at_publication() {
    let mut src = String::from(
        "module Top(input bit clk, input bit cold, input logic sel, input logic [7:0] d,
                    output logic [7:0] q);
         always_ff @(posedge clk) begin
             if (sel) q[3:0] <= d[7:4];
             else q[7:4] <= d[3:0];
         end ",
    );
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src.as_str(), std::path::Path::new("sparse_edge_pair.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let clk = sim.simulator.event("clk");
    let d = sim.signal("d");
    let q = sim.signal("q");
    let sel = sim.signal("sel");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        sim.simulator.set(sel, 1u8);
        sim.simulator
            .set_four_state(d, 0xb7u8.into(), 0x30u8.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set_four_state(sel, 1u8.into(), 1u8.into());
        sim.simulator.set_four_state(d, 9u8.into(), 6u8.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(sel, 1u8);
        sim.simulator.set(d, 0xffu8);
        sim.simulator.set(q, 0x41u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get_four_state(q), (0x4bu8.into(), 3u8.into()));
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get_four_state(q), (0x9bu8.into(), 0x63u8.into()));
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        if interp.scalar_edges() > 0 && sim.hotspot_stats().unwrap().compiled_calls >= 8 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
}

#[test]
fn direct_clock_tracks_active_and_deferred_writes_at_separate_boundaries() {
    let mut src = String::from(
        "module Top(input bit clk, input bit enable, input bit [7:0] d, input bit cold,
                output bit [7:0] a, output bit [7:0] q,
                output wire [7:0] active_copy, output wire [7:0] nba_copy);
        always @(posedge clk) if (enable) begin
            a = d;
            q <= a ^ 8'h55;
        end
        assign active_copy = a;
        assign nba_copy = q; ",
    );
    for i in 0..192 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    src.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src.as_str(), std::path::Path::new("clock_writes.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let clock = sim.simulator.event("clk");
    let (data, enable) = (sim.signal("d"), sim.signal("enable"));
    let (a, q) = (sim.signal("active_copy"), sim.signal("nba_copy"));
    sim.simulator.set(enable, 1u8);
    sim.simulator.eval_comb().unwrap();
    let mut previous = 0u8;
    for value in [1u8, 2, 17, 0, 255] {
        sim.simulator.set(data, value);
        sim.simulator.backend.eval_only_ff_at(clock).unwrap();
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get(a), value.into());
        assert_eq!(sim.get(q), previous.into());
        sim.simulator.set(data, !value);
        sim.simulator.backend.apply_ff_at(clock).unwrap();
        sim.simulator.eval_comb().unwrap();
        previous = value ^ 0x55;
        assert_eq!(sim.get(q), previous.into());
    }
    sim.simulator.set(data, 0xbau8);
    sim.simulator.backend.eval_apply_ff_at(clock).unwrap();
    sim.simulator.eval_comb().unwrap();
    assert_eq!(sim.get(a), 0xbau8.into());
    assert_eq!(sim.get(q), 0xefu8.into());
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_clock_reuses_samples_and_rechecks_overridden_outputs() {
    // More than 64 independent groups exercise both mask words. The last
    // assignment samples a different input so the first word can stay idle.
    let mut src = String::from(
        "module Top(input bit clk, input bit cold,
        input logic [7:0] d, input logic [7:0] other",
    );
    for i in 0..131 {
        src.push_str(&format!(", output logic [7:0] q{i}"));
    }
    src.push_str("); always_ff @(posedge clk) begin ");
    for i in 0..130 {
        src.push_str(&format!("q{i} <= d; "));
    }
    src.push_str("q130 <= other; end ");
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src.as_str(), std::path::Path::new("sparse_guard.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let clk = sim.simulator.event("clk");
    let (d, other) = (sim.signal("d"), sim.signal("other"));
    let (first, high, last) = (sim.signal("q0"), sim.signal("q127"), sim.signal("q130"));
    sim.simulator.set(d, 0x32u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for value in (0..=255u8).cycle() {
        sim.simulator.set(other, value);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(last), value.into());
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        if interp.scalar_edges() > 0 && interp.skipped_clock_words() > 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let saved = sim.checkpoint().unwrap();
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator
        .set_four_state(d, 0x32u8.into(), 0x41u8.into());
    sim.simulator.set(first, 0xeeu8);
    sim.simulator.set(high, 0x11u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    for q in [first, high] {
        assert_eq!(sim.get_four_state(q), (0x32u8.into(), 0u8.into()));
    }
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(first), (0x32u8.into(), 0x41u8.into()));

    sim.restore(&saved).unwrap();
    for _ in 0..3 {
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
    }
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(d, 0x77u8);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(first, 0x88u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(first), (0x32u8.into(), 0u8.into()));
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get(first), 0x77u8.into());

    let d_offset = sim.signal_layout(d).offset;
    let high_offset = sim.signal_layout(high).offset;
    let (base, len) = sim.simulator.memory_as_mut_ptr();
    assert!(d_offset < len && high_offset < len);
    for value in [3, 7, 0] {
        // SAFETY: These single-byte writes are inside this simulator's
        // live image and happen between synchronous backend calls.
        unsafe {
            *base.add(d_offset) = value;
        }
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        unsafe {
            *base.add(high_offset) = 0xff;
        }
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(high), value.into());
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_wide_slices_keep_adjacent_lanes_and_sampled_masks() {
    use num_bigint::BigUint;
    let mut src = String::from(
        "module Top(input bit clk, input bit cold, input logic sel,
                    input logic [128:0] d, output logic [144:0] q,
                    output bit [128:0] known);
           always_ff @(posedge clk) begin
             q[139:11] <= sel ? d : {d[63:0], d[128:64]};
             q[69:65] <= d[93:89];
             known <= d;
           end ",
    );
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("sparse_wide.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let clk = sim.simulator.event("clk");
    let reference_clk = reference.simulator.event("clk");
    let all = (BigUint::from(1u8) << 145usize) - 1u8;
    let input = (&all >> 16usize) ^ (BigUint::from(0x9735u32) << 50usize);
    let mask = (BigUint::from(0x55u8) << 87usize) | (BigUint::from(3u8) << 55usize);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        for (v, m) in [(0u8, 0u8), (1, 0), (0, 1), (1, 1)] {
            sim.simulator
                .set_four_state(sim.signal("sel"), v.into(), m.into());
            reference
                .simulator
                .set_four_state(reference.signal("sel"), v.into(), m.into());
            sim.simulator
                .set_four_state(sim.signal("d"), input.clone(), mask.clone());
            reference
                .simulator
                .set_four_state(reference.signal("d"), input.clone(), mask.clone());
            sim.simulator.backend.eval_only_ff_at(clk).unwrap();
            reference
                .simulator
                .backend
                .eval_only_ff_at(reference_clk)
                .unwrap();
            sim.simulator.set(sim.signal("d"), 0u8);
            reference.simulator.set(reference.signal("d"), 0u8);
            sim.simulator
                .set_four_state(sim.signal("q"), all.clone(), all.clone());
            reference
                .simulator
                .set_four_state(reference.signal("q"), all.clone(), all.clone());
            sim.simulator.backend.apply_ff_at(clk).unwrap();
            reference
                .simulator
                .backend
                .apply_ff_at(reference_clk)
                .unwrap();
            for name in ["q", "known"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    reference.get_four_state(reference.signal(name)),
                    "{name}, sel = {v}/{m}"
                );
            }
        }
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        if interp.scalar_edges() > 0 && sim.hotspot_stats().unwrap().compiled_calls >= 8 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_indexed_writes_sample_both_address_and_value() {
    let mut src = String::from(
        "module Top(input bit clk, input bit cold, input bit we, input logic [10:0] addr,
                    input logic [7:0] d, row, output logic [7:0] q, output logic [28:0] saved, other);
           logic [7:0] mem [0:1023];
           logic [28:0] reverse [0:255], forward [255:0];
           always_ff @(posedge clk) begin
             if (we) mem[addr] <= d;
             q <= mem[addr];
             if (we) reverse[row] <= {21'b0, d};
             saved <= reverse[row];
             if (we) forward[row] <= {21'b0, d};
             other <= forward[row];
           end ",
    );
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        src.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src.as_str(), std::path::Path::new("sparse_index.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let clk = sim.simulator.event("clk");
    let d = sim.signal("d");
    let we = sim.signal("we");
    let addr = sim.signal("addr");
    let q = sim.signal("q");
    let row = sim.signal("row");
    let saved = sim.signal("saved");
    let other = sim.signal("other");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        sim.simulator.set(we, 1u8);
        sim.simulator.set(addr, 0u16);
        sim.simulator.set(row, 0u8);
        sim.simulator.set(d, 0x28u8);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        if interp.scalar_edges() > 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    for (enable, at, missing, data, mask, expected) in [
        (1u8, 0u16, 0u16, 0x62u8, 0x17u8, (0x28u8, 0u8)),
        (0, 0, 0, 0, 0, (0x62, 0x17)),
        (1, 1023, 0, 0x42, 0, (255, 255)),
        (1, 1024, 0, 1, 0, (255, 255)),
        (1, 0, 1, 2, 0, (255, 255)),
        (0, 1023, 0, 0, 0, (0x42, 0)),
        (0, 0, 0, 0, 0, (0x62, 0x17)),
    ] {
        sim.simulator.set(we, enable);
        let reverse_at = if at == 1024 { 1 } else { at as u8 };
        sim.simulator
            .set_four_state(row, reverse_at.into(), missing.into());
        sim.simulator
            .set_four_state(addr, at.into(), missing.into());
        sim.simulator.set_four_state(d, data.into(), mask.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(we, 1u8 - enable);
        sim.simulator.set(addr, 1u16);
        sim.simulator.set(row, 2u8);
        sim.simulator.set(d, 0u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        let extend = |v: u8| {
            if expected == (255, 255) {
                (1u32 << 29) - 1
            } else {
                u32::from(v)
            }
        };
        assert_eq!(sim.get_four_state(other), sim.get_four_state(saved));
        assert_eq!(
            sim.get_four_state(saved),
            (extend(expected.0).into(), extend(expected.1).into()),
            "row {reverse_at}/{missing}"
        );
        assert_eq!(
            sim.get_four_state(q),
            (expected.0.into(), expected.1.into()),
            "addr {at}/{missing}"
        );
    }
}

#[test]
fn direct_wait_host_suspension_keeps_unrelated_waiters_clean() {
    use crate::backend::SimBackend;
    let mut src = String::from(
        r#"`timescale 1ns/1ns
        module Top(input bit go, idle, output bit first, output int answer,
                   output bit saw_first, saw_answer);
          initial begin
            @(posedge go);
            first = 1;
            if (!$value$plusargs("answer=%d",answer)) answer=0;
          end
          initial begin @(posedge first); saw_first = 1; end
          initial begin @(answer); saw_answer = 1; end
    "#,
    );
    for i in 0..70 {
        src.push_str(&format!(
            "wire line{i} = idle & go; bit r{i}; initial begin @(posedge line{i}); r{i} = 1; end "
        ));
    }
    src.push_str("endmodule");
    let build = || {
        crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("host_wait.sv"))],
            "Top",
        )
        .four_state(true)
        .plusargs(["+answer=37"])
        .build_interpreter()
        .unwrap()
    };
    let mut sim = build();
    let schema = &sim.simulator.program.runtime_schema;
    let n = schema.processes.len();
    let id = schema.host_request_sites[0].process.index();
    let backend = &mut sim.simulator.backend;
    assert!(n >= 70);
    // A host call can write during this activation. Only the kernel
    // itself has a bounded write set at the point where it suspends.
    assert!(backend.process_active_writes(id).is_none());
    let mut pending = vec![0; n.div_ceil(64)];
    assert!(backend.take_wait_changes(&mut pending, n));
    pending.fill(0);
    backend.run_process(id).unwrap();
    assert!(backend.take_wait_changes(&mut pending, n));
    assert_eq!(pending.iter().map(|b| b.count_ones()).sum::<u32>(), 2);

    let mut sim = build();
    sim.run_until(0).unwrap();
    sim.schedule("go", 1, 1).unwrap();
    sim.run_until(2).unwrap();
    for (name, value) in [
        ("saw_first", 1u8),
        ("saw_answer", 1),
        ("answer", 37),
        ("r69", 0),
    ] {
        assert_eq!(sim.get(sim.signal(name)), value.into(), "{name}");
    }
}

#[cfg(target_arch = "x86_64")]
fn sparse_clock_pair(source: String) -> crate::Simulation<TieredBackend> {
    sparse_clock_pair_in_mode(source, true)
}

#[cfg(target_arch = "x86_64")]
fn sparse_clock_pair_in_mode(
    mut source: String,
    four_state: bool,
) -> crate::Simulation<TieredBackend> {
    // Keep the sparse scheduler active even for a small clocked body.
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i} = 1; end "
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("clock_pair.sv"))],
        "Top",
    )
    .four_state(four_state)
    .build_tiered()
    .unwrap();
    let clk = sim.simulator.event("clk");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        if interp.scalar_edges() > 0 {
            return sim;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_two_state_clock_keeps_single_plane_samples() {
    use num_bigint::BigUint;
    let mut sim = sparse_clock_pair_in_mode(
        "module Top(input bit clk, input bit cold, input logic [128:0] d,
                    output bit [144:0] q, output logic [12:0] tag);
           always_ff @(posedge clk) begin
             q[139:11] <= d;
             tag <= d[12:0];
           end "
            .into(),
        false,
    );
    let clk = sim.simulator.event("clk");
    let (d, q, tag) = (sim.signal("d"), sim.signal("q"), sim.signal("tag"));
    let data = (BigUint::from(1u8) << 128usize)
        | (BigUint::from(7u8) << 62usize)
        | BigUint::from(0x1234u16);
    let outside = (BigUint::from(1u8) << 144usize) | BigUint::from(7u8);
    sim.simulator.set_four_state(d, data.clone(), 0u8.into());
    let saved = sim.checkpoint().unwrap();
    for value in [0x17u8, 0x5b] {
        // Rebuild the dependency snapshot after a restore and let the
        // two destinations settle before relying on the idle mask.
        for _ in 0..4 {
            sim.simulator.backend.eval_comb().unwrap();
            sim.simulator.backend.eval_only_ff_at(clk).unwrap();
            sim.simulator.backend.apply_ff_at(clk).unwrap();
        }
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        assert!(interp.skipped_clock_words() > 0);
        // Reuse a clean sample. A host write between sample and
        // publication must restore only the scheduled destination bits.
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set_four_state(q, outside.clone(), 0u8.into());
        sim.simulator.set(tag, 0u8);
        sim.simulator.set(d, value);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(q), (&data << 11usize) | &outside);
        assert_eq!(sim.get(tag), 0x1234u16.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(q), (BigUint::from(value) << 11usize) | &outside);
        assert_eq!(sim.get(tag), value.into());
        sim.restore(&saved).unwrap();
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_shared_guard_keeps_unequal_arms_and_pending_samples_in_order() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, input logic rst_n, enable,
                    input logic [7:0] d, output logic [7:0] a, b);
         always_ff @(posedge clk) begin
            if (!rst_n) a <= 8'h11;
            else if (enable) a <= d;
            if (~rst_n) b <= 8'h42;
            else b <= d ^ 8'h55;
         end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let rst = sim.signal("rst_n");
    let (d, enable) = (sim.signal("d"), sim.signal("enable"));
    let (a, b) = (sim.signal("a"), sim.signal("b"));
    sim.simulator.set(rst, 0u8);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(enable, 1u8);
    sim.simulator.set_four_state(rst, 1u8.into(), 1u8.into());
    sim.simulator
        .set_four_state(d, 0x39u8.into(), 0x20u8.into());
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(rst, 0u8);
    sim.simulator.set(d, 0u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get(a), 0x11u8.into());
    assert_eq!(sim.get(b), 0x42u8.into());
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(a), (0x39u8.into(), 0x20u8.into()));
    assert_eq!(sim.get_four_state(b), (0x6cu8.into(), 0x20u8.into()));

    sim.simulator.set(rst, 1u8);
    sim.simulator.set(enable, 0u8);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(a, 0x78u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get(a), 0x78u8.into());
    assert_eq!(sim.get(b), 0x55u8.into());
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_clock_literals_preserve_queued_guards_slices_and_following_operands() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, input logic rst_n, input logic [3:0] d,
                    output logic [7:0] q, output logic [3:0] saved);
         always_ff @(posedge clk) begin
            if (!rst_n) begin
                q[7:4] <= 4'b10xz;
                q[3:0] <= 4'bz1x0;
            end else begin
                q[7:4] <= d;
                q[3:0] <= 4'h5;
            end
            if (!rst_n) saved <= 4'h9;
            else saved <= d;
         end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (rst, data) = (sim.signal("rst_n"), sim.signal("d"));
    let (q, saved) = (sim.signal("q"), sim.signal("saved"));
    sim.simulator.set(rst, 0u8);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(rst, 1u8);
    sim.simulator.set(data, 0xcu8);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(data, 0u8);
    sim.simulator.set(rst, 0u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0xa6u8.into(), 0x3au8.into()));
    assert_eq!(sim.get(saved), 9u8.into());
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get(q), 0xc5u8.into());
    assert_eq!(sim.get(saved), 0xcu8.into());
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_shared_guard_rechecks_after_a_blocking_write() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, output bit enable, output bit q);
         always @(posedge clk) begin
            if (enable) enable = 0;
            else enable = 1;
            if (enable) q <= 1; else q <= 0;
         end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (enable, q) = (sim.signal("enable"), sim.signal("q"));
    for v in [0u8, 1] {
        sim.simulator.set(enable, v);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        assert_eq!(sim.get(enable), (1 - v).into());
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(q), (1 - v).into());
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_clock_choice_samples_exhaustive_branches_once_per_queued_edge() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, input logic [1:0] sel, input logic en,
                    input logic [7:0] d, output logic [7:0] q, other);
         always_ff @(posedge clk) begin
            if (sel) q <= d;
            else if (en) q <= 8'h42;
            else q <= 8'h03;
            other <= 8'h99;
         end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (sel, en) = (sim.signal("sel"), sim.signal("en"));
    let (d, q) = (sim.signal("d"), sim.signal("q"));
    let other = sim.signal("other");
    // A known one in a multi-bit X1 guard takes the first arm.
    sim.simulator.set_four_state(sel, 3u8.into(), 2u8.into());
    sim.simulator
        .set_four_state(d, 0xb1u8.into(), 0x30u8.into());
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set_four_state(sel, 0u8.into(), 2u8.into());
    sim.simulator.set(en, 1u8);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set_four_state(en, 1u8.into(), 1u8.into());
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(sel, 1u8);
    sim.simulator.set(d, 0u8);
    for (value, mask) in [(0xb1u8, 0x30u8), (0x42, 0), (3, 0)] {
        sim.simulator.set(q, 0x55u8);
        sim.simulator.set(other, 0u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get_four_state(q), (value.into(), mask.into()));
        assert_eq!(sim.get(other), 0x99u8.into());
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_clock_choice_preserves_other_lanes_and_untaken_writes() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, input logic sel, en, output logic [7:0] q, other);
         always_ff @(posedge clk) begin
            if (sel) q[3:0] <= 4'h5;
            else q[7:4] <= 4'h9;
            if (en) other <= 8'h31;
         end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (sel, en) = (sim.signal("sel"), sim.signal("en"));
    let (q, other) = (sim.signal("q"), sim.signal("other"));
    for (v, expected) in [(0u8, 0x93u8), (1, 0x65)] {
        sim.simulator.set(sel, v);
        sim.simulator.set(en, 0u8);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(sel, 1 - v);
        sim.simulator.set(en, 1u8);
        sim.simulator.set(q, 0x63u8);
        sim.simulator.set(other, 0x9cu8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(q), expected.into());
        assert_eq!(sim.get(other), 0x9cu8.into());
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_clock_keeps_the_bound_pair_across_combined_and_overlapping_edges() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, input logic [7:0] d, output logic [7:0] q);
         always_ff @(posedge clk) q <= d; "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (d, q) = (sim.signal("d"), sim.signal("q"));
    // A combined edge can still be warming up while its split pair is bound.
    sim.simulator.set(d, 0x34u8);
    sim.simulator.backend.eval_apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x34u8.into(), 0u8.into()));

    let before = sim.hotspot_stats().unwrap().compiled_calls;
    for (data, mask) in [(0x39u8, 0xd0u8), (0x5a, 0x0f)] {
        sim.simulator.set_four_state(d, data.into(), mask.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    }
    // A combined edge with earlier samples pending consumes the oldest
    // publication and leaves its own sample at the back of the queue.
    sim.simulator.set(d, 0x77u8);
    sim.simulator.backend.eval_apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x39u8.into(), 0xd0u8.into()));
    sim.simulator.set(d, 0x8au8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x5au8.into(), 0x0fu8.into()));
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x77u8.into(), 0u8.into()));
    assert_eq!(sim.hotspot_stats().unwrap().compiled_calls, before + 6);

    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x8au8.into(), 0u8.into()));
    assert_eq!(sim.hotspot_stats().unwrap().compiled_calls, before + 8);
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_clock_skips_idle_calls_but_keeps_the_sampled_value() {
    let mut sim = sparse_clock_pair(String::from(
        "module Top(input bit clk, input bit cold, input logic [7:0] d, output logic [7:0] q);
         always_ff @(posedge clk) q <= d; ",
    ));
    let clk = sim.simulator.event("clk");
    let (d, q) = (sim.signal("d"), sim.signal("q"));
    let value = (
        num_bigint::BigUint::from(0xa5u8),
        num_bigint::BigUint::from(0x31u8),
    );
    sim.simulator
        .set_four_state(d, value.0.clone(), value.1.clone());
    // Settle the initial image before exercising the split edge API.
    sim.simulator.eval_comb().unwrap();
    // The first publication itself dirties q. Let that change settle.
    for _ in 0..2 {
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
    }
    assert_eq!(sim.get_four_state(q), value);
    let before = sim.hotspot_stats().unwrap().compiled_calls;
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    assert_eq!(sim.hotspot_stats().unwrap().compiled_calls, before);
    sim.simulator.set(d, 0x12u8);
    sim.simulator.set(q, 0xe0u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.hotspot_stats().unwrap().compiled_calls, before + 1);
    assert_eq!(sim.get_four_state(q), value);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x12u8.into(), 0u8.into()));
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_byte_lanes_sample_masks_and_guarded_array_reads() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, write_en, input logic read_en,
                    input logic [4:0] addr, input logic [7:0] byte_in,
                    input logic [31:0] other, output logic [31:0] q, rev);
             logic [31:0] words [0:15];
             always_ff @(posedge clk) begin
                 if (write_en) begin
                     words[addr][15:8] <= byte_in;
                     words[addr][31:24] <= 8'h5a;
                 end
                 q <= read_en ? words[addr] : other;
                 rev <= read_en ? other : words[addr];
             end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let address = sim.signal("addr");
    let byte = sim.signal("byte_in");
    let other = sim.signal("other");
    let read_en = sim.signal("read_en");
    let write_en = sim.signal("write_en");
    let q = sim.signal("q");
    let rev = sim.signal("rev");
    let words = sim.signal("words");
    sim.simulator
        .set_four_state(words, 0x1234_5678u32.into(), 0u8.into());
    sim.simulator.set(other, 0xabcdef01u32);
    sim.simulator.set(address, 0u8);
    sim.simulator
        .set_four_state(byte, 0x82u8.into(), 0x09u8.into());
    sim.simulator.set(write_en, 1u8);
    sim.simulator.set(read_en, 1u8);
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(address, 1u8);
    sim.simulator.set(byte, 0u8);
    sim.simulator.set(read_en, 0u8);
    sim.simulator
        .set_four_state(words, 0x1122_3344u32.into(), 0u8.into());
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(rev), (0xabcd_ef01u32.into(), 0u8.into()));
    assert_eq!(sim.get_four_state(q), (0x1234_5678u32.into(), 0u8.into()));
    assert_eq!(
        sim.get_four_state(words),
        (0x5a22_8244u32.into(), 0x900u32.into())
    );

    sim.simulator.set(write_en, 0u8);
    sim.simulator.set(address, 0u8);
    sim.simulator.set(other, 0x5a22_8245u32);
    sim.simulator
        .set_four_state(read_en, 1u8.into(), 1u8.into());
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(
        sim.get_four_state(q),
        (0x5a22_8b45u32.into(), 0x901u32.into())
    );

    sim.simulator.set(write_en, 1u8);
    sim.simulator.set(read_en, 1u8);
    assert_eq!(sim.get_four_state(rev), sim.get_four_state(q));
    for mask in [0u8, 1] {
        sim.simulator
            .set_four_state(address, 16u8.into(), mask.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get_four_state(rev), (0x5a22_8245u32.into(), 0u8.into()));
        assert_eq!(sim.get_four_state(q), (u32::MAX.into(), u32::MAX.into()));
        assert_eq!(
            sim.get_four_state(words),
            (0x5a22_8244u32.into(), 0x900u32.into())
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_case_chains_keep_the_sampled_arm() {
    let mut src = String::from(
        "module Top(input bit clk, cold, input logic [7:0] sel, d,
                    output logic [7:0] q, output logic hit);
         always_ff @(posedge clk) begin
             case (sel) ",
    );
    for i in 0..80 {
        src.push_str(&format!("8'd{i}: q <= d ^ 8'd{i}; "));
    }
    src.push_str("default: q <= 8'hfe; endcase hit <= sel == 8'd79; end ");
    let mut sim = sparse_clock_pair(src);
    let clk = sim.simulator.event("clk");
    let sel = sim.signal("sel");
    let d = sim.signal("d");
    let q = sim.signal("q");
    let hit = sim.signal("hit");
    for i in [0u8, 1, 31, 32, 48, 79, 80, 255] {
        sim.simulator.set(sel, i);
        sim.simulator.set(d, 0x93u8);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(sel, !i);
        sim.simulator.set(d, 0u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        let expected = if i < 80 { 0x93 ^ i } else { 0xfe };
        assert_eq!(sim.get_four_state(q), (expected.into(), 0u8.into()));
        assert_eq!(sim.get(hit), u8::from(i == 79).into());
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_indexed_bit_keeps_other_bits_and_unknown_states() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, input logic [3:0] idx,
            input logic [12:0] d, input logic x, output logic sel, parity,
            output logic [12:0] q);
          always_ff @(posedge clk) begin
            q[idx] <= x;
            sel <= d[idx];
            parity <= ^d;
          end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (idx, d, x, q) = (
        sim.signal("idx"),
        sim.signal("d"),
        sim.signal("x"),
        sim.signal("q"),
    );
    let (sel, parity) = (sim.signal("sel"), sim.signal("parity"));
    for (at, unknown, mask, selected, expected) in [
        (0u8, 0u8, 0u16, (1u8, 0u8), (0x1000u16, 3u16)),
        (12, 0, 4096, (0, 1), (1, 4098)),
        (13, 0, 0, (1, 1), (0x1001, 2)),
        (12, 1, 0, (1, 1), (0x1001, 2)),
    ] {
        sim.simulator.set_four_state(idx, at.into(), unknown.into());
        sim.simulator.set_four_state(d, 7u8.into(), mask.into());
        sim.simulator.set_four_state(x, 0u8.into(), 1u8.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator
            .set_four_state(q, 0x1001u16.into(), 2u8.into());
        sim.simulator.set(idx, 1u8);
        sim.simulator.set(d, 0u16);
        sim.simulator.set(x, 1u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(
            sim.get_four_state(q),
            (expected.0.into(), expected.1.into())
        );
        assert_eq!(
            sim.get_four_state(sel),
            (selected.0.into(), selected.1.into())
        );
        assert_eq!(
            sim.get_four_state(parity),
            (1u8.into(), u8::from(mask != 0).into())
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_publication_crosses_native_blocks_in_order() {
    // Three slots per conditional put the last write well beyond
    // the first block. Earlier and later writes share the same word.
    let mut source=String::from("module Top(input bit clk, cold, enable, input logic [7:0] d, output logic [7:0] first, last);
        always_ff @(posedge clk) begin first <= d; ");
    for i in 0..1542 {
        source.push_str(&format!(
            "if(enable) last <= d + 8'd{}; else last <= 8'd0; ",
            i % 256
        ));
    }
    source.push_str("last[7:4] <= first[3:0]; end ");
    let mut sim = sparse_clock_pair(source);
    let clk = sim.simulator.event("clk");
    let first = sim.signal("first");
    let last = sim.signal("last");
    let enable = sim.signal("enable");
    let d = sim.signal("d");
    for (guard, expected) in [(1u8, 0x9au8), (0, 0x90)] {
        sim.simulator.set(first, 9u8);
        sim.simulator.set(d, 5u8);
        sim.simulator.set(enable, guard);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(first, 0u8);
        sim.simulator.set(enable, 1u8 - guard);
        sim.simulator.set(d, 0u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(first), 5u8.into());
        assert_eq!(sim.get(last), expected.into());
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_publishes_a_wide_observed_word_once() {
    let mut sim=sparse_clock_pair("module Top(input bit clk,cold, input logic [127:0] d, output logic [127:0] q, output int n);
           always_ff @(posedge clk) q <= d;
           initial begin n=0; forever begin @(q); n++; end end ".into());
    let (d, q, n) = (sim.signal("d"), sim.signal("q"), sim.signal("n"));
    let clk = sim.simulator.event("clk");
    let high = 1u128 << 127;
    for (data, mask) in [
        (0u128, 0u128),
        (high + 7, 1u128 << 65),
        (high + 7, 1u128 << 65),
        (high + 7, 0),
        (1, high),
    ] {
        sim.simulator.set_four_state(d, data.into(), mask.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(d, 2u128);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get_four_state(q), (data.into(), mask.into()));
    }
    sim.run_until(0).unwrap();
    let before = sim.get(n);
    let clock = sim.signal("clk");
    sim.modify(|io| {
        io.set(d, 3u128);
        io.set(clock, 1u8);
    })
    .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(n), before + 1u8);
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_packed_rows_keep_the_sampled_address_and_both_planes() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, we, input logic [2:0] row, input logic [127:0] d,
                    output logic [127:0] q);
           logic [7:0][127:0] mem;
           always_ff @(posedge clk) begin
             if (we) mem[row] <= d;
             q <= mem[row];
           end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (d, we, row, q) = (
        sim.signal("d"),
        sim.signal("we"),
        sim.signal("row"),
        sim.signal("q"),
    );
    let a = ((1u128 << 127) + 5, 1u128 << 63);
    let b = ((1u128 << 55) + 7, 1u128 << 119);
    let mut issue = |idx: u8, unknown: u8, write: Option<(u128, u128)>| {
        let (data, mask) = write.unwrap_or_default();
        sim.simulator.set(we, u8::from(write.is_some()));
        sim.simulator
            .set_four_state(row, idx.into(), unknown.into());
        sim.simulator.set_four_state(d, data.into(), mask.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(we, 0u8);
        sim.simulator.set(row, 3u8);
        sim.simulator.set(d, 0u128);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        sim.get_four_state(q)
    };
    issue(0, 0, Some(a));
    issue(7, 0, Some(b));
    assert_eq!(issue(0, 0, Some(b)), (a.0.into(), a.1.into()));
    assert_eq!(issue(7, 0, Some(a)), (b.0.into(), b.1.into()));
    assert_eq!(issue(0, 1, Some(a)), (u128::MAX.into(), u128::MAX.into()));
    assert_eq!(issue(0, 0, None), (b.0.into(), b.1.into()));
    assert_eq!(issue(7, 0, None), (a.0.into(), a.1.into()));
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_raw_writes_keep_unrelated_clock_samples_live() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, input logic [7:0] d, unrelated,
         output logic [7:0] q); always_ff @(posedge clk) q <= d; "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (d, q, unrelated) = (sim.signal("d"), sim.signal("q"), sim.signal("unrelated"));
    let skipped = |sim: &crate::Simulation<TieredBackend>| {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler");
        };
        interp.skipped_clock_words()
    };
    let d_offset = sim.signal_layout(d).offset;
    let q_offset = sim.signal_layout(q).offset;
    let unrelated_offset = sim.signal_layout(unrelated).offset;
    let backend = &mut sim.simulator.backend;
    backend.write_memory(d_offset, &[0x35, 0x42]);
    sim.simulator.eval_comb().unwrap();
    let backend = &mut sim.simulator.backend;
    for _ in 0..3 {
        backend.eval_only_ff_at(clk).unwrap();
        backend.apply_ff_at(clk).unwrap();
    }
    assert_eq!(sim.get_four_state(q), (0x35u8.into(), 0x42u8.into()));
    let before = skipped(&sim);
    let backend = &mut sim.simulator.backend;
    backend.write_memory(unrelated_offset, &[0xff]);
    backend.eval_only_ff_at(clk).unwrap();
    // Restore q from the saved operand, then sample the new mask on
    // the following edge.
    backend.write_memory(q_offset, &[0xfa, 0]);
    backend.write_memory(d_offset + 1, &[0x81]);
    backend.apply_ff_at(clk).unwrap();
    assert!(skipped(&sim) > before);
    assert_eq!(sim.get_four_state(q), (0x35u8.into(), 0x42u8.into()));
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x35u8.into(), 0x81u8.into()));
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_exclusive_ram_port_tracks_writes_between_sample_and_commit() {
    let mut sim = sparse_clock_pair(
        "module Top(input bit clk, cold, we, input logic [6:0] row,
          input logic [12:0] d, output logic [12:0] q, hold0, hold1, hold2, hold3, hold4, hold5, hold6);
          logic [12:0] mem [0:127];
          always_ff @(posedge clk) begin
            if (we) mem[row] <= d;
            else q <= mem[row];
            hold0<=d; hold1<=d; hold2<=d; hold3<=d; hold4<=d; hold5<=d; hold6<=d;
          end "
            .into(),
    );
    let clk = sim.simulator.event("clk");
    let (we, row, d, q, mem) = (
        sim.signal("we"),
        sim.signal("row"),
        sim.signal("d"),
        sim.signal("q"),
        sim.signal("mem"),
    );
    assert!(sim.signal_layout(mem).array_layout.is_some());
    let fill = |v: u8| {
        (0..128).fold(num_bigint::BigUint::default(), |bits, _| {
            (bits << 13usize) + v
        })
    };
    let edge = |sim: &mut crate::Simulation<TieredBackend>| {
        sim.simulator.backend.eval_comb().unwrap();
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
    };
    sim.simulator.set(row, 127u8);
    sim.simulator.set_four_state(mem, fill(0x45), fill(0x84));
    for _ in 0..4 {
        edge(&mut sim);
    }
    let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
        panic!("expected sparse scheduler")
    };
    assert!(interp.skipped_clock_words() > 0);
    assert_eq!(sim.get_four_state(q), (0x45u8.into(), 0x84u8.into()));
    let saved = sim.checkpoint().unwrap();

    // A change to the only memory input must cause a new sample,
    // but cannot change the one already awaiting publication.
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set_four_state(mem, fill(0x33), fill(0));
    sim.simulator.set(q, 0u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x45u8.into(), 0x84u8.into()));
    edge(&mut sim);
    assert_eq!(sim.get_four_state(q), (0x33u8.into(), 0u8.into()));

    // Also repair a host overwrite when a stable write port holds a
    // previously captured sample.
    sim.simulator.set(we, 1u8);
    sim.simulator.set(d, 0x77u8);
    for _ in 0..4 {
        edge(&mut sim);
    }
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set_four_state(mem, fill(0xaa), fill(0xff));
    sim.simulator.set(row, 1u8);
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    sim.simulator.set(we, 0u8);
    sim.simulator.set(row, 127u8);
    edge(&mut sim);
    assert_eq!(sim.get_four_state(q), (0x77u8.into(), 0u8.into()));
    sim.simulator.set(row, 1u8);
    edge(&mut sim);
    assert_eq!(sim.get_four_state(q), (0xaau8.into(), 0xffu8.into()));

    sim.restore(&saved).unwrap();
    edge(&mut sim);
    assert_eq!(sim.get_four_state(q), (0x45u8.into(), 0x84u8.into()));
}

#[test]
fn direct_wide_parallel_assignment_preserves_unordered_data_and_mask_lanes() {
    use num_bigint::BigUint;
    let src = "module Top(input logic [191:0] d, output logic [191:0] q);
        assign {q[63:0], q[191:128], q[127:64]} = d;
    endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("wide_parallel.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    let d = sim.signal("d");
    let q = sim.signal("q");
    let rotate = |x: &BigUint| ((x & BigUint::from(u128::MAX)) << 64usize) | (x >> 128usize);
    for k in [0u8, 5, 242] {
        let bytes: Vec<_> = (0u8..24)
            .map(|i| i.wrapping_mul(37).wrapping_add(k))
            .collect();
        let data = BigUint::from_bytes_le(&bytes);
        let mask = BigUint::from_bytes_be(&bytes);
        sim.modify(|io| io.set_four_state(d, data.clone(), mask.clone()))
            .unwrap();
        assert_eq!(sim.get_four_state(q), (rotate(&data), rotate(&mask)));
    }
}

#[test]
fn private_wait_samples_preserve_duplicate_terms_and_four_state_rearm() {
    use crate::DeadStorePolicy;
    let mut source = String::from(
        r#"
        `timescale 1ns/1ns
        module Child(input logic [7:0] d, output bit [7:0] hits);
            wire [7:0] bus = {d[0],d[7:1]};
            always @(bus[7:0] or bus) begin
                if (bus[7] === 1'b1) hits = hits + 2;
                else hits = hits + 1;
            end
        endmodule
        module Top(input logic [7:0] d, output wire [7:0] hits);
            Child u_child(.d(d), .hits(hits));
    "#,
    );
    // Reach the private wiring pass without relying on the size of the child.
    for i in 0..64 {
        source.push_str(&format!("wire w{i} = ~d[1]; "));
    }
    source.push_str("endmodule");
    for policy in [DeadStorePolicy::Off, DeadStorePolicy::PreserveTopPorts] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("private_wait.sv"))],
            "Top",
        )
        .four_state(true)
        .dead_store_policy(policy)
        .build_tiered()
        .unwrap();
        let site = sim
            .simulator
            .program
            .runtime_schema
            .wait_sites
            .iter()
            .find(|w| w.terms.len() == 2)
            .unwrap();
        assert_eq!(
            site.terms[0] == site.terms[1],
            policy == DeadStorePolicy::PreserveTopPorts
        );
        let d = sim.signal("d");
        let hits = sim.signal("hits");
        sim.modify(|io| io.set(d, 0u8)).unwrap();
        sim.run_until(1).unwrap();
        let saved = sim.checkpoint().unwrap();
        let start = sim.get(hits);
        for _ in 0..2 {
            for (i, (data, mask, delta)) in
                [(1u8, 0u8, 2u8), (1, 1, 3), (0, 1, 4), (0, 1, 4), (0, 0, 5)]
                    .into_iter()
                    .enumerate()
            {
                sim.modify(|io| io.set_four_state(d, data.into(), mask.into()))
                    .unwrap();
                sim.run_until(i as u64 + 2).unwrap();
                assert_eq!(sim.get(hits), &start + delta);
            }
            sim.restore(&saved).unwrap();
        }
    }
}

#[test]
fn direct_wait_rearms_sampled_terms_from_their_own_operands() {
    use crate::backend::SimBackend;
    let mut source = String::from(
        r#"
        `timescale 1ns/1ns
        module Top(input logic [1:0] a,b,c, input bit spare);
            logic [1:0] seen;
            bit [7:0] hits;
            always @(a[0] or b[0] or c[0] or seen[0]) begin
                seen = c;
                hits = hits + 1;
            end
    "#,
    );
    // Exercise the wait index and the sparse combinational cache.
    for i in 0..64 {
        source.push_str(&format!(
            "wire gate{i} = spare & b[1]; bit r{i}; initial begin @(posedge gate{i}); r{i} = 1; end "
        ));
    }
    source.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("wait_select.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_interpreter().unwrap();
    let schema = &sim.simulator.program.runtime_schema;
    let id = schema
        .wait_sites
        .iter()
        .find(|s| s.terms.len() == 4)
        .unwrap()
        .process;
    let n = schema.processes.len();
    let a = sim.signal_layout(sim.signal("a"));
    let backend = &mut sim.simulator.backend;
    assert!(backend.process_rearms_first_wait(id));
    let mut pending = vec![0; n.div_ceil(64)];
    assert!(backend.take_wait_changes(&mut pending, n));
    backend.run_process(id).unwrap();
    assert_eq!(backend.take_wait_terms(id), u64::MAX);
    pending.fill(0);
    backend.set(a, 1u8);
    assert!(backend.take_wait_changes(&mut pending, n));
    // The operand write matters for rearm. Only the continuous
    // driver can publish the selected bit to a suspended waiter.
    assert_eq!(pending[id / 64] & (1 << (id % 64)), 0);
    assert_eq!(backend.wait_term_changes()[id], 1);
    backend.run_process(id).unwrap();
    // The body writes seen before sampling. The other two samples
    // read unchanged inputs, so neither needs a new baseline.
    assert_eq!(backend.take_wait_terms(id), 0b1001);

    let mut sim = make().build_tiered().unwrap();
    let a = sim.signal("a");
    let b = sim.signal("b");
    let c = sim.signal("c");
    let hits = sim.signal("hits");
    sim.modify(|io| {
        io.set(a, 0u8);
        io.set(b, 0u8);
        io.set(c, 0u8);
    })
    .unwrap();
    sim.run_until(1).unwrap();
    let start = sim.get(hits);
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.modify(|io| io.set(b, 2u8)).unwrap();
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(hits), start);
        sim.modify(|io| io.set(c, 1u8)).unwrap();
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(hits), &start + 1u8);
        sim.modify(|io| io.set_four_state(a, 1u8.into(), 1u8.into()))
            .unwrap();
        sim.run_until(4).unwrap();
        sim.modify(|io| io.set_four_state(a, 0u8.into(), 1u8.into()))
            .unwrap();
        sim.run_until(5).unwrap();
        assert_eq!(sim.get(hits), &start + 3u8);
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_wait_term_bits_survive_process_scans_and_cover_the_high_bit() {
    use crate::backend::SimBackend;
    let mut source =
        String::from("`timescale 1ns/1ns\nmodule Top(input bit go, input bit [62:0] d);");
    for i in 0..63 {
        source.push_str(&format!(
            "wire bit w{i} = go & d[{i}]; wire bit inv{i} = ~w{i}; "
        ));
    }
    source.push_str("bit [7:0] hits; initial forever begin @(posedge go");
    for i in 0..63 {
        source.push_str(&format!(" or w{i}"));
    }
    source.push_str("); hits++; end ");
    for i in 0..66 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge inv{i_safe}); r{i}=1; end ",
            i_safe = i % 63
        ));
    }
    source.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("wait_terms.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_interpreter().unwrap();
    let site = sim
        .simulator
        .program
        .runtime_schema
        .wait_sites
        .iter()
        .find(|site| site.terms.len() == 64)
        .unwrap();
    let id = site.process;
    let n = sim.simulator.program.runtime_schema.processes.len();
    let input = sim.signal_layout(sim.signal("w62"));
    let b = &mut sim.simulator.backend;
    let mut pending = vec![0; n.div_ceil(64)];
    assert!(b.take_wait_changes(&mut pending, n));
    assert_eq!(b.take_wait_terms(id), u64::MAX);
    pending.fill(0);
    b.set(input, 1u8);
    assert!(b.take_wait_changes(&mut pending, n));
    assert_ne!(pending[id / 64] & (1 << (id % 64)), 0);
    // Draining affected processes does not consume their term changes.
    assert_eq!(b.wait_term_changes()[id], 1 << 63);
    assert_eq!(b.take_wait_terms(id), 1 << 63);
    assert_eq!(b.wait_term_changes()[id], 0);

    let mut sim = make().build_tiered().unwrap();
    let go = sim.signal("go");
    let d = sim.signal("d");
    let hits = sim.signal("hits");
    sim.modify(|io| {
        io.set(go, 0u8);
        io.set(d, 0u64);
    })
    .unwrap();
    sim.run_until(1).unwrap();
    sim.modify(|io| io.set(go, 1u8)).unwrap();
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(hits), 1u8.into());
    for i in 1..=6 {
        sim.modify(|io| io.set(d, (i & 1) << 62)).unwrap();
        sim.run_until(i + 2).unwrap();
        assert_eq!(sim.get(hits), (1 + i).into());
    }
}

#[test]
fn direct_sparse_feedback_preserves_static_call_order() {
    let mut source = String::from(
        "module Top(input logic cold, invert, input logic [7:0] keep, input logic [7:0] d, output wire [7:0] a, b);
         function logic [7:0] pass(input logic [7:0] q);
             pass = q;
         endfunction
         assign a = invert ? ~b : d;
         wire [7:0] wire0 = a & keep;",
    );
    for i in 1..55 {
        let rhs = format!("wire{} & keep", i - 1);
        let rhs = if matches!(i, 8 | 32) {
            format!("pass({rhs})")
        } else {
            rhs
        };
        source.push_str(&format!("wire [7:0] wire{i} = {rhs};"));
    }
    source.push_str("assign b = wire54 & keep;");
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("feedback_batches.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let invert = sim.signal("invert");
    let a = sim.signal("a");
    let b = sim.signal("b");
    sim.simulator.set(invert, 0u8);
    sim.simulator.set(sim.signal("keep"), 255u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    for (value, mask) in [
        (0u8, 0u8),
        (0xff, 0xff),
        (0x55, 0x55),
        (0x55, 0x11),
        (0xa5, 0),
    ] {
        sim.simulator
            .set_four_state(input, value.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        for signal in [a, b] {
            assert_eq!(sim.get_four_state(signal), (value.into(), mask.into()));
        }
    }
    sim.simulator.set(invert, 1u8);
    assert!(matches!(
        sim.simulator.eval_comb(),
        Err(celox_runtime::SimulatorErrorCode::DetectedTrueLoop)
    ));
}

#[test]
fn direct_sparse_feedback_propagates_mask_only_changes_across_batches() {
    let mut source = String::from(
        "module Top(input logic cold, invert, input logic [7:0] keep, input logic [7:0] d, output wire [7:0] a, b);
         assign a = invert ? ~b : d;
         wire [7:0] wire0 = a & keep;",
    );
    for i in 1..55 {
        source.push_str(&format!("wire [7:0] wire{i} = wire{} & keep;", i - 1));
    }
    source.push_str("assign b = wire54 & keep;");
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("feedback_batches.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let invert = sim.signal("invert");
    let a = sim.signal("a");
    let b = sim.signal("b");
    sim.simulator.set(invert, 0u8);
    sim.simulator.set(sim.signal("keep"), 255u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    for (value, mask) in [
        (0u8, 0u8),
        (0xff, 0xff),
        (0x55, 0x55),
        (0x55, 0x11),
        (0xa5, 0),
    ] {
        sim.simulator
            .set_four_state(input, value.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        for signal in [a, b] {
            assert_eq!(sim.get_four_state(signal), (value.into(), mask.into()));
        }
    }
    sim.simulator.set(invert, 1u8);
    assert!(matches!(
        sim.simulator.eval_comb(),
        Err(celox_runtime::SimulatorErrorCode::DetectedTrueLoop)
    ));
}

#[test]
fn direct_sparse_feedback_preserves_unknowns_and_rejects_oscillation() {
    let mut source = String::from(
        "module Top(input logic cold, invert, input logic [7:0] d, output wire [7:0] a, b);
         assign a = invert ? ~b : d;
         assign b = a;",
    );
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("feedback_driver.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let invert = sim.signal("invert");
    let a = sim.signal("a");
    let b = sim.signal("b");
    sim.simulator.set(invert, 0u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    for (value, mask) in [(0u8, 0u8), (0, 0xff), (0xff, 0xff), (0xa5, 0x3c), (0xa5, 0)] {
        sim.simulator
            .set_four_state(input, value.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        for signal in [a, b] {
            assert_eq!(sim.get_four_state(signal), (value.into(), mask.into()));
        }
    }
    sim.simulator.set(invert, 1u8);
    assert!(matches!(
        sim.simulator.eval_comb(),
        Err(celox_runtime::SimulatorErrorCode::DetectedTrueLoop)
    ));
}

// Keep the sparse scheduler active with one busy combinational driver.
fn with_cold_drivers(mut source: String) -> String {
    for i in 0..4096 {
        source.push_str(&format!("wire w{i}=~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    source
}

#[cfg(target_arch = "x86_64")]
#[test]
fn direct_sparse_driver_links_compiled_blocks_with_live_readbacks() {
    let mut source = String::from(
        "module Top(input logic cold, input logic [7:0] d, input logic sel, output wire [1535:0] y);",
    );
    for i in 0..96 {
        source.push_str(&format!(
            "logic [15:0] tmp{i};
             always_comb begin
                tmp{i}[5:0] = d[5:0] ^ 6'd{k};
                if (sel) tmp{i}[11:6] = tmp{i}[5:0]; else tmp{i}[11:6] = d[7:2];
                tmp{i}[9:8] = d[3:2];
                tmp{i}[15:12] = tmp{i}[11:8];
             end
             assign y[{off}+:16] = tmp{i};",
            off = i * 16,
            k = i % 64
        ));
    }
    let source = with_cold_drivers(source);
    let build = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("linked_blocks.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = build().build_tiered().unwrap();
    let mut reference = build().build_interpreter().unwrap();
    let input = sim.signal("d");
    let select = sim.signal("sel");
    let out = sim.signal("y");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.set(select, i & 1);
        sim.simulator.eval_comb().unwrap();
        if let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase
            && interp.linked_driver_calls() >= 128
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let checkpoint = sim.checkpoint().unwrap();
    for (d, mask, sel, x) in [
        (0x81u8, 0xa5u8, 1u8, 0u8),
        (0xff, 0xff, 1, 1),
        (0x48, 0x24, 0, 0),
        (0x50, 0, 1, 0),
    ] {
        if d == 0x48 {
            sim.restore(&checkpoint).unwrap();
        }
        sim.simulator.set_four_state(input, d.into(), mask.into());
        sim.simulator.set_four_state(select, sel.into(), x.into());
        sim.simulator.eval_comb().unwrap();
        reference
            .simulator
            .set_four_state(reference.signal("d"), d.into(), mask.into());
        reference
            .simulator
            .set_four_state(reference.signal("sel"), sel.into(), x.into());
        reference.simulator.eval_comb().unwrap();
        assert_eq!(
            sim.get_four_state(out),
            reference.get_four_state(reference.signal("y"))
        );
    }
}

#[test]
fn direct_sparse_driver_keeps_block_order_and_conditional_slices() {
    let source = with_cold_drivers(String::from(
        "module Top(input logic cold, input logic [7:0] d, input logic sel, output logic [15:0] y);
         always_comb begin
            y[5:0] = d[5:0];
            if (sel) y[11:6] = y[5:0]; else y[11:6] = d[7:2];
            y[9:8] = d[3:2];
            y[15:12] = y[11:8];
         end ",
    ));
    let build = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("block_driver.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = build().build_tiered().unwrap();
    let mut reference = build().build_interpreter().unwrap();
    let input = sim.signal("d");
    let control = sim.signal("sel");
    let out = sim.signal("y");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.set(control, i & 1);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls >= 4 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    let checkpoint = sim.checkpoint().unwrap();
    let mut last = sim.hotspot_stats().unwrap().compiled_calls;
    for (bits, mask, sel, unknown) in [
        (0xa5u8, 0x81u8, 1u8, 0u8),
        (0x53, 0x24, 0, 0),
        (0, 0xff, 1, 0),
        (0xff, 0xff, 1, 1),
        (0x5a, 0x55, 0, 1),
        (0x78, 0, 1, 0),
    ] {
        if mask == 0x24 {
            sim.restore(&checkpoint).unwrap();
            last = sim.hotspot_stats().unwrap().compiled_calls;
        }
        sim.simulator
            .set_four_state(input, bits.into(), mask.into());
        sim.simulator
            .set_four_state(control, sel.into(), unknown.into());
        sim.simulator.eval_comb().unwrap();
        reference
            .simulator
            .set_four_state(reference.signal("d"), bits.into(), mask.into());
        reference
            .simulator
            .set_four_state(reference.signal("sel"), sel.into(), unknown.into());
        reference.simulator.eval_comb().unwrap();
        assert_eq!(
            sim.get_four_state(out),
            reference.get_four_state(reference.signal("y"))
        );
        let stats = sim.hotspot_stats().unwrap();
        assert!(stats.compiled_calls > last, "{stats:?}");
        assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
        last = stats.compiled_calls;
    }
}

#[test]
fn direct_sparse_driver_inlines_private_function_calls() {
    let source = with_cold_drivers(String::from(
        "module Top(input logic cold, input logic [7:0] d, output logic [7:0] y);
         function automatic logic [7:0] rotate(input logic [7:0] x);
            if (x[1]) return {x[6:0],x[7]};
            return {x[0],x[7:1]};
         endfunction
         assign y = rotate(d); ",
    ));
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("function_driver.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let out = sim.signal("y");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.eval_comb().unwrap();
        assert_eq!(
            sim.simulator.get_as::<u8>(out),
            if i & 2 != 0 {
                i.rotate_left(1)
            } else {
                i.rotate_right(1)
            }
        );
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls >= 4 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    let before = sim.hotspot_stats().unwrap().compiled_calls;
    for (bits, mask) in [
        (0x83u8, 0x40u8),
        (0x03, 2),
        (1, 0xff),
        (0xff, 0xff),
        (0xf0, 0),
    ] {
        sim.simulator
            .set_four_state(input, bits.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        let rotate = |n: u8| {
            if bits & !mask & 2 != 0 {
                n.rotate_left(1)
            } else {
                n.rotate_right(1)
            }
        };
        assert_eq!(
            sim.get_four_state(out),
            (rotate(bits).into(), rotate(mask).into())
        );
    }
    assert!(sim.hotspot_stats().unwrap().compiled_calls >= before + 4);
}

#[test]
fn direct_sparse_driver_observes_unrolled_loop_assignments() {
    let source=with_cold_drivers(String::from(
        "module Top(input logic cold, input logic [7:0] d, input logic [2:0] sel, output logic [7:0] y);
         always_comb begin
            y = 8'h55;
            for(int i=0; i<8; ++i) begin
              if (sel == i[2:0]) y[i] = d[i];
            end
         end "
    ));
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("loop_driver.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let sel = sim.signal("sel");
    let out = sim.signal("y");
    sim.simulator.set(input, 0xaau8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0u8..8).cycle() {
        sim.simulator.set(sel, i);
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.simulator.get_as::<u8>(out), 0x55 ^ (1 << i));
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls >= 4 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    let before = sim.hotspot_stats().unwrap().compiled_calls;
    sim.simulator
        .set_four_state(input, 0x80u8.into(), 0xffu8.into());
    for i in 0u8..8 {
        sim.simulator.set(sel, i);
        sim.simulator.eval_comb().unwrap();
        let m = 1u8 << i;
        let expected = (0x55 & !m) | (0x80 & m);
        assert_eq!(sim.get_four_state(out), (expected.into(), m.into()));
    }
    sim.simulator.set_four_state(sel, 0u8.into(), 1u8.into());
    sim.simulator.eval_comb().unwrap();
    assert_eq!(sim.get_four_state(out), (0x55u8.into(), 0u8.into()));
    let stats = sim.hotspot_stats().unwrap();
    assert!(stats.compiled_calls >= before + 9, "{stats:?}");
    assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
}

#[test]
fn direct_sparse_driver_reads_the_live_limit_and_publishes_the_counter() {
    let source = with_cold_drivers(String::from(
        "module Top(input bit cold, input bit [31:0] d, input bit [5:0] limit,
          output int i, output bit [5:0] count);
        always_comb begin
            count=0;
            for(i=0; i<limit; i=i+1) count=count+{5'b0,d[i]};
        end ",
    ));
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("runtime_loop.sv"))],
        "Top",
    )
    .four_state(false)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let limit = sim.signal("limit");
    let counter = sim.signal("i");
    let count = sim.signal("count");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut compiled = None;
    for (n, width) in (0u8..=32).cycle().enumerate() {
        let bits = 0x963c5211u32.rotate_left(n as u32);
        sim.simulator.set(input, bits);
        sim.simulator.set(limit, width);
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.simulator.get_as::<u32>(counter), u32::from(width));
        let mask = ((1u64 << width) - 1) as u32;
        assert_eq!(
            sim.simulator.get_as::<u8>(count),
            (bits & mask).count_ones() as u8
        );
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            let first = *compiled.get_or_insert(n);
            if n - first == 33 {
                assert!(stats.compiled_calls >= 34);
                assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
                break;
            }
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
}

#[test]
fn direct_sparse_driver_publishes_a_wide_parallel_scatter() {
    use num_bigint::BigUint;
    let bits = (0..257)
        .map(|i| format!("y[{i}]"))
        .collect::<Vec<_>>()
        .join(",");
    let source = with_cold_drivers(format!(
        "module Top(input logic cold, input logic [256:0] d, output wire [256:0] y);
         assign {{{bits}}} = d;"
    ));
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("scatter.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let out = sim.signal("y");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let one = BigUint::from(1u8);
    for i in (0usize..257).cycle() {
        sim.simulator
            .set_four_state(input, &one << i, BigUint::default());
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls >= 2 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    for i in [0usize, 63, 64, 128, 255, 256] {
        sim.simulator
            .set_four_state(input, &one << i, &one << (256 - i));
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(out), (&one << (256 - i), &one << i));
    }
}

#[test]
fn direct_sparse_driver_compiles_parallel_slices_as_one_assignment() {
    let source = with_cold_drivers(String::from(
        "module Top(input logic cold, input logic [7:0] d, output logic [7:0] hi, lo);
         assign {hi[6:3], lo[4:1]} = d;",
    ));
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("parallel_driver.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let input = sim.signal("d");
    let hi = sim.signal("hi");
    let lo = sim.signal("lo");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_entries != 0 {
            assert_eq!(stats.compiled_entries, 1, "{stats:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    for (value, mask) in [(0xa5u8, 0x33u8), (0, 0xff), (0xf2, 0x04), (0x11, 0)] {
        sim.simulator
            .set_four_state(input, value.into(), mask.into());
        sim.simulator.eval_comb().unwrap();
        for (signal, offset, shift) in [(hi, 3usize, 4), (lo, 1, 0)] {
            let (d, m) = sim.get_four_state(signal);
            let lane = |n: num_bigint::BigUint| (n >> offset) & num_bigint::BigUint::from(15u8);
            assert_eq!(
                (lane(d), lane(m)),
                (
                    ((value >> shift) & 15u8).into(),
                    ((mask >> shift) & 15u8).into()
                )
            );
        }
    }
}

#[test]
fn direct_sparse_driver_resolves_overlapping_wire_slices_in_both_planes() {
    use num_bigint::BigUint;
    let mut source = String::from(
        "module Top(input logic cold, input wire [39:0] a, input wire [111:0] b,
                    output wire [143:0] y, output wire [63:0] aligned, output wire [4:0] narrow);
         assign y[143:32] = b;
         assign y[39:0] = a;
         assign aligned = {a[39:32], 56'hac};
         assign aligned[63:56] = b[7:0];
         assign narrow = a[36:32];
         assign narrow = b[4:0];",
    );
    // Keep the sparse scheduler active with one hot driver.
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("parallel_driver.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let aligned = sim.signal("aligned");
    let narrow = sim.signal("narrow");
    let (a, b, y) = (sim.signal("a"), sim.signal("b"), sim.signal("y"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut compiled = None;
    // Each overlapping lane sees all 16 pairs from Table 6-2. Both
    // outer lanes must retain their data and masks across promotion.
    let states = [(0u8, 0u8), (255, 0), (255, 255), (0, 255)];
    for pass in 0usize.. {
        let (av, am) = states[pass % 4];
        let (bv, bm) = states[pass / 4 % 4];
        sim.simulator.set_four_state(
            a,
            ((u64::from(av) << 32) | 0xa5).into(),
            ((u64::from(am) << 32) | 0x0c).into(),
        );
        sim.simulator.set_four_state(
            b,
            ((0x5au128 << 104) | u128::from(bv)).into(),
            ((0x81u128 << 104) | u128::from(bm)).into(),
        );
        sim.simulator.eval_comb().unwrap();
        let (data, mask) = if av == 0 && am == 255 || (av, am) == (bv, bm) {
            (bv, bm)
        } else if bv == 0 && bm == 255 {
            (av, am)
        } else {
            (255, 255)
        };
        let expected = |hi: u8, byte: u8, lo: u8| {
            (BigUint::from(hi) << 136usize) | (BigUint::from(byte) << 32usize) | BigUint::from(lo)
        };
        assert_eq!(
            sim.get_four_state(y),
            (expected(0x5a, data, 0xa5), expected(0x81, mask, 0x0c)),
            "pass {pass}"
        );
        let outer = |byte: u8, tail: u8| (BigUint::from(byte) << 56usize) | BigUint::from(tail);
        assert_eq!(
            sim.get_four_state(aligned),
            (outer(data, 0xac), outer(mask, 0)),
            "aligned pass {pass}"
        );
        assert_eq!(
            sim.get_four_state(narrow),
            ((data & 31).into(), (mask & 31).into()),
            "narrow pass {pass}"
        );
        let stats = sim.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries, 0, "{stats:?}");
        if stats.compiled_entries == 3 && pass - *compiled.get_or_insert(pass) >= 16 {
            assert!(stats.compiled_calls >= 48);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_staged_nbas_preserve_site_order_and_rearm_after_restore() {
    check_sparse_staged_nbas(false, false);
    check_sparse_staged_nbas(true, false);
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_staged_blocking_writes_require_an_independent_group() {
    check_sparse_staged_nbas(true, true);
}

#[cfg(target_arch = "x86_64")]
fn check_sparse_staged_nbas(warmup: bool, blocking: bool) {
    let mut source = String::from(
        "`timescale 1ns/1ns
        module Top(input logic cold, enable, input logic [7:0] d, output logic [7:0] q, prev);
          bit clk;
          always #1 clk = ~clk;
          logic [7:0] tmp;
          bit first;
          always @(clk) first = cold;
          always @(posedge clk or negedge clk) begin ",
    );
    // The scheduler observes the first ready root individually before
    // it admits a group on the same edge.
    if blocking {
        source.push_str("tmp = q; prev <= tmp; tmp = d; q <= tmp; ");
    } else {
        source.push_str("prev <= q; q <= d; ");
    }
    source.push_str(
        "if (enable) q[3:0] <= ~d[3:0];
            else q[7:4] <= d[3:0];
          end ",
    );
    if warmup {
        // Give the sparse worker a clock domain to prepare before the
        // single-wait process. Its NBA sites use a separate entry.
        source.push_str("logic seen; always_ff @(posedge clk) seen <= cold; ");
    }
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("staged_nbas.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    if warmup {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        interp.wait_for_warmup();
        sim.run_until(0).unwrap();
        reference.run_until(0).unwrap();
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        assert!(interp.has_prepared_staged_entry());
        assert_eq!(interp.staged_calls(), 0);
    }
    let calls = |sim: &crate::Simulation<TieredBackend>| {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler");
        };
        interp.staged_calls()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut time = 0u64;
    while calls(&sim) < 2 {
        time += 8;
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        assert!(
            time < 100000 && std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    if blocking {
        let id = sim
            .simulator
            .program
            .runtime_schema
            .wait_sites
            .iter()
            .find(|site| site.terms.len() == 2)
            .unwrap()
            .process;
        let tmp = sim.signal("tmp");
        // A single-process request must leave even an already compiled
        // entry alone when it would overwrite an active variable.
        sim.simulator.set(tmp, 0xa7u8);
        assert!(sim.simulator.backend.stage_wait_updates(id).is_none());
        assert_eq!(sim.simulator.get_as::<u8>(tmp), 0xa7);
        reference.simulator.set(reference.signal("tmp"), 0xa7u8);
    }
    let saved = sim.checkpoint().unwrap();
    let plain = reference.checkpoint().unwrap();
    for _ in 0..2 {
        let before = calls(&sim);
        for (i, (sel, data, mask)) in [
            (0u8, 0x3cu8, 0u8),
            (1, 0xa5, 0xf0),
            (1, 0, 0x0f),
            (0, 0x19, 0xf1),
        ]
        .into_iter()
        .enumerate()
        {
            sim.simulator.set(sim.signal("enable"), sel);
            sim.simulator
                .set_four_state(sim.signal("d"), data.into(), mask.into());
            reference.simulator.set(reference.signal("enable"), sel);
            reference
                .simulator
                .set_four_state(reference.signal("d"), data.into(), mask.into());
            let now = time + i as u64 + 1;
            sim.run_until(now).unwrap();
            reference.run_until(now).unwrap();
            if blocking {
                assert_eq!(
                    sim.get_four_state(sim.signal("tmp")),
                    reference.get_four_state(reference.signal("d"))
                );
            }
            for name in ["prev", "q"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    reference.get_four_state(reference.signal(name)),
                    "{name} at {now}"
                );
            }
        }
        assert!(calls(&sim) >= before + 4);
        sim.restore(&saved).unwrap();
        reference.restore(&plain).unwrap();
    }
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_staged_groups_sample_before_publication_across_ready_words() {
    check_sparse_staged_groups(false);
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_staged_groups_queue_fixed_delays_and_stop_at_overflow() {
    check_sparse_staged_groups(true);
}

#[cfg(target_arch = "x86_64")]
fn check_sparse_staged_groups(delayed: bool) {
    // Every process depends on the previous one's *old* output. An
    // overlapping second assignment also exposes any change in site order.
    let mut source = String::from(
        "`timescale 1ns/1ns
        module Top(input bit stop_clock, input logic cold, enable, input logic [7:0] d",
    );
    for i in 0..70 {
        source.push_str(&format!(", output logic [7:0] q{i}"));
    }
    source.push_str(
        "); bit clk, late;
        initial begin
          while (!stop_clock) #1 clk = ~clk;
          #2097152 late = 1;
          clk = ~clk;
        end ",
    );
    let delay = if delayed { "#2 " } else { "" };
    for i in 0..70 {
        let prev = (i + 69) % 70;
        // The first assignment and part-select share a due time. Mix an
        // immediate write into the same wake and checkpoint a nonempty queue.
        let extra = if delayed {
            format!(
                "if (late) q{i} <= #(64'hFFFF_FFFF_FFF0_0000) d;
                     q{i}[5:4] <= d[1:0];"
            )
        } else {
            String::new()
        };
        source.push_str(&format!(
            "always @(posedge clk or negedge clk) begin
                 q{i} <= {delay}enable ? q{prev} : d ^ 8'd{i};
                 if (enable) q{i}[3:0] <= {delay}~q{prev}[3:0];
                 {extra}
             end "
        ));
    }
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    source.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("staged_group.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let grouped = |sim: &crate::Simulation<TieredBackend>| {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler");
        };
        interp.grouped_calls()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut time = 0u64;
    while grouped(&sim) == 0 {
        time += 8;
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        assert!(
            time < 100000 && std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let saved = sim.checkpoint().unwrap();
    let plain = reference.checkpoint().unwrap();
    for mask in [0u8, 0x91] {
        let before = grouped(&sim);
        sim.simulator
            .set_four_state(sim.signal("d"), 0xa5u8.into(), mask.into());
        reference
            .simulator
            .set_four_state(reference.signal("d"), 0xa5u8.into(), mask.into());
        for tick in 1..=4 {
            let enable = u8::from(tick > 1);
            sim.simulator.set(sim.signal("enable"), enable);
            reference.simulator.set(reference.signal("enable"), enable);
            sim.run_until(time + tick).unwrap();
            reference.run_until(time + tick).unwrap();
            for i in 0..70 {
                let name = format!("q{i}");
                assert_eq!(
                    sim.get_four_state(sim.signal(&name)),
                    reference.get_four_state(reference.signal(&name)),
                    "{name} at tick {tick} with mask {mask:#x}"
                );
            }
        }
        assert!(grouped(&sim) > before);
        sim.restore(&saved).unwrap();
        reference.restore(&plain).unwrap();
    }
    if delayed {
        sim.simulator.set(sim.signal("stop_clock"), 1u8);
        reference.simulator.set(reference.signal("stop_clock"), 1u8);
        sim.run_until(time + 8).unwrap();
        reference.run_until(time + 8).unwrap();
        let staged = |sim: &crate::Simulation<TieredBackend>| {
            let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
                panic!("expected sparse scheduler");
            };
            interp.staged_calls()
        };
        let before = staged(&sim);
        let error = sim.run_until(time + 2097160).unwrap_err();
        let expected = reference.run_until(time + 2097160).unwrap_err();
        assert!(
            error.to_string().contains("overflows simulation time"),
            "{error}"
        );
        assert_eq!(error.to_string(), expected.to_string());
        assert_eq!(staged(&sim), before);
        sim.restore(&saved).unwrap();
        reference.restore(&plain).unwrap();
    }
    sim.state.set_slot_budgets(1024, 4);
    reference.state.set_slot_budgets(1024, 4);
    let before = grouped(&sim);
    let error = sim.run_until(time + 2).unwrap_err();
    let expected = reference.run_until(time + 2).unwrap_err();
    assert_eq!(error.to_string(), expected.to_string());
    assert_eq!(grouped(&sim), before);
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_assertion_samples_before_nba_and_reports_after_restore() {
    let mut source = String::from(
        "`timescale 1ns/1ns
        module Top(input logic cold, input logic [7:0] data);
          bit clk;
          logic [7:0] sample = 8'd0;
          always #1 clk = ~clk;
          always @(posedge clk) sample <= data;
          // The first ready process runs alone before grouping can begin.
          logic [7:0] lead, delayed;
          always @(posedge clk) lead <= #1 data;
          always @(posedge clk) delayed <= #1 data;
          known_data: assert property (@(posedge clk) ((^sample) !== 1'bx))
            else $error(\"unknown data\");
        ",
    );
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("sampled.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let data = sim.signal("data");
    sim.simulator.set(data, 0u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut t = 0;
    loop {
        t += 8;
        sim.run_until(t).unwrap();
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler");
        };
        if interp.scalar_assertions().0 == 1 && interp.grouped_calls() > 0 {
            assert_eq!(
                interp.scalar_assertions().1,
                1,
                "expected a sampled mask test"
            );
            break;
        }
        assert!(
            t < 100000 && std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    assert!(sim.drain_runtime_events().is_empty());
    let delayed = sim.signal("delayed");
    let checkpoint = sim.checkpoint().unwrap();
    for value in [0u8, 1] {
        sim.simulator.set_four_state(data, value.into(), 1u8.into());
        sim.run_until(t + 2).unwrap();
        assert_eq!(sim.get_four_state(delayed), (value.into(), 1u8.into()));
        assert!(sim.drain_runtime_events().is_empty());
        sim.simulator.set(data, 0x55u8);
        sim.run_until(t + 6).unwrap();
        let events = sim.drain_runtime_events();
        let [RuntimeEvent::Report(report)] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(report.time, Some(t + 3));
        assert_eq!(report.severity, crate::Severity::Error);
        assert_eq!(
            report.assertion.as_ref().unwrap().label.as_deref(),
            Some("known_data")
        );
        sim.restore(&checkpoint).unwrap();
    }
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_ready_groups_stop_at_reports_and_writers() {
    let mut source = String::from(
        "`timescale 1ns/1ns
        module Top(input logic cold, input bit fail, output bit seen);
          bit clk, pulse;
          always #1 clk = ~clk;
          always @(posedge pulse) seen = ~seen; ",
    );
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..72 {
        if i == 9 {
            // The pulse is over before the end of this ready word.
            source.push_str("always @(posedge clk) pulse = 1; ");
        }
        if i == 12 {
            source.push_str("always @(posedge clk) pulse = 0; ");
        }
        let check = match i {
            3 | 11 | 65 => "fail === 1'b0",
            61 => "!fail",
            _ => "!cold",
        };
        source.push_str(&format!(
            "check_{i}: assert property (@(posedge clk) {check}) else $error(\"failed {i}\"); "
        ));
    }
    source.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("ready_groups.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    sim.simulator.set(sim.signal("cold"), 0u8);
    reference.simulator.set(reference.signal("cold"), 0u8);
    let grouped = |sim: &crate::Simulation<TieredBackend>| {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler");
        };
        (interp.scalar_assertions().0, interp.grouped_calls())
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut time = 0u64;
    while grouped(&sim).0 != 72 || grouped(&sim).1 < 72 {
        time += 8;
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        assert!(
            time < 100000 && std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    assert!(sim.drain_runtime_events().is_empty());
    assert!(reference.drain_runtime_events().is_empty());
    let saved = sim.checkpoint().unwrap();
    let plain = reference.checkpoint().unwrap();
    for _ in 0..2 {
        sim.simulator.set(sim.signal("fail"), 1u8);
        reference.simulator.set(reference.signal("fail"), 1u8);
        let before = grouped(&sim).1;
        let seen: u8 = sim.simulator.get_as(sim.signal("seen"));
        sim.run_until(time + 2).unwrap();
        reference.run_until(time + 2).unwrap();
        assert!(grouped(&sim).1 > before + 72);
        let actual: u8 = sim.simulator.get_as(sim.signal("seen"));
        assert_ne!(seen, actual);
        assert_eq!(
            actual,
            reference.simulator.get_as::<u8>(reference.signal("seen"))
        );
        let events = sim.drain_runtime_events();
        assert_eq!(events.len(), 4);
        assert_eq!(events, reference.drain_runtime_events());
        sim.restore(&saved).unwrap();
        reference.restore(&plain).unwrap();
    }
    // Logical negation of X or Z also produces an unknown. The
    // conversion in the assertion predicate maps either result to zero.
    for bit in [0u8, 1u8] {
        sim.simulator
            .set_four_state(sim.signal("cold"), bit.into(), 1u8.into());
        reference
            .simulator
            .set_four_state(reference.signal("cold"), bit.into(), 1u8.into());
        sim.run_until(time + 2).unwrap();
        reference.run_until(time + 2).unwrap();
        let events = sim.drain_runtime_events();
        assert_eq!(events.len(), 68);
        assert_eq!(events, reference.drain_runtime_events());
        sim.restore(&saved).unwrap();
        reference.restore(&plain).unwrap();
    }
}

#[test]
fn direct_sparse_nba_loop_preserves_element_bounds_on_both_sides() {
    let src = "`timescale 1ns/1ns
        module Top;
          bit clk;
          integer i;
          logic [7:0] q [0:1], d [0:1];
          logic [7:0] r;
          wire [7:0] first = q[0], next_word = q[1];
          always @(posedge clk or negedge clk) begin
            for(i=6;i<8;i=i+1) q[0][i +: 2] <= 2'b11;
            for(i=6;i<8;i=i+1) r[i] <= ^d[0][i +: 2];
          end
          initial begin
            q[0] = 0; q[1] = 0;
            d[0] = 8'h40; d[1] = 8'h01; r = 0;
            #1 clk = 1;
          end
        endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("nba_array.sv"))], "Top")
            .four_state(true)
    };
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulation<B>) {
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("first")), 0xc0u8.into());
        assert_eq!(sim.get(sim.signal("next_word")), 0u8.into());
        assert_eq!(
            sim.get_four_state(sim.signal("r")),
            (0xc0u8.into(), 0x80u8.into())
        );
    }
    check(make().build_interpreter().unwrap());
    check(make().build_tiered().unwrap());
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_nba_loop_keeps_positions_order_and_budget() {
    check_sparse_nba_loop(false, false);
    check_sparse_nba_loop(true, false);
}

#[test]
#[cfg(target_arch = "x86_64")]
fn direct_sparse_nba_loop_stages_fixed_sites_and_preserves_the_budget() {
    check_sparse_nba_loop(true, true);
}
#[cfg(target_arch = "x86_64")]
fn check_sparse_nba_loop(warmup: bool, fixed: bool) {
    let bound = if fixed { "8" } else { "limit" };
    let mut source = format!(
        "`timescale 1ns/1ns
        module Top(input logic cold, input integer limit, input logic [7:0] d, output logic [7:0] q);
          bit clk;
          integer i;
          bit first;
          always #1 clk = ~clk;
          always @(clk) first = cold;
          always @(posedge clk) begin
            for (i = 0; i < {bound}; i = i + 1) begin
              if (d[i]) q[i] <= ~d[i];
              else q[i] <= d[i];
            end
            q[2:1] <= d[2:1];
          end ",
    );
    if warmup {
        // A clocked domain enables the startup worker. The dynamic
        // loop still has to suspend repeatedly at the same NBA sites.
        source.push_str("logic seen; always_ff @(posedge clk) seen <= cold; ");
    }
    for i in 0..4096 {
        source.push_str(&format!("wire w{i} = ~cold;"));
    }
    for i in 0..64 {
        source.push_str(&format!(
            "bit r{i}; initial begin @(posedge cold); r{i}=1; end "
        ));
    }
    source.push_str("endmodule");
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("nba_loop.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    if warmup {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler")
        };
        interp.wait_for_warmup();
    }
    let mut reference = make().build_interpreter().unwrap();
    sim.simulator.set(sim.signal("limit"), 8u32);
    reference.simulator.set(reference.signal("limit"), 8u32);
    let calls = |sim: &crate::Simulation<TieredBackend>| {
        let Phase::Interpreting(Some(interp)) = &sim.simulator.backend.phase else {
            panic!("expected sparse scheduler");
        };
        if fixed {
            interp.staged_calls()
        } else {
            interp.nba_resumptions()
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut time = 0u64;
    if warmup && !fixed {
        time = 2;
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        assert_eq!(calls(&sim), 9);
    }
    let per_edge = if fixed { 1 } else { 9 };
    while calls(&sim) < per_edge {
        time += 8;
        sim.run_until(time).unwrap();
        reference.run_until(time).unwrap();
        assert!(
            time < 100000 && std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    let saved = sim.checkpoint().unwrap();
    let plain = reference.checkpoint().unwrap();

    for (data, mask) in [(0x3cu8, 0u8), (0xa5, 0xf0), (0, 0x0f), (0xff, 0x55)] {
        let before = calls(&sim);
        sim.simulator
            .set_four_state(sim.signal("d"), data.into(), mask.into());
        reference
            .simulator
            .set_four_state(reference.signal("d"), data.into(), mask.into());
        sim.run_until(time + 2).unwrap();
        reference.run_until(time + 2).unwrap();
        assert_eq!(calls(&sim), before + per_edge);
        assert_eq!(
            sim.get_four_state(sim.signal("q")),
            reference.get_four_state(reference.signal("q"))
        );
        assert_eq!(sim.simulator.get_as::<u32>(sim.signal("i")), 8);
        sim.restore(&saved).unwrap();
        reference.restore(&plain).unwrap();
    }
    // Both forms must stop at the same return as the interpreter
    // when there is insufficient budget to stage a whole iteration.
    sim.state.set_slot_budgets(1024, 4);
    reference.state.set_slot_budgets(1024, 4);
    let before = calls(&sim);
    let error = sim.run_until(time + 2).unwrap_err();
    let expected = reference.run_until(time + 2).unwrap_err();
    assert_eq!(error.to_string(), expected.to_string());
    if fixed {
        assert_eq!(calls(&sim), before);
    } else {
        assert!(calls(&sim) > before && calls(&sim) <= before + 4);
    }
    assert_eq!(
        sim.get_four_state(sim.signal("i")),
        reference.get_four_state(reference.signal("i"))
    );
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn direct_root_reinitializes_private_cells_across_suspension_and_restore() {
    let source = "`timescale 1ns/1ns
    module Top(output logic [8:0] q);
        bit clk;
        always #2 clk=~clk;
        always @(posedge clk) begin
            automatic logic [8:0] tmp=9'h107;
            if ($test$plusargs(\"invert\")) tmp=~tmp;
            #1 q=tmp;
            tmp=0;
        end
    endmodule";
    let build = |s: &str| {
        crate::Simulation::from_sv_sources(
            vec![(s, std::path::Path::new("static_cells.sv"))],
            "Top",
        )
        .four_state(true)
        .plusargs(["+invert"])
        .build_tiered()
        .unwrap()
    };
    let mut sim = build(source);
    let schema = &sim.simulator.program.runtime_schema;
    let id = schema.host_request_sites[0].process.index();
    assert!(
        schema.process_frames[id].is_none(),
        "a single root owns this local across delays"
    );
    let q = sim.signal("q");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut end = 0;
    while sim.scheduler_stats().compiled_slots < 64 {
        end += 4;
        sim.run_until(end).unwrap();
        assert_eq!(sim.get_four_state(q), (0xf8u8.into(), 0u8.into()));
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            sim.hotspot_stats()
        );
    }
    // Save between the host request and the delayed read. Both the live
    // value and the next iteration's fresh initialization must survive.
    sim.run_until(end + 2).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        for offset in [4, 8] {
            sim.run_until(end + offset).unwrap();
            assert_eq!(sim.get_four_state(q), (0xf8u8.into(), 0u8.into()));
        }
        sim.restore(&saved).unwrap();
    }
    assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);

    // A local whose initializer reads current state still uses a cell.
    let dynamic = build(&source.replace("tmp=9'h107", "tmp=q"));
    let schema = &dynamic.simulator.program.runtime_schema;
    let id = schema.host_request_sites[0].process.index();
    assert!(schema.process_frames[id].is_some());
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn overlapping_task_callers_keep_separate_suspended_cells() {
    let source = "`timescale 1ns/1ns
        module Top(output logic [7:0] first, second);
            bit clk;
            always #2 clk = ~clk;
            task automatic hold(input int v);
                logic [7:0] tmp = 8'h40;
                tmp = tmp + v;
                #1;
                if (v == 1) first = tmp;
                else second = tmp;
            endtask
            always @(posedge clk) hold(1);
            always @(posedge clk) hold(2);
        endmodule";
    // Both roots see the same addresses for the automatic task. The
    // second variant has one caller whose argument needs a frame anyway.
    for actual in ["2", "clk ? 2 : 3"] {
        let text = source.replace("hold(2)", &format!("hold({actual})"));
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(text.as_str(), std::path::Path::new("overlap.sv"))],
            "Top",
        )
        .four_state(true)
        .build_tiered()
        .unwrap();
        let (first, second) = (sim.signal("first"), sim.signal("second"));
        sim.run_until(2).unwrap();
        let saved = sim.checkpoint().unwrap();
        for _ in 0..2 {
            for time in [4, 8] {
                sim.run_until(time).unwrap();
                assert_eq!(
                    sim.get_four_state(first),
                    (0x41u8.into(), 0u8.into()),
                    "{actual}"
                );
                assert_eq!(
                    sim.get_four_state(second),
                    (0x42u8.into(), 0u8.into()),
                    "{actual}"
                );
            }
            sim.restore(&saved).unwrap();
        }
        let frames = &sim.simulator.program.runtime_schema.process_frames;
        assert_eq!(
            frames
                .iter()
                .flatten()
                .filter(|frame| !frame.locals.is_empty())
                .count(),
            2
        );
    }
}
