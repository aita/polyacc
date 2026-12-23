"""Tests with hostile source: limits, which files a source can read, exceptions, escapes in messages,
and growth of the cost with the length of the input (see "Security" in the README)."""

from __future__ import annotations

import contextlib
import io
import os
import subprocess
import sys
import tempfile
import time
import typing as t

import polycparser
from polycparser import CSyntaxError, Limits, PreprocessError, Preprocessor, c, printable
from polycparser.__main__ import main

HERE = os.path.dirname(os.path.abspath(polycparser.__file__))


def errors(src: str, std: str = "gnu17", **kw: t.Any) -> list[str]:
    try:
        polycparser.preprocess(src, std=std, filename="t.c", **kw)
    except PreprocessError as e:
        return [f"{d.line}: {d.message}" for d in e.diagnostics if d.severity == "error"]
    return []


def text(src: str, std: str = "gnu23", **kw: t.Any) -> str:
    out = polycparser.preprocess(src, std=std, filename="t.c", **kw).text
    return " ".join(" ".join(ln for ln in out.split("\n") if not ln.startswith("# ")).split())


# ---------- Character constants of #if (B1: the first looped forever)

for const, message in {
    r"'\x{41'": r"\x{ not terminated with }",
    r"'\u{41'": r"\u{ not terminated with }",
    r"'\N{41'": r"\N{ not terminated with }",
    r"'\x{}'": "empty delimited escape sequence",
    r"'\x{zz}'": r"invalid digit in \x{zz}",
    r"'\o{9}'": r"invalid digit in \o{9}",
    r"'\x{ 1}'": r"invalid digit in \x{ 1}",
    r"'\u{80000000}'": r"\u{80000000} is not a valid universal character",
    r"'\ud800'": r"\ud800 is not a valid universal character",
    r"u'\U00110000'": r"\U00110000 is not a valid universal character",
    r"'\u12'": r"incomplete universal character name \u12",
    r"'\u_123'": r"incomplete universal character name \u_123",
    r"'\N{KEYCAP DIGIT ONE}'": r"\N{KEYCAP DIGIT ONE} is not a valid universal character",
    "'\ud800'": r"\U0000d800 is not a valid universal character",
}.items():
    assert errors(f"#if {const}\n#endif\n") == [f"1: #if: {message}"], (const, errors(f"#if {const}\n#endif\n"))
for cond in (r"'\x{41}' == 65 && '\o{101}' == 65 && '\u{41}' == 65 && '\N{LATIN SMALL LETTER A}' == 97",
             "'\u00e9' == '\\xc3\\xa9' && L'\u00e9' == 0xe9 && U'\U0010ffff' == 0x10ffff && '\\\\' == 92",
             "'\udcff' == '\\377' && '\\\u00e9' == '\u00e9' && '\\\\\u00e9' == '\\\\\\xc3\\xa9'"):
    assert text(f"#if {cond}\nyes\n#endif\n") == "yes", ascii(cond)

# ---------- Other values that Python refuses (B4)

BIG = "9" * 5000
assert errors(f"#line {BIG}\n#line 1\n# {BIG} \"x\"\n") == []
assert errors("#line \u00b2\n") == ['1: "\u00b2" after #line is not a positive integer']
assert errors("# 1\u00b2 \"x\"\n") == ['1: "1\u00b2" after # is not a positive integer']
r = polycparser.preprocess("#line 4294967297 \"x\"\nint a;\n")  # modulo 2**32, as GCC
assert r.origin(len(r.origins)) == ("x", 1) and [d.message for d in r.warnings] == ["line number out of range"]
assert text(f"#if {BIG} == 0x{10 ** 5000 - 1 & (1 << 64) - 1:x}\nyes\n#endif\n") == "yes"
assert errors("int \\u{110000};\n", "gnu23") == ["1: universal character \\u{110000} is not valid in an identifier"]
assert errors("#if 1\u00e9\n#endif\n") == ['1: #if: invalid integer constant "1\u00e9" in #if']
for junk in ("#if\U0010ffff1\n#endif\n", "#if 1 \U0010ffff\n#endif\n", '#if "\U0010ffff"\n#endif\n'):
    assert len(errors(junk)) == 1
polycparser.parse('# 99999999999999999999999 "x"\n# 1\u00b2 "x"\nint x;\n'.replace("1\u00b2", "12"), preprocess=False)
assert errors("#if " + "- " * 50_000 + "1" + "+1" * 50_000 + " && " + "(" * 50_000 + "1" + ")" * 50_000 + "\n#endif\n") == []
assert errors("#define F(x) x\n" + "F(" * 300 + "1" + ")" * 300 + "\n") == []
assert errors("#define F(x) x\n" + "F(" * 5000 + "1" + ")" * 5000 + "\n") == ["2: macro arguments nested deeper than 400"]
assert sys.getrecursionlimit() < 10_000

for junk, where in (("\u20ac\n", (1, 1)), ("int \u00e9; /* \u20ac\n */ // \u20ac\n  \udfff\n", (3, 3)), ("a \U0010ffff b\n", (1, 3))):
    try:
        polycparser.parse_directives(junk)
        raise AssertionError("expected an error")
    except polycparser.c_pp.ParseError as e:
        assert (e.loc.start.line, e.loc.start.col) == where and e.message.startswith("unexpected character"), str(e)

# Beyond Unicode, but in the UCS once: a warning, as in GCC
for constant, value in ((r"L'\U00110000'", "0x110000"), (r"U'\u{7fffffff}'", "0x7fffffff"),
                        (r"'\U00110000'", "0xf4908080 - 0x100000000"), (r"'\U7fffffff'", "0xbfbfbfbf - 0x100000000")):
    r = polycparser.preprocess(f"#if {constant} == {value}\nyes\n#endif\n")
    assert "yes" in r.text, constant
    assert ["is outside the UCS codespace" in d.message for d in r.warnings] == [True], constant

# ---------- Limits (B3)

LAUGHS = "#define A0 x x\n" + "".join(f"#define A{i} A{i - 1} A{i - 1}\n" for i in range(1, 64)) + "A63\n"
PASTE = ("#define P(a) a##a\n#define Q(a) P(a)\n#define A0 x\n"
         + "".join(f"#define A{i} Q(A{i - 1})\n" for i in range(1, 64)) + "A63\n")
STRINGIZE = "#define S(x) #x\n#define T(x) S(x)\n" + "T(" * 60 + r'"\\"' + ")" * 60 + "\n"
MUTUAL: dict[str, str | bytes] = {"a.h": '#include "b.h"\n#include "b.h"\n', "b.h": '#if __INCLUDE_LEVEL__ < 100\n#include "a.h"\n#endif\n'}
SMALL = Limits(expansion_tokens=100_000, output_bytes=100_000, included_files=1000, source_bytes=200_000, embed_bytes=1000)
for what, src, files, field in [
    ("laughs", LAUGHS, {}, "expansion_tokens"),
    ("laughs in arguments", "#define F(x) x x\n" + "F(" * 60 + "y" + ")" * 60 + "\n", {}, "expansion_tokens"),
    ("deep arguments", "#define I(x) x\n" + "I(" * 300 + "y " * 1000 + ")" * 300 + "\n", {}, "expansion_tokens"),
    ("in #if", LAUGHS + "#if A63\n#endif\n", {}, "expansion_tokens"),
    ("## chain", PASTE, {}, "output_bytes"),
    ("# chain", STRINGIZE, {}, "output_bytes"),
    ("long token", "#define L " + "a" * 50_000 + "\nL L L\n", {}, "output_bytes"),
    ("long token in #if", "#define L " + "1" * 50_000 + "\n#if L + L + L\n#endif\n", {}, "output_bytes"),
    ("columns", '#include "s.h"\n' * 9, {"s.h": " " * 20_000 + "x\n"}, "output_bytes"),
    ("mutual includes", '#include "a.h"\n', MUTUAL, "included_files"),
    ("a long file again and again", '#include "a.h"\n' * 40, {"a.h": "#if 0\n" + "x " * 5000 + "\n#endif\n"}, "source_bytes"),
    ("long source", "int x;\n" * 40_000, {}, "source_bytes"),
    ("embed", "#embed <e>\n#embed <e>\n", {"e": b"x" * 600}, "embed_bytes"),
]:
    found = errors(src, "gnu23", files=files, include_dirs=["."], limits=SMALL)
    assert found and f": Limits.{field})" in found[-1], (what, [f[:200] for f in found])
# With the default limits too, and without the limits only what ends by itself
assert "expansion_tokens" in errors(PASTE.replace("a##a", "a a"), limits=Limits(expansion_tokens=1_000_000))[0]
assert len(text("#define A x x x x\n#define B A A A A\nB B\n", limits=None).split()) == 32
assert len(errors("#foo\n" * 500, limits=Limits(diagnostics=100))) == 102
many = polycparser.preprocess("#warning x\n" * 500 + "int a;\n", limits=Limits(diagnostics=100))
assert len(many.warnings) == 100 and "int a;" in many.text
assert max(map(len, errors("#define A " + "x y " * 5000 + "\n#if A\n#endif\n"))) < 500

# A macro is hidden in its own expansion however many macros there are, and hide sets are reused
CHAIN = "".join(f"#define M{i} M{i + 1} N\n" for i in range(300)) + "#define M300 M0 M299 M\n#define N n\n"
assert text(CHAIN + "M0\nM0\nM299\n") == text(CHAIN + "M0\n") + " " + text(CHAIN + "M0\n") + " " + text(CHAIN + "M299\n")
assert text(CHAIN + "M0\n").startswith("M0 M299 M n n")

# ---------- Which files a source can read (B2)

with tempfile.TemporaryDirectory() as tmp:
    tmp = os.path.realpath(tmp)
    inc, out = os.path.join(tmp, "proj", "inc"), os.path.join(tmp, "out")
    for d in (os.path.join(inc, "sub"), os.path.join(tmp, "proj", "src"), os.path.join(out, "dir")):
        os.makedirs(d)
    for path, data in {os.path.join(inc, "a.h"): "int a;\n", os.path.join(inc, "sub", "b.h"): '#include "../a.h"\nint b;\n',
                       os.path.join(inc, "next.h"): "#include_next <next.h>\n", os.path.join(out, "next.h"): "int secret;\n",
                       os.path.join(out, "secret.h"): "int secret;\n", os.path.join(tmp, "proj", "src", "m.c"): "int m;\n"}.items():
        with open(path, "w") as fh:
            fh.write(data)
    os.symlink(os.path.join(out, "secret.h"), os.path.join(inc, "link.h"))
    os.symlink(out, os.path.join(inc, "linkdir"))
    os.symlink("sub/b.h", os.path.join(inc, "inside.h"))
    os.symlink("loop.h", os.path.join(inc, "loop.h"))
    os.symlink(inc, os.path.join(tmp, "alias"))
    os.mkfifo(os.path.join(inc, "fifo.h"))
    secret = os.path.join(out, "secret.h")
    # Each name leads outside; the second is the same without the file (or directory) being there
    for name, missing in [
        (secret, os.path.join(out, "none.h")),
        ("../../out/secret.h", "../../out/none.h"),
        ("sub/../../../out/secret.h", "sub/../../../out/none.h"),
        ("link.h", "none.h"), ("linkdir/secret.h", "linkdir/none.h"), ("loop.h", "none.h"),
        # These come back to a file that may be read, through a directory that exists or not
        ("../../out/dir/../../proj/inc/a.h", "../../out/none/../../proj/inc/a.h"),
        ("linkdir/dir/../../proj/inc/a.h", "linkdir/none/../../proj/inc/a.h"),
        ("a.h/../a.h", "none/../a.h"), ("sub", "none"), ("a.h/", "none"), ("fifo.h", "none.h"),
    ]:
        for kw in ({"include_dirs": [inc]}, {"include_roots": [inc], "quote_include_dirs": [inc], "system_include_dirs": [out]}):
            for q in ('"%s"', "<%s>"):
                seen = []
                for n in (name, missing):
                    h = q % n
                    src = f"#if __has_include({h}) || __has_embed({h}) || __has_include_next({h})\n#error found\n#endif\n"
                    assert errors(src, "gnu23", **kw) == [], (name, kw)
                    seen.append([errors(f"#{d} {h}\n", "gnu23", **kw) for d in ("include", "include_next", "import", "embed")])
                assert repr(seen[0]).replace(name, "NAME") == repr(seen[1]).replace(missing, "NAME"), seen
                assert all("No such file" in e for s in seen for es in s for e in es) and all(s for s in seen[0]), seen
    assert "No such file" in errors("#include <next.h>\n", include_dirs=[inc], system_include_dirs=[out], include_roots=[inc])[0]
    # What may be read, by any path
    root = {"include_dirs": [inc]}
    for name in ("a.h", "sub/b.h", "inside.h", "sub/../a.h", "../inc/a.h", "../../proj/inc/a.h", os.path.join(inc, "a.h")):
        assert text(f'#if __has_include("{name}")\n#include "{name}"\n#endif\n', **root).startswith("int a;"), name
    assert text(f'#include "{tmp}/alias/a.h"\n', include_roots=[os.path.join(tmp, "alias")]) == "int a;"
    # The default: for text only the include directories, for a file no restriction, and explicitly
    main_c = os.path.join(tmp, "proj", "src", "main.c")
    with open(main_c, "w") as fh:
        fh.write(f'#include "m.c"\n#include "../inc/a.h"\n#include "{secret}"\n')
    with open(main_c) as fh:
        src = fh.read()
    assert "No such file" in errors(f'#include "{secret}"\n')[0] and "No such file" in errors('#embed "/proc/self/environ"\n')[0]
    assert "int secret;" in polycparser.preprocess_file(main_c).text
    assert "int secret;" in polycparser.preprocess(src, filename=main_c, include_roots="unrestricted").text
    assert "int secret;" in polycparser.preprocess(f'#include "{secret}"\n', include_roots=polycparser.UNRESTRICTED).text
    assert len(polycparser.parse_file(main_c).decls) == 3
    for call in (lambda: polycparser.preprocess(src, filename=main_c), lambda: polycparser.parse(src, filename=main_c),
                 lambda: polycparser.preprocess_file(main_c, include_roots=[inc]),
                 lambda: polycparser.parse_file(main_c, include_roots=[]),
                 lambda: polycparser.preprocess_file(main_c, include_roots=[os.path.join(tmp, "proj")])):
        try:
            call()
            raise AssertionError("expected an error")
        except PreprocessError as e:
            assert "include_roots" in str(e), str(e)
    # files are read whatever the roots
    assert text('#include "v.h"\n#include "/etc/v.h"\n', include_roots=[], files={"v.h": "int v;", "/etc/v.h": "int w;"}) == "int v; int w;"
    try:
        polycparser.preprocess("", include_roots=inc)
        raise AssertionError("expected an error")
    except ValueError as e:
        assert "list of directories" in str(e)
    # The same Preprocessor, with files cached by an unrestricted run
    pre = Preprocessor(include_dirs=[inc])
    assert "int secret;" in pre.preprocess_file(main_c).text
    try:
        pre.preprocess(f'#include "{secret}"\n')
        raise AssertionError("expected an error")
    except PreprocessError:
        pass
    # The command line
    err = io.StringIO()
    with contextlib.redirect_stderr(err):
        assert main(["--check", main_c]) == 0
        assert main(["--check", "--restrict-includes", inc, "--restrict-includes", os.path.join(tmp, "proj", "src"), main_c]) == 1
    assert err.getvalue().startswith(f"{main_c}:3:10: error: {secret}: No such file"), err.getvalue()

    # A main file that is not a regular file (B7: a FIFO blocked)
    fifo = os.path.join(inc, "fifo.h")
    for path in (fifo, "/dev/zero", inc, os.path.join(tmp, "none")):
        for f in (polycparser.preprocess_file, polycparser.parse_file):
            try:
                f(path)
                raise AssertionError("expected an error")
            except PreprocessError as e:
                assert ("No such file" if path.endswith("none") else "Not a regular file") in str(e), str(e)
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            assert main([path]) == main(["--no-preprocess", path]) == main(["-E", path]) == 1
        assert err.getvalue().count("\n") == 3, err.getvalue()
    env = {**os.environ, "PYTHONPATH": os.path.dirname(HERE)}
    p = subprocess.run([sys.executable, "-m", "polycparser", "-E", "-"], input=b'int a = "\xff";\n', capture_output=True, env=env)
    assert p.returncode == 0 and p.stdout.endswith(b'int a = "\xff";\n'), p

    # #embed reads only what it takes (B5)
    big = os.path.join(tmp, "big")
    with open(big, "wb") as fb:
        fb.truncate(1 << 32)
        fb.seek(1 << 31)
        fb.write(b"AB")
    opts: dict[str, t.Any] = {"embed_dirs": [tmp], "limits": Limits(embed_bytes=100)}
    assert text("#embed <big> limit(1)\n", **opts) == "0"
    assert text("#embed <big> gnu::offset(0x80000000) limit(3)\n", **opts) == "65,66,0"
    assert text("#embed <big> gnu::offset(0xffffffffffffffff) if_empty(e)\n", **opts) == "e"
    assert text("#if __has_embed(<big>) == 1 && __has_embed(<big> limit(0)) == 2 && __has_embed(<big> gnu::offset(1 << 32)) == 2\ny\n#endif",
                **opts) == "y"
    assert "embed_bytes" in errors("#embed <big>\n", "gnu23", **opts)[0]

DATA = bytes(range(256)) * 400
NUMBERS = ",".join(map(str, DATA))
EMBED: dict[str, t.Any] = {"files": {"d": DATA}, "include_dirs": ["."]}
assert text("#embed <d>\n", **EMBED) == NUMBERS
assert text("#embed <d> prefix(-) suffix(;)\n", **EMBED) == "-" + NUMBERS + ";"
assert text("#embed <d> limit(33)\n", **EMBED) == ",".join(map(str, range(33)))
# In macro arguments each number and comma is a token
assert text("#define F(a, b, ...) b a\nF(\n#embed <d> limit(40)\n)\n", **EMBED) == "1 0"
assert text("#define F(a, ...) __VA_ARGS__\n#define G(...) F(__VA_ARGS__)\nG(\n#embed <d> limit(40)\n)\n", **EMBED).replace(" ", "") == (
    ",".join(map(str, range(1, 40))))
for std in ("limit(-1)", "gnu::offset(-1)"):
    assert errors(f"#embed <d> {std}\n", "gnu23", **EMBED) == ["1: negative embed parameter operand"]
unit = polycparser.parse("unsigned char a[] = {\n#embed <d>\n};\n", std="gnu23", **EMBED)
assert unit == polycparser.parse("unsigned char a[] = {\n#embed <d>\n};\n".replace("#embed <d>", NUMBERS), std="gnu23")

# ---------- What is printed (B6)

assert printable("a\x1b[2J\x07\n\x7f\x9b\u202e\u2066\u200b\udcff\u2028\U000e0041\u00e9\u5909") == (
    r"a\x1b[2J\x07\n\x7f\x9b\u202e\u2066\u200b\udcff\u2028\U000e0041" + "\u00e9\u5909")
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "e.c")
    for src in ("#error \x1b]0;owned\x07\n", '#line 1 "\x1b[2Jx.c"\nint 1;\n', "#warning \x1b[2J\u202e\nint x;\n", 'int a = "\x9b31m" 1;\n',
                '#include "\x1b.h"\n', 'const char *s = "\x1b[2J\u202e";\n', '#line 1 "\x1bx.c"\nvoid f(void) { break; }\n', "\x1b\n"):
        with open(path, "w") as fh:
            fh.write(src)
        std_out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(std_out):
            main([path])
        printed = err.getvalue() + std_out.getvalue()
        assert printed and not set(printed) & set("\x1b\x07\x9b\u202e"), ascii(printed)
    # An AST deeper than Python's recursion limit
    with open(path, "w") as fh:
        fh.write("int x = " + "- " * 5000 + "1;\n")
    std_out = io.StringIO()
    with contextlib.redirect_stdout(std_out):
        assert main([path]) == 0
    assert std_out.getvalue().count("Neg") + std_out.getvalue().count("-") + std_out.getvalue().count("Minus") >= 5000
    # Limits on the command line
    with open(path, "w") as fh:
        fh.write(LAUGHS)
    err = io.StringIO()
    with contextlib.redirect_stderr(err):
        assert main(["-E", "--limit", "expansion-tokens=1000", path]) == 1
        for wrong in ("foo=1", "expansion-tokens", "expansion-tokens=\u00b2"):
            try:
                main(["--limit", wrong, path])
                raise AssertionError("expected an error")
            except SystemExit as x:
                assert x.code == 2
    assert "Limits.expansion_tokens" in err.getvalue()

# ---------- Line markers (B8)

# In a source that is preprocessed, a line marker gives a name and a line, like #line, but does not
# make a system header, whose pedantic errors are not reported; in text already preprocessed it does
PEDANTIC = "inline int x;\n"  # PC0201
MARKS = ['# 1 "/usr/include/x.h" 3\n', "#pragma GCC system_header\n", '_Pragma("GCC system_header")\n']
# (Raw string literals are of the GNU dialects, which report the pedantic errors only on request)
MARKS += ['#pragma x R"(\n# 1 "x.h" 3\n)"\n', '#ident R"(\n# 1 "x.h" 3\n)"\n', '_Pragma(R"z(x R"(\n# 1 "x.h" 3\n)")z")\n']
for mark in MARKS:
    raw = 'R"' in mark
    try:
        polycparser.parse(mark + PEDANTIC, std="gnu11" if raw else "c11", werror=["PC0201"] if raw else ())
        raise AssertionError(f"expected an error: {mark!r}")
    except polycparser.CSemanticError as e:
        assert e.diagnostics[0].code == "PC0201", e
polycparser.parse('# 1 "/usr/include/x.h" 3\n' + PEDANTIC, std="c11", preprocess=False)
polycparser.parse('#include "s.h"\n', std="c11", files={"s.h": "#pragma GCC system_header\n" + PEDANTIC})
r = polycparser.preprocess('#pragma x R"(\n\n)"\nint a;\n', cook_raw_strings=True)
assert len(r.text.split("\n")) == len(r.origins) + 1 and r.text.count("\n") < 8, r.text
for directive in ('#line 7 "fake.c"\n', '# 7 "fake.c"\n', '# 7 "fake.c" 1\n'):
    for honour, where in ((True, ("fake.c", 7)), (False, ("m.c", 2))):
        try:
            polycparser.parse(directive + "int 1;\n", filename="m.c", line_directives=honour)
            raise AssertionError("expected an error")
        except CSyntaxError as e:
            assert (e.file, e.line) == where, (directive, honour, e.file, e.line)
assert errors(f'#line 1 "{"x" * 5000}"\n') == ["1: the file name is too long"]
# A file name cannot end a linemarker
assert '"a\\012# 1 \\"b\\" 3"' in polycparser.preprocess("int x;", filename='a\n# 1 "b" 3').text

# ---------- The cache of lexed files is bounded (B9)

HEADERS = {f"h{i}.h": f"int a{i};\n" * 10 for i in range(50)}  # 31 tokens each
pre = Preprocessor(files=HEADERS, cache_tokens=100)
for i in range(50):
    pre.preprocess(f'#include "h{i}.h"\n')
    assert pre.cached_tokens == sum(len(v[2]) for v in pre._lexed.values()) <= 100
assert [k[0] for k in pre._lexed] == ["h47.h", "h48.h", "h49.h"]
pre.preprocess('#include "h47.h"\n#include "h1.h"\n')
assert [k[0] for k in pre._lexed] == ["h49.h", "h47.h", "h1.h"]
pre.clear_cache()
assert pre.cached_tokens == 0 and not pre._lexed
assert not pre.out and not pre.macros
memo = polycparser._local.memo
memo.clear()
saved, polycparser._MAX_CACHED_TOKENS = polycparser._MAX_CACHED_TOKENS, 100
for i in range(8):
    polycparser.preprocess(f'#include "h{i}.h"\n', files=HEADERS, defines=[f"X{i}"])
    polycparser.preprocess(f'#include "h{i}.h"\n', files=HEADERS, defines=[f"X{i}"])
    assert len(memo) <= 5
polycparser._MAX_CACHED_TOKENS = saved
memo.clear()

# ---------- Identifiers and quotes: the lexer changes its token regex on the way

assert text("\u00ab\u00abab\u00abc \u00ab1\n") == "\u00ab\u00abab\u00abc \u00ab1"
lexer = Preprocessor("gnu23")


def lexed(src: str) -> list[str]:
    return [tk.spelling or tk.text for tk in lexer._lex(src, polycparser.preprocessor._File("x", "x"))[:-1]]


assert lexed("a\u00abb\u00e9 \u00ab\u00e9 \u00ab \"\u00ab\"") == ["a", "\u00ab", "b\u00e9", "\u00ab", "\u00e9", "\u00ab", '"\u00ab"']
assert lexed('"a\\" \'b\' "c" d\n"e"') == ['"a\\" \'b\' "', "c", '"', "d", '"e"']
assert lexed('x " \\" \'b\' y\n"e"') == ["x", '"', "\\", '"', "'b'", "y", '"e"']
assert lexed("x ' \\' \"b\" y /*\n*/ 'e'") == ["x", "'", "\\", "'", '"b"', "y", "'e'"]
assert lexed("'' '' 'a'") == ["'", "' '", "' '", "a", "'"]
assert lexed("a\\N{LATIN SMALL LETTER E WITH ACUTE}b \\N{DIGIT ONE} \\N{NONE} a\\N{NONE}b") == [
    "a\\N{LATIN SMALL LETTER E WITH ACUTE}b", "\\N{DIGIT ONE}", "\\", "N", "{", "NONE", "}", "a", "\\", "N", "{", "NONE", "}", "b"]
bad = polycparser.preprocessor._token_regex(True, True, True, exact=True)
for cp in [*range(0x80, 0x3100), *range(0xD000, 0x10100), 0x1FFFD, 0x1FFFE, 0xEFFFD, 0xEFFFF, 0xF0000, 0x10FFFF]:
    m = bad.match(chr(cp))
    assert m is not None and (m.lastgroup == "id") == polycparser.preprocessor._ident_ok(cp, False), hex(cp)

# ---------- The cost grows with the length, not faster

GROWTH: dict[str, t.Callable[[int], str]] = {
    "macro chain": lambda n: "".join(f"#define M{i} M{i + 1}\n" for i in range(n)) + "M0 M0\n",
    "macros in an argument": lambda n: "".join(f"#define M{i} m\n" for i in range(n)) + "#define F(x) x\nF(" + " ".join(f"M{i}" for i in range(n)) + ")\n",
    "parameters": lambda n: f"#define F({','.join(f'a{i}' for i in range(n))}) {' '.join(f'a{i}' for i in range(n))}\nF({',' * (n - 1)})\n",
    "parameters with ##": lambda n: f"#define F({','.join(f'a{i}' for i in range(n))}) {' '.join(f'a{i}##b' for i in range(n))}\nF({',' * (n - 1)})\n",
    "conditions": lambda n: "#if 0\n" * n + "#endif\n" * n + "#if 0\n" + "#elif 0\n" * n + "#endif\n",
    "header names": lambda n: "#define h h>\n" + "#if __has_include(<h)\n#endif\n" * n,
    "open strings": lambda n: "x " + '\\"' * 4 * n + "\n" + "\\'" * 4 * n + "\n",
    "characters": lambda n: "\u00ab\u00e9" * 2 * n + "\n" + "a\u00ab" * 2 * n + "\n",
    "named characters": lambda n: "\\N{NONE}" * n + "\n" + "\\N{DIGIT ONE}" * n + "\n",
    "raw strings": lambda n: 'R" ' * n + "\n" + 'R"a(' * n + "\n",
    "#if": lambda n: "#if " + "(" * n + "1" + ")" * n + "+1" * n + "+" + "9" * n + "\n#endif\n",
    "#line": lambda n: "".join(f'#line {i} "f{i}"\nint x;\n' for i in range(n)),
    "errors": lambda n: "#foo\n@ `\n" * n,
    "blocks": lambda n: "typedef int T; void f(void) {" + "{ T a;" * n + "}" * n + "}",
    "for statements": lambda n: "typedef int T; void f(void) {" + "for (T i;;)" * n + "; T x; }",
    "expressions": lambda n: "int x = " + "(" * n + "1" + ")" * n + "+ ~1" * n + ";",
    "declarators": lambda n: "int " + "(*" * n + "x" + ")(int)" * n + ";",
}


def cost(src: str) -> float:
    start = time.process_time()
    try:
        polycparser.parse(src, limits=None)
    except (PreprocessError, CSyntaxError):
        pass
    return time.process_time() - start


for name, make in GROWTH.items():
    for attempt in range(4):
        # Twice as long twice: 4 times the cost if it is linear, 16 times if it is quadratic
        n = 500
        while (one := cost(make(n))) < 0.02 and n < 64_000:
            n *= 2
        four = min(cost(make(4 * n)) for _ in range(1 + attempt))
        if four < 9 * one:
            break
    else:
        raise AssertionError(f"{name}: {one:.3f} s for {n}, {four:.3f} s for {4 * n}")

assert isinstance(polycparser.parse("int x;"), c.TranslationUnit)
print("test_security: ok")
