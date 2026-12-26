import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import test from "node:test";

const exec = promisify(execFile);
const source = new URL("./publish-crates.sh", import.meta.url);

async function run(t, mode, env = {}) {
  const root = await mkdtemp(join(tmpdir(), "celox-publish-test-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  await writeFile(join(root, "VERSION"), "0.8.0\n");
  await writeFile(join(root, "publish.sh"), await readFile(source));
  if (env.PROOFS) {
    await mkdir(join(root, "conformance/optimizer"), { recursive: true });
    for (const name of env.PROOFS.split(" ")) {
      await writeFile(join(root, "conformance/optimizer", name), `from source: ${name}`);
    }
  }
  const mocks = {
    curl: `#!/usr/bin/env bash
url="\${@: -1}"
case "$url" in
  */0.8.0)
    if [[ -n "\${ONLY_UNPUBLISHED:-}" && "$url" != */"\${ONLY_UNPUBLISHED}"/0.8.0 ]]; then
      printf '200'
    else
      printf '%s' "\${VERSION_STATUS:-200}"
    fi
    ;;
  */celox-test-suite) printf '%s' "\${CRATE_STATUS:-200}" ;;
  *) printf '200' ;;
esac
exit "\${CURL_EXIT:-0}"
`,
    cargo: `#!/usr/bin/env bash
echo "$*" >> cargo.log
if [[ "$1" == package ]]; then
  crate="\${@: -1}"
  mkdir -p "target/package/$crate-0.8.0"
  touch "target/package/$crate-0.8.0/Cargo.toml"
elif [[ "$1" == check && -n "$PROOFS" ]]; then
  while [[ $# -gt 0 && "$1" != --manifest-path ]]; do shift; done
  [[ $# -ge 2 ]] || exit 30
  package=$(dirname "$2")
  printf '%s' "$2" > manifest.txt
  cmp "target/package/$ONLY_UNPUBLISHED-0.8.0/Cargo.toml" "$2" || exit 31
  for name in $PROOFS; do
    cmp "conformance/optimizer/$name" "$package/../../conformance/optimizer/$name" || exit 32
  done
  exit "\${CHECK_EXIT:-0}"
elif [[ "$1" == publish ]]; then
  echo 'the remote server responded with an error (status 403 Forbidden): Trusted Publishing tokens do not support creating new crates. Publish the crate manually, first'
  exit 1
fi
`,
    sleep: "#!/usr/bin/env bash\nexit 99\n",
  };
  for (const [name, contents] of Object.entries(mocks)) {
    await writeFile(join(root, name), contents);
    await chmod(join(root, name), 0o755);
  }
  try {
    const result = await exec("bash", ["publish.sh", mode], {
      cwd: root,
      env: { ...process.env, PATH: `${root}:${process.env.PATH}`, CARGO_REGISTRY_TOKEN: "test", ...env },
    });
    return { ...result, root, code: 0 };
  } catch (error) {
    return { ...error, root };
  }
}

test("preflight accepts registered crates without invoking Cargo", async (t) => {
  const result = await run(t, "preflight");
  assert.equal(result.code, 0);
  await assert.rejects(readFile(join(result.root, "cargo.log")), { code: "ENOENT" });
});

test("missing crate stops publication before any Cargo command", async (t) => {
  const result = await run(t, "publish", { CRATE_STATUS: "404" });
  assert.equal(result.code, 1);
  assert.match(result.stderr, /celox-test-suite has not been bootstrapped/);
  assert.match(result.stderr, /local bootstrap/);
  await assert.rejects(readFile(join(result.root, "cargo.log")), { code: "ENOENT" });
});

for (const status of ["403", "429", "500"]) {
  test(`HTTP ${status} is a lookup failure, not a missing crate`, async (t) => {
    const result = await run(t, "preflight", { CRATE_STATUS: status });
    assert.equal(result.code, 2);
    assert.match(result.stderr, new RegExp(`HTTP ${status}`));
    assert.doesNotMatch(result.stderr, /not been bootstrapped/);
  });
}

test("network failure stops preflight", async (t) => {
  const result = await run(t, "preflight", { CURL_EXIT: "7" });
  assert.equal(result.code, 2);
});

test("existing release versions are skipped", async (t) => {
  const result = await run(t, "publish");
  assert.equal(result.code, 0);
  assert.match(result.stdout, /celox@0.8.0 is already published; skipping/);
  await assert.rejects(readFile(join(result.root, "cargo.log")), { code: "ENOENT" });
});

test("version lookup errors stop publication", async (t) => {
  const result = await run(t, "publish", { VERSION_STATUS: "503" });
  assert.equal(result.code, 2);
  assert.match(result.stderr, /HTTP 503/);
  await assert.rejects(readFile(join(result.root, "cargo.log")), { code: "ENOENT" });
});

test("new-crate rejection is not retried after successful preflight", async (t) => {
  const result = await run(t, "publish", { VERSION_STATUS: "404" });
  assert.equal(result.code, 1);
  assert.match(result.stderr, /Complete the local bootstrap/);
  const calls = await readFile(join(result.root, "cargo.log"), "utf8");
  assert.equal(calls.split("\n").filter((line) => line.startsWith("publish ")).length, 1);
  assert.match(calls, /check --locked --all-targets/);
});

test("publication order includes every public crate after its workspace dependencies", async () => {
  const cwd = new URL("../", import.meta.url);
  const { stdout: list } = await exec("bash", ["scripts/publish-crates.sh", "list"], { cwd });
  const order = list.trim().split("\n");
  assert.equal(new Set(order).size, order.length, "duplicate publication entry");
  const { stdout } = await exec("cargo", [
    "metadata", "--no-deps", "--locked", "--format-version", "1",
  ], { cwd, maxBuffer: 10 * 1024 * 1024 });
  const metadata = JSON.parse(stdout);
  const packages = new Map(metadata.packages.map((pkg) => [pkg.name, pkg]));
  const publicPackages = metadata.packages.filter(
    (pkg) => pkg.publish === null || pkg.publish.includes("crates-io"),
  );
  assert.deepEqual([...order, "aplite"].sort(), publicPackages.map((pkg) => pkg.name).sort());
  for (const [index, name] of order.entries()) {
    for (const dependency of packages.get(name).dependencies) {
      if (!dependency.path) continue;
      // Aplite has an independent release train and must already be available
      // on crates.io before publishing a Celox version that depends on it.
      if (dependency.name === "aplite") {
        assert.equal(dependency.req, `^${packages.get("aplite").version}`);
        continue;
      }
      const dependencyIndex = order.indexOf(dependency.name);
      assert.ok(
        dependencyIndex >= 0 && dependencyIndex < index,
        `${name} must be published after ${dependency.name} (${dependency.kind ?? "normal"} dependency)`,
      );
    }
  }
});

test("Celox archive checks enable cross-backend and SV integration features", async (t) => {
  const result = await run(t, "publish", { VERSION_STATUS: "404", ONLY_UNPUBLISHED: "celox" });
  assert.equal(result.code, 1); // The mock registry rejects the eventual publish.
  const calls = await readFile(join(result.root, "cargo.log"), "utf8");
  assert.match(calls, /package --locked -p celox\n/);
  assert.match(calls, /check --locked --all-targets --features cranelift,wasm-runtime --manifest-path .*celox-0.8.0\/Cargo.toml/);
  assert.equal(calls.split("\n").filter(line => line.startsWith("package ")).length, 1);
});

for (const [crate, proofs] of [
  ["celox-sir-opt", "sir.rs smt.rs"],
  ["celox-backend-x86", "x86.rs x86_predicates.rs mir.rs smt.rs"],
  ["celox-backend-arm64", "arm64.rs mir.rs smt.rs"],
]) {
  test(`${crate} checks the normalized archive with its workspace-only test modules`, async (t) => {
    const result = await run(t, "publish", {
      VERSION_STATUS: "404", ONLY_UNPUBLISHED: crate, PROOFS: proofs,
    });
    assert.equal(result.code, 1, result.stderr); // Only the mock registry rejects publication.
    const calls = await readFile(join(result.root, "cargo.log"), "utf8");
    assert.match(calls, /check --locked --all-targets --manifest-path /);
    assert.ok(calls.includes(`publish --locked -p ${crate}\n`));
    const checked = await readFile(join(result.root, "manifest.txt"), "utf8");
    await assert.rejects(readFile(checked), { code: "ENOENT" });
    await readFile(join(result.root, "target/package", `${crate}-0.8.0`, "Cargo.toml"));
  });
}

test("missing optimizer proofs prevent publishing the crate", async (t) => {
  const result = await run(t, "publish", { VERSION_STATUS: "404", ONLY_UNPUBLISHED: "celox-sir-opt" });
  assert.notEqual(result.code, 0);
  const calls = await readFile(join(result.root, "cargo.log"), "utf8");
  assert.doesNotMatch(calls, /^publish /m);
});

test("a failed all-target check cleans its staging tree and blocks the upload", async (t) => {
  const result = await run(t, "publish", {
    VERSION_STATUS: "404", ONLY_UNPUBLISHED: "celox-sir-opt", PROOFS: "sir.rs smt.rs", CHECK_EXIT: "27",
  });
  assert.equal(result.code, 27, result.stderr);
  const checked = await readFile(join(result.root, "manifest.txt"), "utf8");
  await assert.rejects(readFile(checked), { code: "ENOENT" });
  assert.doesNotMatch(await readFile(join(result.root, "cargo.log"), "utf8"), /^publish /m);
});
