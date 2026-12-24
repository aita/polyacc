"""Tokens of kinds the grammar has not, which a lexer of the user's own can make (tests/python.rs)."""

import kinds as m

GLR = not hasattr(m, "start_main")

for kind in (-(2**80), -65535, -5, -1, len(m.TokenKind), len(m.TokenKind) + 1, 0x7FFF, 0xFFFF, 2**31 - 1, 2**31, 2**32 + 2, 2**80):
    for at in range(4):
        tokens = list(m.tokenize("1 2, 3"))
        tokens[at] = tokens[at]._replace(kind=kind)
        want = f"{tokens[at].loc.start}: unknown token kind {kind}"
        try:
            m.parse_main_tokens(tokens)
            raise AssertionError(f"{kind} at {at} is accepted")
        except m.ParseError as e:
            assert str(e) == want, (str(e), want)
        r = m.try_parse_main_tokens(tokens)
        assert not r.accepted and [f"{e.loc.start}: {e.message}" for e in r.errors] == [want], r
    if not GLR:
        # Read ahead for a repair
        r = m.try_parse_main_tokens([*m.tokenize(", 1")][:2] + [tokens[3]._replace(kind=kind)])
        assert r.errors[-1].message == f"unknown token kind {kind}", r
        start = m.start_main()
        assert isinstance(start, m.InputNeeded) and not start.env.acceptable(kind)
        for watch in (None, ()):
            cp = start.offer(tokens[0]._replace(kind=kind), watch)
            assert isinstance(cp, m.HandlingError) and cp.env.errors[0].message == f"unknown token kind {kind}", cp
