"""The API of the compiled classes (`--cython`) against the dataclasses they stand for, member by member: the module is
loaded twice, as plain Python and with its extension, and both must answer everything below alike.

Usage: PYTHONPATH=<directory of the module> test_typed.py MODULE"""

import contextlib
import copy
import dataclasses
import enum
import gc
import importlib
import inspect
import os
import pickle
import sys
import typing
import weakref

NAME = sys.argv[1]


def load(pure: bool) -> typing.Any:
    os.environ.pop("POLYPACT_NO_SPEEDUPS", None)
    if pure:
        os.environ["POLYPACT_NO_SPEEDUPS"] = "1"
    sys.modules.pop(NAME, None)
    return importlib.import_module(NAME)


PURE, TYPED = load(True), load(False)
assert PURE._SPEEDUPS is None and TYPED._SPEEDUPS is not None


@contextlib.contextmanager
def active(m):
    """Make m the module that pickle finds."""
    sys.modules[NAME] = m
    try:
        yield
    finally:
        sys.modules[NAME] = TYPED


def answer(f, *args):
    """What f returns or raises, as text."""
    try:
        r = f(*args)
    except RecursionError:
        raise
    except Exception as e:
        return f"{type(e).__name__}: {e}"
    return repr(r)


# (Error messages of the interpreter call a compiled class `calc.Num`, as they do every class written in C)
def plain(text):
    return text.replace(f"'{NAME}.", "'").replace(f'"{NAME}.', '"') if "Error: " in text else text


FAILED = []


def same(what, f, *names):
    """f(module, class or value of the module, ...) gives the same answer for both modules."""
    out = []
    for m in (PURE, TYPED):
        with active(m):
            out.append(plain(answer(f, m, *(getattr(m, n) for n in names))))
    # Before Python 3.13, a frozen dataclass with slots raises this for a name that is not a field: a bug of
    # the interpreter's, which the compiled classes do not have
    if sys.version_info < (3, 13) and out[0].startswith("TypeError: super(type, obj)"):
        return
    if out[0] != out[1]:
        FAILED.append(f"{what} {' '.join(names)}:\n    pure:  {out[0]}\n    typed: {out[1]}")


def classes(m):
    # (`States` is a tuple, and there is no compiled class for it)
    return [
        n
        for n in m.__all__
        if isinstance(getattr(m, n), type) and hasattr(getattr(m, n), "__match_args__") and not issubclass(getattr(m, n), tuple) and n not in RUNTIME
    ]


# Dataclasses of the runtime stay as they are
RUNTIME = {"SyntaxErrorInfo", "Env", "InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted", "Rejected"}
RUNTIME |= {"DiagnosticInfo", "Report", "Pos", "Loc", "Token", "StackElement", "LrItem", "Levels", "Features", "Some", "SkippedText", "SkippedList"}
NODES = classes(PURE)
assert NODES == classes(TYPED)


def shown(cls):
    """The fields a value is made of (without an automatic location)."""
    return [f.name for f in dataclasses.fields(cls) if not f.kw_only]


def make(m, cls, k=1, **kw):
    return cls(*(k + i for i in range(len(shown(cls)))), **kw)


def auto(cls):
    return [f.name for f in dataclasses.fields(cls) if f.kw_only]


def loc(m, n=3):
    return m.Loc(m.Pos(n, 1, n + 1), m.Pos(n + 1, 1, n + 2))


def members(m, cls):
    return sorted(n for n in dir(cls) if not n.startswith("__") and n != "_tuple")


# (name, function of a module and one of its classes)
CHECKS = [
    ("names", lambda m, c: (c.__name__, c.__qualname__, c.__module__, repr(c), c.__doc__)),
    ("members", members),
    ("match_args", lambda m, c: c.__match_args__),
    ("slots", lambda m, c: c.__slots__),
    ("mro", lambda m, c: [b.__name__ for b in c.__mro__ if b.__name__ != "Node"]),
    ("signature", lambda m, c: inspect.signature(c)),
    ("is_dataclass", lambda m, c: (dataclasses.is_dataclass(c), dataclasses.is_dataclass(make(m, c)))),
    ("params", lambda m, c: c.__dataclass_params__),
    ("fields", lambda m, c: [(f.name, f.type, f.default is m.NO_LOC, f.init, f.repr, f.hash, f.compare, f.kw_only) for f in dataclasses.fields(c)]),
    ("hints", lambda m, c: sorted(typing.get_type_hints(c, vars(m)))),
    ("annotations", lambda m, c: inspect.get_annotations(c)),
    ("make", lambda m, c: make(m, c)),
    ("make with loc", lambda m, c: (make(m, c, **{a: loc(m) for a in auto(c)}), [getattr(make(m, c, **{a: loc(m)}), a) for a in auto(c)])),
    ("make by name", lambda m, c: c(**{n: n for n in shown(c)})),
    ("make by name, any order", lambda m, c: c(**{n: n for n in reversed([f.name for f in dataclasses.fields(c)])})),
    ("make, last by name", lambda m, c: c(*shown(c)[:-1], **{n: 1 for n in shown(c)[-1:]})),
    ("no arguments", lambda m, c: c()),
    ("one argument", lambda m, c: c(1)),
    ("missing", lambda m, c: c(*shown(c)[:-1])),
    ("too many", lambda m, c: c(*shown(c), 1)),
    ("too many, with loc", lambda m, c: c(*shown(c), 1, loc=loc(m))),
    ("twice", lambda m, c: c(*shown(c), **{shown(c)[0]: 1})),
    ("unknown name", lambda m, c: make(m, c, nope=1)),
    ("attributes", lambda m, c: [getattr(make(m, c), n) for n in [f.name for f in dataclasses.fields(c)]]),
    ("no such attribute", lambda m, c: make(m, c).nope),
    ("set", lambda m, c: setattr(make(m, c), dataclasses.fields(c)[0].name, 1)),
    ("set loc", lambda m, c: setattr(make(m, c), "loc", 1)),
    ("set new", lambda m, c: setattr(make(m, c), "nope", 1)),
    ("delete", lambda m, c: delattr(make(m, c), dataclasses.fields(c)[0].name)),
    ("delete new", lambda m, c: delattr(make(m, c), "nope")),
    ("set is AttributeError", lambda m, c: issubclass(dataclasses.FrozenInstanceError, AttributeError)),
    ("eq", lambda m, c: (make(m, c) == make(m, c), make(m, c) != make(m, c), make(m, c) == make(m, c, 2), make(m, c) != make(m, c, 2))),
    ("eq ignores loc", lambda m, c: make(m, c) == make(m, c, **{a: loc(m) for a in auto(c)})),
    ("eq other", lambda m, c: (make(m, c) == 1, make(m, c) != None, make(m, c) == tuple(shown(c)), make(m, c).__eq__(1))),
    ("eq nan", lambda m, c: (lambda n: (c(*[n] * len(shown(c))) == c(*[n] * len(shown(c))), (lambda x: x == x)(c(*[n] * len(shown(c))))))(float("nan"))),
    ("eq of a field that raises", lambda m, c: c(*[Bad()] * len(shown(c))) == c(*[Bad()] * len(shown(c)))),
    ("eq of subclass", lambda m, c: (make(m, c) == make(m, sub(c)), make(m, sub(c)) == make(m, sub(c)))),
    ("order", lambda m, c: make(m, c) < make(m, c)),
    ("hash", lambda m, c: (hash(make(m, c)), hash(make(m, c)) == hash(make(m, c, **{a: loc(m) for a in auto(c)})))),
    ("unhashable", lambda m, c: hash(c(*[[]] * len(shown(c))))),
    ("in a set", lambda m, c: len({make(m, c), make(m, c), make(m, c, 5)})),
    ("repr nested", lambda m, c: (str(make(m, c)), f"{make(m, c)}", make(m, c, 1.5), c(*["a'b\n"] * len(shown(c))))),
    ("bool, vars", lambda m, c: (bool(make(m, c)), vars(make(m, c)))),
    ("copy", lambda m, c: (copy.copy(at(m, c)), locs(copy.copy(at(m, c))), copy.copy(at(m, c)) == at(m, c))),
    ("deepcopy", lambda m, c: (copy.deepcopy(at(m, c)), locs(copy.deepcopy(at(m, c))))),
    ("deepcopy of a mutable field", lambda m, c: (lambda l: [getattr(copy.deepcopy(c(*[l] * len(shown(c)))), n) is l for n in shown(c)])([1])),
    ("reduce", lambda m, c: [make(m, c).__reduce_ex__(p) for p in (2, 3, 4, 5)]),
    ("getstate", lambda m, c: at(m, c).__getstate__()),
    *[(f"pickle {p}", lambda m, c, p=p: (pickle.loads(pickle.dumps(at(m, c), p)), locs(pickle.loads(pickle.dumps(at(m, c), p))))) for p in range(6)],
    ("replace", lambda m, c: dataclasses.replace(at(m, c), **{n: 9 for n in shown(c)[:1]})),
    ("replace loc", lambda m, c: locs(dataclasses.replace(at(m, c), **{a: loc(m, 7) for a in auto(c)}))),
    ("replace unknown", lambda m, c: dataclasses.replace(at(m, c), nope=1)),
    ("copy.replace", lambda m, c: copy.replace(at(m, c), **{n: 9 for n in shown(c)[:1]}) if sys.version_info >= (3, 13) else None),
    ("asdict", lambda m, c: dataclasses.asdict(at(m, c))),
    ("astuple", lambda m, c: dataclasses.astuple(at(m, c))),
    ("weakref", lambda m, c: weakref.ref(make(m, c))),
    ("match", lambda m, c: matched(c, at(m, c))),
    ("subclass", lambda m, c: (make(m, sub(c)), hash(make(m, sub(c))) == hash(make(m, c)), isinstance(make(m, sub(c)), c))),
    ("subclass attributes", lambda m, c: subclass_attributes(m, c)),
    ("tracked", lambda m, c: gc.is_tracked(make(m, c))),
]


class Bad:
    def __eq__(self, other):
        raise ValueError("no ==")

    def __repr__(self):
        return "Bad"


def at(m, c):
    return make(m, c, **{a: loc(m) for a in auto(c)})


def locs(v):
    return [getattr(v, a) for a in auto(type(v))]


def sub(c):
    return type("Sub", (c,), {"extra": 5})


def subclass_attributes(m, c):
    x = make(m, sub(c))
    x.new = 1
    out = [x.new, x.extra, answer(setattr, x, dataclasses.fields(c)[0].name, 1), answer(delattr, x, dataclasses.fields(c)[0].name)]
    del x.new
    return out + [hasattr(x, "new"), sorted(vars(x))]


def matched(c, v):
    args = c.__match_args__
    match v:
        case c() if not args:
            return "no fields"
        case c(x) if len(args) == 1:
            return x
        case c(x, y) if len(args) == 2:
            return x, y
        case c():
            return "more"
    return "none"


def sequence(l):
    match l:
        case []:
            return "empty"
        case [x]:
            return x
        case [x, y]:
            return x, y
        case [x, *rest]:
            return x, rest
    return None


for name in NODES:
    for what, f in CHECKS:
        same(what, f, name)

# The base classes of variant types, and what belongs to them
BASES = sorted({b.__name__ for n in NODES for b in getattr(PURE, n).__mro__[1:-1]})
for name in BASES:
    same("names", lambda m, c: (c.__name__, c.__qualname__, c.__module__, repr(c), c.__doc__, c.__slots__), name)
    same("annotations", lambda m, c: inspect.get_annotations(c), name)
    same("members", members, name)
    same("make", lambda m, c: (type(c()).__name__, c() == c(), hash(c()) is not None), name)
    same("arguments", lambda m, c: c(1), name)
    same("subclass", lambda m, c: [isinstance(sub(c)(), c), vars(sub(c)()), setattr(sub(c)(), "x", 1)], name)
    same("isinstance", lambda m, c: [n for n in NODES if issubclass(getattr(m, n), c) and isinstance(make(m, getattr(m, n)), c)], name)
    same("is_dataclass", lambda m, c: dataclasses.is_dataclass(c), name)

# FrozenList
F = lambda m, *xs: m.FrozenList(xs)
for what, f in [
    ("names", lambda m: (m.FrozenList.__name__, m.FrozenList.__qualname__, m.FrozenList.__module__, repr(m.FrozenList), m.FrozenList.__doc__)),
    ("members", lambda m: sorted(n for n in dir(m.FrozenList) if not n.startswith("_"))),
    ("make", lambda m: (m.FrozenList(), m.FrozenList([1]), m.FrozenList(items=(1, 2)), m.FrozenList(iter("ab")), m.FrozenList(F(m, 1)))),
    ("make errors", lambda m: [answer(m.FrozenList, 1), answer(lambda: m.FrozenList([1], [2]))[:10], answer(lambda: m.FrozenList(nope=1))[:10]]),
    ("index", lambda m: (F(m, 1, 2, 3)[0], F(m, 1, 2, 3)[-1], F(m, 1, 2, 3)[1:][0], F(m, 1, 2, 3)[1:][-2], F(m, 1, 2, 3)[True])),
    ("index errors", lambda m: [answer(F(m, 1, 2).__getitem__, i) for i in (2, -3, "a", None, 1.5)]),
    ("tail errors", lambda m: [answer(F(m, 0, 1, 2)[1:].__getitem__, i) for i in (2, -3)]),
    ("slices", lambda m: [F(m, *range(6))[s] for s in (slice(None), slice(2, None), slice(9, None), slice(-2, None), slice(1, 4), slice(None, None, 2), slice(4, 1, -1))]),
    ("slices of a tail", lambda m: [F(m, *range(6))[2:][s] for s in (slice(None), slice(2, None), slice(9, None), slice(-2, None), slice(1, 3), slice(None, None, -1))]),
    ("len, iter", lambda m: (len(F(m, 1, 2)), list(F(m, 1, 2, 3)[1:]), list(reversed(F(m, 1, 2, 3)[1:])), 2 in F(m, 2), 1 in F(m, 1, 2)[1:], bool(F(m)))),
    ("index, count", lambda m: (F(m, 1, 2, 1).index(1), F(m, 1, 2, 1).index(1, 1), F(m, 1, 2, 1).count(1), answer(F(m, 1).index, 5))),
    ("eq", lambda m: (F(m, 1) == F(m, 1), F(m, 1) != F(m, 1), F(m, 1) == [1], F(m, 1) == (1,), F(m, 0, 1)[1:] == F(m, 1), F(m) == F(m), F(m, 1).__eq__([1]))),
    ("hash", lambda m: (hash(F(m, 1, 2)) == hash(F(m, 0, 1, 2)[1:]), hash(F(m, 1)) == hash((1,)), hash(F(m, 1)) == hash((m.FrozenList, (1,))), answer(hash, F(m, [])))),
    ("order", lambda m: answer(lambda: F(m, 1) < F(m, 2))),
    ("add", lambda m: (F(m, 1) + F(m, 2, 3)[1:], answer(lambda: F(m, 1) + [2]), answer(lambda: [2] + F(m, 1)), answer(lambda: (2,) + F(m, 1)))),
    ("prepend", lambda m: (F(m, 1, 2)[1:].prepend(0), F(m).prepend(F(m)))),
    ("set", lambda m: [answer(setattr, F(m), n, 1) for n in ("x", "_items", "index")] + [answer(delattr, F(m), "x")]),
    ("copy", lambda m: (lambda l: (copy.copy(l) is l, copy.deepcopy(l) is l, copy.deepcopy([l])[0] is l))(F(m, [1]))),
    *[(f"pickle {p}", lambda m, p=p: (pickle.dumps(F(m, 1, "a", F(m))[1:], p), pickle.loads(pickle.dumps(F(m, 1, F(m, 2)), p)))) for p in range(6)],
    ("generic", lambda m: (m.FrozenList[int], m.FrozenList[int]([1]), isinstance(F(m), typing.Sequence), issubclass(m.FrozenList, typing.Hashable))),
    ("match", lambda m: [sequence(F(m, *range(n))) for n in range(4)]),
    ("weakref", lambda m: weakref.ref(F(m))),
    ("vars", lambda m: vars(F(m))),
    ("subclass", lambda m: (sub(m.FrozenList)([1]), sub(m.FrozenList)([1]) == F(m, 1))),
]:
    same("FrozenList " + what, f)


# What one kind pickled the other loads (except that protocols 0 and 1 call object.__new__, which refuses
# compiled classes)
for name in NODES:
    for a, b in ((PURE, TYPED), (TYPED, PURE)):
        v = a.FrozenList([at(a, getattr(a, name)), at(a, getattr(a, name))])
        for p in range(2 if a is PURE else 0, 6):
            with active(a):
                data = pickle.dumps(v, p)
            with active(b):
                w = pickle.loads(data)
            assert type(w[0]) is getattr(b, name) and type(w) is b.FrozenList
            assert repr(v) == repr(w) and locs(v[0]) == locs(w[0]) and w == b.FrozenList([at(b, getattr(b, name))] * 2)

# The rest of the module is the same: names, enums, functions
assert PURE.__all__ == TYPED.__all__
for name in PURE.__all__:
    x, y = getattr(PURE, name), getattr(TYPED, name)
    assert type(x).__name__ == type(y).__name__ or name in NODES + BASES + ["FrozenList"], name
    if isinstance(x, type) and issubclass(x, enum.Enum):
        assert list(map(repr, x)) == list(map(repr, y))
    elif inspect.isfunction(x):
        assert inspect.signature(x).parameters.keys() == inspect.signature(y).parameters.keys(), name

if FAILED:
    print("\n".join(FAILED[:40]))
    sys.exit(f"{len(FAILED)} differences")
print(f"{NAME}: {len(NODES)} classes alike")
