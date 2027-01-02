#[path = "test_utils/mod.rs"]
#[macro_use]
#[allow(unused_macros)]
mod test_utils;

#[cfg(test)]
mod tests {
    use celox::{IOContext, SimBackend, SimulatorBuilder};
    use std::fs;
    use std::path::Path;

    #[test]
    fn test_vcd_generation() {
        let code = r#"
        module Top (
            a: input logic<8>,
            b: output logic<8>,
        ) {
            assign b = a;
        }
        "#;

        let vcd_path = "test_output.vcd";
        let mut sim = SimulatorBuilder::new(code, "Top")
            .vcd(vcd_path)
            .build()
            .unwrap();

        let a = sim.signal("a");
        sim.modify(|ctx: &mut IOContext| {
            ctx.set(a, 8u8);
        })
        .unwrap();

        sim.dump(0);
        sim.dump(10);
        sim.flush_vcd().unwrap();

        assert!(Path::new(vcd_path).exists());
        let content = fs::read_to_string(vcd_path).unwrap();
        assert!(content.contains("$var wire 8"));
        assert!(content.contains("#0"));
        assert!(content.contains("#10"));

        fs::remove_file(vcd_path).unwrap();
    }

    /// VCD descriptors assume contiguous packed storage, so a tiered build
    /// that records traces must lay out unpacked arrays packed instead of the
    /// element-strided form its compiled tier prefers. Regression guard for
    /// the tiered factories that create their VCD writer post-build. The
    /// dynamically indexed array matters: only designs that would otherwise
    /// adopt element-strided storage expose the divergence.
    #[test]
    fn test_tiered_vcd_matches_packed_reference_for_unpacked_arrays() {
        let code = r#"
        module Top (
            clk: input clock,
            rst: input reset,
            d: input logic<3>,
            widx: input logic<2>,
            ridx: input logic<2>,
            q0: output logic<3>,
        ) {
            var mem: logic<3>[4];
            always_ff (clk, rst) {
                if_reset {
                    mem[0] = 3'd0;
                } else {
                    mem[widx] = d;
                }
            }
            assign q0 = mem[ridx];
        }
        "#;

        let reference_path = "test_vcd_packed_reference.vcd";
        let tiered_path = "test_vcd_tiered.vcd";

        let mut reference = SimulatorBuilder::new(code, "Top")
            .vcd(reference_path)
            .build_interpreter()
            .unwrap();
        let mut tiered = SimulatorBuilder::new(code, "Top")
            .vcd(tiered_path)
            .build_tiered()
            .unwrap();

        assert!(
            tiered.layout().unpacked_arrays.is_empty(),
            "VCD recording must force the packed layout for tiered builds"
        );

        // Sanity: without VCD the same build adopts element-strided storage
        // for `mem` on hosts whose default compiled tier is native, so the
        // trace comparison really exercises both layouts. Cross-codegen
        // builds default to Cranelift, whose tiered target layout is packed
        // either way.
        if native_default_compiled_tier() {
            let strided = SimulatorBuilder::new(code, "Top").build_tiered().unwrap();
            assert_eq!(
                strided.layout().unpacked_arrays.len(),
                1,
                "expected `mem` to be element-strided when not recording VCD"
            );
        }

        drive(&mut reference);
        dump_at(&mut reference, 10);

        drive(&mut tiered);
        dump_at(&mut tiered, 10);

        reference.flush_vcd().unwrap();
        tiered.flush_vcd().unwrap();
        assert_eq!(without_date(reference_path), without_date(tiered_path));

        fs::remove_file(reference_path).unwrap();
        fs::remove_file(tiered_path).unwrap();
    }

    /// Whether the host's default compiled tier is the native backend.
    ///
    /// Mirrors the crate's `native_is_default_target` selection, which is
    /// not public; cross-codegen builds fall back to Cranelift.
    fn native_default_compiled_tier() -> bool {
        #[cfg(any(
            all(target_arch = "x86_64", not(feature = "arm64-codegen")),
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        {
            true
        }
        #[cfg(not(any(
            all(target_arch = "x86_64", not(feature = "arm64-codegen")),
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        )))]
        {
            false
        }
    }

    /// Identical stimulus for every backend under comparison.
    fn drive<B: SimBackend>(sim: &mut celox::Simulator<B>) {
        let rst = sim.signal("rst");
        let d = sim.signal("d");
        let widx = sim.signal("widx");
        sim.modify(|io| {
            io.set(rst, 1u8);
        })
        .unwrap();
        tick(sim, 1);
        for lane in 0..4u8 {
            sim.modify(|io| {
                io.set(rst, 0u8);
                io.set(d, lane + 1);
                io.set(widx, lane);
            })
            .unwrap();
            tick(sim, 1);
        }
    }

    fn dump_at<B: SimBackend>(sim: &mut celox::Simulator<B>, timestamp: u64) {
        sim.dump(timestamp);
    }

    fn tick<B: SimBackend>(sim: &mut celox::Simulator<B>, ticks: usize) {
        let clk = sim
            .named_events()
            .iter()
            .find(|event| event.name == "clk")
            .expect("clk event")
            .id;
        sim.tick_by_id_n(clk, ticks as u32).unwrap();
    }

    /// File contents with the `$date` block removed so runs are comparable.
    fn without_date(path: &str) -> String {
        let mut out = String::new();
        let mut in_date_block = false;
        for line in fs::read_to_string(path).unwrap().lines() {
            if in_date_block {
                if line.trim() == "$end" {
                    in_date_block = false;
                }
                continue;
            }
            if line.trim() == "$date" {
                in_date_block = true;
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// A tick whose two level stores nothing observes skips them; a VCD of
    /// ticks is the same as one of periods whose levels are stored.
    #[test]
    fn test_vcd_of_ticks_matches_stored_periods() {
        let code = r#"
        module Top (
            clk: input clock,
            rst: input reset,
            cnt: output logic<8>,
        ) {
            always_ff (clk, rst) {
                if_reset {
                    cnt = 0;
                } else {
                    cnt += 1;
                }
            }
        }
        "#;
        for four_state in [false, true] {
            let ticked_path = format!("test_vcd_ticks_{four_state}.vcd");
            let stored_path = format!("test_vcd_stored_periods_{four_state}.vcd");
            let run = |path: &str, stored: bool| {
                let mut sim = SimulatorBuilder::new(code, "Top")
                    .four_state(four_state)
                    .vcd(path)
                    .build()
                    .unwrap();
                let clk = sim.event("clk");
                assert!(
                    !sim.event_edges()[celox::EventHandle::id(&clk)].level_read,
                    "nothing reads the level of clk"
                );
                let rst = sim.signal("rst");
                sim.modify(|io| io.set(rst, 0u8)).unwrap();
                for period in 0..6u64 {
                    if period == 2 {
                        sim.modify(|io| io.set(rst, 1u8)).unwrap();
                    }
                    if stored {
                        sim.active_edge(clk).unwrap();
                        sim.inactive_edge(clk).unwrap();
                    } else {
                        sim.tick(clk).unwrap();
                    }
                    sim.dump(10 * period);
                }
                sim.flush_vcd().unwrap();
            };
            run(&ticked_path, false);
            run(&stored_path, true);
            assert_eq!(without_date(&ticked_path), without_date(&stored_path));
            fs::remove_file(ticked_path).unwrap();
            fs::remove_file(stored_path).unwrap();
        }
    }
}

mod activity {
    use celox::{SimBackend, Simulator, SimulatorBuilder, VcdWriter};
    use num_bigint::BigUint;

    const SOURCE: &str = r#"
        module Top (
            clk: input clock, rst: input reset,
            enable: input logic, index: input logic<3>, data: input logic<65>,
            q: output logic<65>, alias_out: output logic<65>, comb: output logic<65>,
            read: output logic<9>,
        ) {
            var mem: logic<9>[8];
            assign alias_out = data;
            assign comb = data ^ (data << 1);
            assign read = mem[index];
            always_ff (clk, rst) {
                if_reset {
                    q = 0;
                    mem = '0;
                } else if enable {
                    q = data;
                    mem[index] = data[0+:9];
                }
            }
        }
    "#;

    fn commands(bytes: &[u8]) -> Vec<vcd::Command> {
        let mut parser = vcd::Parser::new(bytes);
        parser.parse_header().unwrap();
        parser.map(Result::unwrap).collect()
    }

    #[test]
    fn invalid_external_values_preserve_backend_activity_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let sim = SimulatorBuilder::new(
            "module Top (a: input logic<8>, q: output logic<8>) { assign q = a + 1; }",
            "Top",
        )
        .vcd(dir.path().join("unused.vcd"))
        .build_cranelift()
        .unwrap();
        let input = sim.signal_layout(sim.signal("a"));
        let descs = sim.build_vcd_descs(false);
        let mut backend = sim.into_backend();
        let mut writer = VcdWriter::from_writer(Vec::new(), &descs);
        let mut reference = VcdWriter::from_writer(Vec::new(), &descs);
        let external_descs = [celox_runtime::VcdExternalSignalDesc {
            scope: "component".into(),
            name: "state".into(),
            width: 8,
        }];
        writer.add_external_signals(&external_descs).unwrap();
        reference.add_external_signals(&external_descs).unwrap();

        for time in 0..3u64 {
            backend.set(input, time as u8);
            backend.eval_comb().unwrap();
            let external = [(BigUint::from(time), BigUint::default())];
            if time != 0 {
                // Both missing and excess values are recoverable input errors.
                // Retry without another memory write to expose lost activity.
                let invalid = vec![external[0].clone(); if time == 1 { 0 } else { 2 }];
                let before = writer.statistics();
                let error = writer
                    .dump_backend(time, &mut backend, &invalid)
                    .unwrap_err();
                assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
                assert_eq!(writer.statistics().comparisons, before.comparisons);
            }
            writer.dump_backend(time, &mut backend, &external).unwrap();
            let (ptr, size) = backend.memory_as_ptr();
            // SAFETY: backend owns this memory and is not mutated during the dump.
            let memory = unsafe { std::slice::from_raw_parts(ptr, size) };
            reference
                .dump_with_external(time, memory, &external)
                .unwrap();
        }

        assert_eq!(
            commands(&writer.into_inner().unwrap()),
            commands(&reference.into_inner().unwrap())
        );
    }

    #[test]
    fn timestamp_errors_preserve_backend_activity_for_retry() {
        #[derive(Default)]
        struct FailWrites {
            bytes: Vec<u8>,
            failures: usize,
        }
        impl std::io::Write for FailWrites {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if let Some(remaining) = self.failures.checked_sub(1) {
                    self.failures = remaining;
                    return Err(std::io::ErrorKind::Other.into());
                }
                self.bytes.extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        for failures in [1, 3] {
            for new_activity in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                // Separate physical groups keep both the original write and a
                // write between retries on the sparse comparison path.
                let sim = SimulatorBuilder::new(
                    "module Top (
                        a: input logic<512>, b: input logic<512>,
                        c: input logic<512>, d: input logic<512>,
                        e: input logic<512>, f: input logic<512>,
                    ) {}",
                    "Top",
                )
                .vcd(dir.path().join("unused.vcd"))
                .build_cranelift()
                .unwrap();
                let a = sim.signal_layout(sim.signal("a"));
                let b = sim.signal_layout(sim.signal("b"));
                let descs = sim.build_vcd_descs(false);
                let mut backend = sim.into_backend();
                let mut writer = VcdWriter::from_writer(FailWrites::default(), &descs);
                let mut reference = VcdWriter::from_writer(Vec::new(), &descs);
                writer.dump_backend(0, &mut backend, &[]).unwrap();
                let (ptr, size) = backend.memory_as_ptr();
                // SAFETY: backend owns this memory and is not mutated during the dump.
                reference
                    .dump(0, unsafe { std::slice::from_raw_parts(ptr, size) })
                    .unwrap();
                writer.flush().unwrap();
                reference.flush().unwrap();

                // Fill the 256 KiB output buffer exactly with eight-byte
                // timestamp lines (`#100000\n` onwards). The next timestamp
                // must flush it before accepting any new bytes, so a sink
                // error occurs after consuming activity but before comparing
                // or updating any cached signal values.
                for timestamp in 100_000..100_000 + 256 * 1024 / 8 {
                    writer
                        .dump_with_activity(timestamp, &[], &[], Some(&[]))
                        .unwrap();
                    reference
                        .dump_with_activity(timestamp, &[], &[], Some(&[]))
                        .unwrap();
                }

                backend.set_wide(a, BigUint::from(11u8));
                writer.get_mut().failures = failures;
                let before = writer.statistics().comparisons;
                for attempt in 0..failures {
                    let error = writer.dump_backend(200_000, &mut backend, &[]).unwrap_err();
                    assert_eq!(error.kind(), std::io::ErrorKind::Other);
                    assert_eq!(writer.statistics().comparisons, before);
                    if new_activity {
                        // Include repeated notifications as well as a different
                        // group, without another write to the original group.
                        backend.set_wide(b, BigUint::from(22 + attempt));
                    }
                }
                writer.dump_backend(200_000, &mut backend, &[]).unwrap();
                let (ptr, size) = backend.memory_as_ptr();
                // SAFETY: backend owns this memory and is not mutated during the dump.
                reference
                    .dump(200_000, unsafe { std::slice::from_raw_parts(ptr, size) })
                    .unwrap();
                assert_eq!(
                    writer.statistics().comparisons - before,
                    1 + u64::from(new_activity),
                    "retry must visit each pending group exactly once"
                );
                let after = writer.statistics().comparisons;
                writer.dump_backend(200_000, &mut backend, &[]).unwrap();
                assert_eq!(writer.statistics().comparisons, after);
                assert_eq!(
                    commands(&writer.into_inner().unwrap().bytes),
                    commands(&reference.into_inner().unwrap()),
                    "failures={failures}, new_activity={new_activity}"
                );
            }
        }
    }

    fn compare<B: SimBackend>(mut sim: Simulator<B>, path: &std::path::Path, four_state: bool) {
        assert!(sim.layout().trace.is_some());
        let descs = sim.build_vcd_descs(four_state);
        let mut reference = VcdWriter::from_writer(Vec::new(), &descs);
        let clk = sim.event("clk");
        let rst = sim.signal("rst");
        let data = sim.signal("data");
        let index = sim.signal("index");
        let enable = sim.signal("enable");
        let dump = |sim: &mut Simulator<B>, reference: &mut VcdWriter<Vec<u8>>, time| {
            sim.dump(time);
            let (ptr, size) = sim.memory_as_ptr();
            reference
                .dump(time, unsafe { std::slice::from_raw_parts(ptr, size) })
                .unwrap();
        };
        // Initial dump works even without any registered activity.
        dump(&mut sim, &mut reference, 0);
        sim.set(rst, 0u8);
        sim.tick(clk).unwrap();
        dump(&mut sim, &mut reference, 1);
        sim.set(rst, 1u8);
        for step in 2..34u64 {
            let value = (BigUint::from(1u8) << (step as usize % 65)) | BigUint::from(step);
            let mask = if four_state && step % 3 == 0 {
                BigUint::from(0x155u16)
            } else {
                BigUint::default()
            };
            sim.modify(|io| {
                io.set(index, (step % 8) as u8);
                io.set(enable, u8::from(step % 4 != 0));
                io.set_four_state(data, value.clone(), mask.clone());
            })
            .unwrap();
            // Notifications must survive several clock/comb evaluations before dump.
            sim.tick(clk).unwrap();
            sim.tick(clk).unwrap();
            dump(&mut sim, &mut reference, step);
            let before = sim.vcd_statistics().unwrap().comparisons;
            dump(&mut sim, &mut reference, step);
            assert_eq!(
                sim.vcd_statistics().unwrap().comparisons,
                before,
                "a second dump without writes must not rescan memory"
            );
        }
        // Changes that return to the previous dump value are suppressed.
        let old = sim.get(data);
        sim.set_wide(data, &old ^ BigUint::from(1u8));
        sim.set_wide(data, old);
        dump(&mut sim, &mut reference, 35);
        // A retained mutable pointer bypasses setters on more than one dump.
        let data_offset = sim.signal_layout(data).offset;
        let (raw, _) = sim.memory_as_mut_ptr();
        for time in 36..39 {
            unsafe {
                *raw.add(data_offset) ^= 1;
            }
            sim.modify(|_| {}).unwrap();
            dump(&mut sim, &mut reference, time);
        }
        sim.flush_vcd().unwrap();
        let actual = std::fs::read(path).unwrap();
        let expected = reference.into_inner().unwrap();
        assert!(!commands(&actual).is_empty());
        assert_eq!(commands(&actual), commands(&expected));
    }

    #[test]
    fn restoring_raw_memory_cannot_reenable_sparse_tracking() {
        fn check<B: SimBackend>(mut sim: Simulator<B>, path: &std::path::Path) {
            let a = sim.signal("a");
            let descs = sim.build_vcd_descs(false);
            let mut reference = VcdWriter::from_writer(Vec::new(), &descs);
            sim.dump(0);
            let (ptr, size) = sim.memory_as_ptr();
            // SAFETY: the backend is idle and owns the complete state image.
            let snapshot = unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec();
            reference.dump(0, &snapshot).unwrap();
            let (raw, writable_size) = sim.memory_as_mut_ptr();
            assert_eq!(size, writable_size);
            // Restore every exposed byte, including activity metadata. Retain
            // the same pointer for later unnotified writes, as a host may do.
            unsafe {
                std::ptr::copy_nonoverlapping(snapshot.as_ptr(), raw, writable_size);
            }
            let a_offset = sim.signal_layout(a).offset;
            for time in 1..4 {
                unsafe {
                    *raw.add(a_offset) = time as u8;
                }
                sim.dump(time);
                reference
                    .dump(time, unsafe { std::slice::from_raw_parts(raw, size) })
                    .unwrap();
            }
            sim.flush_vcd().unwrap();
            assert_eq!(
                commands(&std::fs::read(path).unwrap()),
                commands(&reference.into_inner().unwrap())
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raw-restore.vcd");
        let builder = || {
            SimulatorBuilder::new(
                "module Top (a: input logic<512>, b: input logic<512>, c: input logic<512>) {}",
                "Top",
            )
            .vcd(&path)
        };
        check(builder().build().unwrap(), &path);
        check(builder().build_cranelift().unwrap(), &path);
        check(builder().build_interpreter().unwrap(), &path);
        check(builder().build_wasm().unwrap(), &path);
        check(builder().build_tiered().unwrap(), &path);
    }

    #[test]
    fn generated_notifications_match_full_scan_across_backends() {
        let dir = tempfile::tempdir().unwrap();
        for optimized in [false, true] {
            for four_state in [false, true] {
                let path = dir.path().join("wave.vcd");
                let builder = || {
                    SimulatorBuilder::new(SOURCE, "Top")
                        .optimize(optimized)
                        .four_state(four_state)
                        .vcd(&path)
                };
                compare(builder().build().unwrap(), &path, four_state);
                compare(builder().build_cranelift().unwrap(), &path, four_state);
                compare(builder().build_interpreter().unwrap(), &path, four_state);
                compare(builder().build_wasm().unwrap(), &path, four_state);
                compare(builder().build_tiered().unwrap(), &path, four_state);
            }
        }
    }

    #[test]
    fn clock_trigger_consumption_does_not_consume_waveform_activity() {
        let code = r#"
            module Top (clk: input clock, rst: input reset, div: output logic, q: output logic<8>) {
                let gclk: '_ clock = clk;
                always_ff (clk, rst) { if_reset { div = 0; } else { div = ~div; } }
                always_ff (gclk, rst) { if_reset { q = 0; } else { q += 1; } }
            }
        "#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cascade.vcd");
        let mut sim = celox::Simulation::builder(code, "Top")
            .vcd(&path)
            .build()
            .unwrap();
        sim.add_clock("clk", 10, 10);
        let rst = sim.signal("rst");
        sim.modify(|io| io.set(rst, 0u8)).unwrap();
        // The reference writer reads the same committed state after the scheduler.
        let descs = ["clk", "rst", "div", "q"].map(|name| {
            let signal = sim.signal_layout(sim.signal(name));
            celox::VcdSignalDesc {
                scope: "reference".into(),
                name: name.into(),
                offset: signal.offset,
                width: signal.width,
                is_4state: false,
            }
        });
        let mut reference = VcdWriter::from_writer(Vec::new(), &descs);
        for step in 0..20 {
            if step == 2 {
                let rst = sim.signal("rst");
                sim.modify(|io| io.set(rst, 1u8)).unwrap();
                // The next step settles the write at the current time, and
                // the waveform records it there.
                let (ptr, size) = sim.memory_as_ptr();
                reference
                    .dump(sim.time(), unsafe { std::slice::from_raw_parts(ptr, size) })
                    .unwrap();
            }
            let time = sim.step().unwrap().unwrap();
            sim.dump(time);
            let (ptr, size) = sim.memory_as_ptr();
            reference
                .dump(time, unsafe { std::slice::from_raw_parts(ptr, size) })
                .unwrap();
        }
        sim.flush_vcd().unwrap();
        let bytes = std::fs::read(path).unwrap();
        let actual = commands(&bytes);
        let reference_bytes = reference.into_inner().unwrap();
        let expected = commands(&reference_bytes);
        // Match by declaration names, since the full design includes scopes and aliases.
        fn values(bytes: &[u8], names: &[&str]) -> Vec<(u64, String, String)> {
            let mut parser = vcd::Parser::new(bytes);
            let header = parser.parse_header().unwrap();
            fn vars(
                items: &[vcd::ScopeItem],
                out: &mut Vec<(vcd::IdCode, String)>,
                names: &[&str],
            ) {
                for item in items {
                    match item {
                        vcd::ScopeItem::Var(var) if names.contains(&var.reference.as_str()) => {
                            out.push((var.code, var.reference.clone()))
                        }
                        vcd::ScopeItem::Scope(scope) => vars(&scope.items, out, names),
                        _ => {}
                    }
                }
            }
            let mut ids = vec![];
            vars(&header.items, &mut ids, names);
            let mut time = 0;
            let mut out = vec![];
            for command in parser.map(Result::unwrap) {
                let pair = match command {
                    vcd::Command::Timestamp(t) => {
                        time = t;
                        None
                    }
                    vcd::Command::ChangeScalar(id, value) => Some((id, value.to_string())),
                    vcd::Command::ChangeVector(id, value) => Some((id, value.to_string())),
                    _ => None,
                };
                if let Some((id, value)) = pair {
                    for (_, name) in ids.iter().filter(|(code, _)| *code == id) {
                        out.push((time, name.clone(), value.clone()));
                    }
                }
            }
            out.sort();
            out
        }
        assert!(actual.len() > 20 && expected.len() > 20);
        assert_eq!(
            values(&bytes, &["clk", "rst", "div", "q"]),
            values(&reference_bytes, &["clk", "rst", "div", "q"])
        );
        assert!(
            values(&bytes, &["q"])
                .iter()
                .any(|(_, _, value)| value != "0")
        );
    }

    /// Read a waveform back with wellen and return `(time, full name, bits)`
    /// for every recorded change.
    fn wellen_changes(path: &std::path::Path) -> Vec<(u64, String, String)> {
        let mut wave = wellen::simple::read(path).unwrap();
        let hierarchy = wave.hierarchy();
        let vars: Vec<(String, wellen::SignalRef)> = hierarchy
            .all_vars()
            .map(|var_ref| {
                let var = &hierarchy[var_ref];
                (var.full_name(hierarchy), var.signal_ref())
            })
            .collect();
        let ids: Vec<_> = vars.iter().map(|(_, id)| *id).collect();
        wave.load_signals(&ids);
        let times: Vec<u64> = wave.time_table().to_vec();
        let mut out = Vec::new();
        for (name, id) in vars {
            for (index, value) in wave.get_signal(id).unwrap().iter_changes() {
                out.push((
                    times[index as usize],
                    name.clone(),
                    value.to_bit_string().unwrap(),
                ));
            }
        }
        out.sort();
        out
    }

    /// FST records the same waveform as VCD for the same stimulus: read both
    /// back through an independent parser and compare every change.
    #[test]
    fn test_fst_matches_vcd_waveform() {
        let code = r#"
        module Top (
            clk: input clock,
            a: input logic<8>,
            q: output logic<9>,
        ) {
            always_ff (clk) {
                q = {1'b0, a} + q;
            }
        }
        "#;
        let dir = tempfile::tempdir().unwrap();
        let vcd_path = dir.path().join("wave.vcd");
        let fst_path = dir.path().join("wave.fst");

        let run = |path: &std::path::Path, fst: bool| {
            let builder = SimulatorBuilder::new(code, "Top");
            let builder = if fst {
                builder.fst(path)
            } else {
                builder.vcd(path)
            };
            let mut sim = builder.build().unwrap();
            let a = sim.signal("a");
            let clk = sim.event("clk");
            sim.dump(0);
            for step in 1..=4u64 {
                sim.modify(|io| io.set(a, (step * 3) as u8)).unwrap();
                sim.tick(clk).unwrap();
                sim.dump(step * 10);
            }
            sim.flush_vcd().unwrap();
            drop(sim);
        };
        run(&vcd_path, false);
        run(&fst_path, true);

        let vcd_changes = wellen_changes(&vcd_path);
        let fst_changes = wellen_changes(&fst_path);
        assert!(
            fst_changes.iter().any(|(_, _, value)| value != "000000000"),
            "FST recorded only zeroes: {fst_changes:?}"
        );
        assert_eq!(fst_changes, vcd_changes);
    }

    /// The FST file must be readable after `flush_vcd` alone (its header is
    /// patched then), before the simulator is dropped.
    #[test]
    fn test_fst_readable_after_flush() {
        let code = r#"
        module Top (
            a: input logic<8>,
            b: output logic<8>,
        ) {
            assign b = a;
        }
        "#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wave.fst");
        let mut sim = SimulatorBuilder::new(code, "Top")
            .fst(&path)
            .build()
            .unwrap();
        let a = sim.signal("a");
        sim.modify(|io| io.set(a, 42u8)).unwrap();
        sim.dump(0);
        sim.flush_vcd().unwrap();
        let changes = wellen_changes(&path);
        assert!(
            changes.iter().any(|(time, name, value)| *time == 0
                && name.ends_with("b")
                && value == "00101010"),
            "{changes:?}"
        );
        drop(sim);
    }

    #[test]
    fn test_trace_max_array_filters_large_unpacked_arrays() {
        let code = r#"
        module Top (
            clk: input clock,
            idx: input logic<6>,
            a: input logic<8>,
            b: output logic<8>,
        ) {
            var small_mem: logic<8>[4];
            var large_mem: logic<8>[64];
            always_ff (clk) {
                small_mem[idx[1:0]] = a;
                large_mem[idx] = a;
            }
            assign b = small_mem[idx[1:0]] ^ large_mem[idx];
        }
        "#;
        let dir = tempfile::tempdir().unwrap();
        for (ext, fst) in [("vcd", false), ("fst", true)] {
            let names_for = |limit: Option<usize>, tag: &str| -> Vec<String> {
                let path = dir.path().join(format!("{tag}.{ext}"));
                let builder = SimulatorBuilder::new(code, "Top").trace_max_array(limit);
                let builder = if fst {
                    builder.fst(&path)
                } else {
                    builder.vcd(&path)
                };
                let mut sim = builder.build().unwrap();
                sim.dump(0);
                sim.flush_vcd().unwrap();
                drop(sim);
                let wave = wellen::simple::read(&path).unwrap();
                let hierarchy = wave.hierarchy();
                hierarchy
                    .all_vars()
                    .map(|v| hierarchy[v].name(hierarchy).to_string())
                    .collect()
            };

            let all = names_for(None, "all");
            assert!(all.iter().any(|n| n == "small_mem"), "{ext} all: {all:?}");
            assert!(all.iter().any(|n| n == "large_mem"), "{ext} all: {all:?}");
            assert!(all.iter().any(|n| n == "a"), "{ext} all: {all:?}");

            let capped = names_for(Some(32), "cap32");
            assert!(
                capped.iter().any(|n| n == "small_mem"),
                "{ext} cap32: {capped:?}"
            );
            assert!(
                !capped.iter().any(|n| n == "large_mem"),
                "{ext} cap32: {capped:?}"
            );
            assert!(capped.iter().any(|n| n == "a"), "{ext} cap32: {capped:?}");

            let no_arrays = names_for(Some(0), "cap0");
            assert!(
                !no_arrays.iter().any(|n| n == "small_mem"),
                "{ext} cap0: {no_arrays:?}"
            );
            assert!(
                !no_arrays.iter().any(|n| n == "large_mem"),
                "{ext} cap0: {no_arrays:?}"
            );
            assert!(
                no_arrays.iter().any(|n| n == "a"),
                "{ext} cap0: {no_arrays:?}"
            );
        }
    }
}
