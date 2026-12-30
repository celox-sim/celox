import { expect, type Page, test } from "@playwright/test";
import { openPlayground } from "./playground.js";

const RUN_TIMEOUT_MS = 15_000;
const MAX_MAIN_THREAD_GAP_MS = 1_000;

const HIERARCHICAL_ADDER = `module Adder (
    clk: input clock,
    rst: input reset,
    a:   input logic<16>,
    b:   input logic<16>,
    sum: output logic<17>,
) {
    inst u_leaf: AddLeaf (
        a,
        b,
        sum,
    );
}

module AddLeaf (
    a:   input logic<16>,
    b:   input logic<16>,
    sum: output logic<17>,
) {
    assign sum = a + b;
}
`;

async function runAndExpectPass(page: Page, expectedPassed = 2) {
	await page.locator("#run").click();
	await expectRunToPass(page, expectedPassed);
}

async function expectRunToPass(page: Page, expectedPassed = 2) {
	try {
		await page.waitForFunction(
			() => {
				const run = document.querySelector<HTMLButtonElement>("#run");
				const status = document.querySelector("#status")?.textContent;
				return run?.disabled === false && status !== "Ready";
			},
			undefined,
			{ timeout: RUN_TIMEOUT_MS },
		);
	} catch {
		const status = await page.locator("#status").textContent();
		const output = await page.locator("#console").textContent();
		throw new Error(
			`Run did not finish within ${RUN_TIMEOUT_MS}ms (status: ${status ?? "missing"}).\n${output ?? ""}`,
		);
	}

	const status = await page.locator("#status").textContent();
	const output = await page.locator("#console").textContent();
	expect(status, output ?? "No playground output").toBe("Done");
	expect(output).toContain(`${expectedPassed} passed`);
}

test("Run stays responsive while compiling and finishes before the deadline", async ({
	page,
}) => {
	const browserErrors = await openPlayground(page);

	await page.evaluate(() => {
		const scope = globalThis as typeof globalThis & {
			__celoxHeartbeat?: { ticks: number; maxGapMs: number };
		};
		const heartbeat = { ticks: 0, maxGapMs: 0 };
		scope.__celoxHeartbeat = heartbeat;
		let previous = performance.now();
		setInterval(() => {
			const now = performance.now();
			heartbeat.ticks++;
			heartbeat.maxGapMs = Math.max(heartbeat.maxGapMs, now - previous);
			previous = now;
		}, 10);
	});
	await page.waitForFunction(
		() =>
			(
				globalThis as typeof globalThis & {
					__celoxHeartbeat?: { ticks: number };
				}
			).__celoxHeartbeat?.ticks,
	);

	await runAndExpectPass(page);

	const heartbeat = await page.evaluate(
		() =>
			(
				globalThis as typeof globalThis & {
					__celoxHeartbeat?: { ticks: number; maxGapMs: number };
				}
			).__celoxHeartbeat,
	);
	expect(heartbeat?.ticks).toBeGreaterThan(1);
	expect(heartbeat?.maxGapMs).toBeLessThan(MAX_MAIN_THREAD_GAP_MS);
	browserErrors.assertEmpty();
});

test("every bundled example runs successfully", async ({ page }) => {
	test.setTimeout(90_000);
	const browserErrors = await openPlayground(page);

	for (const [example, expectedPassed] of Object.entries({
		adder: 2,
		counter: 2,
		counter_sim: 2,
		counter_vcd: 2,
		four_state: 6,
		sv_adder: 2,
		sv_counter: 2,
		sv_counter_vcd: 1,
		sv_alu: 2,
		sv_tb_veryl: 1,
		sv_tb_standalone: 1,
	})) {
		await test.step(example, async () => {
			await page.evaluate((name) => {
				const api = window.__CELOX_PLAYGROUND_TEST_API__;
				if (!api) throw new Error("Missing playground test API");
				api.loadExample(name);
			}, example);
			await runAndExpectPass(page, expectedPassed);
		});
	}

	browserErrors.assertEmpty();
});

test("a SystemVerilog testbench reads strings and does bigint arithmetic", async ({ page }) => {
	const errors = await openPlayground(page);
	await page.evaluate(() => {
		const api = window.__CELOX_PLAYGROUND_TEST_API__!;
		api.loadExample("sv_adder");
		api.setFileContent("src/Adder.sv", `
			module Adder(input string words[2], output string copy, output int size);
				assign copy = words[1];
				assign size = copy.len();
			endmodule
		`);
		api.setFileContent("test/sv_adder.test.ts", `
import { it, expect } from "vitest";
import { Simulator, Simulation } from "@celox-sim/celox";
import { Adder } from "../src/Adder.sv";
			it("uses each port's declared type", () => {
				for (const sim of [Simulator.create(Adder), Simulation.create(Adder)]) {
					try {
						sim.dut.words.set(1, "hello");
						expect(sim.dut.copy.toUpperCase()).toBe("HELLO");
						expect(sim.dut.size + 1n).toBe(6n);
					} finally { sim.dispose(); }
				}
			});
		`);
	});
	await runAndExpectPass(page, 1);
	errors.assertEmpty();
});

test("a hierarchical design compiles and runs in the browser", async ({ page }) => {
	const browserErrors = await openPlayground(page);
	await page.evaluate((source) => {
		const api = window.__CELOX_PLAYGROUND_TEST_API__;
		if (!api) throw new Error("Missing playground test API");
		api.setFileContent("src/Adder.veryl", source);
	}, HIERARCHICAL_ADDER);

	await runAndExpectPass(page);
	browserErrors.assertEmpty();
});

test("Run uses the testbench snapshot from when it started", async ({ page }) => {
	const browserErrors = await openPlayground(page);

	await page.locator("#run").click();
	await page.evaluate(() => {
		const api = window.__CELOX_PLAYGROUND_TEST_API__;
		if (!api) throw new Error("Missing playground test API");
		api.setFileContent(
			"test/adder.test.ts",
			`import { describe, it, expect } from "vitest";
describe("edited testbench", () => {
    it("must not enter the active run", () => {
        expect(1).toBe(2);
    });
});`,
		);
	});

	await expectRunToPass(page);
	expect(await page.locator("#console").textContent()).not.toContain(
		"edited testbench",
	);
	browserErrors.assertEmpty();
});

test("timed SystemVerilog testbenches populate the Waveform tab", async ({
	page,
}) => {
	test.setTimeout(45_000);
	const browserErrors = await openPlayground(page);

	// Pure SV timed testbench opens Waveform tab with trace selector and badge
	await page.evaluate(() => {
		window.__CELOX_PLAYGROUND_TEST_API__!.loadExample("sv_tb_standalone");
	});
	await runAndExpectPass(page, 1);
	await expect(page.locator("#waveform-panel")).toHaveClass(/active/);
	await expect(page.locator("#wv-badge")).toHaveText("1");
	expect(await page.locator("#wv-trace-select option").count()).toBe(1);
	expect(await page.locator("#console").textContent()).toContain("[vcd]");

	// --no-vcd disables automatic VCD recording for direct SV runs
	await page.locator("#run-args").fill("--no-vcd");
	await runAndExpectPass(page, 1);
	await expect(page.locator("#wv-badge")).not.toHaveClass(/visible/);
	expect(await page.locator("#wv-trace-select option").count()).toBe(0);
	await page.locator("#run-args").fill("");

	// Hybrid Vitest + TimedTestbench.run also populates Waveform tab
	await page.evaluate(() => {
		window.__CELOX_PLAYGROUND_TEST_API__!.loadExample("sv_tb_veryl");
	});
	await runAndExpectPass(page, 1);
	await expect(page.locator("#waveform-panel")).toHaveClass(/active/);
	await expect(page.locator("#wv-badge")).toHaveText("1");
	expect(await page.locator("#wv-trace-select option").count()).toBe(1);

	browserErrors.assertEmpty();
});
