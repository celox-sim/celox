"""Prepare a reviewable pin update from a successful upstream dashboard build."""

import argparse
import json
from pathlib import Path
import subprocess

from prepare import HERE, git, prepare, test_paths
from run import MODES, library_cases, preflight, read_expected, run_case, write_expected
from snapshot_metadata import capture


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def update_expectations(root, driver, logs):
    path = HERE / "expected.tsv"
    previous = read_expected(path)
    cases = test_paths(root / "tests")
    retained = {key: value for key, value in previous.items() if key[0] in cases}
    missing = [(case, mode) for case in sorted(cases) for mode in MODES
               if (case, mode) not in retained]
    if missing:
        if driver is None:
            repo = HERE.parents[1]
            subprocess.run(["cargo", "build", "--locked", "--release", "-p", "celox",
                            "--example", "sv_tests"], cwd=repo, check=True)
            driver = repo / "target/release/examples/sv_tests"
        preflight(root, driver)
        libraries = library_cases(root, {case for case, _ in missing})
        for case, mode in missing:
            timeout = 600 if case in libraries else 78  # Match the CI conformance shards.
            retained[case, mode] = run_case(root, driver, logs, case, mode, timeout)["result"]
    write_expected(path, retained)


def update(root, build, driver, logs):
    revision = git(root, "rev-parse", "HEAD")
    if revision != build["head_sha"]:
        raise ValueError("checkout does not match the upstream dashboard run")
    (HERE / "revision").write_text(revision + "\n")
    prepare(root, refresh_counts=True)
    corpus = HERE / "corpus.json"
    metadata = json.loads(corpus.read_text())
    metadata.update(reference_build=build["html_url"], reference_date=build["created_at"][:10])
    write_json(corpus, metadata)
    issues = HERE / "input-issues.json"
    write_json(issues, dict(json.loads(issues.read_text()), revision=revision))
    update_expectations(root, driver, logs)
    write_json(HERE.parents[1] / "docs/verification/main-tags.json",
               capture(root, HERE / "expected.tsv"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sv_tests", type=Path)
    parser.add_argument("build", type=Path, help="workflow run JSON from the upstream GitHub API")
    parser.add_argument("--driver", type=Path, help="use a prebuilt Celox driver for new cases")
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()
    update(args.sv_tests.resolve(), json.loads(args.build.read_text()),
           args.driver.resolve() if args.driver else None, args.out_dir.resolve())
