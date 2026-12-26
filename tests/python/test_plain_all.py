"""What a plain module (`--opt style=plain`, in plain/) has only for some specs, with tests/python/plain_all.polypact:
it gives what the usual module gives, and its parse functions take the features, states, levels and reports."""

import dataclasses
import enum
import inspect
import random
import time

import plain.plain_all as p
import plain_all as m


class Ext:
    def limit(self, a0: str) -> int:
        return len(a0) * 10


class PlainExt(p.Externs):
    def limit(self, a0: str) -> int:
        return len(a0) * 10


def show(x: object) -> object:
    """A value with its locations, the same for both modules."""
    if isinstance(x, (m.Loc, p.Loc)):
        return tuple((q.offset, q.line, q.col) for q in (x.start, x.end))
    if isinstance(x, enum.Enum):
        return x.name
    if isinstance(x, (m.Map, p.Map_str_int)):
        return sorted((show(k), show(v)) for k, v in x.items())
    if dataclasses.is_dataclass(x):
        return type(x).__name__, [(f.name, show(getattr(x, f.name))) for f in dataclasses.fields(x)]
    if isinstance(x, (list, tuple, m.FrozenList)):
        return [show(y) for y in x]
    return x


def shown(reports: list) -> object:
    return [(show(r.level), show(r.diagnostic), r.message, show(r.loc)) for r in reports]


def features(module, std: str, more: bool):
    return module.Features(std=module.Std[std], more=more)


def usual(start: str, text: str, std: str, more: bool) -> object:
    reports: list = []
    rest = {"reports": reports} if start == "unit" else {}
    try:
        v = getattr(m, "parse_" + start)(text, Ext(), features=features(m, std, more), max_errors=1, **rest)
    except m.ParseError as e:
        if not e.errors:
            return show(e.value), shown(reports)
        return show(e.errors[0].loc), e.errors[0].message, list(e.errors[0].expected)
    return show(v), shown(reports)


def plain(start: str, text: str, std: str, more: bool) -> object:
    reports: list = []
    rest = {"reports": reports} if start == "unit" else {}
    try:
        v = getattr(p, "parse_" + start)(text, PlainExt(), features(p, std, more), **rest)
    except p.ParseError as e:
        return show(e.error.loc), e.error.message, e.error.expected
    return show(v), shown(reports)


configs = [(std, more) for std in ("OLD", "MID", "NEW") for more in (False, True)]
texts = """type A; A; B; T; type A;|13;|31;200;14;13;40;|type A; A|< >|< 1 2 3 >|<1 a,b 2 3,4>|[1]|[1,2,a]|[1,2;3 4,5]
(1;)|(1,a,2,3;)|{<}|{1 2<}|{1 2<3,4<5,6;7 8<}|??|?1 2;3;4?|?1 2?;|<100>|[1,2,100]|(100,101;)|<a 101,102>|A B;|type ;||$|#
type A; A < A >|1 2;|; type|{ 1 < 2 <""".replace("\n", "|").split("|")
rand = random.Random(1)
words = "type A B T 1 2 200 ; ; ; < > [ ] ( ) { } , , ?".split()
texts += [" ".join(rand.choices(words, k=rand.randint(1, 9))) for _ in range(400)]
# (More of those without errors)
for _ in range(300):
    items = rand.choices(("1", "2", "A", "b"), k=rand.randint(1, 6))
    texts.append(rand.choice(("<{}>", "[{}]", "({};)", "{{{}<}}", "{{<{}<}}", "?{}?")).format("".join(x + rand.choice((" ", ",", ",", ";")) for x in items)[:-1]))
seen, good = set(), 0
for text in texts:
    # Without the start and the end of an item: a list alone
    text = text if text.endswith((";", ">", "]", ")", "}", "?")) or rand.random() < 0.5 else text + ";"
    for std, more in configs:
        for start in ("unit", "whole"):
            # (The usual module says which other configuration accepts the text)
            want, got = usual(start, text, std, more), plain(start, text, std, more)
            if isinstance(want[1], str) and "requires " in want[1]:
                assert isinstance(got[1], str), (text, want, got)
                continue
            assert want == got, (start, text, std, more, want, got)
            seen.add(str(want))
            good += len(want) == 2
assert len(seen) > 400 and good > 400, (len(seen), good)

# The parameters, in this order; those that a start rule has no use for are left out
assert list(inspect.signature(p.parse_unit).parameters) == ["text", "externs", "features", "states", "levels", "reports", "max_depth"]
assert list(inspect.signature(p.parse_whole_tokens).parameters) == ["tokens", "externs", "features", "states", "max_depth"]
assert list(inspect.signature(p.tokenize).parameters) == ["text", "externs", "features"]
x = PlainExt()
at = p.NO_LOC  # (no part of a comparison)

# The defaults, which nobody can change for the others
assert p.Features() == p.Features(p.Std.NEW, False)
p.Features().std = p.Std.OLD
assert show(p.parse_unit("(1;)", x)) == show(m.parse_unit("(1;)", Ext()))

# The states: those given stay as they are, and the parser goes on from them
states = p.initial_states(x)
assert show(states.table.names) == [("T", 10)] and states.table.count == 1
states.table = p.Known(states.table.names.set("X", 5), 7)
for _ in range(2):
    unit = p.parse_unit("type Y; X; Y; Z;", x, None, states)
    assert (unit.items, unit.count) == ([p.Type("Y", at), p.Use("X", at), p.Use("Y", at), p.Word("Z", 8, at)], 8), unit
    assert show(states.table) == ("Known", [("names", [("T", 10), ("X", 5)]), ("count", 7)])


class Bad(p.Externs):
    def limit(self, a0: str) -> int:
        raise p.ActionError("no limit")


# An error in an initial state
try:
    p.parse_unit("1;", Bad())
    raise AssertionError("no error")
except p.ParseError as e:
    assert e.error.message == "no limit"

# Reports. Without the list, those that are errors are ParseErrors, and the others nothing
bad = "31; 200; type A; type A;"
reports: list[p.Report] = []
unit = p.parse_unit(bad, x, reports=reports)
assert len(unit.items) == 4
assert [(r.level, r.diagnostic, r.message) for r in reports] == [
    (p.Level.ERROR, p.Big(31, 30, at), "too big"),
    (p.Level.ERROR, p.Big(200, 30, at), "too big"),
    (p.Level.WARNING, p.Twice("A", at), "A again"),
]
try:
    p.parse_unit(bad, x)
    raise AssertionError("no error")
except p.ParseError as e:
    assert e.error.message == "too big" and e.error.loc == reports[0].loc
assert p.parse_unit("type A; type A;", x) == p.parse_unit("type A; type A;", x, reports=[])

# Their levels
levels = p.Levels(big=p.Level.WARNING)
assert levels.set("W1", p.Level.ERROR) and levels.set("no-items", p.Level.NONE) and not levels.set("W2", p.Level.NONE)
assert (levels.big, levels.twice, levels.no_items) == (p.Level.WARNING, p.Level.ERROR, p.Level.NONE)
reports = []
p.parse_unit(bad, x, levels=levels, reports=reports)
assert [r.level for r in reports] == [p.Level.WARNING, p.Level.WARNING, p.Level.ERROR]
reports = []
p.parse_unit("", x, levels=levels, reports=reports)
assert reports == []
assert [(d.code, d.name) for d in p.DIAGNOSTICS] == [("W1", "twice"), (None, "big"), (None, "no-items")]
assert p.diagnostic_info(p.Big(1, 2, at)).name == "big"

# The tokens depend on the features, and can come from elsewhere
assert [t.kind for t in p.tokenize("?", x)][0] == 1
tokens = p.tokenize("type A; A; ?1?", x, p.Features(more=True))
assert len(p.parse_unit_tokens(tokens, x, p.Features(more=True)).items) == 3

# Each version of a map keeps what it had, whichever is used first
rand = random.Random(2)
maps: list[tuple[p.Map_str_int, dict[str, int]]] = [(p.Map_str_int(), {})]
for i in range(2000):
    old, d = rand.choice(maps[-20:]) if rand.random() < 0.9 else rand.choice(maps)
    k = rand.choice("abcdef")
    if rand.random() < 0.6:
        maps.append((old.set(k, i), {**d, k: i}))
    else:
        maps.append((old.remove(k), {a: b for a, b in d.items() if a != k}))
    some, d = rand.choice(maps)
    assert dict(some.items()) == d and len(some) == len(d) and all(some.get(a) == d.get(a) for a in "abcdef")
for some, d in maps:
    assert dict(some.items()) == d

# A rule that adds to its own list takes time in proportion to the length
for one, many in (("<{}>", "1 "), ("[1{}]", ",1"), ("({}1;)", "1,")):
    times = []
    for n in (2000, 16000):
        t = time.process_time()
        [lists] = p.parse_unit(one.format(many * n), x).items
        times.append(time.process_time() - t)
        assert len(lists._0[0]) >= n
    # (8 with no copies; 30 and more with them)
    assert times[1] < 20 * times[0], (one, times)
