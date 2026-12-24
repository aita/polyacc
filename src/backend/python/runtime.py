# ---------------------------------------------------------------------------
# polypact runtime (Python). Generated code; do not edit.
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


_tnew = tuple.__new__
_onew = object.__new__


def _ctors(*classes: _t.Any) -> None:
    """Give the constructor classes of a type `_ctor_`, the class itself: `match` compares it, which is
    faster than isinstance and, as subclasses inherit it, accepts the same objects."""
    for c in classes:
        c._ctor_ = c


START_POS = Pos(0, 1, 1)
NO_LOC = Loc(START_POS, START_POS)

_T = _t.TypeVar("_T")
_U = _t.TypeVar("_U")


_K = _t.TypeVar("_K")
_V = _t.TypeVar("_V")
_MISSING: _t.Any = object()


class Map(_t.Generic[_K, _V]):
    """Persistent map (``Map<K, V>`` in the spec): ``set`` and ``remove`` return a new map and
    leave this one unchanged.

    The versions of a map share one dict: the newest holds it, and each older one holds the change
    that turns it back into that version. Using an older version moves the dict back to it
    ("rerooting"), so the usual use, where only the newest version is used, costs a dict operation.
    Iteration is in key order.
    """

    __slots__ = ("_d",)

    def __init__(self) -> None:
        self._d: _t.Any = {}

    def _root(self) -> dict[_K, _V]:
        d = self._d
        if type(d) is dict:
            return d
        path = []
        m = self
        while type(m._d) is not dict:
            path.append(m)
            m = m._d[2]
        d = m._d
        for v in reversed(path):
            k, old, nxt = v._d
            cur = d.get(k, _MISSING)
            if old is _MISSING:
                del d[k]
            else:
                d[k] = old
            nxt._d = (k, cur, v)
            v._d = d
        return d

    def get(self, k: _K) -> _V | None:
        """The value of k, or None."""
        return self._root().get(k)

    def _with(self, k: _K, v: _t.Any) -> "Map[_K, _V]":
        d = self._root()
        old = d.get(k, _MISSING)
        if old is v:
            return self
        if v is _MISSING:
            del d[k]
        else:
            d[k] = v
        new: Map[_K, _V] = _onew(Map)
        new._d = d
        self._d = (k, old, new)
        return new

    def set(self, k: _K, v: _V) -> "Map[_K, _V]":
        """This map with k bound to v."""
        return self._with(k, v)

    def remove(self, k: _K) -> "Map[_K, _V]":
        """This map without k."""
        return self._with(k, _MISSING) if k in self._root() else self

    def __len__(self) -> int:
        return len(self._root())

    def __contains__(self, k: object) -> bool:
        return k in self._root()

    def items(self) -> list[tuple[_K, _V]]:
        """The entries, in key order."""
        return sorted(self._root().items(), key=lambda kv: _map_key_order(kv[0]))

    def __iter__(self) -> _abc.Iterator[_K]:
        return iter([k for k, _ in self.items()])

    def __eq__(self, other: object) -> bool:
        if isinstance(other, Map):
            return self is other or dict(self._root()) == other._root()
        return NotImplemented

    def __hash__(self) -> int:
        return hash(frozenset(self._root().items()))

    def __repr__(self) -> str:
        return "Map({" + ", ".join(f"{k!r}: {v!r}" for k, v in self.items()) + "})"


def _map_key_order(k: _t.Any) -> _t.Any:
    """Keys in order: numbers and strings as Python orders them, enum members in declaration order."""
    if isinstance(k, _enum.Enum):
        return list(type(k)).index(k)
    return k


class FrozenList(_abc.Sequence[_T]):
    """Immutable list.

    Never equal to a tuple or list, hashable, and usable inside frozen dataclasses.
    Slicing and ``+`` return a FrozenList.
    """

    # The elements are _items[_off:]: a tail (``xs[k:]``) shares the tuple of its list, so
    # that matching ``[x, ..rest]`` down a list takes linear time
    __slots__ = ("_items", "_off", "_hash")
    _items: tuple[_T, ...]
    _off: int
    _hash: int | None

    def __init__(self, items: _abc.Iterable[_T] = ()) -> None:
        _fl_items(self, tuple(items))
        _fl_off(self, 0)
        _fl_hash(self, None)

    @staticmethod
    def _wrap(items: tuple[_U, ...], off: int = 0) -> "FrozenList[_U]":
        r: FrozenList[_U] = _onew(FrozenList)
        _fl_items(r, items)
        _fl_off(r, off)
        _fl_hash(r, None)
        return r

    def _tuple(self) -> tuple[_T, ...]:
        """The elements as a tuple."""
        return self._items[self._off :] if self._off else self._items

    def __setattr__(self, name: str, value: object) -> None:
        raise AttributeError("FrozenList is immutable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError("FrozenList is immutable")

    @_t.overload
    def __getitem__(self, i: int) -> _T: ...

    @_t.overload
    def __getitem__(self, i: slice) -> "FrozenList[_T]": ...

    def __getitem__(self, i: int | slice) -> "_T | FrozenList[_T]":
        off = self._off
        if type(i) is int and i >= 0:
            return self._items[off + i]
        if isinstance(i, slice):
            start = i.start
            if i.stop is None and i.step is None and type(start) is int and start >= 0:
                # A tail: shared
                return FrozenList._wrap(self._items, min(off + start, len(self._items)))
            return FrozenList._wrap(self._tuple()[i])
        return self._tuple()[i]

    def __len__(self) -> int:
        return len(self._items) - self._off

    def __iter__(self) -> _abc.Iterator[_T]:
        off = self._off
        if not off:
            return iter(self._items)
        return map(self._items.__getitem__, range(off, len(self._items)))

    def __reversed__(self) -> _abc.Iterator[_T]:
        return map(self._items.__getitem__, range(len(self._items) - 1, self._off - 1, -1))

    def __contains__(self, x: object) -> bool:
        return x in self._tuple()

    def __eq__(self, other: object) -> bool:
        if isinstance(other, FrozenList):
            return self._tuple() == other._tuple()
        return NotImplemented

    def __hash__(self) -> int:
        h = self._hash
        if h is None:
            h = hash((FrozenList, self._tuple()))
            _fl_hash(self, h)
        return h

    def __repr__(self) -> str:
        return f"FrozenList({list(self._tuple())!r})"

    def __add__(self, other: "FrozenList[_T]") -> "FrozenList[_T]":
        if not isinstance(other, FrozenList):
            return NotImplemented
        return FrozenList._wrap(self._tuple() + other._tuple())

    def prepend(self, head: _T) -> "FrozenList[_T]":
        """New list with an element prepended (``[head, ..self]`` in the spec), in constant time:
        it shares self (see _FrozenCons)."""
        r: _FrozenCons[_T] = _onew(_FrozenCons)
        _fc_head(r, head)
        _fc_tail(r, self)
        _fc_len(r, len(self) + 1)
        _fl_off(r, 0)
        _fl_hash(r, None)
        return r

    def __copy__(self) -> "FrozenList[_T]":
        return self

    def __deepcopy__(self, memo: dict[int, object]) -> "FrozenList[_T]":
        return self

    def __reduce__(self) -> tuple[type, tuple[tuple[_T, ...]]]:
        return (FrozenList, (self._tuple(),))


# Setters of the slots of FrozenList (faster than object.__setattr__)
_fl_items: _t.Any = getattr(FrozenList, "_items").__set__
_fl_off: _t.Any = getattr(FrozenList, "_off").__set__
_fl_hash: _t.Any = getattr(FrozenList, "_hash").__set__
_fl_items_of: _t.Any = getattr(FrozenList, "_items").__get__


class _FrozenCons(FrozenList[_T]):
    """A FrozenList made by prepend: an element before a list it shares, made in constant time, so
    that a stack or an accumulator built one element at a time (a Pact function's state) takes
    linear time and memory. Length, iteration, and the first elements and tails (``xs[k:]``, the rest
    of a list pattern) walk the cells; the other methods make the tuple, without recursion, on first use.
    So does indexing once it has walked as many cells as the list has elements: a loop over the
    indexes takes linear time."""

    __slots__ = ("_head", "_tail", "_len", "_walked")
    _head: _T
    _tail: FrozenList[_T]
    _len: int
    _walked: int  # how many cells indexing has walked from here (without counting short walks)

    def __getattr__(self, name: str) -> _t.Any:
        if name == "_walked":
            return 0
        if name != "_items":
            raise AttributeError(name)
        heads: list[_T] = []
        node: FrozenList[_T] = self
        while type(node) is _FrozenCons:
            try:  # a part already made
                done: tuple[_T, ...] = _fl_items_of(node)
                break
            except AttributeError:
                heads.append(node._head)
                node = node._tail
        else:
            done = node._tuple()
        items = tuple(heads) + done
        _fl_items(self, items)
        return items

    def __len__(self) -> int:
        return self._len

    def _walk(self, k: int) -> bool:
        """Whether to walk k cells, rather than use the tuple."""
        walked = self._walked + k
        if walked > self._len:
            return False
        _fc_walked(self, walked)
        return True

    def __getitem__(self, i: _t.Any) -> _t.Any:
        node: FrozenList[_T] = self
        if type(i) is int and 0 <= i < self._len:
            if i > 8 and not self._walk(i):
                return self._items[i]
            while type(node) is _FrozenCons:
                if not i:
                    return node._head
                i -= 1
                node = node._tail
            return node[i]
        if type(i) is slice and i.stop is None and i.step is None and type(i.start) is int and i.start >= 0:
            k = i.start
            if k > 8 and not self._walk(k):
                return FrozenList._wrap(self._items, min(k, self._len))
            while k and type(node) is _FrozenCons:
                k -= 1
                node = node._tail
            return node[k:] if k else node
        return FrozenList.__getitem__(self, i)

    def __iter__(self) -> _abc.Iterator[_T]:
        node: FrozenList[_T] = self
        while type(node) is _FrozenCons:
            yield node._head
            node = node._tail
        yield from node


_fc_head: _t.Any = getattr(_FrozenCons, "_head").__set__
_fc_tail: _t.Any = getattr(_FrozenCons, "_tail").__set__
_fc_len: _t.Any = getattr(_FrozenCons, "_len").__set__
_fc_walked: _t.Any = getattr(_FrozenCons, "_walked").__set__


def _rest(xs: FrozenList[_T]) -> FrozenList[_T]:
    """``xs[1:]`` for a list that is not empty (the rest of a list pattern)."""
    if type(xs) is _FrozenCons:
        return xs._tail
    r: FrozenList[_T] = _onew(FrozenList)
    _fl_items(r, xs._items)
    _fl_off(r, xs._off + 1)
    _fl_hash(r, None)
    return r


# ---------------- The compiled extension ----------------

# The extension module built from the source that `polypact build --cython` writes beside this file, and
# what identifies the version it must have been built from
_SPEEDUPS_MODULE = "@EXTENSION@"
_SPEEDUPS_ABI = "@ABI@"


def _load_speedups() -> _t.Any:
    """The Runtime of the extension module in the same package (or at top level), or None. It puts its own
    classes in the place of FrozenList and the AST dataclasses below, and runs the lexer, the parsing loop
    and the actions, with the same results. Setting POLYPACT_NO_SPEEDUPS in the environment turns it off."""
    if _os.environ.get("POLYPACT_NO_SPEEDUPS"):
        return None
    pkg = __name__.rpartition(".")[0]
    name = f"{pkg}.{_SPEEDUPS_MODULE}" if pkg else _SPEEDUPS_MODULE
    try:
        sp = _importlib.import_module(name)
    except ImportError:
        return None
    if getattr(sp, "ABI", None) != _SPEEDUPS_ABI:
        _warnings.warn(f"{name} was built from another version of its .pyx; rebuild it", RuntimeWarning, stacklevel=2)
        return None
    return sp.attach(globals())


_SPEEDUPS = _load_speedups()

# The empty list
_NIL: FrozenList[_t.Any] = FrozenList()


def _setter(cls: type, field: str) -> _t.Any:
    """The setter of a slot of a frozen class, for the actions, which fill in the objects they make."""
    return getattr(cls, field).__set__ if _SPEEDUPS is None else _SPEEDUPS.setter(cls, field)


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


class Level(_enum.Enum):
    """The level of a report of a ``#[check]`` function."""

    NONE = "none"
    WARNING = "warning"
    ERROR = "error"

    def __str__(self) -> str:
        return self.value


@_dc.dataclass(frozen=True, slots=True)
class DiagnosticInfo:
    """A ``diagnostic`` declaration: its code (None if it has none) and its name in kebab-case
    (``duplicate-case``)."""

    code: str | None
    name: str


@_dc.dataclass(frozen=True, slots=True)
class Report:
    """What a ``#[check]`` function reported (``error(d, msg, loc: l)``): the level (never
    ``Level.NONE``), the diagnostic if one was given, the message and where."""

    level: Level
    diagnostic: _t.Any
    message: str
    loc: Loc


class _Reporter:
    """The collector of the reports of a check function. ``level_of`` gives the level a
    diagnostic is overridden to, or None."""

    __slots__ = ("level_of", "out")

    def __init__(self, level_of: _abc.Callable[[_t.Any], Level | None] | None) -> None:
        self.level_of = level_of
        self.out: list[Report] = []

    def level(self, level: Level, d: _t.Any) -> Level:
        """The level of a report of d at ``level``: the override, if any (NONE: dropped)."""
        if d is not None and self.level_of is not None:
            return self.level_of(d) or level
        return level

    def add(self, level: Level, d: _t.Any, message: str, loc: Loc) -> None:
        """Record a report at the level ``level()`` gave (the message is built only then)."""
        self.out.append(Report(level, d, message, loc))


@_dc.dataclass(frozen=True, slots=True)
class ParseResult(_t.Generic[_T]):
    """Result of a recovering parse.

    ``accepted`` is False when recovery failed; ``value`` is then None.
    ``errors`` lists every reported error in input order. ``diagnostics`` holds what the start
    rule's ``#[check]`` function reported, in the order it reported them (empty without one).
    """

    value: _T | None
    errors: FrozenList[SyntaxErrorInfo]
    accepted: bool
    diagnostics: FrozenList[Report] = _dc.field(default_factory=FrozenList)

    @property
    def ok(self) -> bool:
        """Accepted without any error or error-level report."""
        return self.accepted and not self.errors and all(r.level is not Level.ERROR for r in self.diagnostics)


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


# Pact functions recurse as deep as the values they walk (a list of n elements: n calls)
_DEPTH = 200000


def _deep(f: _t.Any, *args: _t.Any) -> _t.Any:
    """Call a Pact function with the recursion limit raised to _DEPTH."""
    limit = _sys.getrecursionlimit()
    if limit >= _DEPTH:
        return f(*args)
    _sys.setrecursionlimit(_DEPTH)
    try:
        return f(*args)
    finally:
        _sys.setrecursionlimit(limit)


def _located(loc: Loc, f: _t.Any, *args: _t.Any) -> _t.Any:
    """Call f, which may call externs, in the action of an inlined rule: their errors are at loc."""
    try:
        return f(*args)
    except ActionError as e:
        raise _ActionError(e.message, loc) from None


def _run_check(f: _t.Any, x: _t.Any, v: _t.Any, level_of: _t.Any) -> FrozenList[Report]:
    """The reports of the check function f on v; an error raised in f (``fail``, or an extern's) is the last."""
    r = _Reporter(level_of)
    if _SPEEDUPS is not None:
        f = _SPEEDUPS.check(f)
    try:
        _deep(f, x, NO_LOC, r, v)
    except _ActionError as e:
        r.out.append(Report(Level.ERROR, None, e.message, e.loc))
    except ActionError as e:
        r.out.append(Report(Level.ERROR, None, e.message, NO_LOC))
    return FrozenList(r.out)


def _check(f: _t.Any, x: _t.Any, v: _t.Any, level_of: _t.Any) -> _t.Any:
    """`#[check(f)]` on a non-recovering parse: the first error-level report fails it."""
    for r in _run_check(f, x, v, level_of):
        if r.level is Level.ERROR:
            raise ParseError(r.loc, r.message)
    return v


def _check_result(f: _t.Any, x: _t.Any, res: _t.Any, level_of: _t.Any) -> _t.Any:
    """`#[check(f)]` on a recovering parse: its reports."""
    # (res.value may be None and accepted: a start rule of an Option type)
    if not res.accepted:
        return res
    return ParseResult(res.value, res.errors, res.accepted, _run_check(f, x, res.value, level_of))


def _at(x: _t.Any, loc: Loc) -> _t.Any:
    """`at(l, x)`: x with its location set to l."""
    # The automatic field is the only one that must be given by name
    name = next((f.name for f in _dc.fields(x) if f.kw_only), "loc")
    return _dc.replace(x, **{name: loc})


def _i64(x: int) -> int:
    """x as a 64-bit two's complement integer (the integer built-ins wrap around)."""
    return x if -0x8000000000000000 <= x <= 0x7FFFFFFFFFFFFFFF else ((x + 0x8000000000000000) & 0xFFFFFFFFFFFFFFFF) - 0x8000000000000000


# The integer operators that can fail (§3.5): `/` truncates toward zero, `%` has the sign of a,
# `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count outside
# 0..63 are errors.
def _int_div(a: int, b: int, loc: Loc) -> int:
    if b == 0:
        raise _ActionError("division by zero", loc)
    if b == -1 and a == -0x8000000000000000:
        raise _ActionError("integer overflow in division", loc)
    q = abs(a) // abs(b)
    return -q if (a < 0) != (b < 0) else q


def _int_rem(a: int, b: int, loc: Loc) -> int:
    if b == 0:
        raise _ActionError("division by zero", loc)
    r = abs(a) % abs(b)
    return -r if a < 0 else r


def _int_shl(a: int, b: int, loc: Loc) -> int:
    if not 0 <= b < 64:
        raise _ActionError(f"shift count out of range: {b}", loc)
    return _i64(a << b)


def _int_shr(a: int, b: int, loc: Loc) -> int:
    if not 0 <= b < 64:
        raise _ActionError(f"shift count out of range: {b}", loc)
    return a >> b


def _char_code(s: str) -> int:
    return ord(s[0]) if s else -1


def _char_of(n: int) -> str:
    return chr(n) if 0 <= n <= 0x10FFFF and not 0xD800 <= n <= 0xDFFF else "\ufffd"


class _Unreachable(Exception):
    pass


# ---------------- Built-in functions ----------------

_INT_RE = _re.compile(r"-?[0-9]+")
_FLOAT_RE = _re.compile(r"[-+]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][-+]?[0-9]+)?")


def _py_repr(s: str) -> str:
    """Quote a string like repr() does for printable text. Only ASCII control characters are escaped,
    so the result is identical in every target language (and surrogates, which cannot be printed)."""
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
        elif 0xD800 <= ord(ch) <= 0xDFFF:
            out.append(f"\\u{ord(ch):04x}")
        else:
            out.append(ch)
    out.append(q)
    return "".join(out)


def _int_of_string(s: str, loc: Loc) -> int:
    if not _INT_RE.fullmatch(s):
        raise _ActionError(f"parse_int: invalid integer {_py_repr(s)}", loc)
    if len(s) <= 20:
        v = int(s)
    else:
        # More than 19 digits after the zeros are out of range. (int() would take quadratic time for them, and
        # raises a ValueError for more than sys.get_int_max_str_digits(), zeros included)
        digits = s.lstrip("-0")
        v = 2**64 if len(digits) > 19 else int(digits or "0")
        if s[0] == "-":
            v = -v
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
    """A lexer. Those of all configurations are merged: they differ in the start state."""

    byte_class: bytes
    # Next state by state * number of classes + class. State 0 is dead
    trans: "_array.array[int]"
    # Of each state, 0: not accepting, 1: skip, else the terminal
    accept: tuple[int, ...]
    convert: dict[int, _Converter]
    start: int
    # Transitions of a state by byte, _NO_ROW until the lexer first comes to it (see _lex_row)
    rows: list[tuple[int, ...]]


def _arrays(s: str) -> "list[_array.array[int]]":
    """Decode tables: base64 of zlib-compressed bytes. Each table is 32 bits, length << 3 | signed << 2 |
    log2(bytes of a number), then its numbers in multiples of 4 bytes, all little-endian."""
    b = _zlib.decompress(_binascii.a2b_base64(s))
    out: list[_array.array[int]] = []
    at = 0
    while at < len(b):
        head = int.from_bytes(b[at : at + 4], "little")
        size = (head >> 3) << (head & 3)
        a: _array.array[int] = _array.array("BHI?bhi"[head & 7])
        a.frombytes(b[at + 4 : at + 4 + size])
        if _sys.byteorder == "big":
            a.byteswap()
        out.append(a)
        at += 4 + (size + 3 & ~3)
    return out


_NO_ROW: tuple[int, ...] = (-1,) * 256


def _load_lexers(data: str, convert: dict[int, _Converter]) -> tuple[_LexTables, ...]:
    """The lexers of all configurations: the class of each byte, the transitions, the accept codes, the start states."""
    classes, trans, accept, starts = _arrays(data)
    rows = [_NO_ROW] * len(accept)
    return tuple(_LexTables(bytes(classes.tolist()), trans, tuple(accept), convert, start, rows) for start in starts)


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


def _lex_row(t: _LexTables, state: int) -> None:
    """Make the transitions of a state by byte. (Two threads may do this at once, with equal results.)"""
    n = len(t.trans) // len(t.accept)
    t.rows[state] = tuple(map(t.trans[state * n : (state + 1) * n].__getitem__, t.byte_class))


class _Far:
    """What lexing remembers. Matching the longest token may look far ahead for nothing: a comment that is never
    closed is known to be none only at the end of the input. So that the next one does not do the same again,
    what such a scan came through (every 32 bytes, a position and state after which no token ended) is
    remembered, and a scan that comes there stops. So lexing is linear (Reps, "Maximal-munch tokenization in
    linear time")."""

    __slots__ = ("seen", "end")

    def __init__(self) -> None:
        # Pairs of position and state, as position * number of states + state
        self.seen: set[int] = set()
        # Up to where
        self.end = 0

    def match(self, t: _LexTables, data: bytes, start: int) -> tuple[int, int]:
        """The longest match from start on, as in _lex_py: its end (start: none) and accept code. Uses
        and extends what is remembered."""
        rows, accept, seen = t.rows, t.accept, self.seen
        states = len(accept)
        state = last_state = t.start
        i = last = start
        acc = 0
        n = len(data)
        while i < n:
            nxt = rows[state][data[i]]
            if nxt <= 0:
                if nxt:
                    _lex_row(t, state)
                    continue
                break
            state = nxt
            i += 1
            a = accept[state]
            if a:
                last = i
                last_state = state
                acc = a
            elif not i & 31 and i * states + state in seen:
                break
        if i - last > 64:
            state = last_state
            for j in range(last + 1, i):
                state = rows[state][data[j - 1]]
                if j & 31 == 0:
                    seen.add(j * states + state)
            self.end = max(self.end, i)
        return last, acc


def _lex(t: _LexTables, text: str, externs: object) -> _abc.Iterator[Token]:
    """The tokens of text, read on demand. The last token is EOF."""
    if _SPEEDUPS is not None:
        return _t.cast(_abc.Iterator[Token], _SPEEDUPS.lexer(t, text, externs))
    return _lex_py(t, text, externs)


def _encode(text: str) -> tuple[bytes, bytes]:
    """The UTF-8 bytes the lexer matches, and those the text of tokens is taken from. They differ where text
    has a surrogate, which UTF-8 cannot encode (undecodable bytes read with errors="surrogateescape"): to
    the lexer it is U+FFFD, which also takes three bytes, and tokens keep it."""
    try:
        data = text.encode("utf-8")
        return data, data
    except UnicodeEncodeError:
        return _re.sub(r"[\ud800-\udfff]", "\ufffd", text).encode("utf-8"), text.encode("utf-8", "surrogatepass")


def _bad_char(raw: bytes, i: int) -> tuple[str, int]:
    """The character at raw[i], where no token starts, and how many bytes to skip.
    (After a token that ends inside a character, the rest of it is skipped byte by byte, as U+FFFD.)"""
    b = raw[i]
    if 0x80 <= b < 0xC0:
        return "\ufffd", 1
    width = 1 if b < 0x80 else 2 if b < 0xE0 else 3 if b < 0xF0 else 4
    return raw[i : i + width].decode("utf-8", "surrogatepass"), width


def _lex_py(t: _LexTables, text: str, externs: object) -> _abc.Iterator[Token]:
    data, raw = _encode(text)
    n = len(data)
    rows, accept = t.rows, t.accept
    advance = _advance_ascii if data.isascii() else _advance
    pos = START_POS
    far = None
    far_end = 0
    while pos.offset < n:
        start = pos.offset
        state = t.start
        # (Where something is remembered, only _Far scans)
        i = start if start >= far_end else n + 99
        last = start
        last_acc = 0
        while i < n:
            nxt = rows[state][data[i]]
            if nxt <= 0:
                if nxt:
                    # No row yet
                    _lex_row(t, state)
                    continue
                break
            state = nxt
            i += 1
            a = accept[state]
            if a:
                last = i
                last_acc = a
        if i - last > 64:
            if far is None:
                far = _Far()
            last, last_acc = far.match(t, data, start)
            far_end = far.end
        if last == start:
            # Lexical error: skip one character and hand an error token to the parser
            ch, width = _bad_char(raw, start)
            end = _advance(data, pos, width)
            loc = Loc(pos, end)
            info = SyntaxErrorInfo(loc, f"unexpected character {_py_repr(ch)}", FrozenList(), _py_repr(ch))
            yield Token(1, info, loc, ch)
            pos = end
            continue
        end = advance(data, pos, last - start)
        if last_acc > 1:
            lexeme = raw[start : end.offset].decode("utf-8", "surrogatepass")
            loc = Loc(pos, end)
            conv = t.convert.get(last_acc)
            try:
                try:
                    value = lexeme if conv is _conv_str else conv(lexeme, loc, externs) if conv is not None else None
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


def _conv_str(s: str, loc: Loc, x: object) -> object:
    """The conversion of tokens whose value is their text."""
    return s


def _conv_int(s: str, loc: Loc, x: object) -> object:
    """The conversion of tokens whose value is an integer."""
    return _int_of_string(s, loc)


# ---------------- Parsing (checkpoint style) ----------------

_ActionFn = _abc.Callable[[list[_t.Any], list[Loc], Loc, _t.Any], object]


class _Shared(_t.NamedTuple):
    """What the parse tables of all configurations share. Rows and records are numbered."""

    # Rows of the action table: row r has the columns act_defaults[act_default_ptr[r] : act_default_ptr[r + 1]],
    # whose action is the state's most frequent reduction, and act_cols[act_ptr[r] : act_ptr[r + 1]] with
    # the codes at the same places
    act_default_ptr: "_array.array[int]"
    act_defaults: "_array.array[int]"
    act_ptr: "_array.array[int]"
    act_cols: "_array.array[int]"
    act_codes: "_array.array[int]"
    # Rows of the goto table
    goto_ptr: "_array.array[int]"
    goto_cols: "_array.array[int]"
    goto_codes: "_array.array[int]"
    # The kernel items of kernel k: (production, dot) pairs kernel_ptr[k] .. kernel_ptr[k + 1] - 1
    kernel_ptr: "_array.array[int]"
    kernel_items: "_array.array[int]"
    # Records for syntax error messages (see _syntax_error): where the list of the categories that a state
    # expects starts in cats, what was just read (an index into strs), +close / -close for bracket states
    err_expects: "_array.array[int]"
    err_ctx: "_array.array[int]"
    err_bracket: "_array.array[int]"
    # Categories: the number of the name in cat_names, the number of terminals, the terminals. A list of
    # them: its length, then where each starts in cats. The names are indexes into strs
    cats: "_array.array[int]"
    cat_names: "_array.array[int]"


class _ParseTables(_t.NamedTuple):
    # The rows of the states, _PENDING until a parse first comes to the state (see _fill). The parsing
    # loops read them directly, everything else calls _row and _goto_row.
    # >= 0: shift target, -1: accept, <= -2: reduce (production = -code - 2)
    action: list[dict[int, int]]
    goto: list[dict[int, int]]
    shared: _Shared
    # Of each state: the numbers of its rows, its most frequent reduction, its kernel and its error record
    act_row: "_array.array[int]"
    act_default: "_array.array[int]"
    # The states from this one on only reduce, by act_default, so the parser does it before it reads the
    # next token
    reducing: int
    goto_row: "_array.array[int]"
    kernel: "_array.array[int]"
    error: "_array.array[int]"
    # GLR (empty unless #[glr]): actions besides the one in `action`, by (state, terminal)
    extra: dict[tuple[int, int], tuple[int, ...]]
    strs: tuple[str, ...]
    # (lhs, rhs length, action)
    prods: tuple[tuple[int, int, _ActionFn], ...]
    term_names: tuple[str, ...]
    # (lhs name, rhs symbol names) of each production
    prod_syms: tuple[tuple[str, tuple[str, ...]], ...]
    # GLR: #[prefer] of each production; display name of each nonterminal
    prefer: tuple[bool, ...]
    nt_names: tuple[str, ...]
    # #[repair] (empty unless declared): for each terminal, -1 if a repair never inserts it, -2 if it
    # is inserted without a value, else the production computing its value (#[missing]); and the
    # nonterminals a repair may insert, with the production computing their value
    repair_terms: tuple[int, ...]
    repair_nts: tuple[tuple[int, int], ...]


_PENDING: dict[int, int] = {}


def _fill(t: _ParseTables, s: int) -> None:
    """Make the rows of state s. (Two threads may do this at once, with equal results. Whoever finds the
    action row also finds the goto row, which is stored first.)"""
    sh = t.shared
    r = t.goto_row[s]
    i, j = sh.goto_ptr[r], sh.goto_ptr[r + 1]
    t.goto[s] = dict(zip(sh.goto_cols[i:j], sh.goto_codes[i:j]))
    r = t.act_row[s]
    row = dict.fromkeys(sh.act_defaults[sh.act_default_ptr[r] : sh.act_default_ptr[r + 1]], -t.act_default[s] - 2)
    i, j = sh.act_ptr[r], sh.act_ptr[r + 1]
    row.update(zip(sh.act_cols[i:j], sh.act_codes[i:j]))
    t.action[s] = row


def _row(t: _ParseTables, s: int) -> dict[int, int]:
    """The actions of state s."""
    if t.action[s] is _PENDING:
        _fill(t, s)
    return t.action[s]


def _goto_row(t: _ParseTables, s: int) -> dict[int, int]:
    """The gotos of state s."""
    if t.goto[s] is _PENDING:
        _fill(t, s)
    return t.goto[s]


def _items(t: _ParseTables, s: int) -> list[tuple[int, int]]:
    """The kernel items of state s: (production, dot)."""
    k, sh = t.kernel[s], t.shared
    it = iter(sh.kernel_items[2 * sh.kernel_ptr[k] : 2 * sh.kernel_ptr[k + 1]])
    return list(zip(it, it))


def _symbol(t: _ParseTables, s: int) -> str:
    """The symbol state s is entered on, "" for a start state."""
    return next((t.prod_syms[p][1][dot - 1] for p, dot in _items(t, s) if dot), "")


def _context(t: _ParseTables, s: int) -> str:
    """For syntax errors in state s: what was just read."""
    return t.strs[t.shared.err_ctx[t.error[s]]]


def _categories(t: _ParseTables, s: int) -> list[tuple[str, list[int]]]:
    """For syntax errors in state s: the names and the terminals of the categories it expects."""
    sh = t.shared
    cats, i = sh.cats, sh.err_expects[t.error[s]]
    return [(t.strs[sh.cat_names[cats[c]]], list(cats[c + 2 : c + 2 + cats[c + 1]])) for c in cats[i + 1 : i + 1 + cats[i]]]


def _load_prod_syms(data: str, strs: tuple[str, ...]) -> tuple[tuple[str, tuple[str, ...]], ...]:
    """The symbol names of the productions: the lengths of the right-hand sides, the left-hand sides and
    the right-hand sides, as indexes into strs."""
    lens, lhs, rhs = _arrays(data)
    syms = iter([strs[k] for k in rhs])
    return tuple((strs[k], tuple([next(syms) for _ in range(n)])) for k, n in zip(lhs, lens))


def _load_shared(data: str) -> _Shared:
    return _Shared(*_arrays(data))


def _load_tables(
    data: str,
    reducing: int,
    shared: _Shared,
    strs: tuple[str, ...],
    prods: tuple[tuple[int, int, _ActionFn], ...],
    term_names: tuple[str, ...],
    prod_syms: tuple[tuple[str, tuple[str, ...]], ...],
    prefer: tuple[bool, ...],
    nt_names: tuple[str, ...],
    repair_terms: tuple[int, ...],
    repair_nts: tuple[tuple[int, int], ...],
) -> _ParseTables:
    """The tables of a configuration."""
    act_row, act_default, goto_row, kernel, error, more = _arrays(data)
    # Groups of a state, a terminal, the number of codes and the codes
    extra: dict[tuple[int, int], tuple[int, ...]] = {}
    i = 0
    while i < len(more):
        n = more[i + 2]
        extra[(more[i], more[i + 1])] = tuple(more[i + 3 : i + 3 + n])
        i += 3 + n
    return _ParseTables(
        [_PENDING] * len(act_row),
        [_PENDING] * len(act_row),
        shared,
        act_row,
        act_default,
        reducing,
        goto_row,
        kernel,
        error,
        extra,
        strs,
        prods,
        term_names,
        prod_syms,
        prefer,
        nt_names,
        repair_terms,
        repair_nts,
    )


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
        """Names of the terminals that are acceptable now (excluding error)."""
        return [self._tables.term_names[k] for k in _expected(self)]

    def acceptable(self, kind: int) -> bool:
        """Whether feeding terminal kind next leads to at least one shift (or accept). True also if that is
        not known after 1000 reductions."""
        return _feed(self._tables, self._top, kind) is not None

    def top(self) -> Element | None:
        """Top of the stack, or None if the stack holds only the start state."""
        f = self._top
        if f.below is None:
            return None
        return Element(f.state, _symbol(self._tables, f.state), f.value, f.loc)

    def pop(self) -> "Env | None":
        """This state with the top stack entry removed, or None if the stack holds only the start state."""
        below = self._top.below
        if below is None:
            return None
        return Env(self._tables, below, self._lookahead, self._externs, self._err_shifts, self._errors)

    def stack(self) -> list[Element]:
        """Stack entries from bottom to top (the start state is not included)."""
        out: list[Element] = []
        f = self._top
        while f.below is not None:
            out.append(Element(f.state, _symbol(self._tables, f.state), f.value, f.loc))
            f = f.below
        out.reverse()
        return out

    def items(self, state: int | None = None) -> list[Item]:
        """Kernel LR(0) items of a state (the current state by default)."""
        t = self._tables
        out = []
        for p, dot in _items(t, self._top.state if state is None else state):
            lhs, rhs = t.prod_syms[p]
            out.append(Item(p, dot, lhs, rhs))
        return out

    def production(self, production: int) -> Item:
        """A production as a completed item (the dot at the end), e.g. that of AboutToReduce."""
        lhs, rhs = self._tables.prod_syms[production]
        return Item(production, len(rhs), lhs, rhs)


class Checkpoint:
    __slots__ = ()


@_dc.dataclass(frozen=True, slots=True)
class InputNeeded(Checkpoint):
    env: Env

    def offer(self, token: Token, watch: "_abc.Container[int] | None" = None) -> Checkpoint:
        """Feed the next token. With ``watch`` (production numbers), the parser stops at
        AboutToReduce only for those productions and performs other reductions on its own."""
        e = self.env
        token = _known(e._tables, token)
        errs = e._errors
        if token.kind == 1:
            # An error token from the lexer has already been diagnosed: record it as is
            errs = (_token_error(e._tables, token), errs)
        env = Env(e._tables, e._top, token, e._externs, e._err_shifts, errs)
        return _decide(env) if watch is None else _decide_watching(env, watch)


@_dc.dataclass(frozen=True, slots=True)
class Shifting(Checkpoint):
    before: Env
    after: Env

    def resume(self, watch: "_abc.Container[int] | None" = None) -> Checkpoint:
        """Continue; ``watch`` as for InputNeeded.offer."""
        return _decide(self.after) if watch is None else _decide_watching(self.after, watch)


@_dc.dataclass(frozen=True, slots=True)
class AboutToReduce(Checkpoint):
    env: Env
    production: int

    def resume(self, watch: "_abc.Container[int] | None" = None) -> Checkpoint:
        """Perform the reduction and continue; ``watch`` as for InputNeeded.offer."""
        try:
            env = _reduce(self.env, self.production)
            return _decide(env) if watch is None else _decide_watching(env, watch)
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


def _known(t: _ParseTables, tok: Token) -> Token:
    """The token, or an error token if its kind is none of the grammar's (a lexer of the user's own can make
    one). The tables have no actions for such a kind."""
    if 0 <= tok.kind < len(t.term_names):
        return tok
    info = SyntaxErrorInfo(tok.loc, f"unknown token kind {tok.kind}", FrozenList(), _py_repr(tok.text))
    return Token(1, info, tok.loc, tok.text)


def _decide(env: Env) -> Checkpoint:
    la = env._lookahead
    t = env._tables
    # Right after a recovery the token is read first: if the action fails, that token is discarded, so
    # recovery comes to an end
    if env._top.state >= t.reducing and (la is not None or env._err_shifts < _ERR_SHIFTS):
        return AboutToReduce(env, t.act_default[env._top.state])
    if la is None:
        return InputNeeded(env)
    code = _row(t, env._top.state).get(la.kind)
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
        row = _row(t, top.state)
        code = row.get(1)
        if code is not None and code >= 0:
            break
        red = _only_reduction(row) if not popped else None
        if red is not None:
            # Default reduction: the state can only reduce, so finish that phrase instead of discarding it
            try:
                top = _reduce(Env(e._tables, top, e._lookahead, e._externs, e._err_shifts, e._errors), red)._top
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


def _decide_watching(env: Env, watch: "_abc.Container[int]") -> Checkpoint:
    """_decide, after performing the reductions of productions not in watch."""
    la = env._lookahead
    if la is None and env._err_shifts == _ERR_SHIFTS:
        return InputNeeded(env)
    t = env._tables
    kind = -1 if la is None else la.kind
    top = env._top
    if _SPEEDUPS is not None:
        top, p, err = _SPEEDUPS.reduce_unwatched(t, top, kind, watch, env._externs)
    else:
        err = None
        while True:
            if top.state >= t.reducing:
                p = t.act_default[top.state]
            else:
                code = _row(t, top.state).get(kind)
                if code is None or code >= -1:
                    break
                p = -code - 2
            if p in watch:
                break
            try:
                top = _reduce_frame(t, top, p, env._externs)
            except _ActionError as e:
                err = e
                break
    if err is not None:
        env = Env(t, top, la, env._externs, env._err_shifts, env._errors)
        info = SyntaxErrorInfo(err.loc, err.message, FrozenList(), "")
        return HandlingError(env, info, info, t.prods[p][1], False)
    if top is not env._top:
        env = Env(t, top, la, env._externs, env._err_shifts, env._errors)
    return _decide(env)


def _reduce(env: Env, prod: int) -> Env:
    # Built directly: dataclasses.replace costs several times as much on this hot path
    return Env(env._tables, _reduce_frame(env._tables, env._top, prod, env._externs), env._lookahead, env._externs,
               env._err_shifts, env._errors)


def _reduce_frame(t: _ParseTables, f: _Frame, prod: int, externs: object) -> _Frame:
    lhs, n, fn = t.prods[prod]
    if fn is _m_first and n == 1:
        # The production renames its one symbol: the value and location stay
        below = f.below
        assert below is not None
        return _Frame(_goto_row(t, below.state)[lhs], f.value, f.loc, below)
    vals: list[_t.Any] = [None] * n
    locs: list[Loc] = [NO_LOC] * n
    for i in range(n - 1, -1, -1):
        vals[i] = f.value
        locs[i] = f.loc
        assert f.below is not None
        f = f.below
    loc = Loc(locs[0].start, locs[-1].end) if n else Loc(f.loc.end, f.loc.end)
    try:
        value = fn(vals, locs, loc, externs)
    except ActionError as e:
        raise _ActionError(e.message, loc) from None
    return _Frame(_goto_row(t, f.state)[lhs], value, loc, f)


# The reductions one terminal may cause when it is only tried. With more, it counts as taken: an error
# must not cost a walk down a stack as deep as the input is long for each terminal.
_TRIAL_STEPS = 1000


def _feed(t: _ParseTables, top: _Frame, kind: int) -> "_Frame | None":
    """Run the reductions terminal kind causes, at most _TRIAL_STEPS, and shift it, on states only (no
    values). None if kind is an error there. Accepting returns the frame unchanged."""
    steps = 0
    while True:
        code = _row(t, top.state).get(kind)
        if code is None:
            return None
        if code == -1:
            return top
        if code >= 0:
            return _Frame(code, None, top.loc, top)
        if steps == _TRIAL_STEPS:
            return top
        steps += 1
        lhs, n, _ = t.prods[-code - 2]
        f: _Frame | None = top
        for _ in range(n):
            assert f is not None
            f = f.below
        assert f is not None
        top = _Frame(_goto_row(t, f.state)[lhs], None, f.loc, f)


def _expected(env: Env) -> list[int]:
    """The terminals of the state's row that the parser would take with this stack, but for error: a
    lookahead of a reduction may be an error after it, since a state serves several contexts."""
    t = env._tables
    return [k for k in sorted(_row(t, env._top.state)) if k != 1 and _feed(t, env._top, k) is not None]


# With more alternatives than this, a message does not name what is expected
_MAX_ALTERNATIVES = 8


def _describe(t: _ParseTables, at: list[int], kinds: list[int]) -> tuple[str, bool]:
    """What a message says that the states at expect, whose terminals are kinds ("": nothing), and whether that
    is a single category. A category stands for its terminals only if all of them are in kinds."""
    names: list[str] = []
    rest = set(kinds)
    for name, terms in [c for s in at for c in _categories(t, s)]:
        if all(k in kinds for k in terms) and not rest.isdisjoint(terms):
            rest.difference_update(terms)
            if name not in names:
                names.append(name)
    single = len(names) == 1 and not rest
    names += [t.term_names[k] for k in sorted(rest)]
    if not names or len(names) > _MAX_ALTERNATIVES:
        return "", False
    return (", ".join(names[:-1]) + " or " if names[1:] else "") + names[-1], single


def _syntax_error(env: Env) -> SyntaxErrorInfo:
    la = env._lookahead
    assert la is not None
    t = env._tables
    s = env._top.state
    found = "end of input" if la.kind == 0 else t.term_names[la.kind]
    kinds = _expected(env)
    # Tokens whose insertion would let the parser take the lookahead
    fits = []
    for k in kinds:
        if k > 1:
            f = _feed(t, env._top, k)
            if f is not None and _feed(t, f, la.kind) is not None:
                fits.append(k)
    desc, single = _describe(t, [s], kinds)
    ctx = _context(t, s)
    msg = ""
    if not single:
        if len(fits) == 1:
            where = "at end of input" if la.kind == 0 else "before " + found
            msg = f"expected {t.term_names[fits[0]]} {where}"
    if not msg:
        msg = f"expected {desc}{ctx}, found {found}" if desc else f"unexpected {found}{ctx}"
    # The innermost unclosed bracket, if inserting its closing bracket would fix the error
    pending: list[int] = []
    fr: _Frame | None = env._top
    while fr is not None and fr.below is not None:
        b = t.shared.err_bracket[t.error[fr.state]]
        if b < 0:
            pending.append(-b)
        elif b > 0:
            if not pending:
                if b in fits:
                    p = fr.loc.start
                    msg += f"; {_symbol(t, fr.state)} at {p.line}:{p.col} has no matching {t.term_names[b]}"
                break
            if pending.pop() != b:
                break
        fr = fr.below
    return SyntaxErrorInfo(la.loc, msg, FrozenList([t.term_names[k] for k in kinds]), found)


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
    reducing, act_default = tables.reducing, tables.act_default
    # The next token, once it is read
    tok: Token | None = None
    kind = -1
    while True:
        if state >= reducing:
            lhs, n, fn = prods[act_default[state]]
        else:
            if tok is None:
                tok = next(it, None)
                if tok is None:
                    raise _Unreachable()
                kind = tok.kind
                if kind == 1:
                    return False, InputNeeded(_env_of(tables, states, values, locs, None, externs)), tok
            code = action[state].get(kind)
            if code is None:
                # The row may have been _PENDING, even if another thread has made it since
                code = _row(tables, state).get(kind)
                if code is None:
                    seen = _known(tables, tok)
                    if seen is not tok:
                        return False, InputNeeded(_env_of(tables, states, values, locs, None, externs)), seen
                    return False, _decide(_env_of(tables, states, values, locs, tok, externs)), None
            if code >= 0:
                state = code
                push_s(code)
                push_v(tok.value)
                push_l(tok.loc)
                tok = None
                continue
            if code == -1:
                return True, values[-1], None
            lhs, n, fn = prods[-code - 2]
        if fn is _m_first and n == 1:
            # The production renames its one symbol: the value and location stay
            state = goto[states[-2]][lhs]
            states[-1] = state
            continue
        if n:
            sts = states[-n:]
            vals = values[-n:]
            ls = locs[-n:]
            loc = ls[0] if n == 1 else Loc(ls[0].start, ls[-1].end)
            del states[-n:], values[-n:], locs[-n:]
        else:
            sts = []
            vals = []
            ls = []
            end = locs[-1].end
            loc = Loc(end, end)
            if goto[state] is _PENDING:
                # The state only reduces: nothing has looked at its action row
                _fill(tables, state)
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


def _env_of(t: _ParseTables, states: list[int], values: list[_t.Any], locs: list[Loc], la: Token | None, externs: object) -> Env:
    """The persistent Env of a mutable stack."""
    f: _Frame | None = None
    for s, v, l in zip(states, values, locs):
        f = _Frame(s, v, l, f)
    assert f is not None
    return Env(t, f, la, externs)


def _run(tables: _ParseTables, state: int, tokens: _abc.Iterable[Token], externs: object) -> object:
    """Parse without recovery: raise ParseError on the first error."""
    ok, r, tok = _fast(tables, state, iter(tokens), externs) if _SPEEDUPS is None else _SPEEDUPS.parse(tables, state, iter(tokens), externs)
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
    ok, r, tok = _fast(tables, state, it, externs) if _SPEEDUPS is None else _SPEEDUPS.parse(tables, state, it, externs)
    if ok:
        return ParseResult(r, FrozenList(), True)
    assert isinstance(r, Checkpoint)
    cp: Checkpoint = r
    if tok is not None:
        assert isinstance(cp, InputNeeded)
        cp = cp.offer(tok)
    # Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
    pending: list[Token | _Insert] = []
    buf: list[Token] = []
    # The token after a repair is not repaired again: an action may fail there, and the parser would
    # find the same repair for ever. So this counts the tokens offered since the last repair.
    since = 2
    while True:
        if isinstance(cp, InputNeeded):
            if not pending:
                since += 1
            nxt = pending.pop(0) if pending else buf.pop(0) if buf else next(it)
            if isinstance(nxt, _Insert):
                e = cp.env
                fr = _Frame(_goto_row(tables, e._top.state)[nxt.nt], nxt.value, nxt.loc, e._top)
                cp = _decide(_dc.replace(e, _top=fr))
            else:
                cp = cp.offer(nxt)
        elif isinstance(cp, HandlingError) and tables.repair_terms and not cp._consume and since >= 2 and not pending and _unfit(cp.env):
            rep = _try_repair(cp, pending, buf, it)
            if rep is not None:
                since = 0
            cp = rep if rep is not None else cp.resume()
        elif isinstance(cp, (Shifting, AboutToReduce, HandlingError)):
            cp = cp.resume()
        elif isinstance(cp, Accepted):
            return ParseResult(cp.value, cp.errors, True)
        elif isinstance(cp, Rejected):
            return ParseResult(None, cp.errors, False)
        else:
            raise _Unreachable()


# ---------------- Repairs (#[repair]) ----------------
#
# At a syntax error, before yacc-style recovery, look for the cheapest edit at the error point: delete
# some of the next tokens, then insert symbols, so that the next _REPAIR_CHECK tokens are shifted (or the
# input is accepted). Costs 1 to _REPAIR_COST are tried in turn, and for each the number of deletions
# from 0 up; insertions are enumerated depth-first in symbol order (nonterminals with #[missing] first, as
# they stand for whole phrases, then terminals, each by number). Each simulated step costs one unit of _REPAIR_BUDGET, so every language stops at the
# same point and finds the same repair.

_REPAIR_COST = 3
_REPAIR_CHECK = 3
_REPAIR_BUDGET = 4000


class _Insert(_t.NamedTuple):
    """A nonterminal a repair inserts: pushed onto the stack with its #[missing] value."""

    nt: int
    value: object
    loc: Loc


def _repair_step(t: _ParseTables, top: _Frame, kind: int) -> "tuple[int, _Frame]":
    """Feed a terminal on states only: (0, frame) after a shift, (1, frame) on accept, (2, frame) on an error."""
    while True:
        code = _row(t, top.state).get(kind)
        if code is None:
            return 2, top
        if code == -1:
            return 1, top
        if code >= 0:
            return 0, _Frame(code, None, top.loc, top)
        lhs, n, _ = t.prods[-code - 2]
        f: _Frame | None = top
        for _ in range(n):
            assert f is not None
            f = f.below
        assert f is not None
        top = _Frame(_goto_row(t, f.state)[lhs], None, f.loc, f)


def _repair_search(t: _ParseTables, top: _Frame, toks: list[Token]) -> "tuple[int, list[int]] | None":
    """The repair at the error: (number of tokens deleted, symbols inserted: a terminal k as k, a
    nonterminal n as -n - 1), or None. toks are the erroneous token and the ones after it."""
    cands = [-n - 1 for n, _ in t.repair_nts] + [k for k in range(2, len(t.repair_terms)) if t.repair_terms[k] != -1]
    budget = _REPAIR_BUDGET

    def check(fr: _Frame, d: int) -> bool:
        nonlocal budget
        for tok in toks[d : d + _REPAIR_CHECK]:
            budget -= 1
            st, fr = _repair_step(t, fr, tok.kind)
            if st == 2:
                return False
            if st == 1:
                return True
        return True

    def dfs(fr: _Frame, n: int, seq: list[int], d: int) -> "list[int] | None":
        nonlocal budget
        if n == 0:
            return seq if check(fr, d) else None
        for c in cands:
            if budget <= 0:
                return None
            budget -= 1
            if c >= 0:
                st, nf = _repair_step(t, fr, c)
                if st != 0:
                    continue
            else:
                to = _goto_row(t, fr.state).get(-c - 1)
                if to is None:
                    continue
                nf = _Frame(to, None, fr.loc, fr)
            r = dfs(nf, n - 1, seq + [c], d)
            if r is not None:
                return r
        return None

    for cost in range(1, _REPAIR_COST + 1):
        for d in range(cost + 1):
            if d > 0 and (d >= len(toks) or toks[d - 1].kind == 0):
                break
            r = dfs(top, cost - d, [], d)
            if r is not None:
                return d, r
            if budget <= 0:
                return None
    return None


def _unfit(env: Env) -> bool:
    """Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
    input repairs."""
    la, s = env._lookahead, env._top.state
    return la is not None and s < env._tables.reducing and la.kind not in _row(env._tables, s)


def _try_repair(h: HandlingError, pending: "list[Token | _Insert]", buf: list[Token], it: _abc.Iterator[Token]) -> Checkpoint | None:
    """Repair the error of h if possible: record it, drop the deleted tokens (the lookahead and the
    first ones of buf, which holds tokens read ahead) and queue the inserted symbols in pending.
    None if there is no repair (then yacc-style recovery takes over).
    The tokens looked at end at the end of input or before a lexer error token."""
    e = h.env
    t = e._tables
    la = e._lookahead
    assert la is not None
    toks = [la]
    while len(toks) < _REPAIR_COST + _REPAIR_CHECK and toks[-1].kind != 0:
        k = len(toks) - 1
        if k == len(buf):
            buf.append(_known(t, next(it)))
        if buf[k].kind == 1:
            break
        toks.append(buf[k])
    found = _repair_search(t, e._top, toks)
    if found is None:
        return None
    d, seq = found
    at = toks[d].loc.start
    loc = Loc(at, at)
    inserted: list[Token | _Insert] = []
    try:
        for c in seq:
            if c >= 0:
                code = t.repair_terms[c]
                v = None if code == -2 else t.prods[code][2]([], [], loc, e._externs)
                inserted.append(Token(c, v, loc, ""))
            else:
                p = next(p for n, p in t.repair_nts if n == -c - 1)
                inserted.append(_Insert(-c - 1, t.prods[p][2]([], [], loc, e._externs), loc))
    except ActionError:
        return None
    names = [t.term_names[c] if c >= 0 else t.nt_names[-c - 1] for c in seq]
    deleted = [t.term_names[tok.kind] if tok.kind != 0 else "end of input" for tok in toks[:d]]
    if not deleted:
        how = "inserting " + " ".join(names)
    elif not names:
        how = "deleting " + " ".join(deleted)
    else:
        how = "replacing " + " ".join(deleted) + " with " + " ".join(names)
    errors = e._errors
    if h.error is not None:
        errors = (_dc.replace(h.error, message=f"{h.error.message} (repaired by {how})"), errors)
    # The deleted tokens: the lookahead and the first d - 1 read-ahead tokens
    if d > 0:
        del buf[: d - 1]
    else:
        buf.insert(0, la)
    pending.extend(inserted)
    return InputNeeded(_dc.replace(e, _lookahead=None, _errors=errors))


# ---------------- GLR ----------------
#
# A graph-structured stack (GSS): a node per (position, state), an edge per stack entry. Reductions are
# recorded as derivations on edges and evaluated once the parse is complete, so that a reading that
# turns out to be ambiguous can be resolved (#[prefer]) before any action runs. Actions are pure, so
# evaluating them late gives the same values as an LR parser would.
# Every language runs exactly this algorithm, so results and errors are identical.
#
# Edges are numbered in the order they are made. A path of edges for a reduction is found once, by its
# newest edge: when the node on top of it is made, or else when that edge is. So the time is about
# proportional to the number of reductions, that is, of readings of parts of the input.

# The work of the parser is limited: it makes at most this many reductions for each token it has
# read, and for _GLR_TOKENS more. (C++ takes about 10 per token.)
_GLR_LIMIT = 200
_GLR_TOKENS = 1000


class _GNode:
    __slots__ = ("state", "end", "at", "edges", "tos")

    def __init__(self, state: int, end: Pos, at: int) -> None:
        self.state = state
        # End of the input read when the node was reached (where empty right-hand sides are)
        self.end = end
        # The number of that token
        self.at = at
        self.edges: list[_GEdge] = []
        # Once there are many edges: by the id of the node they lead to
        self.tos: dict[int, _GEdge] | None = None

    def edge_to(self, to: "_GNode") -> "_GEdge | None":
        """The edge to a node, of a node whose edges were all made at this token."""
        if len(self.edges) < 8:
            for e in self.edges:
                if e.to is to:
                    return e
            return None
        if self.tos is None:
            self.tos = {id(e.to): e for e in self.edges}
        return self.tos.get(id(to))


class _GDeriv(_t.NamedTuple):
    prod: int
    kids: "tuple[_GEdge, ...]"
    # End position of the node the derivation starts from
    end: Pos


class _GEdge:
    __slots__ = ("num", "state", "to", "leaf", "derivs", "score", "best", "ties", "done", "value", "loc")

    def __init__(self, num: int, above: _GNode, to: _GNode, leaf: Token | None, derivs: list[_GDeriv]) -> None:
        self.num = num
        # The state of the node it is an edge of (not the node, which would be a reference cycle)
        self.state = above.state
        self.to = to
        above.edges.append(self)
        if above.tos is not None:
            above.tos[id(to)] = self
        self.leaf = leaf
        self.derivs = derivs
        # Number of #[prefer] productions in the best reading (-1: not computed yet)
        self.score = -1
        self.done = False
        # Set when the score is: the first of the best readings, and how many there are
        self.best: _GDeriv
        self.ties: int
        # Set when it is done
        self.value: object
        self.loc: Loc


class _GWork:
    """Reductions so far, and how many there may be."""

    __slots__ = ("done", "max")

    def __init__(self) -> None:
        self.done = 0
        self.max = 0


class _GlrFail(Exception):
    def __init__(self, info: SyntaxErrorInfo) -> None:
        super().__init__(info.message)
        self.info = info


def _glr_actions(t: _ParseTables, state: int, kind: int) -> tuple[int, ...]:
    code = _row(t, state).get(kind)
    if code is None:
        return ()
    return (code,) + t.extra.get((state, kind), ())


def _glr_paths(n: _GNode, k: int, via: _GEdge | None, bound: int, empty: list[_GEdge], work: _GWork) -> list[tuple[_GNode, tuple[_GEdge, ...]]]:
    """Every path of k edges with numbers below bound down from n, in edge order, with the node it ends at
    and its edges left to right. With via, only the paths through that edge. empty: the edges made at
    this token that lead to a node of this token (readings of nothing)."""
    out: list[tuple[_GNode, tuple[_GEdge, ...]]]
    if via is None and k < 2:
        # Most reductions
        out = [(e.to, (e,)) for e in n.edges if e.num < bound] if k else [(n, ())]
        work.done += len(out)
        return out
    out = []
    kids: list[_GEdge] = []

    def go(node: _GNode, k: int) -> None:
        if k == 0:
            work.done += 1
            out.append((node, tuple(reversed(kids))))
            return
        if work.done > work.max:
            return
        for e in node.edges:
            if e.num >= bound:
                break
            kids.append(e)
            go(e.to, k - 1)
            kids.pop()

    if via is None:
        go(n, k)
        return out

    # Only an edge made at this token leads to a node that via may start from. (A state has one node
    # for each token.)
    def find(node: _GNode, k: int) -> None:
        if k == 0:
            return
        for e in empty:
            if e.num >= via.num or work.done > work.max:
                break
            if e.state == node.state:
                kids.append(e)
                find(e.to, k - 1)
                kids.pop()
        if via.state == node.state:
            kids.append(via)
            go(via.to, k - 1)
            kids.pop()

    find(n, k)
    return out


def _glr_parse(t: _ParseTables, state: int, tokens: _abc.Iterable[Token], limit: int, externs: object) -> object:
    """Parse with a GSS; raises _GlrFail on a syntax error, an ambiguity or an action error."""
    end = NO_LOC.end
    at = 0
    frontier = [_GNode(state, end, at)]
    num = 0
    work = _GWork()
    for tok in tokens:
        kind = tok.kind
        if kind == 1:
            raise _GlrFail(_token_error(t, tok))
        work.max = (at + 1 + _GLR_TOKENS) * limit if limit > 0 else 1 << 62
        # Reductions, until no node at this position can reduce any more
        live = list(frontier)
        queue: list[tuple[_GNode, int, _GEdge | None, int]] = []
        empty: list[_GEdge] = []
        for n in frontier:
            for code in _glr_actions(t, n.state, kind):
                if code <= -2:
                    queue.append((n, -code - 2, None, num))
        qi = 0
        while qi < len(queue):
            n, p, via, bound = queue[qi]
            qi += 1
            lhs, size, _ = t.prods[p]
            paths = _glr_paths(n, size, via, bound, empty, work)
            if work.done > work.max:
                raise _GlrFail(SyntaxErrorInfo(tok.loc, f"too ambiguous: gave up after {work.max} reductions", FrozenList(), ""))
            for pred, kids in paths:
                s2 = _goto_row(t, pred.state)[lhs]
                d = _GDeriv(p, kids, pred.end)
                m = None
                for x in frontier:
                    if x.state == s2:
                        m = x
                        break
                if m is None:
                    m = _GNode(s2, end, at)
                    e = _GEdge(num, m, pred, None, [d])
                    num += 1
                    if pred.at == at:
                        empty.append(e)
                    frontier.append(m)
                    for code in _glr_actions(t, s2, kind):
                        if code <= -2:
                            queue.append((m, -code - 2, None, num))
                    continue
                old = m.edge_to(pred)
                if old is not None:
                    # Another reading of the same symbol over the same input
                    old.derivs.append(d)
                    continue
                e = _GEdge(num, m, pred, None, [d])
                num += 1
                # Paths through the new edge may allow reductions already done elsewhere: from its
                # node, and from those that readings of nothing lead there from
                for x in frontier if empty else (m,):
                    for code in _glr_actions(t, x.state, kind):
                        if code <= -2 and t.prods[-code - 2][1] > 0:
                            queue.append((x, -code - 2, e, num))
                if pred.at == at:
                    empty.append(e)
        if kind == 0:
            for n in frontier:
                if -1 in _glr_actions(t, n.state, 0):
                    return _glr_eval(t, n.edges[0], externs)
        # Shift
        at += 1
        nxt: list[_GNode] = []
        for n in frontier:
            for code in _glr_actions(t, n.state, kind):
                if code >= 0:
                    m = None
                    for x in nxt:
                        if x.state == code:
                            m = x
                            break
                    if m is None:
                        m = _GNode(code, tok.loc.end, at)
                        nxt.append(m)
                    _GEdge(num, m, n, tok, [])
                    num += 1
        if not nxt:
            raise _GlrFail(_glr_syntax_error(t, frontier, live, tok))
        frontier = nxt
        end = tok.loc.end
    raise _Unreachable()


def _glr_takes(t: _ParseTables, start: list[_GNode], kind: int) -> bool:
    """Whether a stack that ends in one of the nodes start takes terminal kind, as _feed."""
    todo = list(start)
    # The state and the node below of those that reductions added
    seen: set[tuple[int, _GNode]] = set()
    for n in todo:
        for code in _glr_actions(t, n.state, kind):
            if code >= -1:
                return True
            lhs, size, _ = t.prods[-code - 2]
            at = [n]
            for _ in range(size):
                at = list(dict.fromkeys([e.to for x in at for e in x.edges]))
            for to in at:
                s = _goto_row(t, to.state)[lhs]
                if (s, to) in seen:
                    continue
                if len(seen) == _TRIAL_STEPS:
                    return True
                seen.add((s, to))
                m = _GNode(s, NO_LOC.end, 0)
                _GEdge(0, m, to, None, [])
                todo.append(m)
    return False


def _glr_syntax_error(t: _ParseTables, frontier: list[_GNode], live: list[_GNode], tok: Token) -> SyntaxErrorInfo:
    """live: the nodes of the frontier before the reductions that the token caused. What they take is
    expected. What was just read is that of the first stack that died."""
    kind = tok.kind
    if not 0 <= kind < len(t.term_names):
        return _token_error(t, _known(t, tok))
    dead = [n for n in frontier if not _glr_actions(t, n.state, kind)] or frontier
    s = dead[0].state
    found = "end of input" if kind == 0 else t.term_names[kind]
    kinds = [k for k in range(len(t.term_names)) if k != 1 and _glr_takes(t, live, k)]
    desc, _ = _describe(t, [s] + [n.state for n in frontier], kinds)
    ctx = _context(t, s)
    msg = f"expected {desc}{ctx}, found {found}" if desc else f"unexpected {found}{ctx}"
    return SyntaxErrorInfo(tok.loc, msg, FrozenList([t.term_names[k] for k in kinds]), found)


def _glr_span(e: _GEdge) -> Loc:
    """The input an edge covers, following its first reading (for ambiguity reports)."""

    def edge(e: _GEdge, last: bool) -> Pos:
        while True:
            if e.leaf is not None:
                return e.leaf.loc.end if last else e.leaf.loc.start
            d = e.derivs[0]
            if not d.kids:
                return d.end
            e = d.kids[-1] if last else d.kids[0]

    return Loc(edge(e, False), edge(e, True))


def _glr_scores(t: _ParseTables, root: _GEdge) -> None:
    """Find the best readings of every edge below root, and score it by them: the number of #[prefer]
    productions they contain. The highest score is the best."""
    stack: list[tuple[_GEdge, bool]] = [(root, False)]
    while stack:
        e, ready = stack.pop()
        if e.score >= 0:
            continue
        if e.leaf is not None:
            e.score = 0
            continue
        if not ready:
            stack.append((e, True))
            for d in e.derivs:
                for k in d.kids:
                    if k.score < 0:
                        stack.append((k, False))
            continue
        score = -1
        for d in e.derivs:
            s = 1 if t.prefer[d.prod] else 0
            for k in d.kids:
                s += k.score
            if s > score:
                score = s
                e.best = d
                e.ties = 0
            if s == score:
                e.ties += 1
        e.score = score


def _glr_choose(t: _ParseTables, e: _GEdge) -> _GDeriv:
    d = e.best
    if e.ties == 1:
        return d
    name = t.nt_names[t.prods[d.prod][0]]
    raise _GlrFail(SyntaxErrorInfo(_glr_span(e), f"ambiguous input: {e.ties} ways to read this as {name}", FrozenList(), ""))


def _glr_eval(t: _ParseTables, root: _GEdge, externs: object) -> object:
    """Run the actions of the chosen readings, children first and left to right (as an LR parser would)."""
    _glr_scores(t, root)
    stack = [root]
    while stack:
        e = stack[-1]
        if e.done:
            stack.pop()
            continue
        if e.leaf is not None:
            e.value = e.leaf.value
            e.loc = e.leaf.loc
            e.done = True
            stack.pop()
            continue
        d = _glr_choose(t, e)
        pending = [k for k in d.kids if not k.done]
        if pending:
            stack.extend(reversed(pending))
            continue
        vals = [k.value for k in d.kids]
        locs = [k.loc for k in d.kids]
        loc = Loc(locs[0].start, locs[-1].end) if locs else Loc(d.end, d.end)
        try:
            e.value = t.prods[d.prod][2](vals, locs, loc, externs)
        except (ActionError, _ActionError) as ex:
            raise _GlrFail(SyntaxErrorInfo(ex.loc if isinstance(ex, _ActionError) else loc, ex.message, FrozenList(), "")) from None
        e.loc = loc
        e.done = True
        stack.pop()
    return root.value


def _glr_run(tables: _ParseTables, state: int, tokens: _abc.Iterable[Token], limit: int, externs: object) -> object:
    """Parse with the GLR parser: raise ParseError on a syntax error or an unresolved ambiguity.
    limit: reductions per token (0: no limit)."""
    try:
        return _glr_parse(tables, state, tokens, limit, externs)
    except _GlrFail as f:
        raise ParseError.of(f.info) from None


def _glr_run_recover(tables: _ParseTables, state: int, tokens: _abc.Iterable[Token], limit: int, externs: object) -> ParseResult[object]:
    """The GLR parser does not recover from errors: the result holds the first error."""
    try:
        return ParseResult(_glr_parse(tables, state, tokens, limit, externs), FrozenList(), True)
    except _GlrFail as f:
        return ParseResult(None, FrozenList([f.info]), False)


# ---------------- Actions for EBNF expansions ----------------

_Builder = _t.Any  # reversed linked list: None or (element, rest)


def _m_none(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return None


def _m_first(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return v[0]


def _m_pick(i: int) -> _ActionFn:
    return lambda v, l, loc, x: v[i]


def _m_empty(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return FrozenList._wrap(())


def _m_single(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    return (v[0], None)


def _m_cons(li: int, ei: int) -> _ActionFn:
    return lambda v, l, loc, x: (v[ei], v[li])


def _m_freeze(v: list[_t.Any], l: list[Loc], loc: Loc, x: object) -> object:
    items: list[object] = []
    b: _Builder = v[0]
    while b is not None:
        items.append(b[0])
        b = b[1]
    items.reverse()
    return FrozenList._wrap(tuple(items))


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
        elif isinstance(v, Map):
            d = ("M", "?", "?")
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
    if tag == "S":
        return "None" if v is None else f"(Some {_sexp(getattr(v, 'value'), d[1], info)})"
    if tag == "L":
        assert isinstance(v, FrozenList)
        return "[" + " ".join(_sexp(x, d[1], info) for x in v) + "]"
    if tag == "O":
        return "None" if v is None else f"(Some {_sexp(v, d[1], info)})"
    if tag == "M":
        assert isinstance(v, Map)
        return "(" + " ".join(["Map"] + [f"({_sexp(k, d[1], info)} {_sexp(x, d[2], info)})" for k, x in v.items()]) + ")"
    if tag == "T":
        assert isinstance(v, tuple)
        return "#(" + " ".join(_sexp(x, xd, info) for x, xd in zip(v, d[1])) + ")"
    raise _Unreachable()


# ---------------------------------------------------------------------------
# end of polypact runtime
# ---------------------------------------------------------------------------
