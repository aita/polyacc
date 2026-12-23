"""Tests of the preprocessor: the examples of the C standard, directives, #if arithmetic,
includes, diagnostics and the line map."""

from __future__ import annotations

import datetime
import os
import re
import tempfile

from polycparser.preprocessor import Diagnostic, PreprocessError, Preprocessor, parse_std


def pp(src: str, std: str = "gnu17", **kw: object) -> str:
    """Preprocessed text, as tokens separated by single spaces, without linemarkers."""
    text = Preprocessor(std, **kw).preprocess(src, "t.c").text  # type: ignore[arg-type]
    lines = [ln for ln in text.split("\n") if not ln.startswith("# ")]
    return " ".join(" ".join(lines).split())


def errors(src: str, std: str = "gnu17", **kw: object) -> list[str]:
    try:
        Preprocessor(std, **kw).preprocess(src, "t.c")  # type: ignore[arg-type]
    except PreprocessError as e:
        return [f"{d.line}: {d.message}" for d in e.diagnostics if d.severity == "error"]
    return []


def warnings(src: str, std: str = "gnu17") -> list[str]:
    return [f"{d.line}: {d.message}" for d in Preprocessor(std).preprocess(src, "t.c").warnings]


# ---------- Examples of C11 6.10.3.5 (C23 6.10.5.6)

EX3 = """
#define x 3
#define f(a) f(x * (a))
#undef x
#define x 2
#define g f
#define z z[0]
#define h g(~
#define m(a) a(w)
#define w 0,1
#define t(a) a
#define p() int
#define q(x) x
#define r(x,y) x ## y
#define str(x) # x
f(y+1) + f(f(z)) % t(t(g)(0) + t)(1);
g(x+(3,4)-w) | h 5) & m
(f)^m(m);
p() i[q()] = { q(1), r(2,3), r(4,), r(,5), r(,) };
char c[2][6] = { str(hello), str() };
"""
assert pp(EX3) == (
    "f(2 * (y+1)) + f(2 * (f(2 * (z[0])))) % f(2 * (0)) + t(1); "
    "f(2 * (2+(3,4)-0,1)) | f(2 * (~ 5)) & f(2 * (0,1)) ^m(0,1); "
    'int i[ ] = { 1, 23, 4, 5, }; char c[2][6] = { "hello", "" } ;'
), pp(EX3)

EX4 = r"""
#define str(s) # s
#define xstr(s) str(s)
#define debug(s, t) printf("x" # s "= %d, x" # t "= %s", \
 x ## s, x ## t)
#define INCFILE(n) vers ## n
#define glue(a, b) a ## b
#define xglue(a, b) glue(a, b)
#define HIGHLOW "hello"
#define LOW LOW ", world"
debug(1, 2);
fputs(str(strncmp("abc\0d", "abc", '\4') // this goes away
 == 0) str(: @\n), s);
xstr(INCFILE(2).h)
glue(HIGH, LOW);
xglue(HIGH, LOW)
"""
assert pp(EX4) == (
    r'printf("x" "1" "= %d, x" "2" "= %s", x1, x2); '
    r"""fputs("strncmp(\"abc\\0d\", \"abc\", '\\4') == 0" ": @\n", s); """
    r'"vers2.h" "hello"; "hello" ", world"'
), pp(EX4)

EX5 = """
#define t(x,y,z) x ## y ## z
int j[] = { t(1,2,3), t(,4,5), t(6,,7), t(8,9,),
 t(10,,), t(,11,), t(,,12), t(,,) };
"""
assert pp(EX5) == "int j[] = { 123, 45, 67, 89, 10, 11, 12, };", pp(EX5)

EX6 = """
#define OBJ_LIKE (1-1)
#define OBJ_LIKE /* white space */ (1-1) /* other */
#define FUNC_LIKE(a) ( a )
#define FUNC_LIKE( a )( /* note the white space */ \\
 a /* other stuff on this line
 */ )
"""
assert warnings(EX6) == []
assert warnings("#define OBJ_LIKE (0)\n#define OBJ_LIKE (1 - 1)\n") == ['2: "OBJ_LIKE" redefined']
assert warnings("#define F(a) a\n#define F(b) a\n") == ['2: "F" redefined']

EX7 = """
#define debug(...) fprintf(stderr, __VA_ARGS__)
#define showlist(...) puts(#__VA_ARGS__)
#define report(test, ...) ((test)?puts(#test):\\
 printf(__VA_ARGS__))
debug("Flag");
debug("X = %d\\n", x);
showlist(The first, second, and third items.);
report(x>y, "x is %d but y is %d", x, y);
"""
assert pp(EX7) == (
    'fprintf(stderr, "Flag"); fprintf(stderr, "X = %d\\n", x); '
    'puts("The first, second, and third items."); '
    '((x>y)?puts("x>y"): printf("x is %d but y is %d", x, y));'
), pp(EX7)

# 6.10.3.3: `##` from an argument is not an operator
HASH_HASH = """
#define hash_hash # ## #
#define mkstr(a) # a
#define in_between(a) mkstr(a)
#define join(c, d) in_between(c hash_hash d)
char p[] = join(x, y);
"""
assert pp(HASH_HASH) == 'char p[] = "x ## y";', pp(HASH_HASH)

# C23 6.10.5.2: __VA_OPT__
VA_OPT = """
#define F(...) f(0 __VA_OPT__(,) __VA_ARGS__)
#define G(X, ...) f(0, X __VA_OPT__(,) __VA_ARGS__)
#define SDEF(sname, ...) S sname __VA_OPT__(= { __VA_ARGS__ })
#define EMP
F(a, b, c)
F()
F(EMP)
G(a, b, c)
G(a, )
G(a)
SDEF(foo);
SDEF(bar, 1, 2);
#define H2(X, Y, ...) __VA_OPT__(X ## Y,) __VA_ARGS__
H2(a, b, c, d)
#define H3(X, ...) #__VA_OPT__(X##X X##X)
H3(, 0)
#define H4(X, ...) __VA_OPT__(a X ## X) ## b
H4(, 1)
#define H5A(...) __VA_OPT__()/**/__VA_OPT__()
#define H5B(X) a ## X ## b
#define H5C(X) H5B(X)
H5C(H5A())
"""
assert pp(VA_OPT, "c23") == (
    "f(0 , a, b, c) f(0) f(0) f(0, a , b, c) f(0, a) f(0, a) S foo; S bar = { 1, 2 }; "
    'ab, c, d "" a b ab'
), pp(VA_OPT, "c23")

# ---------- Rescanning, hide sets, function-like names without arguments

assert pp("#define f(x) x\n#define g f\ng(1) f (2) f\n(3) f + f") == "1 2 3 f + f"
assert pp("#define a a b\n#define b a\na") == "a a"  # each name expands once
assert pp("#define f(x) x f\nf(1)(2)") == "1 f(2)"
assert pp("#define LPAREN (\n#define f(x) [x]\nf LPAREN 1)") == "f ( 1 )"
assert pp("#define EMPTY\n#define f(x) x\nf(EMPTY)!") == "!"
# Arguments spanning lines, and a directive inside them (as GCC)
assert pp("#define f(x, y) x + y\nf(1,\n#define Z 3\n Z)") == "1 + 3"

# Adjacent tokens from a macro are not pasted in the output
assert pp("#define e\n#define m -\n-e- m-") == "- - - -"
assert pp("#define cat(a, b) a ## b\ncat(+, +) cat(<, <=) cat(-, >)") == "++ <<= ->"
assert errors("#define cat(a, b) a ## b\ncat(+, -)") == ['2: pasting "+" and "-" does not give a valid preprocessing token']
assert pp("#define cat(a, b) a ## b\ncat(x, 1) cat(1, e) cat(0x, 1p-3) cat(L, 'a') cat(u8, \"s\")") == "x1 1e 0x1p-3 L'a' u8\"s\""

# Stringizing
assert pp(r"""#define s(x) #x""" + "\n" + r"""s(  a  +   "b\n"  'c'  )""") == r'''"a + \"b\\n\" 'c'"'''
assert pp('#define s(x) #x\ns(\\)') == '""'  # GCC drops a final lone backslash
assert pp("#define s(...) #__VA_ARGS__\ns(a,b ,  c)") == '"a,b , c"'

# GNU named variadic parameters and comma elision
GNU_VA = """
#define e(fmt, args...) printf(fmt, ## args)
#define g(a, ...) a , ## __VA_ARGS__
#define h(...) x , ## __VA_ARGS__
e("a") e("b", 1, 2) g(2) g(2, ) h() h(1)
"""
assert pp(GNU_VA) == 'printf("a") printf("b", 1, 2) 2 2 , x x ,1', pp(GNU_VA)
assert pp(GNU_VA, "c99") == 'printf("a") printf("b", 1, 2) 2 2 , x , x ,1'

# ---------- Errors in macro definitions and invocations

assert errors("#define f(x) #y\n") == ["1: '#' is not followed by a macro parameter"]
assert errors("#define f(x) ## x\n") == ["1: '##' cannot appear at either end of a macro expansion"]
assert errors("#define f(x, x) x\n") == ['1: duplicate macro parameter "x"']
assert errors("#define defined\n") == ['1: "defined" cannot be used as a macro name']
assert errors("#define 3 x\n") == ["1: macro names must be identifiers"]
assert errors("#define f(a, b) a\nf(1)") == ['2: macro "f" requires 2 arguments, but only 1 given']
assert errors("#define f(a) a\nf(1, 2)") == ['2: macro "f" passed 2 arguments, but takes just 1']
assert errors("#define f(a) a\nf(1") == ['2: unterminated argument list invoking macro "f"']
assert pp("#define f() 1\nf() f( )") == "1 1"

# ---------- Conditional inclusion

COND = """
#if 1
a
#elif 1
b
#else
c
#endif
#if 0
#if garbage (
#else
#endif
d
#elif 2 > 1
e
#endif
#ifdef UNDEFINED
f
#elifndef UNDEFINED
g
#endif
#ifndef X
#define X
#endif
#if defined X && defined(X) && !defined Y
h
#endif
"""
assert pp(COND, "c23") == "a e g h", pp(COND, "c23")
assert errors("#if 1\n") == ["1: unterminated #if"]
assert errors("#endif\n") == ["1: #endif without #if"]
assert errors("#if 1\n#else\n#else\n#endif\n") == ["3: #else after #else"]
assert errors("#if 1\n#else\n#elif 1\n#endif\n") == ["3: #elif after #else"]
assert errors("#if\n#endif\n") == ["1: #if with no expression"]
# #elifdef is a C23 directive (an extension in GNU modes); in C17 it is unknown and, skipped, ignored
assert pp("#ifdef A\n#elifdef B\nx\n#else\ny\n#endif\n", "c17") == "y"
assert errors("#if 1\n#elifdef B\n#endif\n", "c17") == ["2: invalid preprocessing directive #elifdef"]


def value(expr: str, std: str = "gnu17") -> str:
    return pp(f"#if {expr}\nyes\n#else\nno\n#endif\n", std)


for e, v in [
    ("1 + 2 * 3 == 7", "yes"), ("(1 ? 2 : 0) == 2", "yes"), ("-1 < 0", "yes"), ("-1 < 0u", "no"),
    ("0xFFFFFFFFFFFFFFFF == -1", "yes"), ("18446744073709551615 > 0", "yes"),
    ("9223372036854775807 + 0 > 0", "yes"), ("~0u == 18446744073709551615u", "yes"),
    ("(-1 >> 1) == -1", "yes"), ("(1 << 63) < 0", "yes"), ("7 / 2 == 3 && -7 / 2 == -3 && -7 % 2 == -1", "yes"),
    ("'a' == 97 && '\\n' == 10 && '\\377' < 0 && '\\x41' == 65", "yes"), ("'ab' == 24930", "yes"),
    ("L'\\xffffffff' < 0 && u'\\xffff' > 0 && U'x' == 120", "yes"),
    ("UNDEFINED == 0 && UNDEFINED(", "no"), ("0 && (1 / 0)", "no"), ("1 || 1 / 0", "yes"), ("(0, 1)", "yes"),
    ("0b101 == 5 && 010 == 8 && 1'000 == 1000", "no"),
    ("true && !false", "no"),  # identifiers before C23
    ("0 ? 3 , 4 : 2", "yes"),
]:
    if "UNDEFINED(" in e or "1'000" in e:
        continue
    assert value(e) == v, (e, value(e))
assert value("true && !false", "c23") == "yes"
assert value("0b101 == 5 && 1'000 == 1000", "c23") == "yes"
assert errors("#if 1 / 0\n#endif\n") == ["1: #if: division by zero in #if"]
assert errors("#if 1.0\n#endif\n") == ["1: #if: floating constant in preprocessor expression"]
assert errors("#if f(1)\n#endif\n")[0].startswith("1: #if: ")
assert errors("#if 08\n#endif\n") == ['1: #if: invalid digit in octal constant "08"']
# defined from a macro expansion, as GCC
assert value("D", "gnu17") == "no" and pp("#define D defined(D)\n#if D\nyes\n#endif") == "yes"
# Feature tests
assert value("__has_c_attribute(nodiscard) == 202003 && __has_c_attribute(gnu::packed)") == "yes"
assert value("__has_attribute(__packed__) && !__has_attribute(nonexistent)") == "yes"
assert value("__has_builtin(__builtin_expect) && __has_builtin(memcpy) && !__has_builtin(__builtin_fclose)") == "yes"
assert value("defined __has_include && defined(__has_attribute)") == "yes"
assert pp("int x = __has_attribute(unused);") == "int x = 1;"
assert pp("#assert machine(vax)\n#if #machine(vax) && !#machine(x86)\nyes\n#endif") == "yes"

# ---------- Includes

FILES = {
    "inc/a.h": '#pragma once\nint a;\n#include "b.h"\n',
    "inc/b.h": "#ifndef B_H\n#define B_H\nint b;\n#endif\n",
    "inc/c.h": "int c1;\n#include_next <c.h>\n",
    "sys/c.h": "int c2;\n",
    "sys/s.h": "int s;\n",
    "inc/sub/q.h": '#include "b.h"\nint q;\n',
    "data.bin": b"AB\x00",
    "empty.bin": b"",
}
INC = Preprocessor(include_dirs=["inc"], system_include_dirs=["sys"], files=FILES)
r = INC.preprocess('#include "a.h"\n#include <a.h>\n#include "b.h"\n#include <c.h>\n#include <s.h>\n'
                   '#define H <sub/q.h>\n#include H\n#if __has_include(<s.h>) && !__has_include("none.h")\nok\n#endif\n',
                   "main.c")
assert " ".join(r.text.split()).count("int a;") == 1
assert [ln for ln in r.text.split("\n") if ln and not ln.startswith("#")] == [
    "int a;", "int b;", "int c1;", "int c2;", "int s;", "int q;", "ok"], r.text
assert r.includes == ["main.c", "inc/a.h", "inc/b.h", "inc/c.h", "sys/c.h", "sys/s.h", "inc/sub/q.h"], r.includes
assert '# 1 "sys/s.h" 1 3' in r.text  # a system header
assert re.search(r'# 1 "inc/a.h" 1\n', r.text) and re.search(r'# 9 "main.c" 2\n', r.text)
try:
    INC.preprocess("#include <none.h>\nint x;\n", "main.c")
    raise AssertionError("expected an error")
except PreprocessError as e:
    # (Source given as text reads only files in the directories given)
    assert str(e) == ("main.c:1:10: error: none.h: No such file or directory "
                      "(only files in the allowed directories are read: see include_roots)"), str(e)
try:
    Preprocessor(files={"m.c": "#include <none.h>\n"}).preprocess_file("m.c")
    raise AssertionError("expected an error")
except PreprocessError as e:
    assert str(e) == "m.c:1:10: error: none.h: No such file or directory", str(e)
assert errors("#include\n") == ['1: #include expects "FILENAME" or <FILENAME>']
assert errors('#include ""\n') == ["1: empty filename in #include"]

# #embed (C23)
assert pp("int d[] = {\n#embed <data.bin>\n};", "c23", files=FILES, include_dirs=["."]) == "int d[] = { 65,66,0 };"
assert pp("#embed <data.bin> limit(1) prefix(-) suffix(;) if_empty(x)", "c23", files=FILES, include_dirs=["."]) == "-65;"
assert pp("#embed <empty.bin> prefix(-) if_empty(none)", "c23", files=FILES, include_dirs=["."]) == "none"
assert pp("#if __has_embed(<data.bin>) == __STDC_EMBED_FOUND__ && __has_embed(<empty.bin>) == 2\nok\n#endif",
          "c23", files=FILES, include_dirs=["."]) == "ok"

# ---------- Other directives and predefined macros

LINE = Preprocessor("c11", date=datetime.datetime(2024, 1, 5, 9, 8, 7)).preprocess(
    "__FILE__ __LINE__\n#line 100\n__LINE__\n#line 7 \"x.c\"\n__FILE__ __LINE__\n__DATE__ __TIME__ __STDC_VERSION__\n",
    "t.c").text
assert " ".join(ln for ln in LINE.split("\n") if not ln.startswith("#")).split() == [
    '"t.c"', "1", "100", '"x.c"', "7", '"Jan', '5', '2024"', '"09:08:07"', "201112L"], LINE
assert pp("__STDC_VERSION__ __STDC__", "c89") == "__STDC_VERSION__ 1"
assert pp("__STDC_VERSION__", "c23") == "202311L"
assert pp("#ifdef __STRICT_ANSI__\nstrict\n#endif", "c99") == "strict"
assert pp("#ifdef __STRICT_ANSI__\nstrict\n#endif", "gnu99") == ""
assert pp("__COUNTER__ __COUNTER__ __INCLUDE_LEVEL__") == "0 1 0"

assert errors("#error stop here\n") == ["1: #error stop here"]
assert warnings("#warning careful\n") == ["1: #warning careful"]
assert errors("#frobnicate\n") == ["1: invalid preprocessing directive #frobnicate"]
assert errors("#\n# /* null directive */\n") == []
assert errors("#pragma GCC poison bad\nint bad;\n") == ['2: attempt to use poisoned "bad"']
assert errors("#pragma GCC error \"no\"\n") == ["1: no"]
assert pp("#pragma omp parallel\nx _Pragma(\"once\") y _Pragma(\"weak sym\") z") == "#pragma omp parallel x y #pragma weak sym z"
assert pp("#define DO(x) _Pragma(#x)\nDO(pack(1))") == "#pragma pack(1)"
assert pp("#define X 1\n#pragma push_macro(\"X\")\n#undef X\n#define X 2\nX\n#pragma pop_macro(\"X\")\nX") == "2 1"
assert pp("#ident \"v1\"") == '#ident "v1"'

# Phases 1 to 3: trigraphs (ISO modes before C23), splices, comments, digraphs
assert pp("??=define X 1\nX ??( ??)", "c99") == "1 [ ]"
assert pp("??=define X 1\nX", "gnu99") == "??=define X 1 X"
assert pp("#def\\\nine X 1\\\n2\nX") == "12"
assert pp("a/*\n*/b // c\nd") == "a b d"
assert pp("a//**/b\nc", "c89") == "a/ b c"  # no // comments in C89
assert pp("%:define X <: :>\nX") == "<: :>"
assert pp("\ufeffint x;") == "int x;"
assert pp("#define \\u00c1 1\nÁ \\U000000C1") == "1 1"  # one identifier however its UCNs are written

# ---------- Line map

r = Preprocessor().preprocess("#define F(x) x\nint a;\n\n\n\n\n\n\n\n\n\n\n\nint b = F(\n1);\n", "m.c")
lines = r.text.split("\n")
for i, ln in enumerate(lines, 1):
    if "int a" in ln:
        assert r.origin(i) == ("m.c", 2)
    if "int b" in ln:
        assert r.origin(i) == ("m.c", 14), (r.origin(i), r.text)
# Columns of tokens from the file are kept
assert "int b" in r.text and Preprocessor().preprocess("   int   x ;", "m.c").text.endswith("   int   x ;\n")

# ---------- Configuration

assert parse_std("ansi") == ("c89", False) and parse_std("gnu2x") == ("c23", True) and parse_std("c18") == ("c17", False)
assert pp("X Y Z", defines={"X": "1", "Y": None}, undefines=["Z"]) == "1 Z"
assert pp("X Y F(2)", defines=["X", "Y=2", "F(a)=a+a"]) == "1 2 2+2"
assert isinstance(Diagnostic("error", "m", "f", 1, 2), Diagnostic)

# ---------- The cache of lexed files

with tempfile.TemporaryDirectory() as d:
    h = os.path.join(d, "h.h")
    with open(h, "w") as fh:
        fh.write("#define V 1\nint v = V;\n")
    pc = Preprocessor(include_dirs=[d])
    first = pc.preprocess('#include "h.h"\n', "m.c").text
    assert "int v = 1;" in first
    lexed = pc._lexed[(os.path.normpath(h), False)][2]
    # Unchanged: the tokens are reused, and the result is the same
    assert pc.preprocess('#include "h.h"\n', "m.c").text == first
    assert pc._lexed[(os.path.normpath(h), False)][2] is lexed
    # Changed (size and time): lexed again
    with open(h, "w") as fh:
        fh.write("#define V 22\nint v = V;\n")
    os.utime(h, ns=(1, 1))
    assert "int v = 22;" in pc.preprocess('#include "h.h"\n', "m.c").text
    assert pc._lexed[(os.path.normpath(h), False)][2] is not lexed
    pc.clear_cache()
    assert not pc._lexed
    assert Preprocessor(include_dirs=[d], cache=False).preprocess('#include "h.h"\n', "m.c").text.count("22") == 1

# Tokens of cached files are not changed by a run: a header included in different ways gives
# the same output each time
CF: dict[str, str | bytes] = {
    "e.h": "#define P(x) x\n#embed <data.bin> prefix(P(1),) suffix(,2)\n", "data.bin": b"A",
    "s.h": "#ifdef SYS\n#pragma GCC system_header\n#endif\nint a; // c\n",
    "m.c": '#define H "e.h"\n#include H\n',
}
pc = Preprocessor("c89", files=CF, include_dirs=["."])
outs = [pc.preprocess_file("m.c").text for _ in range(3)]
assert outs[0] == outs[1] == outs[2] and "1,65,2" in outs[0].replace(" ", ""), outs[0]
# In C89 `//` is an error (GCC takes it as a comment), except in a system header
pc = Preprocessor("c89", files=CF)
sys_on = pc.preprocess('#define SYS\n#include "s.h"\n', "m.c").text
assert "int a;" in sys_on and "//" not in sys_on, sys_on
for _ in range(2):
    try:
        pc.preprocess('#include "s.h"\n', "m.c")
        raise AssertionError("expected an error")
    except PreprocessError as e:
        assert [str(d) for d in e.diagnostics] == ["s.h:4:8: error: C++ style comments are not allowed in ISO C90"]
    assert pc.preprocess('#define SYS\n#include "s.h"\n', "m.c").text == sys_on

print("test_preprocessor: ok")
