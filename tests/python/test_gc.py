"""The compiled parsing loop spares the garbage collector the values it builds that cannot be part of a
reference cycle. Cycles through objects that externs return must still be found, and parsing must give
the same values whether the collector runs or not."""

import gc
import weakref

import gc_test as m

COMPILED = m._SPEEDUPS is not None


class Name(str):
    """A string with attributes, which can refer back to what the parser built around it."""

    back: object = None


class Ext:
    def __init__(self) -> None:
        self.made: list[Name] = []
        self.boxes: list[m.Box] = []

    def name(self, s: str) -> str:
        n = Name(s)
        self.made.append(n)
        return n

    def box(self, s: str) -> m.Box:
        n = Name(s)
        self.made.append(n)
        b = m.Box(n)
        self.boxes.append(b)
        return b


def below(o: object) -> list[object]:
    """What a value consists of: nodes, lists, tuples and locations."""
    seen: dict[int, object] = {}
    todo = [o]
    while todo:
        x = todo.pop()
        # (A Kind is an enum member. In Python 3.10 its referents include its __dict__, which is tracked)
        if id(x) in seen or isinstance(x, (type, Name, m.Kind)):
            continue
        seen[id(x)] = x
        if isinstance(x, (tuple, m.FrozenList)) or type(x).__module__ == type(o).__module__ or hasattr(x, "__match_args__"):
            todo.extend(gc.get_referents(x))
    return list(seen.values())


def tracked(o: object) -> set[str]:
    return {type(x).__name__ for x in below(o) if gc.is_tracked(x) and not isinstance(x, m.Kind)}


# Values that hold nothing from an extern are untracked, however deep the action built them. (An Item can
# hold a Box, which an extern makes, so the T around each tree is tracked; so is the constant START_POS.)
v = m.parse_items("a; (b, (c, d)); [a, (b, c), [d]];", Ext())
if COMPILED:
    assert [tracked(x._0) - {"Pos", "Loc"} for x in v] == [set()] * 3, [tracked(x) for x in v]
    assert all(gc.is_tracked(x) for x in v)
else:
    assert {"Pair", "Many"} <= tracked(v)

# What an extern returned stays tracked, and so does all that refers to it
v = m.parse_items("X; (a, X); #b; [#c #d];", Ext())
assert {"T", "Named", "Pair"} <= tracked(v[1]) | tracked(v[0]), tracked(v)
assert tracked(v[2]) >= {"B", "Box"} and tracked(v[3]) >= {"Bs", "Box", "FrozenList", "tuple"}, tracked(v)
assert gc.is_tracked(v)

# A cycle through an object an extern returned is collected: through a string with attributes ...
gc.collect()
gc.disable()
for text in ["X;", "(a, (X, b));", "[a, X, b];", "a; b; [[X]];", "#x;", "[#x #y];"]:
    x = Ext()
    v = m.parse_items(text, x)
    for n in x.made:
        n.back = v
    refs = [weakref.ref(n) for n in x.made]
    assert refs
    del x, v, n
    assert all(r() is not None for r in refs), "the cycle was freed without the collector: " + text
    gc.collect()
    assert all(r() is None for r in refs), "the cycle was not collected: " + text
gc.enable()

# ... and one that is still referred to from outside is not, though untracked values lie on it
x = Ext()
v = m.parse_items("((a, b), X); (c, d);", x)
x.made[0].back = v
want = m.to_sexp(v)
del x
gc.collect()
keep = v[0].args if hasattr(v[0], "args") else v[0]
del v
gc.collect()
assert m.to_sexp(keep._0.r._0.back) == want

# ... and one through a list made by prepend, whether its cells are as they were made or turned into tuples
for use in (len, hash, lambda l: hash(l[1:]), lambda l: l[-1]):
    n = Name("n")
    cells = m.FrozenList(["q"]).prepend("p").prepend(n).prepend("o")
    n.back = (cells, cells[1:], cells[2:])
    use(cells)
    ref = weakref.ref(n)
    del n, cells
    gc.collect()
    assert ref() is None

# Same values with the collector off, on, and running all the time
text = "".join(f"a; (b, [c, (X, d)]); #e; [#f #g]; [{'x, ' * (i % 7)}y];" for i in range(300))
out = []
for mode in ("off", "on", "always"):
    old = gc.get_threshold()
    if mode == "off":
        gc.disable()
    elif mode == "always":
        gc.set_threshold(1, 1, 1)
    v = m.parse_items(text, Ext())
    try:
        m.parse_items(text + ") a; b", Ext())
        raise AssertionError
    except m.ParseError as e:
        r = e
    out.append((m.to_sexp(v), repr(v), m.to_sexp(r.value) if r.has_value else None, repr(r.errors)))
    gc.set_threshold(*old)
    gc.enable()
assert out[0] == out[1] == out[2]
print("ok")
