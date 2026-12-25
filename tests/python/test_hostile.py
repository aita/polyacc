"""Wrong and hostile arguments to the API of a generated parser, with and without its compiled extension:
any Python exception is fine, and so is any result, but nothing may crash the process (tests/python.rs).

What the calling program passes is trusted as far as the result goes. This is about the extension: in
Python a mistake with the tokens or a checkpoint must not turn into a memory error."""

import copy
import dataclasses
import gc
import pickle
import random
import subprocess
import sys
from typing import Any, Callable, Iterator

import calc as m

TEXT = 'def f(x, y) = x * 2; f(1 + 2, abc)'
HUGE = 2**70


def toks(text: str = TEXT) -> list[Any]:
    return list(m.tokenize(text))


def but(t: Any, **changes: Any) -> Any:
    fields = {k: getattr(t, k) for k in ("kind", "value", "loc", "text")}
    return type(t)(**{**fields, **changes})


def each(f: Callable[[], object]) -> None:
    """Any exception that is not about the interpreter itself is fine"""
    try:
        r = f()
        repr(r)[:100]
    except (SystemError, MemoryError):
        raise
    except Exception:
        pass


def parse_tokens(ts: Any) -> None:
    for n in (1, 100):
        each(lambda: m.parse_program_tokens(ts() if callable(ts) else ts, max_errors=n))


WRONG: list[Any] = [None, -1, HUGE, -HUGE, 3.5, float("nan"), "x", b"x", "\ud800", [], [1], {}, object(), int, NotImplemented]


def token_lists() -> None:
    ts = toks()
    for x in ([], ts[:-1], ts[-1:], ts * 2, [1, 2, 3], [None], WRONG, "abc", b"abc", None, 5, iter(ts), {1: 2}, tuple(ts)):
        parse_tokens(x)
    for i in range(len(ts)):
        for field in ("kind", "value", "loc", "text"):
            for w in WRONG:
                parse_tokens([*ts[:i], but(ts[i], **{field: w}), *ts[i + 1 :]])
        for kind in range(-3, 40):
            parse_tokens([*ts[:i], but(ts[i], kind=kind), *ts[i + 1 :]])


def iterators() -> None:
    ts = toks("f(1, 2) + " * 50 + "1")

    def shrinking() -> Iterator[Any]:
        left = list(ts)
        for i, t in enumerate(left):
            if i == 50:
                left.clear()
                gc.collect()
            yield t

    def failing() -> Iterator[Any]:
        yield from ts[:20]
        raise KeyError("no")

    def nested() -> Iterator[Any]:
        for t in ts:
            m.parse_program(TEXT)
            yield t

    class Odd:
        def __len__(self) -> int:
            return -1

        def __iter__(self) -> "Odd":
            return self

        def __next__(self) -> Any:
            return self

    for g in (shrinking, failing, nested, Odd):
        parse_tokens(g)


def texts() -> None:
    for t in ("\0" * 1000, "\ud800" * 1000, "1" * 5000, "1 + " * 3000 + "1", "(" * 100_000, "\U0010ffff", "", "\r\n" * 99):
        for f in (m.parse_program, m.tokenize):
            each(lambda: f(t))
    for w in WRONG:
        for f in (m.parse_program, m.tokenize, m.to_sexp):
            each(lambda: f(w))
        each(lambda: list(m.tokenize(w)))


def drive(rng: random.Random, ts: list[Any]) -> None:
    """Walk through checkpoints: resume old ones, give tokens to the wrong ones, and wrong tokens"""
    kept: list[Any] = [m.start_program()]
    for _ in range(150):
        cp = rng.choice(kept[-3:] + rng.sample(kept, 1))
        act = rng.randrange(6)

        def step() -> object:
            if act == 0:
                return cp.offer(rng.choice(WRONG))
            if act == 1:
                return cp.offer(but(rng.choice(ts), **{rng.choice(["kind", "value", "loc", "text"]): rng.choice(WRONG)}))
            if act in (2, 3) and hasattr(cp, "offer"):
                return cp.offer(rng.choice(ts))
            return cp.resume()

        def look() -> object:
            env = getattr(cp, "env", None) or getattr(cp, "before", None)
            for name in dir(env):
                if not name.startswith("_"):
                    v = getattr(env, name)
                    if callable(v):
                        each(v)
                        for w in WRONG:
                            each(lambda: v(w))
            return copy.copy(cp), dataclasses.replace(cp)

        try:
            new = step()
        except (SystemError, MemoryError):
            raise
        except Exception:
            continue
        if type(new).__name__ in ("InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted", "Rejected"):
            kept.append(new)
        if rng.random() < 0.05:
            each(look)


def checkpoints() -> None:
    for seed in range(20):
        drive(random.Random(seed), toks())
    # The classes made by hand
    for name in ("InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted", "Rejected", "Env"):
        cls = getattr(m, name)
        for n in range(8):
            for w in WRONG:
                each(lambda: cls(*[w] * n).resume())
                each(lambda: cls(*[w] * n).offer(toks()[0]))
        each(lambda: cls.__new__(cls).resume())
        each(lambda: cls.__new__(cls).offer(toks()[0]))


def values() -> None:
    f = m.FrozenList(range(10))
    for i in (10**30, -(10**30), 2**63, -(2**63), None, "x"):
        each(lambda: f[i])
        each(lambda: f[i:])
        each(lambda: f[:i])
        each(lambda: f[::i])
        each(lambda: f[i:3:-3])
    each(lambda: f[::0])
    for w in WRONG:
        each(lambda: m.FrozenList(w))
        each(lambda: f.prepend(w))
        each(lambda: f == w or f < w)
        each(lambda: hash(m.FrozenList([w])))
    g = f
    for i in range(200_000):
        g = g.prepend(i)
    h = g.prepend(0)
    assert len(h) == 200_011 and h[1] == 199_999
    del g, h
    for x in (m.FrozenList, m.Loc, m.Pos, m.Token):
        each(lambda: x.__new__(x))
        each(lambda: repr(x.__new__(x)))
        each(lambda: hash(x.__new__(x)))
        each(lambda: x.__new__(x) == x.__new__(x))
    for w in WRONG:
        each(lambda: m.Loc(w, w))
        each(lambda: m.Loc(m.Pos(w, w, w), m.Pos(1, w, 2)))
        each(lambda: m.Loc(m.Pos(0, 1, 1), m.Pos(2**70, 2**40, -(2**40))) == w)
        each(lambda: m.Loc(m.Pos(0, 1, 1), m.Pos(0, 1, 1)) < w)
    v = m.parse_program(TEXT)
    assert pickle.loads(pickle.dumps(v)) == v and copy.deepcopy(v) == v
    for w in WRONG:
        each(lambda: v.__setstate__(w))
        each(lambda: type(v)(w, w, w))
        each(lambda: m.to_sexp(type(v)(w, w)))
        each(lambda: m.to_sexp(dataclasses.replace(v, main=w)))


def tables() -> None:
    """A subclass of a token, and one that changes while the parser reads it"""

    class Changing(m.Token):  # type: ignore[misc]
        def __getattribute__(self, name: str) -> Any:
            if name in ("kind", "value"):
                return random.choice(WRONG)
            return super().__getattribute__(name)

    ts = toks()
    for i in range(len(ts)):
        t = ts[i]
        each(lambda: parse_tokens([*ts[:i], Changing(t.kind, t.value, t.loc, t.text), *ts[i + 1 :]]))


GROUPS = [token_lists, iterators, texts, checkpoints, values, tables]

if __name__ == "__main__":
    if len(sys.argv) > 1:
        dict((g.__name__, g) for g in GROUPS)[sys.argv[1]]()
    else:
        for g in GROUPS:
            r = subprocess.run([sys.executable, "-X", "faulthandler", __file__, g.__name__], capture_output=True, text=True, timeout=600)
            assert r.returncode == 0, f"{g.__name__}: exit {r.returncode}\n{r.stdout}\n{r.stderr[-3000:]}"
