"""Celox command adapter for the pinned sv-tests BaseRunner.

The official runner supplies metadata, timeouts and result judgement.
"""

import json
import os
import re
import shutil
import subprocess
from pathlib import Path

from BaseRunner import BaseRunner


DPI_EXTENSIONS = (".c", ".cc", ".cpp", ".cxx", ".C")


# The upstream generators name individual built-in tools for these targets.
CORE_ELABORATION_CASES = {
    "generated/fusesoc/ibex-sim.sv",
    "generated/fusesoc/veer-eh1-sim.sv",
    "generated/fusesoc/veer-eh1-synth.sv",
    "generated/veer-config/veer-el2_sim/veer-el2_sim.sv",
    "generated/veer-config/veer-el2_synth/veer-el2_synth.sv",
}


def known_missing_include(path, params):
    """Keep reviewed malformed upstream fixtures as tool failures, not skips."""
    issues = json.loads((Path(__file__).resolve().parents[1] / "input-issues.json").read_text())
    case = os.environ.get("CELOX_SV_TESTS_CASE")
    issue = issues["cases"].get(case)
    if not issue or params["should_fail"] != "0":
        return False
    root = Path(os.environ["TESTS_DIR"]).resolve().parent
    paths = issue.get("missing_includes") or ([issue["missing_include"]] if "missing_include" in issue else [])
    if path not in {root / relative for relative in paths}:
        return False
    revision = subprocess.check_output(["git", "-C", str(root), "rev-parse", "HEAD"], text=True).strip()
    return revision == issues["revision"]


def ivtest_sdf_corner(root, params):
    """Recover the original -T option dropped by generators/ivtest."""
    case = Path(os.environ.get("CELOX_SV_TESTS_CASE", ""))
    if case.parent != Path("generated/ivtest"):
        return None
    if case.name != params["name"] + ".sv" or len(params["files"]) != 1:
        raise ValueError(f"unexpected ivtest metadata for {case}")
    source = Path(params["files"][0]).relative_to(root)
    # The generator names a case <list>_<sanitized source stem>_iv.
    # Only the list field supplies a corner, never the name or HDL.
    suffix = "_" + re.sub(r"\W", "", source.stem) + "_iv"
    if not case.stem.endswith(suffix):
        raise ValueError(f"ivtest metadata disagrees with source for {case}")
    listing = root / (case.stem.removesuffix(suffix) + ".list")
    corners = set()
    with listing.open() as lines:
        for raw in lines:
            line = raw.partition("#")[0]
            # Match the generator's exclusions for continuations and NI rows.
            if line.endswith("\\\n"):
                next(lines, None)
                continue
            fields = line.split()
            if len(fields) < 3 or fields[0] != source.stem or fields[1].startswith("NI"):
                continue
            if Path(fields[2]) / (fields[0] + ".v") != source:
                continue
            flags = fields[1].split(",")[1:]
            corners.update({flag[2:] for flag in flags if flag in ("-Tmin", "-Ttyp", "-Tmax")} or {None})
    # Identical duplicates occur in the pinned lists. Missing or contradictory
    # records are infrastructure errors, including for negative cases.
    if len(corners) != 1:
        raise ValueError(f"missing or conflicting ivtest records for {source} in {listing}")
    return corners.pop()


def prepare_ivtest_runtime(root, tmp_dir):
    """Reproduce ivtest's relative data and output paths in the case's own cwd."""
    for name in ("work", "log"):
        (tmp_dir / name).mkdir()
    # These directories hold the memory images, text/binary inputs and delay
    # annotations alongside HDL passed separately in the ordered file list.
    for name in ("ivltests", "contrib"):
        case_data = tmp_dir / name
        case_data.mkdir()
        with os.scandir(root / name) as entries:
            for entry in entries:
                if entry.name.lower().endswith((".dat", ".hex", ".rom", ".txt", ".in", ".sdf")) and entry.is_file():
                    shutil.copyfile(entry.path, case_data / entry.name)


class celox(BaseRunner):
    def __init__(self):
        super().__init__(
            name="celox",
            executable=os.environ["CELOX_SV_TESTS_DRIVER"],
            supported_features={"preprocessing", "parsing", "elaboration", "simulation"},
        )
        self.allowed_extensions.extend(DPI_EXTENSIONS)
        self.url = "https://github.com/celox-sim/celox"

    def get_mode(self, params):
        mode = super().get_mode(params)
        if (mode is None and params.get("results_group") == "cores"
                and os.environ.get("CELOX_SV_TESTS_CASE") in CORE_ELABORATION_CASES
                and "elaboration" in params["type"].split()):
            return "elaboration"
        return mode

    def prepare_run_cb(self, tmp_dir, params):
        self.cmd = [
            self.executable,
            "--mode", params["mode"],
            "--state-mode", os.environ["CELOX_SV_STATE_MODE"],
        ]
        if params["mode"] == "simulation":
            if params.get("results_group") == "imported" and "ivtest" in params["tags"].split():
                ivtest = Path(os.environ["THIRD_PARTY_DIR"]) / "tools/icarus/ivtest"
                corner = ivtest_sdf_corner(ivtest, params)
                if corner:
                    self.cmd += ["--sdf-corner", corner]
                prepare_ivtest_runtime(ivtest, Path(tmp_dir))
            for variant in params["simvariants"]:
                self.cmd += ["--simvariant", variant]
        if params["top_module"]:
            self.cmd += ["--top", params["top_module"]]
        for define in params["defines"]:
            self.cmd += ["--define", define]
        for directory in params["incdirs"]:
            path = Path(directory).resolve()
            if not path.is_dir() and not known_missing_include(path, params):
                raise FileNotFoundError(f"include directory is unavailable: {path}")
            self.cmd += ["--include", str(path)]
        hdl = []
        for source in params["files"]:
            path = Path(source).resolve()
            if not path.is_file():
                raise FileNotFoundError(f"source file is unavailable: {path}")
            if path.suffix in DPI_EXTENSIONS:
                if params["mode"] == "simulation":
                    self.cmd += ["--dpi-source", str(path)]
            else:
                hdl.append(str(path))
        if len(hdl) > 1 and params.get("results_group") in ("imported", "cores"):
            self.cmd.append("--single-unit")
        self.cmd += ["--", *hdl]
