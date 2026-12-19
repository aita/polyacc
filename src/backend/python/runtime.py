# ---------------------------------------------------------------------------
# polyacc runtime (Python). Generated code; do not edit.
# ---------------------------------------------------------------------------


class Pos(_t.NamedTuple):
    """A source position. offset is a UTF-8 byte offset; line / col are 1-based (col counts characters)."""

    offset: int
    line: int
    col: int

    def __str__(self) -> str:
        return f"{self.line}:{self.col}"


class Loc(_t.NamedTuple):
    """Half-open range [start, end)."""

    start: Pos
    end: Pos

    def __str__(self) -> str:
        return f"{self.start}-{self.end}"


START_POS = Pos(0, 1, 1)
NO_LOC = Loc(START_POS, START_POS)

_T = _t.TypeVar("_T")
_U = _t.TypeVar("_U")


class FrozenList(_abc.Sequence[_T]):
    """Immutable list.

    Never equal to a tuple or list, hashable, and usable inside frozen dataclasses.
    Slicing and ``+`` return a FrozenList.
    """

    __slots__ = ("_items", "_hash")
    _items: tuple[_T, ...]
    _hash: int | None

    def __init__(self, items: _abc.Iterable[_T] = ()) -> None:
        object.__setattr__(self, "_items", tuple(items))
        object.__setattr__(self, "_hash", None)

    @staticmethod
    def _wrap(items: tuple[_U, ...]) -> "FrozenList[_U]":
        r: FrozenList[_U] = object.__new__(FrozenList)
        object.__setattr__(r, "_items", items)
        object.__setattr__(r, "_hash", None)
        return r

    def __setattr__(self, name: str, value: object) -> None:
        raise AttributeError("FrozenList is immutable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError("FrozenList is immutable")

    @_t.overload
    def __getitem__(self, i: int) -> _T: ...

    @_t.overload
    def __getitem__(self, i: slice) -> "FrozenList[_T]": ...

    def __getitem__(self, i: int | slice) -> "_T | FrozenList[_T]":
        if isinstance(i, slice):
            return FrozenList._wrap(self._items[i])
        return self._items[i]

    def __len__(self) -> int:
        return len(self._items)

    def __iter__(self) -> _abc.Iterator[_T]:
        return iter(self._items)

    def __reversed__(self) -> _abc.Iterator[_T]:
        return reversed(self._items)

    def __contains__(self, x: object) -> bool:
        return x in self._items

    def __eq__(self, other: object) -> bool:
        if isinstance(other, FrozenList):
            return self._items == other._items
        return NotImplemented

    def __hash__(self) -> int:
        h = self._hash
        if h is None:
            h = hash((FrozenList, self._items))
            object.__setattr__(self, "_hash", h)
        return h

    def __repr__(self) -> str:
        return f"FrozenList({list(self._items)!r})"

    def __add__(self, other: "FrozenList[_T]") -> "FrozenList[_T]":
        if not isinstance(other, FrozenList):
            return NotImplemented
        return FrozenList._wrap(self._items + other._items)

    def prepend(self, head: _T) -> "FrozenList[_T]":
        """New list with an element prepended (``head : self`` in the spec)."""
        return FrozenList._wrap((head,) + self._items)

    def __copy__(self) -> "FrozenList[_T]":
        return self

    def __deepcopy__(self, memo: dict[int, object]) -> "FrozenList[_T]":
        return self

    def __reduce__(self) -> tuple[type, tuple[tuple[_T, ...]]]:
        return (FrozenList, (self._items,))


class ParseError(Exception):
    """Lexical, syntax, or semantic-action error."""

    def __init__(self, loc: Loc, message: str, expected: _abc.Iterable[str] = (), found: str = "") -> None:
        super().__init__(f"{loc.start}: {message}")
        self.loc = loc
        self.message = message
        self.expected: FrozenList[str] = FrozenList(expected)
        self.found = found


class Token(_t.NamedTuple):
    kind: int
    value: object
    loc: Loc
    text: str


class _ActionError(Exception):
    def __init__(self, message: str, loc: Loc) -> None:
        super().__init__(message)
        self.message = message
        self.loc = loc


class _Unreachable(Exception):
    pass


# ---------------- Built-in functions ----------------

_INT_RE = _re.compile(r"-?[0-9]+")
_FLOAT_RE = _re.compile(r"[-+]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][-+]?[0-9]+)?")


def _int_of_string(s: str, loc: Loc) -> int:
    if not _INT_RE.fullmatch(s):
        raise _ActionError(f"readInt: invalid integer {s!r}", loc)
    v = int(s)
    if not -(2**63) <= v < 2**63:
        raise _ActionError(f"readInt: integer out of range {s!r}", loc)
    return v


def _float_of_string(s: str, loc: Loc) -> float:
    if not _FLOAT_RE.fullmatch(s):
        raise _ActionError(f"readFloat: invalid float {s!r}", loc)
    return float(s)


def _range_loc(locs: list[Loc], lo: int, hi: int, loc: Loc) -> Loc:
    """Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol."""
    if lo < hi:
        return Loc(locs[lo].start, locs[hi - 1].end)
    p = locs[lo - 1].end if lo > 0 else loc.start
    return Loc(p, p)


# ---------------- Lexing ----------------

_Converter = _abc.Callable[[str, Loc, _t.Any], object]


class _LexTables(_t.NamedTuple):
    byte_class: bytes
    num_classes: int
    trans: tuple[int, ...]
    # -1: not accepting, -2: skip, >= 0: terminal
    accept: tuple[int, ...]
    convert: dict[int, _Converter]


def _advance(data: bytes, pos: Pos, n: int) -> Pos:
    off, line, col = pos
    end = off + n
    for b in data[off:end]:
        if b == 10:
            line += 1
            col = 1
        elif b & 0xC0 != 0x80:
            col += 1
    return Pos(end, line, col)


def _lex(t: _LexTables, text: str, externs: object) -> _abc.Iterator[Token]:
    data = text.encode("utf-8")
    n = len(data)
    bc, nc, trans, accept = t.byte_class, t.num_classes, t.trans, t.accept
    pos = START_POS
    while pos.offset < n:
        start = pos.offset
        state = 0
        i = start
        last_len = -1
        last_acc = -1
        while True:
            a = accept[state]
            if a != -1 and i > start:
                last_len = i - start
                last_acc = a
            if i >= n:
                break
            nxt = trans[state * nc + bc[data[i]]]
            if nxt < 0:
                break
            state = nxt
            i += 1
        if last_len < 0:
            ch = data[start : start + 4].decode("utf-8", "replace")[:1]
            w = len(ch.encode("utf-8")) if ch != "�" else 1
            end = _advance(data, pos, w)
            raise ParseError(Loc(pos, end), f"unexpected character {ch!r}", (), repr(ch))
        end = _advance(data, pos, last_len)
        if last_acc >= 0:
            lexeme = data[start : end.offset].decode("utf-8", "replace")
            loc = Loc(pos, end)
            conv = t.convert.get(last_acc)
            try:
                value = conv(lexeme, loc, externs) if conv is not None else None
            except _ActionError as e:
                raise ParseError(e.loc, e.message) from None
            yield Token(last_acc, value, loc, lexeme)
        pos = end
    yield Token(0, None, Loc(pos, pos), "")


# ---------------- Parsing (checkpoint style) ----------------

_ActionFn = _abc.Callable[[list[_t.Any], list[Loc], Loc, _t.Any], object]


class _ParseTables(_t.NamedTuple):
    # >= 0: shift target, -1: accept, <= -2: reduce (production = -code - 2)
    action: tuple[dict[int, int], ...]
    goto: tuple[dict[int, int], ...]
    # (lhs, rhs length, action)
    prods: tuple[tuple[int, int, _ActionFn], ...]
    term_names: tuple[str, ...]


class _Frame(_t.NamedTuple):
    state: int
    value: object
    loc: Loc
    below: "_Frame | None"


@_dc.dataclass(frozen=True, slots=True)
class Env:
    """Parser state. It is a persistent data structure, so a saved state can be resumed at any time."""

    _tables: _ParseTables
    _top: _Frame
    _lookahead: Token | None
    _externs: object

    @property
    def state(self) -> int:
        return self._top.state

    @property
    def lookahead(self) -> Token | None:
        return self._lookahead

    def expected_tokens(self) -> list[str]:
        """Names of the terminals acceptable in this state (excluding error)."""
        t = self._tables
        return [t.term_names[k] for k in sorted(t.action[self._top.state]) if k != 1]

    def acceptable(self, kind: int) -> bool:
        """Whether feeding terminal kind next leads to at least one shift (or accept)."""
        t = self._tables
        top = self._top
        while True:
            code = t.action[top.state].get(kind)
            if code is None:
                return False
            if code >= -1:
                return True
            lhs, n, _ = t.prods[-code - 2]
            f: _Frame | None = top
            for _ in range(n):
                assert f is not None
                f = f.below
            assert f is not None
            top = _Frame(t.goto[f.state][lhs], None, f.loc, f)


class Checkpoint:
    __slots__ = ()


@_dc.dataclass(frozen=True, slots=True)
class InputNeeded(Checkpoint):
    env: Env

    def offer(self, token: Token) -> Checkpoint:
        e = self.env
        return _decide(Env(e._tables, e._top, token, e._externs))


@_dc.dataclass(frozen=True, slots=True)
class Shifting(Checkpoint):
    before: Env
    after: Env

    def resume(self) -> Checkpoint:
        return _decide(self.after)


@_dc.dataclass(frozen=True, slots=True)
class AboutToReduce(Checkpoint):
    env: Env
    production: int

    def resume(self) -> Checkpoint:
        try:
            return _decide(_reduce(self.env, self.production))
        except _ActionError as e:
            return Rejected(ParseError(e.loc, e.message))


@_dc.dataclass(frozen=True, slots=True)
class HandlingError(Checkpoint):
    env: Env

    def resume(self) -> Checkpoint:
        return Rejected(_syntax_error(self.env))


@_dc.dataclass(frozen=True, slots=True)
class Accepted(Checkpoint):
    value: object


@_dc.dataclass(frozen=True, slots=True)
class Rejected(Checkpoint):
    error: ParseError


def _start(tables: _ParseTables, state: int, externs: object) -> InputNeeded:
    return InputNeeded(Env(tables, _Frame(state, None, NO_LOC, None), None, externs))


def _decide(env: Env) -> Checkpoint:
    la = env._lookahead
    if la is None:
        return InputNeeded(env)
    t = env._tables
    code = t.action[env._top.state].get(la.kind)
    if code is None:
        return HandlingError(env)
    if code >= 0:
        after = Env(t, _Frame(code, la.value, la.loc, env._top), None, env._externs)
        return Shifting(env, after)
    if code == -1:
        return Accepted(env._top.value)
    return AboutToReduce(env, -code - 2)


def _reduce(env: Env, prod: int) -> Env:
    t = env._tables
    lhs, n, fn = t.prods[prod]
    vals: list[_t.Any] = [None] * n
    locs: list[Loc] = [NO_LOC] * n
    f = env._top
    for i in range(n - 1, -1, -1):
        vals[i] = f.value
        locs[i] = f.loc
        assert f.below is not None
        f = f.below
    loc = Loc(locs[0].start, locs[-1].end) if n else Loc(f.loc.end, f.loc.end)
    value = fn(vals, locs, loc, env._externs)
    return Env(t, _Frame(t.goto[f.state][lhs], value, loc, f), env._lookahead, env._externs)


def _syntax_error(env: Env) -> ParseError:
    la = env._lookahead
    assert la is not None
    t = env._tables
    found = "end of input" if la.kind == 0 else t.term_names[la.kind]
    expected = env.expected_tokens()
    msg = f"unexpected {found}"
    if expected:
        msg += "; expected " + ", ".join(expected)
    return ParseError(la.loc, msg, expected, found)


def _run(tables: _ParseTables, state: int, tokens: _abc.Iterable[Token], externs: object) -> object:
    it = iter(tokens)
    cp: Checkpoint = _start(tables, state, externs)
    while True:
        if isinstance(cp, InputNeeded):
            cp = cp.offer(next(it))
        elif isinstance(cp, (Shifting, AboutToReduce, HandlingError)):
            cp = cp.resume()
        elif isinstance(cp, Accepted):
            return cp.value
        elif isinstance(cp, Rejected):
            raise cp.error
        else:
            raise _Unreachable()


# ---------------- Actions for EBNF expansions ----------------

_Builder = _t.Any  # reversed linked list: None or (element, rest)


def _m_none(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return None


def _m_first(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return v[0]


def _m_empty(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return FrozenList(())


def _m_single(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return (v[0], None)


def _m_cons(li: int, ei: int) -> _ActionFn:
    def f(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
        return (v[ei], v[li])

    return f


def _m_freeze(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    items: list[object] = []
    b: _Builder = v[0]
    while b is not None:
        items.append(b[0])
        b = b[1]
    items.reverse()
    return FrozenList(items)


# ---------------- S-expressions (canonical form for cross-language tests) ----------------

# Type descriptors: "i" int, "f" float, "b" bool, "s" string, "u" unit, "l" loc, "N" named type,
#                   ("L", d) list, ("O", d) option, ("T", (d, ...)) tuple, "?" inferred from the runtime value
_Desc = _t.Any
# class -> (display name, kind "c" constructor / "r" record, ((attribute name, label or "", descriptor), ...))
_SexpInfo = tuple[str, str, tuple[tuple[str, str, _Desc], ...]]


def _sexp_str(s: str) -> str:
    out = ['"']
    for ch in s:
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\t":
            out.append("\\t")
        elif ch == "\r":
            out.append("\\r")
        elif ord(ch) < 0x20 or ord(ch) == 0x7F:
            out.append(f"\\u{{{ord(ch):x}}}")
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


def _sexp(v: object, d: _Desc, info: dict[type, _SexpInfo]) -> str:
    if d == "?":
        if v is None:
            return "None"
        if isinstance(v, bool):
            d = "b"
        elif isinstance(v, int):
            d = "i"
        elif isinstance(v, float):
            d = "f"
        elif isinstance(v, str):
            d = "s"
        elif isinstance(v, Loc):
            d = "l"
        elif isinstance(v, FrozenList):
            d = ("L", "?")
        elif isinstance(v, tuple):
            d = ("T", tuple("?" for _ in v)) if v else "u"
        else:
            d = "N"
    if d == "i":
        return str(v)
    if d == "f":
        return repr(v)
    if d == "b":
        return "true" if v else "false"
    if d == "s":
        assert isinstance(v, str)
        return _sexp_str(v)
    if d == "u":
        return "()"
    if d == "l":
        assert isinstance(v, Loc)
        return f"@{v.start.line}:{v.start.col}-{v.end.line}:{v.end.col}"
    if d == "N":
        if isinstance(v, _enum.Enum):
            return v.name
        name, kind, fields = info[type(v)]
        parts = [name]
        for attr, label, fd in fields:
            s = _sexp(getattr(v, attr), fd, info)
            parts.append(f":{label} {s}" if label else s)
        if kind == "r":
            return "{" + " ".join(parts) + "}"
        return parts[0] if len(parts) == 1 else "(" + " ".join(parts) + ")"
    tag = d[0]
    if tag == "L":
        assert isinstance(v, FrozenList)
        return "[" + " ".join(_sexp(x, d[1], info) for x in v) + "]"
    if tag == "O":
        return "None" if v is None else f"(Some {_sexp(v, d[1], info)})"
    if tag == "T":
        assert isinstance(v, tuple)
        return "#(" + " ".join(_sexp(x, xd, info) for x, xd in zip(v, d[1])) + ")"
    raise _Unreachable()


# ---------------------------------------------------------------------------
# end of polyacc runtime
# ---------------------------------------------------------------------------
