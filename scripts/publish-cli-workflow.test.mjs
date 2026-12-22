import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { cliArchives } from "./cli-release-assets.mjs";

const workflow = readFileSync(new URL("../.github/workflows/publish-cli.yml", import.meta.url), "utf8");
const manifest = readFileSync(new URL("../crates/celox/Cargo.toml", import.meta.url), "utf8");
const promotion = readFileSync(new URL("./promote-release-candidate.mjs", import.meta.url), "utf8");
const candidate = readFileSync(new URL("../.github/workflows/release-candidate.yml", import.meta.url), "utf8");

function job(name, source = workflow) {
  const parts = source.split(/^  ([\w-]+):\n/m);
  const index = parts.indexOf(name);
  assert.ok(index >= 0, name);
  return parts[index + 1];
}

test("only a fully qualified candidate can promote the CLI artifacts from its run", () => {
  const build = job("build-cli", candidate);
  assert.match(build, /if: inputs.validation_only != true/);
  assert.match(build, /uses: \.\/\.github\/workflows\/publish-cli.yml/);
  assert.match(build, /source_sha: \$\{\{ needs.candidate.outputs.sha \}\}/);
  assert.doesNotMatch(build, /secrets:|write/);
  const publish = job("publish", candidate);
  assert.match(publish, /needs: \[candidate, qualify, build-cli\]/);
  assert.match(publish, /if: inputs.validation_only != true && needs.qualify.result == 'success' && needs.build-cli.result == 'success'/);
  assert.match(publish, /uses: actions\/download-artifact@v8[\s\S]*pattern: cli-\*[\s\S]*merge-multiple: true/);
  assert.match(publish, /path: \$\{\{ runner.temp \}\}\/cli/);
  assert.match(publish, /CLI_DIR: \$\{\{ runner.temp \}\}\/cli/);
  assert.doesNotMatch(publish, /run-id:|continue-on-error:/);
  assert.doesNotMatch(promotion, /publish-cli.yml|--clobber/);
});

test("CLI builds are read-only and smoke-test the candidate or pull request", () => {
  assert.match(workflow, /workflow_call:\s+inputs:\s+source_sha:\s+required: true/);
  assert.match(workflow, /pull_request:/);
  assert.doesNotMatch(workflow, /contents: write|gh release|secrets\./);
  const build = job("build");
  assert.match(build, /ref: \$\{\{ inputs.source_sha \|\| github.sha \}\}/);
  assert.match(build, /name: cli-\$\{\{ matrix.target \}\}/);
  assert.match(build, /if-no-files-found: error/);
  assert.match(build, /cargo build --locked --release -p celox --bin celox --bin veryl-celox/);
  assert.match(build, /Smoke-test/);
});

test("cargo-binstall metadata names the archives the workflow attaches", () => {
  const build = job("build");
  const targets = [...build.matchAll(/- target: ([\w-]+)/g)].map(([, target]) => target);
  assert.deepEqual(targets.map(target => `celox-${target}.${target.includes("-windows-") ? "zip" : "tar.gz"}`).sort(), cliArchives);
  // Archive celox-<target>.tar.gz (zip on Windows) with a celox-<target>/ directory.
  assert.match(build, /name="celox-\$TARGET"/);
  assert.match(build, /tar -C dist -czf "dist\/\$name.tar.gz" "\$name"/);
  assert.match(build, /7z a -tzip "\$name.zip" "\$name"/);
  assert.match(manifest, /pkg-url = "\{ repo \}\/releases\/download\/v\{ version \}\/celox-\{ target \}\{ archive-suffix \}"/);
  assert.match(manifest, /bin-dir = "celox-\{ target \}\/\{ bin \}\{ binary-ext \}"/);
  assert.match(manifest, /pkg-fmt = "tgz"/);
  for (const target of targets.filter((target) => target.includes("-windows-")))
    assert.match(manifest, new RegExp(`\\[package\\.metadata\\.binstall\\.overrides\\.${target}\\]\\npkg-fmt = "zip"`));
});
