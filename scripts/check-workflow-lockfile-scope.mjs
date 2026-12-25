import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

import { affectsWorkflowLockfile } from "./ci-changes.mjs";

const COMMIT_SHA = /^[0-9a-f]{40,64}$/i;

export function changedFiles(base, head, cwd = process.cwd()) {
  if (!COMMIT_SHA.test(base) || !COMMIT_SHA.test(head) || /^0+$/.test(base)) {
    return null;
  }
  try {
    const output = execFileSync(
      "git",
      ["diff", "--name-only", "-z", `${base}...${head}`],
      { cwd, encoding: "utf8" },
    );
    return output.split("\0").filter(Boolean);
  } catch (error) {
    console.warn(`Unable to determine changed files: ${error.message}`);
    return null;
  }
}

/**
 * Decide whether online `gh-actions-lock --verify` must run.
 * Always fails closed (returns `true`) when forced, outside PR/merge_group
 * events, or when the changed file list cannot be established.
 */
export function shouldVerifyWorkflowLockfile({
  eventName = "",
  forceVerify = false,
  baseSha = "",
  headSha = "",
  cwd = process.cwd(),
} = {}) {
  if (forceVerify) {
    return { verify: true, reason: "forced verification requested" };
  }
  if (eventName !== "pull_request" && eventName !== "merge_group") {
    return { verify: true, reason: `event ${eventName || "unknown"} requires full verification` };
  }
  const files = changedFiles(baseSha, headSha, cwd);
  if (files === null) {
    return { verify: true, reason: "unable to establish diff; failing closed" };
  }
  if (affectsWorkflowLockfile(files)) {
    return { verify: true, reason: "workflow or action files changed" };
  }
  return { verify: false, reason: "no workflow or action files changed" };
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(process.argv[1]).href
) {
  const result = shouldVerifyWorkflowLockfile({
    eventName: process.env.EVENT_NAME ?? "",
    forceVerify: process.env.FORCE_VERIFY === "true",
    baseSha: process.env.BASE_SHA ?? "",
    headSha: process.env.HEAD_SHA ?? "",
  });
  console.log(`verify=${result.verify} (${result.reason})`);
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `verify=${result.verify}\n`);
  }
}
