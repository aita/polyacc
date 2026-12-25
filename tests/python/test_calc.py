"""Runtime tests for the parser generated from calc.polypact (parsing and the checkpoint API)."""
import copy as copying
import pickle
import sys
import threading

import calc
from calc import (AboutToReduce, Accepted, HandlingError, InputNeeded, ParseError, Rejected, Shifting, TokenKind, to_sexp)


def e(src: str) -> str:
    return to_sexp(calc.parse_program(src).main)


# Precedence and associativity
assert e("1 - 2 - 3") == "(Binop :op Sub :lhs (Binop :op Sub :lhs (Num 1) :rhs (Num 2)) :rhs (Num 3))"
assert e("1 + 2 * 3") == "(Binop :op Add :lhs (Num 1) :rhs (Binop :op Mul :lhs (Num 2) :rhs (Num 3)))"
assert e("-1 * 2") == "(Binop :op Mul :lhs (Neg (Num 1)) :rhs (Num 2))"
assert e("(1 + 2) * 3") == "(Binop :op Mul :lhs (Binop :op Add :lhs (Num 1) :rhs (Num 2)) :rhs (Num 3))"
# Dangling else binds to the inner if
assert e("if a then if b then c else d") == '(If (Var "a") (If (Var "b") (Var "c") (Some (Var "d"))) None)'
# let body extends as far right as possible
assert e("let x = 1 in x + 1") == '(Let :name "x" :value (Num 1) :body (Binop :op Add :lhs (Var "x") :rhs (Num 1)))'
assert e("f()") == '(Call :fn "f" :args [])'
assert e("f(1, g(2))") == '(Call :fn "f" :args [(Num 1) (Call :fn "g" :args [(Num 2)])])'
# Keywords and identifiers
assert e("letx") == '(Var "letx")'
p = calc.parse_program("def f(a, b) = a;\ndef g() = 1;\n0")
assert [d.name for d in p.defs] == ["f", "g"] and list(p.defs[0].params) == ["a", "b"]
assert str(p.defs[1].loc) == "2:1-2:13"

# Tokens
toks = list(calc.tokenize("let x = 12"))
assert [t.kind for t in toks] == [TokenKind.LET, TokenKind.IDENT, TokenKind.EQ, TokenKind.NUM, TokenKind.EOF]
assert toks[3].value == 12 and toks[1].value == "x"

# Parsing from an external token stream
toks2 = list(calc.tokenize("let x = 12 in x"))
assert to_sexp(calc.parse_program_tokens(toks2).main) == '(Let :name "x" :value (Num 12) :body (Var "x"))'
# EOF at the end may be left out
assert calc.parse_program_tokens(iter(toks2[:-1])).main == calc.parse_program_tokens(toks2).main
# Tokens that have only lines and columns, or only offsets, are not taken for empty ones
toks3 = list(calc.tokenize("def f(a) =\n  a;\n0"))
at = lambda t, f: t._replace(loc=calc.Loc(f(t.loc.start), f(t.loc.end)))
no_offsets = [at(t, lambda p: calc.Pos(0, p.line, p.col)) for t in toks3]
only_offsets = [at(t, lambda p: calc.Pos(p.offset, 1, 1)) for t in toks3]
assert calc.parse_program_tokens(no_offsets).defs[0].loc == calc.Loc(calc.Pos(0, 1, 1), calc.Pos(0, 2, 5))
assert calc.parse_program_tokens(only_offsets).defs[0].loc == calc.Loc(calc.Pos(0, 1, 1), calc.Pos(15, 1, 1))
try:
    calc.parse_program_tokens([])
    raise AssertionError
except ParseError as err:
    assert err.found == "end of input"


# Errors
try:
    calc.parse_program("1 +")
    raise AssertionError()
except ParseError as ex:
    assert ex.found == "end of input" and "NUM" in ex.expected

# Checkpoint API
cp: calc.Checkpoint = calc.start_program()
assert isinstance(cp, InputNeeded)
it = iter(calc.tokenize("1 + 2"))
seen = set()
saved = None
while True:
    seen.add(type(cp).__name__)
    if isinstance(cp, InputNeeded):
        tok = next(it)
        if tok.kind == TokenKind.PLUS:
            saved = cp
            assert cp.env.acceptable(TokenKind.STAR) and not cp.env.acceptable(TokenKind.NUM)
        cp = cp.offer(tok)
    elif isinstance(cp, (Shifting, AboutToReduce, HandlingError)):
        cp = cp.resume()
    elif isinstance(cp, Accepted):
        break
    else:
        raise AssertionError(cp)
assert {"InputNeeded", "Shifting", "AboutToReduce", "Accepted"} <= seen
assert isinstance(cp, Accepted)
assert to_sexp(cp.value) == "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}"

# A saved checkpoint can be resumed with a different continuation (persistence)
assert saved is not None


def drive(cp: calc.Checkpoint, src: str) -> calc.Checkpoint:
    toks = iter(calc.tokenize(src))
    while not isinstance(cp, (Accepted, Rejected)):
        if isinstance(cp, InputNeeded):
            cp = cp.offer(next(toks))
        elif isinstance(cp, (Shifting, AboutToReduce, HandlingError)):
            cp = cp.resume()
    return cp


r1 = drive(saved, "* 3")
r2 = drive(saved, "- 4")
assert isinstance(r1, Accepted) and isinstance(r2, Accepted)
assert to_sexp(r1.value) == "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}", to_sexp(r1.value)
assert to_sexp(r2.value) == "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}"
r3 = drive(saved, ")")
assert isinstance(r3, Rejected) and r3.error.found == '")"'
assert saved.env.expected_tokens()[0] == "end of input"

# calc has no error productions: the parser goes on to find more errors, but there is no value
def failure(src: str, max_errors: int = 100) -> calc.ParseError:
    try:
        calc.parse_program(src, max_errors=max_errors)
    except calc.ParseError as e:
        return e
    raise AssertionError(src)


err = failure("1 + * 2")
assert not err.has_value and err.value is None and not err.diagnostics
assert [(str(e.loc.start), e.found) for e in err.errors] == [("1:5", '"*"')], err.errors
assert (err.loc, err.message, err.expected, err.found) == (err.errors[0].loc, err.errors[0].message, err.errors[0].expected, '"*"')
many = "def f(= 1; 2 + $ )"
err, one = failure(many), failure(many, 1)
assert len(err.errors) == 2 and one.errors == err.errors[:1] and str(one) == f"{one.loc.start}: {one.message}"
assert str(err) == str(one) + " (and 1 more error)"
assert len(failure("1 + $ " * 150).errors) == 100 and str(failure("$ $ $")).endswith(" (and 2 more errors)")
copy = pickle.loads(pickle.dumps(err))
assert str(copy) == str(err) and copy.errors == err.errors
assert to_sexp(calc.parse_program("1 + 2")) == "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}"

# The rows of the tables are made when a parse first needs them, also by several threads at once
src = "def f(a, b) = if a then -b else a * 2;\nlet x = f(1, 2 + 3) in x - (1 + 2)"
want = to_sexp(calc.parse_program(src))
tables, lexer = calc._TABLES, calc._LEX
interval = sys.getswitchinterval()
sys.setswitchinterval(1e-6)
for _ in range(100):
    tables.action[:] = tables.goto[:] = [calc._PENDING] * len(tables.action)
    lexer.rows[:] = [calc._NO_ROW] * len(lexer.rows)
    got: list[str] = []
    start = threading.Barrier(4)

    def work() -> None:
        start.wait()
        got.append(to_sexp(calc.parse_program(src)))

    threads = [threading.Thread(target=work) for _ in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert got == [want] * 4, got
sys.setswitchinterval(interval)
print("calc: ok")

# Locations: a Loc is a named tuple, and with the extension module a smaller object that behaves as one
P, L = calc.Pos, calc.Loc
l = L(P(3, 1, 4), P(9, 2, 1))
assert type(l) is type(p.defs[0].loc) and type(p.defs[0].loc.start) is P
assert (l.start, l.end) == (P(3, 1, 4), P(9, 2, 1)) and str(l) == "1:4-2:1"
assert repr(l) == "Loc(start=Pos(offset=3, line=1, col=4), end=Pos(offset=9, line=2, col=1))", repr(l)
start, end = l
assert start == l[0] and end == l[-1] and len(l) == 2 and tuple(l) == (start, end) and list(l[:1]) == [start]
assert l == L(start, end) and not l != L(start, end) and l == (start, end) and (start, end) == l
assert l != L(start, start) and l != 1 and l != (1, 2, 3)
assert hash(l) == hash(L(start, end)) and len({l, L(start, end), L(end, end)}) == 2
assert l < L(start, P(10, 2, 2)) and sorted([L(end, end), l])[0] == l and l >= l
assert l._replace(end=start) == L(start, start) and L(start=start, end=end) == l == L._make([start, end])
assert l._asdict() == {"start": start, "end": end} and l._fields == ("start", "end")
for proto in range(pickle.HIGHEST_PROTOCOL + 1):
    assert pickle.loads(pickle.dumps(l, proto)) == l
assert copying.copy(l) == l and copying.deepcopy([l]) == [l]
match l:
    case L(a, end=b):
        assert (a, b) == (start, end)
    case _:
        raise AssertionError
for bad in (lambda: L(start), lambda: L(), lambda: l._replace(x=1), lambda: setattr(l, "start", end)):
    try:
        bad()
    except (TypeError, ValueError, AttributeError):
        pass
    else:
        raise AssertionError
