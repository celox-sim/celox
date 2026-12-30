import { expect, test } from "vitest";
import {
	formatFourStateVal,
	formatSignalValue,
	generateVcdText,
} from "../src/waveform-viewer";

test("downloaded Veryl waveforms use picosecond simulation ticks", () => {
	const text = generateVcdText({
		signals: [{ name: "y", width: 1 }],
		snapshots: [{ timestamp: 123, values: [1n] }],
	});
	expect(text).toContain("$timescale 1ps $end");
	expect(text).toContain("#123\n");
});

test("generateVcdText encodes 4-state X/Z bits and custom timescale", () => {
	const text = generateVcdText({
		timescale: "1ns",
		signals: [
			{ name: "s", width: 1 },
			{ name: "bus", width: 4 },
		],
		snapshots: [
			{ timestamp: 0, values: [1n, 0b1010n], masks: [1n, 0b1100n] },
			{ timestamp: 5, values: [0n, 0b0101n], masks: [1n, 0n] },
		],
	});
	expect(text).toContain("$timescale 1ns $end");
	expect(text).toContain("x!");
	expect(text).toContain("bxz10 \"");
	expect(text).toContain("#5\nz!\nb101 \"");
});

test("formatFourStateVal renders 0/1/X/Z across hex, dec, oct, and bin", () => {
	expect(formatFourStateVal(0n, 0n, 1, "bin")).toBe("0");
	expect(formatFourStateVal(1n, 0n, 1, "bin")).toBe("1");
	expect(formatFourStateVal(1n, 1n, 1, "bin")).toBe("X");
	expect(formatFourStateVal(0n, 1n, 1, "bin")).toBe("Z");

	// 8-bit all X
	expect(formatFourStateVal(0xffn, 0xffn, 8, "dec")).toBe("X");
	expect(formatFourStateVal(0xffn, 0xffn, 8, "hex")).toBe("0xXX");
	// 8-bit all Z
	expect(formatFourStateVal(0n, 0xffn, 8, "dec")).toBe("Z");
	expect(formatFourStateVal(0n, 0xffn, 8, "hex")).toBe("0xZZ");
	// Mixed upper nibble 0x5, lower nibble X/Z
	expect(formatFourStateVal(0x5an, 0x0fn, 8, "hex")).toBe("0x5X");
	expect(formatFourStateVal(0x50n, 0x0fn, 8, "hex")).toBe("0x5Z");
	expect(formatFourStateVal(0x50n, 0x0fn, 8, "bin")).toBe("0b0101zzzz");
	expect(formatFourStateVal(0x50n, 0x0fn, 8, "dec")).toBe("0x5Z");
	expect(formatFourStateVal(0b101_000n, 0b000_111n, 6, "oct")).toBe("0o5Z");

	expect(
		formatSignalValue(
			{ name: "msg", width: 0, kind: "string" },
			{ timestamp: 0, values: [0n], strings: ["ok"] },
			0,
			"hex",
		),
	).toBe('"ok"');
});
