//! A large kernel run is a callee of its own (`Plan::kernel_run_unit`).
use crate::{RuntimeEvent, SchedulerMode, Simulation};

/// A kernel whose run is large: it stages many nonblocking assignments,
/// makes a host request (`$display`, after which every wait is scanned),
/// writes what another process waits on and finishes the simulation.
fn source() -> String {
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
    source += "    if (count % 5 == 0) $display(\"%0t %h %h\", $time, acc, r7);\n    if (count == 40) $finish;\n  end\n";
    source += "  initial forever begin @(acc); seen++; end\n";
    source += "  final $display(\"FINAL %0d %0d %h %h\", count, seen, acc, r79);\nendmodule\n";
    source
}

#[test]
fn a_large_kernel_run_is_a_callee_and_runs_as_inlined() {
    let source = source();
    let options = crate::SimulatorOptions {
        emit_triggers: true,
        scheduler: SchedulerMode::Compiled,
        ..Default::default()
    };
    let (program, _) = crate::compile_sv_to_sir(
        &[(source.as_str(), std::path::Path::new("kernel-run.sv"))],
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
