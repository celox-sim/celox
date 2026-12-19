#!/usr/bin/env python3
"""Present 32-bit array indices in cvc5 replies as hex for Verilator 5.054."""
import re
import subprocess
import sys

INDEX = re.compile(r"(\(select\s+\w+\s+)#b([01]{32})\)")


def normalize(line):
    return INDEX.sub(lambda m: f"{m[1]}#x{int(m[2], 2):08x})", line)


if __name__ == "__main__":
    # Pass SMT input directly through stdin. Only change the spelling of
    # array indices in the model, leaving status and data bits intact.
    with subprocess.Popen(
        ["cvc5", "--lang=smt2", "--incremental"], stdout=subprocess.PIPE, text=True
    ) as solver:
        for line in solver.stdout:
            print(normalize(line), end="", flush=True)
        sys.exit(solver.wait())
