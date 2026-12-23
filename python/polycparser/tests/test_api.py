"""Tests of the package API: parse, parse_file, preprocess, error locations and the CLI."""

from __future__ import annotations

import contextlib
import io
import os
import tempfile

import polycparser
from polycparser import CSyntaxError, PreprocessError, c
from polycparser.__main__ import main

# Preprocessing, then parsing with typedef names from the headers
FILES = {
    "inc/types.h": "#ifndef TYPES_H\n#define TYPES_H\ntypedef unsigned long size_t;\ntypedef struct node node;\n#endif\n",
    "inc/macros.h": "#define MAX(a, b) ((a) > (b) ? (a) : (b))\n#define countof(x) (sizeof (x) / sizeof *(x))\n",
}
SRC = """#include <types.h>
#include "macros.h"
struct node { node *next; size_t n; };
size_t f(node *p) { size_t m = 0; for (; p; p = p->next) m = MAX(m, p->n); return m + countof("ab"); }
"""
unit = polycparser.parse(SRC, filename="main.c", include_dirs=["inc"], files=FILES)
assert len(unit.decls) == 4, c.to_sexp(unit)
assert isinstance(unit.decls[3], c.FuncDef)
assert "TYPE_NAME" not in c.to_sexp(unit)

# Dialects
assert polycparser.features("gnu11") == c.Features(std=c.Std.C11, gnu=True)
assert polycparser.features("ansi") == c.Features(std=c.Std.C89, gnu=False)
polycparser.parse("int f(void) { return ({ 1; }); }", std="gnu99")
try:
    polycparser.parse("int f(void) { return ({ 1; }); }", std="c99", filename="m.c")
    raise AssertionError("expected an error")
except CSyntaxError as e:
    assert (e.file, e.line) == ("m.c", 1), e

# Syntax errors are located in the source file, through includes and macros
FILES2 = {"h.h": "int a;\n\n\nint b c;\n", "m.c": '#include "h.h"\n#define X int\nX y;\n\n\nX z\n'}
try:
    polycparser.parse_file("m.c", files=FILES2)
    raise AssertionError("expected an error")
except CSyntaxError as e:
    assert (e.file, e.line, e.col) == ("h.h", 4, 7), (str(e), e.file, e.line, e.col)
    assert e.message == "unexpected IDENT", e.message
try:
    polycparser.parse('int a;\n#define X int\n\n\n\n\n\n\n\n\n\n\n\nX z\n', filename="m.c")
    raise AssertionError("expected an error")
except CSyntaxError as e:
    assert (e.file, e.line) == ("m.c", 14), str(e)
    assert str(e).startswith("m.c:14:"), str(e)

# Preprocessing errors
try:
    polycparser.parse('#include "missing.h"\n', filename="m.c")
    raise AssertionError("expected an error")
except PreprocessError as e:
    assert e.diagnostics[0].message.startswith("missing.h: No such file or directory (only files in the allowed")

# Already preprocessed input
unit = polycparser.parse('# 1 "x.c"\ntypedef int T;\nT v;\n', preprocess=False)
assert len(unit.decls) == 2

# preprocess
r = polycparser.preprocess("#define N 3\nint a[N];\n", defines=["M=1"])
assert "int a[3];" in r.text and r.macros["N"] == "N 3" and r.macros["M"] == "M 1"

# parse_directives: the directives as an AST, without running them
f = polycparser.parse_directives("#include <stdio.h>\n#if X\nint a;\n#endif\n")
assert len(f.parts) == 2, polycparser.c_pp.to_sexp(f)

# Files on disk, and the command line
with tempfile.TemporaryDirectory() as d:
    path = os.path.join(d, "t.c")
    with open(path, "w") as fh:
        fh.write("#define T int\nT main(void) { return 0; }\n")
    unit = polycparser.parse_file(path)
    assert isinstance(unit.decls[0], c.FuncDef)
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        assert main(["--check", path]) == 0
    assert out.getvalue() == ""
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        assert main([path]) == 0
    assert out.getvalue().startswith("{TranslationUnit"), out.getvalue()[:80]
    # A string literal with bytes that are not UTF-8 (as in GCC's 20000227-1.c)
    latin = os.path.join(d, "latin.c")
    with open(latin, "wb") as fb:
        fb.write(b'const char g[] = "\\0\xff";\n')
    assert main(["--check", latin]) == 0
    assert "\udcff" in c.to_sexp(polycparser.parse_file(latin))
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        assert main([latin]) == 0
    assert "\\udcff" in out.getvalue(), out.getvalue()
    bad = os.path.join(d, "bad.c")
    with open(bad, "w") as fh:
        fh.write("int x\n")
    err = io.StringIO()
    with contextlib.redirect_stderr(err):
        assert main(["--check", bad]) == 1
    assert err.getvalue().startswith(bad + ":"), err.getvalue()

print("test_api: ok")
