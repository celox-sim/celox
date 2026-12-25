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


def ganak(path: Path, variables: int | None, projected: int | None) -> None:
    """Run in a child so the parent can interrupt a native count."""
    import pyganak

    clauses, shown, has_show, parsed_vars = [], [], False, None
    cur: list[int] = []
    with path.open() as handle:
        for line in handle:
            fields = line.split()
            if not fields:
                continue
            if fields[0] == "%":
                break
            if fields[0] == "p":
                parsed_vars = int(fields[2])
                continue
            if fields[:3] == ["c", "p", "show"] or fields[:2] == ["c", "ind"]:
                has_show = True
                start_idx = 3 if fields[:3] == ["c", "p", "show"] else 2
                for tok in fields[start_idx:]:
                    v = int(tok)
                    if v == 0:
                        break
                    shown.append(v)
            elif fields[0] != "c":
                for tok in fields:
                    lit = int(tok)
                    if lit == 0:
                        clauses.append(cur)
                        cur = []
                    else:
                        cur.append(lit)
    if cur:
        clauses.append(cur)
    if variables is None:
        if parsed_vars is None:
            raise ValueError(f"Missing p cnf header in {path}")
        variables = parsed_vars
    unique_shown = list(dict.fromkeys(shown))
    if projected is not None and (
        len(unique_shown) != projected or len(shown) != projected
    ):
        raise ValueError(f"Unexpected projection in {path}")

    start = time.perf_counter_ns()
    counter = pyganak.Counter()
    counter.new_vars(variables)
    counter.add_clauses(clauses)
    if has_show:
        counter.set_sampling_set(unique_shown)
    count = counter.count()
    elapsed = time.perf_counter_ns() - start
    print(count, elapsed)


def measure(args, path: Path, case: dict[str, str] | None) -> tuple[int, int]:
    if args.d4:
        command = [args.d4, path]
    else:
        command = [
            sys.executable,
            __file__,
            "--worker",
            path,
            case["variables"] if case else "",
            case["projected"] if case else "",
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
    if case is not None and value != int(case["count"]):
        raise ValueError(f"{path}: expected {case['count']}, got {value}")
    return value, elapsed


def builtin_references() -> dict[str, dict[str, str]]:
    from prepare_mc import ARCHIVES, suites

    refs: dict[str, dict[str, str]] = {}
    for year in ARCHIVES:
        for suite in suites(year):
            prefix = suite.split("-")[0]
            filename = suite.replace("-", "_") + ".csv"
            with Path(__file__).with_name(filename).open() as manifest:
                for case in csv.DictReader(manifest):
                    refs[f"{prefix}_track{case['track']}_{case['id']}"] = case
    return refs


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
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--suite",
        choices=[suite for year in ARCHIVES for suite in suites(year)],
        help="restrict comparison to one Aplite suite (default: all three MC 2024 suites)",
    )
    mode.add_argument(
        "--cnf-dir",
        action="store_true",
        help="run on every .cnf file in directory instead of only manifest subsets",
    )
    args = parser.parse_args()
    if args.runs < 1 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("runs and timeout must be positive")

    writer = csv.writer(sys.stdout)
    solver_name = "d4" if args.d4 else "pyganak"
    if args.cnf_dir:
        refs = builtin_references()
        writer.writerow(["case", "solver", "status", "verified_runs", "median_ns", "count"])
        paths = sorted(args.directory.rglob("*.cnf"))
        matched = False
        for path in paths:
            name = path.stem
            if args.filter not in name:
                continue
            matched = True
            ref = refs.get(name)
            times: list[int] = []
            computed: int | None = None
            try:
                for _ in range(args.runs):
                    val, elapsed = measure(args, path, ref)
                    if computed is not None and val != computed:
                        raise ValueError(f"{path}: inconsistent counts {computed} vs {val}")
                    computed = val
                    times.append(elapsed)
            except subprocess.TimeoutExpired:
                status, median, count_str = "limit", None, ""
            except subprocess.CalledProcessError as error:
                raise SystemExit(
                    f"{path}: exit {error.returncode} {error.stderr}"
                ) from error
            else:
                status, median, count_str = "ok", statistics.median(times), str(computed)
            writer.writerow([name, solver_name, status, len(times), median, count_str])
            sys.stdout.flush()
        if not matched:
            parser.error("no matching cases")
        return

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
                        _, elapsed = measure(args, path, case)
                        times.append(elapsed)
                except subprocess.TimeoutExpired:
                    status, median = "limit", None
                except subprocess.CalledProcessError as error:
                    raise SystemExit(
                        f"{path}: exit {error.returncode} {error.stderr}"
                    ) from error
                else:
                    status, median = "ok", statistics.median(times)
                writer.writerow([name, solver_name, status, len(times), median])
                sys.stdout.flush()
    if not matched:
        parser.error("no matching cases")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--worker"]:
        ganak(
            Path(sys.argv[2]),
            int(sys.argv[3]) if sys.argv[3] else None,
            int(sys.argv[4]) if sys.argv[4] else None,
        )
    else:
        main()
