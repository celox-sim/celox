//! Portable state files are a Celox API, not a language conformance fixture.
use celox::{SimBackend, Simulation, StateFile};
use celox_runtime::ProcessRef;
use std::path::Path;

const SOURCE: &str = r#"`timescale 1ns/1ns
module Top(output int q);
 initial begin
   q=0;
   fork
     begin #2; q=q+1; end
     begin #4; q=q+2; end
   join
   q=q+4;
 end
endmodule"#;
fn bytes(file: &StateFile) -> StateFile {
    let mut bytes = Vec::new();
    file.write_to(&mut bytes).unwrap();
    StateFile::read_from(bytes.as_slice()).unwrap()
}
fn finish<B: SimBackend>(sim: &mut Simulation<B>) {
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
    sim.run_until(5).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 7u8.into());
}
fn saved() -> StateFile {
    let mut sim = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    bytes(&sim.save_state().unwrap())
}
#[test]
fn reused_child_slots_keep_spawn_order_after_restore() {
    // The first child retires while the second waits. The third can
    // reuse that earlier slot. A child created after restore must
    // still run after both older siblings when all three wake together.
    let source = r#"
        `timescale 1ns/1ns
        module Top(output int q);
            bit go;
            initial begin
                fork
                    begin #1; end
                    begin @(posedge go); q=10*q+1; end
                join_none
                #2;
                fork
                    begin @(posedge go); q=10*q+2; end
                join_none
                #4;
                fork
                    begin @(posedge go); q=10*q+3; end
                join_none
                #3 go=1;
                wait fork;
            end
        endmodule
    "#;
    fn check<B: SimBackend>(sim: &mut Simulation<B>) {
        sim.run_until(10).unwrap();
        assert_eq!(sim.get(sim.signal("q")), 123u8.into());
    }
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("order.sv"))], "Top");
    let mut direct = build().build_interpreter().unwrap();
    direct.run_until(5).unwrap();
    let checkpoint = direct.checkpoint().unwrap();
    let file = bytes(&direct.save_state().unwrap());
    check(&mut direct);
    direct.restore(&checkpoint).unwrap();
    check(&mut direct);
    let mut other = build().build_interpreter().unwrap();
    other.load_state(&file).unwrap();
    check(&mut other);
    let mut native = build().build_native().unwrap();
    check(&mut native);
}

#[test]
fn suspended_memory_dumps_preserve_the_frame_across_backends() {
    suspended_dump("", "");
}

#[test]
fn forked_memory_dumps_preserve_the_frame_across_backends() {
    suspended_dump("fork begin", "end begin #2; end join");
}

fn suspended_dump(start: &str, finish: &str) {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.bin");
    let second = dir.path().join("second.bin");
    let source = format!(
        r#"`timescale 1ns/1ns
module Top;
  logic [7:0] mem [0:3];
  initial begin
    {start}
    mem[2] = 8'h35;
    #3;
    $writememh("{}", mem, 2, 2);
    mem[2] = 8'h21;
    #2;
    $writememb("{}", mem, 2, 2);
    {finish}
  end
endmodule"#,
        first.to_string_lossy().replace('\\', "/"),
        second.to_string_lossy().replace('\\', "/")
    );
    fn shape(file: &StateFile) -> Vec<(String, u64, bool, celox_runtime::FrameValueKind)> {
        let activations = &file.schedule.as_ref().unwrap().processes.activations;
        assert!(!activations.is_empty());
        let mut slots = activations
            .iter()
            .flat_map(|activation| {
                let args = activation
                    .private
                    .iter()
                    .filter(|(name, _)| name.contains("file_arg"));
                // Each live fork arm shares the kernel's six-slot layout.
                assert_eq!(args.clone().count(), 6);
                args
            })
            .map(|(name, v)| (name.clone(), v.width, v.is_4state, v.kind))
            .collect::<Vec<_>>();
        slots.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        slots
    }
    fn finish_dumps<B: SimBackend>(sim: &mut Simulation<B>, first: &Path, second: &Path) {
        let checkpoint = sim.checkpoint().unwrap();
        sim.run_until(2).unwrap();
        sim.restore(&checkpoint).unwrap();
        sim.run_until(4).unwrap();
        assert_eq!(std::fs::read_to_string(first).unwrap(), "35\n");
        assert!(!second.exists());
        sim.run_until(6).unwrap();
        assert_eq!(std::fs::read_to_string(second).unwrap(), "00100001\n");
        std::fs::remove_file(first).unwrap();
        std::fs::remove_file(second).unwrap();
    }
    for four_state in [true, false] {
        let build = || {
            Simulation::from_sv_sources(vec![(&source[..], Path::new("dump.sv"))], "Top")
                .four_state(four_state)
        };
        let mut direct = build().build_interpreter().unwrap();
        let mut native = build().build_native().unwrap();
        direct.run_until(1).unwrap();
        native.run_until(1).unwrap();
        let interpreted = bytes(&direct.save_state().unwrap());
        let compiled = bytes(&native.save_state().unwrap());
        // Each request owns its filename and bounds. The array stays in
        // design storage. Slot names, widths, masks and kinds must agree.
        let slots = shape(&interpreted);
        assert_eq!(slots, shape(&compiled));
        // Both schedules resolve before the portable restore rejects
        // external I/O. The host filesystem is never part of a StateFile.
        for result in [
            native.load_state(&interpreted),
            direct.load_state(&compiled),
        ] {
            assert!(
                matches!(
                    result,
                    Err(celox::StateError::Checkpoint(
                        celox::CheckpointError::ExternalSystemTasks
                    ))
                ),
                "{result:?}"
            );
        }
        finish_dumps(&mut direct, &first, &second);
        finish_dumps(&mut native, &first, &second);
    }
}

/// A service call in one waiting process must not require the host to
/// scan all the other waiters at every clock edge.
#[test]
fn clocked_memory_dumps_keep_running_in_the_compiled_scheduler() {
    for four in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("words.hex");
        let second = dir.path().join("words.bin");
        let source = format!(
            r#"`timescale 1ns/1ns
            module Top(output int ticks);
                bit clk;
                logic [12:0] words [1024:-1];
                int pos;
                initial begin
                    ticks = 0;
                    pos = 1;
                    words[1] = 13'h1234;
                    words[0] = 13'b00110000110xz;
                end
                always #1 clk = !clk;
                always @(posedge clk) ticks <= ticks + 1;
                always @(posedge clk) begin
                    if (ticks == 2)
                        $writememh("{}", words, pos, pos);
                    if (ticks == 5)
                        $writememb("{}", words, pos - 1, pos);
                end
            endmodule"#,
            first.to_string_lossy().replace('\\', "/"),
            second.to_string_lossy().replace('\\', "/"),
        );
        let build = || {
            Simulation::from_sv_sources(vec![(&source[..], Path::new("clocked.sv"))], "Top")
                .four_state(four)
        };
        let mut reference = build().build_interpreter().unwrap();
        reference.run_until(16).unwrap();
        let a = std::fs::read(&first).unwrap();
        let b = std::fs::read(&second).unwrap();
        assert_eq!(a, b"1234\n");
        if four {
            assert_eq!(b, b"00110000110xz\n1001000110100\n");
        }
        std::fs::remove_file(&first).unwrap();
        std::fs::remove_file(&second).unwrap();

        let mut native = build().build_native().unwrap();
        native.run_until(7).unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), a);
        assert!(!second.exists());
        std::fs::remove_file(&first).unwrap();
        let checkpoint = native.checkpoint().unwrap();
        for attempt in 0..2 {
            if attempt != 0 {
                native.restore(&checkpoint).unwrap();
            }
            let before = native.scheduler_stats().compiled_slots;
            native.run_until(16).unwrap();
            let stats = native.scheduler_stats();
            assert_eq!(stats.compiled_slots - before, 9, "{stats:?}");
            assert!(stats.native_service_calls > 0);
            assert_eq!(native.get(native.signal("ticks")), 8u32.into());
            assert!(!first.exists());
            assert_eq!(std::fs::read(&second).unwrap(), b);
            std::fs::remove_file(&second).unwrap();
        }
    }
}

#[test]
fn forked_memory_dumps_have_private_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a.hex");
    let second = dir.path().join("b.hex");
    let source = format!(
        r#"`timescale 1ns/1ns
        module Top;
            logic [7:0] mem[1:0];
            initial begin
                mem[0] = 8'h12; mem[1] = 8'h34;
                #1;
                fork
                    begin #2; $writememh("{}",mem,0,0); end
                    begin #3; $writememh("{}",mem,1,1); end
                join
            end
        endmodule"#,
        first.to_string_lossy().replace('\\', "/"),
        second.to_string_lossy().replace('\\', "/"),
    );
    let mut native = Simulation::from_sv_sources(vec![(&source[..], Path::new("fork.sv"))], "Top")
        .build_native()
        .unwrap();
    native.run_until(5).unwrap();
    assert_eq!(std::fs::read(first).unwrap(), b"12\n");
    assert_eq!(std::fs::read(second).unwrap(), b"34\n");
    assert!(
        native
            .scheduler_stats()
            .kernels
            .iter()
            .any(|k| matches!(k, celox::KernelSchedule::Reference(_)))
    );
}

#[test]
fn caller_watches_survive_a_nested_disable_across_backends() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 task automatic inner(input int id);
   begin : waiting
     if (id == 0) #80;
     else #2;
     if (id == 1) disable waiting;
     disable inner;
   end
 endtask
 task automatic middle(input int id);
   inner(id);
   q++;
   #100;
   q+=100;
 endtask
 task automatic outer(input int id);
   if (id < 2) middle(id);
   else #4;
   disable outer;
 endtask
 initial begin
   fork outer(0); outer(1); outer(2); join
   q+=10;
 end
endmodule"#;
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("nested.sv"))], "Top");
    fn check<A: SimBackend, B: SimBackend>(mut origin: Simulation<A>, mut target: Simulation<B>) {
        origin.run_until(1).unwrap();
        // Both the inner task and its named block enclose the first wait.
        let file = bytes(&origin.save_state().unwrap());
        let mut bad = file.clone();
        let watches = bad
            .schedule
            .as_mut()
            .unwrap()
            .processes
            .activations
            .iter_mut()
            .find(|a| !a.watching_blocks.is_empty())
            .unwrap();
        watches.watching_blocks.push(0);
        assert!(target.load_state(&bad).is_err());
        for invalid in [
            celox_runtime::BlockCall {
                resume: u64::MAX,
                ..Default::default()
            },
            celox_runtime::BlockCall {
                outer: usize::MAX,
                ..Default::default()
            },
            celox_runtime::BlockCall {
                depth: usize::MAX,
                ..Default::default()
            },
            celox_runtime::BlockCall {
                host_call: 1,
                ..Default::default()
            },
            celox_runtime::BlockCall {
                unit: Some((usize::MAX, 1)),
                top: 8,
                ..Default::default()
            },
        ] {
            let mut bad = file.clone();
            let watches = bad
                .schedule
                .as_mut()
                .unwrap()
                .processes
                .activations
                .iter_mut()
                .find(|a| !a.watching_blocks.is_empty())
                .unwrap();
            watches.block_calls = vec![invalid];
            assert!(target.load_state(&bad).is_err());
        }
        target.load_state(&file).unwrap();
        target.run_until(3).unwrap();
        assert_eq!(target.get(target.signal("q")), 2u8.into());
        // A disable of the inner block must leave the outer calls armed.
        origin
            .load_state(&bytes(&target.save_state().unwrap()))
            .unwrap();
        origin.run_until(5).unwrap();
        assert_eq!(origin.get(origin.signal("q")), 12u8.into());
        origin.run_until(110).unwrap();
        assert_eq!(origin.get(origin.signal("q")), 12u8.into());
    }
    check(
        build().build_interpreter().unwrap(),
        build().build_interpreter().unwrap(),
    );
    // The compiled interpreter and native backend share a task frame layout.
    check(
        build().build_native().unwrap(),
        build()
            .scheduler_mode(celox::SchedulerMode::Differential)
            .build_interpreter()
            .unwrap(),
    );
}

#[test]
fn lexical_disable_after_restore_cancels_forks_in_indirect_callees() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
    task automatic spawn_child();
        fork
            begin #90; q += 100; end
        JOIN
    endtask
    task automatic helper();
        spawn_child();
        #99;
        q += 1000;
    endtask
    task automatic work(input bit stop);
        if (!stop) helper();
        #3;
        disable work;
        q += 10000;
    endtask
    initial begin
        fork
            work(0);
            work(1);
        join
        q++;
    end
endmodule"#;
    for join in ["join", "join_any", "join_none"] {
        let source = source.replace("JOIN", join);
        let build =
            || Simulation::from_sv_sources(vec![(source.as_str(), Path::new("helper.sv"))], "Top");
        fn check<A: SimBackend, B: SimBackend>(
            mut origin: Simulation<A>,
            mut target: Simulation<B>,
            join: &str,
        ) {
            // The helper's child is live when the other invocation disables work.
            origin.run_until(1).unwrap();
            target
                .load_state(&bytes(&origin.save_state().unwrap()))
                .unwrap();
            target.run_until(4).unwrap();
            assert_eq!(target.get(target.signal("q")), 1u8.into(), "{join}");
            origin
                .load_state(&bytes(&target.save_state().unwrap()))
                .unwrap();
            origin.run_until(200).unwrap();
            assert_eq!(origin.get(origin.signal("q")), 1u8.into(), "{join}");
        }
        check(
            build().build_interpreter().unwrap(),
            build().build_interpreter().unwrap(),
            join,
        );
        // Use the compiled interpreter for the native task frame layout.
        check(
            build().build_native().unwrap(),
            build()
                .scheduler_mode(celox::SchedulerMode::Differential)
                .build_interpreter()
                .unwrap(),
            join,
        );
    }
}

#[test]
fn task_disable_after_restore_ends_only_its_own_descendants() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
    task automatic watch();
        fork
            begin
                fork
                    begin #8; q += 100; end
                join_none
                #6;
                q += 1000;
            end
            begin
                #3;
                disable watch;
                q += 10000;
            end
        join
        q += 100000;
    endtask
    initial begin
        fork
            begin #5; q++; end
        join_none
        #0;
        watch();
        q += 10;
    end
endmodule"#;
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("watch.sv"))], "Top");
    fn check<A: SimBackend, B: SimBackend>(mut from: Simulation<A>, mut to: Simulation<B>) {
        from.run_until(1).unwrap();
        let file = bytes(&from.save_state().unwrap());
        let mut bad = file.clone();
        let child = bad
            .schedule
            .as_mut()
            .unwrap()
            .processes
            .activations
            .iter_mut()
            .find(|a| a.watching_blocks.starts_with(&[0]))
            .unwrap();
        child.watching_blocks.truncate(1);
        assert!(to.load_state(&bad).is_err());
        to.load_state(&file).unwrap();
        to.run_until(4).unwrap();
        assert_eq!(to.get(to.signal("q")), 10u8.into());
        from.load_state(&bytes(&to.save_state().unwrap())).unwrap();
        from.run_until(10).unwrap();
        assert_eq!(from.get(from.signal("q")), 11u8.into());
    }
    check(
        build().build_interpreter().unwrap(),
        build().build_interpreter().unwrap(),
    );
    check(
        build().build_native().unwrap(),
        build()
            .scheduler_mode(celox::SchedulerMode::Differential)
            .build_interpreter()
            .unwrap(),
    );
}

#[test]
fn live_children_cross_backend() {
    let file = saved();
    let mut native = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
        .build_native()
        .unwrap();
    native.load_state(&file).unwrap();
    finish(&mut native);
    native.load_state(&file).unwrap();
    finish(&mut native);
    #[cfg(feature = "cranelift")]
    {
        let mut target = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
            .build_cranelift()
            .unwrap();
        target.load_state(&file).unwrap();
        finish(&mut target);
    }
    #[cfg(feature = "wasm-runtime")]
    {
        let mut target = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
            .build_wasm()
            .unwrap();
        target.load_state(&file).unwrap();
        finish(&mut target);
    }
}

#[test]
fn sparse_shuffled_file_ids_are_not_runtime_indices() {
    let mut file = saved();
    let p = &mut file.schedule.as_mut().unwrap().processes;
    let remap = |id: u64| 1000 + id * 31;
    for a in &mut p.activations {
        a.id = remap(a.id);
        a.parent = a.parent.map(remap);
        for id in &mut a.pending {
            *id = remap(*id);
        }
        if let Some((_, ids)) = &mut a.join {
            for id in ids {
                *id = remap(*id);
            }
        }
    }
    for id in p
        .wakeups
        .iter_mut()
        .map(|(id, _)| id)
        .chain(p.waiters.iter_mut().map(|w| &mut w.process))
        .chain(&mut p.ready)
        .chain(&mut p.inactive)
        .chain(&mut p.reactive)
        .chain(&mut p.re_inactive)
    {
        if let ProcessRef::Activation(value) = id {
            *value = remap(*value);
        }
    }
    p.activations.reverse();
    let mut target = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
        .build_native()
        .unwrap();
    target.load_state(&bytes(&file)).unwrap();
    finish(&mut target);
}

#[test]
fn malformed_graphs_and_controls_leave_live_target_untouched() {
    let original = saved();
    let mut bad = Vec::new();
    for mutation in 0..8 {
        let mut file = original.clone();
        let p = &mut file.schedule.as_mut().unwrap().processes;
        let child = p
            .activations
            .iter()
            .position(|a| a.parent.is_some())
            .unwrap();
        match mutation {
            0 => p.activations[child].id = p.activations[0].id,
            1 => p.activations[child].parent = Some(p.activations[child].id),
            2 => p.activations[child].kernel = "foreign".into(),
            3 => {
                p.activations[child].private.pop();
            }
            4 => {
                p.activations[child].root = true;
            }
            5 => {
                p.activations[child]
                    .private
                    .iter_mut()
                    .find(|(name, _)| name.ends_with("resume"))
                    .unwrap()
                    .1
                    .value
                    .fill(255);
            }
            6 => {
                let id = p.wakeups[0].0.clone();
                p.reactive.push(id);
            }
            7 => {
                p.activations[child]
                    .private
                    .iter_mut()
                    .find(|(name, _)| name.ends_with("status"))
                    .unwrap()
                    .1
                    .value
                    .fill(255);
            }
            _ => unreachable!(),
        }
        bad.push(file);
    }
    let mut target = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
        .build_native()
        .unwrap();
    target.load_state(&original).unwrap();
    for file in bad {
        assert!(target.load_state(&file).is_err());
        assert_eq!(target.time(), 1);
        assert_eq!(target.get(target.signal("q")), 0u8.into());
    }
    finish(&mut target);
}

#[test]
fn dormant_child_string_and_completed_parent_survive_restore_and_slot_reuse() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 initial begin
   q=0;
   for (int i=0; i<2; i++) begin
     automatic string text;
     text.itoa(i);
     text = {"child-", text};
     fork
       begin
         #3;
         if (text.getc(6) == 48) q=q+1;
         if (text.getc(6) == 49) q=q+4;
         fork begin #2; q=q+1; end join
       end
     join_none
   end
   #1;
 end
 initial begin
   string garbage;
   #2;
   for (int j=0; j<1100; j++) garbage.itoa(j);
 end
endmodule"#;
    let mut source_sim =
        Simulation::from_sv_sources(vec![(source, Path::new("strings.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    source_sim.run_until(1).unwrap();
    let file = bytes(&source_sim.save_state().unwrap());
    assert!(file.strings.iter().any(|s| s == b"child-0"));
    let mut target = Simulation::from_sv_sources(vec![(source, Path::new("strings.sv"))], "Top")
        .build_native()
        .unwrap();
    // The two children are suspended at distinct iterations of a counted
    // loop. A native resume point must identify the same child in the
    // interpreter, including its own captured string.
    target.run_until(1).unwrap();
    source_sim
        .load_state(&bytes(&target.save_state().unwrap()))
        .unwrap();
    source_sim.run_until(6).unwrap();
    assert_eq!(source_sim.get(source_sim.signal("q")), 7u8.into());
    for _ in 0..3 {
        target.load_state(&file).unwrap();
        target.run_until(6).unwrap();
        assert_eq!(target.get(target.signal("q")), 7u8.into());
    }
}

#[test]
fn shared_local_event_wait_and_cancellation_resume() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 initial begin
   automatic int trigger_value=0;
   q=0;
   fork
     begin @(trigger_value); q=q+1; end
     begin #3; trigger_value=1; end
     begin #20; q=99; end
   join_any
   #1;
   disable fork;
   wait fork;
   q=q+2;
 end
endmodule"#;
    let mut source_sim = Simulation::from_sv_sources(vec![(source, Path::new("wait.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    source_sim.run_until(1).unwrap();
    let file = bytes(&source_sim.save_state().unwrap());
    let mut target = Simulation::from_sv_sources(vec![(source, Path::new("wait.sv"))], "Top")
        .build_native()
        .unwrap();
    target.load_state(&file).unwrap();
    target.run_until(30).unwrap();
    assert_eq!(target.get(target.signal("q")), 3u8.into());
}

#[test]
fn nested_record_strings_in_pending_assignments_use_portable_ids() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
    typedef struct { int n; string text; logic [4:0] code; } item_t;
    typedef struct { byte tag; item_t items[5:4]; byte tail; } packet_t;
    packet_t p;
    int i = 4;
    initial begin
        p.items[i].text <= #3 $sformatf("%0d", 40 + i);
        p.items[5].text <= #3 $sformatf("%0d", 1000 + i);
        p.items[i].code <= #3 5'b1x0z1;
        #4;
        q = p.items[i].text.atoi() + p.items[5].text.atoi()
            + (p.items[i].code === 5'b1x0z1);
    end
endmodule"#;
    let build = || {
        Simulation::from_sv_sources(vec![(source, Path::new("pending.sv"))], "Top").four_state(true)
    };
    let mut sim = build().build_native().unwrap();
    sim.run_until(1).unwrap();
    let file = bytes(&sim.save_state().unwrap());
    let pending = &file.schedule.as_ref().unwrap().processes.delayed_nba;
    let refs = pending
        .iter()
        .filter(|(_, _, update)| update.string_ids)
        .count();
    assert_eq!(refs, 2);
    let mut target = build().build_native().unwrap();
    let mut bad = file.clone();
    let update = bad
        .schedule
        .as_mut()
        .unwrap()
        .processes
        .delayed_nba
        .iter_mut()
        .find(|(_, _, update)| update.string_ids)
        .unwrap();
    update.2.value.fill(0xff);
    target.load_state(&bad).unwrap_err();
    target.load_state(&file).unwrap();
    target.run_until(4).unwrap();
    assert_eq!(target.get(target.signal("q")), 1049u32.into());
}

#[test]
fn nested_record_strings_in_forked_and_suspended_tasks_round_trip() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
    typedef struct { string value; bit [2:0] code; } item_t;
    typedef struct { byte tag; item_t items[5:4]; byte tail; } packet_t;
    task automatic copy(input int index);
        packet_t p;
        p.items[index].value = $sformatf("%0d", 40 + index);
        p.items[index].code = 3;
        fork
            begin #2; q = p.items[index].value.atoi(); end
        join
        #1; q += p.items[index].code;
    endtask
    initial copy(5);
endmodule"#;
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("shared.sv"))], "Top");
    let mut sim = build().build_native().unwrap();
    sim.run_until(1).unwrap();
    let file = bytes(&sim.save_state().unwrap());
    let mut target = build().build_native().unwrap();
    target.load_state(&file).unwrap();
    target.run_until(3).unwrap();
    assert_eq!(target.get(target.signal("q")), 48u32.into());
}

#[test]
fn pending_string_character_updates_resume_in_queue_order() {
    let source = r#"`timescale 1ns/1ns
module Top(output bit same);
 string words[2] = '{"abc", "def"};
 initial begin
   words[0][2] <= #2 "Z";
   #3; same = words[0] == "abZ" && words[1] == "XvY";
 end
endmodule"#;
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("chars.sv"))], "Top");
    let mut source_sim = build().build_interpreter().unwrap();
    source_sim.run_until(1).unwrap();
    let mut file = source_sim.save_state().unwrap();
    file.strings.push(b"uvw".to_vec());
    let id = file.strings.len() as u32;
    let queue = &mut file.schedule.as_mut().unwrap().processes.nba_queue;
    queue.push(celox_runtime::NbaRecord {
        target: "words".into(),
        lsb: 32,
        width: 32,
        value: id.to_le_bytes().to_vec(),
        mask: vec![0],
        string_ids: true,
        string_index: None,
        drive: false,
    });
    for (index, byte) in [(0, b'X'), (2, b'Y')] {
        queue.push(celox_runtime::NbaRecord {
            target: "words".into(),
            string_ids: false,
            lsb: 32,
            width: 32,
            value: vec![byte],
            mask: vec![0],
            string_index: Some(index),
            drive: false,
        });
    }
    let mut restored = build().build_native().unwrap();
    let file = bytes(&file);
    restored.load_state(&file).unwrap();
    let captured = bytes(&restored.save_state().unwrap());
    assert_eq!(
        captured.schedule.as_ref().unwrap().processes.nba_queue,
        file.schedule.as_ref().unwrap().processes.nba_queue
    );
    source_sim.load_state(&captured).unwrap();
    source_sim.run_until(3).unwrap();
    assert_eq!(source_sim.get(source_sim.signal("same")), 1u8.into());
    let snapshot = restored.checkpoint().unwrap().to_bytes().unwrap();
    let mut rebound = build().build_native().unwrap();
    // SAFETY: snapshot is the complete, unmodified checkpoint of this design and build.
    let checkpoint = unsafe { rebound.checkpoint_from_bytes(&snapshot) }.unwrap();
    rebound.restore(&checkpoint).unwrap();
    for mut sim in [restored, rebound] {
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("same")), 1u8.into());
    }
}

#[test]
fn heap_queue_payloads_are_rejected_before_mutation() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 string text;
 initial begin text="saved"; fork begin #5; q=1; end join end
endmodule"#;
    let mut sim = Simulation::from_sv_sources(vec![(source, Path::new("heap.sv"))], "Top")
        .build_native()
        .unwrap();
    sim.run_until(1).unwrap();
    let original = bytes(&sim.save_state().unwrap());
    let path = original
        .objects
        .iter()
        .find(|o| o.path == "text")
        .unwrap()
        .path
        .clone();
    for region in 0..4 {
        let mut file = original.clone();
        let p = &mut file.schedule.as_mut().unwrap().processes;
        let update = celox_runtime::NbaRecord {
            target: path.clone(),
            string_ids: false,
            lsb: 0,
            width: 32,
            value: vec![1],
            mask: vec![0],
            string_index: None,
            drive: false,
        };
        match region {
            0 => p.nba_queue.push(update),
            1 => p.re_nba_queue.push(update),
            2 => p.host_writes.push((path.clone(), vec![1], vec![0])),
            _ => p.nba_queue.push(celox_runtime::NbaRecord {
                width: 1,
                value: vec![0],
                ..update
            }),
        }
        assert!(
            sim.load_state(&file)
                .unwrap_err()
                .to_string()
                .contains("heap-bearing queued writes")
        );
        assert_eq!(sim.time(), 1);
    }
    sim.run_until(6).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
}

#[test]
fn nonempty_string_wait_baseline_is_explicitly_unsupported() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 string text;
 initial begin
   text="waiting";
   fork begin @(text); q=1; end begin #5; text="changed"; end join
 end
endmodule"#;
    let mut sim = Simulation::from_sv_sources(vec![(source, Path::new("heap_wait.sv"))], "Top")
        .build_native()
        .unwrap();
    sim.run_until(1).unwrap();
    assert!(
        sim.save_state()
            .unwrap_err()
            .to_string()
            .contains("heap-bearing wait baselines")
    );
    sim.run_until(6).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
}

#[test]
fn child_only_class_objects_remain_unsupported() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 class C; int value; endclass
 initial begin
   for (int i=0; i<2; i++) begin
     automatic C object;
     if (i==0) object=new;
     fork begin #3; if (object != null) q=q+1; end join_none
   end
   #1;
 end
endmodule"#;
    let mut sim = Simulation::from_sv_sources(vec![(source, Path::new("object.sv"))], "Top")
        .build_native()
        .unwrap();
    sim.run_until(1).unwrap();
    assert!(matches!(
        sim.save_state(),
        Err(celox::StateError::Objects(_))
    ));
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
}

#[test]
fn wide_four_state_locals_and_child_random_streams_cross_to_interpreter() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q, output int r, output int bounded);
 initial begin
   automatic logic [69:0] value=70'bx;
   fork
     begin #3; q=(value === 70'bx); end
     begin #4; r=$urandom; bounded=$urandom_range(42, 10); end
   join
 end
endmodule"#;
    let mut origin = Simulation::from_sv_sources(vec![(source, Path::new("wide.sv"))], "Top")
        .four_state(true)
        .build_native()
        .unwrap();
    origin.run_until(1).unwrap();
    let file = bytes(&origin.save_state().unwrap());
    origin.run_until(5).unwrap();
    let mut target = Simulation::from_sv_sources(vec![(source, Path::new("wide.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    target.load_state(&file).unwrap();
    target.run_until(5).unwrap();
    assert_eq!(target.get(target.signal("q")), 1u8.into());
    assert_eq!(
        target.get(target.signal("bounded")),
        origin.get(origin.signal("bounded"))
    );
    assert_eq!(
        target.get(target.signal("r")),
        origin.get(origin.signal("r"))
    );
}

#[test]
fn unknown_control_bits_are_rejected_even_by_two_state_destination() {
    let mut origin = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
        .four_state(true)
        .build_native()
        .unwrap();
    origin.run_until(1).unwrap();
    let original = origin.save_state().unwrap();
    let mut target = Simulation::from_sv_sources(vec![(SOURCE, Path::new("fork.sv"))], "Top")
        .four_state(false)
        .build_interpreter()
        .unwrap();
    target.run_until(1).unwrap();
    for suffix in ["resume", "status"] {
        let mut file = original.clone();
        let frame = file
            .schedule
            .as_mut()
            .unwrap()
            .processes
            .activations
            .iter_mut()
            .find(|a| a.parent.is_some())
            .unwrap();
        let value = &mut frame
            .private
            .iter_mut()
            .find(|(name, _)| name.ends_with(suffix))
            .unwrap()
            .1;
        value.mask[0] = 1;
        assert!(target.load_state(&file).is_err());
        assert_eq!(target.time(), 1);
    }
    finish(&mut target);
}

#[test]
fn malformed_shared_cells_cannot_alias_distinct_lexical_variables() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 initial begin
   automatic int a=1;
   automatic int b=2;
   fork begin #3; q=a+b; end join
 end
endmodule"#;
    let mut sim = Simulation::from_sv_sources(vec![(source, Path::new("cells.sv"))], "Top")
        .build_native()
        .unwrap();
    sim.run_until(1).unwrap();
    let original = sim.save_state().unwrap();
    for corrupt in 0..3 {
        let mut file = original.clone();
        let record = &mut file.schedule.as_mut().unwrap().processes;
        let frame = record
            .activations
            .iter_mut()
            .find(|a| a.parent.is_some())
            .unwrap();
        let bindings: Vec<_> = frame
            .locals
            .iter()
            .enumerate()
            .filter_map(|(i, (_, cell))| cell.map(|c| (i, c)))
            .collect();
        assert_eq!(bindings.len(), 2);
        match corrupt {
            0 => frame.locals[bindings[1].0].1 = Some(bindings[0].1),
            1 => frame.locals[bindings[1].0].1 = Some(u64::MAX),
            _ => record.cells[bindings[0].1 as usize].width += 1,
        }
        assert!(sim.load_state(&file).is_err());
        assert_eq!(sim.time(), 1);
    }
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 3u8.into());
}

#[test]
fn exited_program_children_round_trip_while_another_program_runs() {
    fn replay<B: SimBackend>(mut sim: Simulation<B>) {
        sim.run_until(2).unwrap();
        assert!(!sim.is_finished());
        let file = bytes(&sim.save_state().unwrap());
        assert_eq!(
            file.schedule
                .as_ref()
                .unwrap()
                .processes
                .nba_observers
                .len(),
            1
        );
        sim.run_until(12).unwrap();
        assert_eq!(
            sim.get(sim.signal("done")),
            1u8.into(),
            "uninterrupted baseline"
        );
        // Pending join_none children and children already delayed both leave
        // dead graph nodes behind; none may keep execution storage in the file.
        sim.load_state(&file).unwrap();
        assert!(
            file.schedule
                .as_ref()
                .unwrap()
                .processes
                .activations
                .iter()
                .any(|a| !a.live && a.parent.is_some())
        );
        for activation in &file.schedule.as_ref().unwrap().processes.activations {
            if !activation.live {
                assert!(activation.private.is_empty() && activation.locals.is_empty());
            }
        }
        for _ in 0..2 {
            sim.run_until(12).unwrap();
            assert_eq!(sim.get(sim.signal("q")), 0u8.into());
            assert_eq!(sim.get(sim.signal("done")), 1u8.into());
            assert!(sim.is_finished());
            sim.load_state(&file).unwrap();
        }
    }
    for delay in ["", "#1;"] {
        let source = format!(
            r#"`timescale 1ns/1ns
module Top(output int q, output int done);
 Tb t(q);
 Other other(done);
endmodule
program Tb(output int q);
 bit clk;
 initial begin
  automatic int value=7;
  q=0;
  q <= @(posedge clk) 7;
  fork begin #5; q=value; end join_none
  {delay}
  $exit;
 end
endprogram
program Other(output int done);
 // Leave a time step for output propagation before implicit program finish.
 bit clk;
 initial begin done=0; done <= @(posedge clk) 1; #10; clk=1; #1; end
endprogram"#
        );
        let build =
            || Simulation::from_sv_sources(vec![(&source, Path::new("program_exit.sv"))], "Top");
        replay(build().build_interpreter().unwrap());
        replay(build().build_native().unwrap());
        #[cfg(feature = "cranelift")]
        replay(build().build_cranelift().unwrap());
        #[cfg(feature = "wasm-runtime")]
        replay(build().build_wasm().unwrap());
    }
}

#[test]
fn dormant_child_containers_are_rejected_without_changing_execution() {
    fn check<B: SimBackend>(mut sim: Simulation<B>) {
        sim.run_until(1).unwrap();
        assert!(matches!(
            sim.save_state(),
            Err(celox::StateError::Objects(_))
        ));
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("q")), 1u8.into());
    }
    for (dimension, initialize, size) in [
        ("[]", "values=new[1];", "size"),
        ("[$]", "values.push_back(7);", "size"),
        ("[int]", "values[3]=7;", "num"),
    ] {
        let source = format!(
            r#"`timescale 1ns/1ns
module Top(output int q);
 initial begin
  q=0;
  for (int i=0; i<2; i++) begin
   automatic int values{dimension};
   if (i==0) begin {initialize} end
   fork begin #3; q=q+values.{size}(); end join_none
  end
  #1;
 end
endmodule"#
        );
        let build =
            || Simulation::from_sv_sources(vec![(&source, Path::new("containers.sv"))], "Top");
        check(build().build_interpreter().unwrap());
        check(build().build_native().unwrap());
        #[cfg(feature = "cranelift")]
        check(build().build_cranelift().unwrap());
        #[cfg(feature = "wasm-runtime")]
        check(build().build_wasm().unwrap());
    }
}

#[test]
fn compound_event_baselines_restore_and_probe_entries_cannot_resume() {
    const SOURCE: &str = r#"`timescale 1ns/1ns
        module Top(output int q);
            initial begin
                automatic int value=0;
                q=0;
                fork
                    begin @(value>2); q=q+1; end
                    begin #2; value=1; #1; value=3; end
                join
                q=q+2;
            end
        endmodule
    "#;
    let mut source =
        Simulation::from_sv_sources(vec![(SOURCE, Path::new("compound_state.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    source.run_until(1).unwrap();
    let probe = source
        .program()
        .runtime_schema
        .process_frames
        .iter()
        .flatten()
        .flat_map(|frame| &frame.event_probes)
        .next()
        .unwrap()
        .resume;
    let file = bytes(&source.save_state().unwrap());
    let mut target =
        Simulation::from_sv_sources(vec![(SOURCE, Path::new("compound_state.sv"))], "Top")
            .build_native()
            .unwrap();
    target.load_state(&file).unwrap();
    for mutation in 0..3 {
        let mut invalid = file.clone();
        let processes = &mut invalid.schedule.as_mut().unwrap().processes;
        let ProcessRef::Activation(waiter) = processes.waiters[0].process else {
            panic!("dynamic waiter");
        };
        let activation = processes
            .activations
            .iter_mut()
            .find(|activation| activation.id == waiter)
            .unwrap();
        let mut set = |suffix: &str, number: u64| {
            let (_, value) = activation
                .private
                .iter_mut()
                .find(|(name, _)| name.ends_with(suffix))
                .unwrap();
            let width = value.width.div_ceil(8) as usize;
            value.value = number.to_le_bytes()[..width].to_vec();
            value.mask.fill(0);
        };
        match mutation {
            0 => set("resume", u64::from(probe)),
            1 => set(
                "status",
                u64::from(celox_design::ProcessStatus::EventProbe.code()),
            ),
            2 => {
                set(
                    "status",
                    u64::from(celox_design::ProcessStatus::Fork.code()),
                );
                set("delay", u64::from(probe) | (1 << 16) | (2 << 32));
            }
            _ => unreachable!(),
        }
        let error = target.load_state(&bytes(&invalid)).unwrap_err().to_string();
        assert!(
            error.contains("invalid continuation or status")
                || error.contains("invalid control payload"),
            "{error}"
        );
        assert_eq!(target.time(), 1);
        assert_eq!(target.get(target.signal("q")), 0u8.into());
    }
    target.run_until(2).unwrap();
    assert_eq!(target.get(target.signal("q")), 0u8.into());
    target.run_until(4).unwrap();
    assert_eq!(target.get(target.signal("q")), 3u8.into());
}

/// A synchronous drive issued before its clocking event waits for the event
/// in an activation of no parent (IEEE 1800-2023 14.16), which a state file
/// saved in between carries across.
#[test]
fn pending_synchronous_drives_survive_restore() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
 logic clk = 0;
 always #5 clk = ~clk;
 int r = 0;
 clocking cb @(posedge clk); output r; endclocking
 initial begin #3; cb.r <= 1; end
 assign q = r;
endmodule"#;
    let mut origin = Simulation::from_sv_sources(vec![(source, Path::new("drive.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    origin.run_until(4).unwrap();
    assert_eq!(origin.get(origin.signal("q")), 0u8.into());
    let file = bytes(&origin.save_state().unwrap());
    let mut native = Simulation::from_sv_sources(vec![(source, Path::new("drive.sv"))], "Top")
        .build_native()
        .unwrap();
    native.load_state(&file).unwrap();
    native.run_until(6).unwrap();
    assert_eq!(native.get(native.signal("q")), 1u8.into());
    let mut interpreter = Simulation::from_sv_sources(vec![(source, Path::new("drive.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    interpreter.load_state(&file).unwrap();
    interpreter.run_until(6).unwrap();
    assert_eq!(interpreter.get(interpreter.signal("q")), 1u8.into());
}

/// A delayed continuous assignment with a pending update waits for its
/// value or the time it is due at once: its process has a waiter entry and
/// a wakeup. A state file saved then loads, beside a fork's activations.
#[test]
fn pending_delayed_assignment_round_trips_beside_a_fork() {
    const DELAYED: &str = r#"`timescale 1ns/1ns
module Top(output int q, output wire [7:0] y);
  logic [7:0] a = 0;
  assign #5 y = a;
  initial begin
    q=0;
    #1 a=7;
    fork
      begin #2; q=q+1; end
      begin #4; q=q+2; end
    join
    q=q+4;
  end
endmodule"#;
    fn check<B: SimBackend>(sim: &mut Simulation<B>) {
        sim.run_until(5).unwrap();
        assert_eq!(sim.get(sim.signal("q")), 7u8.into());
        assert_eq!(sim.get(sim.signal("y")), 0u8.into());
        sim.run_until(6).unwrap();
        assert_eq!(sim.get(sim.signal("y")), 7u8.into());
    }
    let build = || Simulation::from_sv_sources(vec![(DELAYED, Path::new("delayed.sv"))], "Top");
    let mut interpreter = build().build_interpreter().unwrap();
    interpreter.run_until(2).unwrap();
    let from_interpreter = bytes(&interpreter.save_state().unwrap());
    let mut native = build().build_native().unwrap();
    native.run_until(2).unwrap();
    let from_native = bytes(&native.save_state().unwrap());
    for file in [&from_interpreter, &from_native] {
        let mut target = build().build_native().unwrap();
        target.load_state(file).unwrap();
        check(&mut target);
        let mut target = build().build_interpreter().unwrap();
        target.load_state(file).unwrap();
        check(&mut target);
    }
}

#[test]
fn armed_nonblocking_updates_restore_in_issue_order() {
    let source = r#"`timescale 1ns/1ns
    module Top(output int q);
      bit a, b;
      initial begin
        q <= @(posedge a) 1;
        q <= @(posedge b) 2;
        #1 a=1;
        #1 q <= @(posedge b) 3;
        #3 b=1;
      end
    endmodule"#;
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("event_nba.sv"))], "Top");
    let mut original = build().build_interpreter().unwrap();
    original.run_until(3).unwrap();
    let saved = bytes(&original.save_state().unwrap());
    assert_eq!(
        saved
            .schedule
            .as_ref()
            .unwrap()
            .processes
            .nba_observers
            .len(),
        2
    );
    assert_eq!(original.get(original.signal("q")), 1u8.into());
    let mut resumed = build().build_native().unwrap();
    resumed.load_state(&saved).unwrap();
    original.run_until(6).unwrap();
    assert_eq!(original.get(original.signal("q")), 3u8.into());
    resumed.run_until(6).unwrap();
    assert_eq!(resumed.get(resumed.signal("q")), 3u8.into());
}

#[test]
fn mixed_waits_restore_captured_named_event_handles() {
    let source = r#"`timescale 1ns/1ns
    module Top(output int q);
      event a,b,source;
      bit clk;
      initial begin source=a; q <= @(source or posedge clk) 5; source=b;
          #3 ->b; #1 ->a; end
    endmodule"#;
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("mixed.sv"))], "Top");
    let mut original = build().build_interpreter().unwrap();
    original.run_until(1).unwrap();
    let saved = bytes(&original.save_state().unwrap());
    let mut resumed = build().build_native().unwrap();
    resumed.load_state(&saved).unwrap();
    resumed.run_until(3).unwrap();
    assert_eq!(resumed.get(resumed.signal("q")), 0u8.into());
    resumed.run_until(4).unwrap();
    assert_eq!(resumed.get(resumed.signal("q")), 5u8.into());
}

#[test]
fn delayed_string_nba_restores_contents_across_heaps() {
    let source = r#"`timescale 1ns/1ns
module Top(input string text, output string q);
    initial begin #1; q <= #4 text; end
    initial begin
        string garbage;
        #3; for (int i=0; i<1100; i++) garbage.itoa(i);
    end
endmodule"#;
    let build = || Simulation::from_sv_sources(vec![(source, Path::new("string_nba.sv"))], "Top");
    let mut original = build().build_interpreter().unwrap();
    let text = original.signal("text");
    original
        .modify(|io| io.set_string(text, b"captured"))
        .unwrap();
    original.run_until(2).unwrap();
    original
        .modify(|io| io.set_string(text, b"changed"))
        .unwrap();
    let file = bytes(&original.save_state().unwrap());
    let mut resumed = build().build_native().unwrap();
    let text = resumed.signal("text");
    resumed
        .modify(|io| io.set_string(text, b"wrong-handle"))
        .unwrap();
    assert!(file.strings.iter().any(|s| s == b"captured"));
    // Invalid IDs and legacy raw handles are rejected before destination state changes.
    for old in [false, true] {
        let mut invalid = file.clone();
        let update = &mut invalid.schedule.as_mut().unwrap().processes.delayed_nba[0].2;
        if old {
            update.string_ids = false;
        } else {
            update.value = u32::MAX.to_le_bytes().to_vec();
        }
        assert!(resumed.load_state(&bytes(&invalid)).is_err());
        assert_eq!(resumed.time(), 0);
        resumed
            .modify(|io| assert_eq!(io.get_string(text), b"wrong-handle"))
            .unwrap();
    }
    resumed.load_state(&file).unwrap();
    resumed.run_until(5).unwrap();
    let q = resumed.signal("q");
    resumed
        .modify(|io| assert_eq!(io.get_string(q), b"captured"))
        .unwrap();
    for reactive in [false, true] {
        let mut due = file.clone();
        let processes = &mut due.schedule.as_mut().unwrap().processes;
        let (_, _, update) = processes.delayed_nba.pop().unwrap();
        if reactive {
            processes.re_nba_queue.push(update);
        } else {
            processes.nba_queue.push(update);
        }
        resumed.load_state(&bytes(&due)).unwrap();
        resumed.run_until(5).unwrap();
        resumed
            .modify(|io| assert_eq!(io.get_string(q), b"captured"))
            .unwrap();
    }
}
