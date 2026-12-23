"""Regression tests: what GCC rejects (and accepts), from comparing with GCC's preprocessor tests
(gcc.dg/cpp, c-c++-common/cpp) and gcc -E. Each case gives the errors as GCC reports them."""

from __future__ import annotations

from polycparser import parse
from polycparser.preprocessor import PreprocessError, Preprocessor, _File


def errors(src: str, std: str = "gnu17", **kw: object) -> list[str]:
    """The errors as "line:col: message"."""
    try:
        Preprocessor(std, **kw).preprocess(src, "t.c")  # type: ignore[arg-type]
    except PreprocessError as e:
        return [f"{d.line}:{d.col}: {d.message}" for d in e.diagnostics if d.severity == "error"]
    return []


def text(src: str, std: str = "gnu17", **kw: object) -> str:
    out = Preprocessor(std, **kw).preprocess(src, "t.c").text  # type: ignore[arg-type]
    return "\n".join(ln for ln in out.split("\n") if not ln.startswith("# ")).strip()


# C++ comments in C90 and C94: GCC takes them as comments and reports the first of each file, but
# not in directives, skipped groups, or before `*`
for std in ("c89", "iso9899:199409"):
    assert errors("int a; // one\nint b; // two\n", std) == ["1:8: C++ style comments are not allowed in ISO C90"]
    assert errors("#if 0\n// no\n#endif\n#define X 1 // in a directive\nX //* no */ 2\n", std) == []
    assert " ".join(text("#define X 1 // c\nX //* no */ 2\n", std).split()) == "1 // c / 2"
assert errors("int a; // ok\n", "gnu89") == errors("int a; // ok\n", "c99") == []

# __has_include and __has_embed are only for #if and #elif
for op in ("__has_include", "__has_include_next", "__has_embed"):
    assert errors(f"int i = {op}(<stdio.h>);\n") == [f'1:9: "{op}" used outside of preprocessing directive']
assert errors("#if defined __has_include && __has_include(<none.h>) == 0\n#endif\n") == []

# __VA_OPT__ is checked when a variadic macro is defined
VA = {
    "#define E(x,...) __VA_OPT__\n": "1:18: unterminated __VA_OPT__",
    "#define E(x,...) __VA_OPT__(\n": "1:18: unterminated __VA_OPT__",
    "#define E(x,...) __VA_OPT__(()\n": "1:18: unterminated __VA_OPT__",
    "#define E(x,...) __VA_OPT__ x\n": "1:29: __VA_OPT__ must be followed by an open parenthesis",
    "#define E(x,...) __VA_OPT__(__VA_OPT__())\n": "1:29: __VA_OPT__ may not appear in a __VA_OPT__",
    "#define E(x,...) __VA_OPT__(##)\n": "1:29: '##' cannot appear at either end of __VA_OPT__",
    "#define E(x,...) __VA_OPT__(x ##)\n": "1:31: '##' cannot appear at either end of __VA_OPT__",
}
for src, err in VA.items():
    assert errors(src, "c23") == [err], (src, errors(src, "c23"))
assert errors("#define F(x,...) __VA_OPT__(a ## b) __VA_OPT__(x)\nF(1)\n", "c23") == []

# Character constants in #if
assert errors("#if '\\x'\n#endif\n") == ["1:2: #if: \\x used with no following hex digits"]
assert errors("#if '\\x41' == 65 && '\\101' == 65\n#else\n#error\n#endif\n") == []

# Pragmas
assert errors('_Pragma("GCC dependency")\n') == ['1:1: #pragma dependency expects "FILENAME" or <FILENAME>']
assert errors("#pragma GCC dependency\n") == ['1:23: #pragma dependency expects "FILENAME" or <FILENAME>']
assert errors('#pragma GCC poison xyz\n/* */ _Pragma("xyz")\n') == ['2:7: attempt to use poisoned "xyz"']

# Characters in identifiers: C11's Annex D or Unicode's XID_Continue, but not first C11's D.2
assert errors("a\\u00ABb \\u00B6\n", "c11") == [
    "1:1: universal character \\u00AB is not valid in an identifier",
    "1:10: universal character \\u00B6 is not valid in an identifier",
]
assert errors("\\u0300a a\\u0300\n", "c99") == ["1:1: universal character \\u0300 is not valid at the start of an identifier"]
assert errors("\u0300a\n", "c11") == ["1:1: extended character \u0300 is not valid at the start of an identifier"]
assert errors("\\u00AA \\u00C0 \\u0384 \\u0669 \u00e9t\u00e9 \u5909\u6570\n", "c99") == []
# (without -pedantic, GCC takes in every mode what C11 or Unicode allows)
assert errors("\\u00A8 a\u00b2 \\U0001D7C3\n", "c23") == errors("\\u00A8 a\u00b2\n", "c11") == []
assert text("a\u00b2\n", "c23") == "a\u00b2" and text("a\u00b2\n", "c11") == "a\u00b2"
assert errors("\\u00A8 x\\u0669\n", "c11") == []
# A character an identifier may not have is not part of it (written in UTF-8)
assert text("a\u00abb\n", "c11") == "a\u00abb"
p = Preprocessor("c11")
assert [t.text for t in p._lex("a\u00abb", _File("x", "x"))][:3] == ["a", "\u00ab", "b"]

# GNU raw string literals, from gnu99
RAW = 'const char *a = R"x(a\\b\n"c)x";\nconst char *b = u8R"(q)";\nint c;\n'
assert text(RAW, "gnu11") == 'const char *a = R"x(a\\b\n"c)x";\nconst char *b = u8R"(q)";\nint c;'
assert text(RAW, "gnu11", cook_raw_strings=True) == 'const char *a = "a\\\\b\\n\\"c"\n     ;\nconst char *b = u8"q"   ;\nint c;'
assert errors(RAW, "gnu11") == []
assert errors('const char *t = R"a";\n', "gnu99") == ["1:17: invalid new-line in raw string delimiter"]
assert errors('R"x(abc\n', "gnu11") == ["1:1: unterminated raw string"]
assert errors('R" (a) "\n', "gnu11") == ["1:1: invalid character ' ' in raw string delimiter"]
assert errors('R"12345678901234567(a)12345678901234567"\n', "gnu11") == ["1:1: raw string delimiter longer than 16 characters"]
# Not in ISO modes or GNU C89: R is an identifier
assert text('R"x(a)x"\n', "c11") == 'R"x(a)x"' and errors('R"x(a b)x"\n', "c11") == []
unit = parse(RAW, std="gnu11")
assert len(unit.decls) == 3

print("test_diagnostics: ok")
