//! Generate SystemVerilog from Veryl stdlib sources for Verilator benchmarks.
//!
//! Usage: cargo run -p celox-bench-sv
//!
//! Outputs .sv files to benches/verilator/

use std::path::PathBuf;
use veryl_analyzer::{Analyzer, Context, attribute_table, ir::Ir, symbol_table};
use veryl_emitter::Emitter;
use veryl_metadata::Metadata;
use veryl_parser::Parser;

#[path = "../../celox/tests/fixtures/veryl_std.rs"]
mod veryl_std;

#[allow(clippy::needless_borrow)]
fn emit_sv(code: &str) -> String {
    symbol_table::clear();
    attribute_table::clear();

    let parser = Parser::parse(code, &"").unwrap();
    let mut metadata = Metadata::create_default("prj").unwrap();
    metadata.build.omit_project_prefix = true;
    metadata.build.strip_comments = true;

    let analyzer = Analyzer::new(&metadata);
    let mut context = Context::default();
    let mut ir = Ir::default();

    let errors = analyzer.analyze_pass1(&"prj", &parser.veryl);
    assert!(errors.is_empty(), "analyze_pass1 errors: {errors:?}");
    let errors = Analyzer::analyze_post_pass1();
    assert!(errors.is_empty(), "analyze_post_pass1 errors: {errors:?}");
    let errors = analyzer.analyze_pass2(&parser.veryl, &mut context, Some(&mut ir));
    assert!(errors.is_empty(), "analyze_pass2 errors: {errors:?}");
    let errors = Analyzer::analyze_post_pass2(&ir);
    assert!(errors.is_empty(), "analyze_post_pass2 errors: {errors:?}");

    let mut emitter = Emitter::new(
        &metadata,
        "prj",
        &PathBuf::from("bench.veryl"),
        &PathBuf::from("bench.sv"),
        &PathBuf::from("bench.sv.map"),
    );
    emitter.emit(&parser.veryl, code);
    emitter.as_str().to_string()
}

/// Strip `#[test(...)] embed (inline) sv{{{ ... }}}` blocks from Veryl source.
fn strip_test_blocks(code: &str) -> String {
    let mut result = String::new();
    let mut chars = code.chars().peekable();

    while let Some(&c) = chars.peek() {
        // Check for #[test
        if c == '#' {
            let rest: String = chars.clone().take(6).collect();
            if rest.starts_with("#[test") {
                // Skip until we find the closing }}} of the embed block
                let mut found_triple_brace = false;
                while let Some(ch) = chars.next() {
                    if ch == '{' && !found_triple_brace {
                        // Check for {{{
                        let next2: String = chars.clone().take(2).collect();
                        if next2 == "{{" {
                            found_triple_brace = true;
                            chars.next();
                            chars.next();
                            continue;
                        }
                    }
                    if found_triple_brace {
                        if ch == '}' {
                            let next2: String = chars.clone().take(2).collect();
                            if next2 == "}}" {
                                chars.next();
                                chars.next();
                                break;
                            }
                        }
                    }
                }
                continue;
            }
        }
        result.push(chars.next().unwrap());
    }
    result
}

fn read_veryl(parts: &[&str]) -> String {
    strip_test_blocks(&veryl_std::source(parts))
}

/// Strip the sourceMappingURL comment from emitter output.
fn strip_sourcemap(sv: &str) -> String {
    sv.lines()
        .filter(|l| !l.starts_with("//# sourceMappingURL="))
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() {
    let project_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let out_dir = project_root.join("benches/verilator");

    // Wrapper modules are shared with the Celox Rust benchmarks
    // (crates/celox/benches/simulation.rs) via benches/veryl/*.veryl
    // to guarantee identical circuits.

    // --- Top (N=1000 parallel 32-bit counters) ---
    let top_code = include_str!("../../../benches/veryl/top_n1000.veryl");
    let sv = strip_sourcemap(&emit_sv(top_code));
    std::fs::write(out_dir.join("Top.sv"), &sv).unwrap();
    println!("Wrote Top.sv ({} bytes)", sv.len());

    // --- LinearSec (P=6: 57-bit data, 63-bit codeword) ---
    let linear_sec_code = format!(
        "{}\n{}\n{}",
        read_veryl(&["coding", "linear_sec_encoder.veryl"]),
        read_veryl(&["coding", "linear_sec_decoder.veryl"]),
        include_str!("../../../benches/veryl/linear_sec_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&linear_sec_code));
    std::fs::write(out_dir.join("LinearSec.sv"), &sv).unwrap();
    println!("Wrote LinearSec.sv ({} bytes)", sv.len());

    // --- Countones (W=64): combinational popcount tree ---
    let countones_code = format!(
        "{}\n{}",
        read_veryl(&["countones", "countones.veryl"]),
        include_str!("../../../benches/veryl/countones_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&countones_code));
    std::fs::write(out_dir.join("Countones.sv"), &sv).unwrap();
    println!("Wrote Countones.sv ({} bytes)", sv.len());

    // --- std::counter (WIDTH=32) ---
    let std_counter_code = format!(
        "{}\n{}",
        read_veryl(&["counter", "counter.veryl"]),
        include_str!("../../../benches/veryl/std_counter_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&std_counter_code));
    std::fs::write(out_dir.join("StdCounter.sv"), &sv).unwrap();
    println!("Wrote StdCounter.sv ({} bytes)", sv.len());

    // --- std::gray_counter (WIDTH=32) ---
    let gray_counter_code = format!(
        "{}\n{}\n{}\n{}",
        read_veryl(&["counter", "counter.veryl"]),
        read_veryl(&["gray", "gray_encoder.veryl"]),
        read_veryl(&["gray", "gray_counter.veryl"]),
        include_str!("../../../benches/veryl/gray_counter_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&gray_counter_code));
    std::fs::write(out_dir.join("GrayCounter.sv"), &sv).unwrap();
    println!("Wrote GrayCounter.sv ({} bytes)", sv.len());

    // --- std::fifo (WIDTH=8, DEPTH=16) ---
    let fifo_code = format!(
        "{}\n{}\n{}\n{}\n{}",
        read_veryl(&["pkg", "utils.veryl"]),
        read_veryl(&["ram", "ram.veryl"]),
        read_veryl(&["fifo", "fifo_controller.veryl"]),
        read_veryl(&["fifo", "fifo.veryl"]),
        include_str!("../../../benches/veryl/fifo_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&fifo_code));
    std::fs::write(out_dir.join("Fifo.sv"), &sv).unwrap();
    println!("Wrote Fifo.sv ({} bytes)", sv.len());

    // --- std::gray_encoder + gray_decoder (WIDTH=32) ---
    let gray_codec_code = format!(
        "{}\n{}\n{}",
        read_veryl(&["gray", "gray_encoder.veryl"]),
        read_veryl(&["gray", "gray_decoder.veryl"]),
        include_str!("../../../benches/veryl/gray_codec_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&gray_codec_code));
    std::fs::write(out_dir.join("GrayCodec.sv"), &sv).unwrap();
    println!("Wrote GrayCodec.sv ({} bytes)", sv.len());

    // --- std::edge_detector (WIDTH=32) ---
    let edge_detector_code = format!(
        "{}\n{}",
        read_veryl(&["edge_detector", "edge_detector.veryl"]),
        include_str!("../../../benches/veryl/edge_detector_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&edge_detector_code));
    std::fs::write(out_dir.join("EdgeDetector.sv"), &sv).unwrap();
    println!("Wrote EdgeDetector.sv ({} bytes)", sv.len());

    // --- std::onehot (W=64) ---
    let onehot_code = format!(
        "{}\n{}",
        read_veryl(&["countones", "onehot.veryl"]),
        include_str!("../../../benches/veryl/onehot_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&onehot_code));
    std::fs::write(out_dir.join("Onehot.sv"), &sv).unwrap();
    println!("Wrote Onehot.sv ({} bytes)", sv.len());

    // --- std::lfsr_galois (SIZE=32) ---
    let lfsr_code = format!(
        "{}\n{}",
        read_veryl(&["lfsr", "lfsr_galois.veryl"]),
        include_str!("../../../benches/veryl/lfsr_top.veryl"),
    );
    let sv = strip_sourcemap(&emit_sv(&lfsr_code));
    std::fs::write(out_dir.join("Lfsr.sv"), &sv).unwrap();
    println!("Wrote Lfsr.sv ({} bytes)", sv.len());
}
