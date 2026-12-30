import { describe, expect, it } from "vitest";
import {
	decodeVcdVector,
	parseVcdText,
	unescapeVcdString,
} from "../src/vcd-parser.js";
import { generateVcdText } from "../src/waveform-viewer.js";

describe("vcd-parser", () => {
	it("parses Celox flat-scope VCD with timescale, 4-state X/Z, and common top prefix stripping", () => {
		const vcd = `$date
  2026-12-30 12:00:00
$end
$version
  celox
$end
$timescale 1ns $end
$scope module CounterTb $end
$var wire 1 ! clk $end
$var wire 8 " uninit_sig $end
$var wire 1 # hi_z $end
$upscope $end
$scope module CounterTb.dut $end
$var wire 8 $ count $end
$upscope $end
$enddefinitions $end
$dumpvars
$end
#0
0!
bxxxxxxxx "
z#
b0 $
#0
0!
#5
1!
b1 $
#10
0!
#15
1!
b10 $
#20
`;
		const trace = parseVcdText(vcd);
		expect(trace.timescale).toBe("1ns");
		expect(trace.truncated).toBeUndefined();
		expect(trace.rawVcd).toBe(vcd);
		expect(trace.signals).toEqual([
			{ name: "clk", width: 1 },
			{ name: "uninit_sig", width: 8 },
			{ name: "hi_z", width: 1 },
			{ name: "dut.count", width: 8 },
		]);
		// Coalesced repeated #0 and kept final #20 timestamp
		expect(trace.snapshots.map((s) => s.timestamp)).toEqual([0, 5, 10, 15, 20]);
		// Initial snapshot: clk=0, uninit_sig=8'hxx (val=255,mask=255), hi_z=1'bz (val=0,mask=1), count=0
		expect(trace.snapshots[0].values).toEqual([0n, 255n, 0n, 0n]);
		expect(trace.snapshots[0].masks).toEqual([0n, 255n, 1n, 0n]);
		// At t=15: clk=1, count=2
		expect(trace.snapshots[3].values).toEqual([1n, 255n, 0n, 2n]);
		expect(trace.snapshots[3].masks).toEqual([0n, 255n, 1n, 0n]);
		// Final snapshot at t=20 preserves steady state
		expect(trace.snapshots[4].values).toEqual([1n, 255n, 0n, 2n]);
	});

	it("preserves full scope paths when multiple top-level scopes exist", () => {
		const vcd = `$timescale 10ps $end
$scope module Pkg $end
$var wire 8 ! magic $end
$upscope $end
$scope module Top $end
$scope module sub $end
$var wire 4 " val [3:0] $end
$upscope $end
$upscope $end
$enddefinitions $end
#0
b101010 !
b101 "
`;
		const trace = parseVcdText(vcd);
		expect(trace.timescale).toBe("10ps");
		expect(trace.signals).toEqual([
			{ name: "Pkg.magic", width: 8 },
			{ name: "Top.sub.val", width: 4 },
		]);
		expect(trace.snapshots).toHaveLength(1);
		expect(trace.snapshots[0].values).toEqual([0b101010n, 0b0101n]);
		expect(trace.snapshots[0].masks).toBeUndefined();
	});

	it("follows IEEE 1800-2023 vector left-extension rules for 0, 1, x, z", () => {
		// 1 left-extends with 0, NOT 1
		expect(decodeVcdVector("101", 8)).toEqual([0b00000101n, 0n]);
		// x left-extends with x
		expect(decodeVcdVector("x1", 4)).toEqual([0b1111n, 0b1110n]);
		// z left-extends with z
		expect(decodeVcdVector("z10", 4)).toEqual([0b0010n, 0b1100n]);
		// Wider vector truncates from MSB
		expect(decodeVcdVector("110101", 4)).toEqual([0b0101n, 0n]);
	});

	it("decodes GTKWave/Celox string records, real values, aliases, and truncation comments", () => {
		const vcd = `$timescale 1 ns $end
$scope module Tb $end
$var string 0 ! label $end
$var real 64 " voltage $end
$var wire 1 # a $end
$var wire 1 # a_alias $end
$upscope $end
$enddefinitions $end
#0
s !
r1.25 "
0#
#5
shello\\040world\\\\ok !
r2.5 "
1#
$comment VCD dump limit reached $end
`;
		const trace = parseVcdText(vcd);
		expect(trace.timescale).toBe("1ns");
		expect(trace.truncated).toBe(true);
		expect(trace.signals).toEqual([
			{ name: "label", width: 0, kind: "string" },
			{ name: "voltage", width: 64, kind: "real" },
			{ name: "a", width: 1 },
			{ name: "a_alias", width: 1 },
		]);
		expect(trace.snapshots).toHaveLength(2);
		expect(trace.snapshots[0].strings).toEqual(["", "1.25", undefined, undefined]);
		expect(trace.snapshots[0].values).toEqual([0n, 0n, 0n, 0n]);
		expect(trace.snapshots[1].strings).toEqual([
			"hello world\\ok",
			"2.5",
			undefined,
			undefined,
		]);
		expect(trace.snapshots[1].values).toEqual([0n, 0n, 1n, 1n]);
	});

	it("unescapes octal and C escape sequences in VCD strings", () => {
		expect(unescapeVcdString("plain")).toBe("plain");
		expect(unescapeVcdString("a\\040b\\012c\\\\d")).toBe("a b\nc\\d");
		expect(unescapeVcdString("")).toBe("");
	});

	it("round-trips 4-state VCD through generateVcdText and parseVcdText", () => {
		const generated = generateVcdText({
			timescale: "1ns",
			signals: [
				{ name: "clk", width: 1 },
				{ name: "bus", width: 4 },
				{ name: "msg", width: 0, kind: "string" },
			],
			snapshots: [
				{
					timestamp: 0,
					values: [0n, 0b1010n, 0n],
					masks: [1n, 0b1100n, 0n],
					strings: [undefined, undefined, "init state"],
				},
				{
					timestamp: 10,
					values: [1n, 0b0101n, 0n],
					masks: [0n, 0n, 0n],
					strings: [undefined, undefined, "done"],
				},
			],
		});
		const parsed = parseVcdText(generated);
		expect(parsed.timescale).toBe("1ns");
		expect(parsed.signals).toEqual([
			{ name: "clk", width: 1 },
			{ name: "bus", width: 4 },
			{ name: "msg", width: 0, kind: "string" },
		]);
		expect(parsed.snapshots).toHaveLength(2);
		expect(parsed.snapshots[0].values).toEqual([0n, 0b1010n, 0n]);
		expect(parsed.snapshots[0].masks).toEqual([1n, 0b1100n, 0n]);
		expect(parsed.snapshots[0].strings).toEqual([
			undefined,
			undefined,
			"init state",
		]);
		expect(parsed.snapshots[1].values).toEqual([1n, 0b0101n, 0n]);
		expect(parsed.snapshots[1].masks).toEqual([0n, 0n, 0n]);
		expect(parsed.snapshots[1].strings).toEqual([undefined, undefined, "done"]);
	});
});
