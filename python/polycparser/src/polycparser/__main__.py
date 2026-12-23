"""Command line: preprocess or parse C files.

    python -m polycparser [-E] [--std gnu17] [-I dir] [-D NAME[=value]] [-U NAME] file.c ...

Without -E, prints the AST of each file as an S-expression (--check: only errors).
"""

from __future__ import annotations

import argparse
import sys
import typing as t

from . import CSyntaxError, PreprocessError, c, parse_file, preprocess_file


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
    args = ap.parse_args(argv)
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
            unit = parse_file(path, std=args.std, compiler=args.compiler, preprocess=not args.no_preprocess,
                              typedefs=args.typedef, check=not args.no_semantics, **options)
        except PreprocessError as e:
            print(e, file=sys.stderr)
            status = 1
            continue
        except CSyntaxError as e:
            print(e, file=sys.stderr)
            status = 1
            continue
        if not args.check:
            print(c.to_sexp(unit))
    return status


if __name__ == "__main__":
    sys.exit(main())
