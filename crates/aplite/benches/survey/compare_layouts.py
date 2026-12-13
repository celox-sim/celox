"""Compare two ordering costs on the same sparse MC 2024 clause networks."""

import csv
import random
import sys
from pathlib import Path


def clauses(path: Path) -> list[int]:
    """One factor per DIMACS clause. Signs do not change the shared indices."""
    factors = []
    for line in path.read_text().splitlines():
        fields = line.split()
        if not fields or fields[0] == "c":
            continue
        if fields[0] == "p":
            count = int(fields[3])
            continue
        assert fields[-1] == "0"
        mask = 0
        for literal in fields[:-1]:
            mask |= 1 << (abs(int(literal)) - 1)
        factors.append(mask)
    assert len(factors) == count
    return factors


def costs(order: list[int]) -> tuple[int, int, int]:
    """Total span, dense entries across cuts, peak number of shared bits."""
    suffix = [0] * len(order)
    for i in range(len(order) - 2, -1, -1):
        suffix[i] = suffix[i + 1] | order[i + 1]
    prefix = span = entries = peak = 0
    for i in range(len(order) - 1):
        prefix |= order[i]
        width = (prefix & suffix[i]).bit_count()
        span += width
        entries += 1 << width
        peak = max(peak, width)
    return span, entries, peak


def optimize(factors: list[int], objective: int) -> tuple[int, int, int]:
    # Recreate identical starts and proposals for both objectives.
    rng = random.Random(42)
    best = costs(factors)
    for _ in range(8):
        order = factors.copy()
        rng.shuffle(order)
        current = costs(order)
        for _ in range(2048):
            i, j = rng.sample(range(len(order)), 2)
            order[i], order[j] = order[j], order[i]
            trial = costs(order)
            if trial[objective] <= current[objective]:
                current = trial
            else:
                order[i], order[j] = order[j], order[i]
        if current[objective] < best[objective]:
            best = current
    return best


def compare(directory: Path) -> None:
    writer = csv.writer(sys.stdout)
    writer.writerow(["case", "objective", "span", "dense_entries", "peak_bits"])
    for number in range(28, 32):
        name = f"mc2024_track1_{number:03}"
        factors = clauses(directory / f"{name}.cnf")
        writer.writerow([name, "input", *costs(factors)])
        for index, label in enumerate(["span", "entries"]):
            writer.writerow([name, label, *optimize(factors, index)])


if __name__ == "__main__":
    compare(Path(sys.argv[1]))
