"""End-to-end tests for yacc-style error recovery (tests/python/recover.polypact)."""

import recover as r


def run(src: str) -> tuple[str | None, list[tuple[str, str]]]:
    res = r.try_parse_prog(src)
    value = r.to_sexp(res.value) if res.accepted else None
    return value, [(f"{e.loc.start}", e.message) for e in res.errors]


# No errors
v, errs = run("print 1; x = 2;")
assert v == '[(Print (Num 1)) (Assign "x" (Num 2))]', v
assert errs == []
assert r.try_parse_prog("print 1;").ok

# Statement-level recovery: `error ";"`
v, errs = run("print 1 +; x = 2;")
assert v == '[(Bad :msg "expected an expr after `+`, found \\";\\"" :at @1:10-1:11 :span @1:1-1:11) (Assign "x" (Num 2))]', v
assert errs == [("1:10", 'expected an expr after `+`, found ";"')], errs

# Expression-level recovery: `"(" error ")"`; the error value is the reported error
v, errs = run("print (1 + + 2); y = 3;")
assert v == '[(Print (ErrExpr "\\"+\\"")) (Assign "y" (Num 3))]', v
assert errs == [("1:12", 'expected an expr after `+`, found "+"')], errs

# Tokens are discarded until one fits; the error symbol spans the popped and discarded input
v, errs = run("x = 1 = 2 = 3; print x;")
assert v is not None and v.startswith('[(Bad :msg "expected \\"+\\" or \\";\\" after `= ...`, found \\"=\\"') and ":at @1:7-1:8 :span @1:1-1:14" in v, v
assert v.endswith('(Print (Var "x"))]'), v
assert len(errs) == 1

# Completed phrases before the error are kept (default reduction during recovery)
v, errs = run("print 1; = = ; print 2;")
assert v is not None and v.startswith("[(Print (Num 1)) (Bad ") and v.endswith("(Print (Num 2))]"), v
assert errs == [("1:10", 'expected IDENT before "="')], errs

# No new report until 3 tokens have been shifted
v, errs = run("a = 1 b = 2; c = 3 d = 4 e = 5;")
assert [e[0] for e in errs] == ["1:7", "1:20"], errs
v, errs = run("print + ; + ;")
assert [e[0] for e in errs] == ["1:7"], errs  # only ";" was shifted before the second "+"
v, errs = run("print + ; print 1 + ;")
assert [e[0] for e in errs] == ["1:7", "1:21"], errs

# Lexical errors are reported once and enter recovery as error tokens
v, errs = run("print 1 $ 2; print 3;")
assert errs == [("1:9", "unexpected character '$'")], errs
assert v is not None and ":msg \"unexpected character '$'\"" in v and v.endswith("(Print (Num 3))]"), v
toks = list(r.tokenize("1 $ 2"))
assert [t.kind for t in toks] == [r.TokenKind.NUM, r.TokenKind.ERROR, r.TokenKind.NUM, r.TokenKind.EOF]

# Action errors (`error "..."`) are reported and recovered like YYERROR
v, errs = run("check 0; print 1;")
assert errs[0] == ("1:1", "check failed"), errs
assert v is not None and v.startswith('[(Bad :msg "check failed"'), v

# Unrecoverable: end of input inside a statement, or nothing can shift error
res = r.try_parse_prog("print 1")
assert not res.accepted and res.value is None
assert len(res.errors) == 1 and res.errors[0].found == "end of input", res.errors

# Non-recovering entry point raises on the first error of any kind
for src, msg in [("print 1 $;", "1:9: unexpected character '$'"), ("check 0;", "1:1: check failed"), ("print ;", '1:7: expected an expr after `print`, found ";"')]:
    try:
        r.parse_prog(src)
    except r.ParseError as e:
        assert str(e).startswith(msg), (src, str(e))
    else:
        raise AssertionError(src)

# Checkpoint API: HandlingError carries the error, resume() recovers
cp: r.Checkpoint = r.start_prog()
seen: list[r.SyntaxErrorInfo | None] = []
tokens = r.tokenize("print + ; print 2;")
while not isinstance(cp, (r.Accepted, r.Rejected)):
    if isinstance(cp, r.InputNeeded):
        cp = cp.offer(next(tokens))
    elif isinstance(cp, r.HandlingError):
        seen.append(cp.error)
        cp = cp.resume()
    else:
        cp = cp.resume()
assert isinstance(cp, r.Accepted)
assert seen[0] is not None and seen[0].found == '"+"', seen
assert all(s is None for s in seen[1:]), seen
assert len(cp.errors) == 1

# watch: the parser stops at AboutToReduce only for the given productions, with the same outcome
def run_watching(src: str, watch: set[int] | None) -> tuple[str, list[str], list[int]]:
    cp: r.Checkpoint = r.start_prog()
    toks = r.tokenize(src)
    stops: list[int] = []
    while not isinstance(cp, (r.Accepted, r.Rejected)):
        if isinstance(cp, r.InputNeeded):
            cp = cp.offer(next(toks), watch)
        elif isinstance(cp, r.AboutToReduce):
            stops.append(cp.production)
            cp = cp.resume(watch)
        elif isinstance(cp, r.Shifting):
            cp = cp.resume(watch)
        else:
            cp = cp.resume()
    out = r.to_sexp(cp.value) if isinstance(cp, r.Accepted) else "rejected"
    return out, [f"{e.loc.start}: {e.message}" for e in cp.errors], stops


for src in ["print 1 + 2 * 3;", "print + ; print 2;", "check 0; print (1;", "print 1 $ 2;", "print"]:
    full = run_watching(src, None)
    assert full[2], src
    for watch in [set(), {full[2][0]}, set(full[2])]:
        got = run_watching(src, watch)
        assert got[:2] == full[:2], (src, watch, got, full)
        assert set(got[2]) <= watch, (src, watch, got[2])
    assert run_watching(src, set(full[2]))[2] == full[2], src

# Inspection: stack, top, pop, items
cp = r.start_prog()
for tok in r.tokenize("print ( 1"):
    if tok.kind == r.TokenKind.EOF:
        break
    assert isinstance(cp, r.InputNeeded)
    cp = cp.offer(tok)
    while isinstance(cp, (r.Shifting, r.AboutToReduce)):
        cp = cp.resume()
assert isinstance(cp, r.InputNeeded)
env = cp.env
# The bottom entry is the (empty) builder of list(stmt); NUM is reduced at once, without a lookahead
assert [e.symbol for e in env.stack()] == ["list_rev(stmt)", '"print"', '"("', "expr"], env.stack()
top = env.top()
assert top is not None and top.symbol == "expr" and r.to_sexp(top.value) == "(Num 1)" and str(top.loc) == "1:9-1:10"
assert [str(it) for it in env.items()] == ['expr -> expr . "+" expr', 'expr -> "(" expr . ")"'], env.items()
assert env.lookahead is None
popped = env.pop()
assert popped is not None and [e.symbol for e in popped.stack()][-1] == '"("'
assert any(str(it) == 'expr -> "(" . expr ")"' for it in popped.items()), popped.items()
assert r.start_prog().env.top() is None

print("ok")
