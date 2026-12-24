"""Options of options are ``Some(x)`` or None, other options x or None (tests/python.rs)."""

import copy
import dataclasses
import pickle

import options as m
from options import Got, Leaf, Lookup, Map, Node, Num, Pairs, Rec, Record, Some, Twice


class Externs:
    def flip(self, x: Some[int | None] | None) -> Some[int | None] | None:
        if x is None:
            return Some(None)
        return None if x.value is None else Some(x.value + 1)

    def nodes(self, t: Map[str, Node | None]) -> Some[Node | None] | None:
        n = t.get("a")
        return None if n == Leaf(0) else Some(n)


def run(text: str) -> m.Out:
    return m.parse_main(text, Externs())


CASES: list[tuple[str, m.Out, str]] = [
    ("?", Num(Some(None)), "(Num (Some None))"),
    ("? none", Num(None), "(Num None)"),
    ("? 4", Num(Some(5)), "(Num (Some (Some 5)))"),
    ("& 0", Num(None), "(Num None)"),
    ("& 1", Num(Some(None)), "(Num (Some None))"),
    ("& 2", Num(Some(2)), "(Num (Some (Some 2)))"),
    ("# 1", Lookup(None, -1), "(Lookup None -1)"),
    ("# a b 1", Lookup(Some(None), -2), "(Lookup (Some None) -2)"),
    ("# a=3 b=4 1", Lookup(Some(3), 5), "(Lookup (Some (Some 3)) 5)"),
    ("=", Record(Rec(None, Map())), "(Record {Rec :deep None :table (Map)})"),
    ("= none", Record(Rec(Some(None), Map())), "(Record {Rec :deep (Some None) :table (Map)})"),
    ("= & none", Record(Rec(Some(Some(None)), Map())), "(Record {Rec :deep (Some (Some None)) :table (Map)})"),
    ("= & 7", Record(Rec(Some(Some(7)), Map())), "(Record {Rec :deep (Some (Some (Some 7))) :table (Map)})"),
    ("!", Got(Some(None), "-"), '(Got (Some None) "-")'),
    ("! none", Got(Some(None), "none"), '(Got (Some None) "none")'),
    ("! 0", Got(None, "0"), '(Got None "0")'),
    ("! 9", Got(Some(Leaf(9)), "9"), '(Got (Some (Some (Leaf 9))) "9")'),
    ("! (1, 2)", Got(Some(Twice(Some(1), Some(Leaf(2)))), "1 2"), '(Got (Some (Some (Twice (Some (Some 1)) (Some (Some (Leaf 2)))))) "1 2")'),
    ("! (none, )", Got(Some(Twice(Some(None), None)), "some none"), '(Got (Some (Some (Twice (Some None) None))) "some none")'),
    ("! (, none)", Got(Some(Twice(None, Some(None))), "(none)"), '(Got (Some (Some (Twice None (Some None)))) "(none)")'),
    (
        "@",
        Pairs(m.FrozenList([(None, None), (Some(None), Some(None)), (Some(True), Some(()))])),
        "(Pairs [#(None None) #((Some None) (Some None)) #((Some (Some true)) (Some (Some ())))])",
    ),
]

for text, want, shown in CASES:
    got = run(text)
    assert got == want and hash(got) == hash(want), (text, got)
    assert m.to_sexp(got) == shown, (text, m.to_sexp(got))
    assert pickle.loads(pickle.dumps(got)) == got and copy.deepcopy(got) == got
values = [want for _, want, _ in CASES]
assert Num(Some(None)) != Num(None)

# The class: public, frozen, small, for `match`
assert "Some" in m.__all__ and "Some_" in dir(m)
some: Some[int | None] = Some(3)
assert repr(some) == "Some(value=3)" and some == Some(3) and hash(some) == hash(Some(3)) and some != Some(None)
assert not hasattr(some, "__dict__") and m.to_sexp(some) == "(Some 3)" and m.to_sexp(Some(None)) == "(Some None)"
try:
    some.value = 4  # type: ignore[misc]
    raise AssertionError("a Some can be changed")
except dataclasses.FrozenInstanceError:
    pass
match some:
    case Some(None):
        raise AssertionError
    case Some(x):
        assert x == 3

# Maps whose values are options
t: Map[str, int | None] = Map().set("a", None)
assert t.get("a") is None and "a" in t and "b" not in t
assert m.to_sexp(t) == '(Map ("a" None))', m.to_sexp(t)
