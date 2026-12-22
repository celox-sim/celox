import { createHash } from "node:crypto";
import { lstatSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

// Keep this allowlist independent of the artifacts returned by a workflow run.
// A skipped target must prevent the release from becoming immutable.
export const cliArchives = [
  "celox-aarch64-apple-darwin.tar.gz",
  "celox-aarch64-unknown-linux-gnu.tar.gz",
  "celox-x86_64-apple-darwin.tar.gz",
  "celox-x86_64-pc-windows-msvc.zip",
  "celox-x86_64-unknown-linux-gnu.tar.gz",
];
const manifest = "celox-sha256sums.txt";
const sha256 = data => "sha256:" + createHash("sha256").update(data).digest("hex");

function checksums(files) {
  return cliArchives.map(name => `${files.get(name).digest.slice(7)}  ${name}\n`).join("");
}

export function prepareCliAssets(directory) {
  const files = new Map();
  const names = readdirSync(directory);
  if (names.length !== cliArchives.length || !cliArchives.every(name => names.includes(name))) {
    throw new Error("Expected exactly the five CLI archives from the candidate run");
  }
  for (const name of cliArchives) {
    const path = join(directory, name);
    const stat = lstatSync(path);
    if (!stat.isFile() || !stat.size) throw new Error(`Invalid CLI archive: ${name}`);
    files.set(name, { path, size: stat.size, digest: sha256(readFileSync(path)) });
  }
  const data = checksums(files);
  const path = join(directory, manifest);
  writeFileSync(path, data, { flag: "wx" });
  files.set(manifest, { path, size: Buffer.byteLength(data), digest: sha256(data) });
  return files;
}

// Match a draft against this run's bytes. On a retry after publication the
// original builds are authoritative, even if a rebuild has different mtimes.
export function verifyCliAssets(assets, expected, allowPartial = false) {
  const uploaded = new Map();
  for (const asset of assets) {
    const { name, state, size, digest } = asset;
    if (uploaded.has(name) || !(cliArchives.includes(name) || name === manifest) ||
        state !== "uploaded" || !(size > 0) || !/^sha256:[0-9a-f]{64}$/.test(digest)) {
      throw new Error(`Invalid CLI release asset: ${name}`);
    }
    if (expected && (expected.get(name).digest !== digest || expected.get(name).size !== size)) {
      throw new Error(`CLI draft asset differs from the qualified build: ${name}`);
    }
    uploaded.set(name, asset);
  }
  if (allowPartial) return [...expected].filter(([name]) => !uploaded.has(name)).map(([, file]) => file.path);
  if (uploaded.size !== cliArchives.length + 1) throw new Error("Incomplete CLI release");
  const sums = uploaded.get(manifest);
  const data = checksums(uploaded);
  if (sums.size !== Buffer.byteLength(data) || sums.digest !== sha256(data)) {
    throw new Error("CLI checksum manifest does not match GitHub asset digests");
  }
}
