"""Externs that return values of other types than they should, with and without the compiled extension: any
exception is fine, and so is any result, but nothing may crash the process (tests/python.rs)."""

from typing import Any

import externs_test as m

leaf = m.Leaf(1)
pair = m.Pair(leaf, leaf)
RIGHT: dict[str, Any] = {
    "tree": m.Pair(pair, leaf),
    "rec": m.Rec(3, pair),
    "list": m.FrozenList([1, 2, 3, 4]),
    "pair": (5, pair),
    "opt": m.Rec(6, leaf),
    "many": m.FrozenList([leaf, pair]),
}


class Sub(tuple[Any, ...]):
    def __len__(self) -> int:
        return 9


VALUES: list[Any] = [None, 0, 2**70, "", "abc", b"x", object(), int, [], [1], (), (1,), (1, 2), Sub(), Sub([1]), {}, *RIGHT.values()]
for w in [None, 7, "x", (), m.FrozenList(), m.Rec(1, leaf)]:
    VALUES += [m.Leaf(w), m.Pair(w, w), m.Pair(leaf, w), m.Pair(m.Pair(w, w), leaf), m.Rec(w, w), m.FrozenList([w]), (w, w)]
    VALUES += [m.FrozenList([leaf, w]), m.FrozenList([1, w, w, w]), m.FrozenList([w]).prepend(1).prepend(leaf)]
for c in (m.Leaf, m.Pair, m.Rec, m.FrozenList, m.Loc):
    try:
        VALUES.append(c.__new__(c))
    except TypeError:
        pass


class Externs:
    value: Any = None

    def _get(self, _: object) -> Any:
        return self.value

    tree = rec = list = pair = opt = many = tokens = _get


e = Externs()


def run(text: str, value: Any) -> Any:
    e.value = value
    return m.parse_top(text, e)


results = {k: run(f"{k} 1", v) for k, v in RIGHT.items()}
assert results == {"tree": 4, "rec": 5, "list": 4 + 10 + 3 + 5 + 8, "pair": 7, "opt": 6, "many": 2}, results
assert run("with 1", RIGHT["rec"]) == 3
xs = RIGHT["list"]
assert (run("more #", xs), run("cons #", xs), run("app # #", xs)) == (5, 6, 8)

wrong = 0
for text in [*(f"{k} 1" for k in RIGHT), "with 1", "more #", "cons #", "app # #"]:
    for v in VALUES:
        try:
            repr(run(text, v))
        except (SystemError, MemoryError):
            raise
        except Exception:
            wrong += 1
assert wrong > 200, wrong
