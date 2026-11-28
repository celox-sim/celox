//! The function units of a native image that compile at their first call
//! run in the interpreter on the image until their code is ready, or as a
//! test says (`FunctionUnitTier`): the same simulation in every tier and
//! every mix of tiers, suspensions and runtime errors included.
use crate::FunctionUnitTier;
use std::path::Path;

/// Subroutines that become function units: recursive functions, class
/// methods, and tasks that suspend in their callees, with waits on time and
/// on events, forks and nonblocking assignments.
fn source(output: &Path) -> String {
    format!(
        r#"
        module Top;
            timeunit 1ns; timeprecision 1ns;
            integer file;
            logic clk = 0;
            logic [7:0] shadow;
            event ready;
            always #5 clk = ~clk;

            class Counter;
                int count;
                function int twice(int x);
                    return 2 * x;
                endfunction
                task step(int n, int delay);
                    repeat (n) begin
                        #delay;
                        count = count + twice(1);
                    end
                endtask
            endclass

            function automatic int fact(int n);
                if (n <= 1) return 1;
                return n * fact(n - 1);
            endfunction

            task automatic inner(int id, int delay);
                #delay;
                $fdisplay(file, "%0t inner %0d fact %0d", $time, id, fact(id + 2));
            endtask

            task automatic outer(int id, int delay);
                inner(id, delay);
                @(posedge clk);
                shadow <= id[7:0];
                $fdisplay(file, "%0t outer %0d", $time, id);
                if (id == 1) ->ready;
            endtask

            initial begin
                Counter c;
                file = $fopen("{}", "w");
                c = new;
                fork
                    outer(1, 7);
                    outer(2, 3);
                    begin
                        @ready;
                        $fdisplay(file, "%0t ready shadow %0d", $time, shadow);
                    end
                join
                c.step(3, 4);
                $fdisplay(file, "%0t count %0d fact %0d shadow %0d", $time, c.count, fact(6), shadow);
                $fclose(file);
                $finish;
            end
        endmodule
    "#,
        output.display()
    )
}

fn builder(source: &str, tier: FunctionUnitTier) -> crate::SimulatorBuilder<'_, crate::Simulation> {
    crate::Simulation::from_sv_sources(vec![(source, Path::new("unit-tier.sv"))], "Top")
        .force_out_of_line_calls()
        .function_unit_tier(tier)
}

/// What a run in a tier did: the units compiled and the calls interpreted.
#[derive(Debug)]
struct Tiers {
    compiled: u64,
    interpreted: u64,
}

/// Run `source`, which writes the file `{output}`, to its end in `tier`:
/// the file, and what ran where.
fn run_file(source: &str, tier: FunctionUnitTier) -> (String, Tiers) {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.txt");
    let source = source.replace("{output}", &output.display().to_string());
    let mut simulation = builder(&source, tier).build_native().unwrap();
    let shared = simulation.simulator.backend.shared_code();
    let functions = shared.lazy_functions().expect("lazy function units");
    simulation.run_until(1000).unwrap();
    let tiers = Tiers {
        compiled: functions.compiled(),
        interpreted: functions.interpreted_calls(),
    };
    drop(simulation);
    (std::fs::read_to_string(&output).unwrap(), tiers)
}

/// The tiers every design runs the same in.
fn tiers() -> Vec<FunctionUnitTier> {
    let mut tiers = vec![
        FunctionUnitTier::Native,
        FunctionUnitTier::Interpret,
        FunctionUnitTier::Tiered,
    ];
    tiers.extend((1..=6).map(FunctionUnitTier::Mixed));
    tiers
}

#[test]
fn function_units_simulate_the_same_in_every_tier() {
    let source = source(Path::new("{output}"));
    let (native, run) = run_file(&source, FunctionUnitTier::Native);
    assert!(native.contains("count 6 fact 720 shadow 1"), "{native}");
    assert!(run.compiled > 0 && run.interpreted == 0, "{run:?}");
    for tier in tiers() {
        let (output, run) = run_file(&source, tier);
        assert_eq!(output, native, "{tier:?}");
        match tier {
            FunctionUnitTier::Interpret => assert_eq!(run.compiled, 0, "{run:?}"),
            FunctionUnitTier::Mixed(_) => {
                assert!(run.compiled > 0 && run.interpreted > 0, "{tier:?} {run:?}")
            }
            _ => {}
        }
    }
}

/// The function units of `source` that call others, and those they call.
fn callers_and_callees(source: &str) -> (u64, u64) {
    let (program, ..) =
        crate::Simulation::from_sv_sources(vec![(source, Path::new("unit-tier.sv"))], "Top")
            .force_out_of_line_calls()
            .into_laid_out_program(crate::MemoryLayoutMode::ElementStrided, true, true)
            .unwrap();
    let (mut callers, mut callees) = (0u64, 0u64);
    for (index, function) in program.sir.functions.iter().enumerate() {
        for block in function.unit.blocks.values() {
            for instruction in &block.instructions {
                if let crate::ir::SIRInstruction::Call { function, .. } = instruction {
                    callers |= 1 << index;
                    callees |= 1 << function.0;
                }
            }
        }
    }
    assert!(program.sir.functions.len() <= 64);
    assert_eq!(callers & callees, 0, "a chain of two calls");
    (callers, callees)
}

/// A task that suspends twice inside the task that calls it, which
/// suspends too after the call, while another process changes what it reads.
const SUSPENDING: &str = r#"
    module Top;
        timeunit 1ns; timeprecision 1ns;
        integer file;
        int seen = 0;
        int a, b;
        task automatic inner(input int id, output int r);
            int x = id * 3;
            #(id) x += 1;
            #(4 + id) r = x + seen;
        endtask
        task automatic outer(input int id, output int r);
            int got;
            inner(id, got);
            #1 r = got + $time;
        endtask
        initial begin
            file = $fopen("{output}", "w");
            fork
                outer(1, a);
                outer(2, b);
                #5 seen = 10;
            join
            $fdisplay(file, "%0t a %0d b %0d", $time, a, b);
            $fclose(file);
            $finish;
        end
    endmodule
"#;

/// An interpreted caller whose native callee suspends, and a native caller
/// whose interpreted callee suspends: the suspension and the resume cross
/// the tiers, as both calls of each run in their tier again on the resume.
#[test]
fn a_call_suspends_and_resumes_across_the_tiers() {
    let (callers, callees) = callers_and_callees(SUSPENDING);
    let (native, _) = run_file(SUSPENDING, FunctionUnitTier::Native);
    assert_eq!(native, "9 a 21 b 26\n");
    for mask in [callees, callers] {
        let (output, run) = run_file(SUSPENDING, FunctionUnitTier::Split(mask));
        assert_eq!(output, native, "native units {mask:#b}");
        assert!(run.compiled > 0 && run.interpreted > 0, "{mask:#b} {run:?}");
    }
}

/// A runtime error in a function unit, a null handle, that its caller
/// passes on.
const FAILING: &str = r#"
    module Top;
        timeunit 1ns; timeprecision 1ns;
        class Item;
            int value;
        endclass
        function automatic int read(Item item);
            return item.value;
        endfunction
        function automatic int wrap(Item item);
            return read(item) + 1;
        endfunction
        initial begin
            Item item;
            #1 $display("%0d", wrap(item));
        end
    endmodule
"#;

fn failure(source: &str, tier: FunctionUnitTier) -> String {
    let mut simulation = builder(source, tier).build_native().unwrap();
    simulation.run_until(10).unwrap_err().to_string()
}

/// The error raised in either tier and passed on by a caller in either is
/// that of the native code.
#[test]
fn a_runtime_error_is_the_same_in_every_tier() {
    let (callers, callees) = callers_and_callees(FAILING);
    let native = failure(FAILING, FunctionUnitTier::Native);
    assert!(native.contains("null"), "{native}");
    let mut tiers = tiers();
    tiers.extend([
        FunctionUnitTier::Split(callers),
        FunctionUnitTier::Split(callees),
    ]);
    for tier in tiers {
        assert_eq!(failure(FAILING, tier), native, "{tier:?}");
    }
}

/// Calls nested deeper than `celox_sir::MAX_CALL_DEPTH`, in either tier or
/// alternating between them: the frontend's depth check fails the call with
/// the same error in each.
#[test]
fn calls_nested_too_deep_fail_the_same_in_every_tier() {
    let source = r#"
    module Top;
        timeunit 1ns; timeprecision 1ns;
        function automatic int depth(int n);
            if (n == 0) return 0;
            return 1 + depth(n - 1);
        endfunction
        int n = 100000;
        initial #1 $display("%0d", depth(n));
    endmodule
    "#;
    let native = failure(source, FunctionUnitTier::Native);
    assert!(native.contains("call depth exceeds"), "{native}");
    for tier in tiers() {
        assert_eq!(failure(source, tier), native, "{tier:?}");
    }
}

/// An interpreted caller passes a 1-bit argument to a native callee where
/// the 8-bit argument of the call before left other bits in the stack: the
/// bits of a slot past its width are zero for the code that reads it.
#[test]
fn arguments_an_interpreted_caller_stores_have_no_stale_bits() {
    let source = r#"
    module Top;
        timeunit 1ns; timeprecision 1ns;
        integer file;
        int a, b;
        task automatic wide(input bit [7:0] x, output bit [7:0] r);
            #0 r = x + 8'd1;
        endtask
        task automatic narrow(input bit x, output int r);
            #0 if (x) r = 2;
            else r = 1;
        endtask
        task automatic outer(input bit [7:0] v, input bit c, output int r);
            bit [7:0] w;
            int n;
            wide(v, w);
            narrow(c, n);
            r = w + n;
        endtask
        initial begin
            file = $fopen("{output}", "w");
            outer(8'h3a, 1'b0, a);
            outer(8'hff, 1'b0, b);
            $fdisplay(file, "%0d %0d", a, b);
            $fclose(file);
            $finish;
        end
    endmodule
    "#;
    let (_, callees) = callers_and_callees(source);
    let (native, _) = run_file(source, FunctionUnitTier::Native);
    assert_eq!(native, "60 1\n");
    let (split, run) = run_file(source, FunctionUnitTier::Split(callees));
    assert!(run.compiled > 0 && run.interpreted > 0, "{run:?}");
    assert_eq!(split, native);
}

/// Each place a unit stores a value narrower than its storage another unit
/// then reads: an out-argument and a result slot of the frame, a sub-byte
/// state variable, and a field of an object. The stores leave the bits past
/// the value's width zero, which generated code may read whole, in every
/// split of the units between the tiers. The 8-bit values stored before at
/// the same frame offsets leave other bits in the stack.
#[test]
fn narrow_stores_read_in_the_other_tier_have_no_stale_bits() {
    let source = r#"
    module Top;
        timeunit 1ns; timeprecision 1ns;
        class Item;
            bit field;
            bit [7:0] wide_field;
        endclass
        integer file;
        bit flag;
        bit [7:0] wide_flag;
        Item item;
        task automatic fill(input bit [7:0] x, output bit [7:0] r);
            #0 r = x;
            wide_flag = x;
            item.wide_field = x;
        endtask
        task automatic narrow(input bit x, output bit r);
            #0 r = x;
            flag = x;
            item.field = x;
        endtask
        task automatic check(input bit [7:0] v, input bit b, output int r);
            bit [7:0] w;
            bit n;
            fill(v, w);
            narrow(b, n);
            r = 0;
            if (n) r += 1;
            if (flag) r += 10;
            if (item.field) r += 100;
            r += w;
        endtask
        initial begin
            int a, c;
            file = $fopen("{output}", "w");
            item = new;
            check(8'hfe, 1'b0, a);
            check(8'hff, 1'b0, c);
            $fdisplay(file, "%0d %0d", a, c);
            $fclose(file);
            $finish;
        end
    endmodule
    "#;
    let units = {
        let (program, ..) =
            crate::Simulation::from_sv_sources(vec![(source, Path::new("unit-tier.sv"))], "Top")
                .force_out_of_line_calls()
                .into_laid_out_program(crate::MemoryLayoutMode::ElementStrided, true, true)
                .unwrap();
        program.sir.functions.len()
    };
    assert!((2..=6).contains(&units), "{units} units");
    let (native, _) = run_file(source, FunctionUnitTier::Native);
    assert_eq!(native, "254 255\n");
    for mask in 0..1u64 << units {
        let (split, _) = run_file(source, FunctionUnitTier::Split(mask));
        assert_eq!(split, native, "native units {mask:#b}");
    }
}
