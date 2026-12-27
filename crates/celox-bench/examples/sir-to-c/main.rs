//! Single-clock benchmark reference. No simulator backend registration or public IR format.
use celox::{OptLevel, OptimizeOptions, UpdateEntry};
use clap::Parser;
use std::error::Error;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Emit standalone C23 for a self-clocked, two-state SystemVerilog benchmark.
#[derive(Parser)]
struct Args {
    /// Top-level module.
    #[arg(long)]
    top: String,
    /// Preprocessed SystemVerilog input.
    source: PathBuf,
    /// Disable bit-sliced store packing for a scalar control measurement.
    #[arg(long)]
    scalar: bool,
}

fn lower(source: &str, path: &Path, top: &str) -> Result<celox::LaidOutProgram, Box<dyn Error>> {
    let (program, _) = celox::compile_sv_to_sir(
        &[(source, path)],
        top,
        &[],
        &[],
        false,
        &celox::TraceOptions::default(),
        None,
        None,
        None,
        None,
        &[],
        &OptimizeOptions::new(OptLevel::O2)
            .with_compile_threads(4)
            .with_unobserved_nets(celox::DeadStorePolicy::PreserveTopPorts),
    )?;
    let program = program.into_laid_out(false);
    let rt = program.runtime();
    let schema = &rt.runtime_schema;
    let topology = &rt.design.events;
    if schema.processes.len() != 1
        || program.sir.processes.len() != 1
        || !topology.cascaded_events.is_empty()
        || !topology.derived_events.is_empty()
        || !topology.combinational_derived.is_empty()
        || !topology.reset_clocks.is_empty()
        || !schema.comb_observers.is_empty()
        || !schema.extern_functions.is_empty()
        || !schema.watches.is_empty()
        || !schema.wait_sites.is_empty()
        || !schema.nba_sites.is_empty()
        || !schema.host_request_sites.is_empty()
        || !schema.sample_shadows.is_empty()
        || !schema.initial_copies.is_empty()
        || schema.settle_partitions.is_some()
        || rt.testbench.is_some()
        || program.sir.parallel.is_some()
    {
        return Err(
            "expected one periodic clock process without derived edges, waits or DPI".into(),
        );
    }
    Ok(program)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let source = std::fs::read_to_string(&args.source)?;
    let program = lower(&source, &args.source, &args.top)?;
    let rt = program.runtime();
    let schema = &rt.runtime_schema;
    let layout = program.layout();
    let objects: Vec<_> = layout
        .offsets
        .iter()
        .map(|(key, offset)| {
            (
                key,
                offset,
                layout.widths.get(key),
                layout.unpacked_arrays.get(key),
                rt.design.state_objects.get(key),
            )
        })
        .collect();
    let events = program
        .sir
        .updates
        .events
        .iter()
        .map(|(key, update)| {
            update
                .entry(UpdateEntry::Transition)
                .map(|units| (key, units))
                .ok_or("missing clock transition")
        })
        .collect::<Result<Vec<_>, _>>()?;
    // This private pipe couples the emitter to this exact checkout. No JSON is
    // written to disk and no code in the regular simulator depends on Python.
    let mut child = Command::new("python3")
        .arg("-B")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/examples/sir-to-c/emit.py"
        ))
        .args(args.scalar.then_some("--scalar"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let data = (
        objects,
        events,
        &program.sir.updates.observe,
        &schema.processes[0],
        &rt.design.initial_state,
        &schema.runtime_event_sites,
        &schema.time_slots,
        &program.sir.processes[0],
        [
            celox_design::ProcessStatus::Delay.code(),
            celox_design::ProcessStatus::InactiveDelay.code(),
        ],
    );
    let mut pipe = io::BufWriter::new(child.stdin.take().ok_or("missing pipe")?);
    let result = serde_json::to_writer(&mut pipe, &data);
    let flushed = pipe.flush();
    drop(pipe);
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err("SIR-to-C benchmark generation failed".into());
    }
    result?;
    flushed?;
    io::stdout().lock().write_all(&output.stdout)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_clocked_benchmark() -> Result<(), Box<dyn Error>> {
        lower(include_str!("counter.sv"), Path::new("counter.sv"), "test")?;
        Ok(())
    }

    #[test]
    fn rejects_independent_clocks() {
        let source = "module test;
            bit a,b;
            bit [7:0] x,y;
            always #3 a=~a;
            always #5 b=~b;
            always @(posedge a) x<=x+1;
            always @(posedge b) begin y<=y+x; if(x>20) $finish; end
        endmodule";
        let result = lower(source, Path::new("multiple.sv"), "test");
        assert!(matches!(result, Err(e) if e.to_string().contains("one periodic clock")));
    }
}
