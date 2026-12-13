"""Extract the selected Model Counting Competition 2024 inputs (Python 3.11+)."""

import csv
import hashlib
import lzma
import sys
import tarfile
from pathlib import Path

ARCHIVES = {
    "1": (
        "mc2024-track1-mc_competition",
        "63361fc3ac1b0fe512bc44e56524a65fc3ca81472a202046b8e50d15e76c7367",
    ),
    "3": (
        "mc2024-track3-pmc_competition",
        "85b469c6441ca33787e39b909a491b8b794c9ac2de36cb4b4746faef80eb483e",
    ),
}


def prepare(directory: Path) -> None:
    cases = []
    for filename in ("mc2024.csv", "mc2024_extra.csv", "mc2024_wide.csv"):
        with Path(__file__).with_name(filename).open() as source:
            cases.extend(csv.DictReader(source))
    if len({(c["track"], c["id"]) for c in cases}) != len(cases):
        raise SystemExit("Duplicate MC 2024 instance")
    for track, (name, digest) in ARCHIVES.items():
        path = directory / f"{name}.tar"
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
                raise SystemExit(f"Incorrect SHA-256 for {path}")
        with tarfile.open(path) as archive:
            for case in cases:
                if case["track"] != track:
                    continue
                filename = f"mc2024_track{track}_{case['id']}.cnf"
                with archive.extractfile(f"{name}/{filename}.xz") as member:
                    (directory / filename).write_bytes(lzma.decompress(member.read()))


if __name__ == "__main__":
    prepare(Path(sys.argv[1]))
