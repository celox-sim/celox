import { describe, expect, it } from "vitest";
import {
	decodeShareHash,
	encodeShareHash,
	extractExampleParam,
	isSafeWorkspacePath,
	type PlaygroundShareState,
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
});
