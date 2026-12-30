#!/bin/sh
# Install prebuilt `celox` and `veryl-celox` binaries from GitHub Releases.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh -s -- --version 0.19.0
#
# Environment overrides:
#   CELOX_VERSION        Release version to install (default: latest stable)
#   CELOX_INSTALL_DIR    Destination directory (default: ~/.local/bin)
#   CELOX_REPO           GitHub repository (default: celox-sim/celox)
#   GITHUB_TOKEN         Optional GitHub API token to avoid anonymous rate limits

set -eu

REPO="${CELOX_REPO:-celox-sim/celox}"
API_BASE="${CELOX_API_BASE:-https://api.github.com}"
DOWNLOAD_BASE="${CELOX_DOWNLOAD_BASE:-https://github.com/${REPO}/releases/download}"
VERSION="${CELOX_VERSION:-latest}"
INSTALL_DIR="${CELOX_INSTALL_DIR:-${HOME}/.local/bin}"
TARGET="${CELOX_TARGET:-}"

usage() {
  cat <<'EOF'
Install prebuilt Celox CLI binaries (celox and veryl-celox).

Usage:
  install.sh [OPTIONS]

Options:
  --version VERSION   Install a specific release (e.g. 0.19.0 or v0.19.0; default: latest)
  --dir DIR           Install binaries into DIR (default: ~/.local/bin)
  -h, --help          Show this help message

Environment variables:
  CELOX_VERSION       Same as --version
  CELOX_INSTALL_DIR   Same as --dir
  GITHUB_TOKEN        Optional token for GitHub Releases API requests
EOF
}

die() {
  printf 'error: %s\n' "$1" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "required command not found: $1"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || die "--version requires a value"
      VERSION="$2"
      shift 2
      ;;
    --version=*)
      VERSION="${1#--version=}"
      shift
      ;;
    --dir)
      [ "$#" -ge 2 ] || die "--dir requires a value"
      INSTALL_DIR="$2"
      shift 2
      ;;
    --dir=*)
      INSTALL_DIR="${1#--dir=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1 (use --help for usage)"
      ;;
  esac
done

detect_target() {
  if [ -n "$TARGET" ]; then
    printf '%s\n' "$TARGET"
    return
  fi

  os="$(uname -s)"
  arch="$(uname -m)"

  case "$os" in
    Linux)  os_part="unknown-linux-gnu" ;;
    Darwin) os_part="apple-darwin" ;;
    *)
      die "unsupported OS '$os' (download Windows archives from https://github.com/${REPO}/releases)"
      ;;
  esac

  case "$arch" in
    x86_64|amd64)  arch_part="x86_64" ;;
    aarch64|arm64) arch_part="aarch64" ;;
    *)
      die "unsupported architecture '$arch' (supported: x86_64, aarch64/arm64)"
      ;;
  esac

  printf '%s-%s\n' "$arch_part" "$os_part"
}

download_to_file() {
  url="$1"
  dest="$2"
  use_auth="${3:-0}"

  if command -v curl >/dev/null 2>&1; then
    if [ "$use_auth" = "1" ] && [ -n "${GITHUB_TOKEN:-}" ]; then
      curl -fsSL \
        -H "Accept: application/vnd.github+json" \
        -H "Authorization: Bearer ${GITHUB_TOKEN}" \
        -H "User-Agent: celox-install-sh" \
        "$url" -o "$dest"
    else
      curl -fsSL \
        -H "Accept: application/vnd.github+json" \
        -H "User-Agent: celox-install-sh" \
        "$url" -o "$dest"
    fi
  elif command -v wget >/dev/null 2>&1; then
    if [ "$use_auth" = "1" ] && [ -n "${GITHUB_TOKEN:-}" ]; then
      wget -qO "$dest" \
        --header="Accept: application/vnd.github+json" \
        --header="Authorization: Bearer ${GITHUB_TOKEN}" \
        --header="User-Agent: celox-install-sh" \
        "$url"
    else
      wget -qO "$dest" \
        --header="Accept: application/vnd.github+json" \
        --header="User-Agent: celox-install-sh" \
        "$url"
    fi
  else
    die "either curl or wget is required"
  fi
}

select_latest_tag() {
  releases_json="$1"
  archive_name="$2"
  sums_name="$3"

  if command -v python3 >/dev/null 2>&1; then
    python3 - "$releases_json" "$archive_name" "$sums_name" <<'PY'
import json, re, sys

path, archive, sums = sys.argv[1], sys.argv[2], sys.argv[3]
with open(path, "r", encoding="utf-8") as fh:
    releases = json.load(fh)

for rel in releases:
    if rel.get("draft") or rel.get("prerelease"):
        continue
    tag = rel.get("tag_name") or ""
    if not re.match(r"^v[0-9]+\.[0-9]+\.[0-9]+$", tag):
        continue
    assets = {a.get("name") for a in rel.get("assets") or []}
    if archive in assets and sums in assets:
        print(tag)
        sys.exit(0)
sys.exit(1)
PY
    return $?
  fi

  if command -v node >/dev/null 2>&1; then
    node - "$releases_json" "$archive_name" "$sums_name" <<'JS'
const fs = require("node:fs");
const [path, archive, sums] = process.argv.slice(2);
const releases = JSON.parse(fs.readFileSync(path, "utf8"));
for (const rel of releases) {
  if (rel.draft || rel.prerelease) continue;
  const tag = rel.tag_name || "";
  if (!/^v[0-9]+\.[0-9]+\.[0-9]+$/.test(tag)) continue;
  const names = new Set((rel.assets || []).map((a) => a.name));
  if (names.has(archive) && names.has(sums)) {
    process.stdout.write(`${tag}\n`);
    process.exit(0);
  }
}
process.exit(1);
JS
    return $?
  fi

  if command -v jq >/dev/null 2>&1; then
    tag="$(jq -r --arg archive "$archive_name" --arg sums "$sums_name" '
      [ .[]
        | select((.draft | not) and (.prerelease | not))
        | select(.tag_name | test("^v[0-9]+\\.[0-9]+\\.[0-9]+$"))
        | select((.assets | map(.name) | index($archive)) != null
             and (.assets | map(.name) | index($sums)) != null)
        | .tag_name
      ][0] // empty
    ' "$releases_json")"
    if [ -n "$tag" ]; then
      printf '%s\n' "$tag"
      return 0
    fi
    return 1
  fi

  # Zero-dependency fallback: parse top-level release objects via POSIX awk.
  awk -v archive="$archive_name" -v sums="$sums_name" '
    BEGIN {
      depth = 0; arr_depth = 0; in_assets = 0; expect_val = 0; cur_key = ""
      in_str = 0; esc = 0; capture = 0; str = ""
      in_lit = 0; lit = ""
      tag = ""; is_draft = 0; is_pre = 0; has_archive = 0; has_sums = 0
      found = 0
    }
    {
      line = $0 " "
      n = length(line)
      for (i = 1; i <= n; i++) {
        c = substr(line, i, 1)
        if (in_str) {
          if (esc) {
            if (capture) str = str c
            esc = 0
          } else if (c == "\\") {
            esc = 1
          } else if (c == "\"") {
            in_str = 0
            if (depth == 1 && arr_depth == 1) {
              if (!expect_val) {
                cur_key = str
              } else {
                if (cur_key == "tag_name") tag = str
                expect_val = 0
              }
            } else if (in_assets && depth == 2 && arr_depth == 2) {
              if (!expect_val) {
                cur_key = str
              } else {
                if (cur_key == "name") {
                  if (str == archive) has_archive = 1
                  if (str == sums) has_sums = 1
                }
                expect_val = 0
              }
            }
          } else if (capture) {
            str = str c
          }
          continue
        }

        if (in_lit) {
          if (c ~ /[A-Za-z0-9._+-]/) {
            lit = lit c
            continue
          }
          if (depth == 1 && arr_depth == 1 && expect_val) {
            if (cur_key == "draft" && lit == "true") is_draft = 1
            else if (cur_key == "prerelease" && lit == "true") is_pre = 1
            expect_val = 0
          } else if (in_assets && depth == 2 && arr_depth == 2 && expect_val) {
            expect_val = 0
          }
          in_lit = 0
          lit = ""
        }

        if (c == " " || c == "\t" || c == "\r") continue

        if (c == "\"") {
          in_str = 1; esc = 0; str = ""; capture = 0
          if (depth == 1 && arr_depth == 1 && (!expect_val || cur_key == "tag_name")) {
            capture = 1
          } else if (in_assets && depth == 2 && arr_depth == 2 && (!expect_val || cur_key == "name")) {
            capture = 1
          }
        } else if (c == ":") {
          if ((depth == 1 && arr_depth == 1) || (in_assets && depth == 2 && arr_depth == 2)) {
            expect_val = 1
          }
        } else if (c == ",") {
          if ((depth == 1 && arr_depth == 1) || (in_assets && depth == 2 && arr_depth == 2)) {
            expect_val = 0; cur_key = ""
          }
        } else if (c == "{") {
          depth++
          if (depth == 1 && arr_depth == 1) {
            tag = ""; is_draft = 0; is_pre = 0; has_archive = 0; has_sums = 0
            in_assets = 0; expect_val = 0; cur_key = ""
          } else if (in_assets && depth == 2 && arr_depth == 2) {
            expect_val = 0; cur_key = ""
          } else {
            expect_val = 0
          }
        } else if (c == "}") {
          if (depth == 1 && arr_depth == 1) {
            if (!is_draft && !is_pre && tag ~ /^v[0-9]+\.[0-9]+\.[0-9]+$/ && has_archive && has_sums) {
              print tag
              found = 1
              exit 0
            }
          }
          depth--
          if ((depth == 1 && arr_depth == 1) || (in_assets && depth == 2 && arr_depth == 2)) {
            expect_val = 0; cur_key = ""
          }
        } else if (c == "[") {
          if (depth == 1 && arr_depth == 1) {
            if (expect_val && cur_key == "assets") in_assets = 1
            expect_val = 0
          } else if (in_assets && depth == 2 && arr_depth == 2) {
            expect_val = 0
          }
          arr_depth++
        } else if (c == "]") {
          if (in_assets && depth == 1 && arr_depth == 2) {
            in_assets = 0; cur_key = ""
          }
          arr_depth--
        } else if (c ~ /[A-Za-z0-9._+-]/) {
          in_lit = 1; lit = c
        }
      }
    }
    END { if (!found) exit 1 }
  ' "$releases_json"
}

normalize_version() {
  ver="$1"
  case "$ver" in
    latest|"")
      printf 'latest\n'
      ;;
    v*)
      printf '%s\n' "$ver"
      ;;
    *)
      printf 'v%s\n' "$ver"
      ;;
  esac
}

validate_tag() {
  tag="$1"
  case "$tag" in
    v[0-9]*)
      ;;
    *)
      die "invalid version '$tag' (expected e.g. 0.19.0 or v0.19.0)"
      ;;
  esac
  if ! printf '%s' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$'; then
    die "invalid version '$tag' (expected semver like 0.19.0 or v0.19.0)"
  fi
}

sha256_file() {
  file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print $NF}'
  else
    die "sha256sum, shasum, or openssl is required to verify download integrity"
  fi
}

need_cmd tar
need_cmd mktemp

TARGET="$(detect_target)"
ARCHIVE="celox-${TARGET}.tar.gz"
SUMS="celox-sha256sums.txt"

TMPDIR="$(mktemp -d "${TMPDIR:-/tmp}/celox-install.XXXXXX")"
cleanup() {
  rm -rf "$TMPDIR"
}
trap cleanup EXIT INT TERM

VERSION="$(normalize_version "$VERSION")"
if [ "$VERSION" = "latest" ]; then
  RELEASES_JSON="${TMPDIR}/releases.json"
  RELEASES_URL="${API_BASE}/repos/${REPO}/releases?per_page=30"
  download_to_file "$RELEASES_URL" "$RELEASES_JSON" 1 \
    || die "failed to query GitHub releases from ${RELEASES_URL}"
  TAG="$(select_latest_tag "$RELEASES_JSON" "$ARCHIVE" "$SUMS")" \
    || die "could not find a published Celox release containing ${ARCHIVE} and ${SUMS}"
else
  TAG="$VERSION"
  validate_tag "$TAG"
fi

ARCHIVE_URL="${DOWNLOAD_BASE}/${TAG}/${ARCHIVE}"
SUMS_URL="${DOWNLOAD_BASE}/${TAG}/${SUMS}"

printf 'Downloading Celox %s (%s)...\n' "$TAG" "$TARGET" >&2
download_to_file "$ARCHIVE_URL" "${TMPDIR}/${ARCHIVE}" 0 \
  || die "failed to download ${ARCHIVE_URL}"
download_to_file "$SUMS_URL" "${TMPDIR}/${SUMS}" 0 \
  || die "failed to download ${SUMS_URL}"

EXPECTED_SHA="$(awk -v name="$ARCHIVE" '$2 == name { print $1; exit }' "${TMPDIR}/${SUMS}")"
[ -n "$EXPECTED_SHA" ] || die "${ARCHIVE} is missing from ${SUMS}"
ACTUAL_SHA="$(sha256_file "${TMPDIR}/${ARCHIVE}")"
if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
  die "SHA-256 mismatch for ${ARCHIVE} (expected ${EXPECTED_SHA}, got ${ACTUAL_SHA})"
fi

tar -xzf "${TMPDIR}/${ARCHIVE}" -C "$TMPDIR"

EXTRACT_DIR="${TMPDIR}/celox-${TARGET}"
[ -f "${EXTRACT_DIR}/celox" ] || die "archive is missing celox binary"
[ -f "${EXTRACT_DIR}/veryl-celox" ] || die "archive is missing veryl-celox binary"

mkdir -p "$INSTALL_DIR"
for bin in celox veryl-celox; do
  staged="${INSTALL_DIR}/.${bin}.tmp.$$"
  cp "${EXTRACT_DIR}/${bin}" "$staged"
  chmod 755 "$staged"
  mv -f "$staged" "${INSTALL_DIR}/${bin}"
done

printf 'Installed celox and veryl-celox (%s) to %s\n' "$TAG" "$INSTALL_DIR" >&2

case ":${PATH:-}:" in
  *":${INSTALL_DIR}:"*)
    ;;
  *)
    printf '\nAdd %s to your PATH to run celox:\n  export PATH="%s:$PATH"\n' \
      "$INSTALL_DIR" "$INSTALL_DIR" >&2
    ;;
esac
