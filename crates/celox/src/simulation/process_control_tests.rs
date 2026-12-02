//! Private scheduler storage and progress contracts for process controls.
use super::Simulation;
use crate::SimBackend;
use std::path::Path;

fn sources(case: &str) -> String {
    let design = celox_test_suite::sv::case(case).unwrap().design();
    assert_eq!(design.sources.len(), 1);
    format!("`timescale 1ns/1ns\n{}", design.sources[0].text)
}

/// Check the stored counts directly: waiting for this many events would
/// make an end-to-end timing assertion impractical.
#[test]
fn repeated_triggers_keep_the_entire_real_event_count() {
    use num_bigint::BigUint;

    let source = r#"`timescale 1ns/1ns
module Top;
    event tick, done;
    initial begin
        ->> repeat($bitstoreal(64'h43e0000000000000)) @tick done;
        ->> repeat($bitstoreal(64'h4630000000000001)) @tick done;
        ->> repeat($bitstoshortreal(32'h7f7fffff)) @tick done;
        ->> repeat($bitstoreal(64'h7fefffffffffffff)) @tick done;
        #1 ->tick;
    end
endmodule"#;
    let one = BigUint::from(1u8);
    let counts = [
        &one << 63usize,
        (&one << 100usize) + (&one << 48usize),
        (&one << 128usize) - (&one << 104usize),
        (&one << 1024usize) - (&one << 971usize),
    ];
    fn verify<B: SimBackend>(mut sim: Simulation<B>, counts: &[BigUint]) {
        for ticks in 0..=1u64 {
            sim.run_until(ticks).unwrap();
            let state = sim.state.schedule_key();
            let mut remaining: Vec<_> = state
                .armed_triggers
                .into_values()
                .map(|trigger| trigger.remaining)
                .collect();
            remaining.sort_unstable();
            let expected: Vec<_> = counts.iter().map(|count| count - ticks).collect();
            assert_eq!(remaining, expected);
        }
    }
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("real_count.sv"))], "Top");
    verify(build().build_native().unwrap(), &counts);
    verify(build().build_interpreter().unwrap(), &counts);
    #[cfg(feature = "cranelift")]
    verify(build().build_cranelift().unwrap(), &counts);
    #[cfg(feature = "wasm-runtime")]
    verify(build().build_wasm().unwrap(), &counts);
}

#[test]
fn mutual_status_waits_do_not_consume_the_slot_budget() {
    fn verify<B: SimBackend>(mut sim: Simulation<B>) {
        sim.state.set_slot_budgets(128, 4096);
        sim.run_until(5).unwrap();
        assert_eq!(sim.get(sim.signal("checks")), 2u8.into());
        assert_eq!(sim.get(sim.signal("observed_at")), 3u8.into());
    }
    let source = sources("fork_control::process_mutual_status_waits_advance_to_cancellation");
    for four_state in [false, true] {
        let build = || {
            Simulation::from_sv_sources(vec![(&source, Path::new("status_cycle.sv"))], "Top")
                .four_state(four_state)
        };
        verify(build().build_native().unwrap());
        verify(build().build_interpreter().unwrap());
        #[cfg(feature = "cranelift")]
        verify(build().build_cranelift().unwrap());
        #[cfg(feature = "wasm-runtime")]
        verify(build().build_wasm().unwrap());
    }
}

#[test]
fn externally_killed_frames_release_storage_and_preserve_rng() {
    fn verify<B: SimBackend>(mut sim: Simulation<B>) {
        for time in 1..=16u64 {
            sim.run_until(time).unwrap();
            assert_eq!(sim.get(sim.signal("checks")), time.into());
            let state = sim.state.schedule_key();
            let killed: Vec<_> = state
                .activations
                .iter()
                .filter(|a| a.control.exposed && a.control.killed)
                .collect();
            assert_eq!(killed.len(), time as usize);
            for target in killed {
                assert!(!target.live);
                assert!(
                    target.private.is_empty(),
                    "killed worker retains its private frame"
                );
                assert!(
                    target.locals.is_empty(),
                    "killed worker retains lexical cells"
                );
                assert!(
                    target.parent.is_none(),
                    "retired leaf retains its parent link"
                );
                assert!(
                    target.control.random.is_some(),
                    "retirement lost the RNG state"
                );
            }
        }
        assert_eq!(sim.get(sim.signal("late")), 0u8.into());
    }
    let source = r#"`timescale 1ns/1ns
      module Top(output int checks, late);
       process worker;
       string state;
       initial begin
        checks=0; late=0;
        for (int i=0; i<16; i++) begin
         fork begin
          automatic bit [4095:0] payload='1;
          worker=process::self(); worker.srandom(17+i); #1000; late=payload[0];
         end join_none
         #1; state=worker.get_randstate(); worker.kill();
         checks+=(worker.status()==process::KILLED && state==worker.get_randstate());
        end
       end
      endmodule"#;
    for four_state in [false, true] {
        let build = || {
            Simulation::from_sv_sources(vec![(source, Path::new("kill_storage.sv"))], "Top")
                .four_state(four_state)
        };
        verify(build().build_native().unwrap());
        verify(build().build_interpreter().unwrap());
        #[cfg(feature = "cranelift")]
        verify(build().build_cranelift().unwrap());
        #[cfg(feature = "wasm-runtime")]
        verify(build().build_wasm().unwrap());
    }
}

#[test]
fn program_exit_discards_suspension_and_dead_wakeups() {
    fn verify<B: SimBackend>(mut sim: Simulation<B>) {
        for time in [2, 3] {
            sim.run_until(time).unwrap();
            let state = sim.state.schedule_key();
            let ended = state
                .activations
                .iter()
                .filter(|activation| activation.control.exposed)
                .collect::<Vec<_>>();
            assert_eq!(ended.len(), 1);
            assert!(!ended[0].live);
            assert!(ended[0].control.suspended.is_none());
            assert!(ended[0].control.awaiting.is_none());
            assert!(ended[0].control.observes.is_empty());
            assert!(
                state
                    .process_wakeups
                    .iter()
                    .all(|(_, id)| state.activations[*id].live)
            );
        }
        sim.run_until(9).unwrap();
        assert_eq!(sim.get(sim.signal("late")), 0u8.into());
    }
    let source = sources("fork_control::process_resume_after_program_exit_is_noop");
    for four_state in [false, true] {
        let build = || {
            Simulation::from_sv_sources(vec![(&source, Path::new("exit_resume.sv"))], "Top")
                .four_state(four_state)
        };
        verify(build().build_native().unwrap());
        verify(build().build_interpreter().unwrap());
        #[cfg(feature = "cranelift")]
        verify(build().build_cranelift().unwrap());
        #[cfg(feature = "wasm-runtime")]
        verify(build().build_wasm().unwrap());
    }
}

/// A named fork branch takes a process handle only when a sibling `disable`
/// names it (IEEE 1800-2023 9.6.2): a handle exposes its process, whose
/// record is then kept for the rest of the simulation, so a fork that only
/// labels its branches must go on reusing the records of finished children.
#[test]
fn labelled_fork_branches_reuse_their_process_records() {
    fn verify<B: SimBackend>(mut sim: Simulation<B>) {
        let mut records = Vec::new();
        for time in [4u64, 16] {
            sim.run_until(time).unwrap();
            assert_eq!(sim.get(sim.signal("rounds")), time.into());
            let state = sim.state.schedule_key();
            assert!(state.activations.iter().all(|a| !a.control.exposed));
            records.push(state.activations.len());
        }
        assert_eq!(records[0], records[1], "fork children are not reused");
    }
    let source = "`timescale 1ns/1ns
module Top(output int rounds);
    initial forever begin
        fork
            begin : left #1; end
            begin : right #1; end
        join
        rounds = rounds + 1;
    end
endmodule
";
    for four_state in [false, true] {
        let build = || {
            Simulation::from_sv_sources(vec![(source, Path::new("labelled_fork.sv"))], "Top")
                .four_state(four_state)
        };
        verify(build().build_native().unwrap());
        verify(build().build_interpreter().unwrap());
        #[cfg(feature = "cranelift")]
        verify(build().build_cranelift().unwrap());
        #[cfg(feature = "wasm-runtime")]
        verify(build().build_wasm().unwrap());
    }
}

/// A process that ended is reused once the heap collected every handle
/// that named it (IEEE 1800-2023 9.7): a fork loop that takes
/// `process::self()` in each child keeps the processes it holds handles of,
/// and no more. The handles it keeps, in a class property, a queue, the
/// index of an associative array, a package variable and a variable that a
/// fork shares, go on naming their processes.
#[test]
fn ended_processes_are_reused_once_no_handle_names_them() {
    const ROUNDS: u64 = 3000;
    fn verify<B: SimBackend>(mut sim: Simulation<B>) {
        // The heap collects after a number of new entries, so up to about
        // that many ended processes wait for it: the count reaches its peak
        // by the second collection and stays about there.
        sim.run_until(ROUNDS * 2 / 3).unwrap();
        let before = sim.state.schedule_key().activations.len();
        sim.run_until(ROUNDS + 10).unwrap();
        assert_eq!(sim.get(sim.signal("rounds")), ROUNDS.into());
        assert_eq!(sim.get(sim.signal("checks")), 255u8.into());
        let after = sim.state.schedule_key().activations.len();
        assert!(
            after < before + 64 && after < ROUNDS as usize / 2,
            "{before} then {after} activations held after {ROUNDS} forks"
        );
    }
    let source = r#"`timescale 1ns/1ns
    package keep_pkg; process held; endpackage
    module Top(output int rounds, output int checks);
      class Holder; process p; endclass
      Holder holder = new;
      process queued[$];
      bit keyed[process];
      process p, killed;
      initial begin
        automatic process boxed;
        rounds = 0; checks = 0;
        fork begin holder.p = process::self(); end join_none
        fork begin queued.push_back(process::self()); end join_none
        fork begin keyed[process::self()] = 1; end join_none
        fork begin keep_pkg::held = process::self(); end join_none
        fork begin boxed = process::self(); end join_none
        fork begin killed = process::self(); #5; end join_none
        #1 killed.kill();
        for (int i = 0; i < 3000; i++) begin
          fork begin p = process::self(); end join_none
          #1 rounds++;
        end
        checks = (holder.p.status() == process::FINISHED)
          + (queued[0].status() == process::FINISHED) * 2
          + (keep_pkg::held.status() == process::FINISHED) * 4
          + (boxed.status() == process::FINISHED) * 8
          + (killed.status() == process::KILLED) * 16
          + (keyed.num() == 1) * 32
          + (p.status() == process::FINISHED) * 64;
        foreach (keyed[k]) checks += (k.status() == process::FINISHED) * 128;
        killed.await();
      end
    endmodule"#;
    for four_state in [false, true] {
        let build = || {
            Simulation::from_sv_sources(vec![(source, Path::new("reuse.sv"))], "Top")
                .four_state(four_state)
        };
        verify(build().build_native().unwrap());
        verify(build().build_interpreter().unwrap());
        #[cfg(feature = "cranelift")]
        verify(build().build_cranelift().unwrap());
    }
}
