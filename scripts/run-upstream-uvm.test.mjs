import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { driverArgs, suite, verify, verifyReport } from "./run-upstream-uvm.mjs";

const axi = suite.cases.find(sample => sample.name === "tvip-axi");
const recording = [...new Set(suite.cases.flatMap(sample => sample.streams ?? []))]
  .map(name => `  CREATE_STREAM @0 {NAME:${name} T:Transactions}`).join("\n");

function log(sample) {
  const activity = Object.entries(sample.observations ?? {}).map(([marker, count]) => (marker + "\n").repeat(count)).join("");
  return `UVM_INFO @ 0: reporter [RNTST] Running test ${sample.test}...
${activity}UVM_INFO sample.sv(42) @ 1: uvm_test_top ${sample.message}
--- UVM Report Summary ---

** Report counts by severity
UVM_INFO :    2
UVM_WARNING :    0
UVM_ERROR :    0
UVM_FATAL :    0
** Report counts by id
[RNTST]     1

${sample.completion ?? ""}
[  1234.0 ms] [simulation] end wall=0.1s time=18471500 steps=36944 compiled_slots=0
`;
}

test("each upstream sample uses pinned inputs, the UVM library and a full four-state run", () => {
  const names = new Set();
  for (const [name, source] of Object.entries(suite.sources)) {
    assert.match(name, /^[a-z0-9-]+$/);
    assert.match(source.revision, /^[0-9a-f]{40}$/);
  }
  for (const sample of suite.cases) {
    assert.match(sample.name, /^[a-z0-9-]+$/);
    assert.ok(!names.has(sample.name));
    names.add(sample.name);
    assert.ok(sample.test && sample.message && sample.files.length);
    const root = resolve("sources");
    const args = driverArgs(root, sample);
    assert.deepEqual(args.slice(0, 5), ["--mode", "simulation", "--state-mode", "4state", "--single-unit"]);
    assert.ok(!args.includes("--max-time"));
    assert.equal(args[args.indexOf("--") + 1], join(root, "uvm", "src", "uvm_pkg.sv"));
    assert.ok(!args.includes("--simvariant"));
    assert.deepEqual(args.flatMap((arg, i) => arg === "--plusarg" ? [args[i + 1]] : []), sample.plusargs ?? []);
    if (sample.monitor) {
      assert.ok(sample.completion);
      assert.equal(args.at(-1), resolve("conformance/upstream-uvm", sample.monitor));
    }
    assert.ok(verify(sample, log(sample), recording));
    for (const marker of Object.keys(sample.observations ?? {})) {
      assert.throws(() => verify(sample, log(sample).replace(marker, ""), recording), /occurrences/);
    }
  }
});

test("run both switches of the upstream write address delay case in one simulation", () => {
  const sample = suite.cases.find(item => item.name === "tvip-axi-wvalid-first");
  const args = driverArgs("sources", sample);
  assert.deepEqual(args.slice(args.indexOf("--plusarg"), args.indexOf("--")),
    ["--plusarg", "+ENABLE_READY_DELAY", "--plusarg", "+write_address_delay"]);
  assert.throws(() => verify(sample, log(axi), recording), /enable_ready_delay/);
  const missing = log(sample).replace("TVIP-AXI WVALID preceded the first AWVALID", "");
  assert.throws(() => verify(sample, missing, recording), /WVALID/);
});

test("require a complete test, actual AXI traffic and an unambiguous clean report", () => {
  const good = log(axi);
  assert.deepEqual(verify(axi, good, recording), {
    counts: { INFO: 2, WARNING: 0, ERROR: 0, FATAL: 0 }, time: "18471500", steps: "36944",
  });
  for (const invalid of [
    "", good + good, good.replace(axi.test, "another_test"), good.replace(axi.message, ""),
    good.replace("writes=60", "writes=59"), good.replace("reads=60", "reads=601"),
    good.replace("UVM_ERROR :    0", "UVM_ERROR : 6036"),
    good.replace("UVM_FATAL :    0", "UVM_FATAL :    1"),
    good.replace("UVM_ERROR :    0", "UVM_ERROR :    0\nUVM_ERROR :    0"),
    good.replace("UVM_WARNING :    0", ""), good.replace("UVM_FATAL", "UVM_FATALX"),
    "UVM_ERROR @ 1: [CMPDATA] mismatch\n" + good, good + "UVM_FATAL: after summary\n",
    good.replace("[simulation] end", "[simulation] window"), good.replace("time=18471500", "time=0"),
  ]) {
    assert.throws(() => verify(axi, invalid, recording), { name: "Error" }, invalid);
  }
  for (const name of axi.streams) {
    assert.throws(() => verify(axi, good, recording.replace(name, "missing")), /Missing transaction/);
  }
});

test("only the reviewed warning IDs for the specific test can occur once", () => {
  const sample = suite.cases.find(item => item.name === "bidir-get-put");
  const warning = "UVM_WARNING @ 0: reporter [UVM/RSRC/NOREGEX] resource name\n";
  const warned = warning + log(sample).replace("UVM_WARNING :    0", "UVM_WARNING :    1");
  assert.ok(verify(sample, warned));
  assert.throws(() => verify(sample, warned.replace("UVM/RSRC/NOREGEX", "RNDFLD")), /Unexpected UVM warning/);
  assert.throws(() => verify(sample, warning + warned), /Unexpected UVM warning/);
  assert.throws(() => verify(sample, warning + log(sample)), /Inconsistent/);
  assert.throws(() => verify(axi, warning + log(axi), recording), /Unexpected UVM warning/);
});

test("a failed sample preserves diagnostics and does not hide later results", t => {
  const root = mkdtempSync(join(tmpdir(), "upstream uvm "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const sources = join(root, "sources");
  const driver = join(root, "driver");
  const output = join(root, "results");
  for (const name of Object.keys(suite.sources)) mkdirSync(join(sources, name), { recursive: true });
  writeFileSync(join(root, "git"), `#!/usr/bin/env node
const sources = ${JSON.stringify(suite.sources)};
if (process.argv[4] === "rev-parse") console.log(sources[require("node:path").basename(process.argv[3])].revision);
if (process.argv[4] === "status" && process.env.DIRTY) console.log("?? extra.sv");
`, { mode: 0o755 });
  const cases = suite.cases.filter(sample => !sample.monitor).slice(0, 3);
  const logs = cases.map(sample => log(sample));
  logs[0] = logs[0].replace("UVM_ERROR :    0", "UVM_ERROR : 6036");
  writeFileSync(driver, `#!/usr/bin/env node
const name = require("node:path").basename(process.cwd());
const index = ${JSON.stringify(cases.map(sample => sample.name))}.indexOf(name);
console.log(${JSON.stringify(logs)}[index]);
if (index === 1) process.exitCode = 3;
`, { mode: 0o755 });
  const run = (dest, names, env) => spawnSync(process.execPath,
    [resolve("scripts/run-upstream-uvm.mjs"), driver, sources, dest, ...names],
    { encoding: "utf8", env: { ...process.env, PATH: `${root}:${process.env.PATH}`, ...env } });
  const names = cases.map(sample => sample.name);
  const result = run(output, names);
  assert.equal(result.status, 1, result.stderr);
  const report = JSON.parse(readFileSync(join(output, "results.json"), "utf8"));
  assert.deepEqual(report.sources, suite.sources);
  assert.match(report.results[0].error, /6036/);
  assert.match(report.results[1].error, /stopped with 3/);
  assert.equal(report.results[2].counts.ERROR, 0);
  assert.match(readFileSync(join(output, names[0], "simulation.log"), "utf8"), /6036/);
  assert.match(run(output, names).stderr, /EEXIST/);
  assert.match(run(output, ["unknown"]).stderr, /Expected unique sample/);
  assert.match(run(join(root, "dirty"), names, { DIRTY: "1" }).stderr, /Expected a clean/);
});

test("standalone UVM results share the gate without the sv-tests driver timer", () => {
  const standalone = log(axi).split("[  1234.0 ms]")[0];
  assert.deepEqual(verifyReport(axi, standalone, recording), { INFO: 2, WARNING: 0, ERROR: 0, FATAL: 0 });
  assert.throws(() => verify(axi, standalone, recording), /Missing simulation end/);
  assert.throws(() => verifyReport(axi, standalone.replace("reads=60", "reads=59"), recording), /Expected/);
  assert.throws(() => verifyReport(axi, standalone, ""), /Missing transaction/);
  assert.throws(() => verifyReport(axi, standalone.replace("UVM_ERROR :    0", "UVM_ERROR :    1"), recording),
    /UVM errors=1/);
});
