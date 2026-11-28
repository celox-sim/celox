//! The function units of a native image that compile at their first call,
//! run in the interpreter on the image instead (`FunctionUnitTier`): the
//! same simulation as their native code, suspensions and runtime errors
//! included.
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

/// The file the design wrote in `tier`, and the units compiled.
fn run(tier: FunctionUnitTier) -> (String, u64) {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.txt");
    let source = source(&output);
    let mut simulation = builder(&source, tier).build_native().unwrap();
    let shared = simulation.simulator.backend.shared_code();
    let functions = shared.lazy_functions().expect("lazy function units");
    assert!(functions.len() >= 4, "{}", functions.len());
    simulation.run_until(1000).unwrap();
    let compiled = functions.compiled();
    drop(simulation);
    (std::fs::read_to_string(&output).unwrap(), compiled)
}

#[test]
fn interpreted_function_units_simulate_as_their_native_code() {
    let (native, compiled) = run(FunctionUnitTier::Native);
    assert!(compiled > 0);
    let (interpreted, compiled) = run(FunctionUnitTier::Interpret);
    assert_eq!(compiled, 0, "the interpreter ran every unit");
    assert!(native.contains("count 6 fact 720 shadow 1"), "{native}");
    assert_eq!(interpreted, native);
}

/// A runtime error in a function unit: a method call on a null handle.
fn failing_source() -> &'static str {
    r#"
    module Top;
        timeunit 1ns; timeprecision 1ns;
        class Item;
            int value;
            function int get();
                return value;
            endfunction
        endclass
        function automatic int read(Item item);
            return item.get();
        endfunction
        initial begin
            Item item;
            #1 $display("%0d", read(item));
        end
    endmodule
    "#
}

fn failure(tier: FunctionUnitTier) -> String {
    let mut simulation = builder(failing_source(), tier).build_native().unwrap();
    simulation.run_until(10).unwrap_err().to_string()
}

#[test]
fn a_runtime_error_of_an_interpreted_function_unit_is_that_of_its_native_code() {
    let native = failure(FunctionUnitTier::Native);
    assert!(native.contains("null"), "{native}");
    assert_eq!(failure(FunctionUnitTier::Interpret), native);
}

/// Calls nested deeper than `celox_sir::MAX_CALL_DEPTH`: the frontend's
/// depth check fails the call in each tier with the same error.
#[test]
fn interpreted_function_units_nested_too_deep_fail_as_their_native_code() {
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
    let failure = |tier| {
        let mut simulation = builder(source, tier).build_native().unwrap();
        simulation.run_until(10).unwrap_err().to_string()
    };
    let native = failure(FunctionUnitTier::Native);
    assert!(native.contains("call depth exceeds"), "{native}");
    assert_eq!(failure(FunctionUnitTier::Interpret), native);
}
