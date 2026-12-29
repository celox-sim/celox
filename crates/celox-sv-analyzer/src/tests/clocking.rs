//! Clocking blocks (IEEE 1800-2023 clause 14): what the analysis rejects of
//! their declarations and uses.
use super::*;

fn analyze(source: &str) -> Result<Ir, AnalyzerError> {
    analyze_source(source, Path::new("clocking.sv"))
}

/// The error of a module `Top` with `items`, which declares `clk`, `d` and
/// `q`.
fn rejected(items: &str) -> AnalyzerError {
    let source = format!(
        "`timescale 1ns/1ns\nmodule Top; bit clk; logic [7:0] d, q; int i; {items} endmodule"
    );
    match analyze(&source) {
        Ok(_) => panic!("{source}: accepted"),
        Err(error) => error.into_error(),
    }
}

fn assert_unsupported(items: &str, construct: &str) {
    match rejected(items) {
        AnalyzerError::Unsupported(text) => {
            assert!(text.contains(construct), "{items}: unsupported `{text}`")
        }
        error => panic!("{items}: {error:?}, not unsupported `{construct}`"),
    }
}

fn assert_invalid(items: &str, rule: &str) {
    match rejected(items) {
        AnalyzerError::InvalidClocking(text) => {
            assert!(text.contains(rule), "{items}: invalid `{text}`")
        }
        error => panic!("{items}: {error:?}, not an invalid clocking `{rule}`"),
    }
}

const BLOCK: &str = "clocking cb @(posedge clk); input d; output q; endclocking";

#[test]
fn clocking_blocks_are_analyzed() {
    for items in [
        &format!("{BLOCK} initial begin @(cb); q = cb.d; cb.q <= cb.d + 1; cb.q[3:0] <= 4'h5; end"),
        &format!("{BLOCK} default clocking cb; initial ##2 q = 1;"),
        &"default clocking @(posedge clk); endclocking initial ##0;".to_string(),
        &"default clocking @(posedge clk); default input #10ns output #5ns; endclocking"
            .to_string(),
        &format!("{BLOCK} default clocking cb;"),
        &format!("{BLOCK} int i; initial cb.q[i] <= 1;"),
        &format!("{BLOCK} initial begin logic [7:0] q; cb.q <= 1; end"),
        &"parameter D = 2; clocking cb @(posedge clk); output #D q; endclocking initial begin localparam D = 4; cb.q <= 1; end".to_string(),
        &"clocking cb @(posedge clk); output negedge q; endclocking".to_string(),
        &"clocking cb @(clk); default output negedge; output q; endclocking".to_string(),
        &"clocking cb @(posedge clk); input negedge d; endclocking".to_string(),
        &"clocking cb @(clk); default input negedge #1; input d; endclocking".to_string(),
        &format!("{BLOCK} initial cb.q <= ##2 1;"),
        &"default clocking dc @(posedge clk); input d; endclocking initial @(dc) q = dc.d;"
            .to_string(),
        &"global clocking g @(posedge clk); endclocking".to_string(),
        &"clocking cb @(posedge clk); input #2 d; input #1ns q; endclocking".to_string(),
        &"clocking cb @(posedge clk); input #0.5 d; output #1.25 q; endclocking".to_string(),
        &"typedef struct { logic a; } s_t; s_t s; clocking cb @(posedge clk); input s; endclocking \
          initial @(cb) q[0] = cb.s.a;"
            .to_string(),
        // A local event of the block's name hides the block (14.10 makes
        // a trigger of the block event an error).
        &format!("{BLOCK} initial begin event cb; -> cb; @(cb); end"),
        &"parameter D = 2; clocking cb @(posedge clk); output #D q; endclocking \
          initial begin automatic int e = 1; @(cb); cb.q <= e; end"
            .to_string(),
    ] {
        let source =
            format!("`timescale 1ns/1ns\nmodule Top; bit clk; logic [7:0] d, q; {items} endmodule");
        analyze(&source).unwrap_or_else(|error| panic!("{source}: {error}"));
    }
}

#[test]
fn unsupported_clocking_constructs_name_themselves() {
    for (items, construct) in [
        (
            &"clocking cb @(posedge clk or negedge d); input negedge d; endclocking".to_string(),
            "edge",
        ),
        (
            &"clocking cb @(posedge clk or negedge d); output negedge q; endclocking".to_string(),
            "edge",
        ),
        (
            &"clocking cb @(posedge clk); input d; property p; d; endproperty endclocking"
                .to_string(),
            "clocking block",
        ),
        (
            &"if (1) begin : g clocking cb @(posedge clk); input d; endclocking end".to_string(),
            "generate block",
        ),
        (
            &"typedef struct { logic a; } s_t; s_t s; clocking cb @(posedge clk); inout s; endclocking"
                .to_string(),
            "unpacked structure",
        ),
        (
            &"typedef struct { int ids[$]; } s_t; s_t s; clocking cb @(posedge clk); input s; endclocking"
                .to_string(),
            "without containers",
        ),
    ] {
        assert_unsupported(items, construct);
    }
}

#[test]
fn illegal_clockvar_uses_are_errors() {
    for (items, rule) in [
        (
            &"clocking cb @(posedge clk); output e = q + 1; endclocking".to_string(),
            "writable signal",
        ),
        (
            &"clocking cb @(posedge clk); inout e = {d, 1'b1}; endclocking".to_string(),
            "writable signal",
        ),
        (&format!("{BLOCK} initial q <= ##2 1;"), "requires a synchronous drive"),
        (&format!("{BLOCK} initial q = ##2 1;"), "requires a synchronous drive"),
        (&format!("{BLOCK} initial cb.q <= ##(-1) 1;"), "non-negative"),
        // 14.3: an input clockvar is not written, an output one not read.
        (&format!("{BLOCK} initial cb.d <= 1;"), "no output clockvar"),
        (&format!("{BLOCK} initial d = cb.q;"), "no input clockvar"),
        (
            &"real delay_var; clocking cb @(posedge clk); input #delay_var d; endclocking"
                .to_string(),
            "constant, non-negative delay",
        ),
        (
            &"parameter real D = -0.01; clocking cb @(posedge clk); output #D q; endclocking initial cb.q <= 1;"
                .to_string(),
            "constant, non-negative delay",
        ),
        // 14.16: a clockvar is written by synchronous drives alone.
        (&format!("{BLOCK} initial cb.q = 1;"), "synchronous drive"),
        (&format!("{BLOCK} assign cb.q = 1;"), "synchronous drive"),
        (
            &format!("{BLOCK} initial cb.q <= #1 1;"),
            "intra-assignment delay",
        ),
        // 14.10: the clocking block event is only waited for.
        (&format!("{BLOCK} initial -> cb;"), "no event variable"),
        (&format!("{BLOCK} initial cb = null;"), "no event variable"),
        (
            &"clocking cb @(posedge clk); input d; output d; endclocking".to_string(),
            "declared twice",
        ),
        (&format!("{BLOCK} initial ##2 q = 1;"), "requires a default"),
        (&format!("{BLOCK} default clocking cb; initial ##(-1);"), "non-negative"),
        (&format!("{BLOCK} default clocking cb; initial ##(1.5);"), "integer"),
        // 14.12, 14.14: one default and one global clocking in a scope.
        (
            &format!("{BLOCK} default clocking cb; default clocking cb;"),
            "more than one default clocking",
        ),
        (
            &"global clocking g @(posedge clk); endclocking global clocking h @(clk); endclocking"
                .to_string(),
            "more than one global clocking",
        ),
        (
            &format!("{BLOCK} default clocking nope;"),
            "names no clocking block",
        ),
    ] {
        assert_invalid(items, rule);
    }
}

#[test]
fn a_generate_region_cannot_declare_a_modport() {
    let source = "`timescale 1ns/1ns
        interface Bus(input bit clk);
            bit s;
            clocking cb @(posedge clk); input s; endclocking
            generate modport driver(clocking cb); endgenerate
        endinterface
        module Driver(Bus.driver b); endmodule
        module Top; bit clk; Bus b(clk); Driver d(b); endmodule";
    let error = analyze(source)
        .expect_err("modport inside generate region")
        .into_error();
    assert!(
        matches!(&error, AnalyzerError::Parse(message) if message.contains("modport")),
        "{error:?}"
    );
}

/// A variable that hides an interface instance of the same name is no
/// interface instance: a member path through it names no clockvar.
#[test]
fn variables_hide_interface_instances_with_clocking_blocks() {
    let source = "`timescale 1ns/1ns
interface bus(input bit clk); logic [3:0] x; clocking cb @(posedge clk); input x; endclocking endinterface
module Top;
    typedef struct packed { logic [3:0] x; } inner_t;
    typedef struct packed { inner_t cb; } outer_t;
    bit clk;
    bus bus(clk);
    function automatic logic [3:0] f(outer_t bus); return bus.cb.x; endfunction
    initial $display(\"%0d\", f(4'h5));
endmodule";
    analyze(source).unwrap_or_else(|error| panic!("{error}"));
}

/// A modport that imports a task allows the caller to use the task, but
/// only the task itself can name its private clocking block (25.5, 25.7).
#[test]
fn a_clocking_task_does_not_expose_its_captures() {
    for access in ["@(p.cb);", "$display(p.q);"] {
        let source = format!(
            "`timescale 1ns/1ns
interface bus;
    bit clk, q;
    clocking cb @(posedge clk); output q; endclocking
    task automatic send(); cb.q <= 1; endtask
    modport writer(import send);
endinterface
module client(bus.writer p);
    initial begin p.send(); {access} end
endmodule
module Top; bus link(); client c(link); endmodule"
        );
        let error = analyze(&source).unwrap_err().to_string();
        assert!(error.contains("does not list"), "{access}: {error}");
    }
}

#[test]
fn global_history_does_not_use_an_unrelated_assertion_clock() {
    for items in [
        "assert property (@(posedge clk) $past_gclk(d));",
        "global clocking @(negedge clk); endclocking assert property (@(posedge clk) $past_gclk(d));",
    ] {
        assert_unsupported(items, "$past_gclk");
    }
    assert!(matches!(
        rejected(
            "global clocking @(posedge clk); endclocking assert property (@(posedge clk) $past_gclk(d, 2));"
        ),
        AnalyzerError::InvalidSystemTfCall { .. }
    ));
}

#[test]
fn future_samples_require_a_property_and_cannot_nest() {
    assert_unsupported(
        "global clocking @(posedge clk); endclocking initial d = $future_gclk(d);",
        "$future_gclk",
    );
    assert_unsupported(
        "global clocking @(posedge clk); endclocking assert property (@(posedge clk) $future_gclk($rising_gclk(d)));",
        "nested global clocking future",
    );
    assert_unsupported(
        "global clocking @(negedge clk); endclocking assert property (@(posedge clk) $future_gclk(d));",
        "$future_gclk",
    );
    assert!(matches!(
        rejected(
            "global clocking @(posedge clk); endclocking assert property (@(posedge clk) $future_gclk(d,d));"
        ),
        AnalyzerError::InvalidSystemTfCall { .. }
    ));
}
