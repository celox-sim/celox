/**
 * HDL testbench examples through the WASM timed-testbench runner:
 * - Hybrid SystemVerilog testbench checking a Veryl design
 * - Standalone pure-SystemVerilog timed testbench (4-state + $display)
 * - Four-state X/!== propagation vs two-state default
 */
import { loadNativeAddon } from "@celox-sim/celox";
import { describe, expect, test } from "vitest";
import { TB_EXAMPLES } from "../src/tb-examples";
import { parseVcdText } from "../src/vcd-parser";
import {
	sampleTraceAt,
	traceEndTime,
	traceHasData,
} from "../src/waveform-viewer";

const isWasm =
	!!process.env.NAPI_RS_WASI_FLAVOR ||
	process.env.NAPI_RS_FORCE_WASI === "true" ||
	process.env.NAPI_RS_FORCE_WASI === "error";

type WasmAddon = {
	runTimedTestbench(
		sources: { content: string; path: string }[],
		top: string,
		options?: {
			maxSteps?: number;
			fourState?: boolean;
			vcd?: boolean;
			maxVcdBytes?: number;
		},
	): string;
};

describe.skipIf(!isWasm)("HDL testbench (playground WASM)", () => {
	test("SystemVerilog testbench tests the Veryl Counter", () => {
		const addon = loadNativeAddon() as unknown as WasmAddon;
		const example = TB_EXAMPLES.sv_tb_veryl;
		const result = JSON.parse(
			addon.runTimedTestbench(
				example.files.map((f) => ({ content: f.content, path: f.path })),
				example.top,
				{ fourState: true },
			),
		);
		expect(result.error).toBeNull();
		expect(result.finished).toBe(true);
		expect(result.passed).toBe(true);
		expect(result.signals.errors).toBe("0");
		expect(result.signals.done).toBe("1");
		expect(result.signals.count).toBe("5");
		expect(result.output).toContain("PASS: sv_testbench_tests_veryl_counter");
		expect(result.vcd).toBeNull();
	});

	test("Standalone pure-SystemVerilog timed testbench passes in 4-state mode and records VCD", () => {
		const addon = loadNativeAddon() as unknown as WasmAddon;
		const example = TB_EXAMPLES.sv_tb_standalone;
		const result = JSON.parse(
			addon.runTimedTestbench(
				example.files.map((f) => ({ content: f.content, path: f.path })),
				example.top,
				{ fourState: true, vcd: true },
			),
		);
		expect(result.error).toBeNull();
		expect(result.finished).toBe(true);
		expect(result.passed).toBe(true);
		expect(result.signals.errors).toBe("0");
		expect(result.signals.count).toBe("5");
		expect(result.signalMasks.uninit_sig).toBe("255");
		expect(
			result.output.some((line: string) =>
				line.includes("PASS: Counter reached 5"),
			),
		).toBe(true);
		expect(result.vcdFile).toBeNull();
		expect(typeof result.vcd).toBe("string");
		const trace = parseVcdText(result.vcd);
		expect(traceHasData(trace)).toBe(true);
		expect(trace.timescale).toBe("1ns");
		const endT = traceEndTime(trace);
		expect(endT).toBeGreaterThan(0);
		const countIdx = trace.signals.findIndex((s) => s.name === "count");
		const uninitIdx = trace.signals.findIndex((s) => s.name === "uninit_sig");
		expect(countIdx).toBeGreaterThanOrEqual(0);
		expect(uninitIdx).toBeGreaterThanOrEqual(0);
		expect(sampleTraceAt(trace, uninitIdx, 0)?.mask).toBe(255n);
		expect(sampleTraceAt(trace, countIdx, endT)?.value).toBe(5n);
	});

	test("SystemVerilog $dumpfile/$dumpvars records VCD in WASM without vcd option", () => {
		const addon = loadNativeAddon() as unknown as WasmAddon;
		const sources = [
			{
				path: "src/Tb.sv",
				content: `module Tb;
					timeunit 1ns;
					timeprecision 1ns;
					logic clk = 0;
					logic [3:0] val = 4'd0;
					initial begin
						$dumpfile("tb_waves.vcd");
						$dumpvars(0, Tb);
						#5 clk = 1; val = 4'd3;
						#5 clk = 0; val = 4'd7;
						#5 $finish;
					end
				endmodule`,
			},
		];
		const result = JSON.parse(
			addon.runTimedTestbench(sources, "Tb", { fourState: true }),
		);
		expect(result.passed).toBe(true);
		expect(result.vcdFile).toBe("tb_waves.vcd");
		expect(typeof result.vcd).toBe("string");
		const trace = parseVcdText(result.vcd);
		expect(traceHasData(trace)).toBe(true);
		expect(trace.timescale).toBe("1ns");
		const valIdx = trace.signals.findIndex((s) => s.name === "val");
		expect(valIdx).toBeGreaterThanOrEqual(0);
		expect(sampleTraceAt(trace, valIdx, traceEndTime(trace))?.value).toBe(7n);
	});

	test("fourState option toggles 4-state X semantics", () => {
		const addon = loadNativeAddon() as unknown as WasmAddon;
		const sources = [
			{
				path: "src/Tb.sv",
				content: `module Tb;
					logic [3:0] x_sig;
					bit saw_x;
					initial begin
						saw_x = (x_sig === 4'hx);
						$finish;
					end
				endmodule`,
			},
		];
		const twoState = JSON.parse(
			addon.runTimedTestbench(sources, "Tb", { fourState: false }),
		);
		const fourState = JSON.parse(
			addon.runTimedTestbench(sources, "Tb", { fourState: true }),
		);
		expect(twoState.passed).toBe(true);
		expect(twoState.signals.saw_x).toBe("0");
		expect(fourState.passed).toBe(true);
		expect(fourState.signals.saw_x).toBe("1");
		expect(fourState.signalMasks.x_sig).toBe("15");
	});
});
