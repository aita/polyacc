"""Generate the parsers of polycparser (src/polycparser/c.py and c_pp.py) with polyacc, and the source
of their optional extension modules (_polyacc_c.pyx and _polyacc_c_pp.pyx, built by setup.py with
Cython).

    python3 generate.py [OUTPUT_DIR]

polyacc is the one in $POLYACC, else `polyacc` on PATH, else built from this repository with
cargo. The grammars are examples/c/c.polyacc and examples/c/c_pp.polyacc of the repository.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
GRAMMARS = ("c.polyacc", "c_pp.polyacc")


def polyacc_command() -> list[str]:
    exe = os.environ.get("POLYACC") or shutil.which("polyacc")
    if exe:
        return [exe]
    if os.path.exists(os.path.join(REPO, "Cargo.toml")):
        return ["cargo", "run", "--quiet", "--release", "--manifest-path", os.path.join(REPO, "Cargo.toml"), "--"]
    raise SystemExit("polyacc not found: set POLYACC or put polyacc on PATH")


def generate(out_dir: str) -> None:
    cmd = polyacc_command()
    for g in GRAMMARS:
        spec = os.path.join(REPO, "examples", "c", g)
        subprocess.run(cmd + ["build", spec, "--target", "python", "--cython", "-o", out_dir], check=True)


if __name__ == "__main__":
    generate(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "src", "polycparser"))
