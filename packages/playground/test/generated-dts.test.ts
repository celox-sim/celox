import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { loadNativeAddon, type ModuleDefinition, Simulator } from "@celox-sim/celox";
import { describe, expect, test } from "vitest";
import { runGenTs } from "../../vite-plugin/src/generator.js";
import { generateSidecars } from "../../vite-plugin/src/sidecar.js";

const fixtureRoot = resolve(import.meta.dirname, "fixtures/generated-dts");

function typescriptCompiler(): string {
	const require = createRequire(import.meta.url);
	return join(dirname(require.resolve("typescript/package.json")), "bin/tsc");
}

describe("generated declarations", () => {
	const output = runGenTs(fixtureRoot);
	generateSidecars(output, fixtureRoot);

	test("type-check against the published runtime types", () => {
		const result = spawnSync(
			process.execPath,
			[typescriptCompiler(), "-p", fixtureRoot, "--pretty", "false"],
			{ encoding: "utf-8" },
		);
		expect(`${result.stdout}${result.stderr}`).toBe("");
		expect(result.status).toBe(0);
	});

	test("SV ports retain their own types in Simulator and Simulation", () => {
		const generated = JSON.parse(loadNativeAddon().genTsFromSource([{
			path: "Chip.sv",
			content: "module Chip(input string text, input string words[2], output logic [159:0] count); endmodule",
		}]));
		const temp = mkdtempSync(join(import.meta.dirname, ".sv-dts-"));
		try {
			writeFileSync(join(temp, "Chip.d.sv.ts"), generated.modules[0].dtsContent);
			writeFileSync(join(temp, "check.ts"), `
				import { Simulation, Simulator } from "@celox-sim/celox";
				import { Chip } from "./Chip.sv";
				for (const dut of [Simulator.create(Chip).dut, Simulation.create(Chip).dut]) {
					dut.text = dut.words.at(0).toUpperCase();
					dut.words.set(1, dut.text.toLowerCase());
					const next: bigint = dut.count + 1n;
					// @ts-expect-error A bigint cannot be written to a string element.
					dut.words.set(0, next);
					// @ts-expect-error An output port cannot be written.
					dut.count = next;
				}
			`);
			const result = spawnSync(process.execPath, [
				typescriptCompiler(), "--ignoreConfig", "--strict", "--noEmit", "--skipLibCheck",
				"--target", "ES2022", "--module", "ESNext", "--moduleResolution", "bundler",
				"--allowArbitraryExtensions", join(temp, "check.ts"),
			], { encoding: "utf-8" });
			expect(result.stdout + result.stderr).toBe("");
			expect(result.status).toBe(0);
		} finally {
			rmSync(temp, { recursive: true, force: true });
		}
	});

	test("nested generate-block members match the runtime DUT keys", () => {
		const mod = output.modules.find((m) => m.moduleName === "Nested")!;
		const definition: ModuleDefinition<{
			d: bigint;
			readonly q: bigint;
			blk: { readonly "blk2.deep": bigint };
		}> = {
			__celox_module: true,
			name: mod.moduleName,
			sources: [],
			projectPath: fixtureRoot,
			ports: mod.ports,
			events: [...mod.events],
		};
		const sim = Simulator.create(definition);
		try {
			sim.dut.d = 0x5an;
			expect(sim.dut.q).toBe(0x5an);
			expect(sim.dut.blk["blk2.deep"]).toBe(0x5an);
		} finally {
			sim.dispose();
		}
	});
});
