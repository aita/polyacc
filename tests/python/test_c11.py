"""Runtime tests for the C11 parser generated from examples/c11.polyacc.

The grammar leaves typedef names to the driver (the "lexer hack"). The driver below does it with the
checkpoint API:

* An IDENT whose text is a typedef name in scope is offered as TYPE_NAME, but only when the parser
  can take a TYPE_NAME there and the declaration specifiers being read hold no type specifier yet
  (so `T T;` in an inner scope declares a variable named T).
* After each `;` of a declaration, the declared names are recorded: as typedef names if the
  specifiers contain `typedef`, otherwise as ordinary identifiers that hide an outer typedef.
* `{` and `}` open and close scopes.
"""
import re
import typing as t

import c11
from c11 import (
    AssignExpr, Binary, Call, Cast, Declaration, DArray, DFunc, DName, DOldFunc, DParen, Direct,
    Element, Env, FuncDef, Ident, If, InputNeeded, ParseError, Shifting, AboutToReduce,
    HandlingError, Accepted, Rejected, SStorage, SType, Token, TokenKind, TopDecl, TranslationUnit,
    Storage, TypedefName, to_sexp,
)

SPEC_LISTS = (
    "declaration_specifiers", "specifier_qualifier_list",
    "nonempty_list(declaration_specifier)", "nonempty_list(specifier_qualifier)",
    "nonempty_list_rev(declaration_specifier)", "nonempty_list_rev(specifier_qualifier)",
)


class Scopes:
    def __init__(self) -> None:
        # name -> True for a typedef name, False for an ordinary identifier
        self.stack: list[dict[str, bool]] = [{}]

    def is_typedef(self, name: str) -> bool:
        for s in reversed(self.stack):
            if name in s:
                return s[name]
        return False


def declared_name(d: Direct) -> str | None:
    while True:
        if isinstance(d, DName):
            return d._0
        if isinstance(d, DParen):
            d = d._0.direct
        elif isinstance(d, (DArray, DFunc, DOldFunc)):
            d = d._0
        else:
            return None


def specs_of(value: object) -> list[object]:
    """Elements of a specifier list value: a FrozenList, or (while being built) a reversed linked list."""
    if isinstance(value, c11.FrozenList):
        return list(value)
    out: list[object] = []
    b: t.Any = value
    while b is not None:
        out.append(b[0])
        b = b[1]
    return out


def type_spec_seen(env: Env, tok: Token) -> bool:
    """Whether tok, read as an identifier, would follow a specifier list that already holds a type
    specifier (so it is a declarator, as in `T T;`).

    Reductions wait for the lookahead, so the parser is run ahead with tok as an IDENT up to its
    shift. Env is persistent: this leaves env untouched.
    """
    cp: c11.Checkpoint = InputNeeded(env).offer(tok)
    while isinstance(cp, AboutToReduce):
        cp = cp.resume()
    if not isinstance(cp, Shifting):
        return False
    top = cp.before.top()
    if top is None or top.symbol not in SPEC_LISTS:
        return False
    return any(isinstance(s, SType) for s in specs_of(top.value))


def classify(env: Env, tok: Token, scopes: Scopes) -> Token:
    if (tok.kind == TokenKind.IDENT and scopes.is_typedef(tok.text)
            and env.acceptable(TokenKind.TYPE_NAME) and not type_spec_seen(env, tok)):
        return tok._replace(kind=TokenKind.TYPE_NAME)
    return tok


def after_shift(stack: list[Element], scopes: Scopes) -> None:
    sym = stack[-1].symbol
    if sym == '"{"':
        scopes.stack.append({})
    elif sym == '"}"':
        if len(scopes.stack) > 1:
            scopes.stack.pop()
    elif sym == '";"' and len(stack) >= 3 and stack[-2].symbol == 'init_declarator_list' \
            and stack[-3].symbol == 'declaration_specifiers':
        specs = t.cast(c11.FrozenList[c11.Spec], stack[-3].value)
        is_td = any(isinstance(s, SStorage) and s._0 == Storage.Typedef for s in specs)
        for d in t.cast(c11.FrozenList[c11.InitDeclarator], stack[-2].value):
            name = declared_name(d.decl.direct)
            if name is not None:
                scopes.stack[-1][name] = is_td


def parse(src: str, typedefs: t.Iterable[str] = ()) -> TranslationUnit:
    scopes = Scopes()
    for n in typedefs:
        scopes.stack[0][n] = True
    tokens = c11.tokenize(src)
    cp: c11.Checkpoint = c11.start_translation_unit()
    while True:
        if isinstance(cp, InputNeeded):
            cp = cp.offer(classify(cp.env, next(tokens), scopes))
        elif isinstance(cp, Shifting):
            after_shift(cp.after.stack(), scopes)
            cp = cp.resume()
        elif isinstance(cp, AboutToReduce):
            cp = cp.resume()
        elif isinstance(cp, HandlingError):
            assert cp.error is not None
            raise ParseError(cp.error.loc, cp.error.message)
        elif isinstance(cp, Accepted):
            return t.cast(TranslationUnit, cp.value)
        elif isinstance(cp, Rejected):
            raise cp.error
        else:
            raise AssertionError(cp)


def sx(src: str, typedefs: t.Iterable[str] = ()) -> str:
    return to_sexp(parse(src, typedefs))


def stmts(body: str, typedefs: t.Iterable[str] = ()) -> list[str]:
    """S-expressions of the block items of `void f(void) { body }`."""
    u = parse("void f(void) {" + body + "}", typedefs)
    fd = u.decls[0]
    assert isinstance(fd, FuncDef)
    return [to_sexp(b) for b in fd.body]


def expr(e: str, typedefs: t.Iterable[str] = ()) -> str:
    [s] = stmts(e + ";", typedefs)
    assert s.startswith("(BStmt (ExprStmt (Some ") and s.endswith(")))"), s
    return s[len("(BStmt (ExprStmt (Some "):-3]


def fails(src: str) -> ParseError:
    try:
        parse(src)
    except ParseError as e:
        return e
    raise AssertionError(f"expected ParseError for {src!r}")


# ---------------- Expressions ----------------

# Precedence and associativity come from the stratified grammar
assert expr("a + b * c") == "(Binary Add (Ident \"a\") (Binary Mul (Ident \"b\") (Ident \"c\")))", expr("a + b * c")
assert expr("a - b - c") == "(Binary Sub (Binary Sub (Ident \"a\") (Ident \"b\")) (Ident \"c\"))"
assert expr("a = b = c") == "(AssignExpr Assign (Ident \"a\") (AssignExpr Assign (Ident \"b\") (Ident \"c\")))"
assert expr("a ? b : c ? d : e") == \
    "(Cond (Ident \"a\") (Ident \"b\") (Cond (Ident \"c\") (Ident \"d\") (Ident \"e\")))"
assert expr("x << 1 < y == z & m ^ n | o && p || q").startswith("(Binary LogOr (Binary LogAnd (Binary BitOr")
assert expr("a, b") == "(Comma (Ident \"a\") (Ident \"b\"))"
assert expr("*p++") == "(Unary Deref (PostInc (Ident \"p\")))"
assert expr("-~!x") == "(Unary Neg (Unary BitNot (Unary LogNot (Ident \"x\"))))"
assert expr("a[i].f->g(1, 2)") == \
    "(Call (PtrMember (Member (Index (Ident \"a\") (Ident \"i\")) \"f\") \"g\") [(IntConst \"1\") (IntConst \"2\")])", \
    expr("a[i].f->g(1, 2)")
assert expr("x += 0x1fUL") == "(AssignExpr AddAssign (Ident \"x\") (IntConst \"0x1fUL\"))"
assert expr("1.5e3f + .5 + 0x1p-3") == \
    "(Binary Add (Binary Add (FloatConst \"1.5e3f\") (FloatConst \".5\")) (FloatConst \"0x1p-3\"))"
assert expr("'a' + L'\\n'") == "(Binary Add (CharConst \"'a'\") (CharConst \"L'\\\\n'\"))"
# Adjacent string literals form one expression
assert expr('"ab" "cd"') == '(StringLit ["\\"ab\\"" "\\"cd\\""])', expr('"ab" "cd"')
assert expr("__func__") == "FuncName"
assert expr("sizeof x + sizeof(int) + _Alignof(long)") == \
    "(Binary Add (Binary Add (SizeofExpr (Ident \"x\")) (SizeofType {TypeName :specs [(SType Int)] :decl None})) " \
    "(AlignofType {TypeName :specs [(SType Long)] :decl None}))", expr("sizeof x + sizeof(int) + _Alignof(long)")
assert expr("_Generic(x, int: 1, default: 0)") == \
    "(Generic :control (Ident \"x\") :assocs [(AssocType {TypeName :specs [(SType Int)] :decl None} (IntConst \"1\")) " \
    "(AssocDefault (IntConst \"0\"))])", expr("_Generic(x, int: 1, default: 0)")

# Cast versus parenthesized expression: decided by the typedef name
assert expr("(T)*p", ["T"]) == \
    "(Cast {TypeName :specs [(SType (TypedefName \"T\"))] :decl None} (Unary Deref (Ident \"p\")))", expr("(T)*p", ["T"])
assert expr("(a)*p") == "(Binary Mul (Ident \"a\") (Ident \"p\"))"
assert expr("(unsigned char *)p") == \
    "(Cast {TypeName :specs [(SType Unsigned) (SType Char)] :decl (Some {Declarator :pointers [[]] :direct DAbstract})} " \
    "(Ident \"p\"))", expr("(unsigned char *)p")
# Compound literal with designators and a trailing comma
assert expr("(struct pt){ .x = 1, [2] = 3, }") == \
    "(CompoundLit {TypeName :specs [(SType (StructSpec :kind Struct :tag (Some \"pt\") :fields None))] :decl None} " \
    "[{Init :designators [(DField \"x\")] :value (IExpr (IntConst \"1\"))} " \
    "{Init :designators [(DIndex (IntConst \"2\"))] :value (IExpr (IntConst \"3\"))}])", \
    expr("(struct pt){ .x = 1, [2] = 3, }")
# A typedef name can also be a member name
assert expr("s.T + p->T", ["T"]) == "(Binary Add (Member (Ident \"s\") \"T\") (PtrMember (Ident \"p\") \"T\"))"

# ---------------- Declarations ----------------

assert sx("int x, *y = 0, z[10];") == (
    "{TranslationUnit :decls [(TopDecl (Declaration :specs [(SType Int)] :inits ["
    "{InitDeclarator :decl {Declarator :pointers [] :direct (DName \"x\")} :init None} "
    "{InitDeclarator :decl {Declarator :pointers [[]] :direct (DName \"y\")} :init (Some (IExpr (IntConst \"0\")))} "
    "{InitDeclarator :decl {Declarator :pointers [] :direct (DArray (DName \"z\") "
    "{ArrayBound :quals [] :static false :size (Size (IntConst \"10\"))})} :init None}] :loc @1:1-1:22))]}"
), sx("int x, *y = 0, z[10];")

# Pointer to function returning pointer to array: declarator nesting
u = parse("char (*(*f)(void))[4];")
d = u.decls[0]
assert isinstance(d, TopDecl) and isinstance(d._0, Declaration)
assert declared_name(d._0.inits[0].decl.direct) == "f"

# const pointers: the outermost pointer comes first
assert "{Declarator :pointers [[Const] [Volatile Restrict]] :direct (DName \"p\")}" in sx("int *const *volatile restrict p;")

# Storage classes, function specifiers, _Alignas, _Atomic as qualifier and as specifier
assert ":specs [(SStorage Static) (SFunc Inline) (SFunc Noreturn) (SType Void)]" in sx("static inline _Noreturn void die(void);")
assert "(SAlignType {TypeName :specs [(SType Double)] :decl None})" in sx("_Alignas(double) char buf[8];")
assert "(SAlignExpr (IntConst \"16\"))" in sx("_Alignas(16) char buf[8];")
assert "(SQual Atomic) (SType Int)" in sx("_Atomic int a;")
assert "(SType (AtomicType {TypeName :specs [(SType Int)] :decl None}))" in sx("_Atomic(int) a;")
assert "(SType (AtomicType {TypeName :specs [(SType Int)] :decl (Some {Declarator :pointers [[]] :direct DAbstract})}))" \
    in sx("_Atomic(int *) a;")

# Variable-length and qualified array parameters
assert "{ArrayBound :quals [Const] :static true :size (Size (Ident \"n\"))}" in sx("void g(int n, int a[static const n]);")
assert "{ArrayBound :quals [] :static false :size VarSize}" in sx("void g(int n, int a[*]);")

# Parameters: abstract, variadic, old-style
assert "{Params :params [{Param :specs [(SQual Const) (SType Char)] :decl (Some {Declarator :pointers [[]] :direct DAbstract})}] " \
    ":variadic true}" in sx("int printf(const char *, ...);")
s = sx("int f(a, b) int a; int b; { return a + b; }")
assert "(DOldFunc (DName \"f\") [\"a\" \"b\"])" in s and s.count("(Declaration ") == 2, s
assert "(DOldFunc (DName \"f\") [])" in sx("int f();")

# Struct, union, enum, bit fields, anonymous members
s = sx("struct S { int a : 3, : 0; union { int i; float f; }; struct S *next; } s;")
assert "{FieldDeclarator :decl (Some {Declarator :pointers [] :direct (DName \"a\")}) :width (Some (IntConst \"3\"))}" in s, s
assert "{FieldDeclarator :decl None :width (Some (IntConst \"0\"))}" in s, s
assert "(Field :specs [(SType (StructSpec :kind Union :tag None :fields (Some [" in s, s
assert sx("enum color { RED, GREEN = 2, BLUE, };") == (
    "{TranslationUnit :decls [(TopDecl (Declaration :specs [(SType (EnumSpec :tag (Some \"color\") :items (Some ["
    "{Enumerator :name \"RED\" :value None} {Enumerator :name \"GREEN\" :value (Some (IntConst \"2\"))} "
    "{Enumerator :name \"BLUE\" :value None}])))] :inits [] :loc @1:1-1:38))]}"
), sx("enum color { RED, GREEN = 2, BLUE, };")
assert "(StaticAssertDecl {StaticAssert :cond (Binary Eq (SizeofType {TypeName :specs [(SType Int)] :decl None}) " \
    "(IntConst \"4\")) :message [\"\\\"int\\\"\"]})" in sx('_Static_assert(sizeof(int) == 4, "int");')

# Nested initializer lists
assert ":init (Some (IList [{Init :designators [] :value (IList [{Init :designators [] :value (IExpr (IntConst \"1\"))}])} " \
    "{Init :designators [(DField \"b\") (DIndex (IntConst \"0\"))] :value (IExpr (IntConst \"2\"))}]))" \
    in sx("struct T t = { { 1 }, .b[0] = 2 };")

# ---------------- Typedef names (the lexer hack) ----------------

prog = """
typedef unsigned long size_t;
typedef struct node { int v; struct node *next; } node, *link;
size_t len(link l) {
    size_t n = 0;
    for (; l; l = l->next) n++;
    return n;
}
"""
u = parse(prog)
f = u.decls[2]
assert isinstance(f, FuncDef)
assert f.specs == c11.FrozenList([SType(TypedefName("size_t"))])
assert "{Param :specs [(SType (TypedefName \"link\"))] :decl (Some {Declarator :pointers [] :direct (DName \"l\")})}" \
    in to_sexp(f.decl)

# A typedef name declared in a block goes out of scope at its end
try:
    parse("void f(void) { typedef int T; } T x;")
except ParseError:
    pass
else:
    raise AssertionError("T should be out of scope")

# An inner ordinary declaration hides an outer typedef name, and `T T;` declares a variable
assert stmts("int T; T = 1;", ["T"]) == [
    "(BDecl (Declaration :specs [(SType Int)] :inits [{InitDeclarator :decl {Declarator :pointers [] :direct (DName \"T\")} "
    ":init None}] :loc @1:15-1:21))",
    "(BStmt (ExprStmt (Some (AssignExpr Assign (Ident \"T\") (IntConst \"1\")))))",
], stmts("int T; T = 1;", ["T"])
assert stmts("T T; T = 1;", ["T"])[0].startswith(
    "(BDecl (Declaration :specs [(SType (TypedefName \"T\"))] :inits [{InitDeclarator :decl {Declarator :pointers [] "
    ":direct (DName \"T\")}"), stmts("T T; T = 1;", ["T"])
assert stmts("T T; T = 1;", ["T"])[1] == "(BStmt (ExprStmt (Some (AssignExpr Assign (Ident \"T\") (IntConst \"1\")))))"
# ... while `T * x;` is a declaration when T names a type and a multiplication otherwise
assert stmts("T * x;", ["T"])[0].startswith("(BDecl (Declaration :specs [(SType (TypedefName \"T\"))]")
assert stmts("T * x;")[0] == "(BStmt (ExprStmt (Some (Binary Mul (Ident \"T\") (Ident \"x\")))))"

# ---------------- Statements ----------------

b = stmts("""
    if (a) if (b) x(); else y();
    while (i < n) { i++; continue; }
    do --i; while (i);
    for (int k = 0; k < 10; k++) ;
    for (;;) break;
    switch (c) { case 1: case 2: r = 1; break; default: r = 0; }
    goto end;
    end: return;
""")
# Dangling else binds to the inner if
assert b[0] == "(BStmt (If (Ident \"a\") (If (Ident \"b\") (ExprStmt (Some (Call (Ident \"x\") []))) " \
    "(Some (ExprStmt (Some (Call (Ident \"y\") []))))) None))", b[0]
assert b[1] == "(BStmt (While (Binary Lt (Ident \"i\") (Ident \"n\")) " \
    "(Compound [(BStmt (ExprStmt (Some (PostInc (Ident \"i\"))))) (BStmt Continue)])))", b[1]
assert b[2] == "(BStmt (DoWhile (ExprStmt (Some (PreDec (Ident \"i\")))) (Ident \"i\")))", b[2]
assert b[3].startswith("(BStmt (For :init (ForDecl (Declaration :specs [(SType Int)]"), b[3]
assert b[3].endswith(":step (Some (PostInc (Ident \"k\"))) :body (ExprStmt None)))"), b[3]
assert b[4] == "(BStmt (For :init (ForExpr None) :cond None :step None :body Break))", b[4]
assert b[5].startswith("(BStmt (Switch (Ident \"c\") (Compound [(BStmt (CaseStmt (IntConst \"1\") (CaseStmt"), b[5]
assert b[6] == "(BStmt (Goto \"end\"))"
assert b[7] == "(BStmt (Labeled \"end\" (Return None)))"

# Comments and preprocessor lines are skipped
def no_loc(x: str) -> str:
    return re.sub(r"@[0-9:-]+", "@", x)


assert no_loc(sx("#include <stdio.h>\n/* c */ int x; // d\n")) == no_loc(sx("int x;"))

# ---------------- Errors ----------------

e = fails("int x = ;")
assert e.loc.start.line == 1 and e.loc.start.col == 9, e.loc
e = fails("void f(void) { if (x) else y(); }")
assert "else" in str(e), str(e)
# Messages are built from the automaton: categories, context, missing tokens, unclosed brackets
for src, msg in [
    ("int x = ;", '1:9: expected an initializer after `=`, found ";"'),
    ("void f(void) { if (x) else y(); }", '1:23: expected a statement after `if (...)`, found "else"'),
    ("int f(void) { return 1 }", '1:24: expected ";" before "}"'),
    ("int x", '1:6: expected ";" at end of input'),
    ("void f(void) { g(1, 2; }", '1:22: expected ")" before ";"; "(" at 1:17 has no matching ")"'),
    ("int main( { }", '1:11: expected a parameter type list, IDENT or ")" after `(`, found "{"; "(" at 1:9 has no matching ")"'),
    ("void f(void) { a = b c; }", "1:22: unexpected IDENT"),
]:
    assert str(fails(src)) == msg, (src, str(fails(src)))

# Without the driver, a typedef name is just an identifier
try:
    c11.parse_translation_unit("typedef int T; T x;")
except ParseError:
    pass
else:
    raise AssertionError("plain parse should not know typedef names")

# ---------------- A larger program ----------------

big = """
#include <stddef.h>
typedef struct { const char *key; int value; } entry;
typedef int (*cmp_fn)(const void *, const void *);
static int by_key(const void *a, const void *b) {
    const entry *x = a, *y = b;
    return strcmp(x->key, y->key);
}
entry table[] = { { "one", 1 }, { "two", 2 }, [5] = { .key = "six", .value = 6 }, };
int lookup(const char *k, size_t n, cmp_fn cmp) {
    entry probe = { k, 0 };
    for (size_t i = 0; i < n; ++i) {
        if (cmp(&probe, &table[i]) == 0)
            return table[i].value;
        else if (i > 100)
            break;
    }
    return (int)-1;
}
"""
u = parse(big, ["size_t"])
assert len(u.decls) == 5, len(u.decls)
assert isinstance(u.decls[4], FuncDef)

print("test_c11 ok")
