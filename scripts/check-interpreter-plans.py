#!/usr/bin/env python3
"""Run vtest's interpreter cases and fail if a build used the scheduled path."""
import argparse
from collections import Counter
import csv
import os
from pathlib import Path
import runpy
import sys

VTEST = runpy.run_path(str(Path(__file__).with_name("run-vtest.py")))


def inventory(executor, all_sv, tiered=False):
    cases = {lang: VTEST["query"](executor, "cases", lang) for lang in VTEST["LANGUAGES"]}
    pairs = VTEST["expand"](VTEST["load_manifest"](), cases)
    selected = VTEST["select"](pairs, backends=["interp", "interpreter"])
    if all_sv:
        standard = {p["case"] for p in selected if p["language"] == "sv"}
        selected.extend(dict(language="sv", case=name, backend="interpreter",
                             ignored=False, reason="", extra=True)
                        for name in cases["sv"] if name not in standard)
    if tiered:
        return [dict(pair, backend="tiered") for pair in selected]
    return selected


def plans(result):
    # Some cases build several designs. One fallback makes the case scheduled.
    output = result["output"]
    direct = output.count("celox::interpreter: interpreter plan direct=true")
    scheduled = output.count("celox::interpreter: interpreter plan direct=false")
    route = "scheduled" if scheduled else "direct" if direct else "no-plan-observed"
    suite = "additional-sv" if result.get("extra") else "default"
    return suite, VTEST["pair_id"](result), route, direct, scheduled, result["status"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--executor", help="use an existing vtest-exec binary")
    parser.add_argument("--tiered", action="store_true",
                        help="check the same designs with default tiered execution")
    parser.add_argument("--all-sv", action="store_true",
                        help="also run SV cases outside the manifest's interpreter selection")
    parser.add_argument("--output", type=Path, help="write case and build counts as TSV")
    parser.add_argument("-j", "--jobs", type=int, default=os.cpu_count() or 1)
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("jobs must be positive")
    executor = args.executor or VTEST["build_executor"](dict(os.environ))
    pairs = inventory(executor, args.all_sv, args.tiered)
    results = VTEST["run"](executor, pairs, jobs=args.jobs, timeout=600, fail_fast=False,
                           verbose=False, env=dict(os.environ, RUST_LOG="celox::interpreter=debug"))
    rows = [plans(result) for result in results]
    if args.output:
        with args.output.open("w", newline="") as out:
            writer = csv.writer(out, delimiter="\t", lineterminator="\n")
            writer.writerow(["suite", "case", "route", "direct_builds", "scheduled_builds", "status"])
            writer.writerows(rows)
    counts = Counter((suite, route, status) for suite, _, route, _, _, status in rows)
    for key, count in sorted(counts.items()):
        print(*key, count)
    if not any(d or s for _, _, _, d, s, _ in rows):
        print("No interpreter builds observed. Check the executor's tracing support.", file=sys.stderr)
        return 2
    return int(any(s or status != "pass" for _, _, _, _, s, status in rows))


if __name__ == "__main__":
    sys.exit(main())
