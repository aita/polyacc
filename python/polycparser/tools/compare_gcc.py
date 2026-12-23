"""Compare polycparser's preprocessor with GCC's, file by file.

    python3 tools/compare_gcc.py [--std gnu17] [-I DIR]... [-D NAME[=V]]... [--parse] [-j N] FILE...

For each file, both preprocess it (GCC with `gcc -std=STD -E`, the preprocessor with GCC's
predefined macros and include directories) and the outcome is one of:

  ok          both accept it and give the same tokens (with --parse, the parser then parses it)
  both-error  both reject it
  diff        both accept it, with different tokens (the first difference is shown)
  error       GCC accepts it, polycparser rejects it
  missed      GCC rejects it, polycparser accepts it
  parse-error with --parse: the C parser (with the errors of its semantic checks; with
              --werror, also their warnings) rejects polycparser's output; with --syntax, only if `gcc -fsyntax-only` accepts the file
  gcc-only    with --syntax: polycparser parses the file, `gcc -fsyntax-only` rejects it (most
              such errors need types, which polycparser does not check; not a failure)
  skip        the file needs an option this tool does not pass on (see UNSUPPORTED), or
              -pedantic-errors / -Werror (warnings that GCC makes errors)

With --syntax (implies --parse), the parser is compared with `gcc -fsyntax-only`, with
-pedantic-errors in the ISO dialects (which the parser follows there), rather than with `gcc -E`.

Options of GCC's testsuite (`dg-options` comments) are honoured: -std=, -ansi, -D, -U, -I and
-trigraphs. Run it on gcc/testsuite/gcc.dg/cpp, c-c++-common/cpp and gcc.c-torture of a GCC
source tree, or on any C files.
"""

from __future__ import annotations

import argparse
import collections
import multiprocessing
import os
import re
import shlex
import subprocess
import sys
import traceback

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src"))

import polycparser  # noqa: E402
from polycparser.preprocessor import PreprocessError, Preprocessor, _decode_ucns, _File, parse_std  # noqa: E402

UNSUPPORTED = (
    "-traditional", "-traditional-cpp", "-fpreprocessed", "-fdirectives-only", "-C", "-CC", "-dD", "-dM",
    "-dN", "-dI", "-dU", "-lang-asm", "-x", "-fno-dollars-in-identifiers", "-fextended-identifiers",
    "-fno-extended-identifiers", "-finput-charset", "-fexec-charset", "-fwide-exec-charset", "-imacros",
    "-include", "-remap", "-H", "-fworking-directory", "-ftabstop", "-fno-show-column", "-M", "-MM", "-MD",
    "-nostdinc", "-undef", "-std=c++", "-std=gnu++", "-fopenmp", "-fopenacc", "-mavx", "-msse",
)

ARGS: argparse.Namespace


def testsuite_options(path: str) -> list[str]:
    """The options of a GCC test (dg-options and dg-additional-options for C)."""
    with open(path, errors="replace") as f:
        text = f.read()
    opts: list[str] = []
    for m in re.finditer(r'dg-(?:additional-)?options\s+("[^"]*"|\S+)(\s*\{[^}]*\})?', text):
        target = m.group(2) or ""
        if "c++" in target and "target c " not in target and "{ target c }" not in target:
            continue
        try:
            opts += shlex.split(m.group(1).strip('"'))
        except ValueError:
            opts += m.group(1).strip('"').split()
    return opts


def tokens(text: str, std: str) -> list[str]:
    """The tokens of preprocessed text (in dialect std), without linemarkers and other directive
    lines."""
    lines = [ln for ln in text.split("\n") if not ln.lstrip().startswith("#")]
    f = _File("x", "x")
    lexer = Preprocessor(std)
    return [_decode_ucns(t.text) if t.kind == 0 else t.text for t in lexer._lex("\n".join(lines), f)[:-1]]


def compare(path: str) -> tuple[str, str, str]:
    opts = testsuite_options(path) if ARGS.testsuite else []
    std, defs, undefs, idirs, trigraphs = ARGS.std, list(ARGS.D), [], list(ARGS.I), None
    for o in opts:
        if any(o == u or o.startswith(u + "=") or (u.startswith("-std") and o.startswith(u)) for u in UNSUPPORTED):
            return path, "skip", ""
        if o.startswith(("-pedantic-errors", "-Werror")):
            return path, "skip", ""
        if o.startswith("-std="):
            std = o[5:]
        elif o == "-ansi":
            std = "c89"
        elif o.startswith("-D"):
            defs.append(o[2:])
        elif o.startswith("-U"):
            undefs.append(o[2:])
        elif o.startswith("-I"):
            idirs.append(os.path.join(os.path.dirname(path), o[2:]))
        elif o == "-trigraphs":
            trigraphs = True
    try:
        parse_std(std)
    except ValueError:
        return path, "skip", ""
    gstd = {"c23": "c2x", "gnu23": "gnu2x"}.get(std, std)
    pre = Preprocessor.from_compiler(gstd, ARGS.gcc, include_dirs=idirs, defines=defs, undefines=undefs,
                                     trigraphs=trigraphs, cache=False)
    gargs = [ARGS.gcc, f"-std={gstd}", "-E", "-w"] + ["-D" + d for d in defs] + ["-U" + u for u in undefs]
    gargs += (["-trigraphs"] if trigraphs else []) + [x for d in idirs for x in ("-I", d)] + [path]
    g = subprocess.run(gargs, capture_output=True, text=True, errors="surrogateescape", cwd=os.path.dirname(path) or ".")
    try:
        r = pre.preprocess_file(path)
    except PreprocessError as e:
        return path, ("both-error" if g.returncode else "error"), str(e)[:300]
    except Exception:
        return path, "crash", traceback.format_exc()[-600:]
    if g.returncode:
        return path, "missed", " | ".join(ln for ln in g.stderr.splitlines() if "error" in ln)[:300]
    a, b = tokens(g.stdout, std), tokens(r.text, std)
    if a != b:
        n = next((k for k in range(min(len(a), len(b))) if a[k] != b[k]), min(len(a), len(b)))
        return path, "diff", f"at token {n}: gcc {a[max(n - 5, 0):n + 5]} ours {b[max(n - 5, 0):n + 5]}"
    if ARGS.parse or ARGS.syntax:
        try:
            checks = polycparser._Checks(not ARGS.no_check, ARGS.werror, (), None)
            polycparser._parse_preprocessed(r, r.text, path, std, (), checks)
        except polycparser.CSyntaxError as e:
            if ARGS.syntax and gcc_syntax_errors(gargs, gstd, path):
                return path, "both-error", str(e)[:300]
            return path, "parse-error", str(e)[:600]
        except Exception:
            return path, "crash", traceback.format_exc()[-600:]
        if ARGS.syntax:
            errs = gcc_syntax_errors(gargs, gstd, path)
            if errs:
                return path, "gcc-only", errs[:300]
    return path, "ok", ""


def gcc_syntax_errors(gargs: list[str], gstd: str, path: str) -> str:
    """The errors of `gcc -fsyntax-only` with the options of gargs (a `gcc -E` command), with
    -pedantic-errors in the ISO dialects."""
    args = [a for a in gargs if a not in ("-E", "-w")] + ["-fsyntax-only"]
    if not gstd.startswith("gnu"):
        args.append("-pedantic-errors")
    g = subprocess.run(args, capture_output=True, text=True, errors="surrogateescape", cwd=os.path.dirname(path) or ".")
    if not g.returncode:
        return ""
    return " | ".join(ln for ln in g.stderr.splitlines() if "error" in ln) or g.stderr[:300]


def main() -> int:
    global ARGS
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("files", nargs="+")
    ap.add_argument("--std", default="gnu17")
    ap.add_argument("-I", action="append", default=[], type=os.path.abspath)
    ap.add_argument("-D", action="append", default=[])
    ap.add_argument("--gcc", default="gcc")
    ap.add_argument("--parse", action="store_true", help="also parse the output with the C parser")
    ap.add_argument("--syntax", action="store_true", help="compare the parser with gcc -fsyntax-only (implies --parse)")
    ap.add_argument("--no-check", action="store_true", help="parse without the semantic checks")
    ap.add_argument("--werror", action="store_true",
                    help="count the warnings of the semantic checks (constant evaluation) as errors")
    ap.add_argument("--testsuite", action="store_true", help="honour the dg-options of GCC tests")
    ap.add_argument("-j", type=int, default=os.cpu_count() or 1)
    ARGS = ap.parse_args()
    files = [os.path.abspath(f) for f in ARGS.files]
    with multiprocessing.Pool(ARGS.j) as pool:
        results = pool.map(compare, files, chunksize=4)
    for path, status, msg in results:
        if status not in ("ok", "both-error", "skip", "gcc-only"):
            print(f"{status}: {path}: {msg}")
    counts = collections.Counter(status for _, status, _ in results)
    print(ARGS.std, dict(counts))
    return 0 if set(counts) <= {"ok", "both-error", "skip", "gcc-only"} else 1


if __name__ == "__main__":
    sys.exit(main())
