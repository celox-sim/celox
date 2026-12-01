//! A native image is a function of the design and the options alone: building
//! the same design again, or with another number of compile threads, gives
//! the same machine code. Byte-identical image gates rely on it.
use celox::{RuntimeEvent, Simulation};
use std::path::Path;

/// A class driven by the testbench, functions called from several processes,
/// a combinational network wide enough that the compiled scheduler calls the
/// settle, and two clock domains of FF units: the parts native code
/// generation compiles in parallel.
fn source() -> String {
    let mut source = String::from(
        "`timescale 1ns/1ns\nmodule Top;\n  bit clk = 0, slow = 0;\n  always #1 clk = ~clk;\n  always #3 slow = ~slow;\n",
    );
    source += "  class Acc;\n    int total;\n    int seen[$];\n    function void add(int value);\n      total += value;\n      seen.push_back(value);\n    endfunction\n    function int mix(int salt);\n      foreach (seen[i]) salt = salt * 31 + seen[i];\n      return salt ^ total;\n    endfunction\n  endclass\n";
    source += "  function automatic logic [31:0] rot(logic [31:0] value, int amount);\n    return (value << amount) | (value >> (32 - amount));\n  endfunction\n";
    source += "  function automatic logic [31:0] fold(logic [31:0] a, logic [31:0] b);\n    logic [31:0] result = a;\n    for (int i = 0; i < 4; i++) result = rot(result ^ b, i + 3) + 32'h9e37_79b9;\n    return result;\n  endfunction\n";
    for index in 0..72 {
        source += &format!("  logic [31:0] r{index} = 32'd{index};\n  logic [31:0] w{index};\n");
    }
    for index in 0..72 {
        let next = (index + 1) % 72;
        let other = (index + 7) % 72;
        source += &format!(
            "  assign w{index} = (r{index} ^ (r{next} << 3)) + (r{other} >> 2) + (r{index}[0] ? r{next} : 32'h9e37_79b9);\n"
        );
    }
    source += "  always_ff @(posedge clk) begin\n";
    for index in 0..36 {
        source += &format!("    r{index} <= fold(w{index}, r{});\n", index + 36);
    }
    source += "  end\n  always_ff @(posedge slow) begin\n";
    for index in 36..72 {
        source += &format!(
            "    r{index} <= rot(w{index} + w{}, {});\n",
            index - 36,
            index % 29 + 1
        );
    }
    source += "  end\n  logic [31:0] digest;\n  always_comb begin\n    digest = 0;\n";
    for index in 0..72 {
        source += &format!("    digest = digest ^ w{index};\n");
    }
    source += "  end\n  initial begin\n    Acc acc = new;\n    repeat (6) begin\n      #10 acc.add(int'(digest));\n      $display(\"%0t %h %0d\", $time, digest, acc.mix(int'(fold(digest, r3))));\n    end\n    $finish;\n  end\nendmodule\n";
    source
}

fn builder(source: &str) -> celox::SimulatorBuilder<'_, Simulation> {
    Simulation::from_sv_sources(vec![(source, Path::new("reproducible.sv"))], "Top")
}

fn code(source: &str, threads: usize) -> (Vec<u8>, Vec<String>) {
    let compilation = builder(source)
        .compile_threads(threads)
        .compile_native()
        .unwrap();
    let image = compilation.program_image();
    (
        image.code_image().to_vec(),
        image
            .code_entries()
            .iter()
            .map(|entry| entry.name.clone())
            .collect(),
    )
}

#[test]
fn native_images_are_the_same_for_every_build_and_compile_thread_count() {
    let source = source();
    let mut sim = builder(&source).build_native().unwrap();
    sim.run_until(100).unwrap();
    let lines = sim
        .drain_runtime_events()
        .into_iter()
        .filter(|event| matches!(event, RuntimeEvent::Display { .. }))
        .count();
    assert_eq!(lines, 6, "the testbench runs");

    let (reference, entries) = code(&source, 1);
    for prefix in ["function[", "scheduler_callee["] {
        assert!(
            entries.iter().any(|name| name.starts_with(prefix)),
            "the image has a {prefix}..] entry: {entries:?}"
        );
    }
    for (build, threads) in [(1, 1), (2, 4), (3, 4)] {
        let (code, names) = code(&source, threads);
        assert_eq!(names, entries, "build {build}, {threads} threads: entries");
        assert!(
            code == reference,
            "build {build}, {threads} threads: {} code bytes differ from the first build's {}",
            code.len(),
            reference.len()
        );
    }
}
