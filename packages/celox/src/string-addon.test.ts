import { expect, test } from "vitest";
import {
	createSimulationBridge,
	createSimulatorBridge,
	loadNativeAddon,
} from "./napi-helpers.js";
import { Simulation } from "./simulation.js";
import { Simulator } from "./simulator.js";
import type { ModuleDefinition } from "./types.js";

const top: ModuleDefinition<{
	text: string;
	readonly copy: string;
	readonly size: bigint;
	words: { at(i: number): string; set(i: number, value: string): void };
	readonly second: string;
}> = {
	__celox_module: true,
	name: "Top",
	events: [],
	ports: {},
	sources: [
		{
			path: "Top.sv",
			content: `
        module Top(input string text, output string copy, output int size,
                   input string words[2], output string second);
            assign copy = text;
            assign second = words[1];
            assign size = text.len();
        endmodule
    `,
		},
	],
};

for (const [name, create] of [
	[
		"Simulator",
		() =>
			Simulator.create(top, {
				__nativeCreate: createSimulatorBridge(loadNativeAddon()),
			}),
	],
	[
		"Simulation",
		() =>
			Simulation.create(top, {
				__nativeCreate: createSimulationBridge(loadNativeAddon()),
			}),
	],
] as const) {
	test(`${name} reads and writes SystemVerilog byte strings`, () => {
		const sim = create();
		try {
			expect(sim.dut.text).toBe("");
			sim.dut.words.set(1, "one");
			expect(sim.dut.words.at(0)).toBe("");
			expect(sim.dut.second).toBe("one");
			const value = `${"é".repeat(8193)}\xff`;
			sim.dut.text = value;
			expect(sim.dut.copy).toBe(value);
			expect(sim.dut.size).toBe(BigInt(value.length));
			sim.dut.text = "x\0y";
			expect(sim.dut.copy).toBe("xy");
			expect(() => {
				sim.dut.text = "π";
			}).toThrow(/byte/);
			expect(sim.dut.text).toBe("xy");
		} finally {
			sim.dispose();
		}
	});
}
