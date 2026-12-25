"""End-to-end test of examples/c/c_pp.polypact: preprocessing directives, conditional groups and #if expressions."""

import c_pp
from c_pp import Conditional, Define, ParseError

def sx(src: str) -> str:
    return c_pp.to_sexp(c_pp.parse_source(src))


def parts(src: str) -> list[str]:
    return [c_pp.to_sexp(p) for p in c_pp.parse_source(src).parts]


def cond(e: str) -> str:
    return c_pp.to_sexp(c_pp.parse_if_expression(e))


# ---------------- Macro definitions ----------------

[obj, fn, spaced, va, named, empty, hashes] = c_pp.parse_source(
    "#define X 1\n"
    "#define F(a, b) ((a) + (b))\n"
    "#define G (x) - 1\n"
    "#define V(fmt, ...) printf(fmt, __VA_ARGS__)\n"
    "#define W(args...) f(args)\n"
    "#define E()\n"
    "#define S(x, y) #x x ## y\n"
).parts
assert isinstance(obj, Define) and obj.params is None and list(obj.body) == ["1"]
assert isinstance(fn, Define) and fn.params is not None and list(fn.params.names) == ["a", "b"]
assert list(fn.body) == ["(", "(", "a", ")", "+", "(", "b", ")", ")"], fn.body
# A space before `(` makes an object-like macro
assert isinstance(spaced, Define) and spaced.params is None and list(spaced.body) == ["(", "x", ")", "-", "1"]
assert c_pp.to_sexp(va).startswith('(Define :name "V" :params (Some (MacroParams :names ["fmt"] :variadic Anonymous))')
assert c_pp.to_sexp(named).startswith('(Define :name "W" :params (Some (MacroParams :names [] :variadic (Named :name "args")))')
assert c_pp.to_sexp(empty).startswith('(Define :name "E" :params (Some (MacroParams :names [] :variadic Fixed)) :body []')
assert isinstance(hashes, Define) and list(hashes.body) == ["#", "x", "x", "##", "y"]
# Continuation lines and comments
[d] = c_pp.parse_source("#define LONG a \\\n  b /* c\n d */ e\n").parts
assert isinstance(d, Define) and list(d.body) == ["a", "b", "e"], d.body
# Directive names inside a line are tokens, not directives
[d] = c_pp.parse_source("#define K(x) k(#undef x)\n").parts
assert isinstance(d, Define) and "#undef" in list(d.body)

# ---------------- Includes and other directives ----------------

assert parts('#include <sys/stat.h>\n#include "a b.h"\n#include_next <x.h>\n#import <y.h>\n#include CONFIG(h)\n') == [
    '(Include :kind IncludeFile :header (System :text "sys/stat.h") :loc @1:1-2:1)',
    '(Include :kind IncludeFile :header (Quoted :text "\\"a b.h\\"") :loc @2:1-3:1)',
    '(Include :kind IncludeNext :header (System :text "x.h") :loc @3:1-4:1)',
    '(Include :kind Import :header (System :text "y.h") :loc @4:1-5:1)',
    '(Include :kind IncludeFile :header (Computed :tokens ["CONFIG" "(" "h" ")"]) :loc @5:1-6:1)',
]
p = parts("#line 10 \"f.c\"\n#error don't\n#warning w\n#pragma GCC poison x\n#ident \"v\"\n#sccs \"w\"\n"
          "#assert machine(x86)\n#unassert machine\n#\n# 12 \"f.h\" 2\n#embed <data.bin> limit(4)\n%:define D 1\n")
assert [x.split(" ")[0] for x in p] == [
    "(Line", "(Diagnostic", "(Diagnostic", "(Pragma", "(Ident", "(Ident", "(Assertion", "(Assertion", "(NullDirective",
    "(NonDirective", "(Embed", "(Define",
], p
assert p[1].startswith('(Diagnostic :kind Error :message ["don" "\'" "t"]'), p[1]
assert p[9].startswith('(NonDirective :tokens ["12" "\\"f.h\\"" "2"]'), p[9]
assert p[10].startswith('(Embed :header (System :text "data.bin") :params ["limit" "(" "4" ")"]'), p[10]

# ---------------- Conditional groups ----------------

src = """\
#if defined(A) && A > 1
int a;
#  ifdef B
int b;
#  endif
#elif __has_include(<stdint.h>)
int c;
#elifndef C
#else /* comment */
int d;
#endif
int e;
"""
[c1, text] = c_pp.parse_source(src).parts
assert isinstance(c1, Conditional) and len(c1.branches) == 3
assert c_pp.to_sexp(c1.branches[0].cond) == \
    '(If :cond (Binary :op "&&" :left (Defined :name "A") :right (Binary :op ">" :left (Name :name "A") :right (Number :text "1"))))'
assert [c_pp.to_sexp(p).split(" ")[0] for p in c1.branches[0].body] == ["(Text", "(Conditional"]
assert c_pp.to_sexp(c1.branches[1].cond) == '(If :cond (HasInclude :next false :header (System :text "stdint.h")))'
assert c_pp.to_sexp(c1.branches[2].cond) == '(Ifndef :name "C")'
assert c1.otherwise is not None and len(c1.otherwise) == 1
assert c_pp.to_sexp(text) == '(Text :tokens ["int" "e" ";"] :loc @12:1-12:7)'

# ---------------- #if expressions ----------------

assert cond("1 + 2 * 3") == '(Binary :op "+" :left (Number :text "1") :right (Binary :op "*" :left (Number :text "2") :right (Number :text "3")))'
assert cond("a || b && c | d ^ e & f == g < h << i") == (
    '(Binary :op "||" :left (Name :name "a") :right (Binary :op "&&" :left (Name :name "b") :right (Binary :op "|" :left (Name :name "c") :right (Binary :op "^" :left (Name :name "d") :right (Binary :op "&" :left (Name :name "e") :right (Binary :op "==" :left (Name :name "f") :right (Binary :op "<" :left (Name :name "g") :right (Binary :op "<<" :left (Name :name "h") :right (Name :name "i")))))))))'
)
assert cond("a ? b : c ? d : e") == '(Cond :cond (Name :name "a") :if_true (Name :name "b") :if_false (Cond :cond (Name :name "c") :if_true (Name :name "d") :if_false (Name :name "e")))'
assert cond("!defined X && -1 < 'a'") == \
    '(Binary :op "&&" :left (Unary :op "!" :arg (Defined :name "X")) :right (Binary :op "<" :left (Unary :op "-" :arg (Number :text "1")) :right (CharLit :text "\'a\'")))'
assert cond("VERSION(1, (2, 3), ) >= 0x10L") == \
    '(Binary :op ">=" :left (MacroCall :name "VERSION" :args [["1"] ["(" "2" "," "3" ")"] []]) :right (Number :text "0x10L"))'
assert cond("__has_c_attribute(gnu::cold) && __has_builtin(__builtin_expect)") == (
    '(Binary :op "&&" :left (HasFeature :operator "__has_c_attribute" :tokens ["gnu" "::" "cold"]) :right (HasFeature :operator "__has_builtin" :tokens ["__builtin_expect"]))'
)
assert cond("__has_include_next(\"x.h\")") == '(HasInclude :next true :header (Quoted :text "\\"x.h\\""))'
assert cond("#machine(x86_64)") == '(AssertionTest :predicate "machine" :answer ["x86_64"])'
assert cond("defined __has_include") == '(Defined :name "__has_include")'

# ---------------- Errors ----------------

for src, msg in [
    ("#if 1\nint x;\n", '3:1: expected an elif group, "#else" or "#endif", found end of input'),
    ("#define F(a\n", '1:12: expected ")" before NL'),
]:
    try:
        c_pp.parse_source(src)
        raise AssertionError(f"expected an error for {src!r}")
    except ParseError as e:
        assert str(e) == msg, (src, str(e))

print("test_c_pp: ok")
