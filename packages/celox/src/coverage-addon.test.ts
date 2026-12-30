/** Covergroup coverage reports and database APIs through the native addon. */
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, test } from "vitest";
import {
	coverageDatabaseToReport,
	createSimulationBridge,
	createSimulatorBridge,
	diffCoverageDatabases,
	loadNativeAddon,
	mergeCoverageDatabases,
} from "./napi-helpers.js";
import { Simulation } from "./simulation.js";
import { Simulator } from "./simulator.js";
import type { CoverItemReport, ModuleDefinition, Report } from "./types.js";

/**
 * Two instances of a covergroup with an illegal bin, a `default` bin array
 * (which takes no part in coverage) and a cross.
 */
const SV = `\`timescale 1ns/1ns
module Top;
    bit [1:0] v;
    bit w;
    covergroup cg;
        cp: coverpoint v {
            bins lo = {0};
            bins hi = {1};
            illegal_bins bad = {3};
        }
        cw: coverpoint w;
        dv: coverpoint v { bins d[] = default; }
        x: cross cp, cw;
    endgroup
    cg a = new;
    cg b = new;
    initial begin
        v = 0; w = 1; a.sample();
        #1 v = 1; w = 0; a.sample();
        #1 v = 3; b.sample();
    end
endmodule
`;

const Covergroups: ModuleDefinition<Record<string, never>> = {
	__celox_module: true,
	name: "Top",
	sources: [{ path: "Top.sv", content: SV }],
	ports: {},
	events: [],
};

const Counter: ModuleDefinition<{ readonly cnt: bigint }> = {
	__celox_module: true,
	name: "Top",
	sources: [
		{
			path: "Top.veryl",
			content: `
module Top (
    clk: input clock,
    cnt: output logic<8>,
) {
    var r: logic<8>;
    always_ff (clk) {
        r = r + 1;
    }
    assign cnt = r;
}
`,
		},
	],
	ports: {
		clk: { direction: "input", type: "clock", width: 1 },
		cnt: { direction: "output", type: "logic", width: 8 },
	},
	events: ["clk"],
};

let live: Simulation<unknown>[] = [];

function simulation<P>(module: ModuleDefinition<P>): Simulation<P> {
	const sim = Simulation.create(module, {
		__nativeCreate: createSimulationBridge(loadNativeAddon()),
	});
	live.push(sim as Simulation<unknown>);
	return sim;
}

afterEach(() => {
	for (const sim of live) sim.dispose();
	live = [];
});

const bins = (item: CoverItemReport | undefined) =>
	item?.bins.map((bin) => [bin.name, bin.kind, bin.hits, bin.covered]);

describe("covergroup coverage through the addon", () => {
	test("coverage() reports types, instances, crosses and illegal bins", () => {
		const sim = simulation(Covergroups);
		const before = sim.coverage();
		expect(before.covergroups.map((group) => group.name)).toEqual(["Top.cg"]);
		expect(before.covergroups[0]!.instances.map((i) => i.samples)).toEqual([
			0, 0,
		]);

		sim.runUntil(10);
		const report = sim.coverage();
		expect(report.coverage).toBe(50);
		const [group] = report.covergroups;
		expect(group).toMatchObject({
			name: "Top.cg",
			mergeInstances: false,
			covered: 7,
			total: 16,
		});
		expect(group!.items.map((item) => [item.name, item.kind])).toEqual([
			["cp", "coverpoint"],
			["cw", "coverpoint"],
			["dv", "coverpoint"],
			["x", "cross"],
		]);
		// A bin of each sampled value, by the instances that sampled them.
		expect(bins(group!.items[2])).toEqual([
			["d[0]", "default", 1, true],
			["d[1]", "default", 1, true],
			["d[3]", "default", 1, true],
		]);
		expect(group!.items[2]).toMatchObject({ covered: 0, total: 0 });
		const cross = group!.items[3];
		expect(cross!.coverpoints).toEqual(["cp", "cw"]);
		expect(bins(cross)).toEqual([
			["<lo,auto[1]>", "bins", 1, true],
			["<hi,auto[0]>", "bins", 1, true],
		]);
		expect(cross!.omittedBins).toBe(2);
		expect(bins(group!.items[0])).toEqual([
			["lo", "bins", 1, true],
			["hi", "bins", 1, true],
			["bad", "illegal", 1, true],
		]);
		expect(
			group!.instances.map((instance) => [
				instance.name,
				instance.samples,
				instance.live,
				instance.collecting,
			]),
		).toEqual([
			["Top.cg#0", 2, true, true],
			["Top.cg#1", 1, true, true],
		]);
		expect(bins(group!.instances[1]!.items[0])).toEqual([
			["lo", "bins", 0, false],
			["hi", "bins", 0, false],
			["bad", "illegal", 1, true],
		]);
		// The illegal bin hit is an error report, which the run drains.
		const errors = sim
			.drainRuntimeEvents()
			.filter((event): event is Report => event.kind === "report");
		expect(errors.map((event) => event.severity)).toEqual(["error"]);
		expect(new TextDecoder().decode(errors[0]!.message)).toContain(
			"illegal_bins `bad` of coverpoint `cp`",
		);
		// Reading the report changes nothing.
		expect(sim.coverage()).toEqual(report);
	});

	test("the event-based Simulator exposes coverage() and coverageDatabase()", () => {
		const sim = Simulator.create(
			{
				__celox_module: true as const,
				name: "Top",
				sources: [
					{
						path: "Top.sv",
						content: `module Top(input bit clk, input bit [1:0] v);
							covergroup cg;
								cp: coverpoint v { bins lo = {0, 1}; bins hi = {2, 3}; }
							endgroup
							cg c;
							always @(posedge clk) begin
								if (c == null) c = new;
								c.sample();
							end
						endmodule`,
					},
				],
				ports: {
					clk: { direction: "input", type: "clock", width: 1 },
					v: { direction: "input", type: "logic", width: 2 },
				},
				events: ["clk"],
			} as ModuleDefinition<{ clk: number; v: bigint }>,
			{ __nativeCreate: createSimulatorBridge(loadNativeAddon()) },
		);
		sim.dut.v = 0n;
		sim.tick(sim.event("clk"));
		expect(sim.coverage().coverage).toBe(50);
		const db1 = sim.coverageDatabase();
		expect(db1.formatVersion).toBe(1);
		expect(db1.covergroups).toHaveLength(1);
		sim.dispose();
	});

	test("coverage database save, load, merge, report, and diff work across runs", () => {
		const dir = mkdtempSync(join(tmpdir(), "celox-covdb-"));
		try {
			const makeMod = (
				val: number,
			): ModuleDefinition<Record<string, never>> => ({
				__celox_module: true,
				name: "Top",
				sources: [
					{
						path: "Top.sv",
						content: `\`timescale 1ns/1ns
module Top;
	bit [1:0] v;
	covergroup cg;
		cp: coverpoint v { bins lo = {0, 1}; bins hi = {2, 3}; }
	endgroup
	cg c = new;
	initial begin
		v = ${val};
		c.sample();
	end
endmodule`,
					},
				],
				ports: {},
				events: [],
			});

			const db1Path = join(dir, "run1.covdb.json");
			const sim1 = simulation(makeMod(0));
			sim1.runUntil(1);
			sim1.saveCoverageDb(db1Path);
			const db1 = sim1.coverageDatabase();
			expect(typeof db1.covergroups[0]!.key).toBe("string");
			expect(coverageDatabaseToReport(db1).coverage).toBe(50);

			const sim2 = simulation(makeMod(2));
			sim2.runUntil(1);
			const db2 = sim2.coverageDatabase();
			expect(db2.covergroups[0]!.key).toBe(db1.covergroups[0]!.key);
			expect(sim2.coverage().coverage).toBe(50);

			// Load DB1 from JS object into sim2 -> exact 64-bit key matches live type
			const sim3 = simulation(makeMod(2));
			sim3.runUntil(1);
			sim3.loadCoverageDatabase(db1);
			expect(sim3.coverage().covergroups).toHaveLength(1);
			expect(sim3.coverage().coverage).toBe(100);
			sim3.dispose();

			// Load DB1 from disk into sim2 -> merged type coverage becomes 100%
			sim2.loadCoverageDb(db1Path);
			expect(sim2.coverage().covergroups).toHaveLength(1);
			expect(sim2.coverage().coverage).toBe(100);

			// Standalone merge and diff
			const merged = mergeCoverageDatabases([db1, db2]);
			expect(merged.covergroups).toHaveLength(1);
			expect(coverageDatabaseToReport(merged).coverage).toBe(100);
			const diff = diffCoverageDatabases(db1, merged);
			expect(diff.baseCoverage).toBe(50);
			expect(diff.headCoverage).toBe(100);
			expect(diff.delta).toBe(50);
			expect(diff.covergroups[0]!.items[0]!.newlyCovered).toEqual(["hi"]);
			expect(diff.covergroups[0]!.items[0]!.newlyUncovered).toEqual([]);
			sim1.dispose();
			sim2.dispose();
		} finally {
			rmSync(dir, { recursive: true, force: true });
		}
	});

	test("a Veryl design has an empty report", () => {
		const sim = simulation(Counter);
		sim.addClock("clk", { period: 10 });
		sim.runUntil(100);
		expect(sim.coverage()).toEqual({ coverage: 100, covergroups: [] });
	});

	test("a disposed handle refuses the report", () => {
		const addon = loadNativeAddon();
		const raw = new addon.NativeSimulationHandle!(
			[{ path: "Top.sv", content: SV }],
			"Top",
		);
		expect(JSON.parse(raw.coverageJson!()).covergroups).toHaveLength(1);
		raw.dispose();
		expect(() => raw.coverageJson!()).toThrow("Simulation has been disposed");
		const sim = simulation(Covergroups);
		sim.dispose();
		expect(() => sim.coverage()).toThrow("Simulation has been disposed");
	});
});
