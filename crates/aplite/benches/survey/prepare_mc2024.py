"""Extract all three MC 2024 suites with the original command line."""

import sys
from pathlib import Path

from prepare_mc import prepare

if __name__ == "__main__":
    prepare(Path(sys.argv[1]), 2024)
