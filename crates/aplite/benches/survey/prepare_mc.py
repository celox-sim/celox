"""Extract the selected Model Counting Competition inputs (Python 3.11+)."""

import argparse
import csv
import hashlib
import lzma
import tarfile
from pathlib import Path

ARCHIVES = {
    2020: {
        "1": (
            "mc2020-track1-mc_competition",
            "2e3751c31aa21489851bcd91f078fb160338bb1919c8a022d0f3c04913a31977",
        ),
    },
    2021: {
        "1": (
            "mc2021-track1-mc_competition",
            "1102923e64db8b27eaaaa25b95f7de17b92c780af9fdcab02867af79d5573d5f",
        ),
    },
    2022: {
        "1": (
            "mc2022-track1-mc_competition",
            "53d3a0a6ea429b31396a3bc3eb833361f4530e0c5611bf348432a2cdfd6fb46a",
        ),
        "3": (
            "mc2022-track3-pmc_competition",
            "aa317645248ccfa5d6f370f0f756efd855d4768e7e3c50c5f7efc9606607a6f5",
        ),
    },
    2023: {
        "1": (
            "mc2023-track1-mc_competition",
            "169732f0ff11bd85f30a89a49a5d9dd567b6817b8850d3ec20db8abd70700851",
        ),
        "3": (
            "mc2023-track3-pmc_competition",
            "e3a094abd4d8cd2e5ea3eb5adef08b9ce013f720ea0d26454a89a84175a6c376",
        ),
    },
    2024: {
        "1": (
            "mc2024-track1-mc_competition",
            "63361fc3ac1b0fe512bc44e56524a65fc3ca81472a202046b8e50d15e76c7367",
        ),
        "3": (
            "mc2024-track3-pmc_competition",
            "85b469c6441ca33787e39b909a491b8b794c9ac2de36cb4b4746faef80eb483e",
        ),
    },
    2025: {
        "1": (
            "mc2025_track1_all",
            "ee097e79d8b1c863f8e57a7db8433451201c47fce82f912e4a011351c8a537d2",
        ),
        "3": (
            "mc2025_track3_all",
            "4950b91ea49bd90d2f54f5c2a540dccd22ff2afcba317bc41889240d52b330b4",
        ),
    },
    2026: {
        "1": (
            "mc2026_track1_public",
            "30766e5e4e69bcca2d5d2b33ab4884cedd4dd5362e3dd72361b5cd68e9270a03",
        ),
        "3": (
            "mc2026_track3_public",
            "d830b94c5ae2d5d4ad0b41697e2e638259a97e25bc0b538255e278bdb1c57ab4",
        ),
    },
}


def suites(year: int) -> tuple[str, ...]:
    if year == 2024:
        return ("mc2024", "mc2024-extra", "mc2024-wide")
    return (f"mc{year}",)


def prepare(directory: Path, year: int) -> None:
    cases = []
    for suite in suites(year):
        filename = suite.replace("-", "_") + ".csv"
        with Path(__file__).with_name(filename).open() as source:
            cases.extend(csv.DictReader(source))
    if len({(c["track"], c["id"]) for c in cases}) != len(cases):
        raise SystemExit(f"Duplicate MC {year} instance")
    if {c["track"] for c in cases} != set(ARCHIVES[year]):
        raise SystemExit(f"Missing or unexpected MC {year} track")
    for track, (name, digest) in ARCHIVES[year].items():
        path = directory / f"{name}.tar"
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
                raise SystemExit(f"Incorrect SHA-256 for {path}")
        root = f"./{name}" if year <= 2023 else name
        with tarfile.open(path) as archive:
            for case in cases:
                if case["track"] != track:
                    continue
                filename = f"mc{year}_track{track}_{case['id']}.cnf"
                with archive.extractfile(f"{root}/{filename}.xz") as member:
                    (directory / filename).write_bytes(lzma.decompress(member.read()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--year", type=int, choices=ARCHIVES, required=True)
    args = parser.parse_args()
    prepare(args.directory, args.year)
