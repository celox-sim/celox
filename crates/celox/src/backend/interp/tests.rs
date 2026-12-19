use super::*;

mod timed_direct;
mod veryl_direct;

#[test]
fn packed_plane_reads_ignore_padding_at_word_boundaries() {
    for width in [
        0usize, 1, 7, 8, 12, 63, 64, 65, 71, 121, 127, 128, 129, 142, 284, 512, 1025,
    ] {
        for offset in 0..8 {
            let len = (offset + width).div_ceil(8);
            let mixed = (0..len)
                .map(|i| (i as u8).wrapping_mul(157) ^ 0xf1)
                .collect::<Vec<_>>();
            for bytes in [vec![0; len], vec![0xff; len], mixed] {
                let expected = (BigUint::from_bytes_le(&bytes) >> offset) & low_mask(width);
                assert_eq!(
                    unpack_bits(&bytes, offset, width),
                    expected,
                    "{width} bits at {offset}"
                );
            }
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_feedback_compares_all_words_and_both_logic_planes() {
    let source = "module Top(input logic invert, input logic [128:0] d,
        output wire [128:0] a, b, output wire changed);
        bit ready;
        initial begin @(posedge invert); ready = 1; end
        assign a = invert ? ~b : d;
        assign b = a;
        assign changed = a !== b;
    endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("wide_feedback.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let invert = sim.signal("invert");
    let input = sim.signal("d");
    let outputs = [sim.signal("a"), sim.signal("b")];
    let changed = sim.signal("changed");
    sim.simulator.set(invert, 0u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(input, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!(stats.failed_entries, 0);
            assert_eq!(stats.rejected_entries, 0);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb),
        "wide feedback must have no runtime callback"
    );
    let high = BigUint::from(1u8) << 128usize;
    let zero = BigUint::default();
    for (value, mask) in [
        (&zero, &zero),
        (&zero, &high),
        (&high, &high),
        (&high, &zero),
        (&zero, &zero),
    ] {
        sim.simulator
            .set_four_state(input, value.clone(), mask.clone());
        sim.simulator.eval_comb().unwrap();
        for signal in outputs {
            assert_eq!(sim.get_four_state(signal), (value.clone(), mask.clone()));
        }
        assert_eq!(sim.get_four_state(changed), (zero.clone(), zero.clone()));
    }
    sim.simulator.set(invert, 1u8);
    assert_eq!(
        sim.simulator.eval_comb(),
        Err(SimulatorErrorCode::DetectedTrueLoop)
    );
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_scheduler_settles_wide_feedback_before_downstream_observers() {
    let source = "`timescale 1ns/1ns
        module Top(output wire [2:0] y);
            bit select;
            always #5 select = ~select;
            wire [128:0] a, b;
            assign a = select ? b : 129'd0;
            assign b = select ? {1'b1,128'd0} : a;
            assign y = {a[128], b[128], a !== b};
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("scheduled_feedback.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let y = sim.signal("y");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for n in 1.. {
        sim.run_until(5 * n + 1).unwrap();
        let expected = 6 * (n % 2);
        assert_eq!(sim.get_four_state(y), (expected.into(), 0u8.into()));
        let stats = sim.scheduler_stats();
        if stats.compiled_slots >= 128 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{stats:?} {:?}",
            sim.hotspot_stats()
        );
    }
    assert!(sim.simulator.backend.is_direct());
    let stats = sim.hotspot_stats().unwrap();
    assert_eq!(stats.failed_entries, 0);
    assert_eq!(stats.rejected_entries, 0);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn counted_comb_loops_keep_four_state_control_and_progress_in_native_code() {
    let source = "module Top(input bit clk,input logic [31:0] d,
        input integer start, output logic [31:0] q);
        bit ready;
        initial begin @(posedge clk); ready = 1; end
        always_comb begin
            q = d;
            for (integer i = start; i < 32; i = i + 1) begin
                q = {q[30:0], q[31] ^ q[22] ^ q[1] ^ q[0]};
            end
        end
    endmodule";
    let build = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("counted.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = build().build_tiered().unwrap();
    let d = sim.signal("d");
    let start = sim.signal("start");
    let q = sim.signal("q");
    sim.simulator.set(start, 29u32);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(d, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!(stats.failed_entries, 0);
            assert_eq!(stats.rejected_entries, 0);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb),
        "the constant step proves progress without a per-iteration service"
    );
    let mut reference = build().build_interpreter().unwrap();
    for (first, xz) in [
        (32u32, 0u32),
        (31, 0),
        (12, 0),
        (3, 1),
        (2, 1),
        (0, 0),
        (u32::MAX, 0),
    ] {
        for (bits, mask) in [(0xa54260ebu32, 0u32), (0x8f, 0x8000000f)] {
            sim.simulator.set_four_state(start, first.into(), xz.into());
            sim.simulator.set_four_state(d, bits.into(), mask.into());
            sim.simulator.eval_comb().unwrap();
            reference
                .simulator
                .set_four_state(reference.signal("start"), first.into(), xz.into());
            reference
                .simulator
                .set_four_state(reference.signal("d"), bits.into(), mask.into());
            reference.simulator.eval_comb().unwrap();
            let got = sim.get_four_state(q);
            assert_eq!(got, reference.get_four_state(reference.signal("q")));
            if first == 32 || xz != 0 {
                assert_eq!(got, (bits.into(), mask.into()));
            }
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_counted_loop_keeps_progress_check_when_body_invalidates_index() {
    let source =
        "module Top(input bit clk, input bit stall, input integer start, output logic [31:0] q);
        bit ready;
        initial begin @(posedge clk); ready = 1; end
        always_comb begin
            q = 0;
            for (integer i = start; i < 32; i = i + 1) begin
                q = i;
                if (stall) i = 'x;
            end
        end
    endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("counted-stall.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let start = sim.signal("start");
    let q = sim.signal("q");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (23u32..32).cycle() {
        sim.simulator.set(start, i);
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get(q), 31u8.into());
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    // The index was known on entry. Assigning X makes i + 1 unchanged.
    sim.simulator.set(sim.signal("stall"), 1u8);
    let error = sim.simulator.eval_comb().unwrap_err().to_string();
    assert!(error.contains("Non-progressing for loop"), "{error}");
}

#[cfg(hotspot_jit)]
#[test]
fn hotspot_block_frames_preserve_values_across_native_and_interpreted_branches() {
    let mut source = String::from(
        "module Top(input logic [129:0] d, a, input logic sel, output logic [129:0] q); always_comb begin logic [129:0] v; v = d;\n",
    );
    for shift in 0..24 {
        source.push_str(&format!("v = (v ^ a) + (d << {shift});\n"));
    }
    source.push_str("if (sel) q = v; else q = (v | a) ^ d; end endmodule");
    let build = || {
        crate::Simulator::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("region.sv"))],
            "Top",
        )
        .four_state(true)
        .opt_level(crate::OptLevel::O0)
        // The region compiler under test consumes SIR block frames.
        .transform_sir(|_| {})
        .build_interpreter()
        .unwrap()
    };
    let mut mixed = build();
    let mut reference = build();
    let options = SimulatorOptions {
        four_state: true,
        ..Default::default()
    };
    mixed.backend.enable_hotspots(&options).unwrap();
    // Force the oversized-group path on this small fixture. The same
    // admission path is used when a real group exceeds the compile budget.
    let runtime = mixed.backend.hotspots.as_mut().unwrap();
    runtime.begin(EntryKey::Comb);
    let mut oversized = usize::MAX;
    runtime.collect(
        EntryKey::Comb,
        &mut Some(Vec::new()),
        &mixed.backend.eval_comb_units[0].unit,
        &mut oversized,
    );
    assert!(runtime.has_regions(EntryKey::Comb));
    let (d, a, sel, q) = (
        mixed.signal("d"),
        mixed.signal("a"),
        mixed.signal("sel"),
        mixed.signal("q"),
    );
    let (rd, ra, rs, rq) = (
        reference.signal("d"),
        reference.signal("a"),
        reference.signal("sel"),
        reference.signal("q"),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut iteration = 0u32;
    loop {
        let value = (BigUint::from(1u8) << 129usize) | BigUint::from(iteration + 1);
        let mask = if iteration.is_multiple_of(3) {
            BigUint::from(1u8) << 128usize
        } else {
            BigUint::default()
        };
        mixed
            .modify(|io| {
                io.set_four_state(d, value.clone(), mask.clone());
                io.set_four_state(a, (iteration + 7).into(), (iteration & 1).into());
                io.set(sel, (iteration & 1) as u8);
            })
            .unwrap();
        reference
            .modify(|io| {
                io.set_four_state(rd, value, mask);
                io.set_four_state(ra, (iteration + 7).into(), (iteration & 1).into());
                io.set(rs, (iteration & 1) as u8);
            })
            .unwrap();
        assert_eq!(
            mixed.get_four_state(q),
            reference.get_four_state(rq),
            "iteration={iteration}"
        );
        let stats = mixed.backend.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries, 0, "{stats:?}");
        if stats.compiled_block_calls >= 64 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no block publication: {stats:?}"
        );
        iteration += 1;
        std::thread::yield_now();
    }
}

#[cfg(hotspot_jit)]
#[test]
fn hotspot_split_groups_share_pending_writes_and_trigger_snapshots() {
    const SOURCE: &str = r#"`timescale 1ns/1ns
module Top;
  logic clk = 0, en = 0;
  logic gclk;
  logic [129:0] q = 0, g = 0;
  logic [7:0] seen = 0;
  logic [7:0] mem [0:1023];
  wire [7:0] m = mem[3];
  assign gclk = clk & en;
  always #5 clk = ~clk;
  always #37 en = ~en;
  always_ff @(posedge clk) begin
    q <= {2'bxz, q[127:0] + 128'd1};
    mem[q[5:0]] <= q[7:0];
  end
  always_ff @(posedge gclk) g <= {q[129:128], g[127:0] + q[127:0]};
  always @(posedge gclk) seen = seen + 8'd1;
endmodule
"#;
    let build = || {
        crate::Simulation::from_sv_sources(vec![(SOURCE, std::path::Path::new("mixed.sv"))], "Top")
            .four_state(true)
    };
    for (native_eval, native_apply) in [(true, false), (false, true), (true, true)] {
        let mut reference = build().build_interpreter().unwrap();
        assert!(reference.simulator.backend.is_direct());
        let mut mixed = build().build_sir_interpreter().unwrap();
        let options = SimulatorOptions {
            four_state: true,
            emit_triggers: true,
            ..Default::default()
        };
        let backend = &mut mixed.simulator.backend;
        backend.enable_hotspots(&options).unwrap();
        let mut runtime = backend.hotspots.take().unwrap();
        let mut jobs = Vec::new();
        for (&addr, update) in &backend.updates {
            for (enabled, at, key) in [
                (
                    native_eval,
                    UpdateEntry::Sample,
                    EntryKey::EvalOnly as fn(_) -> _,
                ),
                (native_apply, UpdateEntry::Publish, EntryKey::Apply),
            ] {
                if enabled && let Some(group) = update.entry(at) {
                    jobs.push((
                        key(backend.handles[&addr].entry(at).unwrap().id()),
                        group
                            .units
                            .iter()
                            .map(|prepared| prepared.unit.as_ref().clone())
                            .collect(),
                    ));
                }
            }
        }
        assert!(!jobs.is_empty());
        // Publish each selected group before driving the design. Poll
        // through an absent entry so setup executes no simulation effects.
        for (key, units) in jobs {
            let count = runtime.stats().compiled_entries;
            runtime.begin(key);
            runtime.finish(key, None, Some(units));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while runtime.stats().compiled_entries == count {
                assert!(
                    runtime
                        .try_run(EntryKey::Process(usize::MAX), backend.memory.as_mut_slice())
                        .is_none()
                );
                assert_eq!(runtime.stats().failed_entries, 0, "{key:?}");
                assert!(std::time::Instant::now() < deadline, "{key:?}");
                std::thread::yield_now();
            }
        }
        // Hold this exact mixed configuration throughout the comparison.
        runtime.cancel();
        backend.hotspots = Some(runtime);
        for time in (0..1000).step_by(3) {
            mixed.run_until(time).unwrap();
            reference.run_until(time).unwrap();
            for name in ["q", "g", "seen", "m"] {
                assert_eq!(
                    mixed.get_four_state(mixed.signal(name)),
                    reference.get_four_state(reference.signal(name)),
                    "time={time}, signal={name}, native_eval={native_eval}, native_apply={native_apply}"
                );
            }
        }
        assert!(
            mixed
                .simulator
                .backend
                .hotspot_stats()
                .unwrap()
                .compiled_calls
                > 0
        );
    }
}

#[test]
fn snapshots_the_triggers_of_called_functions() {
    let addr = |var| RegionedAbsoluteAddrBase {
        region: STABLE_REGION,
        instance_id: crate::ir::InstanceId(0),
        var_id: celox_design::StateObjectId(var),
    };
    let call = celox_sir::SIRInstruction::Call {
        function: FunctionId(0),
        frame: celox_sir::RegisterId(0),
        args: Vec::new(),
        outputs: Vec::new(),
        dst: None,
        effects: Arc::new(celox_sir::CallEffects {
            writes: vec![addr(3)],
            triggers: vec![addr(3)],
            ..Default::default()
        }),
    };
    let unit = ExecutionUnit {
        entry_block_id: celox_sir::BlockId(0),
        blocks: [(
            celox_sir::BlockId(0),
            celox_sir::BasicBlock {
                id: celox_sir::BlockId(0),
                params: Vec::new(),
                instructions: vec![call],
                terminator: celox_sir::SIRTerminator::Return,
            },
        )]
        .into_iter()
        .collect(),
        register_map: Default::default(),
    };
    assert_eq!(
        collect_trigger_addrs(&[unit]),
        [(addr(3).absolute_addr(), STABLE_REGION)]
    );
}

#[test]
fn frames_keep_slot_planes_apart_in_each_frame() {
    let addr = |var| RegionedAbsoluteAddrBase {
        region: FRAME_REGION,
        instance_id: crate::ir::InstanceId(0),
        var_id: celox_design::StateObjectId(var),
    };
    // A 4-state 12-bit slot at byte 1 of each 8-byte frame.
    let slot = FrameSlot {
        addr: addr(0),
        offset: 1,
        width: 12,
        four_state: true,
        handle: false,
        element_width: None,
    };
    let slots = [(slot.addr, slot.clone())].into_iter().collect();
    let mut stack = vec![0xffu8; 16];
    let mut frames = Frames {
        functions: &[],
        slots: &slots,
        bases: vec![0],
    };
    let whole = SIROffset::Static(0);
    fn at(offset: &SIROffset) -> ResolvedAccess<'_> {
        ResolvedAccess {
            offset,
            dynamics: [None, None],
        }
    }
    let value = SIRValue::new_four_state(BigUint::from(0xabcu32), BigUint::from(0x00fu32));
    frames
        .store(&mut stack, &slot.addr, &at(&whole), 12, &value)
        .unwrap();
    frames.bases.push(8);
    frames
        .store(
            &mut stack,
            &slot.addr,
            &at(&whole),
            12,
            &SIRValue::new(BigUint::from(1u8)),
        )
        .unwrap();
    // Bits 4..8 of the inner frame's slot.
    let upper = SIROffset::Static(4);
    assert_eq!(
        frames.load(&stack, &slot.addr, &at(&upper), 4).unwrap(),
        SIRValue::new_four_state(BigUint::zero(), BigUint::zero())
    );
    frames.bases.pop();
    assert_eq!(
        frames.load(&stack, &slot.addr, &at(&whole), 12).unwrap(),
        value
    );
    // An access past the slot fails instead of reaching its neighbours.
    let past = SIROffset::Static(8);
    assert!(frames.load(&stack, &slot.addr, &at(&past), 8).is_err());
    assert!(
        frames
            .store(&mut stack, &slot.addr, &at(&past), 8, &value)
            .is_err()
    );
    // The bytes around the slot's planes keep their contents, and the bits
    // of a plane past the slot's width are zero, as generated code reads
    // them.
    assert_eq!(stack[0], 0xff);
    assert_eq!(stack[5], 0xff);
    assert_eq!(stack[2] >> 4, 0);
    assert_eq!(stack[4] >> 4, 0);
}

#[test]
fn narrow_packed_access_matches_biguint_reference() {
    const WIDTHS: &[usize] = &[1, 7, 8, 31, 32, 63, 64];
    const VALUES: &[u64] = &[0, 1, 0x55, 0xdead_beef, u64::MAX];

    for bit_offset in 0..16 {
        for &bits in WIDTHS {
            let shift = bit_offset % 8;
            let byte_len = (shift + bits).div_ceil(8);
            let start = bit_offset / 8;
            for &value in VALUES {
                let original: Vec<u8> = (0..16)
                    .map(|index| (index as u8).wrapping_mul(37).wrapping_add(11))
                    .collect();
                let mut actual = original.clone();
                pack_u64(&mut actual[start..start + byte_len], shift, bits, value);

                let mut expected = BigUint::from_bytes_le(&original);
                let field_mask = low_mask(bits) << bit_offset;
                expected &= low_mask(original.len() * 8) ^ &field_mask;
                expected |= (BigUint::from(value) & low_mask(bits)) << bit_offset;
                let mut expected_bytes = expected.to_bytes_le();
                expected_bytes.resize(original.len(), 0);
                assert_eq!(actual, expected_bytes);

                let loaded = unpack_u64(&actual[start..start + byte_len], shift, bits);
                assert_eq!(loaded, value & narrow_mask(bits));
            }
        }
    }
}

#[test]
fn trigger_addrs_iterate_the_union_in_order() {
    let addr = |id: u32| AbsoluteAddr {
        instance_id: celox_design::InstanceId(0),
        var_id: celox_design::StateObjectId(id),
    };
    let lists: [&[u32]; 5] = [&[], &[1], &[1, 4, 9], &[2, 4, 7, 9, 11], &[0, 3, 11]];
    for first in lists {
        for second in lists {
            for region in [0, 1] {
                let entries = |ids: &[u32]| -> Vec<(AbsoluteAddr, u32)> {
                    ids.iter().map(|&id| (addr(id), region)).collect()
                };
                let (first, second) = (entries(first), entries(second));
                let mut expected: Vec<_> = first.iter().chain(&second).copied().collect();
                expected.sort_unstable();
                expected.dedup();
                let addrs = TriggerAddrs {
                    first: &first,
                    second: &second,
                };
                assert_eq!(addrs.iter().collect::<Vec<_>>(), expected);
            }
        }
    }
}

/// Clocks sharing one combinational program each run it before their
/// flip-flops in a combined tick, as the default compiled backend does.
#[test]
fn combined_ticks_of_several_clocks_match_the_compiled_backend() {
    const CODE: &str = r#"
module Top (
    clk_a: input 'a clock,
    clk_b: input 'b clock,
    clk_c: input 'c clock,
    din: input 'a logic<8>,
    qa: output 'a logic<8>,
    qb: output 'b logic<8>,
    qc: output 'c logic<8>,
) {
    var x: 'a logic<8>;
    assign x = din ^ qa;
    always_ff (clk_a) {
        qa = x + 1;
    }
    unsafe (cdc) {
        always_ff (clk_b) {
            qb = qa + x;
        }
        always_ff (clk_c) {
            qc = qb ^ x;
        }
    }
}
"#;
    fn run<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) -> Vec<BigUint> {
        let clocks = [sim.event("clk_a"), sim.event("clk_b"), sim.event("clk_c")];
        let din = sim.signal("din");
        let outputs = [sim.signal("qa"), sim.signal("qb"), sim.signal("qc")];
        let mut seen = Vec::new();
        for step in 0..60u64 {
            let value = (step * 37 + 11) as u8;
            sim.modify(|io| io.set(din, value)).unwrap();
            sim.tick_deferred_comb(clocks[(step * 7 % 3) as usize])
                .unwrap();
            if step % 4 == 0 {
                sim.tick_deferred_comb(clocks[((step + 1) % 3) as usize])
                    .unwrap();
            }
            for output in outputs {
                seen.push(sim.get(output));
            }
        }
        seen
    }
    let builder = || crate::Simulator::builder(CODE, "Top");
    let interpreted = builder().build_interpreter().unwrap();
    assert_eq!(
        interpreted
            .backend
            .handles
            .values()
            .filter(|e| e.entry(UpdateEntry::Transition).is_some())
            .count(),
        3
    );
    assert_eq!(run(interpreted), run(builder().build().unwrap()));
}

/// A testbench schedules its flip-flops in separate eval and apply
/// groups. Those groups snapshot only the trigger addresses their own
/// units store, not the combinational ones, and trigger the same
/// edges as the default compiled backend.
#[test]
fn split_groups_snapshot_only_their_own_trigger_addresses() {
    const SOURCE: &str = "`timescale 1ns/1ns
module Top;
  logic clk = 0, en = 0;
  logic gclk;
  logic [7:0] q = 0, g = 0, seen = 0;
  assign gclk = clk & en;
  always #5 clk = ~clk;
  always_ff @(posedge clk) q <= q + 8'd1;
  always_ff @(posedge gclk) g <= g + q;
  always @(posedge gclk) seen = seen + 8'd1;
  initial begin
    #23 en = 1;
    #40 en = 0;
    #20 en = 1;
  end
endmodule
";
    let path = std::path::Path::new("top.sv");
    let build = || crate::Simulation::from_sv_sources(vec![(SOURCE, path)], "Top");
    let mut direct = build().build_interpreter().unwrap();
    assert!(direct.simulator.backend.is_direct());
    let mut interpreted = build().build_sir_interpreter().unwrap();
    let mut compiled = build().build().unwrap();
    let backend = &interpreted.simulator.backend;
    assert!(backend.emit_triggers);
    assert!(!backend.comb_trigger_addrs.is_empty());
    assert!(
        backend
            .updates
            .values()
            .any(|e| e.entry(UpdateEntry::Publish).is_some())
    );
    for group in backend.updates.values().flat_map(|event| {
        [UpdateEntry::Sample, UpdateEntry::Publish]
            .into_iter()
            .filter_map(|at| event.entry(at))
    }) {
        for addr in &group.trigger_addrs {
            assert!(backend.comb_trigger_addrs.binary_search(addr).is_err());
        }
    }
    let mut values = Vec::new();
    for time in (0..200).step_by(3) {
        direct.run_until(time).unwrap();
        interpreted.run_until(time).unwrap();
        compiled.run_until(time).unwrap();
        for name in ["q", "g", "seen"] {
            let (a, b) = (interpreted.signal(name), compiled.signal(name));
            assert_eq!(
                direct.get(direct.signal(name)),
                compiled.get(b),
                "{name} at {time}"
            );
            values.push((time, name, interpreted.get(a), compiled.get(b)));
        }
    }
    let seen = interpreted.signal("seen");
    assert!(interpreted.get(seen) > BigUint::from(3u8));
    for (time, name, interpreted, compiled) in values {
        assert_eq!(interpreted, compiled, "{name} at {time}");
    }
}

/// The frames of an image's call stack and its call depth are bytes of the
/// one view of the image the machine has, where generated code finds them.
#[test]
fn image_frames_live_in_the_image() {
    let addr = RegionedAbsoluteAddrBase {
        region: FRAME_REGION,
        instance_id: crate::ir::InstanceId(0),
        var_id: celox_design::StateObjectId(0),
    };
    let slot = FrameSlot {
        addr,
        offset: 0,
        width: 16,
        four_state: false,
        handle: false,
        element_width: None,
    };
    let slots = [(slot.addr, slot.clone())].into_iter().collect();
    // The depth at byte 8, the 16 bytes of frames at byte 16.
    let mut memory = vec![0u64; 5];
    let mut stack = FrameStack::Image {
        base: 16,
        size: 16,
        depth: 8,
    };
    let mut frames = Frames {
        functions: &[],
        slots: &slots,
        bases: Vec::new(),
    };
    let whole = SIROffset::Static(0);
    let access = ResolvedAccess {
        offset: &whole,
        dynamics: [None, None],
    };
    for (base, value) in [(0usize, 0x1234u32), (8, 0x5678)] {
        stack.enter(&mut memory, base + 8).unwrap();
        frames.bases.push(base);
        frames
            .store(
                stack.bytes(&mut memory),
                &addr,
                &access,
                16,
                &SIRValue::new(BigUint::from(value)),
            )
            .unwrap();
    }
    assert_eq!(memory[1], 2, "two calls deep");
    assert_eq!(memory[2], 0x1234);
    assert_eq!(memory[3], 0x5678);
    assert!(stack.enter(&mut memory, 17).is_err(), "past the stack");
    frames.bases.pop();
    stack.leave(&mut memory);
    assert_eq!(
        frames
            .load(stack.bytes(&mut memory), &addr, &access, 16)
            .unwrap(),
        SIRValue::new(BigUint::from(0x1234u32))
    );
    frames.bases.pop();
    stack.leave(&mut memory);
    assert_eq!(memory[1], 0);
    memory[1] = celox_sir::MAX_CALL_DEPTH as u64;
    assert!(stack.enter(&mut memory, 8).is_err(), "too deep");
}

#[test]
fn direct_veryl_samples_registers_before_publishing_and_settles_afterward() {
    let code = "module Top (clk: input clock, rst: input reset_async_low,
            a: output logic<8>, b: output logic<8>, y: output logic<8>) {
        always_ff {
            if_reset { a = 1; b = 2; }
            else { a = b + 1; b = a; }
        }
        assign y = a ^ b;
    }";
    for four_state in [false, true] {
        let mut sim = crate::Simulator::builder(code, "Top")
            .four_state(four_state)
            .build_interpreter()
            .unwrap();
        assert!(sim.backend.direct.is_some());
        assert!(sim.backend.eval_comb_units.is_empty() && sim.backend.updates.is_empty());
        let (clk, rst) = (sim.event("clk"), sim.signal("rst"));
        let (a, b, y) = (sim.signal("a"), sim.signal("b"), sim.signal("y"));
        sim.set(rst, 0u8);
        sim.tick(clk).unwrap();
        assert_eq!(sim.get_as::<u8>(y), 3);
        sim.set(rst, 1u8);
        sim.tick(clk).unwrap();
        assert_eq!(
            (
                sim.get_as::<u8>(a),
                sim.get_as::<u8>(b),
                sim.get_as::<u8>(y)
            ),
            (3, 1, 2)
        );
    }
}

#[test]
fn direct_sv_folds_replicated_initializers_with_the_runtime_cast_width() {
    let source = "module Top;
        logic [7:0] q = {8{1'b1}};
        logic [71:0] x = {70{1'bx}};
        logic [71:0] z = {70{1'bz}};
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("repeat_init.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    assert!(sim.simulator.backend.direct.is_some());
    sim.run_until(0).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("q")),
        (255u8.into(), 0u8.into())
    );
    let mask = (BigUint::from(1u8) << 70usize) - 1u8;
    assert_eq!(
        sim.get_four_state(sim.signal("x")),
        (mask.clone(), mask.clone())
    );
    assert_eq!(sim.get_four_state(sim.signal("z")), (0u8.into(), mask));
}

#[test]
fn bound_assignment_destinations_preserve_plane_offsets_and_adjacent_values() {
    // Keep enough distinct expression drivers to exercise the direct
    // assignment cache. A conditional transfers X and Z without changing
    // either plane when its condition is known.
    let mut source = String::from("module Top(input logic choose, input logic [63:0] data");
    for width in 1..=64 {
        source.push_str(&format!(", output wire [{}:0] q{width}", width - 1));
    }
    source.push_str(");");
    for width in 1..=64 {
        source.push_str(&format!(
            "assign q{width} = choose ? data[{}:0] : {width}'b0;\n",
            width - 1
        ));
    }
    source.push_str("endmodule");
    let mut sim = crate::Simulator::from_sv_sources(
        vec![(source.as_str(), std::path::Path::new("planes.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    assert!(sim.backend.direct.is_some());
    let choose = sim.signal("choose");
    let data = sim.signal("data");
    let bits = 0xf139_c5a2_000f_c96au64;
    let mask = 0xe56c_493d_aaa5_5a3du64;
    sim.set_four_state(data, bits.into(), mask.into());
    for select in [true, false, true] {
        sim.set(choose, u8::from(select));
        for width in 1..=64 {
            let keep = if select { u64::MAX >> (64 - width) } else { 0 };
            let target = sim.signal(&format!("q{width}"));
            assert_eq!(
                sim.get_four_state(target),
                ((bits & keep).into(), (mask & keep).into()),
                "width={width}"
            );
        }
    }
}

#[test]
fn direct_sv_replicates_both_planes_and_keeps_unsigned_padding() {
    let source = "module Top(input logic a, output wire [9:0] wide, output wire [7:0] parts);
        assign wide = {8{a}};
        assign parts[3:0] = {4{a}};
        assign parts[7:4] = 4'ha;
        endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("repeat.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let (a, wide, parts) = (sim.signal("a"), sim.signal("wide"), sim.signal("parts"));
    for (data, mask) in [(0u8, 0u8), (1, 0), (0, 1), (1, 1)] {
        sim.set_four_state(a, data.into(), mask.into());
        assert_eq!(
            sim.get_four_state(wide),
            ((255 * data).into(), (255 * mask).into())
        );
        assert_eq!(
            sim.get_four_state(parts),
            ((0xa0 | (15 * data)).into(), (15 * mask).into())
        );
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_container_elements_preserve_masks_and_ignore_unknown_keys() {
    let source = "`timescale 1ns/1ns
        module Top(input logic [7:0] key, input logic [12:0] data,
                   output logic [12:0] found, saved);
            logic [12:0] words[logic [7:0]];
            always #2 begin
                words[key] = data;
                found = words[key];
                saved = words[8'd3];
            end
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("elements.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let key = sim.signal("key");
    let data = sim.signal("data");
    let found = sim.signal("found");
    let saved = sim.signal("saved");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 1;
    sim.simulator.set(key, 3u8);
    sim.simulator.set(data, 15u8);
    // A heap-backed activation can have a dynamic frame. Check the
    // process entry itself, independently of scheduler promotion.
    while sim.hotspot_stats().unwrap().compiled_calls < 128 {
        time += 2;
        sim.run_until(time).unwrap();
        assert_eq!(sim.get(saved), 15u8.into());
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls > 0 {
            assert!(
                !sim.simulator
                    .backend
                    .interp_for_test()
                    .direct_needs_services(EntryKey::Process(0)),
                "the process must access its heap directly"
            );
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    let before = sim.hotspot_stats().unwrap().compiled_calls;
    let mut previous = (15u16, 0u16);
    for (i, invalid, bits, mask) in [
        (3u8, 0u8, 0x1805u16, 0x1003u16),
        (3, 4, 0, 0), // Z in the key
        (3, 1, 0, 0), // X in the key
        (0xff, 0, 0x0155, 0x01fe),
        (3, 0, 0x1abc, 0),
    ] {
        sim.simulator.set_four_state(key, i.into(), invalid.into());
        sim.simulator.set_four_state(data, bits.into(), mask.into());
        time += 2;
        sim.run_until(time).unwrap();
        let current = if invalid == 0 {
            (bits, mask)
        } else {
            (0x1fff, 0x1fff)
        };
        if invalid == 0 && i == 3 {
            previous = current;
        }
        assert_eq!(
            sim.get_four_state(found),
            (current.0.into(), current.1.into())
        );
        assert_eq!(
            sim.get_four_state(saved),
            (previous.0.into(), previous.1.into())
        );
    }
    let stats = sim.hotspot_stats().unwrap();
    assert!(stats.compiled_calls >= before + 5, "{stats:?}");
    assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_process_interns_string_literals_in_byte_order() {
    let source = r#"`timescale 1ns/1ns
        module Top(input bit [1:0] sel, output string text);
            always #2 begin
                if (sel == 0) text = "";
                else if (sel == 1) text = "abcdefgh";
                else if (sel == 2) text = "0123456789ABCDEFxyz";
                else text = "x\000yz";
            end
        endmodule"#;
    for four in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("literal.sv"))],
            "Top",
        )
        .four_state(four)
        .build_tiered()
        .unwrap();
        let sel = sim.signal("sel");
        let text = sim.signal("text");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut time = 1;
        sim.simulator.set(sel, 1u8);
        while sim.scheduler_stats().compiled_slots < 64 {
            time += 2;
            sim.run_until(time).unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls > 0 {
                assert!(
                    !sim.simulator
                        .backend
                        .interp_for_test()
                        .direct_needs_services(EntryKey::Process(0)),
                    "literal stores must use the process heap"
                );
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        let saved = sim.checkpoint().unwrap();
        for _ in 0..2 {
            let mut now = time;
            for (i, expected) in [
                (1u8, &b"abcdefgh"[..]),
                (0, b""),
                (2, b"0123456789ABCDEFxyz"),
                (3, b"xyz"),
                (2, b"0123456789ABCDEFxyz"),
            ] {
                sim.simulator.set(sel, i);
                now += 2;
                sim.run_until(now).unwrap();
                sim.modify(|io| assert_eq!(io.get_string(text), expected))
                    .unwrap();
            }
            sim.restore(&saved).unwrap();
            sim.modify(|io| assert_eq!(io.get_string(text), b"abcdefgh"))
                .unwrap();
        }
        assert_eq!(sim.hotspot_stats().unwrap().failed_entries, 0);
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_latches_track_independent_overlapping_slices_in_both_planes() {
    let source = r#"module Top(input logic [129:0] d, input logic en,
        output logic [65:0] q, output logic [3:0] r, output logic z);
        wire [129:0] bus;
        assign bus=d;
        always_latch if(en) q=bus[128:63];
        always_latch if(en) r=bus[65:62];
        always_latch if(en) z=bus[129];
    endmodule"#;
    let make = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("latches.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut plain = make().build_interpreter().unwrap();
    let d = sim.signal("d");
    let en = sim.signal("en");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    sim.simulator.set(en, 1u8);
    for i in (0..u8::MAX).cycle() {
        sim.simulator
            .set_four_state(d, BigUint::from(i) << 61usize, BigUint::default());
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb)
    );
    let input = plain.signal("d");
    let enable = plain.signal("en");
    for index in [62usize, 63, 64, 65, 66, 127, 128, 129, 0] {
        let bit = BigUint::from(1u8) << index;
        for (gate, v, m) in [
            (1u8, 0u8, 0u8),
            (1, 0, 1),
            (1, 1, 1),
            (0, 1, 0),
            (1, 1, 0),
            (1, 0, 0),
        ] {
            sim.simulator.set(en, gate);
            sim.simulator.set_four_state(d, &bit * v, &bit * m);
            sim.simulator.eval_comb().unwrap();
            plain.simulator.set(enable, gate);
            plain.simulator.set_four_state(input, &bit * v, &bit * m);
            plain.simulator.eval_comb().unwrap();
            for name in ["q", "r", "z"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    plain.get_four_state(plain.signal(name)),
                    "{name} bit={index} gate={gate} v={v} m={m}"
                );
            }
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_wide_literal_writes_preserve_the_short_final_limb() {
    let src = "module Top(input logic take, output logic [4100:0] y,output bit [4100:0] z);
        always_comb begin
            if(take) begin
                y=4101'hz2713f06xzxz10009000;
                z=4101'hx1713f06xz1z1ff09100;
            end else begin
                y='1;
                z='0;
            end
        end
    endmodule";
    let make = || {
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("wide.sv"))], "Top")
            .four_state(true)
    };
    let mut sim = make().build_tiered().unwrap();
    let mut reference = make().build_interpreter().unwrap();
    let input = sim.signal("take");
    let before = reference.signal("take");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for n in 0u32.. {
        sim.simulator.set(input, (n & 1) as u8);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls > 0 {
            assert_eq!(stats.failed_entries + stats.rejected_entries, 0);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb)
    );
    for n in [1u8, 0, 1] {
        sim.simulator.set(input, n);
        reference.simulator.set(before, n);
        sim.simulator.eval_comb().unwrap();
        reference.simulator.eval_comb().unwrap();
        for name in ["y", "z"] {
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                reference.get_four_state(reference.signal(name)),
                "{name} take={n}"
            );
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn native_process_time_rounds_at_the_call_site_before_stime_wraps() {
    let source = r#"module Top(input logic clk,input logic [7:0] a,output logic [31:0] y);
        timeunit 1ns; timeprecision 1ps;
        always_ff @(posedge clk) $display("%0d %0d",$time,$stime);
        always_comb y=a+$stime;
    endmodule"#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("clock.sv"))], "Top")
            .four_state(true)
            .build_tiered()
            .unwrap();
    let [clk, a, y] = ["clk", "a", "y"].map(|name| sim.signal(name));
    sim.modify(|io| {
        io.set(clk, 0u8);
        io.set(a, 0u8);
    })
    .unwrap();
    sim.run_until(0).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut step = |ticks: u64| {
        sim.run_until(ticks).unwrap();
        sim.modify(|io| io.set(clk, 1u8)).unwrap();
        sim.run_until(ticks).unwrap();
        sim.modify(|io| io.set(clk, 0u8)).unwrap();
        sim.run_until(ticks).unwrap();
        let rounded = ((u128::from(ticks) + 500) / 1000) as u64;
        let expected = format!("{rounded} {}", rounded as u32);
        let events = sim.drain_runtime_events();
        assert!(
            matches!(events.as_slice(), [crate::RuntimeEvent::Display{message}] if *message==expected.as_bytes()),
            "{ticks}: {events:?}"
        );
        let stats = sim.hotspot_stats().unwrap();
        assert_eq!(stats.failed_entries + stats.rejected_entries, 0);
        stats.compiled_calls
    };
    for t in 1.. {
        if step(t) > 64 {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
    }
    let high = 1u64 << 32;
    for t in [
        high * 1000 - 501,
        high * 1000 - 500,
        high * 1000 + 499,
        high * 1000 + 500,
        u64::MAX - 340,
    ] {
        step(t);
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Process(0))
    );
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb)
    );
    let rounded = ((u128::from(u64::MAX) + 160) / 1000) as u32;
    assert_eq!(sim.get(y), rounded.into());
    sim.modify(|io| io.set(a, 1u8)).unwrap();
    sim.run_until(u64::MAX - 340).unwrap();
    assert_eq!(sim.get(y), rounded.wrapping_add(1).into());
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_clock_reads_raw_ticks_and_rounded_time_in_one_entry() {
    let src = r#"package P;
        timeunit 1ps / 1ps;
        function automatic longint now();
            return $time;
        endfunction
    endpackage
    module Top;
        timeunit 1ns / 1ps;
        always #125ps $display("%0d %0d %0d",$time,$stime,P::now());
    endmodule"#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("ticks.sv"))], "Top")
            .four_state(true)
            .build_tiered()
            .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for n in 1u64.. {
        let ticks = n * 125;
        sim.run_until(ticks).unwrap();
        let rounded = (ticks + 500) / 1000;
        let expected = format!("{rounded} {rounded} {ticks}");
        let events = sim.drain_runtime_events();
        assert!(
            matches!(events.as_slice(), [crate::RuntimeEvent::Display{message}] if *message==expected.as_bytes()),
            "{ticks}: {events:?}"
        );
        if sim.scheduler_stats().compiled_slots >= 128 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?} {:?}",
            sim.scheduler_stats(),
            sim.hotspot_stats()
        );
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Process(0))
    );
    let stats = sim.hotspot_stats().unwrap();
    assert_eq!(stats.failed_entries + stats.rejected_entries, 0);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_updates_follow_scaled_short_indices_for_packed_arrays() {
    for width in [3usize, 6, 33, 128] {
        let source = format!(
            r#"module Top(input logic [5:0] i, input logic [{top}:0] value,
            input logic [0:52][{top}:0] a,
            output logic [0:52][{top}:0] y,
            output logic [52:0][{top}:0] z);
            always_comb begin
                y=a;
                z='0;
                y[i]=value;
                z[i]=value;
            end
        endmodule"#,
            top = width - 1
        );
        let make = || {
            crate::Simulation::from_sv_sources(
                vec![(source.as_str(), std::path::Path::new("packed.sv"))],
                "Top",
            )
            .four_state(true)
        };
        let mut sim = make().build_tiered().unwrap();
        let mut plain = make().build_interpreter().unwrap();
        let input = sim.signal("i");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for index in (0..64u8).cycle() {
            sim.simulator.set(input, index);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls != 0 {
                assert_eq!(stats.failed_entries + stats.rejected_entries, 0);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert!(
            !sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb),
            "width={width}"
        );
        let high = BigUint::from(1u8) << (width - 1);
        let all = (BigUint::from(1u8) << (width * 53)) - 1u8;
        for (name, v, m) in [
            ("value", high.clone(), &high | BigUint::from(1u8)),
            ("a", all, BigUint::default()),
        ] {
            let signal = sim.signal(name);
            let baseline = plain.signal(name);
            sim.simulator.set_four_state(signal, v.clone(), m.clone());
            plain.simulator.set_four_state(baseline, v, m);
        }
        let baseline = plain.signal("i");
        for (value, mask) in (0..64u8)
            .map(|i| (i, 0u8))
            .chain([(3, 4), (63, 1), (0, 32)])
        {
            sim.simulator
                .set_four_state(input, value.into(), mask.into());
            plain
                .simulator
                .set_four_state(baseline, value.into(), mask.into());
            sim.simulator.eval_comb().unwrap();
            plain.simulator.eval_comb().unwrap();
            for name in ["y", "z"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    plain.get_four_state(plain.signal(name)),
                    "{name} stride {width} index {value}/{mask}"
                );
            }
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_narrow_shifts_retain_sign_planes_and_short_last_words() {
    for total in [4097usize, 4159, 4160] {
        let src = format!(
            "module Top(input logic signed [{top}:0] d, input logic [15:0] n,
               output logic signed [53:0] q,output logic [63:0] r);
               assign q=(d >>> n) >> (972+1);
               assign r=d >> n;
           endmodule",
            top = total - 1
        );
        let make = || {
            crate::Simulation::from_sv_sources(
                vec![(src.as_str(), std::path::Path::new("narrow.sv"))],
                "Top",
            )
            .four_state(true)
        };
        let mut sim = make().build_tiered().unwrap();
        let mut plain = make().build_interpreter().unwrap();
        let d = sim.signal("d");
        let n = sim.signal("n");
        let before_d = plain.signal("d");
        let before_n = plain.signal("n");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for amount in (0..=127u8).cycle() {
            sim.simulator.set(n, amount);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls != 0 {
                assert_eq!(stats.failed_entries + stats.rejected_entries, 0);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert!(
            !sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb),
            "width={total}"
        );
        let top = BigUint::from(1u8) << (total - 1);
        for (sign, unknown) in [(0u8, 0u8), (0, 1), (1, 1), (1, 0)] {
            let v = (&top * sign) | BigUint::from(0xa5u8) | (&top >> 33usize) | (&top >> 64usize);
            let m = (&top * unknown) | (&top >> 33usize) | (&top >> 65usize);
            sim.simulator.set_four_state(d, v.clone(), m.clone());
            plain.simulator.set_four_state(before_d, v, m);
            for (amount, mask) in [
                0,
                1,
                63,
                64,
                65,
                total - 973 - 54,
                total - 973 - 1,
                total - 973,
                total - 973 + 1,
                total - 65,
                total - 64,
                total - 63,
                total - 2,
                total - 1,
                total,
                total + 1,
                65535,
            ]
            .into_iter()
            .map(|i| (i as u16, 0u16))
            .chain([(0, 1), (0, 1 << 15), (63, 1 << 15), (1, 1)])
            {
                sim.simulator.set_four_state(n, amount.into(), mask.into());
                plain
                    .simulator
                    .set_four_state(before_n, amount.into(), mask.into());
                sim.simulator.eval_comb().unwrap();
                plain.simulator.eval_comb().unwrap();
                for name in ["q", "r"] {
                    assert_eq!(
                        sim.get_four_state(sim.signal(name)),
                        plain.get_four_state(plain.signal(name)),
                        "{name} total={total} sign={sign}/{unknown} shift={amount}/{mask}"
                    );
                }
            }
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_clocked_alternatives_select_sampled_values_with_a_known_guard() {
    let src = r#"`timescale 1ns/1ns
      module Top(input logic en, input logic [64:0] d,
                 output logic [64:0] q, output bit [64:0] r, output logic [64:0] prev);
        bit clk;
        always #1 clk=~clk;
        always_ff @(posedge clk) begin
          if(en) q<=d; else q<=65'd3;
          if(en) r<=d; else r<=65'd7;
          if(en) prev<=q; else prev<=r;
        end
      endmodule"#;
    let make = || {
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("select.sv"))], "Top")
            .four_state(true)
    };
    let mut reference = make().build_interpreter().unwrap();
    let mut sim = make().build_tiered().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let top = BigUint::from(1u8) << 64usize;
    for n in 1u64.. {
        for (name, value, mask) in [
            ("en", (n & 1).into(), ((n >> 1) & 1).into()),
            (
                "d",
                &top | BigUint::from(n),
                &top | BigUint::from(n.rotate_left(2) | 1),
            ),
        ] {
            let input = sim.signal(name);
            let before = reference.signal(name);
            sim.simulator
                .set_four_state(input, value.clone(), mask.clone());
            reference.simulator.set_four_state(before, value, mask);
        }
        reference.run_until(2 * n).unwrap();
        sim.run_until(2 * n).unwrap();
        for name in ["q", "r", "prev"] {
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                reference.get_four_state(reference.signal(name)),
                "{name} cycle {n}"
            );
        }
        if sim.scheduler_stats().compiled_slots >= 128 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?} {:?}",
            sim.scheduler_stats(),
            sim.hotspot_stats()
        );
    }
    let stats = sim.hotspot_stats().unwrap();
    assert_eq!(stats.failed_entries + stats.rejected_entries, 0);
}

#[test]
fn direct_sv_sorts_drivers_and_preserves_wide_four_state_planes() {
    let source = "module Top(input logic [129:0] a, output logic [129:0] y);
        wire [129:0] tmp;
        assign y = {tmp[0],tmp[129:1]};
        assign tmp = a;
        endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let (a, y) = (sim.signal("a"), sim.signal("y"));
    let bit = BigUint::from(1u8);
    sim.set_four_state(a, (&bit << 129usize) | &bit, &bit << 65usize);
    assert_eq!(
        sim.get_four_state(y),
        ((&bit << 129usize) | (&bit << 128usize), &bit << 64usize)
    );
}

#[test]
fn direct_sv_first_settle_uses_declarations_for_event_expressions() {
    let source = r#"`timescale 1ns/1ns
    module Top(output int low, high, both, inverted, driven, composite);
      logic [1:0] d = 2'b01;
      wire [1:0] net_value = 2'b01;
      always @(d[0]) low++;
      always @(d[1]) high++;
      always @(d[1] or d[0]) both++;
      always @(~d[0]) inverted++;
      always @(net_value[0]) driven++;
      always @({d, net_value[0]}) composite++;
      initial begin #2 d = 0; #2 d = 3; #1 $finish; end
    endmodule"#;
    for defer in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("event_expressions.sv"))],
            "Top",
        )
        .four_state(true)
        .defer_initialization(defer)
        .build_interpreter()
        .unwrap();
        assert!(sim.simulator.backend.direct.is_some());
        let outputs =
            ["low", "high", "both", "inverted", "driven", "composite"].map(|s| sim.signal(s));
        let initial = sim.checkpoint().unwrap();
        for settle in [true, false] {
            if settle {
                sim.eval_comb().unwrap();
            }
            for (time, expected) in [
                (1, [0u8, 0, 0, 0, 1, 1]),
                (3, [1, 0, 1, 1, 1, 2]),
                (5, [2, 1, 2, 2, 1, 3]),
            ] {
                sim.run_until(time).unwrap();
                assert_eq!(
                    outputs.map(|signal| sim.get(signal)),
                    expected.map(BigUint::from),
                    "defer={defer}, settle={settle}, time={time}"
                );
            }
            sim.restore(&initial).unwrap();
        }
    }
}

#[test]
fn direct_sv_first_settle_survives_deferred_initialization_and_restore() {
    let source = r#"`timescale 1ns/1ns
    module Top(output int hits, resolved, unknowns, declared, initial_wait, selected);
      logic d = 1;
      logic a;
      wire enable = 1'b1;
      wire [96:0] code = {96'bx, enable};
      wire x = a & enable;
      always @(code or a) hits = hits + 1;
      always @* resolved = enable ? 7 : 3;
      always @(code[0]) selected = selected + 1;
      always @(x) unknowns = unknowns + 1;
      always @(d) declared = declared + 1;
      initial @(enable) initial_wait = 1;
      initial begin #2 a = 0; d = 0; #1 $finish; end
    endmodule"#;
    for defer in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("first_settle.sv"))],
            "Top",
        )
        .four_state(true)
        .defer_initialization(defer)
        .build_interpreter()
        .unwrap();
        assert!(sim.simulator.backend.direct.is_some());
        let outputs = [
            "hits",
            "resolved",
            "unknowns",
            "declared",
            "initial_wait",
            "selected",
        ]
        .map(|s| sim.signal(s));
        let initial = sim.checkpoint().unwrap();
        for _ in 0..2 {
            // Reading the dirty image settles continuous drivers before
            // any regular process arms. Do not run process bodies inline.
            sim.modify(|_| {}).unwrap();
            assert_eq!(sim.get(outputs[0]), BigUint::from(0u8));
            sim.run_until(1).unwrap();
            assert_eq!(
                outputs.map(|i| sim.get(i)),
                [1u8, 7, 0, 0, 0, 1].map(BigUint::from),
                "defer={defer}"
            );
            let armed = sim.checkpoint().unwrap();
            for _ in 0..2 {
                sim.run_until(3).unwrap();
                assert_eq!(
                    outputs.map(|i| sim.get(i)),
                    [2u8, 7, 1, 1, 0, 1].map(BigUint::from),
                    "defer={defer}"
                );
                sim.restore(&armed).unwrap();
            }
            sim.restore(&initial).unwrap();
        }
        // Without the read, normal wait tracking catches the first
        // drive. Neither the full-width nor the selected wait fires twice.
        sim.run_until(1).unwrap();
        for name in ["hits", "selected"] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(1u8));
        }
    }
}

#[test]
fn direct_sv_restores_delayed_process_and_samples_ff_on_its_edge() {
    let source = "`timescale 1ns/1ns
        module Top;
        logic clk;
        logic [31:0] d, q;
        wire [31:0] next_d = d + 32'd1;
        always_ff @(posedge clk) q <= next_d;
        initial begin
          clk = 0; d = 35; #2; clk = 1; #1;
          if (q !== 36) $fatal(1, \"wrong result\");
          $display(\"value=%0d\",q);
          $finish;
        end
        endmodule";
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    assert!(sim.simulator.backend.direct.is_some());
    assert!(sim.simulator.backend.process_units.is_empty());
    let q = sim.signal("q");
    sim.run_until(1).unwrap();
    let snapshot = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(5).unwrap();
        assert!(sim.is_finished());
        assert_eq!(sim.time(), 3);
        assert_eq!(sim.get(q), BigUint::from(36u32));
        sim.restore(&snapshot).unwrap();
    }
}

#[test]
fn direct_sv_registers_a_generated_clock() {
    let source = "module Top(input logic clk, en, d, output logic q);
        wire derived = clk & en;
        always_ff @(posedge derived) q <= d;
        endmodule";
    let sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let _ = sim.event("derived");
}

#[test]
fn direct_sv_links_sibling_instances_and_their_clock_ports() {
    let source = "module Stage(input logic clk, input logic [7:0] d, output logic [7:0] q);
        always_ff @(posedge clk) q <= d + 1;
    endmodule
    module Top(input logic clk, input logic [7:0] d, output logic [7:0] q);
        wire [7:0] tmp;
        Stage u1(.clk(clk), .d(d), .q(tmp));
        Stage u2(.clk(clk), .d(tmp), .q(q));
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let clk = sim.event("clk");
    let [d, q] = ["d", "q"].map(|name| sim.signal(name));
    let stage = sim.try_child_signal(&[("u1", 0)], "q").unwrap();
    sim.set(d, 40u8);
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u8>(stage), 41);
    sim.set(d, 0u8);
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u8>(q), 42);
}

#[test]
fn direct_sv_orders_the_carry_before_the_other_part_of_a_split_sum() {
    let source = "module Adder(input logic [7:0] a, input logic [3:0] b, output logic [7:0] sum);
        wire carry;
        assign sum[7:4] = a[7:4] + carry;
        assign {carry, sum[3:0]} = {1'b0, a[3:0]} + {1'b0, b};
        endmodule
        module Top(input logic [7:0] a, input logic [3:0] b, output wire [7:0] sum);
        Adder dut (.a(a), .b(b), .sum(sum));
        endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>, four: bool) {
        let [a, b, sum] = ["a", "b", "sum"].map(|name| sim.signal(name));
        for (left, right) in [(0x45u8, 6u8), (0x8f, 1), (0xff, 1), (0xff, 0)] {
            sim.modify(|io| {
                io.set(a, left);
                io.set(b, right);
            })
            .unwrap();
            assert_eq!(sim.get_as::<u8>(sum), left.wrapping_add(right));
        }
        if four {
            sim.modify(|io| io.set_four_state(b, 0u8.into(), 1u8.into()))
                .unwrap();
            assert_eq!(sim.get_four_state(sum).1, BigUint::from(0xffu8));
        }
    }
    for four in [false, true] {
        let make = || {
            crate::Simulator::from_sv_sources(
                vec![(source, std::path::Path::new("split_sum.sv"))],
                "Top",
            )
            .four_state(four)
        };
        let sim = make().build_interpreter().unwrap();
        assert!(sim.backend.direct.is_some());
        check(sim, four);
        #[cfg(hotspot_jit)]
        {
            let sim = make().build_tiered().unwrap();
            assert!(sim.backend.is_direct());
            check(sim, four);
        }
    }
}

#[test]
fn direct_sv_orders_parts_from_generated_output_connections() {
    let source = "module Register(input logic clk, en, input logic [7:0] d, output logic [7:0] q);
        always_ff @(posedge clk) if (en) q <= d;
        endmodule
        module Top(input logic clk, input logic [2:0] en, input logic [7:0] d,
            output logic [2:0][1:0] a, b, output logic [2:0][3:0] c);
        for (genvar i = 0; i < 3; i++) begin : entries
            Register u(.clk(clk), .en(en[i]), .d(d), .q({a[i], b[i], c[i]}));
        end
        endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) {
        let clk = sim.event("clk");
        let [en, d, a, b, c] = ["en", "d", "a", "b", "c"].map(|n| sim.signal(n));
        for (mask, data, expected) in [
            (7u8, 0x97u8, [0x2au16, 0x15, 0x777]),
            (2, 0x6c, [0x26, 0x19, 0x7c7]),
        ] {
            sim.set(en, mask);
            sim.set(d, data);
            sim.tick(clk).unwrap();
            assert_eq!([a, b, c].map(|s| sim.get_as::<u16>(s)), expected);
        }
    }
    let make = || {
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("entries.sv"))], "Top")
            .four_state(true)
    };
    let sim = make().build_interpreter().unwrap();
    assert!(sim.backend.direct.is_some());
    check(sim);
    #[cfg(hotspot_jit)]
    {
        let sim = make().build_tiered().unwrap();
        assert!(sim.backend.is_direct());
        check(sim);
    }
}

#[test]
fn direct_sv_routes_interleaved_struct_fields_from_child_outputs() {
    let source = "module Split #(parameter int W = 4)(input logic [W-1:0] d, output logic [W-1:0] q);
          assign q = d;
        endmodule
        module Top(input logic [7:0] a, b, output logic [7:0] x, y);
          typedef struct packed {
            logic [1:0] hist;
            logic valid;
            logic [3:0] addr;
            logic enable;
          } pkt_t;
          pkt_t lhs, rhs;
          Split #(8) first(.d(a), .q({lhs.hist,lhs.valid,rhs.hist,rhs.valid,lhs.enable,rhs.enable}));
          Split #(8) second(.d(b), .q({lhs.addr,rhs.addr}));
          assign x = lhs;
          assign y = rhs;
        endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) {
        let [a, b, x, y] = ["a", "b", "x", "y"].map(|name| sim.signal(name));
        for (first, second, expected) in [
            (0x95u8, 0xf1u8, [0x9eu8, 0xa3u8]),
            (0x6a, 0x3e, [0x67, 0x5c]),
        ] {
            sim.modify(|io| {
                io.set(a, first);
                io.set(b, second);
            })
            .unwrap();
            assert_eq!([x, y].map(|s| sim.get_as::<u8>(s)), expected);
        }
        sim.modify(|io| {
            io.set_four_state(a, 3u8.into(), 0xf0u8.into());
            io.set_four_state(b, 0u8.into(), 0xf0u8.into());
        })
        .unwrap();
        assert_eq!(sim.get_four_state(x).1, BigUint::from(0xfeu8));
        assert_eq!(sim.get_four_state(y).1, BigUint::from(0x80u8));
    }
    let make = || {
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("packet.sv"))], "Top")
            .four_state(true)
    };
    let sim = make().build_interpreter().unwrap();
    assert!(sim.backend.direct.is_some());
    check(sim);
    #[cfg(hotspot_jit)]
    {
        let sim = make().build_tiered().unwrap();
        assert!(sim.backend.is_direct());
        check(sim);
    }
}

#[test]
fn direct_sv_joins_disjoint_struct_fields_with_separate_outputs() {
    let source = "module Link(input logic [7:0] a, b, input logic valid, can_take,
            output logic [9:0] bus, output logic [7:0] forwarded, output logic ok);
        typedef struct packed { logic ready; logic v; logic [7:0] data; } link_t;
        link_t link;
        assign bus = link;
        always_comb begin
            link.ready = 0;
            forwarded = '0;
            if (can_take) begin
                link.ready = 1;
                forwarded = b;
            end
        end
        always_comb begin
            ok = can_take | valid;
            link.v = 0;
            link.data = '0;
            if (valid) begin
                link.v = 1;
                link.data = a;
            end
        end
        endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) {
        let [a, b, valid, take, bus, forwarded, ok] =
            ["a", "b", "valid", "can_take", "bus", "forwarded", "ok"].map(|name| sim.signal(name));
        for (inputs, word, data) in [
            (0u8, 0u16, 0u8),
            (1, 0x200, 0x23),
            (2, 0x131, 0),
            (3, 0x331, 0x23),
            (0, 0, 0),
        ] {
            sim.modify(|io| {
                io.set(a, 0x31u8);
                io.set(b, 0x23u8);
                io.set(take, inputs & 1);
                io.set(valid, inputs >> 1);
            })
            .unwrap();
            assert_eq!(sim.get_as::<u16>(bus), word);
            assert_eq!(sim.get_as::<u8>(forwarded), data);
            assert_eq!(sim.get_as::<u8>(ok), u8::from(inputs != 0));
        }
    }
    let make = || {
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("link.sv"))], "Link")
            .four_state(true)
    };
    let sim = make().build_interpreter().unwrap();
    assert!(sim.backend.direct.is_some());
    check(sim);
    #[cfg(hotspot_jit)]
    {
        let sim = make().build_tiered().unwrap();
        assert!(sim.backend.is_direct());
        check(sim);
    }
}

#[test]
fn direct_sv_preserves_undriven_lanes_after_wiring_feedback() {
    let source = "module Top(input logic d, other, output logic [2:0] lanes);
           wire [1:0] request, response;
           assign request[0] = d;
           assign request[1] = response[0] ^ other;
           assign response = request;
           assign lanes[1] = response[1];
           assign lanes[2] = response[0];
         endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) {
        let d = sim.signal("d");
        let other = sim.signal("other");
        let lanes = sim.signal("lanes");
        for (input, enable, expected) in [(0u8, 0u8, 0u8), (1, 0, 6), (1, 1, 4), (0, 1, 2)] {
            sim.set(d, input);
            sim.set(other, enable);
            let (value, mask) = sim.get_four_state(lanes);
            assert_eq!(mask, BigUint::from(1u8));
            assert_eq!(value & BigUint::from(6u8), BigUint::from(expected));
        }
    }
    let make = || {
        crate::Simulator::from_sv_sources(
            vec![(source, std::path::Path::new("feedback.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let sim = make().build_interpreter().unwrap();
    assert!(sim.backend.direct.is_some());
    check(sim);
    #[cfg(hotspot_jit)]
    {
        let sim = make().build_tiered().unwrap();
        assert!(sim.backend.is_direct());
        check(sim);
    }
}

#[test]
fn direct_sv_orders_sparse_prefix_wires_without_driving_the_gaps() {
    let source = "module Top(input logic [2:0] d, output wire [3:0] bus);
           assign bus[0] = |d[1:0];
           assign bus[2] = bus[0] ^ d[2];
           assign bus[3] = bus[2] & d[0];
         endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) {
        let d = sim.signal("d");
        let bus = sim.signal("bus");
        for (input, expected) in [0u8, 13, 5, 13, 4, 1, 1, 1].into_iter().enumerate() {
            sim.set(d, input as u8);
            assert_eq!(sim.get_four_state(bus), (expected.into(), 2u8.into()));
        }
        sim.set_four_state(d, 5u8.into(), 4u8.into());
        assert_eq!(sim.get_four_state(bus), (13u8.into(), 14u8.into()));
    }
    let make = || {
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("prefix.sv"))], "Top")
            .four_state(true)
    };
    let sim = make().build_interpreter().unwrap();
    assert!(sim.backend.direct.is_some());
    check(sim);
    #[cfg(hotspot_jit)]
    {
        let sim = make().build_tiered().unwrap();
        assert!(sim.backend.is_direct());
        check(sim);
    }
}

#[test]
fn direct_sv_reduces_disjoint_lanes_with_private_iterators() {
    let source = "module Top #(parameter int W=4, N=2)(input logic [W-1:0][N-1:0] addr_match,
            output logic [W-1:0] any_match);
          for (genvar k=0;k<W;k++) begin: way
            always_comb begin
              any_match[k] = '0;
              for (int l=0;l<N;l++) begin
                any_match[k] |= addr_match[k][l];
              end
            end
          end
        endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) {
        let input = sim.signal("addr_match");
        let output = sim.signal("any_match");
        for (word, bits) in [(0x84u8, 0xau8), (0x3b, 7), (0, 0)] {
            sim.set(input, word);
            assert_eq!(sim.get_as::<u8>(output), bits);
        }
        sim.modify(|io| io.set_four_state(input, 0x80u8.into(), 0x64u8.into()))
            .unwrap();
        let (value, mask) = sim.get_four_state(output);
        assert_eq!(mask, BigUint::from(6u8));
        assert_eq!(value & BigUint::from(9u8), BigUint::from(8u8));
    }
    let make = || {
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("match.sv"))], "Top")
            .four_state(true)
    };
    let sim = make().build_interpreter().unwrap();
    assert!(sim.backend.direct.is_some());
    check(sim);
    #[cfg(hotspot_jit)]
    {
        let sim = make().build_tiered().unwrap();
        assert!(sim.backend.is_direct());
        check(sim);
    }
}

#[test]
fn direct_sv_runs_generated_blocking_assignments_to_shared_vectors() {
    let source = "module Top(input logic [3:0] valid, kill, output logic [3:0] accepted, pending);
        for (genvar i = 0; i < 4; ++i) begin : lane
            always_comb begin
                accepted[i] = valid[i];
                if (kill[i]) accepted[i] = 0;
                pending[i] = 0;
                if (accepted[i]) pending[i] = 1;
            end
        end
        endmodule";
    fn check<B: crate::backend::SimBackend>(mut sim: crate::Simulator<B>) {
        let [valid, kill, accepted, pending] =
            ["valid", "kill", "accepted", "pending"].map(|name| sim.signal(name));
        for (data, mask) in [(15u8, 5u8), (7, 2), (0, 15), (9, 0)] {
            sim.modify(|io| {
                io.set(valid, data);
                io.set(kill, mask);
            })
            .unwrap();
            for output in [accepted, pending] {
                assert_eq!(sim.get_as::<u8>(output), data & !mask);
            }
        }
    }
    let make = || {
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("lanes.sv"))], "Top")
            .four_state(true)
    };
    let sim = make().build_interpreter().unwrap();
    assert!(sim.backend.direct.is_some());
    check(sim);
    #[cfg(hotspot_jit)]
    {
        let sim = make().build_tiered().unwrap();
        assert!(sim.backend.is_direct());
        check(sim);
    }
}

#[test]
fn direct_sv_merges_sampled_parts_in_order_and_clips_unknown_indices() {
    let source = "module Top(input logic clk, input logic [3:0] idx, output logic [7:0] q,
            output logic [3:0] part);
        always_ff @(posedge clk) begin
            q <= 8'h12;
            q[idx +: 4] <= 4'hf;
        end
        assign part = q[idx +: 4];
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let clk = sim.event("clk");
    let [idx, q, part] = ["idx", "q", "part"].map(|name| sim.signal(name));
    sim.set(idx, 6u8);
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u8>(q), 0xd2);
    assert_eq!(sim.get_four_state(part), (15u8.into(), 12u8.into()));
    sim.set_four_state(idx, 0u8.into(), 1u8.into());
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u8>(q), 0x12);
    assert_eq!(sim.get_four_state(part), (15u8.into(), 15u8.into()));
}

#[test]
fn direct_sdk_register_preserves_clock_and_reflection() {
    use celox_frontend_sdk::{Edge, ModuleBuilder, ValueType};
    let mut module = ModuleBuilder::new("LatchOnEdge").unwrap();
    let byte = ValueType::bits(8).unwrap();
    let clk = module.input("clk", ValueType::bits(1).unwrap()).unwrap();
    let d = module.input("d", byte).unwrap();
    let q = module.output("q", byte).unwrap();
    let rhs = module.read(d).unwrap();
    let dst = module.whole(q).unwrap();
    module
        .register(dst, rhs, clk, Edge::Posedge, None, None)
        .unwrap();
    let mut sim = crate::Simulator::from_frontend(module.finish())
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.direct.is_some());
    assert_eq!(sim.named_hierarchy().module_name, "LatchOnEdge");
    sim.set(sim.signal("d"), 27u8);
    sim.tick(sim.event("clk")).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 27u8.into());
}

#[test]
fn direct_level_sensitive_rtl_arms_before_drivers_and_host_writes() {
    for four_state in [false, true] {
        let source = "module Top(input logic en, input logic [7:0] d,
                            output logic [7:0] q, output logic y);
            wire start = 1;
            always @* y = start;
            always @* if (en) q = d;
        endmodule";
        let mut sim = crate::Simulator::from_sv_sources(
            vec![(source, std::path::Path::new("level.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build_interpreter()
        .unwrap();
        assert!(sim.backend.direct.is_some());
        let en = sim.signal("en");
        let d = sim.signal("d");
        let q = sim.signal("q");
        sim.set(en, 1u8);
        sim.set(d, 7u8);
        assert_eq!(sim.get(q), 7u8.into());
        sim.set(en, 0u8);
        sim.set(d, 31u8);
        assert_eq!(sim.get(q), 7u8.into());
        assert_eq!(sim.get(sim.signal("y")), 1u8.into());
    }
}

#[test]
fn direct_sv_schedules_all_part_drivers_before_readers() {
    let source = "module Top(input logic [7:0] d, output wire [7:0] y);
        wire [7:0] tmp;
        assign y = tmp + 1;
        assign tmp[3:0] = d[7:4];
        assign tmp[7:4] = d[3:0];
        endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("parts.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    sim.set(sim.signal("d"), 0xd2u8);
    assert_eq!(sim.get(sim.signal("y")), 0x2eu8.into());
}

#[test]
fn direct_sv_task_children_and_armed_updates_survive_checkpoint() {
    let source = "`timescale 1ns/1ns
        module Top(output int sum, sample);
          event pulse;
          bit clk;
          task automatic start(input int amount);
            fork begin #2; sum += amount; end join_none
          endtask
          initial begin
            start(3);
            start(5);
            sample <= repeat(2) @(pulse or posedge clk) 7;
            #1 ->pulse;
            #2 clk=1;
            wait fork;
          end
        endmodule";
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("tasks.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.simulator.backend.is_direct());
    assert!(sim.simulator.backend.process_units.is_empty());
    let (sum, sample) = (sim.signal("sum"), sim.signal("sample"));
    sim.run_until(1).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sum), 8u8.into());
        assert_eq!(sim.get(sample), 0u8.into());
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sample), 7u8.into());
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_sv_iff_samples_the_gate_at_each_write() {
    let source = "`timescale 1ns/1ns
        module Top(output int sample);
          bit clk, enable;
          initial begin
            sample <= repeat(2) @(posedge clk iff enable) 13;
            #1 clk=1; clk=0; enable=1;
            #1 clk=1; clk=0; enable=0;
            #1 enable=1; clk=1; enable=0;
          end
        endmodule";
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("iff.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.simulator.backend.is_direct());
    let sample = sim.signal("sample");
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sample), 0u8.into());
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sample), 13u8.into());
}

#[test]
fn direct_sv_string_updates_sample_the_index_and_keep_the_current_handle() {
    let source = r#"`timescale 1ns/1ns
        module Top(output bit ok);
          string word, saved;
          int pos = 1;
          initial begin
            word = "abc";
            saved = word;
            word[pos] <= #2 "X";
            word[2] <= #2 "Y";
            pos = 0;
            word = saved.toupper();
            #3 ok = word == "AXY" && saved == "abc" && word.len() == 3;
          end
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("string.sv"))],
        "Top",
    )
    .build_interpreter()
    .unwrap();
    assert!(sim.simulator.backend.is_direct());
    let ok = sim.signal("ok");
    sim.run_until(1).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(ok), 1u8.into());
        sim.restore(&saved).unwrap();
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn direct_slot_end_keeps_fatal_and_procedural_deferrals_on_the_host() {
    for (body, eligible) in [
        ("", true),
        (
            "always_comb assert final (!go) else $fatal(1, \"stop\");",
            false,
        ),
        (
            "initial begin #1; assert #0 (1) $display(\"procedural\"); end",
            false,
        ),
    ] {
        let source = format!(
            r#"`timescale 1ns/1ns
            module Top;
                bit go;
                always #5 go=!go;
                always_comb if (go) assert final (1) $display("comb");
                {body}
            endmodule"#
        );
        let sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("slot_end.sv"))],
            "Top",
        )
        .four_state(true)
        .build_tiered()
        .unwrap();
        let program = &sim.simulator.program;
        assert_eq!(program.direct_comb_deferrals, eligible, "{body}");
        assert_eq!(
            crate::scheduler::native_slot_end(program),
            eligible,
            "{body}"
        );
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_comb_reports_flush_before_reactivation_in_the_same_slot() {
    // Dropping enable on the second activation must also cancel reports
    // from a branch that is no longer taken.
    let src = r#"`timescale 1ns/1ns
      module Top;
        bit enable;
        // A separate feedback component forces the mixed combinational pass.
        wire a,b;
        assign a = enable ? enable : (b & enable);
        assign b = a;
        int n=0;
        always #5 begin
          n=n+1;
          enable=1;
          #0 enable=n[0];
        end
        always_comb begin
          if(b) begin
            assert final (1) $display("final %0d",n);
            assert #0 (1) $display("observed %0d",n);
          end
        end
      endmodule"#;
    let make = || {
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("reports.sv"))], "Top")
            .four_state(true)
    };
    let mut reference = make().build_interpreter().unwrap();
    let mut sim = make().build_tiered().unwrap();
    let text = |events: Vec<crate::RuntimeEvent>| {
        events
            .into_iter()
            .map(|event| match event {
                crate::RuntimeEvent::Display { message } => String::from_utf8(message).unwrap(),
                other => panic!("unexpected event {other:?}"),
            })
            .collect::<Vec<_>>()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for n in 1.. {
        let t = n * 5 + 1;
        reference.run_until(t).unwrap();
        sim.run_until(t).unwrap();
        let events = if n % 2 == 1 {
            vec![format!("observed {n}"), format!("final {n}")]
        } else {
            vec![]
        };
        assert_eq!(
            text(reference.drain_runtime_events()),
            events,
            "reference at {t}"
        );
        assert_eq!(text(sim.drain_runtime_events()), events, "tiered at {t}");
        if sim.scheduler_stats().compiled_slots >= 100 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?} {:?}",
            sim.scheduler_stats(),
            sim.hotspot_stats()
        );
    }
    let before = sim.scheduler_stats();
    let end = sim.time() + 160;
    reference.run_until(end).unwrap();
    sim.run_until(end).unwrap();
    let expected = text(reference.drain_runtime_events());
    assert_eq!(expected.len(), 32);
    assert_eq!(text(sim.drain_runtime_events()), expected);
    let after = sim.scheduler_stats();
    assert_eq!(after.compiled_slots - before.compiled_slots, 32);
    assert_eq!(after.compiled_runs - before.compiled_runs, 1);
    let stats = sim.hotspot_stats().unwrap();
    assert_eq!(stats.failed_entries + stats.rejected_entries, 0);
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb)
    );
}

#[test]
fn direct_sv_deferred_reports_follow_the_waiting_child() {
    let source = r#"`timescale 1ns/1ns
        module Top;
          bit go;
          task automatic worker(input bit suspend);
            assert final (1) $display("child %0d", suspend);
            if (suspend) wait(go);
            else #0;
          endtask
          initial begin
            fork worker(0); worker(1); join_none
            #0 go = 1;
            #1;
          end
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("deferred.sv"))],
        "Top",
    )
    .build_interpreter()
    .unwrap();
    assert!(sim.simulator.backend.is_direct());
    sim.run_until(1).unwrap();
    let events = sim.drain_runtime_events();
    assert!(
        matches!(events.as_slice(), [crate::RuntimeEvent::Display {message}] if message == b"child 0"),
        "{events:?}"
    );
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_part_stores_keep_static_calls_in_evaluation_order() {
    // Drive separate fields of a port with a mask and a static encoder.
    // With an additional conditional, the same call is no longer eager.
    // Do not speculate a write to the static function's slots.
    let source = "module Top(input bit clk, input logic [7:0] d, input logic [2:0] mask,
                        input logic en, take, output wire [7:0] q);
        bit started;
        initial begin @(posedge clk); started = 1; end
        function [2:0] encode;
            input [7:0] v;
            encode[2] = |v[7:4];
            encode[1] = v[7] | v[6] | v[3] | v[2];
            encode[0] = v[7] | v[5] | v[3] | v[1];
        endfunction
        function static logic [3:0] hold(input logic we, input logic [3:0] x);
            if (we) hold=x;
        endfunction
        assign q[2:0] = mask & encode(d);
        assign q[3] = d[7];
        assign q[7:4] = hold(en,d[3:0]);
    endmodule";
    for guarded in [false, true] {
        let text = if guarded {
            source
                .replace(" = hold(en", " = take ? hold(en")
                .replace("d[3:0]);", "d[3:0]) : 4'b0;")
        } else {
            source.into()
        };
        let build = || {
            crate::Simulation::from_sv_sources(
                vec![(text.as_str(), std::path::Path::new("static_part.sv"))],
                "Top",
            )
            .four_state(true)
        };
        let mut sim = build().build_tiered().unwrap();
        let d = sim.signal("d");
        let en = sim.signal("en");
        let mask = sim.signal("mask");
        let q = sim.signal("q");
        sim.simulator.set(mask, 7u8);
        let take = sim.signal("take");
        sim.simulator.set(take, 1u8);
        sim.simulator.set(en, 1u8);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for i in (0..=u8::MAX).cycle() {
            sim.simulator.set(d, i);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls != 0 {
                assert_eq!(stats.failed_entries, 0);
                assert_eq!(stats.rejected_entries, 0);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert_eq!(
            sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb),
            guarded,
            "only unconditional static calls can be inlined"
        );
        let mut reference = build().build_interpreter().unwrap();
        reference.simulator.set(reference.signal("mask"), 7u8);
        for (bits, xz, write, run) in [
            (2u8, 0u8, 1u8, 1u8),
            (0x8a, 0, 1, 0),
            (0x80, 0, 0, 1),
            (0x22, 1, 1, 1),
            (0xf1, 0x13, 0, 1),
            (0x91, 3, 1, 1),
            (0x81, 0, 0, 1),
        ] {
            sim.simulator.set(take, run);
            reference.simulator.set(reference.signal("take"), run);
            sim.simulator.set(en, write);
            sim.simulator.set_four_state(d, bits.into(), xz.into());
            sim.simulator.eval_comb().unwrap();
            reference.simulator.set(reference.signal("en"), write);
            reference
                .simulator
                .set_four_state(reference.signal("d"), bits.into(), xz.into());
            reference.simulator.eval_comb().unwrap();
            // A skipped call must preserve the previous static result,
            // including the X/Z mask. The unguarded call wrote 0xa on
            // the preceding disabled-output step.
            if bits == 0x80 && xz == 0 && write == 0 && run == 1 {
                let (value, mask) = sim.get_four_state(q);
                assert_eq!(
                    (value >> 4usize, mask >> 4usize),
                    (if guarded { 2u8 } else { 10u8 }.into(), 0u8.into())
                );
            }
            assert_eq!(
                sim.get_four_state(q),
                reference.get_four_state(reference.signal("q"))
            );
        }
    }
}

#[test]
fn direct_calls_stage_values_across_nested_arguments_and_reuse_frame_storage() {
    let source = "module Top(input logic [7:0] a,output logic [15:0] q);
        function automatic logic [15:0] word_pair(input logic [7:0] left, right);
            logic [7:0] hold;
            hold=left;
            return {hold,right};
        endfunction
        function automatic logic [7:0] upper(input logic [15:0] v);
            return v[15:8];
        endfunction
        always_comb q=word_pair(a,upper(word_pair({a[3:0],a[7:4]},8'h80)));
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("calls.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.is_direct());
    let [a, q] = ["a", "q"].map(|name| sim.signal(name));
    let mut capacity = None;
    for (bits, mask) in [
        (0x3du8, 0x01u8),
        (0xcb, 0x70),
        (0xff, 0x0f),
        (0, 0xff),
        (0x12, 0),
    ] {
        sim.set_four_state(a, bits.into(), mask.into());
        sim.eval_comb().unwrap();
        let pair = |v: u8| u16::from_be_bytes([v, v.rotate_left(4)]);
        assert_eq!(
            sim.get_four_state(q),
            (pair(bits).into(), pair(mask).into())
        );
        let frames = &sim.backend.direct_values;
        assert!(frames.is_empty());
        assert!(frames.capacity() > 0);
        assert_eq!(
            *capacity.get_or_insert(frames.capacity()),
            frames.capacity()
        );
    }
}

#[test]
fn direct_sv_call_statements_copy_out_and_clocked_functions_keep_state() {
    let source = "module Top(input logic clk, input bit [3:0] d, output int q);
        bit [7:0] expanded;
        task automatic complement(input bit [3:0] a, output bit [3:0] b);
            b = ~a;
        endtask
        always_comb begin
            expanded = d;
            complement(.b(expanded[7:4]), .a(d));
        end
        function int accumulate(input int n);
            static int total = 1;
            total += n;
            return total;
        endfunction
        always_ff @(posedge clk) q <= accumulate(expanded);
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let clk = sim.event("clk");
    let [d, q] = ["d", "q"].map(|name| sim.signal(name));
    sim.set(d, 0x0eu8);
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u32>(q), 31);
    sim.set(d, 0x0fu8);
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u32>(q), 46);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_process_draws_advance_once_and_restore_the_same_stream() {
    let source = r#"`timescale 1ns/1ns
module Top(input bit en, input logic [6:0] pos, output logic [15:0] lane=0, output logic [31:0] q=0, r=0,s=0, output logic [7:0] narrow=0);
    bit clk;
    function automatic logic [31:0] draw();
        return $urandom;
    endfunction
    always #2 clk=~clk;
    always @(posedge clk) begin
        if(en) q=$urandom;
        if ($test$plusargs("unused")) q=0;
        lane[pos+:5]<=draw();
        r<=$urandom;
        #1 s=draw();
        narrow<=$urandom;
    end
endmodule"#;
    let build = || {
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("stream.sv"))], "Top")
            .four_state(true)
    };
    let mut sim = build().build_tiered().unwrap();
    let mut direct = build().build_interpreter().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut t = 0;
    while sim.scheduler_stats().compiled_slots < 64 {
        t += 64;
        sim.run_until(t).unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            for i in 0..sim.simulator.program.runtime_schema.processes.len() {
                assert!(
                    !sim.simulator
                        .backend
                        .interp_for_test()
                        .direct_needs_services(EntryKey::Process(i)),
                    "stream still needs a service in process {i}"
                );
            }
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    direct.run_until(t).unwrap();
    // The delayed assignment is still pending when the checkpoint is taken.
    sim.run_until(t + 2).unwrap();
    direct.run_until(t + 2).unwrap();
    let saved = sim.checkpoint().unwrap();
    let direct_saved = direct.checkpoint().unwrap();
    for round in 0..2 {
        if round != 0 {
            sim.restore(&saved).unwrap();
            direct.restore(&direct_saved).unwrap();
        }
        for (i, en) in [1u8, 0, 0, 1, 1, 1, 0, 1].into_iter().enumerate() {
            let next = t + 4 * (i + 1) as u64;
            sim.simulator.set(sim.signal("en"), en);
            direct.simulator.set(direct.signal("en"), en);
            let (pos, mask) = [
                (0u8, 0u8),
                (5, 0),
                (12, 0),
                (127, 0),
                (2, 4),
                (2, 2),
                (9, 0),
                (0, 0),
            ][i];
            sim.simulator
                .set_four_state(sim.signal("pos"), pos.into(), mask.into());
            direct
                .simulator
                .set_four_state(direct.signal("pos"), pos.into(), mask.into());
            sim.run_until(next).unwrap();
            direct.run_until(next).unwrap();
            for name in ["q", "r", "s", "narrow", "lane"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    direct.get_four_state(direct.signal(name)),
                    "{round} {next} {name}"
                );
            }
        }
    }
    let stats = sim.hotspot_stats().unwrap();
    assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
}

#[test]
fn direct_random_streams_follow_the_calling_process_and_restore() {
    let source = "module Top(input bit clk, trigger, unrelated,
        output int unsigned comb, edge_draw, output int signed_draw,
        output logic [2050:0] wide);
        function automatic int unsigned draw();
            return $urandom;
        endfunction
        always_comb comb = trigger ? draw() : $urandom(17);
        always @(posedge clk) begin
            edge_draw <= draw();
            signed_draw <= $random;
            void'(std::randomize(wide));
        end
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("random.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.is_direct());
    let clk = sim.event("clk");
    let [trigger, unrelated, comb, edge, signed, wide] = [
        "trigger",
        "unrelated",
        "comb",
        "edge_draw",
        "signed_draw",
        "wide",
    ]
    .map(|name| sim.signal(name));
    sim.eval_comb().unwrap();
    let first = sim.get(comb);
    let saved = sim.checkpoint().unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(sim.get_as::<u32>(signed), 303_379_748);
    assert!(sim.get(wide).bits() > 2000);
    assert_eq!(sim.get_four_state(wide).1, 0u8.into());
    sim.modify(|io| io.set(unrelated, 1u8)).unwrap();
    assert_eq!(sim.get(comb), first);
    sim.modify(|io| io.set(trigger, 1u8)).unwrap();
    let expected = [comb, edge, signed, wide].map(|signal| sim.get(signal));
    assert_ne!(expected[0], first);
    sim.restore(&saved).unwrap();
    // Activating the two processes in reverse order must replay both streams.
    sim.modify(|io| io.set(trigger, 1u8)).unwrap();
    sim.tick(clk).unwrap();
    assert_eq!(
        [comb, edge, signed, wide].map(|signal| sim.get(signal)),
        expected
    );
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_dynamic_nbas_capture_only_overlapping_lanes() {
    let source = "`timescale 1ns/1ns
        module Top(input logic signed [129:0] pos, input logic [129:0] lane,
                   input logic [8:0] d, output logic [15:0] q, u, flag);
            always #2 begin
                q <= 0;
                u <= 0;
                flag <= 0;
                q[pos +: 9] <= d;
                u[lane +: 9] <= d;
                flag[lane] <= 1'b1;
            end
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("scheduled_parts.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let pos = sim.signal("pos");
    let lane = sim.signal("lane");
    let d = sim.signal("d");
    let q = sim.signal("q");
    let u = sim.signal("u");
    let flag = sim.signal("flag");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut time = 1;
    sim.simulator.set(d, 1u8);
    sim.simulator.set(pos, 1u8);
    sim.simulator.set(lane, 2u8);
    while sim.scheduler_stats().compiled_slots < 128 {
        time += 2;
        sim.run_until(time).unwrap();
        assert_eq!(sim.get(q), 2u8.into());
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls > 0 {
            assert!(
                !sim.simulator
                    .backend
                    .interp_for_test()
                    .direct_needs_services(EntryKey::Process(0)),
                "dynamic NBA issue must stay in native code"
            );
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    // Exercise both X and Z in a partial RHS, and positions which only
    // appear to fit if a high word is truncated before the range test.
    let high = BigUint::from(1u8) << 128usize;
    let modulus = &high << 2usize;
    let zero = BigUint::default();
    sim.simulator
        .set_four_state(d, 0x155u16.into(), 0x0c3u16.into());
    for (bits, mask, shift) in [
        (0u8.into(), zero.clone(), Some(0)),
        (13u8.into(), zero.clone(), Some(13)),
        (&modulus - 4u8, zero.clone(), Some(-4)),
        (&modulus - 9u8, zero.clone(), None),
        (16u8.into(), zero.clone(), None),
        (&high + 2u8, zero.clone(), None),
        (2u8.into(), high.clone(), None),
        (&high + 2u8, high.clone(), None),
        (5u8.into(), zero.clone(), Some(5)),
    ] {
        for input in [pos, lane] {
            sim.simulator
                .set_four_state(input, bits.clone(), mask.clone());
        }
        time += 2;
        sim.run_until(time).unwrap();
        let expected = |offset: Option<i32>| {
            let move_bits = |value: u16| {
                BigUint::from(match offset {
                    Some(n) if n >= 0 => value << n,
                    Some(n) => value >> -n,
                    None => 0,
                })
            };
            (move_bits(0x155), move_bits(0xc3))
        };
        let unsigned = shift.filter(|n| *n >= 0);
        assert_eq!(
            sim.get_four_state(q),
            expected(shift),
            "pos={bits} mask={mask}"
        );
        assert_eq!(
            sim.get_four_state(u),
            expected(unsigned),
            "lane={bits} mask={mask}"
        );
        assert_eq!(
            sim.get_four_state(flag),
            (unsigned.map_or(0u16, |n| 1 << n).into(), zero.clone())
        );
    }
    let stats = sim.hotspot_stats().unwrap();
    assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
}

#[test]
fn direct_runtime_loops_keep_control_flow_and_nba_order() {
    let source = "module Top(input bit clk, input int n, output int total, sampled);
        always_comb begin : accumulate
            total = 0;
            for (int i = 0; i < n; i++) begin
                if (i == 1) continue;
                if (i == 4) disable accumulate;
                total += i;
            end
            total += 10;
        end
        always_ff @(posedge clk) begin
            int limit;
            limit = n;
            sampled <= -1;
            for (int i = 0; i < limit; i++) begin
                if (i == 2) break;
                sampled <= i;
                limit--;
            end
        end
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("loops.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.is_direct());
    let clk = sim.event("clk");
    let [n, total, sampled] = ["n", "total", "sampled"].map(|name| sim.signal(name));
    for (count, sum, last) in [(0u32, 10, u32::MAX), (2, 10, 0), (4, 15, 1), (7, 5, 1)] {
        sim.set(n, count);
        sim.tick(clk).unwrap();
        assert_eq!(sim.get_as::<u32>(total), sum);
        assert_eq!(sim.get_as::<u32>(sampled), last);
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_functions_preserve_nested_loop_exits_and_sample_repeat_once() {
    let src="module Top(input bit tick, input logic [7:0] data, input logic signed [4:0] count, output wire [7:0] q);
        bit ready;
        initial begin @(posedge tick); ready=1; end
        function automatic [6:0] fold(input logic [7:0] v, input logic signed [4:0] n);
            logic [6:0] a;
            integer i;
            a = 0;
            for (i = 0; i < 8; i = i + 1) begin
                if (i == 4) continue;
                if (v[i] === 1'bz) break;
                if (v[i] === 1'bx) return 7'bzx11101;
                repeat (n) begin
                    n = 0;
                    a = a + i + 1;
                    if (v[i]) break;
                end
                a = {a[5:0],v[i]};
            end
            begin : final_steps
                do begin
                    a = a ^ 7'h24;
                    if (a[0]) disable final_steps;
                end while (1'b0);
                a = a + 1;
            end
            return a;
        endfunction
        assign q[6:0]=fold(data,count);
        assign q[7]=data[7];
    endmodule";
    let build = || {
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("loop_exit.sv"))], "Top")
            .four_state(true)
    };
    let mut sim = build().build_tiered().unwrap();
    let data = sim.signal("data");
    let count = sim.signal("count");
    let q = sim.signal("q");
    sim.simulator.set(count, 3u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for byte in (0..=u8::MAX).cycle() {
        sim.simulator.set(data, byte);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb),
        "function control flow must not require a runtime call"
    );
    let mut reference = build().build_interpreter().unwrap();
    for (n, unknown) in [(0u8, 0u8), (1, 0), (5, 0), (31, 0), (3, 2)] {
        for (payload, mask) in [
            (0u8, 0u8),
            (0x37, 0),
            (0x80, 0),
            (0x28, 4),
            (0x31, 0x20),
            (0x80, 0x80),
        ] {
            sim.simulator
                .set_four_state(data, payload.into(), mask.into());
            sim.simulator
                .set_four_state(count, n.into(), unknown.into());
            reference.simulator.set_four_state(
                reference.signal("data"),
                payload.into(),
                mask.into(),
            );
            reference
                .simulator
                .set_four_state(reference.signal("count"), n.into(), unknown.into());
            sim.simulator.eval_comb().unwrap();
            reference.simulator.eval_comb().unwrap();
            assert_eq!(
                sim.get_four_state(q),
                reference.get_four_state(reference.signal("q")),
                "{n}/{unknown} {payload}/{mask}"
            );
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_function_repeat_checks_high_count_bits_before_clamping() {
    let src = "module Top(input bit tick, input logic signed [129:0] count, output wire [3:0] q);
        bit ready;
        initial begin @(posedge tick); ready=1; end
        function automatic [2:0] steps(input logic signed [129:0] n);
            logic [2:0] i;
            i=0;
            repeat (n) begin
                n=0;
                i=i+1;
                if (i==4) break;
            end
            return i;
        endfunction
        assign q[2:0]=steps(count);
        assign q[3]=tick;
    endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("repeat_count.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let count = sim.signal("count");
    let q = sim.signal("q");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for n in (1..=4u8).cycle() {
        sim.simulator.set(count, n);
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(q), (n.into(), 0u8.into()));
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert!(
                !sim.simulator
                    .backend
                    .interp_for_test()
                    .direct_needs_services(EntryKey::Comb)
            );
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    let bit = |n: usize| BigUint::from(1u8) << n;
    let zero = BigUint::default();
    for (value, mask, n) in [
        (bit(90), zero.clone(), 4u8),
        (bit(129) + 3u8, zero.clone(), 0),
        (2u8.into(), bit(94), 0),
        (zero.clone(), zero.clone(), 0),
        (3u8.into(), zero, 3),
    ] {
        sim.simulator.set_four_state(count, value, mask);
        sim.simulator.eval_comb().unwrap();
        assert_eq!(sim.get_four_state(q), (n.into(), 0u8.into()));
    }
}

#[test]
fn direct_real_loop_reports_a_stalled_step() {
    let source = "module Top(input bit clk, output int q);
        real r;
        always_ff @(posedge clk) begin
            q = 0;
            for (r = 1e20; r < 1e21; r = r + 1) q++;
        end
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("stall.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.is_direct());
    let error = sim.tick(sim.event("clk")).unwrap_err().to_string();
    assert!(error.contains("Non-progressing for loop"), "{error}");
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_case_operands_preserve_the_arithmetic_state_mode() {
    let src = "module Top(input bit clk, input logic [7:0] d, input bit [3:0] idx,
        input logic [70:0] wide, output wire mixed, rem0, quotient, rem_wide,
        power_x, exponent_x, negative_x, dividend_x, quotient_x, rem_wide_x);
        bit ready;
        initial begin @(posedge clk); ready=1; end
        assign mixed = (d[idx] === 1'bx) | ((d / idx) === 0);
        assign rem0 = ($signed(d) % $signed(idx)) === 0;
        assign quotient = (wide / idx) === 0;
        assign rem_wide = ($signed(wide) % $signed(idx)) === 0;
        assign power_x = (d[idx] ** 2) === 1'bx;
        assign exponent_x = (d ** d[idx]) === 8'hxx;
        assign negative_x = (d[idx] ** -1) === 1'bx;
        assign dividend_x = (d[idx] / 1'b0) === 1'bx;
        assign quotient_x = (d / idx) === 8'hxx;
        assign rem_wide_x = ($signed(wide) % $signed(idx)) === 71'bx;
    endmodule";
    for four in [false, true] {
        let build = || {
            crate::Simulation::from_sv_sources(
                vec![(src, std::path::Path::new("case_math.sv"))],
                "Top",
            )
            .four_state(four)
        };
        let mut reference = build().build_interpreter().unwrap();
        let mut sim = build().build_tiered().unwrap();
        let idx = sim.signal("idx");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for i in (0..16u8).cycle() {
            sim.simulator.set(idx, i);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls != 0 {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert!(
            !sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb)
        );
        let outputs = [
            "mixed",
            "rem0",
            "quotient",
            "rem_wide",
            "power_x",
            "exponent_x",
            "negative_x",
            "dividend_x",
            "quotient_x",
            "rem_wide_x",
        ];
        let mut differences = Vec::new();
        for i in (0..16u8).chain([0]) {
            let data = if i == 0 { 0x80u8 } else { 0x81u8 };
            let wide = (1u128 << 69) | u128::from(data);
            reference.simulator.set(reference.signal("d"), data);
            reference.simulator.set(reference.signal("wide"), wide);
            reference.simulator.set(reference.signal("idx"), i);
            reference.simulator.eval_comb().unwrap();
            sim.simulator.set(sim.signal("d"), data);
            sim.simulator.set(sim.signal("wide"), wide);
            sim.simulator.set(idx, i);
            sim.simulator.eval_comb().unwrap();
            for name in outputs {
                let want = reference.get_four_state(reference.signal(name));
                let got = sim.get_four_state(sim.signal(name));
                if i == 0 {
                    // The SV frontend guards a zero divisor with an explicit
                    // X, which survives until the case comparison in both modes.
                    let expected = match name {
                        "quotient_x" | "rem_wide_x" | "dividend_x" => true,
                        "negative_x" => four,
                        _ => false,
                    };
                    assert_eq!(
                        want,
                        (u8::from(expected).into(), 0u8.into()),
                        "reference four_state={four} {name}"
                    );
                }
                if want != got {
                    differences.push((i, name, got, want));
                }
            }
        }
        let stats = sim.hotspot_stats().unwrap();
        assert!(stats.compiled_calls >= 16, "{stats:?}");
        assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
        assert!(differences.is_empty(), "four_state={four}: {differences:?}");
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_case_selects_keep_masks_in_a_two_state_image() {
    let source = "module Top(input bit clk, input logic [7:0] d, input bit [7:0] b,
                         input bit [3:0] idx, output wire missing, zero, pair, bits, div_zero,
                         output wire from_logic, from_bit,
                         output wire [1:0] stored);
        bit ready;
        initial begin @(posedge clk); ready=1; end
        assign from_logic = d[d[idx]] === 1'bx;
        assign from_bit = d[b[idx]] === 1'bx;
        assign missing = d[idx] === 1'bx;
        assign zero = d[idx] === 1'b0;
        assign pair = d[idx+:2] !== 2'bx1;
        assign bits = b[idx] === 1'b0;
        assign stored = d[idx+:2];
        // Other expressions still use two-state arithmetic in the same entry.
        assign div_zero = (d / idx) == 0;
    endmodule";
    let build = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("case_select.sv"))],
            "Top",
        )
        .four_state(false)
    };
    let mut reference = build().build_interpreter().unwrap();
    reference.simulator.set(reference.signal("d"), 0x80u8);
    reference.simulator.set(reference.signal("b"), 0x80u8);
    let mut sim = build().build_tiered().unwrap();
    let idx = sim.signal("idx");
    sim.simulator.set(sim.signal("d"), 0x80u8);
    sim.simulator.set(sim.signal("b"), 0x80u8);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..16u8).cycle() {
        sim.simulator.set(idx, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb)
    );
    for (i, expect) in [
        (0u8, [0u8, 1, 1, 1, 0]),
        (6, [0, 1, 1, 1, 2]),
        (7, [0, 0, 0, 0, 1]),
        (8, [1, 0, 1, 1, 0]),
        (15, [1, 0, 1, 1, 0]),
    ] {
        reference.simulator.set(reference.signal("idx"), i);
        reference.simulator.eval_comb().unwrap();
        sim.simulator.set(idx, i);
        sim.simulator.eval_comb().unwrap();
        for (name, want) in [("from_logic", u8::from(i >= 8)), ("from_bit", 0)] {
            assert_eq!(
                reference.get(reference.signal(name)),
                want.into(),
                "interpreter {name} at {i}"
            );
            assert_eq!(
                sim.get(sim.signal(name)),
                want.into(),
                "compiled {name} at {i}"
            );
        }
        assert_eq!(
            sim.get(sim.signal("div_zero")),
            u8::from(i == 0).into(),
            "division index {i}"
        );
        for (signal, value) in ["missing", "zero", "pair", "bits", "stored"]
            .into_iter()
            .zip(expect)
        {
            assert_eq!(
                sim.get(sim.signal(signal)),
                value.into(),
                "{signal} index {i}"
            );
        }
    }
    let stats = sim.hotspot_stats().unwrap();
    assert_eq!(stats.failed_entries, 0);
    assert_eq!(stats.rejected_entries, 0);
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_packed_windows_cover_crossings_and_pad_outside_bits() {
    let source = "module Top(input bit clk,input logic [4095:0] d,input logic [31:0] at,
                           output wire [7:0] q,output wire [63:0] word);
        bit ready;
        initial begin @(posedge clk); ready=1; end
        assign q=d[at+:8];
        assign word=d[at+:64];
    endmodule";
    let build = || {
        crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("packed_window.sv"))],
            "Top",
        )
        .four_state(true)
    };
    let mut sim = build().build_tiered().unwrap();
    let mut reference = build().build_interpreter().unwrap();
    let at = sim.signal("at");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(at, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!(stats.failed_entries, 0);
            assert_eq!(stats.rejected_entries, 0);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    assert!(
        !sim.simulator
            .backend
            .interp_for_test()
            .direct_needs_services(EntryKey::Comb)
    );
    let value = BigUint::from_bytes_le(&(0..512).map(|i| (i * 13 + 7) as u8).collect::<Vec<_>>());
    let mask = BigUint::from_bytes_le(&(0..512).map(|i| (i * 5 + 23) as u8).collect::<Vec<_>>());
    sim.simulator
        .set_four_state(sim.signal("d"), value.clone(), mask.clone());
    reference
        .simulator
        .set_four_state(reference.signal("d"), value, mask);
    for (start, xz) in [
        (0u32, 0u32),
        (1, 0),
        (62, 0),
        (63, 0),
        (64, 0),
        (4015, 0),
        (4032, 0),
        (4093, 0),
        (4095, 0),
        (4096, 0),
        (u32::MAX, 0),
        (1, 1),
        (0, 1 << 31),
    ] {
        sim.simulator.set_four_state(at, start.into(), xz.into());
        reference
            .simulator
            .set_four_state(reference.signal("at"), start.into(), xz.into());
        sim.simulator.eval_comb().unwrap();
        reference.simulator.eval_comb().unwrap();
        for name in ["q", "word"] {
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                reference.get_four_state(reference.signal(name)),
                "{name} [{start}/{xz}]"
            );
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_streams_gather_chunks_and_both_logic_planes() {
    let source = "module Top(input bit clk, input logic [69:0] d, input logic [5:0] tail,
            output wire [69:0] bits,output wire [75:0] chunks,output wire [79:0] padded);
        bit ready;
        initial begin @(posedge clk); ready=1; end
        assign bits={<<{d}};
        assign chunks={<<5{d,tail}};
        assign padded={>>{d,tail}};
    endmodule";
    for four in [false, true] {
        let build = || {
            crate::Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("streams.sv"))],
                "Top",
            )
            .four_state(four)
        };
        let mut sim = build().build_tiered().unwrap();
        let mut reference = build().build_interpreter().unwrap();
        let tail = sim.signal("tail");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for n in (0..64u8).cycle() {
            sim.simulator.set(tail, n);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls > 0 {
                assert_eq!(stats.failed_entries, 0);
                assert_eq!(stats.rejected_entries, 0);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert!(
            !sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb)
        );
        for i in 0..8u32 {
            let data =
                (BigUint::from(0x35u32) << 64usize) | BigUint::from(0xa58269c17u64.rotate_left(i));
            let mask = if four {
                (BigUint::from(0x2bu32) << 64usize)
                    | BigUint::from(0x8040900214048081u64.rotate_left(i))
            } else {
                BigUint::default()
            };
            let lo = BigUint::from(0x35 ^ i);
            let xz = BigUint::from(if four { 0x2au32 } else { 0 });
            for (name, v, m) in [("d", data, mask), ("tail", lo, xz)] {
                sim.simulator
                    .set_four_state(sim.signal(name), v.clone(), m.clone());
                reference
                    .simulator
                    .set_four_state(reference.signal(name), v, m);
            }
            sim.simulator.eval_comb().unwrap();
            reference.simulator.eval_comb().unwrap();
            for name in ["bits", "chunks", "padded"] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    reference.get_four_state(reference.signal(name)),
                    "{name}, {i}, four={four}"
                );
            }
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_array_arguments_restore_automatic_lanes_in_both_planes() {
    for width in [3usize, 13, 65] {
        let top = width - 1;
        let last = 3 * width - 1;
        let src = format!(
            "module Top(input logic [{last}:0] d, output wire [{last}:0] y);
              logic [{top}:0] words [0:2];
              for(genvar i=0;i<3;i++) assign words[i]=d[i*{width} +: {width}];
              function automatic logic [{last}:0] reorder(input logic [{top}:0] arg[7:5]);
                 return {{arg[6],arg[5],arg[7]}};
              endfunction
              assign y=reorder(words);
            endmodule"
        );
        let build = || {
            crate::Simulation::from_sv_sources(
                vec![(src.as_str(), std::path::Path::new("array_arg.sv"))],
                "Top",
            )
            .four_state(true)
        };
        let mut sim = build().build_tiered().unwrap();
        let mut plain = build().build_interpreter().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for i in (0..64u8).cycle() {
            sim.simulator.set(sim.signal("d"), i);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls > 0 {
                assert_eq!(stats.failed_entries, 0);
                assert_eq!(stats.rejected_entries, 0);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert!(
            !sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb),
            "lane width {width}"
        );
        for i in 0..3 * width {
            let bit = |shift| BigUint::from(1u8) << ((i + shift) % (3 * width));
            let d = bit(0) | bit(width);
            let m = bit(0) | bit(width + 1);
            sim.simulator
                .set_four_state(sim.signal("d"), d.clone(), m.clone());
            plain.simulator.set_four_state(plain.signal("d"), d, m);
            sim.simulator.eval_comb().unwrap();
            plain.simulator.eval_comb().unwrap();
            assert_eq!(
                sim.get_four_state(sim.signal("y")),
                plain.get_four_state(plain.signal("y")),
                "width={width} bit={i}"
            );
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_powers_cover_signed_exponents_and_unknown_operands() {
    let src = "module Top(input logic signed [64:0] a,input logic signed [7:0] b,
                  input logic [65:0] u, output wire [64:0] y,z,magnitude,
                  output wire [2:0] tests);
        assign y=a**b;
        assign z=a**u;
        assign magnitude=$unsigned(a)**b;
        for (genvar i=0;i<3;i++) assign tests[i]=u >= 2**i;
    endmodule";
    let all = (&BigUint::from(1u8) << 65usize) - 1u8;
    let high = BigUint::from(1u8) << 65usize;
    let zero = BigUint::default();
    for four in [false, true] {
        let build = || {
            crate::Simulation::from_sv_sources(
                vec![(src, std::path::Path::new("powers.sv"))],
                "Top",
            )
            .four_state(four)
        };
        let mut sim = build().build_tiered().unwrap();
        let mut reference = build().build_interpreter().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for i in (0..64u8).cycle() {
            sim.simulator.set(sim.signal("u"), i);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls > 0 {
                assert_eq!(stats.failed_entries, 0);
                assert_eq!(stats.rejected_entries, 0);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert!(
            !sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb)
        );
        for base in [
            zero.clone(),
            1u8.into(),
            3u8.into(),
            all.clone(),
            &all - 1u8,
        ] {
            for n in [0u8, 1, 2, 3, 4, 65, 127, 128, 254, 255] {
                for pos in 0..if four { 4 } else { 1 } {
                    let mask = |i, w| {
                        if pos == i {
                            BigUint::from(1u8) << w
                        } else {
                            zero.clone()
                        }
                    };
                    let unsigned = if n > 127 { &high + n } else { BigUint::from(n) };
                    for (name, v, m) in [
                        ("a", base.clone(), mask(1, 64usize)),
                        ("b", n.into(), mask(2, 7)),
                        ("u", unsigned, mask(3, 65)),
                    ] {
                        sim.simulator
                            .set_four_state(sim.signal(name), v.clone(), m.clone());
                        reference
                            .simulator
                            .set_four_state(reference.signal(name), v, m);
                    }
                    sim.simulator.eval_comb().unwrap();
                    reference.simulator.eval_comb().unwrap();
                    for name in ["y", "z", "magnitude", "tests"] {
                        let value = sim.get_four_state(sim.signal(name));
                        assert_eq!(
                            value,
                            reference.get_four_state(reference.signal(name)),
                            "{name} a={base} n={n} mask={pos} four={four}"
                        );
                        if pos == 0 && base == all && n >= 128 && name == "magnitude" {
                            assert_eq!(value, (zero.clone(), zero.clone()));
                        }
                        if pos == 1 && name != "tests" {
                            assert_eq!(value, (all.clone(), all.clone()));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_array_ports_copy_logical_lanes_without_padding() {
    for (lane, len) in [(3usize, 3usize), (13, 5), (65, 3)] {
        let last = len - 1;
        let width = lane * len;
        let hi = width - 1;
        let top = lane - 1;
        let src = format!(
            "module Child(input wire [{top}:0] a [0:{last}], output wire [{hi}:0] q);
            for (genvar i=0;i<{len};i++) begin:outs
                assign q[i*{lane} +: {lane}] = a[i];
            end
        endmodule
        module Top(input bit clk, input logic [{hi}:0] d, output wire [{hi}:0] q);
            bit ready;
            initial begin @(posedge clk); ready=1; end
            wire [{top}:0] w[0:{last}];
            for(genvar i=0;i<{len};i++) begin:ins
                assign w[i] = d[i*{lane} +: {lane}];
            end
            Child c(.a(w),.q(q));
        endmodule"
        );
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("array_port.sv"))],
            "Top",
        )
        .four_state(true)
        .build_tiered()
        .unwrap();
        let d = sim.signal("d");
        let q = sim.signal("q");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        for i in (0..=u8::MAX).cycle() {
            sim.simulator.set(d, i);
            sim.simulator.eval_comb().unwrap();
            let stats = sim.hotspot_stats().unwrap();
            if stats.compiled_calls != 0 {
                assert_eq!(stats.failed_entries, 0);
                assert_eq!(stats.rejected_entries, 0);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{stats:?}");
        }
        assert!(
            !sim.simulator
                .backend
                .interp_for_test()
                .direct_needs_services(EntryKey::Comb),
            "array port copy needs a service for {len} elements of {lane} bits"
        );
        for i in 0..width {
            // Move X and Z through both ends of every element.
            let bit = |b| BigUint::from(1u8) << (b % width);
            let value = bit(i) | bit(i + 2);
            let mask = bit(i) | bit(i + 1);
            sim.simulator.set_four_state(d, value.clone(), mask.clone());
            sim.simulator.eval_comb().unwrap();
            assert_eq!(sim.get_four_state(q), (value, mask), "{len}x{lane} bit {i}");
        }
    }
}

#[cfg(all(hotspot_jit, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[test]
fn compiled_feedback_pass_probes_an_entire_array_copy() {
    let src = "module Child(input wire [12:0] a [0:4], output wire [64:0] q);
            for (genvar i=0;i<5;i++) begin:outs
                assign q[i*13 +: 13] = a[i];
            end
        endmodule
        module Top(input bit invert, input logic [64:0] d, output wire [64:0] q, a, b);
            bit ready;
            initial begin @(posedge invert); ready=1; end
            wire [12:0] w[0:4];
            for(genvar i=0;i<5;i++) begin:ins
                assign w[i] = d[i*13 +: 13];
            end
            Child c(.a(w),.q(q));
            assign a = invert ? ~b : q;
            assign b = a;
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("feedback_array.sv"))],
        "Top",
    )
    .four_state(true)
    .build_tiered()
    .unwrap();
    let invert = sim.signal("invert");
    sim.simulator.set(invert, 0u8);
    let d = sim.signal("d");
    let outputs = [sim.signal("q"), sim.signal("a"), sim.signal("b")];
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for i in (0..=u8::MAX).cycle() {
        sim.simulator.set(d, i);
        sim.simulator.eval_comb().unwrap();
        let stats = sim.hotspot_stats().unwrap();
        if stats.compiled_calls != 0 {
            assert_eq!((stats.failed_entries, stats.rejected_entries), (0, 0));
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{stats:?}");
    }
    let interp = sim.simulator.backend.interp_for_test();
    assert!(
        !interp.direct_needs_services(EntryKey::Comb),
        "a copy must stay native beside feedback"
    );
    for i in 0..65usize {
        let bit = |n: usize| BigUint::from(1u8) << (n % 65);
        let value = bit(i) | bit(i + 2);
        let mask = bit(i) | bit(i + 1);
        sim.simulator.set_four_state(d, value.clone(), mask.clone());
        sim.simulator.eval_comb().unwrap();
        for output in outputs {
            assert_eq!(
                sim.get_four_state(output),
                (value.clone(), mask.clone()),
                "bit {i}"
            );
        }
    }
    sim.simulator.set(invert, 1u8);
    assert_eq!(
        sim.simulator.eval_comb(),
        Err(SimulatorErrorCode::DetectedTrueLoop)
    );
}

#[test]
fn direct_continuous_call_uses_the_formals_declared_array_bounds() {
    let source = "module Top(input bit [7:0] x, output bit [7:0] y);
        bit [7:0] words[0:1];
        assign words[0] = x;
        assign words[1] = ~x;
        function automatic bit [7:0] pick(input bit [7:0] a[5:4]);
            return a[4];
        endfunction
        assign y = pick(words);
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let [x, y] = ["x", "y"].map(|name| sim.signal(name));
    for n in [0x0fu8, 0x81] {
        sim.set(x, n);
        sim.eval_comb().unwrap();
        assert_eq!(sim.get_as::<u8>(y), !n);
    }
}

#[test]
fn direct_interconnect_resolves_wired_drivers_per_bit() {
    let source = "module A(inout wand [3:0] a, inout wor [3:0] b);
        assign a = 4'b0zzx;
        assign b = 4'b0zzx;
    endmodule
    module B(inout wire [3:0] a, inout wire [3:0] b);
        assign a = 4'b1z10;
        assign b = 4'b1z10;
    endmodule
    module Check(input wire [3:0] a, input wire [3:0] b, output bit ok);
        assign ok = (a === 4'b0z10) && (b === 4'b1z1x);
    endmodule
    module Top(output bit ok);
        interconnect i, j;
        A first(i,j);
        B second(i,j);
        Check check_values(i,j,ok);
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("top.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    sim.eval_comb().unwrap();
    assert_eq!(sim.get_as::<u8>(sim.signal("ok")), 1);
}

#[test]
fn direct_sv_recursive_children_capture_each_return_at_runtime() {
    let source = "`timescale 1ns/1ns
        module Top(output bit [7:0] marks, output int count);
            int depth = 4;
            task automatic mark(input int lane);
                marks[lane] <= #2 1;
            endtask
            function automatic void visit(input int i);
                count++;
                if (i > 0) visit(i - 1);
                fork mark(i); join_none
            endfunction
            initial begin
                visit(depth);
                depth = 0;
                #1 visit(depth);
            end
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("recursive.sv"))],
        "Top",
    )
    .build_interpreter()
    .unwrap();
    assert!(sim.simulator.backend.is_direct());
    sim.run_until(1).unwrap();
    let checkpoint = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("marks")), 31u8.into());
        assert_eq!(sim.get(sim.signal("count")), 6u8.into());
        sim.restore(&checkpoint).unwrap();
    }
}

#[test]
fn direct_wait_rearms_between_coincident_nba_and_clocked_update() {
    let source = "`timescale 1ns/1ns
        module Top(output bit [7:0] wakes);
          bit clk, pending, q;
          always #2 clk <= ~clk;
          always_ff @(posedge clk) q <= ~q;
          initial #17 pending <= #1 1;
          initial forever begin @(pending or q); wakes++; end
        endmodule";
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(source, std::path::Path::new("rearm.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    let wakes = sim.signal("wakes");
    sim.run_until(17).unwrap();
    assert_eq!(sim.get(wakes), 4u8.into());
    // At 18 the pending write and clock publish together. The wait
    // runs and rearms before q publishes in the next NBA iteration.
    sim.run_until(19).unwrap();
    assert_eq!(sim.get(wakes), 6u8.into());
}

#[test]
fn direct_zero_fills_preserve_surrounding_planes_and_loop_yields() {
    // Cross the direct kernel's backedge budget and restart with a partially
    // filled RAM. The two declaration orders have opposite physical strides.
    let src = r#"`timescale 1fs/1fs
        module Top(output wire [31:0] position, output wire [63:0] probe);
            integer i;
            logic [7:0] up [0:65542];
            logic [7:0] down [65542:0];
            initial begin
                up[0] = 8'hz5;
                down[65542] = 8'hx3;
                for (i=1; i<65542; i=i+1) begin
                    up[i] = 8'h00;
                    down[i] = 8'h00;
                end
            end
            assign position=i;
            assign probe={up[0], down[65542], up[1], down[1], up[65536],
                          down[65536], up[65541], down[65541]};
        endmodule"#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("ram_fill.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("position")),
        (65542u32.into(), 0u8.into())
    );
    assert_eq!(
        sim.get_four_state(sim.signal("probe")),
        (
            0x05f3_0000_0000_0000u64.into(),
            0xf0f0_0000_0000_0000u64.into()
        )
    );
}

#[test]
fn direct_zero_fill_checks_every_store_before_writing_a_range() {
    // A later write observes the *next* element, before it is cleared.
    // Once the loop index crosses the end of the array, writes must miss.
    let src = r#"`timescale 1fs/1fs
        module Top(output wire [23:0] probe);
            integer i;
            logic [7:0] data[0:63], copy[0:63];
            initial begin
                data[31]=8'hac;
                for(i=0; i<67; i=i+1) begin
                    data[i]=0;
                    copy[i]=data[i+1];
                end
            end
            assign probe={copy[30],data[31],copy[63]};
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("fill_dependencies.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("probe")),
        (0xac00ffu32.into(), 255u8.into())
    );
}

#[test]
fn direct_ram_transfer_preserves_both_planes_and_restarts_after_a_yield() {
    let src = r#"`timescale 1fs/1fs
        module Top(output wire [31:0] position, output wire [47:0] probe);
            integer i;
            logic [7:0] src [0:65540];
            logic [7:0] dst [65540:0];
            initial begin
                src[1]=8'hz6; src[2]=8'hxa; src[65536]=8'ha2; src[65537]=8'hbf;
                dst[0]=8'h5b; dst[65538]=8'h73;
                for(i=1; i<65538; i=i+1) dst[i]=src[i];
            end
            assign position=i;
            assign probe={dst[0],dst[1],dst[2],dst[65536],dst[65537],dst[65538]};
        endmodule"#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("ram_copy.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("position")),
        (65538u32.into(), 0u8.into())
    );
    assert_eq!(
        sim.get_four_state(sim.signal("probe")),
        (0x5b06_faa2_bf73u64.into(), 0x00f0_f000_0000u64.into())
    );
}

#[test]
fn direct_ram_transfer_packs_bytes_and_preserves_both_indices() {
    let src = r#"`timescale 1fs/1fs
        module Top(output wire [63:0] position, output wire [47:0] probe);
            integer i,j;
            logic [7:0] src[127:0];
            logic [15:0] dst[0:63];
            initial begin
                src[0]=8'hz5; src[1]=8'h97;
                src[2]=8'h2a; src[3]=8'hx4;
                src[126]=8'h81; src[127]=8'hb7;
                j=0;
                for(i=0; i<64; i=j/2) begin
                    dst[i][7:0]=(^src[j] === 1'bx) ? 8'h00 : src[j];
                    j=j+1;
                    dst[i][15:8]=src[j];
                    j=j+1;
                end
            end
            assign position={i,j};
            assign probe={dst[0],dst[1],dst[63]};
        endmodule"#;
    let mut sim =
        crate::Simulation::from_sv_sources(vec![(src, std::path::Path::new("ram_pack.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("position")),
        ((64u64 << 32 | 128).into(), 0u8.into())
    );
    assert_eq!(
        sim.get_four_state(sim.signal("probe")),
        (0x9700_f42a_b781u64.into(), 0xf000_0000u32.into())
    );
}

#[test]
fn direct_ram_transfer_respects_aliases_and_clipped_ranges() {
    let src = r#"`timescale 1fs/1fs
        module Top(output wire [31:0] probe);
            integer i;
            logic [7:0] src[0:63],dst[0:64];
            initial begin
                src[0]=8'h67; src[63]=8'h59;
                for(i=0; i<65; i=i+1) begin
                    dst[i]=src[i];
                    src[i+1]=src[i];
                end
            end
            assign probe={dst[0],dst[63],dst[64],src[63]};
        endmodule"#;
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(src, std::path::Path::new("ram_alias.sv"))],
        "Top",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("probe")),
        (0x6767_ff67u32.into(), 0xff00u32.into())
    );
}

#[test]
fn direct_wide_part_publication_keeps_earlier_nonblocking_lanes() {
    let source = r#"module Top(input logic clk,input logic [8:0] pos,input logic [141:0] d,
        output logic [283:0] q);
        always_ff @(posedge clk) begin
            q <= '1;
            q[0+:71] <= d[70:0];
            q[pos+:142] <= d;
        end
    endmodule"#;
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("field.sv"))], "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
    let clk = sim.event("clk");
    let [pos, d, q] = ["pos", "d", "q"].map(|name| sim.signal(name));
    let data = (low_mask(83) << 51usize) | low_mask(16);
    let mask = low_mask(90) << 37usize;
    sim.set_four_state(d, data.clone(), mask.clone());
    for bit in [63usize, 71, 142, 213, 283, 305] {
        sim.set(pos, bit as u16);
        sim.tick(clk).unwrap();
        let merge = |plane: &BigUint, initial: BigUint| {
            let first = (initial & (low_mask(284) ^ low_mask(71))) | (plane & low_mask(71));
            let field = (low_mask(142) << bit) & low_mask(284);
            (first & (low_mask(284) ^ &field)) | ((plane << bit) & field)
        };
        assert_eq!(
            sim.get_four_state(q),
            (merge(&data, low_mask(284)), merge(&mask, BigUint::zero())),
            "{bit}"
        );
    }
}
