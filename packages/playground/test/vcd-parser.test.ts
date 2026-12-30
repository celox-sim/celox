import { describe, expect, it } from "vitest";
import {
	decodeVcdVector,
	parseVcdText,
	unescapeVcdString,
} from "../src/vcd-parser.js";
import {
	generateVcdText,
	sampleTraceAt,
	traceEndTime,
	traceHasData,
} from "../src/waveform-viewer.js";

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
		expect(traceHasData(trace)).toBe(true);
		expect(trace.timescale).toBe("1ns");
		expect(trace.truncated).toBeUndefined();
		expect(trace.rawVcd).toBe(vcd);
		expect(traceEndTime(trace)).toBe(20);
		expect(trace.signals).toEqual([
			{ name: "clk", width: 1 },
			{ name: "uninit_sig", width: 8 },
			{ name: "hi_z", width: 1 },
			{ name: "dut.count", width: 8 },
		]);
		// Sparse tracks: uninit_sig and hi_z only changed at #0 (1 entry each!)
		expect(trace.tracks?.[0].timestamps).toEqual([0, 5, 10, 15]);
		expect(trace.tracks?.[1].timestamps).toEqual([0]);
		expect(trace.tracks?.[2].timestamps).toEqual([0]);
		expect(trace.tracks?.[3].timestamps).toEqual([0, 5, 15]);

		// Initial values at t=0
		expect(sampleTraceAt(trace, 0, 0)).toEqual({ value: 0n, mask: 0n });
		expect(sampleTraceAt(trace, 1, 0)).toEqual({ value: 255n, mask: 255n });
		expect(sampleTraceAt(trace, 2, 0)).toEqual({ value: 0n, mask: 1n });
		expect(sampleTraceAt(trace, 3, 0)).toEqual({ value: 0n, mask: 0n });

		// At t=15 and steady final t=20: clk=1, count=2
		expect(sampleTraceAt(trace, 0, 15)).toEqual({ value: 1n, mask: 0n });
		expect(sampleTraceAt(trace, 3, 15)).toEqual({ value: 2n, mask: 0n });
		expect(sampleTraceAt(trace, 0, 20)).toEqual({ value: 1n, mask: 0n });
		expect(sampleTraceAt(trace, 3, 20)).toEqual({ value: 2n, mask: 0n });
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
		expect(sampleTraceAt(trace, 0, 0)).toEqual({ value: 0b101010n, mask: 0n });
		expect(sampleTraceAt(trace, 1, 0)).toEqual({ value: 0b0101n, mask: 0n });
		// 2-state signals do not allocate masks arrays
		expect(trace.tracks?.[0].masks).toBeUndefined();
		expect(trace.tracks?.[1].masks).toBeUndefined();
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
		expect(sampleTraceAt(trace, 0, 0)?.string).toBe("");
		expect(sampleTraceAt(trace, 1, 0)?.string).toBe("1.25");
		expect(sampleTraceAt(trace, 2, 0)?.value).toBe(0n);
		expect(sampleTraceAt(trace, 3, 0)?.value).toBe(0n);
		expect(sampleTraceAt(trace, 0, 5)?.string).toBe("hello world\\ok");
		expect(sampleTraceAt(trace, 1, 5)?.string).toBe("2.5");
		expect(sampleTraceAt(trace, 2, 5)?.value).toBe(1n);
		expect(sampleTraceAt(trace, 3, 5)?.value).toBe(1n);
	});

	it("keeps memory O(changes) for many idle signals and enforces maxTransitions cap", () => {
		// 1,000 signals where only 1 signal toggles 10,000 times
		const lines: string[] = [
			"$timescale 1ns $end",
			"$scope module Big $end",
		];
		const idFor = (n: number): string => {
			let id = "";
			let num = n;
			do {
				id = String.fromCharCode((num % 94) + 33) + id;
				num = Math.floor(num / 94) - 1;
			} while (num >= 0);
			return id;
		};
		for (let s = 0; s < 1000; s++) {
			lines.push(`$var wire 1 ${idFor(s)} s${s} $end`);
		}
		lines.push("$upscope $end", "$enddefinitions $end", "#0");
		for (let s = 0; s < 1000; s++) {
			lines.push(`0${idFor(s)}`);
		}
		for (let t = 1; t <= 10_000; t++) {
			lines.push(`#${t}`, `${t & 1}${idFor(0)}`);
		}
		const vcd = `${lines.join("\n")}\n`;

		const full = parseVcdText(vcd);
		expect(full.truncated).toBeUndefined();
		expect(full.signals).toHaveLength(1000);
		expect(full.snapshots).toHaveLength(0);
		expect(full.transitionCount).toBe(11_000);
		expect(full.tracks?.[0].timestamps).toHaveLength(10_001);
		expect(full.tracks?.[999].timestamps).toHaveLength(1);
		expect(traceEndTime(full)).toBe(10_000);
		expect(sampleTraceAt(full, 0, 9999)?.value).toBe(1n);
		expect(sampleTraceAt(full, 999, 9999)?.value).toBe(0n);

		// Explicit transition cap stops cleanly and marks truncated
		const capped = parseVcdText(vcd, { maxTransitions: 1500 });
		expect(capped.truncated).toBe(true);
		expect(capped.transitionCount).toBe(1500);
		expect(capped.tracks?.[0].timestamps).toHaveLength(501);
		expect(traceEndTime(capped)).toBe(500);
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
		expect(sampleTraceAt(parsed, 0, 0)).toEqual({ value: 0n, mask: 1n });
		expect(sampleTraceAt(parsed, 1, 0)).toEqual({
			value: 0b1010n,
			mask: 0b1100n,
		});
		expect(sampleTraceAt(parsed, 2, 0)?.string).toBe("init state");
		expect(sampleTraceAt(parsed, 0, 10)).toEqual({ value: 1n, mask: 0n });
		expect(sampleTraceAt(parsed, 1, 10)).toEqual({
			value: 0b0101n,
			mask: 0n,
		});
		expect(sampleTraceAt(parsed, 2, 10)?.string).toBe("done");

		// Re-generating VCD from a sparse track trace also round-trips cleanly
		const regenerated = generateVcdText(parsed);
		const reparsed = parseVcdText(regenerated);
		expect(sampleTraceAt(reparsed, 1, 0)).toEqual({
			value: 0b1010n,
			mask: 0b1100n,
		});
		expect(sampleTraceAt(reparsed, 2, 10)?.string).toBe("done");
	});
});
