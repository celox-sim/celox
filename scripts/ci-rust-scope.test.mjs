import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  CELOX_CLI_UNIT_TARGETS,
  readWorkspace,
  rustTestScope,
  VARIANT_CRATES,
  VARIANTS,
  VTEST_UNNARROWED,
} from "./ci-rust-scope.mjs";
import { cargoCommands } from "./run-ci-rust-scope.mjs";

// A small workspace in the shape of the real one: celox over a backend, a
// frontend and a shared library, with a consumer above it.
const workspace = [
  { name: "lib", dir: "crates/lib", dependencies: [], tests: [] },
  {
    name: "celox-backend-x86",
    dir: "crates/celox-backend-x86",
    dependencies: ["lib"],
    tests: [],
  },
  {
    name: "celox-frontend-sv",
    dir: "crates/celox-frontend-sv",
    dependencies: ["lib"],
    tests: [],
  },
  {
    name: "celox",
    dir: "crates/celox",
    dependencies: ["lib", "celox-backend-x86", "celox-frontend-sv"],
    tests: ["flip_flop", "systemverilog"],
  },
  {
    name: "consumer",
    dir: "crates/consumer",
    dependencies: ["celox"],
    tests: ["e2e"],
  },
  { name: "aplite", dir: "crates/aplite", dependencies: [], tests: [] },
];

const PLAIN = `not test(/::(${VARIANTS.join("|")})$/)`;

test("a library change runs the library and everything that depends on it", () => {
  const scope = rustTestScope(["crates/lib/src/lib.rs"], workspace);
  assert.deepEqual(scope.packages, [
    "celox",
    "celox-backend-x86",
    "celox-frontend-sv",
    "consumer",
    "lib",
  ]);
  assert.equal(
    scope.filter,
    "package(celox) | package(celox-backend-x86) | package(celox-frontend-sv) | package(consumer) | package(lib)",
  );
});

test("a backend change runs only its variant of celox's integration tests", () => {
  const scope = rustTestScope(
    ["crates/celox-backend-x86/src/emit.rs"],
    workspace,
  );
  assert.equal(
    scope.filter,
    `package(celox-backend-x86) | package(consumer) | (package(celox) & (test(/::(native|native_parallel|tiered)$/) | ${PLAIN}))`,
  );
});

test("a frontend change also runs its own test binary", () => {
  const scope = rustTestScope(
    ["crates/celox-frontend-sv/src/lowering.rs"],
    workspace,
  );
  assert.equal(
    scope.filter,
    `package(celox-frontend-sv) | package(consumer) | (package(celox) & (test(/::(sv)$/) | ${PLAIN} | binary_id(celox::systemverilog)))`,
  );
});

test("narrowing stops when another seed reaches celox", () => {
  const scope = rustTestScope(
    ["crates/celox-backend-x86/src/emit.rs", "crates/celox/src/lib.rs"],
    workspace,
  );
  assert.ok(scope.filter.split(" | ").includes("package(celox)"), scope.filter);
});

test("a test file change runs only that binary and nothing downstream", () => {
  assert.deepEqual(rustTestScope(["crates/celox/tests/flip_flop.rs"], workspace), {
    full: false,
    packages: ["celox"],
    features: ["celox/cranelift", "celox/wasm-runtime", "celox/wasm-component"],
    filter: "binary_id(celox::flip_flop)",
    vtest: null,
    targets: ["flip_flop"],
    builds: [{ packages: ["celox"], targets: ["flip_flop"], features: ["celox/cranelift", "celox/wasm-runtime", "celox/wasm-component"] }],
    libraries: [],
    libraryFeatures: [],
  });
  assert.equal(
    rustTestScope(
      ["crates/celox/tests/frontends/systemverilog/operators.rs"],
      workspace,
    ).filter,
    "binary_id(celox::systemverilog)",
  );
  // Shared test helpers belong to every binary of the package.
  assert.equal(
    rustTestScope(["crates/celox/tests/test_utils/mod.rs"], workspace).filter,
    "package(celox)",
  );
});

test("features are passed only to packages that can see them", () => {
  const scope = rustTestScope(["crates/aplite/src/lib.rs"], workspace);
  assert.deepEqual(scope.features, []);
  assert.equal(scope.filter, "package(aplite)");
});

test("changes outside the workspace graph run every test", () => {
  for (const path of [
    "Cargo.lock",
    "crates/celox/Cargo.toml",
    "crates/celox/tests/fixtures/custom/Cargo.lock",
    "Cargo.toml",
    "testdata/verilator/adder.sv",
    "rust-toolchain.toml",
    ".config/nextest.toml",
  ]) {
    assert.deepEqual(rustTestScope([path], workspace), { full: true }, path);
  }
});

test("files Rust tests never read select no tests", () => {
  const scope = rustTestScope(
    ["docs/guide/systemverilog.md", "packages/celox/src/index.ts"],
    workspace,
  );
  assert.deepEqual(scope.packages, []);
  assert.equal(scope.filter, "");
});

const root = fileURLToPath(new URL("../", import.meta.url));

test("the variant suffixes are the tests the backend macros generate", () => {
  const generated = new Set();
  for (const file of [
    "crates/celox/tests/test_utils/mod.rs",
    "crates/celox/tests/systemverilog.rs",
  ]) {
    const text = readFileSync(`${root}${file}`, "utf8");
    // Only the macros' functions sit this deep; plain tests start a line.
    for (const match of text.matchAll(/^ {12,}fn (\w+)\(\) \{$/gm)) {
      generated.add(match[1]);
    }
  }
  assert.deepEqual([...generated].sort(), [...VARIANTS].sort());
});

test("variant crates reach celox only through crates of the same variant", () => {
  const packages = readWorkspace(root);
  const byName = new Map(packages.map((pkg) => [pkg.name, pkg]));
  const celoxDeps = new Set(byName.get("celox").libraryDependencies);
  for (const [name, scope] of VARIANT_CRATES) {
    assert.ok(byName.has(name), name);
    // Every workspace crate that depends on it and that celox also depends
    // on must narrow to the same variants, or celox would miss a variant.
    for (const pkg of packages) {
      if (
        !pkg.libraryDependencies.includes(name) ||
        !celoxDeps.has(pkg.name)
      ) {
        continue;
      }
      assert.deepEqual(VARIANT_CRATES.get(pkg.name)?.variants, scope.variants, `${pkg.name} -> ${name}`);
    }
  }
});


test("test-only changes narrow Cargo compilation as well as nextest execution", () => {
  const scope = rustTestScope([
    "crates/celox/tests/flip_flop.rs",
    "crates/celox/tests/snapshots/flip_flop__optimized.snap",
    "crates/celox/tests/frontends/systemverilog/operators.rs",
  ], workspace);
  assert.deepEqual(scope.targets, ["flip_flop", "systemverilog"]);
  assert.deepEqual(scope.libraries, []);
  assert.deepEqual(rustTestScope([
    "crates/celox/tests/flip_flop.rs", "crates/lib/src/lib.rs",
  ], workspace).targets, []);
  assert.deepEqual(rustTestScope([
    "crates/celox/tests/flip_flop.rs", "crates/consumer/tests/e2e.rs",
  ], workspace).targets, []);
  for (const path of [
    "crates/celox/tests/test_utils/mod.rs",
    "crates/celox/tests/snapshots/unknown__result.snap",
    "crates/celox/tests/fixtures/design.veryl",
  ]) {
    const shared = rustTestScope([path], workspace);
    assert.deepEqual(shared.targets, [], path);
    assert.equal(shared.filter, "package(celox)", path);
  }
});

test("a dev dependency affects consumer tests but not consumer documentation", () => {
  const packages = workspace.map((pkg) => ({
    ...pkg,
    libraryDependencies: pkg.dependencies.filter((name) => name !== "lib"),
  }));
  const scope = rustTestScope(["crates/lib/src/lib.rs"], packages);
  assert.ok(scope.packages.includes("celox"));
  assert.deepEqual(scope.libraries, ["lib"]);
});

test("shared case data selects its group's cases instead of every library consumer", () => {
  const packages = readWorkspace(root);
  const scope = rustTestScope([
    "crates/celox-test-suite/src/veryl/cases/param_override.vtest",
  ], packages);
  assert.equal(scope.full, false);
  assert.deepEqual(scope.libraries, []);
  // No Celox test reads the group by name; the runner runs its cases.
  assert.equal(scope.filter, "package(celox-test-suite)");
  assert.deepEqual(scope.vtest, { select: [{ groups: ["veryl/param_override"] }] });
  assert.ok(!scope.builds.some((build) => build.packages.includes("celox")));
  assert.ok(scope.builds.some((build) => build.packages.includes("celox-test-suite")));
  for (const unrelated of ["celox-napi", "celox-bench"])
    assert.ok(!scope.packages.includes(unrelated), unrelated);

  // An accompanying runtime change must retain every affected consumer.
  const mixed = rustTestScope([
    "crates/celox-test-suite/src/veryl/cases/param_override.vtest",
    "crates/celox/src/lib.rs",
  ], packages);
  assert.ok(mixed.filter.includes("package(celox)"));
  assert.ok(mixed.packages.includes("celox-bench"));
  assert.deepEqual(mixed.builds.find((build) => build.packages.includes("celox")).targets, []);
  assert.deepEqual(mixed.vtest, {});
  // A new group's cases run without a Celox test registering them.
  const unknown = rustTestScope([
    "crates/celox-test-suite/src/veryl/cases/new_unknown.vtest",
  ], packages);
  assert.deepEqual(unknown.vtest, { select: [{ groups: ["veryl/new_unknown"] }] });
  assert.ok(!unknown.filter.includes("package(celox)"));
});

test("Celox changes run the suite cases; Rust test edits do not", () => {
  const packages = readWorkspace(root);
  const vtest = (...files) => rustTestScope(files, packages).vtest;
  assert.deepEqual(vtest("crates/celox/src/lib.rs"), {});
  assert.deepEqual(vtest("crates/celox/examples/vtest-exec.rs"), {});
  assert.deepEqual(vtest("crates/celox/tests/test_utils/suite.rs"), {});
  assert.equal(vtest("crates/celox/tests/hierarchy.rs"), null);
  assert.equal(vtest("crates/celox/tests/frontends/systemverilog/operators.rs"), null);
  // The manifest and the executor's SV adapter are in no Rust test binary.
  const manifest = rustTestScope(["crates/celox/vtest.toml"], packages);
  assert.deepEqual([manifest.vtest, manifest.packages], [{}, []]);
  const adapter = rustTestScope(["crates/celox/tests/frontends/systemverilog/suite.rs"], packages);
  assert.deepEqual([adapter.vtest, adapter.packages], [{ select: [{ groups: ["sv"] }] }, []]);
  // A backend crate narrows the cases to its backends and the unnarrowed ones.
  assert.deepEqual(vtest("crates/celox-backend-x86/src/lib.rs"), {
    select: [{ backends: ["native", "native-parallel", "tiered", ...VTEST_UNNARROWED] }],
  });
});

test("both tiered compilers select the Rust and shared tiered cases", () => {
  const packages = readWorkspace(root);
  for (const compiler of ["x86", "arm64", "cranelift"]) {
    const scope = rustTestScope([`crates/celox-backend-${compiler}/src/lib.rs`], packages);
    assert.match(scope.filter, /\(test\(\/::\([a-z_|]+\|tiered\)\$/);
    assert.ok(scope.vtest.select.some(({ backends }) => backends?.includes("tiered")));
  }
});

test("celox command edits select only the command's tests", () => {
  const packages = readWorkspace(root);
  const cliTests = packages.find((pkg) => pkg.name === "celox").cliTests;
  for (const name of ["basic_vpi", "cocotb_e2e", "run_cli"]) assert.ok(cliTests.includes(name), name);
  assert.ok(!cliTests.includes("flip_flop"));
  for (const [path, unit, selector] of [
    ["crates/celox/src/bin/celox/runner.rs", "bin/celox", "binary_id(celox::bin/celox)"],
    ["crates/celox/src/vpi/callbacks.rs", "lib/vpi", "(binary_id(celox) & test(/^vpi::/))"],
  ]) {
    const scope = rustTestScope([path], packages);
    assert.deepEqual(scope.packages, ["celox"], path);
    assert.deepEqual(scope.libraries, [], path);
    assert.equal(scope.vtest, null, path);
    assert.deepEqual(scope.builds, [{ packages: ["celox"], targets: [...cliTests, unit].sort(), features: scope.features }]);
    assert.ok(scope.filter.split(" | ").includes(selector), scope.filter);
    assert.ok(!scope.filter.includes("package(celox)"), scope.filter);
    const args = cargoCommands("test", scope.builds, scope.filter)[0].join(" ");
    assert.ok(args.includes(CELOX_CLI_UNIT_TARGETS[unit].cargo.join(" ")), args);
    assert.ok(!args.includes(`--test ${unit}`), args);
  }
});

test("SV module and case edits select the referenced module; adapters retain the binary", () => {
  const packages = readWorkspace(root);
  const module = rustTestScope(["crates/celox/tests/frontends/systemverilog/operators.rs"], packages);
  assert.match(module.filter, /binary_id\(celox::systemverilog\) & test\(\/\^\(operators\)::\/\)/);
  assert.deepEqual(module.builds.find((b) => b.packages.includes("celox")).targets, ["systemverilog"]);
  // A case edit runs its group, the modules that read its cases by name and
  // the checks that compile every SystemVerilog case.
  const latch = rustTestScope(["crates/celox-test-suite/src/sv/cases/latch.vtest"], packages);
  assert.match(latch.filter, /binary_id\(celox::systemverilog\) & test\(\/\^\(corpus\|latch\)::\/\)/);
  assert.deepEqual(latch.vtest, { select: [{ groups: ["sv/latch"] }] });
  const scope = rustTestScope([
    "crates/celox/tests/frontends/systemverilog/operators.rs",
    "crates/celox/tests/systemverilog.rs",
  ], packages);
  assert.equal(scope.filter, "binary_id(celox::systemverilog)");
  const both = rustTestScope([
    "crates/celox/tests/frontends/systemverilog/operators.rs",
    "crates/celox/tests/frontends/systemverilog/literals.rs",
  ], packages);
  assert.match(both.filter, /\(literals\|operators\)/);
});

test("multiple packages keep their own Cargo test targets and omit unused adapters", () => {
  const scope = rustTestScope([
    "crates/celox/tests/flip_flop.rs", "crates/consumer/tests/e2e.rs",
  ], workspace);
  assert.deepEqual(scope.builds.map((b) => [b.packages, b.targets]), [
    [["celox"], ["flip_flop"]], [["consumer"], ["e2e"]],
  ]);
  const real = rustTestScope(["crates/celox/tests/param_override.rs"], readWorkspace(root));
  assert.deepEqual(real.features, ["celox/cranelift", "celox/wasm-runtime", "celox/wasm-component"]);
});

test("a shared case does not turn a simultaneous SV fix into every backend", () => {
  const scope = rustTestScope([
    "crates/celox-frontend-sv/src/lowering.rs",
    "crates/celox-sv-analyzer/src/ast.rs",
    "crates/celox-test-suite/src/veryl/cases/param_override.vtest",
  ], readWorkspace(root));
  assert.ok(!scope.filter.startsWith("package(celox) |"), scope.filter);
  assert.ok(scope.filter.includes("test(/::(sv)$/)"), scope.filter);
  assert.ok(scope.filter.includes("binary_id(celox::systemverilog)"), scope.filter);
  assert.deepEqual(scope.vtest, { select: [
    { groups: ["veryl/param_override"] },
    { backends: ["sv", ...VTEST_UNNARROWED] },
    { groups: ["sv"] },
  ] });
});

test("default application builds and tests do not pull optional compilers", () => {
  const tree = execFileSync("cargo", [
    "tree", "--locked", "-e", "normal,build,dev", "--prefix", "none",
  ], { cwd: root, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 });
  assert.doesNotMatch(tree, /^(?:wasmtime|cranelift)(?:-| )/m);
  assert.doesNotMatch(tree, /^(?:celox-backend-cranelift|veryl-simulator) /m);
});


test("local-only reference tests do not request a disabled Cargo target in CI", () => {
  const packages = readWorkspace(root);
  for (const path of [
    "crates/celox/tests/veryl_reference_adapter.rs",
    "crates/celox/tests/snapshots/veryl_reference_adapter__case.snap",
  ]) {
    const scope = rustTestScope([path], packages);
    assert.deepEqual(scope.packages, []);
    assert.deepEqual(scope.builds, []);
    const mixed = rustTestScope([path, "crates/celox/tests/native_testbench.rs"], packages);
    assert.deepEqual(mixed.targets, ["native_testbench"]);
    assert.ok(!mixed.features.includes("celox/veryl-reference"));
  }
});

test("packages without doctest targets are omitted from documentation test libraries", () => {
  const packages = readWorkspace(root);
  for (const path of [
    "crates/celox-bench/src/bin/celox-rica.rs",
    "crates/celox-bench-sv/src/main.rs",
    "crates/celox-wasm/src/lib.rs",
  ]) {
    const scope = rustTestScope([path], packages);
    assert.deepEqual(scope.libraries, [], path);
    assert.deepEqual(scope.libraryFeatures, [], path);
  }
});
