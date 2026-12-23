"""Command line: preprocess or parse C files.

    python -m polycparser [-E] [--std gnu17] [-I dir] [-D NAME[=value]] [-U NAME] file.c ...

Without -E, prints the AST of each file as an S-expression (--check: only errors). The errors and
warnings of the semantic checks go to standard error, as `file:line:col: error[PC0801]: message`
(see SEMANTICS.md); --werror[=LIST] reports warnings (those listed) as errors, --disable=LIST
does not report the warnings and pedantic errors listed (names or codes, separated by commas).

The file `-` is standard input. For source that is not trusted, give --restrict-includes DIR for each
directory whose files it may include (else it can read any file). Messages and the AST are printed
with control characters escaped; the output of -E is the text as it is.
"""

from __future__ import annotations

import argparse
import dataclasses
import sys
import typing as t

from . import (
    UNRESTRICTED, CSemanticError, CSyntaxError, Diagnostic, Limits, PreprocessError, c, parse, parse_file, preprocess,
    preprocess_file, printable,
)
from . import semantics as polycparser_semantics
from ._safety import AST_DEPTH, recursion_limit


def _names(s: str) -> list[str]:
    return [n.strip() for n in s.split(",") if n.strip()]


def _limits(specs: list[str]) -> Limits:
    """The limits that --limit NAME=N options set. ValueError for a wrong one."""
    names = {f.name.replace("_", "-") for f in dataclasses.fields(Limits)}
    values: dict[str, int | None] = {}
    for spec in specs:
        name, eq, value = spec.partition("=")
        if spec == "none":
            values = {n.replace("-", "_"): None for n in names}
        elif name in names and eq and (value == "none" or value.isascii() and value.isdigit()):
            values[name.replace("-", "_")] = None if value == "none" else int(value)
        else:
            raise ValueError(f"--limit {spec}: expected none, or NAME=N or NAME=none, with a name of {', '.join(sorted(names))}")
    return Limits(**values)


def _print(*messages: object) -> None:
    for m in messages:
        print(printable(str(m)), file=sys.stderr)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="polycparser", description="Preprocess and parse C (C89 to C23, GNU C).")
    ap.add_argument("files", nargs="+", help="C files (-: standard input)")
    ap.add_argument("-E", dest="preprocess_only", action="store_true", help="print the preprocessed text")
    ap.add_argument("--std", default="gnu17", help="c89, c99, c11, c17, c23, gnu89, ..., gnu23 (default gnu17)")
    ap.add_argument("-I", dest="include_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("-iquote", dest="quote_include_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("-isystem", dest="system_include_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("--embed-dir", dest="embed_dirs", action="append", default=[], metavar="DIR")
    ap.add_argument("-D", dest="defines", action="append", default=[], metavar="NAME[=VALUE]")
    ap.add_argument("-U", dest="undefines", action="append", default=[], metavar="NAME")
    ap.add_argument("--compiler", help="take predefined macros and system include directories from this compiler (cc, gcc, clang)")
    ap.add_argument("--restrict-includes", action="append", metavar="DIR",
                    help="let the source include and embed only files in this directory (repeatable; the -I and system "
                         "directories must be given too; by default it can read any file)")
    ap.add_argument("--limit", dest="limits", action="append", default=[], metavar="NAME=N",
                    help="set a limit of the preprocessor (expansion-tokens, output-bytes, included-files, source-bytes, "
                         "embed-bytes, diagnostics); NAME=none: without it; none: without any")
    ap.add_argument("--ignore-line-directives", action="store_true", help="keep the real file names and lines, whatever #line says")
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
        limits = _limits(args.limits)
    except ValueError as e:
        ap.error(str(e))
    options: dict[str, t.Any] = {
        "include_dirs": args.include_dirs, "defines": args.defines, "undefines": args.undefines,
        "embed_dirs": args.embed_dirs, "limits": limits, "line_directives": not args.ignore_line_directives,
        "include_roots": args.restrict_includes if args.restrict_includes is not None else UNRESTRICTED,
    }
    if args.quote_include_dirs:
        options["quote_include_dirs"] = args.quote_include_dirs
    if args.system_include_dirs:
        options["system_include_dirs"] = args.system_include_dirs
    status = 0
    for path in args.files:
        try:
            stdin = sys.stdin.buffer.read().decode("utf-8", "surrogateescape") if path == "-" else None
            if args.preprocess_only:
                if stdin is not None:
                    pre = preprocess(stdin, std=args.std, compiler=args.compiler, **options)
                else:
                    pre = preprocess_file(path, std=args.std, compiler=args.compiler, **options)
                _print(*pre.warnings)
                sys.stdout.flush()
                sys.stdout.buffer.write(pre.text.encode("utf-8", "surrogateescape"))
                continue
            warnings: list[Diagnostic] = []
            try:
                parsing: dict[str, t.Any] = {
                    "std": args.std, "compiler": args.compiler, "preprocess": not args.no_preprocess, "typedefs": args.typedef,
                    "check": not args.no_semantics, "werror": werror, "disable": disable, "warnings": warnings, **options}
                unit = parse(stdin, **parsing) if stdin is not None else parse_file(path, **parsing)
            finally:
                _print(*warnings)
        except PreprocessError as e:
            _print(*([d for d in e.diagnostics if d.severity == "error"] or e.diagnostics))
            status = 1
            continue
        except CSyntaxError as e:
            _print(*(e.diagnostics if isinstance(e, CSemanticError) else [e]))
            status = 1
            continue
        except OSError as e:
            _print(f"{path}: {e.strerror or e}")
            status = 1
            continue
        if not args.check:
            # (Also bytes that are not UTF-8, which are surrogates: shown as \udcXX)
            with recursion_limit(AST_DEPTH):
                text = c.to_sexp(unit)
            print(printable(text))
    return status


if __name__ == "__main__":
    sys.exit(main())
