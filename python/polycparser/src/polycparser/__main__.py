"""Command line: preprocess or parse C files.

    python -m polycparser [-E] [--std gnu17] [-I dir] [-D NAME[=value]] [-U NAME] file.c ...

Without -E, prints the AST of each file as an S-expression (--check: only errors). The errors and
warnings of the semantic checks go to standard error, as `file:line:col: error[PC0801]: message`
(see SEMANTICS.md); --werror[=LIST] reports warnings (those listed) as errors, --disable=LIST
does not report the warnings and pedantic errors listed (names or codes, separated by commas).
"""

from __future__ import annotations

import argparse
import sys
import typing as t

from . import CSyntaxError, Diagnostic, PreprocessError, c, parse_file, preprocess_file
from . import semantics as polycparser_semantics


def _names(s: str) -> list[str]:
    return [n.strip() for n in s.split(",") if n.strip()]


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="polycparser", description="Preprocess and parse C (C89 to C23, GNU C).")
    ap.add_argument("files", nargs="+")
    ap.add_argument("-E", dest="preprocess_only", action="store_true", help="print the preprocessed text")
    ap.add_argument("--std", default="gnu17", help="c89, c99, c11, c17, c23, gnu89, ..., gnu23 (default gnu17)")
    ap.add_argument("-I", dest="include_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("-iquote", dest="quote_include_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("-isystem", dest="system_include_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("--embed-dir", dest="embed_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("-D", dest="defines", action="append", default=[], metavar="NAME[=VALUE]")
    ap.add_argument("-U", dest="undefines", action="append", default=[], metavar="NAME")
    ap.add_argument("--compiler", help="take predefined macros and system include directories from this compiler (cc, gcc, clang)")
    ap.add_argument("--no-preprocess", action="store_true", help="parse the files as they are (already preprocessed)")
    ap.add_argument("--typedef", action="append", default=[], help="a typedef name declared beforehand")
    ap.add_argument("--check", action="store_true", help="print only errors")
    ap.add_argument("--no-semantics", action="store_true", help="only parse: skip the semantic checks")
    ap.add_argument("--werror", action="store_true",
                    help="report warnings of the semantic checks as errors (--werror=LIST: only those listed)")
    ap.add_argument("--disable", action="append", default=[], metavar="LIST",
                    help="do not report these warnings or pedantic errors (names or codes, separated by commas)")
    # --werror=LIST (argparse would take the file after a bare --werror for an optional value)
    argv = sys.argv[1:] if argv is None else argv
    listed = [n for a in argv if a.startswith("--werror=") for n in _names(a[len("--werror="):])]
    args = ap.parse_args([a for a in argv if not a.startswith("--werror=")])
    werror: bool | list[str] = listed or args.werror
    disable = [n for d in args.disable for n in _names(d)]
    try:
        polycparser_semantics.levels(werror, disable)
    except ValueError as e:
        ap.error(str(e))
    options: dict[str, t.Any] = {
        "include_dirs": args.include_dirs, "defines": args.defines, "undefines": args.undefines,
        "embed_dirs": args.embed_dirs,
    }
    if args.quote_include_dirs:
        options["quote_include_dirs"] = args.quote_include_dirs
    if args.system_include_dirs:
        options["system_include_dirs"] = args.system_include_dirs
    status = 0
    for path in args.files:
        try:
            if args.preprocess_only:
                pre = preprocess_file(path, std=args.std, compiler=args.compiler, **options)
                for d in pre.warnings:
                    print(d, file=sys.stderr)
                sys.stdout.flush()
                sys.stdout.buffer.write(pre.text.encode("utf-8", "surrogateescape"))
                continue
            warnings: list[Diagnostic] = []
            try:
                unit = parse_file(path, std=args.std, compiler=args.compiler, preprocess=not args.no_preprocess,
                                  typedefs=args.typedef, check=not args.no_semantics, werror=werror, disable=disable,
                                  warnings=warnings, **options)
            finally:
                for d in warnings:
                    print(d, file=sys.stderr)
        except PreprocessError as e:
            print(e, file=sys.stderr)
            status = 1
            continue
        except CSyntaxError as e:
            print(e, file=sys.stderr)
            status = 1
            continue
        if not args.check:
            # (Bytes that are not UTF-8 are surrogates, which cannot be printed: shown as \udcXX)
            print(c.to_sexp(unit).encode("utf-8", "backslashreplace").decode("utf-8"))
    return status


if __name__ == "__main__":
    sys.exit(main())
