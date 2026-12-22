import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import test from "node:test";
import { cliArchives } from "./cli-release-assets.mjs";
import { promoteCandidate } from "./promote-release-candidate.mjs";

const sha = "a".repeat(40), tag = "v0.11.0", other = "b".repeat(40);
const sums = "celox-sha256sums.txt";
const digest = bytes => "sha256:" + createHash("sha256").update(bytes).digest("hex");
function asset(path) {
  const data = readFileSync(path);
  return { name: basename(path), state: "uploaded", size: data.length, digest: digest(data) };
}

function fixture(t) {
  const cliDir = mkdtempSync(join(tmpdir(), "celox-release-"));
  t.after(() => rmSync(cliDir, { recursive: true, force: true }));
  for (const name of cliArchives) writeFileSync(join(cliDir, name), "contents of " + name);
  const calls = [];
  const draft = { id: 1, draft: true, prerelease: false, tag_name: tag, target_commitish: sha, assets: [] };
  const github = {
    branchSha: () => sha,
    releasePull: () => ({ number: 7 }),
    tagSha: () => draft.draft ? null : sha,
    release: () => null,
    createDraft: (tag, sha) => { calls.push(["draft", tag, sha]); return draft; },
    upload: (tag, paths) => {
      calls.push(["upload", tag, paths.map(path => basename(path))]);
      draft.assets.push(...paths.map(asset));
    },
    getRelease: id => { calls.push(["get", id]); return draft; },
    publish: id => { calls.push(["publish", id]); draft.draft = false; return draft; },
    dispatchPackages: tag => calls.push(["dispatch", tag]),
    markTagged: number => calls.push(["tagged", number]),
  };
  return { calls, github, draft, cliDir, promote: () => promoteCandidate({ github, cliDir, sha, tag }) };
}

test("promotion verifies the archives and checksums on a draft before publishing and dispatching", async t => {
  const f = fixture(t);
  await f.promote();
  assert.deepEqual(f.calls, [
    ["draft", tag, sha], ["upload", tag, [...cliArchives, sums]], ["get", 1],
    ["publish", 1], ["dispatch", tag], ["tagged", 7],
  ]);
  const lines = cliArchives.map(name => digest("contents of " + name).slice(7) + "  " + name + "\n");
  assert.equal(readFileSync(join(f.cliDir, sums), "utf8"), lines.join(""));
});

test("an interrupted draft resumes with only missing files", async t => {
  const f = fixture(t);
  f.github.release = () => f.draft;
  f.draft.assets.push(asset(join(f.cliDir, cliArchives[0])));
  await f.promote();
  assert.deepEqual(f.calls[0], ["upload", tag, [...cliArchives.slice(1), sums]]);
  assert.equal(f.calls.at(-1)[0], "tagged");
});

test("published retries verify the original manifest without touching public assets", async t => {
  const f = fixture(t);
  await f.promote();
  f.github.release = () => f.draft;
  f.calls.length = 0;
  rmSync(f.cliDir, { recursive: true });
  await f.promote();
  assert.deepEqual(f.calls, [["dispatch", tag], ["tagged", 7]]);
  f.calls.length = 0;
  f.draft.assets[0].digest = digest("different bytes");
  await assert.rejects(f.promote(), /checksum manifest/);
  f.draft.assets.pop();
  await assert.rejects(f.promote(), /Incomplete/);
  assert.deepEqual(f.calls, []);
});

test("superseded, unrelated and conflicting candidates cannot publish", async t => {
  for (const overrides of [
    { branchSha: () => other }, { releasePull: () => null }, { tagSha: () => other },
    { release: () => ({ draft: true, target_commitish: other, tag_name: tag }) },
    { tagSha: () => sha, release: () => ({ draft: false, prerelease: true }) },
    { branchSha: () => { throw new Error("API failure"); } },
    { createDraft: () => { throw new Error("creation failed"); } },
  ]) {
    const f = fixture(t);
    Object.assign(f.github, overrides);
    await assert.rejects(f.promote());
    assert.deepEqual(f.calls, []);
  }
});

test("a partial matrix, empty or extra file cannot create even a draft", async t => {
  for (const damage of [path => rmSync(path), path => writeFileSync(path, ""), path => writeFileSync(path + ".extra", "x")]) {
    const f = fixture(t);
    damage(join(f.cliDir, cliArchives[0]));
    await assert.rejects(f.promote(), /CLI archive/);
    assert.deepEqual(f.calls, []);
  }
});

test("draft conflicts and interrupted uploads never publish, overwrite or dispatch", async t => {
  for (const change of [{ size: 0 }, { digest: digest("bad") }, { state: "starter" }, { name: "unknown" }]) {
    const f = fixture(t);
    f.github.release = () => f.draft;
    f.draft.assets.push({ ...asset(join(f.cliDir, cliArchives[0])), ...change });
    await assert.rejects(f.promote(), /asset/);
    assert.deepEqual(f.calls, []);
  }
  for (const stop of [
    () => { throw new Error("network failure"); },
    f => { f.draft.assets.pop(); },
    f => { f.draft.assets[0].digest = digest("corrupt"); },
    f => { f.draft.assets.push(f.draft.assets[0]); },
    f => { f.draft.target_commitish = other; },
    f => { f.github.tagSha = () => other; },
    f => { f.github.branchSha = () => other; },
    f => { f.github.publish = () => { throw new Error("publish failed"); }; },
  ]) {
    const f = fixture(t);
    f.github.getRelease = () => { stop(f); return f.draft; };
    await assert.rejects(f.promote());
    assert.equal(f.draft.draft, true);
    assert.deepEqual(f.calls.filter(([name]) => ["publish", "dispatch", "tagged"].includes(name)), []);
  }
});

test("dispatch requires the final tag and public release even after a successful upload", async t => {
  for (const bad of [{ draft: true }, { tag_name: tag + "-other" }, { prerelease: true }, { assets: [] }, {}]) {
    const f = fixture(t);
    f.github.publish = () => {
      if (Object.keys(bad).length) f.github.tagSha = () => sha;
      return { ...f.draft, draft: false, ...bad };
    };
    await assert.rejects(f.promote());
    assert.ok(!f.calls.some(([name]) => name === "dispatch"));
  }
});

test("only release branch qualification can create the public release", () => {
  const master = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  const stage = readFileSync(new URL("../.github/workflows/stage-release-candidate.yml", import.meta.url), "utf8");
  const rc = readFileSync(new URL("../.github/workflows/release-candidate.yml", import.meta.url), "utf8");
  assert.match(master, /skip-github-release: true/);
  assert.doesNotMatch(master, /release_created|release create|napi-release/);
  assert.match(stage, /git push origin "\$CANDIDATE_SHA:refs\/heads\/release"/);
  assert.match(stage, /ref: \$\{\{ github.event.pull_request.merge_commit_sha \}\}/);
  assert.match(rc, /branches: \[release\]/);
  assert.match(rc, /if: github.ref == 'refs\/heads\/release'/);
  assert.match(rc, /validation_ref: \$\{\{ needs.candidate.outputs.sha \}\}/);
  assert.match(rc, /needs: \[candidate, qualify, build-cli\]/);
  assert.doesNotMatch(rc, /continue-on-error/);
});


test("one-shot candidate staging cannot be coalesced with release management or other closures", () => {
  const management = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  const stage = readFileSync(new URL("../.github/workflows/stage-release-candidate.yml", import.meta.url), "utf8");
  assert.doesNotMatch(management, /^  pull_request:|^  stage-candidate:/m);
  assert.match(management, /group: release-management/);
  assert.match(stage, /pull_request:\n    types: \[closed\]\n    branches: \[master\]/);
  // Neither workflow-level nor job-level concurrency may discard a pending RC.
  assert.doesNotMatch(stage, /^\s*concurrency:/m);
  assert.match(stage, /github.event.pull_request.merged == true/);
  assert.match(stage, /github.event.pull_request.head.repo.full_name == github.repository/);
  assert.match(stage, /github.event.pull_request.head.ref == 'release-please--branches--master--components--celox'/);
  assert.doesNotMatch(stage, /git push[^\n]*(?:--force|\+)/);
});
