#!/usr/bin/env python3
"""Run the whole-object SV cases with a command that accepts plusargs."""
import argparse
import csv
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

CASES = [
    f"sv_{kind}_{n}"
    for kind in ("crossbar_active", "crossbar_joint", "banks_tight", "banks_over",
                 "grants_balanced", "grants_over")
    for n in ((4, 6, 8) if kind.startswith("grants") else (4, 8, 16))
] + ["sv_swap_64", "sv_swap_bad_parity_64", "sv_ring_tight_32", "sv_ring_over_32",
     "sv_masked_joint_32", "sv_weighted_exact_8", "sv_weighted_limit_8",
     "sv_weighted_bad_residue_8"]


def negative_case(case):
    return "_over_" in case or case in ("sv_swap_bad_parity_64", "sv_weighted_bad_residue_8")


def legal(case, enable, values):
    n = int(case.rsplit("_", 1)[1])
    if case == "sv_masked_joint_32":
        return (len(values) == 3 and all(0 <= v < 2**32 for v in values)
                and (int(f"{values[0]:032b}"[::-1], 2) & values[1]) == values[2])
    if case.startswith("sv_weighted_"):
        total = sum(i * v for i, v in enumerate(values, 1))
        return (len(values) == 8 and all(0 <= v < 4096 for v in values)
                and (total == 65000 if "exact" in case else total <= 65000))
    if case == "sv_swap_64":
        return (len(values) == 2 and 0 <= values[0] < 2**64
                and int.from_bytes(values[0].to_bytes(8, "little"), "big") == values[1])
    if case == "sv_ring_tight_32":
        return (len(values) == n and all(0 <= v <= 65535 for v in values)
                and sum(values) == 1048560
                and all(v + values[(i + 1) % n] <= 65535 for i, v in enumerate(values)))
    if len(values) != n or enable not in (0, 1):
        return False
    if "grants" in case:
        return (all(0 <= v < (1 << n) and v.bit_count() == n // 2 for v in values)
                and all(sum((v >> i) & 1 for v in values) == n // 2 for i in range(n)))
    ports = tuple(range(n))
    if "banks" in case:
        return tuple(sorted(values)) == ports and all(v % 2 == 0 for v in values[:n // 2])
    if not enable:
        return "joint" in case and values == ports
    return tuple(sorted(values)) == ports and all(i != v for i, v in enumerate(values))


def check(case, draws, output):
    negative = negative_case(case)
    status = "rejected" if negative else "ok"
    models = []
    for line in output.splitlines():
        line = line.removeprefix("# ").strip()
        if not line.startswith("SV_DRAW "):
            continue
        try:
            ok, enable, *values = map(int, line.split()[1:])
        except ValueError:
            return "malformed", []
        if negative:
            if ok != 0:
                return "unexpected_success", []
        elif ok == 0:
            return "randomize_failed", []
        elif ok != 1 or not legal(case, enable, tuple(values)):
            return "invalid", []
        models.append((enable, *values))
    if len(models) != draws:
        return "incomplete", []
    return status, [] if negative else models


def run(args, case, seed):
    draws = 1 if negative_case(case) else args.draws
    cmd = [arg.replace("{case}", case).replace("{seed}", str(seed)) for arg in args.command]
    cmd += [f"+CASE={case}", f"+DRAWS={draws}"]
    start = time.monotonic()
    proc = subprocess.Popen(
        cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True
    )
    try:
        output, _ = proc.communicate(timeout=args.timeout)
        status = "process_error" if proc.returncode else "completed"
    except subprocess.TimeoutExpired:
        # Terminate the simulator and any solver subprocesses together.
        os.killpg(proc.pid, signal.SIGKILL)
        output, _ = proc.communicate()
        status = "timeout"
    elapsed = time.monotonic() - start
    (args.logs / f"{case}-{seed}.log").write_bytes(output)
    models = []
    if status == "completed":
        status, models = check(case, draws, output.decode(errors="replace"))
    idle = sum(m[0] == 0 for m in models) if case.startswith("sv_crossbar_joint_") else ""
    repeats = sum(x == y for x, y in zip(models, models[1:]))
    return case, status, seed, draws, len(models), len(set(models)), idle, repeats, round(elapsed, 4)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--logs", required=True, type=Path)
    parser.add_argument("--filter", default="")
    parser.add_argument("--draws", type=int, default=1)
    parser.add_argument("--seeds", type=int, default=1, help="start fresh processes for seeds 1..N")
    parser.add_argument("--timeout", type=float, default=10)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if args.command[:1] == ["--"]:
        args.command.pop(0)
    cases = [case for case in CASES if args.filter in case]
    if not cases or not args.command or args.draws < 1 or not args.timeout > 0:
        parser.error("provide a simulator, matching cases and positive draws and timeout")
    if args.seeds < 1 or (args.seeds > 1 and not any("{seed}" in arg for arg in args.command)):
        parser.error("use a positive seed count and a {seed} placeholder for multiple runs")
    args.logs.mkdir(parents=True, exist_ok=True)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["case", "status", "run", "requested", "valid", "distinct", "idle",
                     "adjacent_repeats", "process_seconds"])
    failed = False
    for case in cases:
        for seed in range(1, args.seeds + 1):
            row = run(args, case, seed)
            writer.writerow(row)
            sys.stdout.flush()
            failed |= row[1] not in ("ok", "rejected", "timeout")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
