/**
 * Testbench-language examples: the design is checked by a testbench
 * written in an HDL (SystemVerilog), not in TypeScript.
 *
 * Examples with a `testbench` run the HDL testbench through Vitest and
 * `TimedTestbench.run(...)`; examples without one run the HDL top module
 * directly through the playground's SV testbench target (`sv:<top>`).
 */
export interface TbExample {
	files: { path: string; content: string }[];
	/** HDL top module that contains the testbench. */
	top: string;
	/** Optional Vitest wrapper; omit to run the SV testbench directly. */
	testbench?: string;
}

const VERYL_COUNTER = `module Counter (
    clk:   input  clock,
    rst:   input  reset,
    en:    input  logic,
    count: output logic<8>,
) {
    always_ff {
        if_reset {
            count = 0;
        } else if en {
            count += 1;
        }
    }
}
`;

const SV_TESTBENCH = `// SystemVerilog testbench for the Veryl Counter.
// The Veryl module is instantiated by its emitted name, prj_Counter.
// The testbench generates the clock, drives reset/enable, and checks
// the counts itself; it reports through $display and the errors/done signals.
module Tb;
    timeunit 1ns;
    timeprecision 1ns;

    logic clk;
    logic rst;
    logic en;
    logic [7:0] count;
    int errors;
    bit done;

    prj_Counter dut (.clk(clk), .rst(rst), .en(en), .count(count));

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        rst = 0;
        en = 0;
        errors = 0;
        done = 0;

        #12 rst = 1;
        en = 1;
        repeat (5) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            errors = errors + 1;
            $error("FAIL: count=%0d, expected 5", count);
        end

        en = 0;
        repeat (2) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            errors = errors + 1;
            $error("FAIL: count changed while disabled: %0d", count);
        end

        if (errors == 0) $display("PASS: sv_testbench_tests_veryl_counter");
        done = 1;
        $finish;
    end
endmodule
`;

const STANDALONE_SV_TESTBENCH = `// Pure SystemVerilog timed testbench — no TypeScript test file required.
// Click Run to execute \`CounterTb\` directly in Celox WASM (4-state by default).
module CounterTb;
    timeunit 1ns;
    timeprecision 1ns;

    logic       clk;
    logic       rst_n;
    logic       en;
    logic [7:0] count;
    logic [7:0] uninit_sig;
    int         errors = 0;

    Counter dut (
        .clk   (clk),
        .rst_n (rst_n),
        .en    (en),
        .count (count)
    );

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        rst_n = 0;
        en = 0;

        // In 4-state mode, unassigned logic starts as X.
        if (uninit_sig !== 8'hxx) begin
            $error("FAIL: expected uninit_sig to be 8'hxx, got %b", uninit_sig);
            errors = errors + 1;
        end

        #12 rst_n = 1;
        en = 1;
        repeat (5) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            $error("FAIL: count=%0d, expected 5", count);
            errors = errors + 1;
        end

        en = 0;
        repeat (2) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            $error("FAIL: count changed while disabled: %0d", count);
            errors = errors + 1;
        end

        if (errors == 0) begin
            $display("PASS: Counter reached %0d and held steady at t=%0t", count, $time);
        end
        $finish;
    end
endmodule

module Counter (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       en,
    output logic [7:0] count
);
    timeunit 1ns;
    timeprecision 1ns;

    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            count <= 8'd0;
        end else if (en) begin
            count <= count + 8'd1;
        end
    end
endmodule
`;

export const TB_EXAMPLES: Record<string, TbExample> = {
	sv_tb_veryl: {
		top: "Tb",
		files: [
			{ path: "src/Counter.veryl", content: VERYL_COUNTER },
			{ path: "src/Tb.sv", content: SV_TESTBENCH },
		],
		testbench: `import { describe, it, expect } from "vitest";

// The checks themselves live in src/Tb.sv (SystemVerilog); this file
// only runs that testbench and asserts on what it reported.
describe("Tb (SystemVerilog testbench, Veryl Counter)", () => {
    it("passes the SystemVerilog testbench", async () => {
        const result = await TimedTestbench.run("Tb", { fourState: true });

        expect(result.error).toBeNull();
        expect(result.finished).toBe(true);
        expect(result.passed).toBe(true);
        expect(result.signals.errors).toBe("0");
        expect(result.signals.done).toBe("1");
        expect(result.signals.count).toBe("5");
        expect(result.output).toContain("PASS: sv_testbench_tests_veryl_counter");
    });
});
`,
	},
	sv_tb_standalone: {
		top: "CounterTb",
		files: [{ path: "src/CounterTb.sv", content: STANDALONE_SV_TESTBENCH }],
	},
};
