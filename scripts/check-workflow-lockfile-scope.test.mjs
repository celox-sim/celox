import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";

import { shouldVerifyWorkflowLockfile } from "./check-workflow-lockfile-scope.mjs";

function initRepo(t) {
  const repo = mkdtempSync(join(tmpdir(), "celox-lockfile-scope-"));
  t.after(() => rmSync(repo, { recursive: true, force: true }));
  const git = (...args) =>
    execFileSync("git", args, { cwd: repo, encoding: "utf8" }).trim();
  git("init", "--quiet");
  git("config", "user.name", "test");
  git("config", "user.email", "test@example.com");
  git("config", "commit.gpgsign", "false");
  const commit = (path, content = `${path}\n`) => {
    const full = join(repo, path);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, content);
    git("add", path);
    git("commit", "--quiet", "-m", `touch ${path}`);
    return git("rev-parse", "HEAD");
  };
  return { repo, git, commit };
}

test("workflow lockfile check skips online verification when only product or docs files change", (t) => {
  const { repo, commit } = initRepo(t);
  const base = commit("README.md", "base\n");
  const head = commit("crates/aplite/src/lib.rs", "// change\n");

  for (const eventName of ["pull_request", "merge_group"]) {
    assert.equal(
      shouldVerifyWorkflowLockfile({
        eventName,
        forceVerify: false,
        baseSha: base,
        headSha: head,
        cwd: repo,
      }).verify,
      false,
      eventName,
    );
  }
});

test("workflow lockfile check runs when workflow, local action, or scope detector files change", (t) => {
  for (const path of [
    ".github/workflows/ci.yml",
    ".github/workflows/verify-lockfile.yml",
    ".github/workflows/actions.lock",
    ".github/actions/setup-rust/action.yml",
    "tools/custom/action.yaml",
    "scripts/ci-changes.mjs",
    "scripts/check-workflow-lockfile-scope.mjs",
  ]) {
    const { repo, commit } = initRepo(t);
    const base = commit("README.md", "base\n");
    const head = commit(path, "changed\n");
    assert.equal(
      shouldVerifyWorkflowLockfile({
        eventName: "pull_request",
        forceVerify: false,
        baseSha: base,
        headSha: head,
        cwd: repo,
      }).verify,
      true,
      path,
    );
  }
});

test("workflow lockfile check fails closed when forced, non-PR, or diff is unavailable", (t) => {
  const { repo, commit } = initRepo(t);
  const base = commit("README.md", "base\n");
  const head = commit("crates/aplite/src/lib.rs", "// change\n");

  assert.equal(
    shouldVerifyWorkflowLockfile({
      eventName: "pull_request",
      forceVerify: true,
      baseSha: base,
      headSha: head,
      cwd: repo,
    }).verify,
    true,
  );
  for (const eventName of ["workflow_dispatch", "schedule", "push", ""]) {
    assert.equal(
      shouldVerifyWorkflowLockfile({
        eventName,
        forceVerify: false,
        baseSha: base,
        headSha: head,
        cwd: repo,
      }).verify,
      true,
      eventName,
    );
  }
  for (const [baseSha, headSha] of [
    ["", head],
    [base, ""],
    ["0".repeat(40), head],
    ["a".repeat(40), "b".repeat(40)],
  ]) {
    assert.equal(
      shouldVerifyWorkflowLockfile({
        eventName: "pull_request",
        forceVerify: false,
        baseSha,
        headSha,
        cwd: repo,
      }).verify,
      true,
    );
  }
});

test("verify-lockfile workflow pins the binary by SHA-256 and avoids gh extension install API calls", () => {
  const workflow = readFileSync(
    new URL("../.github/workflows/verify-lockfile.yml", import.meta.url),
    "utf8",
  );
  assert.doesNotMatch(workflow, /gh extension install/);
  assert.match(workflow, /ACTIONS_LOCK_SHA256:\s*[0-9a-f]{64}/);
  assert.match(workflow, /sha256sum -c -/);
  assert.match(workflow, /fetch-depth:\s*0/);
  assert.match(workflow, /ref:\s*\$\{\{\s*inputs\.ref \|\| github\.sha\s*\}\}/);
  assert.match(workflow, /run:\s*node scripts\/check-workflow-lockfile-scope\.mjs/);
  assert.match(workflow, /if:\s*steps\.scope\.outputs\.verify == 'true'/);
  assert.match(workflow, /--verify/);
});
