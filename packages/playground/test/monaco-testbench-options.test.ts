import { describe, expect, test } from "vitest";

import {
	buildMonacoTestbenchCompilerOptions,
	MONACO_TESTBENCH_LIBS,
} from "../src/monaco-testbench-options";

describe("buildMonacoTestbenchCompilerOptions", () => {
	test("pins libs needed for bigint-aware diagnostics", () => {
		const options = buildMonacoTestbenchCompilerOptions({
			ScriptTarget: { ES2022: "target-es2022" },
			ModuleKind: { ES2022: "module-es2022" },
			ModuleResolutionKind: { Bundler: "resolution-bundler" },
		} as never);

		expect(options.target).toBe("target-es2022");
		expect(options.module).toBe("module-es2022");
		expect(options.moduleResolution).toBe("resolution-bundler");
		expect(options.lib).toEqual([...MONACO_TESTBENCH_LIBS]);
		expect(options.lib).toContain("lib.es2022.d.ts");
		expect(options.lib).toContain("lib.es2020.bigint.d.ts");
		expect(options.rootDirs).toEqual([
			"file:///src",
			"file:///test",
			"file:///.celox/src",
		]);
	});

	test("falls back to Monaco runtime enums that predate ES2022/Bundler", () => {
		const options = buildMonacoTestbenchCompilerOptions({
			ScriptTarget: { ES2020: "target-es2020" },
			ModuleKind: { ESNext: "module-esnext" },
			ModuleResolutionKind: { NodeJs: "resolution-nodejs" },
		} as never);

		expect(options.target).toBe("target-es2020");
		expect(options.module).toBe("module-esnext");
		expect(options.moduleResolution).toBe("resolution-nodejs");
	});

	test("keeps celox declaration paths resolvable for Monaco", () => {
		const options = buildMonacoTestbenchCompilerOptions({
			ScriptTarget: { ES2022: 1 },
			ModuleKind: { ES2022: 2 },
			ModuleResolutionKind: { Bundler: 3 },
		} as never);

		expect(options.paths?.["@celox-sim/celox"]).toEqual([
			"file:///node_modules/@celox-sim/celox/index.d.ts",
		]);
		expect(options.paths?.["@celox-sim/celox/*"]).toEqual([
			"file:///node_modules/@celox-sim/celox/*.d.ts",
			"file:///node_modules/@celox-sim/celox/dist/*.d.ts",
		]);
	});

	test("every configured lib resolves inside Monaco's bundled libFileMap with zero async/bigint diagnostics", async () => {
		const { createRequire } = await import("node:module");
		const { join } = await import("node:path");
		const { pathToFileURL } = await import("node:url");
		const req = createRequire(import.meta.url);
		const monacoRoot = req
			.resolve("monaco-editor")
			.replace(/[\\/](?:min|esm)[\\/].*$/, "");
		const tsLibDir = join(
			monacoRoot,
			"esm/vs/languages/features/typescript/lib",
		);
		const { libFileMap } = (await import(
			pathToFileURL(join(tsLibDir, "lib.js")).href
		)) as {
			libFileMap: Record<string, string>;
		};
		const { typescript: ts } = (await import(
			pathToFileURL(join(tsLibDir, "typescriptServices.js")).href
		)) as { typescript: any };

		for (const lib of MONACO_TESTBENCH_LIBS) {
			expect(
				Object.hasOwn(libFileMap, lib),
				`Missing Monaco lib entry: ${lib}`,
			).toBe(true);
		}

		const options = buildMonacoTestbenchCompilerOptions({
			ScriptTarget: ts.ScriptTarget,
			ModuleKind: ts.ModuleKind,
			ModuleResolutionKind: ts.ModuleResolutionKind,
		} as never);

		const files: Record<string, string> = {
			"file:///test/sv_tb_veryl.test.ts": `
				declare const TimedTestbench: {
					run(top: string): Promise<{ passed: boolean; signals: Record<string, string> }>;
				};
				export async function runCheck(): Promise<bigint> {
					const result = await TimedTestbench.run("Tb");
					const seen = new Map<string, bigint>([["ok", result.passed ? 100n : 0n]]);
					return seen.get("ok") ?? 0n;
				}
			`,
		};

		const host = {
			getCompilationSettings: () => options as never,
			getScriptFileNames: () => Object.keys(files),
			getScriptVersion: () => "1",
			getScriptSnapshot: (fileName: string) => {
				const content = files[fileName] ?? libFileMap[fileName];
				return content !== undefined
					? ts.ScriptSnapshot.fromString(content)
					: undefined;
			},
			getCurrentDirectory: () => "",
			getDefaultLibFileName: () => "lib.es2022.d.ts",
			fileExists: (fileName: string) =>
				Object.hasOwn(files, fileName) || Object.hasOwn(libFileMap, fileName),
			readFile: (fileName: string) => files[fileName] ?? libFileMap[fileName],
		};

		const service = ts.createLanguageService(host as never);
		const diagnostics = [
			...service.getSyntacticDiagnostics("file:///test/sv_tb_veryl.test.ts"),
			...service.getSemanticDiagnostics("file:///test/sv_tb_veryl.test.ts"),
		];
		expect(
			diagnostics.map(
				(d: any) =>
					`TS${d.code}: ${ts.flattenDiagnosticMessageText(d.messageText, "\n")}`,
			),
		).toEqual([]);
	});
});
