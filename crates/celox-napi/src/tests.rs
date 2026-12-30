use super::*;

fn default_opts() -> ParsedOptions {
    ParsedOptions {
        common: ParsedOptionsCommon {
            diagnostic_policy: Default::default(),
            legacy_empty_reductions: false,
            four_state: false,
            plusargs: Vec::new(),
            allow_inferred_latches: false,
            optimize_options: celox::OptimizeOptions::all(),
            waveform: None,
            false_loops: vec![],
            true_loops: vec![],
            clock_type: None,
            reset_type: None,
            extra_source: None,
            parameters: vec![],
        },
        cranelift_options: celox::CraneliftOptions::default(),
        dead_store_policy: celox::DeadStorePolicy::Off,
        direct_jit: true,
    }
}

fn make_sources(pairs: &[(&str, &str)]) -> Vec<(String, std::path::PathBuf)> {
    pairs
        .iter()
        .map(|(content, path)| (content.to_string(), std::path::PathBuf::from(path)))
        .collect()
}

fn napi_sources(source: &str) -> Vec<NapiSourceFile> {
    vec![NapiSourceFile {
        content: source.to_string(),
        path: "top.veryl".to_string(),
    }]
}

const NO_EVENTS_SOURCE: &str = "module Top () {}";
const TWO_EVENTS_SOURCE: &str = r#"
        module Top (
            clk: input clock,
            rst: input reset,
            en: input logic,
            count: output logic<8>,
        ) {
            var count_r: logic<8>;

            always_ff (clk, rst) {
                if_reset {
                    count_r = 0;
                } else if en {
                    count_r = count_r + 1;
                }
            }

            always_comb {
                count = count_r;
            }
        }
    "#;

#[test]
fn raw_event_methods_reject_eventless_handles_with_the_same_error() {
    let mut simulator =
        NativeSimulatorHandle::new(napi_sources(NO_EVENTS_SOURCE), "Top".into(), None).unwrap();
    let mut simulation =
        NativeSimulationHandle::new(napi_sources(NO_EVENTS_SOURCE), "Top".into(), None).unwrap();

    let errors = [
        simulator.tick(0).unwrap_err(),
        simulator.tick_n(0, 0).unwrap_err(),
        simulation.add_clock(0, 10.0, 0.0).unwrap_err(),
        simulation.schedule(0, 0.0, 1.0).unwrap_err(),
    ];
    let expected = celox::RuntimeErrorCode::NotAnEvent("event_id=0".to_string()).to_string();

    for error in errors {
        assert_eq!(error.reason, expected);
    }
}

#[test]
fn raw_event_methods_reject_the_first_out_of_bounds_id() {
    let mut simulator =
        NativeSimulatorHandle::new(napi_sources(TWO_EVENTS_SOURCE), "Top".into(), None).unwrap();
    let mut simulation =
        NativeSimulationHandle::new(napi_sources(TWO_EVENTS_SOURCE), "Top".into(), None).unwrap();

    let errors = [
        simulator.tick(2).unwrap_err(),
        simulator.tick_n(2, 0).unwrap_err(),
        simulation.add_clock(2, 10.0, 0.0).unwrap_err(),
        simulation.schedule(2, 0.0, 1.0).unwrap_err(),
    ];
    let expected = celox::RuntimeErrorCode::NotAnEvent("event_id=2".to_string()).to_string();

    for error in errors {
        assert_eq!(error.reason, expected);
    }
}

#[test]
fn disposed_errors_take_precedence_over_event_validation() {
    let mut simulator =
        NativeSimulatorHandle::new(napi_sources(NO_EVENTS_SOURCE), "Top".into(), None).unwrap();
    simulator.dispose().unwrap();
    assert_eq!(
        simulator.tick(0).unwrap_err().reason,
        "Simulator has been disposed"
    );
    assert_eq!(
        simulator.tick_n(0, 0).unwrap_err().reason,
        "Simulator has been disposed"
    );

    let mut simulation =
        NativeSimulationHandle::new(napi_sources(NO_EVENTS_SOURCE), "Top".into(), None).unwrap();
    simulation.dispose().unwrap();
    assert_eq!(
        simulation.add_clock(0, 10.0, 0.0).unwrap_err().reason,
        "Simulation has been disposed"
    );
    assert_eq!(
        simulation.schedule(0, 0.0, 1.0).unwrap_err().reason,
        "Simulation has been disposed"
    );
}

#[test]
fn native_handle_dumps_consume_activity_until_memory_is_exposed() {
    // A tick writes `clk` as well as `q`. The wide inputs keep those two
    // trace groups below half of the design, where a dump scans every
    // signal.
    let source = "module Top (
            clk: input clock, q: output logic<64>,
            a: input logic<512>, b: input logic<512>, c: input logic<512>,
            d: input logic<512>, e: input logic<512>,
        ) { always_ff (clk) { q += 1; } }";
    let dir = tempfile::tempdir().unwrap();
    // Warm the uninstrumented cache first. A traced build must not reuse it.
    NativeSimulatorHandle::new(napi_sources(source), "Top".into(), None)
        .unwrap()
        .dispose()
        .unwrap();
    for mode in ["fresh", "cached", "tiered"] {
        let path = dir.path().join(format!("{mode}.vcd"));
        let options = Some(NapiOptions {
            vcd: Some(path.to_str().unwrap().to_owned()),
            fst: None,
            four_state: None,
            plusargs: None,
            allow_inferred_latches: None,
            strict: None,
            opt_level: None,
            pass_overrides: None,
            cranelift_opt_level: None,
            regalloc_algorithm: None,
            enable_alias_analysis: None,
            enable_verifier: None,
            false_loops: None,
            true_loops: None,
            clock_type: None,
            reset_type: None,
            extra_source: None,
            parameters: None,
            dead_store_policy: None,
            threads: None,
            compile_threads: None,
            direct_jit: None,
        });
        let mut handle = if mode == "tiered" {
            NativeSimulatorHandle::new_tiered(napi_sources(source), "Top".into(), options)
        } else {
            NativeSimulatorHandle::new(napi_sources(source), "Top".into(), options)
        }
        .unwrap();
        handle.dump(0.0).unwrap();
        let initial = handle.vcd_writer.as_ref().unwrap().statistics();
        assert!(initial.comparisons > 0);
        handle.dump(1.0).unwrap();
        assert_eq!(
            handle.vcd_writer.as_ref().unwrap().statistics().comparisons,
            initial.comparisons,
            "{mode}: idle dumps must not rescan memory"
        );
        handle.tick(0).unwrap();
        handle.dump(2.0).unwrap();
        let changed = handle.vcd_writer.as_ref().unwrap().statistics();
        assert!(changed.changes > initial.changes);
        assert!(changed.comparisons - initial.comparisons < initial.comparisons);
        handle.dump(3.0).unwrap();
        assert_eq!(
            handle.vcd_writer.as_ref().unwrap().statistics().comparisons,
            changed.comparisons
        );
        // shared_memory() obtains its pointer through this same dispatch.
        handle.backend.as_mut().unwrap().memory_as_mut_ptr();
        handle.dump(4.0).unwrap();
        assert_eq!(
            handle.vcd_writer.as_ref().unwrap().statistics().comparisons,
            changed.comparisons + initial.comparisons
        );
        handle.dispose().unwrap();
        assert!(std::fs::read_to_string(path).unwrap().contains("\nb1 "));
    }
}

#[test]
fn fst_option_records_a_parseable_waveform_and_conflicts_with_vcd() {
    fn options(vcd: Option<String>, fst: Option<String>) -> Option<NapiOptions> {
        Some(NapiOptions {
            vcd,
            fst,
            four_state: None,
            plusargs: None,
            allow_inferred_latches: None,
            strict: None,
            opt_level: None,
            pass_overrides: None,
            cranelift_opt_level: None,
            regalloc_algorithm: None,
            enable_alias_analysis: None,
            enable_verifier: None,
            false_loops: None,
            true_loops: None,
            clock_type: None,
            reset_type: None,
            extra_source: None,
            parameters: None,
            dead_store_policy: None,
            threads: None,
            compile_threads: None,
            direct_jit: None,
        })
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("handle.fst");
    let source =
        "module Top (clk: input clock, q: output logic<8>) { always_ff (clk) { q += 1; } }";
    let mut handle = NativeSimulatorHandle::new(
        napi_sources(source),
        "Top".into(),
        options(None, Some(path.to_str().unwrap().to_owned())),
    )
    .unwrap();
    assert!(matches!(
        handle.vcd_writer,
        Some(celox::WaveformWriter::Fst(_))
    ));
    handle.dump(0.0).unwrap();
    handle.tick(0).unwrap();
    handle.dump(1.0).unwrap();
    handle.dispose().unwrap();

    let wave = wellen::simple::read(&path).unwrap();
    assert_eq!(wave.time_table(), [0, 1]);

    let both = NativeSimulatorHandle::new(
        napi_sources(TWO_EVENTS_SOURCE),
        "Top".into(),
        options(Some("a.vcd".into()), Some("a.fst".into())),
    );
    let Err(error) = both else {
        panic!("vcd + fst must be rejected");
    };
    assert!(
        error.reason.contains("mutually exclusive"),
        "{}",
        error.reason
    );
}

#[test]
fn standard_event_metadata_is_dense_and_valid_ids_still_work() {
    let mut simulator =
        NativeSimulatorHandle::new(napi_sources(TWO_EVENTS_SOURCE), "Top".into(), None).unwrap();
    let simulator_events: HashMap<String, u32> =
        serde_json::from_str(&simulator.events_json()).unwrap();
    let mut simulator_ids = simulator_events.values().copied().collect::<Vec<_>>();
    simulator_ids.sort_unstable();
    assert_eq!(simulator_ids, [0, 1]);
    assert_eq!(
        simulator.backend.as_ref().unwrap().event_count(),
        simulator_ids.len()
    );
    simulator.tick(0).unwrap();
    simulator.tick_n(1, 0).unwrap();

    let mut simulation =
        NativeSimulationHandle::new(napi_sources(TWO_EVENTS_SOURCE), "Top".into(), None).unwrap();
    let simulation_events: HashMap<String, u32> =
        serde_json::from_str(&simulation.events_json()).unwrap();
    let mut simulation_ids = simulation_events.values().copied().collect::<Vec<_>>();
    simulation_ids.sort_unstable();
    assert_eq!(simulation_ids, [0, 1]);
    simulation.add_clock(0, 10.0, 0.0).unwrap();
    simulation.schedule(1, 5.0, 1.0).unwrap();
}

/// `tick` and `tickN` run the domains of clocks derived from the ticked
/// one, on freshly built, cached and tiered handles.
#[test]
fn native_handle_ticks_fire_derived_clock_domains() {
    let source = "module Top (
            clk: input clock, en: input logic,
            half_count: output logic<8>, gated_count: output logic<8>,
        ) {
            var half: logic;
            always_ff (clk) { half = ~half; }
            let half_clk: '_ clock = half;
            always_ff (half_clk) { half_count += 1; }
            let gated: '_ clock = clk & en;
            always_ff (gated) { gated_count += 1; }
        }";
    for mode in ["fresh", "cached", "tiered"] {
        let mut handle = if mode == "tiered" {
            NativeSimulatorHandle::new_tiered(napi_sources(source), "Top".into(), None)
        } else {
            NativeSimulatorHandle::new(napi_sources(source), "Top".into(), None)
        }
        .unwrap();
        let events: HashMap<String, u32> = serde_json::from_str(&handle.events_json()).unwrap();
        let layout: serde_json::Value = serde_json::from_str(&handle.layout_json()).unwrap();
        let offset = |name: &str| layout[name]["offset"].as_u64().unwrap() as usize;
        let (en, half_count, gated_count) =
            (offset("en"), offset("half_count"), offset("gated_count"));
        let memory = |handle: &mut NativeSimulatorHandle| {
            let (ptr, len) = handle.backend.as_mut().unwrap().memory_as_mut_ptr();
            unsafe { std::slice::from_raw_parts_mut(ptr, len) }
        };
        memory(&mut handle)[en] = 1;
        handle.tick(events["clk"]).unwrap();
        handle.tick_n(events["clk"], 3).unwrap();
        assert_eq!(memory(&mut handle)[half_count], 2, "{mode}: half clock");
        assert_eq!(memory(&mut handle)[gated_count], 4, "{mode}: gated clock");
        memory(&mut handle)[en] = 0;
        handle.tick_n(events["clk"], 2).unwrap();
        assert_eq!(memory(&mut handle)[half_count], 3, "{mode}: half clock");
        assert_eq!(memory(&mut handle)[gated_count], 4, "{mode}: closed gate");
        handle.dispose().unwrap();
    }
}

/// `edges` moves the clock and runs the domains of each direction, on
/// freshly built, cached and tiered handles.
#[test]
fn native_handle_edges_run_both_directions() {
    let source = "module Top (
            clk: input clock, rising: output logic<8>, falling: output logic<8>,
        ) {
            always_ff (clk) { rising += 1; }
            let inverted: '_ clock = ~clk;
            always_ff (inverted) { falling += 1; }
        }";
    for mode in ["fresh", "cached", "tiered"] {
        let mut handle = if mode == "tiered" {
            NativeSimulatorHandle::new_tiered(napi_sources(source), "Top".into(), None)
        } else {
            NativeSimulatorHandle::new(napi_sources(source), "Top".into(), None)
        }
        .unwrap();
        let events: HashMap<String, u32> = serde_json::from_str(&handle.events_json()).unwrap();
        let layout: serde_json::Value = serde_json::from_str(&handle.layout_json()).unwrap();
        let offset = |name: &str| layout[name]["offset"].as_u64().unwrap() as usize;
        let (clk, rising, falling) = (offset("clk"), offset("rising"), offset("falling"));
        let memory = |handle: &mut NativeSimulatorHandle| {
            let (ptr, len) = handle.backend.as_mut().unwrap().memory_as_mut_ptr();
            unsafe { std::slice::from_raw_parts_mut(ptr, len) }
        };
        let clk_event = events["clk"];
        assert!(handle.active_edge_is_rising(clk_event).unwrap());
        let _ = handle.edges(vec![clk_event], vec![false], None).unwrap();
        let start = (memory(&mut handle)[rising], memory(&mut handle)[falling]);
        assert!(handle.edges(vec![clk_event], vec![true], None).unwrap());
        assert_eq!(memory(&mut handle)[clk], 1, "{mode}: clk stays high");
        assert_eq!(
            memory(&mut handle)[rising],
            start.0.wrapping_add(1),
            "{mode}"
        );
        assert_eq!(memory(&mut handle)[falling], start.1, "{mode}");
        let _ = handle.edges(vec![clk_event], vec![false], None).unwrap();
        assert_eq!(
            memory(&mut handle)[rising],
            start.0.wrapping_add(1),
            "{mode}"
        );
        assert_eq!(
            memory(&mut handle)[falling],
            start.1.wrapping_add(1),
            "{mode}"
        );
        assert!(handle.edges(vec![clk_event], vec![], None).is_err());
        handle.dispose().unwrap();
    }
}

#[test]
fn native_handle_edges_preserve_settledness_for_unused_clocks_and_wiring() {
    for (seen, settled, value) in [
        ("1'b1", true, Some(1)),
        ("clk", true, Some(0)),
        ("~clk", false, None),
    ] {
        let source = format!(
            "module Top (clk: input clock, count: output logic<8>, seen: output logic) {{
                    always_ff (clk) {{ count += 1; }}
                    assign seen = {seen};
                }}"
        );
        let mut handle =
            NativeSimulatorHandle::new(napi_sources(&source), "Top".into(), None).unwrap();
        let events: HashMap<String, u32> = serde_json::from_str(&handle.events_json()).unwrap();
        let clk = events["clk"];
        assert!(handle.edges(vec![clk], vec![true], None).unwrap());
        // Unused clocks and direct wiring remain settled after an
        // inactive edge. Other clock-dependent logic still needs a settle.
        assert_eq!(
            handle.edges(vec![clk], vec![false], Some(false)).unwrap(),
            settled,
            "{seen}"
        );
        if let Some(value) = value {
            let layout: serde_json::Value = serde_json::from_str(&handle.layout_json()).unwrap();
            let offset = layout["seen"]["offset"].as_u64().unwrap() as usize;
            let (memory, len) = handle.backend.as_mut().unwrap().memory_as_mut_ptr();
            assert!(offset < len);
            // Read the stored result without implicitly evaluating comb.
            assert_eq!(unsafe { *memory.add(offset) }, value, "{seen}");
        }
        assert!(handle.edges(vec![clk], vec![true], Some(true)).unwrap());
        assert!(!handle.edges(vec![clk], vec![false], Some(true)).unwrap());
        handle.dispose().unwrap();
    }
}

#[test]
fn simulator_handle_derives_four_state_metadata_from_layout() {
    let source = "module Top (a: input logic<1>) {}";
    let path = std::path::Path::new("top.veryl");

    for four_state in [false, true] {
        let simulator = celox::Simulator::from_sources(vec![(source, path)], "Top")
            .four_state(four_state)
            .build()
            .unwrap();
        let handle = NativeSimulatorHandle::from_simulator(simulator, None).unwrap();
        let layout: serde_json::Value = serde_json::from_str(&handle.layout_json()).unwrap();

        assert_eq!(layout["a"]["is_4state"].as_bool(), Some(four_state));
    }
}

#[test]
fn project_diagnostic_policy_changes_invalidate_cached_compilation() {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("Veryl.toml"),
        "[project]\nname = \"diagnostic_policy\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let source = r#"module Top (tmp: output logic<8>, out: output logic) {
            function f(a: output logic<8>, b: output logic<8>) -> logic {
                a = 1; b = 2; return 1'b1;
            }
            always_comb { tmp = 0; out = f(b: tmp, a: tmp) & 1'b1; }
        }"#;
    std::fs::write(project.path().join("src/top.veryl"), source).unwrap();
    let path = project.path().to_str().unwrap().to_string();
    let config = project.path().join("celox.toml");
    for level in ["allow", "warn", "error"] {
        std::fs::write(
            &config,
            format!("[diagnostics]\nunspecified_output_copy_order = '{level}'\n"),
        )
        .unwrap();
        let result = NativeSimulatorHandle::from_project(path.clone(), "Top".into(), None);
        if level == "error" {
            assert!(
                result
                    .err()
                    .unwrap()
                    .reason
                    .contains("unspecified_output_copy_order")
            );
        } else {
            let handle = result.unwrap();
            let warnings: Vec<String> = serde_json::from_str(&handle.warnings_json()).unwrap();
            assert_eq!(warnings.len(), usize::from(level == "warn"));
        }
    }
}

#[test]
fn normal_project_loading_excludes_example_sources() {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::create_dir(project.path().join("examples")).unwrap();
    std::fs::write(
        project.path().join("Veryl.toml"),
        "[project]\nname = \"example_filter\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(project.path().join("src/top.veryl"), "module Top () {}\n").unwrap();
    std::fs::write(
        project.path().join("examples/demo.veryl"),
        "module Demo () {}\n",
    )
    .unwrap();

    let (sources, _, _) = load_project_sources(project.path().to_str().unwrap()).unwrap();
    let source_names = sources
        .iter()
        .map(|(_, path)| path.file_name().unwrap().to_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(source_names, ["top.veryl"]);
}

#[test]
fn same_inputs_produce_same_key() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let opts = default_opts();
    let k1 = build_cache_key(&src, "Top", &opts, None);
    let k2 = build_cache_key(&src, "Top", &opts, None);
    assert_eq!(k1, k2);
}

#[test]
fn high_index_sir_pass_changes_cache_key_without_bit_packing() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let enabled = default_opts();
    let mut disabled = default_opts();
    disabled.common.optimize_options = disabled
        .common
        .optimize_options
        .clone()
        .disable(celox::SirPass::IdentityStoreBypass);

    assert_ne!(
        build_cache_key(&src, "Top", &enabled, None),
        build_cache_key(&src, "Top", &disabled, None)
    );
}

#[test]
fn native_memory_width_changes_cache_key() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut narrow = default_opts();
    narrow.common.optimize_options = narrow
        .common
        .optimize_options
        .clone()
        .with_max_native_memory_width(64);
    let mut wide = default_opts();
    wide.common.optimize_options = wide
        .common
        .optimize_options
        .clone()
        .with_max_native_memory_width(128);

    assert_ne!(
        build_cache_key(&src, "Top", &narrow, None),
        build_cache_key(&src, "Top", &wide, None)
    );
}

#[test]
fn different_source_content_different_key() {
    let s1 = make_sources(&[("module A {}", "a.veryl")]);
    let s2 = make_sources(&[("module B {}", "a.veryl")]);
    let opts = default_opts();
    assert_ne!(
        build_cache_key(&s1, "Top", &opts, None),
        build_cache_key(&s2, "Top", &opts, None),
    );
}

#[test]
fn different_source_path_different_key() {
    let s1 = make_sources(&[("module A {}", "a.veryl")]);
    let s2 = make_sources(&[("module A {}", "b.veryl")]);
    let opts = default_opts();
    assert_ne!(
        build_cache_key(&s1, "Top", &opts, None),
        build_cache_key(&s2, "Top", &opts, None),
    );
}

#[test]
fn different_top_different_key() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let opts = default_opts();
    assert_ne!(
        build_cache_key(&src, "Top", &opts, None),
        build_cache_key(&src, "Other", &opts, None),
    );
}

#[test]
fn four_state_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.common.four_state = false;
    o2.common.four_state = true;
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn inferred_latch_policy_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let strict = default_opts();
    let mut permissive = default_opts();
    permissive.common.allow_inferred_latches = true;
    assert_ne!(
        build_cache_key(&src, "Top", &strict, None),
        build_cache_key(&src, "Top", &permissive, None),
    );
}

#[test]
fn strict_policy_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let default = default_opts();
    let mut strict = default_opts();
    strict.common.diagnostic_policy.strict = true;
    assert_ne!(
        build_cache_key(&src, "Top", &default, None),
        build_cache_key(&src, "Top", &strict, None),
    );
}

#[test]
fn legacy_empty_reductions_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let default = default_opts();
    let mut legacy = default_opts();
    legacy.common.legacy_empty_reductions = true;
    assert_ne!(
        build_cache_key(&src, "Top", &default, None),
        build_cache_key(&src, "Top", &legacy, None),
    );
}

#[test]
fn inferred_latch_cache_key_uses_effective_explicit_policy() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    for level in [
        celox::DiagnosticLevel::Error,
        celox::DiagnosticLevel::Warn,
        celox::DiagnosticLevel::Allow,
    ] {
        let mut explicit = default_opts();
        explicit
            .common
            .diagnostic_policy
            .set("inferred_latch", level);
        let mut compatibility = default_opts();
        compatibility
            .common
            .diagnostic_policy
            .set("inferred_latch", level);
        compatibility.common.allow_inferred_latches = true;
        assert_eq!(
            build_cache_key(&src, "Top", &explicit, None),
            build_cache_key(&src, "Top", &compatibility, None),
        );
    }
}

#[test]
fn optimize_options_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.common.optimize_options = celox::OptimizeOptions::all();
    o2.common.optimize_options = celox::OptimizeOptions::none();
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn cranelift_opt_level_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.cranelift_options.opt_level = celox::CraneliftOptLevel::Speed;
    o2.cranelift_options.opt_level = celox::CraneliftOptLevel::None;
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn regalloc_algorithm_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.cranelift_options.regalloc_algorithm = celox::RegallocAlgorithm::Backtracking;
    o2.cranelift_options.regalloc_algorithm = celox::RegallocAlgorithm::SinglePass;
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn dead_store_policy_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.dead_store_policy = celox::DeadStorePolicy::Off;
    o2.dead_store_policy = celox::DeadStorePolicy::PreserveTopPorts;
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn clock_type_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.common.clock_type = None;
    o2.common.clock_type = Some(celox::ClockType::NegEdge);
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn reset_type_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.common.reset_type = None;
    o2.common.reset_type = Some(celox::ResetType::SyncHigh);
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn parameters_differ() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.common.parameters = vec![("WIDTH".into(), 8)];
    o2.common.parameters = vec![("WIDTH".into(), 16)];
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn source_order_independent() {
    let s1 = make_sources(&[("aaa", "a.veryl"), ("bbb", "b.veryl")]);
    let s2 = make_sources(&[("bbb", "b.veryl"), ("aaa", "a.veryl")]);
    let opts = default_opts();
    assert_eq!(
        build_cache_key(&s1, "Top", &opts, None),
        build_cache_key(&s2, "Top", &opts, None),
    );
}

#[test]
fn cached_waveforms_retain_explicit_time_precision() {
    let dir = tempfile::tempdir().unwrap();
    let source = "module CachedPrecision(y: output logic) {}";
    let sources = make_sources(&[(source, "cached_precision.veryl")]);
    let key = build_cache_key(&sources, "CachedPrecision", &default_opts(), None);
    let sim = celox::Simulator::builder(source, "CachedPrecision")
        .vcd(dir.path().join("initial.vcd"))
        .build()
        .unwrap();
    let handle = NativeSimulatorHandle::build_and_cache(sim, None, Some(key.clone())).unwrap();
    drop(handle);
    let mut cached = JIT_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key)
        .unwrap();
    // A frontend with a non-default scale supplies this cached metadata.
    Arc::get_mut(&mut cached).unwrap().time_precision =
        celox_design::TimePrecision::try_from(-15).unwrap();
    let path = dir.path().join("cached.vcd");
    let mut handle = NativeSimulatorHandle::from_cached(
        &cached,
        path.to_str().map(|p| (p, celox::WaveformFormat::Vcd)),
    )
    .unwrap();
    handle.dump(123.0).unwrap();
    handle.vcd_writer.as_mut().unwrap().flush().unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("$timescale 1fs $end"), "{text}");
    assert!(text.contains("#123\n"));
}

#[test]
fn vcd_paths_share_compiled_code_but_tracing_modes_do_not() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    // VCD instrumentation affects compilation, but its destination does not.
    o1.common.waveform = None;
    o2.common.waveform = Some(("/tmp/dump.vcd".into(), celox::WaveformFormat::Vcd));
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
    o1.common.waveform = Some(("/tmp/another.vcd".into(), celox::WaveformFormat::Vcd));
    assert_eq!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
    // FST needs the same traced layout as VCD, so format is not keyed either.
    o1.common.waveform = Some(("/tmp/dump.fst".into(), celox::WaveformFormat::Fst));
    assert_eq!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn false_loops_differ() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.common.false_loops = vec![];
    o2.common.false_loops = vec![((vec![], vec!["a".into()]), (vec![], vec!["b".into()]))];
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn true_loops_differ() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let mut o1 = default_opts();
    let mut o2 = default_opts();
    o1.common.true_loops = vec![];
    o2.common.true_loops = vec![((vec![], vec!["x".into()]), (vec![], vec!["y".into()]), 4)];
    assert_ne!(
        build_cache_key(&src, "Top", &o1, None),
        build_cache_key(&src, "Top", &o2, None),
    );
}

#[test]
fn metadata_clock_reset_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let opts = default_opts();

    let mut m1 = Metadata::create_default("prj").unwrap();
    let mut m2 = Metadata::create_default("prj").unwrap();
    m1.build.clock_type = celox::ClockType::PosEdge;
    m2.build.clock_type = celox::ClockType::NegEdge;
    assert_ne!(
        build_cache_key(&src, "Top", &opts, Some(&m1)),
        build_cache_key(&src, "Top", &opts, Some(&m2)),
    );

    let mut m3 = Metadata::create_default("prj").unwrap();
    let mut m4 = Metadata::create_default("prj").unwrap();
    m3.build.reset_type = celox::ResetType::AsyncLow;
    m4.build.reset_type = celox::ResetType::SyncHigh;
    assert_ne!(
        build_cache_key(&src, "Top", &opts, Some(&m3)),
        build_cache_key(&src, "Top", &opts, Some(&m4)),
    );
}

#[test]
fn no_metadata_vs_metadata_differs() {
    let src = make_sources(&[("module Top {}", "a.veryl")]);
    let opts = default_opts();
    let m = Metadata::create_default("prj").unwrap();
    // No metadata vs with metadata should differ (metadata adds clock/reset info)
    assert_ne!(
        build_cache_key(&src, "Top", &opts, None),
        build_cache_key(&src, "Top", &opts, Some(&m)),
    );
}

#[test]
fn initial_memory_image_reads_readmem_x_and_z_as_zero_in_two_state() {
    let dir = tempfile::tempdir().unwrap();
    let mem_path = dir.path().join("xz.mem");
    std::fs::write(&mem_path, "aa\n@2\nx5\nz3\n").unwrap();
    let source = format!(
        r#"
        module Top (
            out2: output logic<8>,
        ) {{
            #[allow(initial_assign)]
            var mem: logic<8>[4];
            initial {{
                $readmemh("{}", mem);
            }}
            assign out2 = mem[2];
        }}
        "#,
        mem_path.to_string_lossy().replace('\\', "\\\\")
    );
    // (four_state, value bytes of mem[0], mem[2], mem[3], mask byte of mem[2])
    for (four_state, values, mask2) in [
        // Two-state storage holds no X or Z: their bits are zero
        // (IEEE 1800-2023 6.11.2, 21.4.2).
        (false, [0xaau8, 0x05, 0x03], None),
        // X is `(1, 1)` and Z is `(0, 1)`.
        (true, [0xaau8, 0xf5, 0x03], Some(0xf0u8)),
    ] {
        let (sir, _) = celox::compile_to_sir(
            &[(source.as_str(), std::path::Path::new("top.veryl"))],
            "Top",
            &[],
            &[],
            four_state,
            &celox::TraceOptions::default(),
            None,
            None,
            None,
            None,
            &[],
            &celox::OptimizeOptions::all(),
        )
        .unwrap();
        // The layout mode of the WASM handle.
        let program =
            sir.into_laid_out_with_mode(four_state, celox::MemoryLayoutMode::ElementStrided);
        let layout = program.layout();
        let memory =
            crate::initial_memory::initial_memory_bytes(&program, layout, four_state, None);
        let initial = program
            .design
            .initial_state
            .iter()
            .find(|initial| matches!(initial.data, celox_design::InitialStateData::MemoryFile(_)))
            .expect("$readmemh loads mem as the image is built");
        let offset = layout.offsets[&initial.address];
        let element_byte = |element: usize| {
            let (byte, intra) = layout.map_static_bit_offset(&initial.address, element * 8);
            assert_eq!(intra, 0);
            offset + byte
        };
        for (element, value) in [0usize, 2, 3].into_iter().zip(values) {
            assert_eq!(
                memory[element_byte(element)],
                value,
                "four_state={four_state} mem[{element}]"
            );
        }
        if let Some(mask2) = mask2 {
            let plane_size = layout.plane_size(&initial.address);
            assert_eq!(memory[element_byte(2) + plane_size], mask2);
        }
    }
}

#[test]
fn hdl_sources_partition_by_extension() {
    let sources = make_sources(&[
        ("module A; endmodule", "src/a.sv"),
        ("module B () {}", "src/b.veryl"),
        ("module C; endmodule", "src/c.SVH"),
        ("module D () {}", "src/d"),
    ]);
    let (veryl, sv) = partition_hdl_sources(&sources);
    let paths = |pairs: &[(String, std::path::PathBuf)]| {
        pairs
            .iter()
            .map(|(_, p)| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(&veryl), ["src/b.veryl", "src/d"]);
    assert_eq!(paths(&sv), ["src/a.sv", "src/c.SVH"]);
}

#[test]
fn gen_ts_from_sv_source_reports_module_ports() {
    let json = gen_ts_from_source(
        vec![NapiSourceFile {
            content: "module Adder(input logic [15:0] a, input logic [15:0] b, output logic [16:0] sum); always_comb sum = a + b; endmodule".to_string(),
            path: "src/Adder.sv".to_string(),
        }],
        None,
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let module = &value["modules"][0];
    assert_eq!(module["moduleName"], "Adder");
    assert_eq!(module["sourceFile"], "src/Adder.sv");
    assert_eq!(module["ports"]["a"]["direction"], "input");
    assert_eq!(module["ports"]["a"]["width"], 16);
    assert_eq!(module["ports"]["sum"]["direction"], "output");
    assert_eq!(module["ports"]["sum"]["width"], 17);
}

#[test]
fn gen_ts_sv_port_types_follow_the_signal_and_array_element_type() {
    let json = gen_ts_from_source(vec![NapiSourceFile {
        content: "module Top(input string text, output string labels[2:0], input bit [7:0] bytes[4], output logic [159:0] count); endmodule".into(),
        path: "Top.sv".into(),
    }], None).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let module = &value["modules"][0];
    assert_eq!(
        module["ports"]["labels"]["arrayDims"],
        serde_json::json!([3])
    );
    assert_eq!(module["ports"]["bytes"]["width"], 8);
    let dts = module["dtsContent"].as_str().unwrap();
    assert!(dts.contains("text: string;"), "{dts}");
    assert!(
        dts.contains("readonly labels: { at(i: number): string; readonly length: number }"),
        "{dts}"
    );
    assert!(
        dts.contains("bytes: { at(i: number): bigint; set(i: number, value: bigint): void;"),
        "{dts}"
    );
    assert!(dts.contains("readonly count: bigint;"), "{dts}");
}

#[test]
fn simulator_handle_compiles_systemverilog_sources() {
    let handle = NativeSimulatorHandle::new(
        vec![NapiSourceFile {
            content: "module Adder(input logic [15:0] a, input logic [15:0] b, output logic [16:0] sum); always_comb sum = a + b; endmodule".to_string(),
            path: "src/Adder.sv".to_string(),
        }],
        "Adder".into(),
        None,
    )
    .unwrap();
    let layout: serde_json::Value = serde_json::from_str(&handle.layout_json).unwrap();
    assert_eq!(layout["a"]["width"], 16);
    assert_eq!(layout["sum"]["width"], 17);
    assert_eq!(layout["sum"]["direction"], "output");
}

#[test]
fn gen_ts_from_sv_sources_shares_packages_across_files() {
    let json = gen_ts_from_source(
        vec![
            NapiSourceFile {
                content:
                    "package p; parameter int W = 12; typedef logic [W-1:0] word_t; endpackage"
                        .to_string(),
                path: "src/p.sv".to_string(),
            },
            NapiSourceFile {
                content:
                    "module Top(input p::word_t a, output p::word_t y); assign y = a; endmodule"
                        .to_string(),
                path: "src/Top.sv".to_string(),
            },
        ],
        None,
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let module = &value["modules"][0];
    assert_eq!(module["moduleName"], "Top");
    assert_eq!(module["ports"]["a"]["width"], 12);
    assert_eq!(module["ports"]["y"]["width"], 12);
}

#[test]
fn simulation_handle_compiles_systemverilog_sources() {
    let handle = NativeSimulationHandle::new(
        vec![NapiSourceFile {
            content: "module Counter(input logic clk, input logic rst_n, input logic en, output logic [7:0] count); always_ff @(posedge clk or negedge rst_n) begin if (!rst_n) count <= 8'd0; else if (en) count <= count + 8'd1; end endmodule".to_string(),
            path: "src/Counter.sv".to_string(),
        }],
        "Counter".into(),
        None,
    )
    .unwrap();
    let layout: serde_json::Value = serde_json::from_str(&handle.layout_json).unwrap();
    assert_eq!(layout["count"]["width"], 8);
    let events: serde_json::Value = serde_json::from_str(&handle.events_json).unwrap();
    assert!(events.get("clk").is_some(), "events: {events}");
}

fn sv_simulation(source: &str) -> NativeSimulationHandle {
    NativeSimulationHandle::new(
        vec![NapiSourceFile {
            content: source.to_string(),
            path: "src/Top.sv".to_string(),
        }],
        "Top".into(),
        None,
    )
    .unwrap()
}

/// A covergroup with two coverpoints, one with an illegal bin, and their
/// cross.
const COVERGROUP_SOURCE: &str = r#"`timescale 1ns/1ns
module Top;
    bit [1:0] v;
    bit w;
    covergroup cg;
        cp: coverpoint v {
            bins lo = {0};
            bins hi = {1};
            illegal_bins bad = {3};
        }
        cw: coverpoint w;
        x: cross cp, cw;
    endgroup
    cg a = new;
    cg b = new;
    initial begin
        v = 0; w = 1; a.sample();
        #1 v = 1; w = 0; a.sample();
        #1 v = 3; b.sample();
    end
endmodule
"#;

/// The JSON of the coverage report is the interface of the TypeScript
/// package and of `celox run --coverage-report`: this pins it exactly.
#[test]
fn coverage_json_is_the_report_with_camel_case_fields() {
    let mut handle = sv_simulation(
        r#"module Top;
    bit [1:0] v;
    bit w;
    covergroup cg;
        cp: coverpoint v {
            bins lo = {0};
            bins hi = {1};
            illegal_bins bad = {3};
        }
        cw: coverpoint w;
        x: cross cp, cw;
    endgroup
    cg c = new;
    initial begin
        v = 0; w = 1; c.sample();
    end
endmodule
"#,
    );
    handle.run_until(0.0).unwrap();
    // The type has the bins of its one instance; `bad` is listed with no
    // hit, and of the four automatic bins of the cross only the sampled
    // one, with the others omitted (`option.cross_num_print_missing` is 0).
    let expected = concat!(
        r#"{"coverage":41.666666666666664,"covergroups":["#,
        r#"{"name":"Top.cg","comment":"","#,
        r#""weight":1,"goal":100,"mergeInstances":false,"#,
        r#""coverage":41.666666666666664,"covered":3,"total":8,"#,
        r#""items":["#,
        r#"{"name":"cp","kind":"coverpoint","coverpoints":[],"comment":"","weight":1,"goal":100,"#,
        r#""atLeast":1,"coverage":50.0,"covered":1,"total":2,"#,
        r#""bins":["#,
        r#"{"name":"lo","kind":"bins","hits":1,"covered":true},"#,
        r#"{"name":"hi","kind":"bins","hits":0,"covered":false},"#,
        r#"{"name":"bad","kind":"illegal","hits":0,"covered":false}],"omittedBins":0},"#,
        r#"{"name":"cw","kind":"coverpoint","coverpoints":[],"comment":"","weight":1,"goal":100,"#,
        r#""atLeast":1,"coverage":50.0,"covered":1,"total":2,"#,
        r#""bins":["#,
        r#"{"name":"auto[0]","kind":"bins","hits":0,"covered":false},"#,
        r#"{"name":"auto[1]","kind":"bins","hits":1,"covered":true}],"omittedBins":0},"#,
        r#"{"name":"x","kind":"cross","coverpoints":["cp","cw"],"comment":"","weight":1,"goal":100,"#,
        r#""atLeast":1,"coverage":25.0,"covered":1,"total":4,"#,
        r#""bins":["#,
        r#"{"name":"<lo,auto[1]>","kind":"bins","hits":1,"covered":true}],"omittedBins":3}],"#,
        r#""instances":["#,
        r#"{"name":"Top.cg#0","comment":"","weight":1,"goal":100,"#,
        r#""atLeast":1,"perInstance":false,"collecting":true,"live":true,"samples":1,"#,
        r#""coverage":41.666666666666664,"covered":3,"total":8,"#,
        r#""items":["#,
        r#"{"name":"cp","kind":"coverpoint","coverpoints":[],"comment":"","weight":1,"goal":100,"#,
        r#""atLeast":1,"coverage":50.0,"covered":1,"total":2,"#,
        r#""bins":["#,
        r#"{"name":"lo","kind":"bins","hits":1,"covered":true},"#,
        r#"{"name":"hi","kind":"bins","hits":0,"covered":false},"#,
        r#"{"name":"bad","kind":"illegal","hits":0,"covered":false}],"omittedBins":0},"#,
        r#"{"name":"cw","kind":"coverpoint","coverpoints":[],"comment":"","weight":1,"goal":100,"#,
        r#""atLeast":1,"coverage":50.0,"covered":1,"total":2,"#,
        r#""bins":["#,
        r#"{"name":"auto[0]","kind":"bins","hits":0,"covered":false},"#,
        r#"{"name":"auto[1]","kind":"bins","hits":1,"covered":true}],"omittedBins":0},"#,
        r#"{"name":"x","kind":"cross","coverpoints":["cp","cw"],"comment":"","weight":1,"goal":100,"#,
        r#""atLeast":1,"coverage":25.0,"covered":1,"total":4,"#,
        r#""bins":["#,
        r#"{"name":"<lo,auto[1]>","kind":"bins","hits":1,"covered":true}],"omittedBins":3}]}]}]}"#,
    );
    assert_eq!(handle.coverage_json().unwrap(), expected);
}

/// Two instances of a type, a cross and an illegal bin hit, read before
/// and after the run: the report is live, and the hit of the illegal bin
/// is a runtime error the handle drains.
#[test]
fn coverage_json_reports_crosses_illegal_bins_and_instances() {
    fn bins(item: &serde_json::Value) -> Vec<(String, String, u64, bool)> {
        item["bins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|bin| {
                (
                    bin["name"].as_str().unwrap().to_owned(),
                    bin["kind"].as_str().unwrap().to_owned(),
                    bin["hits"].as_u64().unwrap(),
                    bin["covered"].as_bool().unwrap(),
                )
            })
            .collect()
    }
    let bin = |name: &str, kind: &str, hits: u64, covered: bool| {
        (name.to_owned(), kind.to_owned(), hits, covered)
    };
    let mut handle = sv_simulation(COVERGROUP_SOURCE);
    let report = |handle: &NativeSimulationHandle| -> serde_json::Value {
        serde_json::from_str(&handle.coverage_json().unwrap()).unwrap()
    };
    // The declarations constructed both instances; nothing sampled yet.
    let before = report(&handle);
    assert_eq!(before["coverage"], 0.0);
    let samples = |report: &serde_json::Value| -> Vec<u64> {
        report["covergroups"][0]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .map(|instance| instance["samples"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(samples(&before), [0, 0]);

    handle.run_until(10.0).unwrap();
    let after = report(&handle);
    assert_eq!(report(&handle), after, "reading the report changes nothing");
    assert_eq!(after["coverage"], 50.0);
    assert_eq!(after["covergroups"].as_array().unwrap().len(), 1);
    let group = &after["covergroups"][0];
    assert_eq!(group["name"], "Top.cg");
    assert_eq!(group["covered"], 7);
    assert_eq!(group["total"], 16);
    assert_eq!(samples(&after), [2, 1]);
    let names: Vec<_> = group["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|instance| instance["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Top.cg#0", "Top.cg#1"]);
    // The type: the bins of both instances by name.
    let items = &group["items"];
    assert_eq!(
        bins(&items[0]),
        [
            bin("lo", "bins", 1, true),
            bin("hi", "bins", 1, true),
            bin("bad", "illegal", 1, true),
        ]
    );
    assert_eq!(items[2]["kind"], "cross");
    assert_eq!(items[2]["coverpoints"], serde_json::json!(["cp", "cw"]));
    assert_eq!(
        bins(&items[2]),
        [
            bin("<lo,auto[1]>", "bins", 1, true),
            bin("<hi,auto[0]>", "bins", 1, true),
        ]
    );
    assert_eq!(items[2]["omittedBins"], 2);
    // The second instance sampled only the illegal value, which no cross
    // bin counts.
    let second = &group["instances"][1];
    assert_eq!(second["coverage"], 50.0 / 3.0);
    assert_eq!(
        bins(&second["items"][0]),
        [
            bin("lo", "bins", 0, false),
            bin("hi", "bins", 0, false),
            bin("bad", "illegal", 1, true),
        ]
    );
    assert_eq!(bins(&second["items"][2]), []);
    assert_eq!(second["items"][2]["omittedBins"], 4);
    let errors: Vec<_> = handle
        .sim
        .as_mut()
        .unwrap()
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Report(report) => Some((
                report.severity,
                String::from_utf8(report.message).unwrap(),
                report.time,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        errors,
        [(
            celox::Severity::Error,
            "illegal_bins `bad` of coverpoint `cp` of covergroup `Top.cg` (instance \
             `Top.cg#1`): value 3"
                .to_owned(),
            Some(2),
        )]
    );
}

/// A design without covergroups, SystemVerilog or Veryl, has an empty
/// report of coverage 100 (IEEE 1800-2023 19.9: `$get_coverage` without
/// an instance).
#[test]
fn coverage_json_of_designs_without_covergroups_is_empty() {
    let empty = r#"{"coverage":100.0,"covergroups":[]}"#;
    let mut sv = sv_simulation("module Top; int n; initial n = 1; endmodule");
    sv.run_until(1.0).unwrap();
    assert_eq!(sv.coverage_json().unwrap(), empty);
    let mut veryl =
        NativeSimulationHandle::new(napi_sources(TWO_EVENTS_SOURCE), "Top".into(), None).unwrap();
    assert_eq!(veryl.coverage_json().unwrap(), empty);
    veryl.run_until(10.0).unwrap();
    assert_eq!(veryl.coverage_json().unwrap(), empty);
}

#[test]
fn coverage_json_after_dispose_fails() {
    let mut handle = sv_simulation(COVERGROUP_SOURCE);
    handle.dispose().unwrap();
    let error = handle.coverage_json().unwrap_err();
    assert_eq!(error.reason, "Simulation has been disposed");
}

#[test]
fn coverage_database_save_load_merge_and_diff_via_napi() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("napi.ccdb");
    let src1 = r#"`timescale 1ns/1ns
module Top;
    bit [1:0] v;
    covergroup cg;
        cp: coverpoint v { bins lo = {0, 1}; bins hi = {2, 3}; }
    endgroup
    cg c = new;
    initial begin v = 0; c.sample(); end
endmodule"#;
    let src2 = r#"`timescale 1ns/1ns
module Top;
    bit [1:0] v;
    covergroup cg;
        cp: coverpoint v { bins lo = {0, 1}; bins hi = {2, 3}; }
    endgroup
    cg c = new;
    initial begin v = 3; c.sample(); end
endmodule"#;

    let mut h1 = sv_simulation(src1);
    h1.run_until(1.0).unwrap();
    let db1_json = h1.coverage_db_json().unwrap();
    h1.save_coverage_db(db_path.to_str().unwrap().to_owned())
        .unwrap();

    let mut h2 = sv_simulation(src2);
    h2.run_until(1.0).unwrap();
    let db2_json = h2.coverage_db_json().unwrap();

    // Standalone merge, report, and diff functions.
    let merged_json = merge_coverage_dbs_json(vec![db1_json.clone(), db2_json]).unwrap();
    let report: serde_json::Value =
        serde_json::from_str(&coverage_db_to_report_json(merged_json.clone()).unwrap()).unwrap();
    assert_eq!(report["coverage"], 100.0);
    let diff: serde_json::Value =
        serde_json::from_str(&diff_coverage_dbs_json(db1_json, merged_json).unwrap()).unwrap();
    assert_eq!(diff["delta"], 50.0);

    // Loading saved DB into live handle merges into type coverage.
    h2.load_coverage_db(db_path.to_str().unwrap().to_owned())
        .unwrap();
    let live_report: serde_json::Value =
        serde_json::from_str(&h2.coverage_json().unwrap()).unwrap();
    assert_eq!(live_report["coverage"], 100.0);
}

#[test]
fn simulator_handle_exposes_coverage_and_database() {
    let source = r#"module Top(input bit clk, input bit [1:0] v);
    covergroup cg;
        cp: coverpoint v { bins lo = {0, 1}; bins hi = {2, 3}; }
    endgroup
    cg c;
    always @(posedge clk) begin
        if (c == null) c = new;
        c.sample();
    end
endmodule"#;
    let mut sim = NativeSimulatorHandle::new(
        vec![NapiSourceFile {
            content: source.into(),
            path: "Top.sv".into(),
        }],
        "Top".into(),
        None,
    )
    .unwrap();
    let events: serde_json::Value = serde_json::from_str(&sim.events_json).unwrap();
    let clk = events["clk"].as_u64().unwrap() as u32;
    sim.tick(clk).unwrap();
    let rep: serde_json::Value = serde_json::from_str(&sim.coverage_json().unwrap()).unwrap();
    assert_eq!(rep["coverage"], 50.0);
    let db_json = sim.coverage_db_json().unwrap();
    let db: serde_json::Value = serde_json::from_str(&db_json).unwrap();
    assert_eq!(db["formatVersion"], 1);
    assert_eq!(db["covergroups"].as_array().unwrap().len(), 1);
}

#[test]
fn run_timed_testbench_veryl_counter_with_sv_tb() {
    let veryl = r#"
module Counter (
    clk:   input  clock,
    rst:   input  reset,
    en:    input  logic,
    count: output logic<8>,
) {
    always_ff {
        if_reset {
            count = 0;
        } else if en {
            count += 1;
        }
    }
}
"#;
    let tb = r#"
module Tb;
    timeunit 1ns;
    timeprecision 1ns;

    logic clk;
    logic rst;
    logic en;
    logic [7:0] count;
    int errors;
    bit done;

    prj_Counter dut (.clk(clk), .rst(rst), .en(en), .count(count));

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        rst = 0;
        en = 0;
        errors = 0;
        done = 0;

        #12 rst = 1;
        en = 1;
        repeat (5) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            errors = errors + 1;
            $display("FAIL: count=%0d", count);
        end
        if (errors == 0) $display("PASS: sv_testbench_tests_veryl_counter");
        done = 1;
        $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![
            NapiSourceFile {
                content: veryl.to_string(),
                path: "src/Counter.veryl".to_string(),
            },
            NapiSourceFile {
                content: tb.to_string(),
                path: "src/Tb.sv".to_string(),
            },
        ],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["error"], serde_json::Value::Null, "{value}");
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], true, "{value}");
    assert_eq!(value["signals"]["errors"], "0", "{value}");
    assert_eq!(value["signals"]["done"], "1", "{value}");
    assert_eq!(value["signals"]["count"], "5", "{value}");
    assert_eq!(
        value["output"],
        serde_json::json!(["PASS: sv_testbench_tests_veryl_counter"]),
        "{value}"
    );
}

#[test]
fn run_timed_testbench_four_state_preserves_xz_semantics() {
    let tb = r#"
module Tb;
    logic uninit;
    logic driven_z;
    bit saw_x;
    bit saw_z;
    int init_val = 42;

    initial begin
        driven_z = 1'bz;
        #1;
        saw_x = (uninit === 1'bx);
        saw_z = (driven_z === 1'bz);
        $display("init=%0d x=%0b z=%0b", init_val, saw_x, saw_z);
        $finish;
    end
endmodule
"#;
    let make_tb_sources = || {
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }]
    };

    // Four-state mode preserves X and Z and exposes non-zero masks.
    let four_json = run_timed_testbench(
        make_tb_sources(),
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let four: serde_json::Value = serde_json::from_str(&four_json).unwrap();
    assert_eq!(four["passed"], true, "{four}");
    assert_eq!(four["signals"]["saw_x"], "1", "{four}");
    assert_eq!(four["signals"]["saw_z"], "1", "{four}");
    assert_eq!(four["signals"]["init_val"], "42", "{four}");
    assert_eq!(four["signalMasks"]["uninit"], "1", "{four}");
    assert_eq!(four["signalMasks"]["driven_z"], "1", "{four}");
    assert_eq!(
        four["output"],
        serde_json::json!(["init=42 x=1 z=1"]),
        "{four}"
    );

    // Two-state mode collapses unknowns to 0.
    let two_json = run_timed_testbench(
        make_tb_sources(),
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(false),
            ..Default::default()
        }),
    )
    .unwrap();
    let two: serde_json::Value = serde_json::from_str(&two_json).unwrap();
    assert_eq!(two["passed"], true, "{two}");
    assert_eq!(two["signals"]["saw_x"], "0", "{two}");
    assert_eq!(two["signals"]["saw_z"], "0", "{two}");
    assert_eq!(two["signalMasks"], serde_json::json!({}), "{two}");
}

#[test]
fn run_timed_testbench_standalone_sv_counter_example() {
    let sv = r#"
module CounterTb;
    timeunit 1ns;
    timeprecision 1ns;

    logic       clk;
    logic       rst_n;
    logic       en;
    logic [7:0] count;
    logic [7:0] uninit_sig;
    int         errors = 0;

    Counter dut (
        .clk   (clk),
        .rst_n (rst_n),
        .en    (en),
        .count (count)
    );

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        rst_n = 0;
        en = 0;

        if (uninit_sig !== 8'hxx) begin
            $error("FAIL: expected uninit_sig to be 8'hxx, got %b", uninit_sig);
            errors = errors + 1;
        end

        #12 rst_n = 1;
        en = 1;
        repeat (5) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            $error("FAIL: count=%0d, expected 5", count);
            errors = errors + 1;
        end

        en = 0;
        repeat (2) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            $error("FAIL: count changed while disabled: %0d", count);
            errors = errors + 1;
        end

        if (errors == 0) begin
            $display("PASS: Counter reached %0d and held steady at t=%0t", count, $time);
        end
        $finish;
    end
endmodule

module Counter (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       en,
    output logic [7:0] count
);
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            count <= 8'd0;
        end else if (en) begin
            count <= count + 8'd1;
        end
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: sv.to_string(),
            path: "src/CounterTb.sv".to_string(),
        }],
        "CounterTb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["error"], serde_json::Value::Null, "{value}");
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], true, "{value}");
    assert_eq!(value["signals"]["errors"], "0", "{value}");
    assert_eq!(value["signals"]["count"], "5", "{value}");
    assert_eq!(value["signalMasks"]["uninit_sig"], "255", "{value}");
    let lines = value["output"].as_array().unwrap();
    assert!(
        lines.iter().any(|l| l
            .as_str()
            .is_some_and(|s| s.contains("PASS: Counter reached 5"))),
        "{value}"
    );
}

#[test]
fn run_timed_testbench_fails_on_sv_error_and_fatal() {
    let err_tb = r#"
module Tb;
    initial begin
        $display("before error");
        $error("mismatch detected");
        $finish;
    end
endmodule
"#;
    let err_json = run_timed_testbench(
        vec![NapiSourceFile {
            content: err_tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let err_val: serde_json::Value = serde_json::from_str(&err_json).unwrap();
    assert_eq!(err_val["finished"], true, "{err_val}");
    assert_eq!(err_val["passed"], false, "{err_val}");
    let out_lines: Vec<String> = serde_json::from_value(err_val["output"].clone()).unwrap();
    assert!(
        out_lines.iter().any(|l| l.contains("before error")),
        "{err_val}"
    );
    assert!(
        out_lines.iter().any(|l| l.contains("mismatch detected")),
        "{err_val}"
    );

    let fatal_tb = r#"
module Tb;
    initial begin
        $fatal(1, "boom");
    end
endmodule
"#;
    let fatal_json = run_timed_testbench(
        vec![NapiSourceFile {
            content: fatal_tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let fatal_val: serde_json::Value = serde_json::from_str(&fatal_json).unwrap();
    assert_eq!(fatal_val["passed"], false, "{fatal_val}");
    assert!(
        fatal_val["error"]
            .as_str()
            .is_some_and(|e| e.contains("boom")),
        "{fatal_val}"
    );
}

#[test]
fn run_timed_testbench_fails_conservatively_on_ring_overflow() {
    let tb = r#"
module Tb;
    initial begin
        $error("mismatch");
        for (int i = 0; i < 1100; i = i + 1) begin
            $display("line %0d", i);
        end
        $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["passed"], false, "{value}");
    assert!(
        value["error"]
            .as_str()
            .is_some_and(|e| e.contains("overflowed")),
        "{value}"
    );
}

#[test]
fn run_timed_testbench_honors_deferred_assertions_flush_and_maturity() {
    // A deferred assertion whose process reruns in the same time slot is
    // flushed before maturity and must NOT fail the testbench.
    let flushed_tb = r#"
module Tb;
    logic a;
    logic b;

    always_comb begin
        assert #0 (a == b) else $error("glitch mismatch");
    end

    initial begin
        a = 0;
        b = 0;
        #1;
        a = 1;
        #0;
        b = 1;
        #1;
        $finish;
    end
endmodule
"#;
    let flushed_json = run_timed_testbench(
        vec![NapiSourceFile {
            content: flushed_tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let flushed: serde_json::Value = serde_json::from_str(&flushed_json).unwrap();
    assert_eq!(flushed["error"], serde_json::Value::Null, "{flushed}");
    assert_eq!(flushed["finished"], true, "{flushed}");
    assert_eq!(flushed["passed"], true, "{flushed}");

    // A deferred assertion that is NOT flushed matures at end of slot and fails.
    let matured_tb = r#"
module Tb;
    logic a;
    logic b;

    always_comb begin
        assert #0 (a == b) else $error("real mismatch");
    end

    initial begin
        a = 0;
        b = 0;
        #1;
        a = 1;
        #1;
        $finish;
    end
endmodule
"#;
    let matured_json = run_timed_testbench(
        vec![NapiSourceFile {
            content: matured_tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let matured: serde_json::Value = serde_json::from_str(&matured_json).unwrap();
    assert_eq!(matured["finished"], true, "{matured}");
    assert_eq!(matured["passed"], false, "{matured}");
    let lines = matured["output"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.as_str().is_some_and(|s| s.contains("real mismatch"))),
        "{matured}"
    );
}

#[test]
fn run_timed_testbench_honors_declaration_startup_ordering() {
    let tb = r#"
module Top;
    int m = 1;
    bit [7:0] first;
    bit [7:0] looped;

    initial m = 5;
    initial begin
        static int k = m + 1;
        static int j = k * 10;
        first = 8'(j);
        for (int i = 0; i < 3; i++) begin
            static int once = k;
            once++;
            looped = 8'(once);
        end
        #1 $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Top.sv".to_string(),
        }],
        "Top".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["error"], serde_json::Value::Null, "{value}");
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], true, "{value}");
    assert_eq!(value["signals"]["first"], "20", "{value}");
    assert_eq!(value["signals"]["looped"], "5", "{value}");
    assert_eq!(value["signals"]["m"], "5", "{value}");
}

#[test]
fn run_timed_testbench_enables_comb_observers_at_time_zero() {
    let tb = r#"
module Tb;
    always_comb $error("comb failure at time zero");

    initial begin
        #1 $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], false, "{value}");
    let lines = value["output"].as_array().unwrap();
    assert!(
        lines.iter().any(|l| {
            l.as_str()
                .is_some_and(|s| s.contains("comb failure at time zero"))
        }),
        "{value}"
    );
}

#[test]
fn run_timed_testbench_bounds_same_slot_display_flood_and_keeps_error_status() {
    let tb = r#"
module Tb;
    initial begin
        for (int i = 0; i < 12000; i = i + 1) begin
            #0;
            $display("padding payload line %0d: 0123456789abcdef0123456789abcdef", i);
        end
        $error("late error after truncation");
        $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], false, "{value}");
    let lines = value["output"].as_array().unwrap();
    assert!(lines.len() <= 10_001, "len={}", lines.len());
    assert_eq!(
        lines.last().and_then(|v| v.as_str()),
        Some("... (output truncated)"),
        "last={:?}",
        lines.last()
    );
}

#[test]
fn run_timed_testbench_surfaces_initial_readmem_load_error() {
    let tb = r#"
module Tb;
    logic [7:0] mem [0:3];

    initial begin
        $readmemh("definitely_missing_celox_memory_file.hex", mem);
    end

    initial begin
        #1 $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], false, "{value}");
    let lines = value["output"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.as_str().is_some_and(|s| s.contains("Error:"))),
        "{value}"
    );
}

#[test]
fn run_timed_testbench_handles_sformatf_and_pure_host_requests() {
    let tb = r#"
module Tb;
    int scanned_a;
    int scanned_b;
    int scan_count;
    int has_plusarg;
    int sample_val;
    int seed;

    initial begin
        automatic string msg;
        automatic string raw;
        int n = 42;
        msg = $sformatf("scope=%m n=%0d hex=%02x", n, n);
        $display("fmt:%s", msg);

        raw = "12 34";
        scan_count = $sscanf(raw, "%d %d", scanned_a, scanned_b);
        has_plusarg = $test$plusargs("NONEXISTENT");
        seed = 7;
        sample_val = $dist_uniform(seed, 10, 20);
        #1 $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["error"], serde_json::Value::Null, "{value}");
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], true, "{value}");
    assert_eq!(value["signals"]["scan_count"], "2", "{value}");
    assert_eq!(value["signals"]["scanned_a"], "12", "{value}");
    assert_eq!(value["signals"]["scanned_b"], "34", "{value}");
    assert_eq!(value["signals"]["has_plusarg"], "0", "{value}");
    let sample: i64 = value["signals"]["sample_val"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((10..=20).contains(&sample), "{value}");
    let lines = value["output"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.as_str() == Some("fmt:scope=Tb n=42 hex=2a")),
        "{value}"
    );
}

#[test]
fn run_timed_testbench_preserves_live_strings_across_heap_gc() {
    let tb = r#"
module Tb;
    string current;
    int limit;
    initial begin
        limit = 1500;
        for (int i = 0; i < limit; i = i + 1) begin
            current = $sformatf("iter_%0d", i);
            #1;
        end
    end
    initial begin
        automatic string live = $sformatf("live_%0d", 99);
        #1600;
        $display("gc:%s:%s", live, current);
        $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: Some(5000),
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["error"], serde_json::Value::Null, "{value}");
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], true, "{value}");
    let lines = value["output"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.as_str() == Some("gc:live_99:iter_1499")),
        "{value}"
    );
}

#[test]
fn run_timed_testbench_handles_watched_out_of_line_task_disable() {
    let tb = r#"
module Top(output int returned, output int escaped);
    task automatic work(input bit outer);
        if (outer) begin
            helper();
            escaped++;
        end else begin
            #1;
            disable work;
        end
    endtask
    task automatic helper();
        work(0);
        escaped++;
        #90;
    endtask
    initial begin
        work(1);
        returned = $time;
        #1 $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: tb.to_string(),
            path: "src/Top.sv".to_string(),
        }],
        "Top".to_string(),
        Some(NapiTimedTestbenchOptions {
            max_steps: None,
            four_state: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["error"], serde_json::Value::Null, "{value}");
    assert_eq!(value["finished"], true, "{value}");
    assert_eq!(value["passed"], true, "{value}");
    assert_eq!(value["signals"]["escaped"], "0", "{value}");
    assert_eq!(value["signals"]["returned"], "1", "{value}");
}

#[test]
fn run_timed_testbench_records_auto_vcd_with_four_state_signals() {
    let sv = r#"
module CounterTb;
    timeunit 1ns;
    timeprecision 1ns;

    logic       clk;
    logic       rst_n;
    logic [7:0] count;
    logic [7:0] uninit_sig;

    Counter dut (.clk(clk), .rst_n(rst_n), .count(count));

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        rst_n = 0;
        #12 rst_n = 1;
        repeat (3) @(posedge clk);
        #1 $finish;
    end
endmodule

module Counter(input logic clk, input logic rst_n, output logic [7:0] count);
    timeunit 1ns;
    timeprecision 1ns;
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) count <= 8'd0;
        else count <= count + 8'd1;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: sv.to_string(),
            path: "src/CounterTb.sv".to_string(),
        }],
        "CounterTb".to_string(),
        Some(NapiTimedTestbenchOptions {
            four_state: Some(true),
            vcd: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["passed"], true, "{value}");
    assert_eq!(value["vcdFile"], serde_json::Value::Null, "{value}");
    let vcd = value["vcd"].as_str().expect("expected auto VCD string");
    assert!(vcd.contains("$timescale 1ns $end"), "{vcd}");
    assert!(vcd.contains("$scope module CounterTb $end"), "{vcd}");
    assert!(vcd.contains("$scope module CounterTb.dut $end"), "{vcd}");
    assert!(vcd.contains("bxxxxxxxx "), "{vcd}");
    assert!(vcd.contains("#0\n"), "{vcd}");
    assert!(vcd.contains("#5\n"), "{vcd}");
}

#[test]
fn run_timed_testbench_honors_sv_dumpfile_and_dumpvars_without_vcd_option() {
    let sv = r#"
module Tb;
    timeunit 1ns;
    timeprecision 1ns;

    logic clk = 0;
    logic [3:0] data = 4'd0;

    initial begin
        $dumpfile("waves.vcd");
        $dumpvars(0, Tb);
        #5 clk = 1; data = 4'hA;
        #5 clk = 0; data = 4'h5;
        #5 $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: sv.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            four_state: Some(true),
            vcd: Some(false),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["passed"], true, "{value}");
    assert_eq!(value["vcdFile"], "waves.vcd", "{value}");
    let vcd = value["vcd"].as_str().expect("expected SV $dumpvars VCD");
    assert!(vcd.contains("$timescale 1ns $end"), "{vcd}");
    assert!(vcd.contains("b1010 "), "{vcd}");
    assert!(vcd.contains("b101 "), "{vcd}");
}

#[test]
fn run_timed_testbench_caps_vcd_output_with_max_vcd_bytes() {
    let sv = r#"
module Tb;
    logic [31:0] ctr;
    initial begin
        ctr = 0;
        for (int i = 0; i < 200; i = i + 1) begin
            #1 ctr = i;
        end
        $finish;
    end
endmodule
"#;
    let json = run_timed_testbench(
        vec![NapiSourceFile {
            content: sv.to_string(),
            path: "src/Tb.sv".to_string(),
        }],
        "Tb".to_string(),
        Some(NapiTimedTestbenchOptions {
            four_state: Some(true),
            vcd: Some(true),
            max_vcd_bytes: Some(512),
            ..Default::default()
        }),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["passed"], true, "{value}");
    let vcd = value["vcd"].as_str().expect("expected truncated VCD");
    assert!(
        vcd.contains("$comment VCD dump limit reached $end"),
        "{vcd}"
    );
    assert!(vcd.len() < 4096, "expected bounded VCD, got {}", vcd.len());
}
