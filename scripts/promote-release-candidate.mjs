import { execFileSync } from "node:child_process";
import { pathToFileURL } from "node:url";
import { prepareCliAssets, verifyCliAssets } from "./cli-release-assets.mjs";

function checkDraft(release, sha, tag) {
  if (release.draft !== true || release.prerelease !== false || release.tag_name !== tag || release.target_commitish !== sha) {
    throw new Error("Draft does not belong to this qualified release candidate");
  }
}

export async function promoteCandidate({ github, sha, tag, cliDir }) {
  if (!/^[0-9a-f]{40}$/.test(sha) || !/^v[0-9]+\.[0-9]+\.[0-9]+$/.test(tag)) throw new Error("Invalid candidate identity");
  if (await github.branchSha() !== sha) throw new Error("Candidate was superseded on release; do not publish it");
  const pull = await github.releasePull(sha);
  if (!pull) throw new Error("Candidate is not a merged master release pull request");
  const tagged = await github.tagSha(tag);
  if (tagged && tagged !== sha) throw new Error("Release tag points at a different candidate");
  let release = await github.release(tag);
  let expected;
  if (!release || release.draft) {
    expected = prepareCliAssets(cliDir);
    release ??= await github.createDraft(tag, sha);
    checkDraft(release, sha, tag);
    const missing = verifyCliAssets(release.assets, expected, true);
    if (missing.length) await github.upload(tag, missing);

    // A concurrent edit, interrupted upload or superseding candidate must
    // leave the release in draft. Publication is the irreversible step.
    release = await github.getRelease(release.id);
    checkDraft(release, sha, tag);
    verifyCliAssets(release.assets, expected);
    const currentTag = await github.tagSha(tag);
    if ((currentTag && currentTag !== sha) || await github.branchSha() !== sha) {
      throw new Error("Candidate changed during CLI upload");
    }
    release = await github.publish(release.id);
  }
  if (release.draft !== false || release.prerelease !== false || release.tag_name !== tag || await github.tagSha(tag) !== sha) {
    throw new Error("Published release is not the qualified stable candidate");
  }
  verifyCliAssets(release.assets, expected);
  await github.dispatchPackages(tag);
  await github.markTagged(pull.number);
}

function cli(args, input) {
  return execFileSync("gh", args, { encoding: "utf8", input, stdio: ["pipe", "pipe", "pipe"] }).trim();
}
export function githubClient(repository) {
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository)) throw new Error("Invalid repository");
  const api = (path, optional = false) => {
    try { return JSON.parse(cli(["api", `repos/${repository}/${path}`])); }
    catch (error) {
      if (optional && /\(HTTP 404\)/.test(String(error.stderr))) return null;
      throw error;
    }
  };
  return {
    branchSha: () => api("git/ref/heads/release").object.sha,
    releasePull: sha => api(`commits/${sha}/pulls`).find(pr => pr.merged_at && pr.merge_commit_sha === sha && pr.base.ref === "master" && pr.head.ref === "release-please--branches--master--components--celox" && pr.head.repo?.full_name === repository),
    tagSha: tag => {
      let object = api(`git/ref/tags/${tag}`, true)?.object;
      for (let depth = 0; object?.type === "tag" && depth < 10; depth++) object = api(`git/tags/${object.sha}`).object;
      if (object && object.type !== "commit") throw new Error("Invalid release tag object");
      return object?.sha ?? null;
    },
    // GET releases/tags only sees published releases. Look for interrupted
    // drafts as well and reject ambiguous matches before uploading anything.
    release: tag => {
      const id = cli(["api", "--paginate", `repos/${repository}/releases?per_page=100`, "--jq",
        `.[] | select(.tag_name == ${JSON.stringify(tag)}) | .id`]);
      if (!id) return null;
      if (!/^\d+$/.test(id)) throw new Error("Multiple releases match the candidate tag");
      return api(`releases/${id}`);
    },
    getRelease: id => api(`releases/${id}`),
    createDraft: (tag, sha) => JSON.parse(cli(["api", "--method", "POST", `repos/${repository}/releases`, "--input", "-"],
      JSON.stringify({ tag_name: tag, target_commitish: sha, name: tag, draft: true, generate_release_notes: true }))),
    upload: (tag, paths) => cli(["release", "upload", tag, "--repo", repository, ...paths]),
    publish: id => JSON.parse(cli(["api", "--method", "PATCH", `repos/${repository}/releases/${id}`, "--input", "-"],
      JSON.stringify({ draft: false, make_latest: "true" }))),
    dispatchPackages: tag => {
      cli(["api", "--method", "POST", `repos/${repository}/dispatches`, "--input", "-"], JSON.stringify({ event_type: "napi-release", client_payload: { tag } }));
      cli(["workflow", "run", "publish-crates.yml", "--repo", repository, "--ref", tag]);
    },
    markTagged: number => cli(["pr", "edit", String(number), "--repo", repository, "--remove-label", "autorelease: pending", "--add-label", "autorelease: tagged"]),
  };
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await promoteCandidate({
    github: githubClient(process.env.GITHUB_REPOSITORY),
    sha: process.env.CANDIDATE_SHA, tag: process.env.RELEASE_TAG, cliDir: process.env.CLI_DIR,
  });
}
