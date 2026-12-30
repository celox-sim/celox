import { describe, expect, it } from "vitest";
import {
	createShareLoadController,
	decodeShareHash,
	encodeShareHash,
	extractExampleParam,
	isSafeWorkspacePath,
	type PlaygroundShareState,
	resolveSharedRunTarget,
	SHARE_HASH_PREFIX,
} from "../src/share.js";

describe("playground URL sharing", () => {
	it("round-trips a multi-file workspace with UTF-8 content", async () => {
		const state: PlaygroundShareState = {
			v: 1,
			files: {
				"Veryl.toml": '[project]\nname = "demo"\n',
				"src/Counter.sv":
					"// 日本語コメント\nmodule Counter(input logic clk, output logic [7:0] q);\nendmodule\n",
				"test/counter.test.ts":
					'import { describe, it, expect } from "vitest";\n',
			},
			active: "src/Counter.sv",
			target: "test/counter.test.ts",
			args: '--grep "counts"',
		};

		const hash = await encodeShareHash(state);
		expect(hash.startsWith(SHARE_HASH_PREFIX)).toBe(true);

		const decoded = await decodeShareHash(hash);
		expect(decoded).toEqual(state);
	});

	it("decodes uncompressed u. payloads without requiring CompressionStream", async () => {
		const state: PlaygroundShareState = {
			v: 1,
			files: { "src/Top.sv": "module Top; endmodule\n" },
			active: "src/Top.sv",
		};
		const json = JSON.stringify(state);
		const b64 = Buffer.from(json, "utf8").toString("base64url");
		const decoded = await decodeShareHash(`#share=u.${b64}`);
		expect(decoded).toEqual(state);
	});

	it("returns null for non-share or malformed hashes", async () => {
		expect(await decodeShareHash("")).toBeNull();
		expect(await decodeShareHash("#section")).toBeNull();
		expect(await decodeShareHash("#share=x.abc")).toBeNull();
		expect(await decodeShareHash("#share=z.not-valid-deflate")).toBeNull();
		expect(
			await decodeShareHash(
				`#share=u.${Buffer.from(JSON.stringify({ v: 2, files: {} })).toString("base64url")}`,
			),
		).toBeNull();
	});

	it("rejects unsafe workspace paths", async () => {
		expect(isSafeWorkspacePath("src/Adder.veryl")).toBe(true);
		expect(isSafeWorkspacePath("/etc/passwd")).toBe(false);
		expect(isSafeWorkspacePath("../escape.sv")).toBe(false);
		expect(isSafeWorkspacePath("src\\win.sv")).toBe(false);

		const malicious = Buffer.from(
			JSON.stringify({ v: 1, files: { "../evil.sv": "module X; endmodule" } }),
		).toString("base64url");
		expect(await decodeShareHash(`#share=u.${malicious}`)).toBeNull();
	});

	it("extracts valid ?example= query parameters and ignores unknown ones", () => {
		const available = new Set(["adder", "sv_counter_vcd"]);
		expect(extractExampleParam("?example=sv_counter_vcd", available)).toBe(
			"sv_counter_vcd",
		);
		expect(extractExampleParam("?foo=1&example=adder", available)).toBe(
			"adder",
		);
		expect(extractExampleParam("?example=unknown", available)).toBeNull();
		expect(extractExampleParam("", available)).toBeNull();
	});

	it("resets run target to '*' when shared state omits it or names an unavailable test", () => {
		const options = ["*", "test/adder.test.ts", "test/extra.test.ts"];
		expect(resolveSharedRunTarget(undefined, options)).toBe("*");
		expect(resolveSharedRunTarget("", options)).toBe("*");
		expect(resolveSharedRunTarget("test/missing.test.ts", options)).toBe("*");
		expect(resolveSharedRunTarget("test/extra.test.ts", options)).toBe(
			"test/extra.test.ts",
		);
	});

	it("falls back to the first SV testbench target when no Vitest target exists", () => {
		const options = ["sv:CounterTb", "sv:Counter"];
		expect(resolveSharedRunTarget(undefined, options)).toBe("sv:CounterTb");
		expect(resolveSharedRunTarget("sv:Missing", options)).toBe("sv:CounterTb");
		expect(resolveSharedRunTarget("sv:Counter", options)).toBe("sv:Counter");
	});

	it("discards an earlier compressed share when a newer share finishes first", async () => {
		const stateA: PlaygroundShareState = {
			v: 1,
			files: {
				"src/A.sv": `// ${"A".repeat(400)}\nmodule A; endmodule\n`,
			},
			active: "src/A.sv",
		};
		const stateB: PlaygroundShareState = {
			v: 1,
			files: { "src/B.sv": "module B; endmodule\n" },
			active: "src/B.sv",
		};
		const compressedA = await encodeShareHash(stateA);
		expect(compressedA.startsWith("#share=z.")).toBe(true);
		const uncompressedB = `#share=u.${Buffer.from(JSON.stringify(stateB), "utf8").toString("base64url")}`;

		const controller = createShareLoadController();
		const applied: PlaygroundShareState[] = [];
		const invalidCalls: number[] = [];

		const loadA = controller.loadHash(compressedA, {
			onApply: (s) => applied.push(s),
			onInvalid: () => invalidCalls.push(1),
		});
		const loadB = controller.loadHash(uncompressedB, {
			onApply: (s) => applied.push(s),
			onInvalid: () => invalidCalls.push(2),
		});

		const [resA, resB] = await Promise.all([loadA, loadB]);
		expect(resA).toBe(false);
		expect(resB).toBe(true);
		expect(applied).toEqual([stateB]);
		expect(invalidCalls).toEqual([]);
	});

	it("cancels pending share loads when invalidated by example selection or non-share navigation", async () => {
		const stateA: PlaygroundShareState = {
			v: 1,
			files: {
				"src/A.sv": `// ${"A".repeat(400)}\nmodule A; endmodule\n`,
			},
		};
		const compressedA = await encodeShareHash(stateA);
		const controller = createShareLoadController();
		const applied: PlaygroundShareState[] = [];

		const pending1 = controller.loadHash(compressedA, {
			onApply: (s) => applied.push(s),
		});
		controller.invalidate();
		expect(await pending1).toBe(false);
		expect(applied).toEqual([]);

		const pending2 = controller.loadHash(compressedA, {
			onApply: (s) => applied.push(s),
		});
		expect(
			await controller.loadHash("", { onApply: (s) => applied.push(s) }),
		).toBe(false);
		expect(await pending2).toBe(false);
		expect(applied).toEqual([]);
	});
});
