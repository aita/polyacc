"""The plain module (`--opt style=plain`, in plain/) gives what the usual one gives, with tests/python/plain.polypact."""

import dataclasses
import enum

import plain.plain_test as p
import plain_test as m


class Ext:
    def check(self, a0: int) -> int:
        if a0 > 100:
            raise m.ActionError("too large")
        return a0

    def paint(self, a0: str) -> m.Color:
        if a0 not in ("red", "green"):
            raise m.ActionError("no color")
        return m.Color.Red if a0 == "red" else m.Color.Green


class PlainExt(p.Externs):
    def check(self, a0: int) -> int:
        if a0 > 100:
            raise p.ActionError("too large")
        return a0

    def paint(self, a0: str) -> p.Color:
        if a0 not in ("red", "green"):
            raise p.ActionError("no color")
        return p.Color.Red if a0 == "red" else p.Color.Green


def show(x: object) -> object:
    """A value with its locations, the same for both modules."""
    if isinstance(x, (m.Loc, p.Loc)):
        return tuple((q.offset, q.line, q.col) for q in (x.start, x.end))
    if isinstance(x, enum.Enum):
        return x.name
    if dataclasses.is_dataclass(x):
        return type(x).__name__, [(f.name, show(getattr(x, f.name))) for f in dataclasses.fields(x)]
    if isinstance(x, (list, tuple, m.FrozenList)):
        return [show(y) for y in x]
    return x


def outcome(module, externs, text):
    try:
        return show(module.parse_main(text, externs))
    except m.ParseError as e:
        return show(e.errors[0])
    except p.ParseError as e:
        return show(e.error)


seen = set()
for text in """1 + 2 + x|(1 + x)|!7|!101|1 + !101|@3 4|@ 3 101|@101 3|%red[%green[x]]|%blue[1]|%green[%green[%red[x]]]
%red[0 + 1 + 2 + y]|%red[5 + 23]|%red[5 + 1]|%red[y]|%green[z]|%red[%green[%green[y]]]|((x))|(1 + 2) + 3 + 4
(1|1 +|)|é1|99999999999999999999|x x|""".replace("\n", "|").split("|"):
    want = outcome(m, Ext(), text)
    assert outcome(p, PlainExt(), text) == want, (text, want, outcome(p, PlainExt(), text))
    seen.add(str(want))
assert len(seen) > 20, len(seen)

# The limit of the depth of values: the location and message of the error are the same
deep = "%red[" * 1001 + "1" + "]" * 1001
want = outcome(m, Ext(), deep)
assert "nested too deeply" in str(want) and outcome(p, PlainExt(), deep) == want, (want, outcome(p, PlainExt(), deep))
assert p.parse_main("%red[%red[1]]", PlainExt(), max_depth=3) is not None

# A lexer of one's own; EOF may be left out
loc = p.Loc(p.Pos(0, 1, 1), p.Pos(1, 1, 2))
num = p.Token(p.TokenKind.NUM, p.V_int(5), loc, "5")
assert p.parse_main_tokens([num], PlainExt()) == p.Num(5, loc)
for bad, message in (
    (p.Token(99, p.Value(), loc, "?"), "1:1: unknown token kind 99"),
    (p.Token(-1, p.Value(), loc, "?"), "1:1: unknown token kind -1"),
    (p.Token(1, p.Value(), loc, "?"), "1:1: invalid token"),
):
    try:
        p.parse_main_tokens([bad], PlainExt())
    except p.ParseError as e:
        assert str(e) == message, e
    else:
        raise AssertionError(message)
