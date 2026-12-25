#!/usr/bin/env node
// Fetch the pinned UVM 1.2 library into third_party/uvm.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const REPO = "https://github.com/chipsalliance/uvm-verilator.git";
const REVISION = "c68f035f9c8e965807082495c5a667729afe3aa8";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const projectRoot = resolve(scriptDir, "..");
const dest = process.argv[2]
  ? resolve(process.argv[2])
  : resolve(projectRoot, "third_party/uvm");

function git(args, cwd) {
  return execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

if (existsSync(resolve(dest, ".git"))) {
  const head = git(["rev-parse", "HEAD"], dest);
  if (head === REVISION) {
    console.log(`UVM already at ${REVISION} in ${dest}`);
    process.exit(0);
  }
}

mkdirSync(dest, { recursive: true });
if (!existsSync(resolve(dest, ".git"))) {
  git(["init", "--quiet"], dest);
  git(["remote", "add", "origin", REPO], dest);
}
git(["fetch", "--depth", "1", "origin", REVISION], dest);
git(["checkout", "--quiet", "--force", "FETCH_HEAD"], dest);
console.log(`Checked out UVM ${REVISION} into ${dest}`);
