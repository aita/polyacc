"""Generate the parsers of polycparser (src/polycparser/c.py and c_pp.py) with polypact, and the source
of their optional extension modules (_polypact_c.pyx and _polypact_c_pp.pyx, built by setup.py with
Cython).

    python3 generate.py [OUTPUT_DIR]

polypact is the one in $POLYPACT, else `polypact` on PATH, else built from this repository with
cargo. The grammars are examples/c/c.polypact and examples/c/c_pp.polypact of the repository.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
GRAMMARS = ("c.polypact", "c_pp.polypact")


def polypact_command() -> list[str]:
    exe = os.environ.get("POLYPACT") or shutil.which("polypact")
    if exe:
        return [exe]
    if os.path.exists(os.path.join(REPO, "Cargo.toml")):
        return ["cargo", "run", "--quiet", "--release", "--manifest-path", os.path.join(REPO, "Cargo.toml"), "--"]
    raise SystemExit("polypact not found: set POLYPACT or put polypact on PATH")


def generate(out_dir: str) -> None:
    cmd = polypact_command()
    for g in GRAMMARS:
        spec = os.path.join(REPO, "examples", "c", g)
        subprocess.run(cmd + ["build", spec, "--target", "python", "--cython", "-o", out_dir], check=True)


if __name__ == "__main__":
    generate(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "src", "polycparser"))
