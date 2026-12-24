"""Runtime tests for the GLR parser generated from examples/cpp17/cpp17.polypact.

They pin down how the grammar's `#[prefer]` alternatives read the classic ambiguities of C++
(see the comment at the top of the spec) and parse the sample translation unit.
"""
import os

import cpp17
from cpp17 import (
    Call, Cast, Construct, DeclStmt, DFunc, DName, DParen, DPtr, ExprStmt, FuncDef, Ident, InitParens,
    NamespaceDef, Simple, SizeofType, Stmt, Template, TemplateId, TypeArg, to_sexp,
)


def stmt(src: str) -> Stmt:
    """The only statement of a function body."""
    unit = cpp17.parse_translation_unit("void g() { " + src + " }")
    f = unit.decls[0]
    assert isinstance(f, FuncDef)
    body = f.body
    assert len(body.stmts) == 1, to_sexp(unit)  # type: ignore[union-attr]
    return body.stmts[0]  # type: ignore[union-attr]


def is_decl(src: str) -> bool:
    s = stmt(src)
    assert isinstance(s, (DeclStmt, ExprStmt)), to_sexp(s)
    return isinstance(s, DeclStmt)


def expr(src: str) -> object:
    s = stmt(src + ";")
    assert isinstance(s, ExprStmt) and s._0 is not None, to_sexp(s)
    return s._0


# Declaration or expression statement
assert is_decl("a * b;")
assert is_decl("a<b> c;")
assert is_decl("a<b> * c;")
assert is_decl("T x = y;")
assert is_decl("T& r = x;")
assert is_decl("std::vector<std::vector<int>> v;")
assert not is_decl("int(x);")  # a cast to a built-in type: the declarator would start with `(`
assert not is_decl("f(x);")
assert not is_decl("T(x);")
assert not is_decl("f(*p);")
assert not is_decl("x(y)(z);")
assert not is_decl("f<a>(b);")
assert not is_decl("a < b;")
assert is_decl("void (*fp)(int) = nullptr;")

# `...` after a type expands a template argument; only a parameter is a pack without a name
for src in ("tuple<Ts...> x;", "f<Ts&...> x;", "struct alignas(Ts...) S { };"):
    assert "(PackArg (TypeArg " in to_sexp(cpp17.parse_translation_unit(src)), src
assert "DAbstractPack" in to_sexp(cpp17.parse_translation_unit("void f(Ts&&...);"))
assert ":params [] :variadic true" in to_sexp(cpp17.parse_translation_unit("using F = int(...);"))

# A parenthesized list initializes in a block, and declares a function at namespace scope
d = stmt("T x(y);")
assert isinstance(d, DeclStmt) and isinstance(d._0, Simple)
assert isinstance(d._0.decls[0].init, InitParens)
top = cpp17.parse_translation_unit("T f(y);").decls[0]
assert isinstance(top, Simple) and isinstance(top.decls[0].decl, DFunc) and top.decls[0].init is None

# Templates are preferred, also when the readings meet higher up
e = expr("f<a>(b)")
assert isinstance(e, Call) and isinstance(e._0, Ident) and isinstance(e._0._0, TemplateId)
e = expr("x = a < b > (c)")
assert "TemplateId" in to_sexp(e)
assert "TemplateId" not in to_sexp(expr("x = a < b && c > d"))
assert to_sexp(expr("x = a >> 2")) == '(AssignExpr Assign (Ident (Id "x")) (Binary Shr (Ident (Id "a")) (IntLit "2")))'
assert to_sexp(expr("x >>= 2")) == '(AssignExpr ShrAssign (Ident (Id "x")) (IntLit "2"))'

# Types where the operand may be one
assert isinstance(expr("sizeof(x)"), SizeofType)
assert to_sexp(expr("sizeof x")) == '(SizeofExpr (Ident (Id "x")))'
assert isinstance(expr("(a) * b"), Cast)
assert isinstance(expr("(T)(x)"), Cast)
e = expr("f<x>()")
assert isinstance(e, Call) and isinstance(e._0._0._1[0], TypeArg)  # type: ignore[attr-defined]
assert isinstance(expr("int(x)"), Construct)
assert isinstance(expr("T{x}"), Construct)

# Classes: constructors, `final`, pure-specifiers, bit-fields
unit = cpp17.parse_translation_unit(
    "struct A final : B { A(T); explicit A(int); virtual ~A() = 0; int x = 1, y{2}; void f() const override; int b : 3; };"
)
cls = unit.decls[0]
assert isinstance(cls, Simple)
spec = cls.specs[0]._0._0  # type: ignore[attr-defined]
assert spec.is_final and len(spec.members) == 6
ctor = spec.members[0]._0
assert len(ctor.specs) == 0 and isinstance(ctor.decls[0].decl, DFunc)
assert to_sexp(spec.members[4]._0.decls[0].virt) == "[Override]"
assert to_sexp(spec.members[5]._0.decls[0].width) == '(IntLit "3")'
# An unnamed class is not named `final`
assert "is_final false" in to_sexp(cpp17.parse_translation_unit("struct { int x; } s;"))
# `A::A()` defines a constructor rather than a function ::A returning A
f = cpp17.parse_translation_unit("A::A(int x) : y(x), z{2} {}").decls[0]
assert isinstance(f, FuncDef) and len(f.specs) == 0
# Deduction guides, `class T` as a type parameter
g = cpp17.parse_translation_unit("template<class T> X(T) -> X<T>;").decls[0]
assert isinstance(g, Template) and to_sexp(g._0) == '[(TypeParam :pack false :name (Some "T") :init None)]'

# Declarators
d = stmt("int (*f)(int);")
assert isinstance(d, DeclStmt) and isinstance(d._0, Simple)
fd = d._0.decls[0].decl
assert isinstance(fd, DFunc) and isinstance(fd._0, DParen) and isinstance(fd._0._0, DPtr)
assert isinstance(fd._0._0._1, DName)

# Locations start at the first token, also without specifiers before the type
d = stmt("Map m;")
assert isinstance(d, DeclStmt) and isinstance(d._0, Simple) and str(d._0.loc) == "1:12-1:18", str(d._0.loc)

# Errors: syntax errors and ambiguities that no preference settles
for src, what in [("int f( {", "expected"), ("struct A x {};", "expected `final`")]:
    try:
        cpp17.parse_translation_unit(src)
        raise AssertionError(src)
    except cpp17.ParseError as e:
        assert not e.has_value and len(e.errors) == 1 and what in e.message, e

# The sample translation unit
sample = os.path.join(os.environ["POLYPACT_ROOT"], "examples", "cpp17", "cpp17.input")
with open(sample, encoding="utf-8") as fh:
    unit = cpp17.parse_translation_unit(fh.read())
assert [type(d).__name__ for d in unit.decls] == ["NamespaceDef", "NamespaceDef", "Linkage", "FuncDef"]
ns = unit.decls[0]
assert isinstance(ns, NamespaceDef) and list(ns.name) == ["geom", "detail"] and len(ns.decls) == 5
main = unit.decls[3]
assert isinstance(main, FuncDef)
kinds = [type(s).__name__ for s in main.body.stmts]  # type: ignore[union-attr]
assert kinds == [
    "DeclStmt", "DeclStmt", "DeclStmt", "RangeFor", "If", "DeclStmt", "Switch", "Try", "DeclStmt", "DeclStmt",
    "DeclStmt", "DeclStmt", "ExprStmt", "ExprStmt", "Return",
], kinds
print("ok")
