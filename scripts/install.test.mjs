import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const installer = fileURLToPath(new URL("./install.sh", import.meta.url));
const TARGET = "x86_64-unknown-linux-gnu";
const ARCHIVE = `celox-${TARGET}.tar.gz`;
const SUMS = "celox-sha256sums.txt";

function runSh(args, env = process.env) {
  return new Promise((resolve) => {
    execFile("sh", [installer, ...args], { env, encoding: "utf8" }, (error, stdout, stderr) => {
      resolve({
        status: error ? (typeof error.code === "number" ? error.code : 1) : 0,
        stdout,
        stderr,
      });
    });
  });
}

function makeFakeRelease(workDir, version) {
  const pkgRoot = join(workDir, `pkg-${version}`);
  const archiveDir = join(pkgRoot, `celox-${TARGET}`);
  mkdirSync(archiveDir, { recursive: true });

  const celoxScript = `#!/bin/sh\necho "celox ${version}"\n`;
  const verylScript = `#!/bin/sh\necho "veryl-celox ${version}"\n`;
  writeFileSync(join(archiveDir, "celox"), celoxScript);
  writeFileSync(join(archiveDir, "veryl-celox"), verylScript);
  chmodSync(join(archiveDir, "celox"), 0o755);
  chmodSync(join(archiveDir, "veryl-celox"), 0o755);

  const archivePath = join(pkgRoot, ARCHIVE);
  execFileSync("tar", ["-C", pkgRoot, "-czf", archivePath, `celox-${TARGET}`]);
  const bytes = readFileSync(archivePath);
  const digest = createHash("sha256").update(bytes).digest("hex");
  const sumsText = `${digest}  ${ARCHIVE}\n`;
  return { bytes, sumsText };
}

async function startFixtureServer(t, routes) {
  const server = http.createServer((req, res) => {
    const entry = routes.get(req.url);
    if (!entry) {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    res.writeHead(entry.status ?? 200, {
      "Content-Type": entry.contentType ?? "application/octet-stream",
      Connection: "close",
    });
    res.end(entry.body);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(async () => {
    server.closeAllConnections?.();
    await new Promise((resolve) => server.close(resolve));
  });
  const { port } = server.address();
  return `http://127.0.0.1:${port}`;
}

test("install.sh --help prints usage and exits 0", async () => {
  const result = await runSh(["--help"]);
  assert.equal(result.status, 0);
  assert.match(result.stdout, /--version VERSION/);
  assert.match(result.stdout, /--dir DIR/);
});

test("install.sh discovers latest stable release, skips aplite/prereleases, and verifies sha256", async (t) => {
  const workDir = mkdtempSync(join(tmpdir(), "celox-install-test-"));
  t.after(() => rmSync(workDir, { recursive: true, force: true }));

  const v19 = makeFakeRelease(workDir, "0.19.0");
  const releases = [
    {
      tag_name: "aplite-v0.2.2",
      draft: false,
      prerelease: false,
      assets: [{ name: ARCHIVE }, { name: SUMS }],
    },
    {
      tag_name: "v0.20.0-rc.1",
      draft: false,
      prerelease: true,
      assets: [{ name: ARCHIVE }, { name: SUMS }],
    },
    {
      tag_name: "v0.19.1",
      draft: false,
      prerelease: false,
      // Still uploading: missing checksums manifest.
      assets: [{ name: ARCHIVE }],
    },
    {
      tag_name: "v0.19.0",
      draft: false,
      prerelease: false,
      assets: [{ name: ARCHIVE }, { name: SUMS }],
    },
  ];

  const routes = new Map([
    [
      "/repos/celox-sim/celox/releases?per_page=30",
      { contentType: "application/json", body: JSON.stringify(releases) },
    ],
    [`/download/v0.19.0/${ARCHIVE}`, { body: v19.bytes }],
    [`/download/v0.19.0/${SUMS}`, { body: v19.sumsText }],
  ]);

  const base = await startFixtureServer(t, routes);
  const installDir = join(workDir, "bin");
  const result = await runSh(["--dir", installDir], {
    ...process.env,
    CELOX_API_BASE: base,
    CELOX_DOWNLOAD_BASE: `${base}/download`,
    CELOX_TARGET: TARGET,
  });

  assert.equal(result.status, 0, result.stderr);
  assert.equal(
    execFileSync(join(installDir, "celox"), [], { encoding: "utf8" }).trim(),
    "celox 0.19.0",
  );
  assert.equal(
    execFileSync(join(installDir, "veryl-celox"), [], {
      encoding: "utf8",
    }).trim(),
    "veryl-celox 0.19.0",
  );
  assert.match(result.stderr, /Add .* to your PATH/);
});

test("install.sh installs an explicit pinned version without querying the releases API", async (t) => {
  const workDir = mkdtempSync(join(tmpdir(), "celox-install-pin-"));
  t.after(() => rmSync(workDir, { recursive: true, force: true }));

  const v18 = makeFakeRelease(workDir, "0.18.0");
  const routes = new Map([
    [`/download/v0.18.0/${ARCHIVE}`, { body: v18.bytes }],
    [`/download/v0.18.0/${SUMS}`, { body: v18.sumsText }],
  ]);

  const base = await startFixtureServer(t, routes);
  const installDir = join(workDir, "bin");
  const result = await runSh(["--version", "0.18.0", "--dir", installDir], {
    ...process.env,
    CELOX_API_BASE: base,
    CELOX_DOWNLOAD_BASE: `${base}/download`,
    CELOX_TARGET: TARGET,
  });

  assert.equal(result.status, 0, result.stderr);
  assert.equal(
    execFileSync(join(installDir, "celox"), [], { encoding: "utf8" }).trim(),
    "celox 0.18.0",
  );
});

test("install.sh fails and installs nothing on SHA-256 mismatch", async (t) => {
  const workDir = mkdtempSync(join(tmpdir(), "celox-install-badsha-"));
  t.after(() => rmSync(workDir, { recursive: true, force: true }));

  const v19 = makeFakeRelease(workDir, "0.19.0");
  const badSums = `${"0".repeat(64)}  ${ARCHIVE}\n`;
  const routes = new Map([
    [`/download/v0.19.0/${ARCHIVE}`, { body: v19.bytes }],
    [`/download/v0.19.0/${SUMS}`, { body: badSums }],
  ]);

  const base = await startFixtureServer(t, routes);
  const installDir = join(workDir, "bin");
  const result = await runSh(["--version", "v0.19.0", "--dir", installDir], {
    ...process.env,
    CELOX_API_BASE: base,
    CELOX_DOWNLOAD_BASE: `${base}/download`,
    CELOX_TARGET: TARGET,
  });

  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /SHA-256 mismatch/);
  assert.equal(existsSync(join(installDir, "celox")), false);
});

test("install.sh rejects malformed version tags", async () => {
  const result = await runSh(["--version", "../evil"]);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /invalid version/);
});

test("install.sh awk fallback selects latest stable release under POSIX awk semantics", async (t) => {
  const workDir = mkdtempSync(join(tmpdir(), "celox-install-awk-"));
  t.after(() => rmSync(workDir, { recursive: true, force: true }));

  // Build a minimal PATH directory containing only POSIX tools + curl + awk/tar/sha256sum.
  const minimalBin = join(workDir, "minbin");
  mkdirSync(minimalBin, { recursive: true });
  for (const tool of ["sh", "uname", "curl", "awk", "tar", "mktemp", "mkdir", "cp", "chmod", "mv", "rm", "grep", "sha256sum", "gzip"]) {
    const found = execFileSync("sh", ["-c", `command -v ${tool}`], { encoding: "utf8" }).trim();
    const linkPath = join(minimalBin, tool);
    execFileSync("ln", ["-sf", found, linkPath]);
  }

  const v19 = makeFakeRelease(workDir, "0.19.0");
  // Exercise draft/prerelease filtering, key ordering (assets/flags before tag_name),
  // nested uploader/author objects, escaped quotes in body, and pretty-printed JSON.
  const releases = [
    {
      draft: true,
      prerelease: false,
      assets: [{ name: ARCHIVE }, { name: SUMS }],
      tag_name: "v0.21.0",
    },
    {
      prerelease: true,
      draft: false,
      assets: [{ name: ARCHIVE }, { name: SUMS }],
      tag_name: "v0.20.0",
    },
    {
      tag_name: "aplite-v0.2.2",
      draft: false,
      prerelease: false,
      assets: [{ name: ARCHIVE }, { name: SUMS }],
    },
    {
      tag_name: "v0.19.1",
      draft: false,
      prerelease: false,
      body: `Mentions "${ARCHIVE}" and "${SUMS}" in notes, but asset list is incomplete.`,
      assets: [{ name: ARCHIVE, uploader: { name: SUMS } }],
    },
    {
      draft: false,
      prerelease: false,
      body: 'Release notes with escaped \\"draft\\": true and \\"tag_name\\": \\"v9.9.9\\".',
      author: { login: "bot", name: "release-bot" },
      assets: [
        { name: ARCHIVE, uploader: { login: "bot" } },
        { name: SUMS, uploader: { login: "bot" } },
      ],
      tag_name: "v0.19.0",
    },
  ];
  for (const [label, body] of [
    ["compact", JSON.stringify(releases)],
    ["pretty", JSON.stringify(releases, null, 2)],
  ]) {
    const routes = new Map([
      [
        "/repos/celox-sim/celox/releases?per_page=30",
        { contentType: "application/json", body },
      ],
      [`/download/v0.19.0/${ARCHIVE}`, { body: v19.bytes }],
      [`/download/v0.19.0/${SUMS}`, { body: v19.sumsText }],
    ]);

    const base = await startFixtureServer(t, routes);
    const installDir = join(workDir, `bin-${label}`);
    const result = await runSh(["--dir", installDir], {
      HOME: workDir,
      PATH: minimalBin,
      POSIXLY_CORRECT: "1",
      CELOX_API_BASE: base,
      CELOX_DOWNLOAD_BASE: `${base}/download`,
      CELOX_TARGET: TARGET,
    });

    assert.equal(result.status, 0, `${label}: ${result.stderr}`);
    assert.equal(
      execFileSync(join(installDir, "celox"), [], { encoding: "utf8" }).trim(),
      "celox 0.19.0",
    );
  }
});

