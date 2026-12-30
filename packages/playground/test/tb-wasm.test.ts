/**
 * HDL testbench examples through the WASM timed-testbench runner:
 * - Hybrid SystemVerilog testbench checking a Veryl design
 * - Standalone pure-SystemVerilog timed testbench (4-state + $display)
 * - Four-state X/!== propagation vs two-state default
 */
import { loadNativeAddon } from "@celox-sim/celox";
import { describe, expect, test } from "vitest";
import { TB_EXAMPLES } from "../src/tb-examples";

const isWasm =
	!!process.env.NAPI_RS_WASI_FLAVOR ||
	process.env.NAPI_RS_FORCE_WASI === "true" ||
	process.env.NAPI_RS_FORCE_WASI === "error";

type WasmAddon = {
	runTimedTestbench(
		sources: { content: string; path: string }[],
		top: string,
		options?: { maxSteps?: number; fourState?: boolean },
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
	});

	test("Standalone pure-SystemVerilog timed testbench passes in 4-state mode", () => {
		const addon = loadNativeAddon() as unknown as WasmAddon;
		const example = TB_EXAMPLES.sv_tb_standalone;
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
		expect(result.signals.count).toBe("5");
		expect(result.signalMasks.uninit_sig).toBe("255");
		expect(
			result.output.some((line: string) =>
				line.includes("PASS: Counter reached 5"),
			),
		).toBe(true);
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
