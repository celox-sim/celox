import { execFileSync, spawnSync } from "node:child_process";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const manifest = JSON.parse(readFileSync(new URL("../conformance/upstream-uvm/suite.json", import.meta.url), "utf8"));
export const suite = {
  sources: manifest.sources,
  cases: manifest.cases.flatMap(({ variants = [], ...sample }) =>
    [sample, ...variants.map(variant => ({ ...sample, ...variant }))]),
};

export function checkout(root, name, { repository, revision }) {
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository) || !/^[0-9a-f]{40}$/.test(revision)) {
    throw new Error(`Invalid source pin for ${name}`);
  }
  const dir = join(root, name);
  const git = (...args) => execFileSync("git", ["-C", dir, ...args], { encoding: "utf8" }).trim();
  if (!existsSync(dir)) {
    mkdirSync(dir, { recursive: true });
    git("init", "-q");
    git("fetch", "-q", "--depth=1", `https://github.com/${repository}.git`, revision);
    git("checkout", "-q", "--detach", "FETCH_HEAD");
  }
  if (git("rev-parse", "HEAD") !== revision || git("status", "--porcelain", "--ignored")) {
    throw new Error(`Expected a clean ${name} checkout at ${revision} in ${dir}`);
  }
}

export function driverArgs(root, sample) {
  const dir = join(root, sample.directory ?? "");
  const uvm = join(root, "uvm", "src");
  return [
    "--mode", "simulation", "--state-mode", "4state", "--single-unit",
    ...(sample.top ? ["--top", sample.top] : []),
    "--include", uvm,
    ...(sample.includes ?? []).flatMap(path => ["--include", join(dir, path)]),
    ...(sample.defines ?? []).flatMap(name => ["--define", name]),
    ...(sample.plusargs ?? []).flatMap(arg => ["--plusarg", arg]),
    "--", join(uvm, "uvm_pkg.sv"), ...sample.files.map(path => join(dir, path)),
    ...(sample.monitor ? [fileURLToPath(new URL(`../conformance/upstream-uvm/${sample.monitor}`, import.meta.url))] : []),
  ];
}

// UVM can report thousands of scoreboard failures and still call $finish
// successfully. Require evidence from the test, the report and the driver.
export function verifyReport(sample, log, recording = "") {
  const report = log.split("--- UVM Report Summary ---");
  if (report.length !== 2) throw new Error("Expected one UVM report");
  const lines = report[0].split(/\r?\n/);
  const run = lines.filter(line => /^UVM_INFO .*\[RNTST\] Running test /.test(line));
  if (run.length !== 1 || !run[0].endsWith(`Running test ${sample.test}...`)) {
    throw new Error(`Expected one run of ${sample.test}`);
  }
  if (/^UVM_(?:ERROR|FATAL)\b/m.test(report[0])) throw new Error("UVM reported an error or fatal");
  const counts = {};
  for (const line of report[1].split(/\r?\n/)) {
    if (!line.startsWith("UVM_")) continue;
    const row = line.match(/^UVM_(INFO|WARNING|ERROR|FATAL)\s*:\s*(\d+)\s*$/);
    if (!row || row[1] in counts) throw new Error("Invalid UVM severity report");
    counts[row[1]] = Number(row[2]);
  }
  if (Object.keys(counts).length !== 4) throw new Error("Incomplete UVM severity report");
  if (counts.ERROR || counts.FATAL) throw new Error(`UVM errors=${counts.ERROR} fatals=${counts.FATAL}`);
  const warnings = lines.filter(line => line.startsWith("UVM_WARNING "));
  const allowed = new Set(sample.allowedWarnings);
  for (const line of warnings) {
    const id = line.match(/ \[([^\]]+)\] /)?.[1];
    if (!allowed.delete(id)) throw new Error(`Unexpected UVM warning: ${line}`);
  }
  if (counts.WARNING !== warnings.length) throw new Error("Inconsistent UVM warning count");
  if (!lines.some(line => line.startsWith("UVM_INFO ") && line.includes(sample.message))) {
    throw new Error(`Missing test message: ${sample.message}`);
  }
  if (sample.completion && !log.split(/\r?\n/).includes(sample.completion)) {
    throw new Error(`Expected ${sample.completion}`);
  }
  for (const [marker, expected] of Object.entries(sample.observations ?? {})) {
    const actual = lines.filter(line => line.replace(/\s+/g, " ").includes(marker)).length;
    if (actual !== expected) throw new Error(`Expected ${expected} occurrences of "${marker}", saw ${actual}`);
  }
  for (const stream of sample.streams ?? []) {
    if (!recording.includes(`{NAME:${stream} `)) throw new Error(`Missing transaction stream: ${stream}`);
  }
  return counts;
}

// The sv-tests driver supplies its own completion record. Standalone
// simulators have different end markers but must pass the same UVM checks.
export function verify(sample, log, recording = "") {
  const counts = verifyReport(sample, log, recording);
  const end = log.split("--- UVM Report Summary ---")[1].match(/\[simulation\] end .* time=(\d+) steps=(\d+)\b/);
  if (!end) throw new Error("Missing simulation end");
  if (!sample.untimed && (end[1] === "0" || end[2] === "0")) throw new Error("Simulation time did not advance");
  return { counts, time: end[1], steps: end[2] };
}

function execute(driver, root, output, sample) {
  const args = driverArgs(root, sample);
  const dir = join(output, sample.name);
  mkdirSync(dir);
  writeFileSync(join(dir, "args.json"), JSON.stringify(args, null, 2) + "\n");
  const log = join(dir, "simulation.log");
  const fd = openSync(log, "wx");
  try {
    const child = spawnSync(driver, args, {
      cwd: dir,
      env: { ...process.env, CELOX_PHASE_TIMING: "1" },
      stdio: ["ignore", fd, fd],
      timeout: 20 * 60 * 1000,
      killSignal: "SIGKILL",
    });
    if (child.error) throw child.error;
    if (child.status !== 0) throw new Error(`Driver stopped with ${child.signal ?? child.status}`);
  } finally {
    closeSync(fd);
  }
  const recording = sample.streams ? readFileSync(join(dir, "tr_db.log"), "utf8") : "";
  return verify(sample, readFileSync(log, "utf8"), recording);
}

export function run(driver, root, output, names = []) {
  const cases = suite.cases.filter(sample => !names.length || names.includes(sample.name));
  if (!cases.length || (names.length && cases.length !== names.length)) {
    throw new Error("Expected unique sample names from the upstream UVM suite");
  }
  mkdirSync(output);
  const results = [];
  const save = () => writeFileSync(join(output, "results.json"),
    JSON.stringify({ sources: suite.sources, results }, null, 2) + "\n");
  save();
  for (const [name, source] of Object.entries(suite.sources)) checkout(root, name, source);
  // Keep large UVM designs serial on hosted runners. Preserve all failures.
  for (const sample of cases) {
    const start = Date.now();
    const result = { name: sample.name, test: sample.test };
    console.log(`Running ${sample.name}`);
    try {
      Object.assign(result, execute(driver, root, output, sample));
      console.log(`PASS ${sample.name}`);
    } catch (error) {
      result.error = error.message;
      console.error(`FAIL ${sample.name}: ${result.error}`);
    }
    result.elapsedMs = Date.now() - start;
    results.push(result);
    save();
  }
  if (results.some(result => result.error)) throw new Error(`Upstream UVM failure. See ${output}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const [driver, root, output, ...names] = process.argv.slice(2);
  if (!output) throw new Error("Usage: node scripts/run-upstream-uvm.mjs SV_TESTS SOURCES OUTPUT [CASE ...]");
  run(resolve(driver), resolve(root), resolve(output), names);
}
