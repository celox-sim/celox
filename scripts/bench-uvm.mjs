// Use the conformance suite's pinned sources and full UVM report checks.
// The Python timer runs this helper outside the measured interval.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { checkout, suite, verifyReport } from "./run-upstream-uvm.mjs";

const [action, dir, name] = process.argv.slice(2);
if (action === "prepare") {
  for (const [key, pin] of Object.entries(suite.sources)) checkout(dir, key, pin);
  console.log(JSON.stringify(suite));
} else if (action === "verify") {
  const bus = suite.cases.find(sample => sample.name === "bidir-get-put");
  const sample = name === "gpio"
    ? { ...bus, test: "gpio_test", observations: {}, streams: ["test_seq"] }
    : suite.cases.find(item => item.name === name);
  const log = readFileSync(join(dir, "output.log"), "utf8");
  const recording = sample.streams ? readFileSync(join(dir, "tr_db.log"), "utf8") : "";
  console.log(JSON.stringify(verifyReport(sample, log, recording)));
} else {
  throw new Error("Expected prepare or verify");
}
