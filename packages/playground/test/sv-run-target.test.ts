import { describe, expect, it } from "vitest";
import {
	collectSvRunTargets,
	formatSvRunTarget,
	parseSvRunArgs,
	parseSvRunTarget,
} from "../src/sv-run-target.js";

describe("sv-run-target helpers", () => {
	it("formats and parses sv: run targets", () => {
		expect(formatSvRunTarget("CounterTb")).toBe("sv:CounterTb");
		expect(parseSvRunTarget("sv:CounterTb")).toBe("CounterTb");
		expect(parseSvRunTarget("sv:")).toBeNull();
		expect(parseSvRunTarget("*")).toBeNull();
		expect(parseSvRunTarget("test/counter.test.ts")).toBeNull();
	});

	it("collects distinct SV module names in order and ignores Veryl files", () => {
		const targets = collectSvRunTargets([
			{ path: "src/Counter.veryl", content: "module Counter() {}" },
			{
				path: "src/CounterTb.sv",
				content: "module CounterTb; endmodule\nmodule Counter; endmodule\n",
			},
			{
				path: "src/Helper.svh",
				content: "module Counter; endmodule\nmodule Helper; endmodule\n",
			},
		]);
		expect(targets).toEqual(["CounterTb", "Counter", "Helper"]);
	});

	it("parses direct SV testbench run arguments", () => {
		expect(parseSvRunArgs("")).toEqual({ fourState: true, vcd: true });
		expect(parseSvRunArgs("--2state")).toEqual({ fourState: false, vcd: true });
		expect(parseSvRunArgs("--two-state --4state")).toEqual({
			fourState: true,
			vcd: true,
		});
		expect(parseSvRunArgs("--no-vcd")).toEqual({
			fourState: true,
			vcd: false,
		});
		expect(parseSvRunArgs("--no-vcd --vcd")).toEqual({
			fourState: true,
			vcd: true,
		});
		expect(parseSvRunArgs("--2state --no-vcd --max-steps 5000")).toEqual({
			fourState: false,
			vcd: false,
			maxSteps: 5000,
		});
		expect(parseSvRunArgs("--max-steps=250000")).toEqual({
			fourState: true,
			vcd: true,
			maxSteps: 250000,
		});
	});
});
