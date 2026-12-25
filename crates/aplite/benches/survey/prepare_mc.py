"""Extract Model Counting Competition inputs (manifest subset or full archive, Python 3.11+)."""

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


def verify_archive(path: Path, digest: str) -> None:
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise SystemExit(f"Incorrect SHA-256 for {path}")


def prepare(
    directory: Path,
    year: int,
    *,
    extract_all: bool = False,
    tracks: set[str] | None = None,
    output_dir: Path | None = None,
    overwrite: bool = False,
) -> int:
    out = output_dir or directory
    out.mkdir(parents=True, exist_ok=True)
    selected_tracks = {
        t: info for t, info in ARCHIVES[year].items() if tracks is None or t in tracks
    }
    if not selected_tracks:
        return 0
    extracted = 0
    if extract_all:
        for _track, (name, digest) in selected_tracks.items():
            path = directory / f"{name}.tar"
            verify_archive(path, digest)
            with tarfile.open(path) as archive:
                for member in sorted(archive.getmembers(), key=lambda m: m.name):
                    if not member.isfile() or not member.name.endswith(".cnf.xz"):
                        continue
                    filename = Path(member.name).name.removesuffix(".xz")
                    dest = out / filename
                    if dest.exists() and not overwrite:
                        extracted += 1
                        continue
                    src = archive.extractfile(member)
                    if src is None:
                        continue
                    with src, lzma.open(src, "rb") as decompressed, dest.open("wb") as dst:
                        while chunk := decompressed.read(1 << 20):
                            dst.write(chunk)
                    extracted += 1
        return extracted

    cases = []
    for suite in suites(year):
        filename = suite.replace("-", "_") + ".csv"
        with Path(__file__).with_name(filename).open() as source:
            cases.extend(csv.DictReader(source))
    if len({(c["track"], c["id"]) for c in cases}) != len(cases):
        raise SystemExit(f"Duplicate MC {year} instance")
    if {c["track"] for c in cases} != set(ARCHIVES[year]):
        raise SystemExit(f"Missing or unexpected MC {year} track")
    for track, (name, digest) in selected_tracks.items():
        path = directory / f"{name}.tar"
        verify_archive(path, digest)
        root = f"./{name}" if year <= 2023 else name
        with tarfile.open(path) as archive:
            for case in cases:
                if case["track"] != track:
                    continue
                filename = f"mc{year}_track{track}_{case['id']}.cnf"
                dest = out / filename
                if dest.exists() and not overwrite:
                    extracted += 1
                    continue
                with archive.extractfile(f"{root}/{filename}.xz") as member:
                    dest.write_bytes(lzma.decompress(member.read()))
                extracted += 1
    return extracted


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="directory containing the MC .tar archives")
    year_group = parser.add_mutually_exclusive_group(required=True)
    year_group.add_argument("--year", type=int, choices=ARCHIVES, action="append")
    year_group.add_argument("--all-years", action="store_true", help="process all MC 2020-2026 years")
    parser.add_argument(
        "--all",
        dest="extract_all",
        action="store_true",
        help="extract every .cnf.xz in the verified archive(s) instead of only the manifest subset",
    )
    parser.add_argument(
        "--track",
        choices=("1", "3"),
        action="append",
        help="restrict extraction to the given track(s)",
    )
    parser.add_argument(
        "--output",
        type=Path,
        help="optional destination directory for extracted .cnf files (defaults to directory)",
    )
    parser.add_argument(
        "--overwrite",
        action="store_true",
        help="re-extract even when the destination .cnf already exists",
    )
    args = parser.parse_args()
    years = sorted(ARCHIVES) if args.all_years else args.year
    tracks = set(args.track) if args.track else None
    total = 0
    for year in years:
        total += prepare(
            args.directory,
            year,
            extract_all=args.extract_all,
            tracks=tracks,
            output_dir=args.output,
            overwrite=args.overwrite,
        )
    if args.extract_all:
        print(f"Prepared {total} CNF files in {args.output or args.directory}")
