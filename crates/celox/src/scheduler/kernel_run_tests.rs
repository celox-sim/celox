//! A large kernel run is a callee of its own (`Plan::kernel_run_unit`).
use crate::{RuntimeEvent, SchedulerMode, Simulation};

/// A kernel whose run is large: it stages many nonblocking assignments,
/// writes what another process waits on and finishes the simulation.
fn source(after_capture: &str) -> String {
    let mut source = String::from(
        "`timescale 1ns/1ns\nmodule Top;\n  bit clk = 0;\n  always #1 clk = ~clk;\n  int count = 0, seen = 0;\n  logic [31:0] acc = 0;\n",
    );
    for index in 0..80 {
        source += &format!("  logic [31:0] r{index} = 0;\n");
    }
    source += "  initial forever begin\n    @(posedge clk);\n    count++;\n    acc <= acc ^ (count * 32'd2654435761);\n";
    for index in 0..80 {
        source += &format!("    r{index} <= r{} + count + {index};\n", (index + 1) % 80);
    }
    source += after_capture;
    source += "\n    if (count == 40) $finish;\n  end\n";
    source += "  initial forever begin @(acc); seen++; end\n";
    source += "  final $display(\"FINAL %0d %0d %h %h\", count, seen, acc, r79);\nendmodule\n";
    source
}

fn outlined_runs(source: &str) -> (Vec<super::Unit>, Vec<String>) {
    let options = crate::SimulatorOptions {
        emit_triggers: true,
        scheduler: SchedulerMode::Compiled,
        ..Default::default()
    };
    let (program, _) = crate::compile_sv_to_sir(
        &[(source, std::path::Path::new("kernel-run.sv"))],
        "Top",
        &[],
        &[],
        false,
        &Default::default(),
        None,
        None,
        None,
        None,
        &[],
        &options.optimize_options,
    )
    .unwrap();
    let mut program = program.into_laid_out(false);
    crate::scheduler::enable_native_services(&mut program);
    let schema = program.runtime.runtime_schema.scheduler.clone().unwrap();
    let plan = crate::scheduler::Plan::new(&program, &schema.slots, false).unwrap();
    let (mut callees, mut roles) = (Vec::new(), Vec::new());
    crate::scheduler::generate_unit(
        &plan,
        &program,
        &schema.slots,
        true,
        &mut callees,
        &mut roles,
    );
    (callees, roles)
}

#[test]
fn many_small_runs_share_one_inline_budget() {
    use std::fmt::Write;

    let design = |n| {
        let mut source =
            String::from("`timescale 1ns/1ns\nmodule Top; bit clk; always #1 clk = ~clk;\n");
        for i in 0..n {
            writeln!(source, "int a{i}, b{i}, c{i}, d{i};").unwrap();
            writeln!(source, "initial forever begin @(posedge clk);").unwrap();
            writeln!(
                source,
                "a{i} <= b{i}+1; b{i} <= c{i}+2; c{i} <= d{i}+3; d{i} <= a{i}+4; end"
            )
            .unwrap();
        }
        // Once the inline budget is exhausted this process is outlined too.
        // It uses a service but never charges a loop budget (#7778).
        source.push_str(
            r#"integer fd; initial fd = $fopen("unused.txt", "w"); final $fclose(fd);
endmodule"#,
        );
        source
    };
    let runs = |n| {
        let (callees, roles) = outlined_runs(&design(n));
        for unit in &callees {
            unit.verify();
        }
        callees
            .iter()
            .zip(roles)
            .filter(|(_, role)| role.starts_with("kernel run "))
            .map(|(unit, _)| super::instructions(unit).count())
            .collect::<Vec<_>>()
    };
    assert!(runs(1).is_empty());
    let sizes = runs(192);
    assert!(!sizes.is_empty());
    assert!(sizes.len() < 192);
    assert!(sizes.iter().all(|&n| n < 4096));
}

#[test]
fn a_large_kernel_run_is_a_callee_and_runs_as_inlined() {
    let source = source(r#"    if (count % 5 == 0) $display("%0t %h %h", $time, acc, r7);"#);
    let (_, roles) = outlined_runs(&source);
    let runs = roles
        .iter()
        .filter(|role| role.starts_with("kernel run "))
        .count();
    assert_eq!(runs, 1, "the large kernel's run is a callee: {roles:?}");

    // Also with a partitioned settle, which marks after the run's stores in
    // the callee, checked against a full settle.
    let run = |mode, partitioned: bool| {
        let mut builder = Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("kernel-run.sv"))],
            "Top",
        )
        .scheduler_mode(mode);
        if partitioned {
            builder = builder
                .enable_pass(crate::SirPass::PartitionedSettle)
                .settle_partition(crate::SettlePartition::Always)
                .settle_check(true);
        }
        let mut sim = builder.build_native().unwrap();
        sim.run_until(1000).unwrap();
        assert!(sim.is_finished(), "{mode:?}");
        let lines = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                RuntimeEvent::Display { message } => {
                    Some(String::from_utf8_lossy(&message).into_owned())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        (sim.time(), lines, sim.scheduler_stats())
    };
    let (time, reference, _) = run(SchedulerMode::Reference, false);
    assert!(reference.len() >= 8, "{reference:?}");
    for partitioned in [false, true] {
        let (native_time, native, stats) = run(SchedulerMode::Compiled, partitioned);
        assert_eq!((native_time, &native), (time, &reference), "{partitioned}");
        assert!(stats.compiled_slots > 0, "{stats:?}");
    }
}

fn watched_source(after_capture: &str) -> String {
    let mut source = source(after_capture).replace("endmodule", "");
    // Keep a full scan large enough to be outlined.
    for i in 0..36 {
        source += &format!("int w{i} = 0; initial forever begin @(r{i}); w{i}++; end\n");
    }
    source
}

/// The run always calls its separately compiled kernel body. Count
/// only the other nested calls, which in this design scan the waits.
fn run_calls_wait_scan(source: &str) -> bool {
    let (callees, roles) = outlined_runs(source);
    let mut runs = callees
        .iter()
        .zip(&roles)
        .filter(|(_, role)| role.starts_with("kernel run "));
    let (run, _) = runs.next().expect("one outlined run");
    assert!(runs.next().is_none(), "{roles:?}");
    let mut writer = false;
    let mut scan = false;
    for inst in super::instructions(run) {
        if let super::SIRInstruction::ExternCall { func, .. } = inst
            && let Some(callee) = celox_sir::extern_abi::native_kernel_index(*func)
                .and_then(|i| i.checked_sub(super::CALLEE_PLACEHOLDER))
        {
            if roles[callee as usize].starts_with("kernel ") {
                writer = true;
            } else {
                scan = true;
            }
        }
    }
    assert!(writer, "expected the kernel body among {roles:?}");
    scan
}

#[test]
fn hotspot_scheduler_links_nested_wait_scans() {
    // The large kernel calls the shared scan after a host request. Each
    // observer sees its register's NBA when the scheduler publishes it.
    // A display may be buffered. A plusarg query always suspends for
    // a synchronous host result.
    let mut source = watched_source(r#"if ($test$plusargs("extra_step")) count++;"#);
    source += "endmodule\n";
    assert!(
        run_calls_wait_scan(&source),
        "a host call must recheck the wait list"
    );
    let make = |mode| {
        Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("nested-scan.sv"))],
            "Top",
        )
        .scheduler_mode(mode)
        .build_unpublished_scheduler_test()
        .unwrap()
    };
    let mut reference = make(SchedulerMode::Reference);
    let mut staged = make(SchedulerMode::Compiled);
    staged
        .simulator
        .backend
        .interp_for_test()
        .set_hotspot_inline_budget_for_test(0);
    staged.simulator.backend.publish_scheduler_for_test();
    for end in [22, 100] {
        reference.run_until(end).unwrap();
        staged.run_until(end).unwrap();
        for name in ["acc", "r7", "w3", "w11", "count"] {
            assert_eq!(
                staged.get_four_state(staged.signal(name)),
                reference.get_four_state(reference.signal(name)),
                "{name} at {end}"
            );
        }
        assert_eq!(staged.time(), reference.time());
        assert_eq!(staged.is_finished(), reference.is_finished());
        assert_eq!(
            staged.drain_runtime_events(),
            reference.drain_runtime_events()
        );
    }
    assert!(staged.is_finished());
    assert!(staged.scheduler_stats().compiled_slots > 0);
}

#[test]
fn queued_writes_only_scan_the_waits_affected_by_blocking_stores() {
    // A large kernel with NBA captures, an ordinary blocking store and
    // no host requests. Only pulse can wake a waiter before publication.
    let mut source = watched_source("pulse = ~pulse;")
        .replace("bit clk = 0;", "bit clk = 0; bit pulse = 0; int woke = 0;");
    source += "initial forever begin @(posedge pulse); woke++; end\n";
    source += "endmodule\n";
    assert!(
        !run_calls_wait_scan(&source),
        "an NBA capture rechecked the full wait list"
    );
    let run = |mode| {
        let mut sim = Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("nba-wait.sv"))],
            "Top",
        )
        .scheduler_mode(mode)
        .build_native()
        .unwrap();
        sim.run_until(1000).unwrap();
        assert!(sim.is_finished());
        if mode == SchedulerMode::Compiled {
            assert!(sim.scheduler_stats().compiled_slots > 0);
        }
        ["woke", "w3", "w11", "seen"].map(|name| sim.get(sim.signal(name)))
    };
    let reference = run(SchedulerMode::Reference);
    assert_eq!(reference[0], 20u8.into());
    assert!(reference[1] > 0u8.into());
    assert_eq!(run(SchedulerMode::Compiled), reference);
}
