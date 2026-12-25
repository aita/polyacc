"""The parser of tests/ocaml/host.polypact with host.types: the output is that of host_test.ml."""

from __future__ import annotations

import host
from host_ast import Arg, Binary, Call, Const, Expr, IntLit, Name, NullLit, Span, StrLit
from host_stmts import Block, Eval, Let, Sign, Stmt


def loc(s: Span) -> str:
    return f"{s.line}:{s.col}-{s.end_line}:{s.end_col}"


def expr(e: Expr) -> str:
    match e:
        case Const(IntLit(n)):
            s = str(n)
        case Const(StrLit(t)):
            s = f'"{t}"'
        case Const(NullLit()):
            s = "null"
        case Name():
            s = e.id
        case Binary():
            s = f"({expr(e.lhs)} {e.op.value} {expr(e.rhs)})"
        case Call(f, args):
            s = f"{expr(f)}({', '.join(map(arg, args))})"
        case _:
            raise TypeError(e)
    return f"{s}@{loc(e.span)}"


def arg(a: Arg) -> str:
    return f"{a.name or '_'}={expr(a.value)} in {loc(a.where)}"


def stmt(s: Stmt) -> str:
    match s:
        case Let(name=n, value=e):
            t = f"let {n} = {expr(e)}"
        case Eval(value=e):
            t = expr(e)
        case Block(body=ss):
            t = "{" + "; ".join(map(stmt, ss)) + "}"
        case _:
            raise TypeError(s)
    return f"{t}@{loc(s.span)}"


class Externs:
    def known(self, a0: str, a1: Expr) -> bool:
        return a0 == "old" or isinstance(a1, Const) and a1.value == NullLit()


for text in ["let x = 1 + 2 - y;\n{ f(1, a = \"s\")(null); }", "let old =\n  0 + f(a = 1);", "1 ! 2; a ! b = 3;", "let x = null; 1 +;"]:
    try:
        ss = host.parse_stmts(text, Externs())
    except host.ParseError as e:
        for x in e.errors:
            print(x)
    else:
        for s in ss:
            print(stmt(s))
        print(host.to_sexp(ss))
assert host.to_sexp(Sign.PLUS) == "Add"
