//! The CLI system owns composition; core checkpoint bytes know nothing of effects.
use celox::{SimBackend, Simulation};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The stable and working homes are different before and after the
/// standalone scheduler switch. Other backends and existing files use
/// the original fixed-layout path.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Layout {
    Direct,
    Native,
}

pub(super) type LayoutQuery<B> = fn(&Simulation<B>) -> Layout;

#[cfg(hotspot_jit)]
pub(super) fn identify(simulation: &Simulation<celox::TieredBackend>) -> Layout {
    if simulation.native_run_timing().is_some() {
        Layout::Native
    } else {
        Layout::Direct
    }
}

#[cfg(hotspot_jit)]
pub(super) fn prepare(
    simulation: &mut Simulation<celox::TieredBackend>,
    state: &CliCheckpoint,
) -> Result<(), String> {
    if state.layout == Some(Layout::Native) {
        simulation
            .prepare_native_restore()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub(super) struct CliCheckpoint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) layout: Option<Layout>,
    format: String,
    checksum: String,
    time: u64,
    progress: crate::SavedStateSaves,
    core: Vec<u8>,
    waveform: celox::SourceWaveformState,
    file_effects: celox_runtime::file_io::FileIoSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    coverage_db: Option<celox::CoverageDbState>,
}

pub(super) fn capture<B: SimBackend>(
    simulation: &Simulation<B>,
    saves: &crate::StateSaves<B>,
) -> Result<Vec<u8>, String> {
    let coverage_db = simulation.coverage_db_state();
    let mut state = CliCheckpoint {
        layout: saves.identify.map(|query| query(simulation)),
        format: "celox-cli-checkpoint/v4".into(),
        checksum: String::new(),
        time: simulation.time(),
        progress: saves.progress(),
        core: simulation
            .checkpoint()
            .map_err(|error| error.to_string())?
            .to_bytes()
            .map_err(|error| error.to_string())?,
        waveform: simulation.source_waveform_state(),
        file_effects: simulation
            .file_io()
            .try_snapshot()
            .map_err(|error| error.to_string())?,
        coverage_db: (coverage_db.path().is_some() || coverage_db.is_saved())
            .then_some(coverage_db),
    };
    let bytes = serde_json::to_vec(&state).map_err(|error| error.to_string())?;
    state.checksum = blake3::hash(&bytes).to_hex().to_string();
    serde_json::to_vec(&state).map_err(|error| error.to_string())
}

#[cfg(test)]
fn restore<B: SimBackend>(
    simulation: &mut Simulation<B>,
    path: &Path,
) -> Result<crate::SavedStateSaves, String> {
    install(simulation, read(path)?)
}

pub(super) fn read(path: &Path) -> Result<CliCheckpoint, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let mut state: CliCheckpoint =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let expected = std::mem::take(&mut state.checksum);
    let encoded = serde_json::to_vec(&state).map_err(|error| error.to_string())?;
    if blake3::hash(&encoded).to_hex().as_str() != expected {
        return Err("CLI checkpoint checksum mismatch".into());
    }
    if state.format != "celox-cli-checkpoint/v4" {
        return Err("incompatible CLI checkpoint".into());
    }
    Ok(state)
}

pub(super) fn install<B: SimBackend>(
    simulation: &mut Simulation<B>,
    state: CliCheckpoint,
) -> Result<crate::SavedStateSaves, String> {
    // Safety: --restore-checkpoint, like --native-image, explicitly loads a
    // trusted artifact produced by this application. Never use it on untrusted data.
    let core = unsafe { simulation.checkpoint_from_bytes(&state.core) }
        .map_err(|error| error.to_string())?;
    let effects = simulation
        .file_io()
        .prepare_restore(&state.file_effects)
        .map_err(|error| error.to_string())?;
    // Install effects before settling the restored core can issue another effect.
    simulation.replace_file_io(effects);
    simulation.restore_coverage_db_state(state.coverage_db.unwrap_or_default());
    simulation
        .restore(&core)
        .map_err(|error| error.to_string())?;
    let output = if state.waveform.is_active() {
        let requested =
            std::path::absolute(state.waveform.path()).map_err(|error| error.to_string())?;
        let prefix = format!(
            "{}.resume-",
            requested.file_name().unwrap_or_default().to_string_lossy()
        );
        // Keep the source extension so the restored segment records in the
        // same format (`restore_source_waveform` selects by extension).
        let suffix = format!(
            ".{}",
            celox::WaveformFormat::from_path(&requested).extension()
        );
        let segment = tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(&suffix)
            .tempfile_in(requested.parent().unwrap_or(Path::new(".")))
            .map_err(|error| error.to_string())?;
        let (file, path) = segment.keep().map_err(|error| error.to_string())?;
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr().lock(),
            "Restored waveform segment: {}",
            path.display()
        );
        Some((path, file))
    } else {
        None
    };
    // SAFETY: same trusted system artifact as the core decoded above, restored
    // only after core layout compatibility has been checked.
    unsafe { simulation.restore_source_waveform(state.waveform, output) }
        .map_err(|error| error.to_string())?;
    Ok(state.progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(hotspot_jit)]
    #[test]
    fn pending_cycle_saves_follow_the_clock_into_native_execution() {
        let source = r#"module Top(output int count, output bit clk);
            timeunit 1ns; timeprecision 1ns;
            always #1 clk = !clk;
            always @(posedge clk) count <= count + 1;
            initial begin #14; $finish; end
        endmodule"#;
        let dir = tempfile::tempdir().unwrap();
        let mut sim = Simulation::from_sv_sources(vec![(source, Path::new("clock.sv"))], "Top")
            .file_system(|| Box::<crate::checkpoint_fs::CheckpointFs>::default())
            .direct_jit(true)
            .build_tiered_run()
            .unwrap();
        let args = crate::SaveStateArgs {
            save_state_on: Some("clk".into()),
            save_state_at: vec![2, 6],
            save_state_at_time: vec![4, 12],
            save_state_dir: Some(dir.path().into()),
            ..Default::default()
        };
        let mut saves = crate::StateSaves::new(&sim, "Top", &args, None).unwrap();
        saves.identify = Some(identify);
        sim.prepare_native_run().unwrap();
        crate::simulate_sv_with_budget(
            &mut sim,
            32,
            saves,
            &mut Vec::new(),
            false,
            crate::runner::Backend::Tiered,
            |sim, slots| {
                if sim.time() < 5 {
                    return Ok(1);
                }
                sim.native_run_budget(slots)
            },
        )
        .unwrap();
        // The completed slots include time zero.
        assert_eq!(sim.native_run_timing().unwrap().0, 6);
        for (file, time, count) in [
            ("clk-2.state", 3, 2u32),
            ("time-4.state", 4, 2),
            ("clk-6.state", 11, 6),
            ("time-12.state", 12, 6),
        ] {
            let file = dir.path().join(file);
            let saved = celox::StateFile::read_from(std::fs::File::open(&file).unwrap()).unwrap();
            assert_eq!(saved.schedule.unwrap().time, time, "{file:?}");
            let counter = saved
                .objects
                .iter()
                .find(|o| o.path == "count" || o.path == "Top.count")
                .unwrap();
            assert_eq!(counter.value, count.to_le_bytes(), "{file:?}");
        }
        assert_eq!(sim.get(sim.signal("count")), 7u8.into());
    }

    #[cfg(hotspot_jit)]
    #[test]
    fn checkpoint_restores_the_active_layout_and_continues_once() {
        let source = r#"module Top(output int value);
            timeunit 1ns; timeprecision 1ns;
            initial begin
                value = 5;
                #2; value += 11;
                #6; value *= 3;
            end
            always #3 value++;
        endmodule"#;
        let build = |trace: Option<&Path>| {
            let builder =
                Simulation::from_sv_sources(vec![(source, Path::new("tiered.sv"))], "Top")
                    .defer_initialization(trace.is_some())
                    .file_system(|| Box::<crate::checkpoint_fs::CheckpointFs>::default())
                    .direct_jit(true);
            match trace {
                Some(path) if path.extension().is_some_and(|ext| ext == "fst") => builder.fst(path),
                Some(path) => builder.vcd(path),
                None => builder,
            }
            .build_tiered_run()
            .unwrap()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tiered.checkpoint");
        for (layout, format) in [
            (Layout::Direct, "vcd"),
            (Layout::Native, "vcd"),
            (Layout::Native, "fst"),
        ] {
            let mut original = build(None);
            original.run_until(4).unwrap();
            if layout == Layout::Native {
                original.prepare_native_run().unwrap();
                original.native_run_budget(2).unwrap();
            }
            assert!(identify(&original) == layout);
            let saves = crate::StateSaves {
                identify: Some(identify),
                ..Default::default()
            };
            let saved = capture(&original, &saves).unwrap();
            std::fs::write(&path, &saved).unwrap();
            let state = read(&path).unwrap();
            assert!(state.layout == Some(layout));
            let trace = dir.path().join(format!("resumed.{format}"));
            let mut restored = build(Some(&trace));
            prepare(&mut restored, &state).unwrap();
            install(&mut restored, state).unwrap();
            assert!(identify(&restored) == layout);
            assert_eq!(restored.time(), original.time());
            assert_eq!(restored.next_event_time(), original.next_event_time());
            if layout == Layout::Direct {
                restored.prepare_native_run().unwrap();
                restored.native_run_budget(2).unwrap();
            }
            assert!(identify(&restored) == Layout::Native);
            for time in [5, 6, 8, 10, 16] {
                original.run_until(time).unwrap();
                restored.run_until(time).unwrap();
                assert_eq!(
                    restored.get(restored.signal("value")),
                    original.get(original.signal("value"))
                );
            }
            // A host writer is configured before restoring a checkpoint.
            // Both the header and post-restore samples must survive.
            restored.finish_outputs().unwrap();
            drop(restored);
            let wave = wellen::simple::read(&trace).unwrap();
            for tick in [6, 8, 9, 12, 15] {
                assert!(
                    wave.time_table().contains(&tick),
                    "{format} {:?}",
                    wave.time_table()
                );
            }
            let mut altered: CliCheckpoint = serde_json::from_slice(&saved).unwrap();
            altered.layout = None;
            std::fs::write(&path, serde_json::to_vec(&altered).unwrap()).unwrap();
            assert!(matches!(read(&path), Err(error) if error.contains("checksum")));
        }
    }

    #[test]
    fn system_checkpoint_restores_file_effects_with_a_fresh_core() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input");
        std::fs::write(&input, b"ABCD").unwrap();
        let source = format!(
            r#"
module Top(output int value);
 timeunit 1ns; timeprecision 1ns;
 int fd = $fopen("{}", "r");
 always #1 value = $fgetc(fd);
endmodule
"#,
            input.display()
        );
        let build = |defer| {
            Simulation::from_sv_sources(vec![(&source, Path::new("io.sv"))], "Top")
                .defer_initialization(defer)
                .file_system(|| Box::<crate::checkpoint_fs::CheckpointFs>::default())
                .build_interpreter()
                .unwrap()
        };
        let mut original = build(false);
        original.run_until(1).unwrap();
        assert_eq!(original.get(original.signal("value")), 65u32.into());
        let saved = capture(&original, &crate::StateSaves::default()).unwrap();
        original.run_until(2).unwrap();
        std::fs::write(&input, b"WXYZ").unwrap();
        let path = dir.path().join("saved.checkpoint");
        std::fs::write(&path, saved).unwrap();
        let mut resumed = build(true);
        restore(&mut resumed, &path).unwrap();
        assert_eq!(resumed.time(), 1);
        resumed.run_until(2).unwrap();
        assert_eq!(resumed.get(resumed.signal("value")), 66u32.into());
        assert_eq!(std::fs::read(&input).unwrap(), b"WXYZ");
    }
    #[test]
    fn restored_cli_retains_a_previously_reported_failure() {
        let source = r#"module Top; timeunit 1ns; timeprecision 1ns;
            initial begin $error("before checkpoint"); #2; $finish; end
        endmodule"#;
        let build = |defer| {
            Simulation::from_sv_sources(vec![(source, Path::new("failure.sv"))], "Top")
                .defer_initialization(defer)
                .file_system(|| Box::<crate::checkpoint_fs::CheckpointFs>::default())
                .build_interpreter()
                .unwrap()
        };
        let mut original = build(false);
        original.run_until(1).unwrap();
        let mut failed = false;
        crate::drain_sv_output(&mut original, &mut Vec::new(), &mut failed).unwrap();
        assert!(failed);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("failed.checkpoint");
        std::fs::write(
            &path,
            capture(
                &original,
                &crate::StateSaves {
                    failed,
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .unwrap();
        let mut resumed = build(true);
        let progress = restore(&mut resumed, &path).unwrap();
        let mut saves = crate::StateSaves::default();
        saves.restore_progress(&resumed, "Top", progress).unwrap();
        let error = crate::simulate_sv(
            &mut resumed,
            10,
            saves,
            &mut Vec::new(),
            false,
            crate::runner::Backend::Interpreter,
        )
        .unwrap_err();
        assert!(error.contains("assertion failure or $error"), "{error}");
    }
}

#[cfg(test)]
#[test]
fn waveform_controls_survive_system_restore() {
    for pause in ["$dumpoff;", "$dumplimit(1);"] {
        let dir = tempfile::tempdir().unwrap();
        let original_path = dir.path().join("original.vcd");
        let source = format!(
            r#"
module Top(output int value, output int excluded);
 timeunit 1ns; timeprecision 1ns;
 initial begin
  $dumpfile("{}"); $dumpvars(0, Top.value);
  #1; {}; #3; $dumplimit(0); $dumpon;
 end
 always #1 begin value++; excluded++; end
endmodule
"#,
            original_path.display(),
            pause
        );
        let build = |defer| {
            Simulation::from_sv_sources(vec![(&source, Path::new("wave.sv"))], "Top")
                .defer_initialization(defer)
                .file_system(|| Box::<crate::checkpoint_fs::CheckpointFs>::default())
                .build_interpreter()
                .unwrap()
        };
        let mut original = build(false);
        original.run_until(2).unwrap();
        original.flush_vcd().unwrap();
        let checkpoint = dir.path().join("wave.checkpoint");
        std::fs::write(
            &checkpoint,
            capture(&original, &crate::StateSaves::default()).unwrap(),
        )
        .unwrap();
        let delivered = std::fs::read(&original_path).unwrap();
        let mut resumed = build(true);
        restore(&mut resumed, &checkpoint).unwrap();
        resumed.run_until(5).unwrap();
        resumed.flush_vcd().unwrap();
        assert_eq!(std::fs::read(&original_path).unwrap(), delivered);
        let segment = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("original.vcd.resume-")
            })
            .unwrap();
        let text = std::fs::read_to_string(segment.path()).unwrap();
        assert!(text.contains(" value $end"), "{pause}: {text}");
        assert!(!text.contains(" excluded $end"), "{pause}: {text}");
        assert!(!text.contains("#3\n"), "{pause}: {text}");
        assert!(
            text.contains("#4\n") && text.contains("#5\n"),
            "{pause}: {text}"
        );
        assert!(text.contains("$dumpon"), "{pause}: {text}");
    }
}

#[cfg(test)]
#[test]
fn restore_keeps_consumed_saves_cycle_count_and_edge_baseline() {
    // Capture both high and low clock phases, including immediately after a
    // counted edge. Neither start() nor the next step may count that edge twice.
    for checkpoint_time in [9, 10] {
        let dir = tempfile::tempdir().unwrap();
        let source = r#"module Top(output bit clk);
            timeunit 1ns; timeprecision 1ns;
            always #1 clk = !clk;
            initial begin #13; $finish; end
        endmodule"#;
        let build = |defer| {
            Simulation::from_sv_sources(vec![(source, Path::new("saves.sv"))], "Top")
                .defer_initialization(defer)
                .file_system(|| Box::<crate::checkpoint_fs::CheckpointFs>::default())
                .build_interpreter()
                .unwrap()
        };
        let arguments = crate::SaveStateArgs {
            save_state_on: Some("clk".into()),
            save_state_at: vec![2, 6],
            save_state_at_time: vec![5, 11],
            save_state_dir: Some(dir.path().into()),
            ..Default::default()
        };
        let mut original = build(false);
        let mut saves = crate::StateSaves::new(&original, "Top", &arguments, None).unwrap();
        saves.start(&mut original);
        while let Some(next) = original.next_event_time() {
            if next > checkpoint_time {
                break;
            }
            saves.before(&mut original, next).unwrap();
            original.step().unwrap();
            saves.after_step(&mut original).unwrap();
        }
        assert_eq!(saves.count, 5);
        assert_eq!(saves.cycles, [6]);
        assert_eq!(saves.times, [11]);
        let first_time = std::fs::read(dir.path().join("time-5.state")).unwrap();
        let first_cycle = std::fs::read(dir.path().join("clk-2.state")).unwrap();
        let checkpoint = dir.path().join("scheduled.checkpoint");
        std::fs::write(&checkpoint, capture(&original, &saves).unwrap()).unwrap();
        let mut restored = build(true);
        let progress = restore(&mut restored, &checkpoint).unwrap();
        let mut saves = crate::StateSaves::new(&restored, "Top", &arguments, None).unwrap();
        saves.restore_progress(&restored, "Top", progress).unwrap();
        crate::simulate_sv(
            &mut restored,
            20,
            saves,
            &mut Vec::new(),
            false,
            crate::runner::Backend::Interpreter,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("time-5.state")).unwrap(),
            first_time
        );
        assert_eq!(
            std::fs::read(dir.path().join("clk-2.state")).unwrap(),
            first_cycle
        );
        for name in ["clk-6.state", "time-11.state"] {
            let file = std::fs::File::open(dir.path().join(name)).unwrap();
            let state = celox::StateFile::read_from(file).unwrap();
            assert_eq!(state.schedule.unwrap().time, 11, "{name}");
        }
    }
}

#[cfg(test)]
#[test]
fn system_checkpoint_preserves_coverage_db_name() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("auto_saved.ccdb");
    let db_lit = db_path.to_string_lossy().replace('\\', "/");
    let source = format!(
        r#"`timescale 1ns/1ns
module Top(output int done);
    bit x;
    covergroup cg;
        cp: coverpoint x {{ bins zero = {{0}}; bins one = {{1}}; }}
    endgroup
    cg c = new;
    initial begin
        #1;
        $set_coverage_db_name("{db_lit}");
        x = 0;
        c.sample();
        #4;
        #2;
        x = 1;
        c.sample();
        #3;
        done = 1;
        $finish;
    end
endmodule
"#
    );
    let build = |deferred| {
        Simulation::from_sv_sources(vec![(source.as_str(), Path::new("cov.sv"))], "Top")
            .defer_initialization(deferred)
            .file_system(|| Box::<crate::checkpoint_fs::CheckpointFs>::default())
            .build_interpreter()
            .unwrap()
    };
    let mut original = build(false);
    original.run_until(5).unwrap();
    assert_eq!(original.coverage_db_name(), Some(db_path.as_path()));
    assert!(!db_path.exists());

    let checkpoint = dir.path().join("cov.checkpoint");
    let saves = crate::StateSaves::default();
    std::fs::write(&checkpoint, capture(&original, &saves).unwrap()).unwrap();

    let mut restored = build(true);
    assert_eq!(restored.coverage_db_name(), None);
    restore(&mut restored, &checkpoint).unwrap();
    assert_eq!(restored.coverage_db_name(), Some(db_path.as_path()));
    restored.run_until(20).unwrap();
    restored.finish_outputs().unwrap();

    assert!(
        db_path.exists(),
        "resumed simulation must auto-save coverage DB"
    );
    let db = celox::CoverageDatabase::read_file(&db_path).unwrap();
    assert!(
        (db.overall_coverage() - 100.0).abs() < 1e-9,
        "expected 100% combined pre/post-checkpoint coverage, got {}",
        db.overall_coverage()
    );
}
