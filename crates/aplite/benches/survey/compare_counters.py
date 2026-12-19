"""Check external counters on the prepared competition inputs and time each case."""

import argparse
import csv
import math
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path


def ganak(path: Path, variables: int, projected: int) -> None:
    """Run in a child so the parent can interrupt a native count."""
    import pyganak

    clauses, shown = [], []
    for line in path.read_text().splitlines():
        fields = line.split()
        if not fields or fields[0] == "p":
            continue
        if fields[:3] == ["c", "p", "show"]:
            if fields[-1] != "0":
                raise ValueError(f"Missing projection terminator in {path}")
            shown.extend(map(int, fields[3:-1]))
        elif fields[0] != "c":
            if fields[-1] != "0":
                raise ValueError(f"Missing clause terminator in {path}")
            clauses.append(list(map(int, fields[:-1])))
    if len(set(shown)) != projected or len(shown) != projected:
        raise ValueError(f"Unexpected projection in {path}")

    start = time.perf_counter_ns()
    counter = pyganak.Counter()
    counter.new_vars(variables)
    counter.add_clauses(clauses)
    if projected:
        counter.set_sampling_set(shown)
    count = counter.count()
    elapsed = time.perf_counter_ns() - start
    print(count, elapsed)


def measure(args, path: Path, case: dict[str, str]) -> int:
    if args.d4:
        command = [args.d4, path]
    else:
        command = [
            sys.executable,
            __file__,
            "--worker",
            path,
            case["variables"],
            case["projected"],
        ]
    run = subprocess.run(
        command, capture_output=True, text=True, check=True, timeout=args.timeout
    )
    if args.d4:
        count = re.search(r"^c s exact arb int (\d+)$", run.stdout, re.MULTILINE)
        timer = re.search(r"\[COUNTER\] Elapsed time: (\S+) seconds", run.stdout)
        if not count or not timer:
            raise ValueError(f"Missing d4 competition count or timer for {path}")
        value, elapsed = int(count[1]), round(float(timer[1]) * 1e9)
    else:
        value, elapsed = map(int, run.stdout.split())
    if value != int(case["count"]):
        raise ValueError(f"{path}: expected {case['count']}, got {value}")
    return elapsed


def main() -> None:
    from prepare_mc import ARCHIVES, suites

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    solver = parser.add_mutually_exclusive_group(required=True)
    solver.add_argument("--ganak", action="store_true", help="use installed pyganak")
    solver.add_argument("--d4", metavar="BIN", help="d4v2 competition executable")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--timeout", type=float, default=10, help="seconds per process")
    parser.add_argument("--filter", default="", help="substring of the case name")
    parser.add_argument(
        "--suite", choices=[suite for year in ARCHIVES for suite in suites(year)],
        help="restrict comparison to one Aplite suite (default: all three MC 2024 suites)",
    )
    args = parser.parse_args()
    if args.runs < 1 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("runs and timeout must be positive")

    writer = csv.writer(sys.stdout)
    writer.writerow(["case", "solver", "status", "verified_runs", "median_ns"])
    matched = False
    for suite in (args.suite,) if args.suite else suites(2024):
        prefix = suite.split("-")[0]
        filename = suite.replace("-", "_") + ".csv"
        with Path(__file__).with_name(filename).open() as manifest:
            for case in csv.DictReader(manifest):
                name = f"{prefix}_track{case['track']}_{case['id']}"
                if args.filter not in name:
                    continue
                matched = True
                path = args.directory / f"{name}.cnf"
                times = []
                try:
                    for _ in range(args.runs):
                        times.append(measure(args, path, case))
                except subprocess.TimeoutExpired:
                    status, median = "limit", None
                except subprocess.CalledProcessError as error:
                    raise SystemExit(
                        f"{path}: exit {error.returncode} {error.stderr}"
                    ) from error
                else:
                    status, median = "ok", statistics.median(times)
                solver_name = "d4" if args.d4 else "pyganak"
                writer.writerow([name, solver_name, status, len(times), median])
                sys.stdout.flush()
    if not matched:
        parser.error("no matching cases")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--worker"]:
        ganak(Path(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]))
    else:
        main()
