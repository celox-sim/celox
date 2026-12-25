#!/usr/bin/env node
// Fetch pinned UVM 1.2 and verify the mixed Veryl + SystemVerilog/UVM template.
import { execFileSync, spawnSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const projectRoot = resolve(scriptDir, "..");
const celoxBin = process.argv[2] ? resolve(process.argv[2]) : "celox";

execFileSync(process.execPath, [resolve(scriptDir, "fetch-uvm.mjs")], {
  cwd: projectRoot,
  stdio: "inherit",
});

const result = spawnSync(
  celoxBin,
  ["run", "--report", "+UVM_TESTNAME=alu_test"],
  {
    cwd: projectRoot,
    encoding: "utf8",
  },
);

if (result.stdout) process.stdout.write(result.stdout);
if (result.stderr) process.stderr.write(result.stderr);

if (result.error) {
  throw result.error;
}
if (result.status !== 0) {
  throw new Error(`celox run failed with exit code ${result.status}`);
}

const log = result.stdout ?? "";
const expectOnce = (pattern, label) => {
  const matches = log.match(pattern) ?? [];
  if (matches.length !== 1) {
    throw new Error(`Expected ${label} exactly once, found ${matches.length}`);
  }
};

expectOnce(/^CELOX_JIT_CONFIG mode=direct\b/gm, "direct JIT mode");
expectOnce(/\[RNTST\] Running test alu_test\.\.\./g, "alu_test start");
expectOnce(
  /\[SCB\] Mixed Veryl\+UVM ALU test passed \(32 transactions\)/g,
  "scoreboard pass summary",
);
expectOnce(/^--- UVM Report Summary ---$/gm, "UVM report summary");
expectOnce(/^UVM_WARNING\s*:\s*0$/gm, "zero UVM warnings");
expectOnce(/^UVM_ERROR\s*:\s*0$/gm, "zero UVM errors");
expectOnce(/^UVM_FATAL\s*:\s*0$/gm, "zero UVM fatals");

console.log("PASS examples/mixed-template");
