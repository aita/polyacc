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


@_dc.dataclass(frozen=True, slots=True)
class SyntaxErrorInfo:
    """One lexical, syntax, or semantic-action error.

    This is also the value of the ``error`` symbol in actions (the spec type ``SyntaxError``).
    ``found`` is the display name of the offending token ("" for action errors).
    """

    loc: Loc
    message: str
    expected: FrozenList[str]
    found: str

    def __str__(self) -> str:
        return f"{self.loc.start}: {self.message}"


class ParseError(Exception):
    """Raised by the non-recovering entry points on the first error."""

    def __init__(self, loc: Loc, message: str, expected: _abc.Iterable[str] = (), found: str = "") -> None:
        super().__init__(f"{loc.start}: {message}")
        self.loc = loc
        self.message = message
        self.expected: FrozenList[str] = FrozenList(expected)
        self.found = found

    @staticmethod
    def of(info: SyntaxErrorInfo) -> "ParseError":
        return ParseError(info.loc, info.message, info.expected, info.found)

    @property
    def info(self) -> SyntaxErrorInfo:
        return SyntaxErrorInfo(self.loc, self.message, self.expected, self.found)


@_dc.dataclass(frozen=True, slots=True)
class ParseResult(_t.Generic[_T]):
    """Result of a recovering parse.

    ``accepted`` is False when recovery failed; ``value`` is then None.
    ``errors`` lists every reported error in input order.
    """

    value: _T | None
    errors: FrozenList[SyntaxErrorInfo]
    accepted: bool

    @property
    def ok(self) -> bool:
        """Accepted without any error."""
        return self.accepted and not self.errors


class Token(_t.NamedTuple):
    kind: int
    value: object
    loc: Loc
    text: str


class ActionError(Exception):
    """Raised by extern implementations to report an error at the rule being reduced
    (or at the token, for a token conversion)."""

    def __init__(self, message: str) -> None:
        super().__init__(message)
        self.message = message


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


def _py_repr(s: str) -> str:
    """Quote a string like repr() does for printable text. Only ASCII control characters are escaped,
    so the result is identical in every target language."""
    q = '"' if "'" in s and '"' not in s else "'"
    out = [q]
    for ch in s:
        if ch == "\\":
            out.append("\\\\")
        elif ch == q:
            out.append("\\" + ch)
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\t":
            out.append("\\t")
        elif ch == "\r":
            out.append("\\r")
        elif ord(ch) < 0x20 or ord(ch) == 0x7F:
            out.append(f"\\x{ord(ch):02x}")
        else:
            out.append(ch)
    out.append(q)
    return "".join(out)


def _int_of_string(s: str, loc: Loc) -> int:
    if not _INT_RE.fullmatch(s):
        raise _ActionError(f"parse_int: invalid integer {_py_repr(s)}", loc)
    v = int(s)
    if not -(2**63) <= v < 2**63:
        raise _ActionError(f"parse_int: integer out of range {_py_repr(s)}", loc)
    return v


def _float_of_string(s: str, loc: Loc) -> float:
    if not _FLOAT_RE.fullmatch(s):
        raise _ActionError(f"parse_float: invalid float {_py_repr(s)}", loc)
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


def _advance_ascii(data: bytes, pos: Pos, n: int) -> Pos:
    """_advance for ASCII text: every byte is a character."""
    off, line, col = pos
    end = off + n
    nl = data.count(10, off, end)
    if nl == 0:
        return Pos(end, line, col + n)
    return Pos(end, line + nl, end - data.rfind(10, off, end))


# Per-state transition rows indexed by byte (byte classes folded in), built once per lexer
_LEX_ROWS: dict[int, tuple[object, tuple[tuple[int, ...], ...]]] = {}


def _lex_rows(t: "_LexTables") -> tuple[tuple[int, ...], ...]:
    hit = _LEX_ROWS.get(id(t))
    if hit is not None and hit[0] is t:
        return hit[1]
    nc = t.num_classes
    bc = t.byte_class
    rows = tuple(tuple(t.trans[s * nc + bc[b]] for b in range(256)) for s in range(len(t.accept)))
    _LEX_ROWS[id(t)] = (t, rows)
    return rows


def _lex(t: _LexTables, text: str, externs: object) -> _abc.Iterator[Token]:
    data = text.encode("utf-8")
    n = len(data)
    rows, accept = _lex_rows(t), t.accept
    advance = _advance_ascii if data.isascii() else _advance
    pos = START_POS
    while pos.offset < n:
        start = pos.offset
        state = 0
        i = start
        last_len = -1
        last_acc = -1
        while i < n:
            state = rows[state][data[i]]
            if state < 0:
                break
            i += 1
            a = accept[state]
            if a != -1:
                last_len = i - start
                last_acc = a
        if last_len < 0:
            # Lexical error: skip one character and hand an error token to the parser
            ch = data[start : start + 4].decode("utf-8", "replace")[:1]
            w = len(ch.encode("utf-8")) if ch != "�" else 1
            end = _advance(data, pos, w)
            loc = Loc(pos, end)
            info = SyntaxErrorInfo(loc, f"unexpected character {_py_repr(ch)}", FrozenList(), _py_repr(ch))
            yield Token(1, info, loc, data[start : end.offset].decode("utf-8", "replace"))
            pos = end
            continue
        end = advance(data, pos, last_len)
        if last_acc >= 0:
            lexeme = data[start : end.offset].decode("utf-8", "replace")
            loc = Loc(pos, end)
            conv = t.convert.get(last_acc)
            try:
                try:
                    value = conv(lexeme, loc, externs) if conv is not None else None
                except ActionError as ae:
                    raise _ActionError(ae.message, loc) from None
            except _ActionError as e:
                info = SyntaxErrorInfo(e.loc, e.message, FrozenList(), _py_repr(lexeme))
                yield Token(1, info, loc, lexeme)
                pos = end
                continue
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
    # Accessing symbol of each state (for Env.top / Env.stack)
    state_symbols: tuple[str, ...]
    # Kernel items of each state: ((production, dot), ...)
    state_items: tuple[tuple[tuple[int, int], ...], ...]
    # (lhs name, rhs symbol names) of each production
    prod_syms: tuple[tuple[str, tuple[str, ...]], ...]
    # Syntax error messages of each state (see _syntax_error): what it expects, whether that is
    # a single category, what was just read, and +close / -close for bracket states
    err_desc: tuple[str, ...]
    err_single: tuple[bool, ...]
    err_ctx: tuple[str, ...]
    err_bracket: tuple[int, ...]


class _Frame(_t.NamedTuple):
    state: int
    value: object
    loc: Loc
    below: "_Frame | None"


# Number of tokens that must be shifted after an error before a new error is reported (as in yacc).
_ERR_SHIFTS = 3

# Recorded errors, newest first: None or (info, rest)
_ErrList = _t.Optional[tuple[SyntaxErrorInfo, "_ErrList"]]


def _errs_list(e: _ErrList) -> FrozenList[SyntaxErrorInfo]:
    out: list[SyntaxErrorInfo] = []
    while e is not None:
        out.append(e[0])
        e = e[1]
    out.reverse()
    return FrozenList(out)


class Element(_t.NamedTuple):
    """One stack entry: the LR state, the grammar symbol it was entered on, its value and location."""

    state: int
    symbol: str
    value: object
    loc: Loc


class Item(_t.NamedTuple):
    """An LR(0) item: production number and dot position."""

    production: int
    dot: int
    lhs: str
    rhs: tuple[str, ...]

    def __str__(self) -> str:
        rhs = list(self.rhs)
        rhs.insert(self.dot, ".")
        return f"{self.lhs} -> {' '.join(rhs)}"


@_dc.dataclass(frozen=True, slots=True)
class Env:
    """Parser state. It is a persistent data structure, so a saved state can be resumed at any time."""

    _tables: _ParseTables
    _top: _Frame
    _lookahead: Token | None
    _externs: object
    _err_shifts: int = 0
    _errors: _ErrList = None

    @property
    def state(self) -> int:
        return self._top.state

    @property
    def lookahead(self) -> Token | None:
        return self._lookahead

    @property
    def errors(self) -> FrozenList[SyntaxErrorInfo]:
        """Errors reported so far, in input order."""
        return _errs_list(self._errors)

    def expected_tokens(self) -> list[str]:
        """Names of the terminals acceptable in this state (excluding error)."""
        t = self._tables
        return [t.term_names[k] for k in sorted(t.action[self._top.state]) if k != 1]

    def acceptable(self, kind: int) -> bool:
        """Whether feeding terminal kind next leads to at least one shift (or accept)."""
        return _feed(self._tables, self._top, kind) is not None

    def top(self) -> Element | None:
        """Top of the stack, or None if the stack holds only the start state."""
        f = self._top
        if f.below is None:
            return None
        return Element(f.state, self._tables.state_symbols[f.state], f.value, f.loc)

    def pop(self) -> "Env | None":
        """This state with the top stack entry removed, or None if the stack holds only the start state."""
        below = self._top.below
        if below is None:
            return None
        return _dc.replace(self, _top=below)

    def stack(self) -> list[Element]:
        """Stack entries from bottom to top (the start state is not included)."""
        out: list[Element] = []
        f = self._top
        while f.below is not None:
            out.append(Element(f.state, self._tables.state_symbols[f.state], f.value, f.loc))
            f = f.below
        out.reverse()
        return out

    def items(self, state: int | None = None) -> list[Item]:
        """Kernel LR(0) items of a state (the current state by default)."""
        t = self._tables
        out = []
        for p, dot in t.state_items[self._top.state if state is None else state]:
            lhs, rhs = t.prod_syms[p]
            out.append(Item(p, dot, lhs, rhs))
        return out


class Checkpoint:
    __slots__ = ()


@_dc.dataclass(frozen=True, slots=True)
class InputNeeded(Checkpoint):
    env: Env

    def offer(self, token: Token) -> Checkpoint:
        e = self.env
        errs = e._errors
        if token.kind == 1:
            # An error token from the lexer has already been diagnosed: record it as is
            errs = (_token_error(e._tables, token), errs)
        return _decide(_dc.replace(e, _lookahead=token, _errors=errs))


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
            info = SyntaxErrorInfo(e.loc, e.message, FrozenList(), "")
            n = self.env._tables.prods[self.production][1]
            return HandlingError(self.env, info, info, n, False)


@_dc.dataclass(frozen=True, slots=True)
class HandlingError(Checkpoint):
    """An error was detected. ``resume()`` performs yacc-style recovery.

    ``error`` is the error that this step reports, or None when the report is suppressed
    (fewer than 3 tokens shifted since the previous error) or was already made by the lexer.
    """

    env: Env
    error: SyntaxErrorInfo | None
    # Value of the error symbol to shift
    _info: SyntaxErrorInfo
    # Number of stack entries to drop first (the right-hand side of a failed action)
    _pop: int
    # The lookahead is a lexer error token: consume it rather than keep it
    _consume: bool

    def resume(self) -> Checkpoint:
        return _recover(self)


@_dc.dataclass(frozen=True, slots=True)
class Accepted(Checkpoint):
    value: object
    errors: FrozenList[SyntaxErrorInfo]


@_dc.dataclass(frozen=True, slots=True)
class Rejected(Checkpoint):
    """Recovery failed. ``error`` is the first reported error."""

    error: ParseError
    errors: FrozenList[SyntaxErrorInfo]


def _start(tables: _ParseTables, state: int, externs: object) -> InputNeeded:
    return InputNeeded(Env(tables, _Frame(state, None, NO_LOC, None), None, externs))


def _token_error(t: _ParseTables, tok: Token) -> SyntaxErrorInfo:
    if isinstance(tok.value, SyntaxErrorInfo):
        return tok.value
    return SyntaxErrorInfo(tok.loc, "invalid token", FrozenList(), _py_repr(tok.text))


def _decide(env: Env) -> Checkpoint:
    la = env._lookahead
    if la is None:
        return InputNeeded(env)
    t = env._tables
    code = t.action[env._top.state].get(la.kind)
    if code is None:
        if la.kind == 1:
            return HandlingError(env, None, _token_error(t, la), 0, True)
        info = _syntax_error(env)
        if env._err_shifts == 0:
            return HandlingError(env, info, info, 0, False)
        # Suppressed: the error symbol keeps carrying the most recently reported error
        last = env._errors[0] if env._errors is not None else info
        return HandlingError(env, None, last, 0, False)
    if code >= 0:
        if la.kind == 1:
            value: object = _token_error(t, la)
            n = _ERR_SHIFTS
        else:
            value = la.value
            n = max(env._err_shifts - 1, 0)
        after = Env(t, _Frame(code, value, la.loc, env._top), None, env._externs, n, env._errors)
        return Shifting(env, after)
    if code == -1:
        return Accepted(env._top.value, env.errors)
    return AboutToReduce(env, -code - 2)


def _recover(h: HandlingError) -> Checkpoint:
    """yacc-style recovery: pop to a state that can shift error, then shift it.

    The location of the shifted error symbol spans the popped entries and the lookahead.
    The lookahead is discarded when no token has been shifted since the last recovery.
    Before anything is popped, states that can only reduce are reduced (default reductions),
    so phrases completed just before the error are kept.
    """
    e = h.env
    t = e._tables
    errors = e._errors
    if h.error is not None:
        errors = (h.error, errors)
    lo: Pos | None = None
    hi: Pos | None = None

    def cover(loc: Loc) -> None:
        nonlocal lo, hi
        if lo is None or loc.start.offset < lo.offset:
            lo = loc.start
        if hi is None or loc.end.offset > hi.offset:
            hi = loc.end

    def reject() -> Rejected:
        errs = _errs_list(errors)
        return Rejected(ParseError.of(errs[0] if errs else h._info), errs)

    top = e._top
    for _ in range(h._pop):
        cover(top.loc)
        assert top.below is not None
        top = top.below
    la = e._lookahead
    if la is not None:
        cover(la.loc)
        if h._consume:
            la = None
        elif e._err_shifts == _ERR_SHIFTS:
            # Recovery just happened and this token still does not fit: discard it
            if la.kind == 0:
                return reject()
            la = None
    popped = False
    while True:
        row = t.action[top.state]
        code = row.get(1)
        if code is not None and code >= 0:
            break
        red = _only_reduction(row) if not popped else None
        if red is not None:
            # Default reduction: the state can only reduce, so finish that phrase instead of discarding it
            try:
                top = _reduce(_dc.replace(e, _top=top), red)._top
                continue
            except _ActionError as ex:
                errors = (SyntaxErrorInfo(ex.loc, ex.message, FrozenList(), ""), errors)
                for _ in range(t.prods[red][1]):
                    cover(top.loc)
                    assert top.below is not None
                    top = top.below
                popped = True
                continue
        if top.below is None:
            return reject()
        cover(top.loc)
        top = top.below
        popped = True
    if lo is None or hi is None:
        lo = hi = top.loc.end
    after = Env(t, _Frame(code, h._info, Loc(lo, hi), top), la, e._externs, _ERR_SHIFTS, errors)
    return Shifting(e, after)


def _only_reduction(row: dict[int, int]) -> int | None:
    """The production if every action of the state reduces by it."""
    prod: int | None = None
    for code in row.values():
        if code > -2 or (prod is not None and -code - 2 != prod):
            return None
        prod = -code - 2
    return prod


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
    try:
        value = fn(vals, locs, loc, env._externs)
    except ActionError as e:
        raise _ActionError(e.message, loc) from None
    return _dc.replace(env, _top=_Frame(t.goto[f.state][lhs], value, loc, f))


def _feed(t: _ParseTables, top: _Frame, kind: int) -> "_Frame | None":
    """Run the reductions terminal kind causes and shift it, on states only (no values).
    None if kind is an error there. Accepting returns the frame unchanged."""
    while True:
        code = t.action[top.state].get(kind)
        if code is None:
            return None
        if code == -1:
            return top
        if code >= 0:
            return _Frame(code, None, top.loc, top)
        lhs, n, _ = t.prods[-code - 2]
        f: _Frame | None = top
        for _ in range(n):
            assert f is not None
            f = f.below
        assert f is not None
        top = _Frame(t.goto[f.state][lhs], None, f.loc, f)


def _syntax_error(env: Env) -> SyntaxErrorInfo:
    la = env._lookahead
    assert la is not None
    t = env._tables
    s = env._top.state
    found = "end of input" if la.kind == 0 else t.term_names[la.kind]
    expected = env.expected_tokens()
    # Tokens whose insertion would let the parser take the lookahead
    fits = []
    for k in sorted(t.action[s]):
        if k > 1:
            f = _feed(t, env._top, k)
            if f is not None and _feed(t, f, la.kind) is not None:
                fits.append(k)
    msg = ""
    if not t.err_single[s]:
        if len(fits) == 1:
            where = "at end of input" if la.kind == 0 else "before " + found
            msg = f"expected {t.term_names[fits[0]]} {where}"
    if not msg:
        if t.err_desc[s]:
            msg = f"expected {t.err_desc[s]}{t.err_ctx[s]}, found {found}"
        else:
            msg = f"unexpected {found}{t.err_ctx[s]}"
    # The innermost unclosed bracket, if inserting its closing bracket would fix the error
    pending: list[int] = []
    fr: _Frame | None = env._top
    while fr is not None and fr.below is not None:
        b = t.err_bracket[fr.state]
        if b < 0:
            pending.append(-b)
        elif b > 0:
            if not pending:
                if b in fits:
                    p = fr.loc.start
                    msg += f"; {t.state_symbols[fr.state]} at {p.line}:{p.col} has no matching {t.term_names[b]}"
                break
            if pending.pop() != b:
                break
        fr = fr.below
    return SyntaxErrorInfo(la.loc, msg, FrozenList(expected), found)


def _fast(tables: _ParseTables, state: int, it: _abc.Iterator[Token], externs: object) -> "tuple[bool, object, Token | None]":
    """The parsing loop without checkpoints: a mutable stack, no intermediate objects.

    Returns (True, value, None) on acceptance. At the first error it returns (False, checkpoint, token):
    the checkpoint is the one the checkpoint API would have reached there, so recovery and messages
    are unchanged. For an error token from the lexer, the checkpoint is InputNeeded and the token is
    still to be offered; otherwise the token is None."""
    action = tables.action
    goto = tables.goto
    prods = tables.prods
    states = [state]
    values: list[_t.Any] = [None]
    locs: list[Loc] = [NO_LOC]
    push_s, push_v, push_l = states.append, values.append, locs.append
    for tok in it:
        kind = tok.kind
        if kind == 1:
            return False, InputNeeded(_env_of(tables, states, values, locs, None, externs)), tok
        while True:
            code = action[state].get(kind)
            if code is None:
                return False, _decide(_env_of(tables, states, values, locs, tok, externs)), None
            if code >= 0:
                state = code
                push_s(code)
                push_v(tok.value)
                push_l(tok.loc)
                break
            if code == -1:
                return True, values[-1], None
            lhs, n, fn = prods[-code - 2]
            if n:
                sts = states[-n:]
                vals = values[-n:]
                ls = locs[-n:]
                loc = Loc(ls[0].start, ls[-1].end)
                del states[-n:], values[-n:], locs[-n:]
            else:
                sts = []
                vals = []
                ls = []
                end = locs[-1].end
                loc = Loc(end, end)
            try:
                value = fn(vals, ls, loc, externs)
            except (ActionError, _ActionError) as e:
                info = SyntaxErrorInfo(e.loc if isinstance(e, _ActionError) else loc, e.message, FrozenList(), "")
                env = _env_of(tables, states + sts, values + vals, locs + ls, tok, externs)
                return False, HandlingError(env, info, info, n, False), None
            state = goto[states[-1]][lhs]
            push_s(state)
            push_v(value)
            push_l(loc)
    raise _Unreachable()


def _env_of(t: _ParseTables, states: list[int], values: list[_t.Any], locs: list[Loc], la: Token | None, externs: object) -> Env:
    """The persistent Env of a mutable stack."""
    f: _Frame | None = None
    for s, v, l in zip(states, values, locs):
        f = _Frame(s, v, l, f)
    assert f is not None
    return Env(t, f, la, externs)


def _run(tables: _ParseTables, state: int, tokens: _abc.Iterable[Token], externs: object) -> object:
    """Parse without recovery: raise ParseError on the first error."""
    ok, r, tok = _fast(tables, state, iter(tokens), externs)
    if ok:
        return r
    if tok is not None:
        raise ParseError.of(_token_error(tables, tok))
    cp = r
    if isinstance(cp, HandlingError):
        raise ParseError.of(cp.error if cp.error is not None else cp._info)
    raise _Unreachable()


def _run_recover(tables: _ParseTables, state: int, tokens: _abc.Iterable[Token], externs: object) -> ParseResult[object]:
    """Parse with error recovery; never raises ParseError."""
    it = iter(tokens)
    ok, r, tok = _fast(tables, state, it, externs)
    if ok:
        return ParseResult(r, FrozenList(), True)
    assert isinstance(r, Checkpoint)
    cp: Checkpoint = r
    if tok is not None:
        assert isinstance(cp, InputNeeded)
        cp = cp.offer(tok)
    while True:
        if isinstance(cp, InputNeeded):
            cp = cp.offer(next(it))
        elif isinstance(cp, (Shifting, AboutToReduce, HandlingError)):
            cp = cp.resume()
        elif isinstance(cp, Accepted):
            return ParseResult(cp.value, cp.errors, True)
        elif isinstance(cp, Rejected):
            return ParseResult(None, cp.errors, False)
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
