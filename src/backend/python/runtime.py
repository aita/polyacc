# ---------------------------------------------------------------------------
# polypact runtime (Python). Generated code; do not edit.
# ---------------------------------------------------------------------------

class Pos(_t.NamedTuple):
    """A source position. offset is an index into the text, a str; line / col are 1-based (col counts characters)."""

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


# ---------------- Messages ----------------


_PLACE = _re.compile(r"\{(\{?)([0-9]+)\}")


def _fill_in(template: str, args: _abc.Sequence[str]) -> str:
    """A template with its arguments in place of {0}, {1}, ...; {{0} stands for the text {0}."""

    def place(m: _re.Match[str]) -> str:
        if m[1]:
            return m[0][1:]
        k = int(m[2]) if len(m[2]) < 10 else len(args)
        return args[k] if k < len(args) else m[0]

    return _PLACE.sub(place, template)


# #if locale
# The source of a message keeps what `message_in` translates apart from the rest: \1 t \3 is the message t,
# \1 t \2 a \2 b \3 the template t with the arguments a and b, which are sources too. What is outside of
# them is the same in all languages. \1 to \4 themselves are written as \4 and A to D.
_MARKS = _re.compile("([\x01-\x03]|\x04.)")
_QUOTED = str.maketrans({c: "\x04" + chr(c + 0x40) for c in range(1, 5)})


def _render(source: str, table: _abc.Mapping[str, str]) -> str:
    stack: list[list[str]] = [[""]]
    for part in _MARKS.split(source):
        if part == "\x01":
            stack.append([""])
        elif part == "\x02":
            stack[-1].append("")
        elif part == "\x03":
            t, *args = stack.pop()
            t = table.get(t, t)
            stack[-1][-1] += _fill_in(t, args) if args else t
        else:
            stack[-1][-1] += chr(ord(part[1]) - 0x40) if part[:1] == "\x04" else part
    return stack[0][0]


# #end
def _quote(s: str) -> str:
    """Text that is not translated, as an argument of _msg."""
    # #if locale
    s = s.translate(_QUOTED)
    # #end
    return s


def _text(s: str) -> str:
    """A message or a name without arguments."""
    # #if locale
    s = "\x01" + _quote(s) + "\x03"
    # #end
    return s


def _msg(template: str, *args: str) -> str:
    """A message: a template and its arguments, from _msg, _text and _quote."""
    # #if locale
    return "\x01" + "\x02".join((template, *args)) + "\x03"
    # #end
    # #if !locale
    return _fill_in(template, args)
    # #end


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
    # #if locale
    # The message for message_in: its template and arguments
    _source: str = _dc.field(default="", repr=False, compare=False)
    # #end

    def __str__(self) -> str:
        return f"{self.loc.start}: {self.message}"

    # #if locale
    def message_in(self, locale: str) -> str:
        """The message in a language of ``LOCALES``. What that does not translate stays English."""
        return _render(_said(self), _LOCALES.get(locale, {}))

    # #end


def _error(loc: Loc, message: str, expected: _abc.Iterable[str], found: str) -> SyntaxErrorInfo:
    """An error with a message that _text or _msg made."""
    # #if locale
    return SyntaxErrorInfo(loc, _render(message, {}), FrozenList(expected), found, message)
    # #end
    # #if !locale
    return SyntaxErrorInfo(loc, message, FrozenList(expected), found)
    # #end


def _said(e: "SyntaxErrorInfo | Report") -> str:
    """The message of an error as an argument of another."""
    # #if locale
    if e._source:
        return e._source
    # #end
    return _text(e.message)


class ParseError(Exception):
    """The text has errors: raised by the parse functions, which go on after an error to find the others.

    ``errors`` has the lexical and syntax errors and those of actions, in input order. ``diagnostics`` has
    what the start rule's ``#[check]`` function reported. ``value`` is what was parsed all the same, if the
    grammar says how to go on with a value (``error`` or ``#[repair]``), else None. ``has_value`` tells
    whether there is one, which may be None itself.
    ``loc``, ``message``, ``expected`` and ``found`` are those of the first error.
    """

    def __init__(
        self, errors: "_abc.Iterable[SyntaxErrorInfo]", value: _t.Any = None, diagnostics: "_abc.Iterable[Report]" = (), has_value: bool = False
    ) -> None:
        self.errors: FrozenList[SyntaxErrorInfo] = FrozenList(errors)
        self.value = value
        self.has_value = has_value
        self.diagnostics: FrozenList[Report] = FrozenList(diagnostics)
        super().__init__(self.errors, value, self.diagnostics, has_value)
        reports = [r for r in self.diagnostics if r.level is Level.ERROR]
        # Of syntax errors and reports
        self._count = len(self.errors) + len(reports)
        first = next(iter(self.errors), None) or SyntaxErrorInfo(*(reports[0].loc, reports[0].message) if reports else (NO_LOC, "no parse"), FrozenList(), "")
        self.loc = first.loc
        self.message = first.message
        self.expected = first.expected
        self.found = first.found

    def __str__(self) -> str:
        more = f" (and {self._count - 1} more error{'s' if self._count > 2 else ''})" if self._count > 1 else ""
        return f"{self.loc.start}: {self.message}{more}"
    # #if locale

    def message_in(self, locale: str) -> str:
        """``str(self)`` in a language of ``LOCALES``."""
        first = next(iter(self.errors), None) or next((r for r in self.diagnostics if r.level is Level.ERROR), None)
        m = _text(self.message) if first is None else _said(first)
        if self._count > 1:
            n = self._count - 1
            m = _msg("{0} (and 1 more error)", m) if n == 1 else _msg("{0} (and {1} more errors)", m, str(n))
        return f"{self.loc.start}: {_render(m, _LOCALES.get(locale, {}))}"
    # #end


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
    # #if locale
    _source: str = _dc.field(default="", repr=False, compare=False)

    def message_in(self, locale: str) -> str:
        """``SyntaxErrorInfo.message_in``"""
        return _render(_said(self), _LOCALES.get(locale, {}))
    # #end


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
        # #if locale
        self.out.append(Report(level, d, _render(message, {}), loc, message))
        # #end
        # #if !locale
        self.out.append(Report(level, d, message, loc))
        # #end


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
    """An error with a message that _text or _msg made."""

    def __init__(self, message: str, loc: Loc) -> None:
        super().__init__(message)
        self.source = message
        self.loc = loc


def _host_error(e: ActionError, loc: Loc) -> _ActionError:
    """What an extern raised, as an error at loc."""
    return _ActionError(_text(e.message), loc)


def _action_error(e: "ActionError | _ActionError", loc: Loc, found: str = "") -> SyntaxErrorInfo:
    """The syntax error of a failed action (or extern, then at loc)."""
    if isinstance(e, ActionError):
        e = _host_error(e, loc)
    return _error(e.loc, e.source, (), found)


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
        raise _host_error(e, loc) from None


def _run_check(f: _t.Any, x: _t.Any, v: _t.Any, level_of: _t.Any) -> FrozenList[Report]:
    """The reports of the check function f on v; an error raised in f (``fail``, or an extern's) is the last."""
    r = _Reporter(level_of)
    if _SPEEDUPS is not None:
        f = _SPEEDUPS.check(f)
    try:
        _deep(f, x, NO_LOC, r, v)
    except (ActionError, _ActionError) as e:
        if isinstance(e, ActionError):
            e = _host_error(e, NO_LOC)
        r.add(Level.ERROR, None, e.source, e.loc)
    return FrozenList(r.out)


def _result(
    r: "tuple[_t.Any, _abc.Sequence[SyntaxErrorInfo]]",
    check: _t.Any = None,
    x: _t.Any = None,
    level_of: _t.Any = None,
    reports: "list[Report] | None" = None,
    # #if dialects
    first: "_abc.Sequence[Report]" = (),
    # #end
) -> _t.Any:
    """What a parse function gives for the value (_VOID: none) and the errors. `check` is the function of
    `#[check(f)]`; its reports are added to `reports` too."""
    v, errors = r
    diagnostics: FrozenList[Report] = _NIL
    if check is not None and v is not _VOID:
        diagnostics = _run_check(check, x, v, level_of)
    # #if dialects
    if first:
        diagnostics = FrozenList((*first, *diagnostics))
    # #end
    if reports is not None:
        reports.extend(diagnostics)
    if errors or any(d.level is Level.ERROR for d in diagnostics):
        raise ParseError(errors, None if v is _VOID else v, diagnostics, v is not _VOID)
    return v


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
        raise _ActionError(_text("division by zero"), loc)
    if b == -1 and a == -0x8000000000000000:
        raise _ActionError(_text("integer overflow in division"), loc)
    q = abs(a) // abs(b)
    return -q if (a < 0) != (b < 0) else q


def _int_rem(a: int, b: int, loc: Loc) -> int:
    if b == 0:
        raise _ActionError(_text("division by zero"), loc)
    r = abs(a) % abs(b)
    return -r if a < 0 else r


def _int_shl(a: int, b: int, loc: Loc) -> int:
    if not 0 <= b < 64:
        raise _ActionError(_msg("shift count out of range: {0}", str(b)), loc)
    return _i64(a << b)


def _int_shr(a: int, b: int, loc: Loc) -> int:
    if not 0 <= b < 64:
        raise _ActionError(_msg("shift count out of range: {0}", str(b)), loc)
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


def _char_error(loc: Loc, ch: str) -> SyntaxErrorInfo:
    """The lexical error of a character that begins no token."""
    ch = _py_repr(ch)
    return _error(loc, _msg("unexpected character {0}", ch), (), ch)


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
        raise _ActionError(_msg("parse_int: invalid integer {0}", _py_repr(s)), loc)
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
        raise _ActionError(_msg("parse_int: integer out of range {0}", _py_repr(s)), loc)
    return v


def _float_of_string(s: str, loc: Loc) -> float:
    if not _FLOAT_RE.fullmatch(s):
        raise _ActionError(_msg("parse_float: invalid float {0}", _py_repr(s)), loc)
    return float(s)


def _covered(locs: list[Loc]) -> Loc:
    """The location of a right-hand side: from its first symbol that is not empty to its last one."""
    end = locs[-1].end
    for loc in locs:
        if loc.start != loc.end:
            return Loc(loc.start, end)
    return Loc(end, end)


def _range_loc(locs: list[Loc], lo: int, hi: int, loc: Loc) -> Loc:
    """Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol."""
    if lo < hi:
        return _covered(locs[lo:hi])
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
    #@if kept
    # The first kind of a kept skip
    kinds: int
    #@end
    #@if contexts
    # Of the codes in accept from special_from on: the kind, the code for convert, and what happens to the
    # lexical context (0: nothing, 1: leave it, 2 + c: enter context c)
    special_from: int
    special: tuple[tuple[int, int, int], ...]
    # What messages call the contexts ("" for main), and their start states
    contexts: tuple[str, ...]
    starts: tuple[int, ...]
    #@end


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


#@if pieces
def _load_lexers(
    data: str,
    convert: dict[int, _Converter],
    kinds: int,
    special_from: int,
    special: tuple[tuple[int, int, int], ...],
    contexts: tuple[str, ...],
    context_starts: tuple[tuple[int, ...], ...],
) -> tuple[_LexTables, ...]:
    #@else
    #@if contexts
#@- def _load_lexers(data: str, convert: dict[int, _Converter], special_from: int, special: tuple[tuple[int, int, int], ...], contexts: tuple[str, ...], context_starts: tuple[tuple[int, ...], ...]) -> tuple[_LexTables, ...]:
    #@else
    #@if kept
#@- def _load_lexers(data: str, convert: dict[int, _Converter], kinds: int) -> tuple[_LexTables, ...]:
    #@else
#@- def _load_lexers(data: str, convert: dict[int, _Converter]) -> tuple[_LexTables, ...]:
    #@end
    #@end
    #@end
    """The lexers of all configurations: the class of each byte, the transitions, the accept codes, the start states."""
    classes, trans, accept, starts = _arrays(data)
    rows = [_NO_ROW] * len(accept)
    #@if modes
    cls, acc = bytes(classes.tolist()), tuple(accept)
    #@end
    #@if pieces
    more = (kinds, special_from, special, contexts)
    return tuple(_LexTables(cls, trans, acc, convert, s, rows, *more, by) for s, by in zip(starts, context_starts))
    #@else
    #@if contexts
    #@- more = (special_from, special, contexts)
    #@- return tuple(_LexTables(cls, trans, acc, convert, s, rows, *more, by) for s, by in zip(starts, context_starts))
    #@else
    #@if kept
    #@- return tuple(_LexTables(cls, trans, acc, convert, start, rows, kinds) for start in starts)
    #@else
    #@- return tuple(_LexTables(bytes(classes.tolist()), trans, tuple(accept), convert, start, rows) for start in starts)
    #@end
    #@end
    #@end


#@if kept
class SkippedText(_t.NamedTuple):
    """A piece of the input that a `skip` with a name matched."""

    kind: int
    text: str
    loc: Loc


class SkippedList:
    """What the skips with names matched, in input order. `before` and `after` look it up by the tokens around it."""

    __slots__ = ("items", "_gaps", "_end", "_closed")

    def __init__(self) -> None:
        self.items: list[SkippedText] = []
        # For each, where the token before it ends and the one after it starts
        self._gaps: list[list[int]] = []
        # The end of the last token, and how many of the gaps have both ends
        self._end = self._closed = 0

    def __iter__(self) -> _abc.Iterator[SkippedText]:
        return iter(self.items)

    def __len__(self) -> int:
        return len(self.items)

    def __repr__(self) -> str:
        return f"SkippedList({self.items!r})"

    def before(self, loc: Loc) -> list[SkippedText]:
        """What was skipped right before loc, the location of a token or phrase: since the token before it."""
        return self._find(1, loc.start.offset)

    def after(self, loc: Loc) -> list[SkippedText]:
        """What was skipped right after loc, the location of a token or phrase: up to the next token."""
        return self._find(0, loc.end.offset)

    def _find(self, side: int, offset: int) -> list[SkippedText]:
        gaps = self._gaps
        lo, hi = 0, len(gaps)
        while lo < hi:
            mid = (lo + hi) // 2
            if gaps[mid][side] < offset:
                lo = mid + 1
            else:
                hi = mid
        end = lo
        while end < len(gaps) and gaps[end][side] == offset:
            end += 1
        return self.items[lo:end]

    def _clear(self) -> None:
        self.__init__()  # type: ignore[misc]

    def _add(self, kind: int, text: str, loc: Loc) -> None:
        self.items.append(SkippedText(kind, text, loc))
        self._gaps.append([self._end, _sys.maxsize])

    def _token(self, loc: Loc) -> None:
        """For each token."""
        if self._closed < len(self._gaps):
            for gap in self._gaps[self._closed :]:
                gap[1] = loc.start.offset
            self._closed = len(self._gaps)
        self._end = loc.end.offset


#@end
#@if contexts
# Lexical contexts nested deeper than this are an error
_MAX_CONTEXTS = 10_000


def _too_deep(loc: Loc, lexeme: str) -> SyntaxErrorInfo:
    return _error(loc, _msg("lexical contexts are nested too deeply (more than {0})", str(_MAX_CONTEXTS)), (), _py_repr(lexeme))


def _unclosed(t: _LexTables, stack: list[tuple[int, Pos]], end: Pos) -> SyntaxErrorInfo | None:
    """The error at the end of the input, if it is inside a context with a name: stack has the contexts that
    were entered, and where."""
    for context, at in reversed(stack):
        if context:
            msg = _msg("end of input inside {0}, which begins at {1}", _text(t.contexts[context]), f"{at.line}:{at.col}")
            return _error(Loc(end, end), msg, (), "end of input")
    return None


#@end
# The bytes in a character of UTF-8 after its first one
_CONTINUATION = bytes(range(0x80, 0xC0))


def _advance(data: bytes, pos: Pos, start: int, end: int) -> Pos:
    """The position of data[end], if pos is that of data[start]."""
    offset, line, col = pos
    chars = data[start:end].translate(None, _CONTINUATION)
    n = len(chars)
    nl = chars.count(10)
    if nl == 0:
        return Pos(offset + n, line, col + n)
    return Pos(offset + n, line + nl, n - chars.rfind(10))


def _advance_ascii(data: bytes, pos: Pos, start: int, end: int) -> Pos:
    """_advance for ASCII text: every byte is a character."""
    _, line, col = pos
    nl = data.count(10, start, end)
    if nl == 0:
        return Pos(end, line, col + end - start)
    return Pos(end, line + nl, end - data.rfind(10, start, end))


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

    #@if contexts
    def match(self, t: _LexTables, first: int, data: bytes, start: int) -> tuple[int, int]:
        #@else
    #@- def match(self, t: _LexTables, data: bytes, start: int) -> tuple[int, int]:
        #@end
        """The longest match from start on, as in _lex_py: its end (start: none) and accept code. Uses
        and extends what is remembered."""
        rows, accept, seen = t.rows, t.accept, self.seen
        states = len(accept)
        #@if contexts
        state = last_state = first
        #@else
        #@- state = last_state = t.start
        #@end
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


#@if kept
def _lex(t: _LexTables, text: str, externs: object, skipped: SkippedList | None) -> _abc.Iterator[Token]:
    """The tokens of text, read on demand. The last token is EOF."""
    if _SPEEDUPS is not None:
        return _t.cast(_abc.Iterator[Token], _SPEEDUPS.lexer(t, text, externs, skipped))
    return _lex_py(t, text, externs, skipped)
    #@else
#@- def _lex(t: _LexTables, text: str, externs: object) -> _abc.Iterator[Token]:
    #@- """The tokens of text, read on demand. The last token is EOF."""
    #@- if _SPEEDUPS is not None:
        #@- return _t.cast(_abc.Iterator[Token], _SPEEDUPS.lexer(t, text, externs))
    #@- return _lex_py(t, text, externs)
    #@end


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


#@if kept
def _lex_py(t: _LexTables, text: str, externs: object, skipped: SkippedList | None) -> _abc.Iterator[Token]:
    if skipped is not None:
        skipped._clear()
    kinds = t.kinds
    #@else
#@- def _lex_py(t: _LexTables, text: str, externs: object) -> _abc.Iterator[Token]:
    #@end
    #@if contexts
    special_from, special = t.special_from, t.special
    # The contexts that were entered, and where; the start state of the innermost
    stack: list[tuple[int, Pos]] = []
    first = t.start
    #@end
    #@if pieces
    # Of the kept skip that is being read: its kind (0: none), where it starts, and how many contexts are around it
    piece = piece_depth = 0
    piece_start = START_POS
    #@end
    data, raw = _encode(text)
    n = len(data)
    rows, accept = t.rows, t.accept
    advance = _advance_ascii if data.isascii() else _advance
    pos = START_POS
    far = None
    # (Bytes from here on. Positions count characters)
    last = far_end = 0
    while last < n:
        start = last
        #@if contexts
        state = first
        #@else
        #@- state = t.start
        #@end
        # (Where something is remembered, only _Far scans)
        i = start if start >= far_end else n + 99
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
            #@if contexts
            last, last_acc = far.match(t, first, data, start)
            #@else
            #@- last, last_acc = far.match(t, data, start)
            #@end
            far_end = far.end
        if last == start:
            # Lexical error: skip one character and hand an error token to the parser
            ch, width = _bad_char(raw, start)
            last = start + width
            end = _advance(data, pos, start, last)
            loc = Loc(pos, end)
            info = _char_error(loc, ch)
            #@if kept
            if skipped is not None:
                skipped._token(loc)
            #@end
            yield Token(1, info, loc, ch)
            pos = end
            continue
        end = advance(data, pos, start, last)
        #@if modes
        kind = last_acc
        #@end
        #@if contexts
        if kind >= special_from:
            kind, last_acc, step = special[kind - special_from]
            #@if pieces
            if kind >= kinds and step > 1:
                piece, piece_start, piece_depth = kind, pos, len(stack)
            #@end
            if step > 1:
                if len(stack) == _MAX_CONTEXTS:
                    # The rest of the input is not read
                    lexeme = raw[start:last].decode("utf-8", "surrogatepass")
                    loc = Loc(pos, end)
                    #@if kept
                    if skipped is not None:
                        skipped._token(loc)
                    #@end
                    yield Token(1, _too_deep(loc, lexeme), loc, lexeme)
                    stack.clear()
                    pos = _advance(data, end, last, n)
                    break
                stack.append((step - 2, pos))
            elif step and stack:
                stack.pop()
            first = t.starts[stack[-1][0]] if stack else t.start
            #@if pieces
            if piece:
                if len(stack) == piece_depth:
                    if skipped is not None:
                        skipped._add(piece, text[piece_start.offset : end.offset], Loc(piece_start, end))
                    piece = 0
                pos = end
                continue
            #@end
        #@end
        #@if kept
        if kind >= kinds:
            if skipped is not None:
                skipped._add(kind, raw[start:last].decode("utf-8", "surrogatepass"), Loc(pos, end))
            pos = end
            continue
        #@end
        #@if modes
        if kind > 1:
            #@else
        #@- if last_acc > 1:
            #@end
            lexeme = raw[start:last].decode("utf-8", "surrogatepass")
            loc = Loc(pos, end)
            #@if kept
            if skipped is not None:
                skipped._token(loc)
            #@end
            conv = t.convert.get(last_acc)
            try:
                try:
                    value = lexeme if conv is _conv_str else conv(lexeme, loc, externs) if conv is not None else None
                except ActionError as ae:
                    raise _host_error(ae, loc) from None
            except _ActionError as e:
                info = _action_error(e, loc, _py_repr(lexeme))
                yield Token(1, info, loc, lexeme)
                pos = end
                continue
            #@if modes
            yield Token(kind, value, loc, lexeme)
            #@else
            #@- yield Token(last_acc, value, loc, lexeme)
            #@end
        pos = end
    #@if contexts
    if unclosed := _unclosed(t, stack, pos):
        yield Token(1, unclosed, unclosed.loc, "")
    #@end
    #@if kept
    if skipped is not None:
        skipped._token(Loc(pos, pos))
    #@end
    yield Token(0, None, Loc(pos, pos), "")


def _conv_str(s: str, loc: Loc, x: object) -> object:
    """The conversion of tokens whose value is their text."""
    return s


def _conv_int(s: str, loc: Loc, x: object) -> object:
    """The conversion of tokens whose value is an integer."""
    return _int_of_string(s, loc)


# ---------------- Parsing (checkpoint style) ----------------

_ActionFn = _abc.Callable[[list[_t.Any], list[Loc], Loc, _t.Any], object]
#@fx
# What actions and guards get: the externs, then the current state of each handler, which operations
# read and change
_Host = list[_t.Any]
_GuardFn = _abc.Callable[[int, _t.Any, Loc, _Host], bool]
#@end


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
    # expects starts in cats, what was just read (an index into strs), +close / -close for bracket states, and
    # for an opening bracket the category in cats of what can come before the closing one
    err_expects: "_array.array[int]"
    err_ctx: "_array.array[int]"
    err_bracket: "_array.array[int]"
    err_inside: "_array.array[int]"
    # Categories: the number of the name in cat_names, the number of terminals, the terminals. A list of
    # them: its length, then where each starts in cats. The names are indexes into strs
    cats: "_array.array[int]"
    cat_names: "_array.array[int]"


_Prod = tuple[int, int, _ActionFn, "tuple[int, tuple[int, ...]] | None"]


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
    # (lhs, rhs length, action, nesting). The last is for the limit of the depth of the values: 1 if the
    # production adds a level, or 0, and the symbols of whose values it is the largest depth, by their index
    # from the end of the stack. None: it is that of the symbol if there is only one, else it cannot grow with
    # the input and counts as 0
    prods: tuple[_Prod, ...]
    term_names: tuple[str, ...]
    # (lhs name, rhs symbol names) of each production
    prod_syms: tuple[tuple[str, tuple[str, ...]], ...]
    # GLR: #[prefer] of each production; display name of each nonterminal
    prefer: tuple[bool, ...]
    nt_names: tuple[str, ...]
    # For each terminal, -1 if a repair never inserts it, -2 if it has no value, -3 if it has one, which a
    # repair with a value cannot make up, else the production computing its value (#[missing]). Empty with
    # #[glr]. Then the nonterminals a repair may insert, with the production computing their value
    repair_terms: tuple[int, ...]
    repair_nts: tuple[tuple[int, int], ...]
    # #[repair]: whether to try repairs that keep the value
    repair: bool
    # Whether a rule has the error symbol
    recovers: bool
    # For each terminal, 1 if it opens a bracket, -1 if it closes one, else 0
    brackets: tuple[int, ...]
    #@fx
    # How a token is read (see _read_step): the column of each terminal that has guarded occurrences, and how
    # many there are; for each state and column where the step starts, or 0; and the steps
    bases: dict[int, int]
    reads: "_array.array[int]"
    steps: "_array.array[int]"
    # Each hidden terminal, which stands for a guarded occurrence, and the terminal of its token
    hidden: dict[int, int]
    guard: _GuardFn
    #@end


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
    prods: tuple[_Prod, ...],
    term_names: tuple[str, ...],
    prod_syms: tuple[tuple[str, tuple[str, ...]], ...],
    prefer: tuple[bool, ...],
    nt_names: tuple[str, ...],
    repair_terms: tuple[int, ...],
    repair_nts: tuple[tuple[int, int], ...],
    repair: bool,
    recovers: bool,
    brackets: tuple[int, ...],
    #@fx
    bases: dict[int, int],
    hidden: dict[int, int],
    guard: _GuardFn,
    #@end
) -> _ParseTables:
    """The tables of a configuration."""
    #@fx
    act_row, act_default, goto_row, kernel, error, more, reads, steps = _arrays(data)
    #@plain
    #- act_row, act_default, goto_row, kernel, error, more = _arrays(data)
    #@end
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
        repair,
        recovers,
        brackets,
        #@fx
        bases,
        reads,
        steps,
        hidden,
        guard,
        #@end
    )


#@fx
def _read_step(t: _ParseTables, state: int, kind: int) -> int:
    """What comes first when a token of terminal kind is the lookahead in this state. 0: it is plain. Else a
    place in t.steps: a 0 and the production of a reduction, or the number of guards to try and for each twice
    its hidden terminal, plus 1 if it must be shown first that the stack can take it."""
    col = t.bases.get(kind)
    return 0 if col is None else t.reads[state * len(t.bases) + col]


def _readings(t: _ParseTables, kind: int) -> list[int]:
    """The terminals that a token may be read as: its own, then the hidden ones."""
    return [kind] + [h for h, base in t.hidden.items() if base == kind]


def _named(t: _ParseTables, kinds: list[int]) -> list[int]:
    """The terminals of kinds that a message or a list of expected tokens names: a hidden one adds nothing
    where its token is expected too, and several may have the same name."""
    named: dict[str, int] = {}
    for k in kinds:
        if t.hidden.get(k) not in kinds:
            named.setdefault(t.term_names[k], k)
    return list(named.values())


#@end
class _Frame(_t.NamedTuple):
    state: int
    value: object
    loc: Loc
    below: "_Frame | None"
    # How deep the value is nested, if that is known to matter
    depth: int = 0
    #@fx
    # The states of the handlers after the step that made the frame. (Frames that are only tried have none)
    states: "_States" = _t.cast("_States", ())
    #@end


# How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each level
_MAX_DEPTH = 1000


def _nested_too_deep(limit: int, loc: Loc) -> _ActionError:
    return _ActionError(_msg("nested too deeply: more than {0} levels", str(limit)), loc)


# Number of tokens that must be shifted after an error before a new error is reported (as in yacc).
_ERR_SHIFTS = 3

# Recorded errors, newest first: None or (info, rest, how many)
_ErrList = _t.Optional[tuple[SyntaxErrorInfo, "_ErrList", int]]


def _add_err(e: _ErrList, info: SyntaxErrorInfo) -> _ErrList:
    return info, e, 1 + (e[2] if e is not None else 0)


class _Void:
    """The value of what has none: a token that a repair made up, or a phrase whose action failed."""


_VOID = _Void()


def _errs_list(e: _ErrList) -> FrozenList[SyntaxErrorInfo]:
    out: list[SyntaxErrorInfo] = []
    while e is not None:
        out.append(e[0])
        e = e[1]
    out.reverse()
    return FrozenList(out)


class StackElement(_t.NamedTuple):
    """One stack entry: the LR state, the grammar symbol it was entered on, its value and location."""

    state: int
    symbol: str
    value: object
    loc: Loc


class LrItem(_t.NamedTuple):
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
    # The brackets opened in the tokens that recovery dropped since the error symbol was shifted
    _nest: int = 0
    _max_depth: int = _MAX_DEPTH
    #@fx
    # The states of the handlers
    _states: "_States" = _t.cast("_States", ())
    # The terminal as which the lookahead is read, once that is decided
    _read: int | None = None
    # The parser before the first reduction that it made only because guarded readings of the lookahead
    # make it: if the token turns out to be plain, the error is about this state
    _before: "Env | None" = None

    @property
    def states(self) -> "_States":
        """The states of the handlers."""
        return self._states

    #@end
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
        #@fx
        return [self._tables.term_names[k] for k in _named(self._tables, _expected(self))]
        #@plain
        #- return [self._tables.term_names[k] for k in _expected(self)]
        #@end

    def acceptable(self, kind: int) -> bool:
        """Whether feeding terminal kind next leads to at least one shift (or accept). True also if that is
        not known after 1000 reductions."""
        #@fx
        # (Guards are not evaluated: some guarded or plain occurrence of the token fits)
        return any(_feed(self._tables, self._top, k) is not None for k in _readings(self._tables, kind))
        #@plain
        #- return _feed(self._tables, self._top, kind) is not None
        #@end

    def top(self) -> StackElement | None:
        """Top of the stack, or None if the stack holds only the start state."""
        f = self._top
        if f.below is None:
            return None
        return StackElement(f.state, _symbol(self._tables, f.state), f.value, f.loc)

    def pop(self) -> "Env | None":
        """This state with the top stack entry removed, or None if the stack holds only the start state."""
        below = self._top.below
        if below is None:
            return None
        return _unread(self, below)

    def stack(self) -> list[StackElement]:
        """Stack entries from bottom to top (the start state is not included)."""
        out: list[StackElement] = []
        f = self._top
        while f.below is not None:
            out.append(StackElement(f.state, _symbol(self._tables, f.state), f.value, f.loc))
            f = f.below
        out.reverse()
        return out

    def items(self, state: int | None = None) -> list[LrItem]:
        """Kernel LR(0) items of a state (the current state by default)."""
        t = self._tables
        out = []
        for p, dot in _items(t, self._top.state if state is None else state):
            lhs, rhs = t.prod_syms[p]
            out.append(LrItem(p, dot, lhs, rhs))
        return out

    def production(self, production: int) -> LrItem:
        """A production as a completed item (the dot at the end), e.g. that of AboutToReduce."""
        lhs, rhs = self._tables.prod_syms[production]
        return LrItem(production, len(rhs), lhs, rhs)


class Checkpoint:
    __slots__ = ()


@_dc.dataclass(frozen=True, slots=True)
class InputNeeded(Checkpoint):
    env: Env

    def with_max_depth(self, max_depth: int) -> "InputNeeded":
        """This parser with another limit of how deep values may be nested, as the option of the parse functions."""
        return InputNeeded(_dc.replace(self.env, _max_depth=max_depth if max_depth > 0 else _MAX_DEPTH))

    def offer(self, token: Token) -> Checkpoint:
        """Feed the next token."""
        return _decide(_offered(self.env, _known(self.env._tables, token)))


def _offered(e: Env, token: Token) -> Env:
    errs = e._errors
    if token.kind == 1:
        # An error token from the lexer has already been diagnosed: record it as is
        errs = _add_err(errs, _token_error(e._tables, token))
    #@fx
    return Env(e._tables, e._top, token, e._externs, e._err_shifts, errs, e._nest, e._max_depth, e._states)
    #@plain
    #- return Env(e._tables, e._top, token, e._externs, e._err_shifts, errs, e._nest, e._max_depth)
    #@end


def _unread(e: Env, top: _Frame) -> Env:
    """The parser with top as its stack."""
    #@fx
    # With the states of that frame: what has been dropped from the stack has no effects. Nothing is decided
    # about the lookahead
    return Env(e._tables, top, e._lookahead, e._externs, e._err_shifts, e._errors, e._nest, e._max_depth, top.states)
    #@plain
    #- return Env(e._tables, top, e._lookahead, e._externs, e._err_shifts, e._errors, e._nest, e._max_depth)
    #@end


def _push(e: Env, state: int, value: object, loc: Loc, below: _Frame, depth: int = 0) -> Env:
    """The parser with one more frame on below, a part of its stack."""
    #@fx
    top = _Frame(state, value, loc, below, depth, e._states)
    return Env(e._tables, top, e._lookahead, e._externs, e._err_shifts, e._errors, e._nest, e._max_depth, e._states, e._read, e._before)
    #@plain
    #- return Env(e._tables, _Frame(state, value, loc, below, depth), e._lookahead, e._externs, e._err_shifts, e._errors, e._nest, e._max_depth)
    #@end


@_dc.dataclass(frozen=True, slots=True)
class Shifting(Checkpoint):
    before: Env
    after: Env

    def resume(self) -> Checkpoint:
        """Continue."""
        return _decide(self.after)


@_dc.dataclass(frozen=True, slots=True)
class AboutToReduce(Checkpoint):
    env: Env
    production: int

    def resume(self) -> Checkpoint:
        """Perform the reduction and continue."""
        try:
            return _decide(_reduce(self.env, self.production))
        except _ActionError as e:
            info = _action_error(e, e.loc)
            n = self.env._tables.prods[self.production][1]
            return HandlingError(self.env, info, info, n, self.production, False)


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
    # The production whose action failed
    _reduce: int | None
    # The lookahead is a lexer error token: consume it rather than keep it
    _consume: bool

    def resume(self) -> Checkpoint:
        env = _leave(self)
        return _recover(self) if env is None else _decide(env)


@_dc.dataclass(frozen=True, slots=True)
class Accepted(Checkpoint):
    value: object
    errors: FrozenList[SyntaxErrorInfo]
    #@fx
    # The states of the handlers at the end
    states: "_States"
    #@end


@_dc.dataclass(frozen=True, slots=True)
class Rejected(Checkpoint):
    """Recovery failed. ``error`` is the first reported error."""

    error: ParseError
    errors: FrozenList[SyntaxErrorInfo]


#@fx
def _start(tables: _ParseTables, state: int, x: _Host) -> InputNeeded:
    states = _States._make(x[1:])
    return InputNeeded(Env(tables, _Frame(state, None, NO_LOC, None, 0, states), None, x[0], _states=states))


def _read(env: Env) -> "Env | Checkpoint":
    """Decide how to read the lookahead: by the first guard that is true, or plainly. Something else may come
    first: a reduction, which the token causes whichever way it is read, or the error of a guard."""
    la, t = env._lookahead, env._tables
    assert la is not None
    if env._read is not None:
        return env
    at = _read_step(t, env._top.state, la.kind)
    read = la.kind
    states = env._states
    if at:
        n = t.steps[at]
        if n == 0:
            if env._before is None and la.kind not in _row(t, env._top.state):
                env = _dc.replace(env, _before=env)
            return AboutToReduce(env, t.steps[at + 1])
        x = [env._externs, *states]
        for y in t.steps[at + 1 : at + 1 + n]:
            if y & 1 and _feed(t, env._top, y >> 1, -1) is None:
                continue
            try:
                holds = t.guard(y >> 1, la.value, la.loc, x)
            except (ActionError, _ActionError) as e:
                info = _action_error(e, la.loc)
                return HandlingError(env, info, info, 0, None, False)
            if holds:
                read = y >> 1
                break
        states = _States._make(x[1:])
    return _dc.replace(env, _states=states, _read=read)


#@plain
#- def _start(tables: _ParseTables, state: int, externs: object) -> InputNeeded:
#-     return InputNeeded(Env(tables, _Frame(state, None, NO_LOC, None), None, externs))
#-
#-
#@end
def _token_error(t: _ParseTables, tok: Token) -> SyntaxErrorInfo:
    if isinstance(tok.value, SyntaxErrorInfo):
        return tok.value
    return _error(tok.loc, _text("invalid token"), (), _py_repr(tok.text))


def _ended(tokens: _abc.Iterable[Token]) -> _abc.Iterator[Token]:
    """The tokens, and EOF after them if the caller left it out."""
    last = None
    for last in tokens:
        yield last
    if last is None or last.kind != 0:
        end = START_POS if last is None else last.loc.end
        yield Token(0, None, Loc(end, end), "")


def _known(t: _ParseTables, tok: Token) -> Token:
    """The token, or an error token if its kind is none of the grammar's (a lexer of the user's own can make
    one). The tables have no actions for such a kind."""
    if 0 <= tok.kind < len(t.term_names):
        return tok
    info = _error(tok.loc, _msg("unknown token kind {0}", str(tok.kind)), (), _py_repr(tok.text))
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
    #@fx
    r = _read(env)
    if isinstance(r, Checkpoint):
        return r
    env = r
    code = _row(t, env._top.state).get(_t.cast(int, env._read))
    #@plain
    #- code = _row(t, env._top.state).get(la.kind)
    #@end
    if code is None:
        if la.kind == 1:
            return HandlingError(env, None, _token_error(t, la), 0, None, True)
        info = _syntax_error(env)
        if env._err_shifts == 0:
            return HandlingError(env, info, info, 0, None, False)
        # Suppressed: the error symbol keeps carrying the most recently reported error
        last = env._errors[0] if env._errors is not None else info
        return HandlingError(env, None, last, 0, None, False)
    if code >= 0:
        if la.kind == 1:
            value: object = _token_error(t, la)
            n = _ERR_SHIFTS
        else:
            value = la.value
            n = max(env._err_shifts - 1, 0)
        #@fx
        top = _Frame(code, value, la.loc, env._top, 0, env._states)
        after = Env(t, top, None, env._externs, n, env._errors, env._nest, env._max_depth, env._states)
        #@plain
        #- after = Env(t, _Frame(code, value, la.loc, env._top), None, env._externs, n, env._errors, env._nest, env._max_depth)
        #@end
        return Shifting(env, after)
    if code == -1:
        #@fx
        return Accepted(env._top.value, env.errors, env._states)
        #@plain
        #- return Accepted(env._top.value, env.errors)
        #@end
    return AboutToReduce(env, -code - 2)


def _in_category(t: _ParseTables, at: int, kind: int) -> bool:
    """Whether a terminal is in the category that starts at ``at`` in cats."""
    cats = t.shared.cats
    return kind in cats[at + 2 : at + 2 + cats[at + 1]]


def _leave(h: HandlingError) -> Env | None:
    """Recovery drops tokens until one fits, but not past the end of what has the error:

    - if the token closes the brackets around it, what has the error goes, and the parser continues inside
      the brackets without it;
    - if the token cannot be in these brackets, they were not closed, and the parser continues where it takes
      the token outside of them, after an error symbol in place of what has the brackets if it takes one there.

    None if this is not so."""
    e = h.env
    t = e._tables
    la = e._lookahead
    if la is None or h._consume or h._pop > 0 or h.error is not None or e._err_shifts != _ERR_SHIFTS or e._nest > 0:
        return None
    kind = la.kind
    closes = t.brackets[kind] == -1
    if not (closes or t.recovers):
        return None
    budget = _TRIAL_STEPS
    closed: list[int] = []
    # Whether the parser is outside of the brackets around the error
    left = False
    lo, hi = e._top.loc.start, e._top.loc.end
    top = e._top.below
    while top is not None and budget > 0:
        budget -= 1
        if closes:
            st, _, budget = _repair_step(t, top, kind, budget)
            if st != 2:
                return _unread(e, top)
        if closes or left:
            code = _row(t, top.state).get(1)
            if code is not None and code >= 0:
                st, _, budget = _repair_step(t, _Frame(code, None, NO_LOC, top), kind, budget)
                if st != 2:
                    #@fx
                    error = _Frame(code, h._info, Loc(lo, hi), top, 0, top.states)
                    return Env(t, error, la, e._externs, _ERR_SHIFTS, e._errors, 0, e._max_depth, top.states)
                    #@plain
                    #- return Env(t, _Frame(code, h._info, Loc(lo, hi), top), la, e._externs, _ERR_SHIFTS, e._errors, 0, e._max_depth)
                    #@end
        r = t.error[top.state]
        b = t.shared.err_bracket[r]
        if b < 0:
            closed.append(-b)
        elif b > 0 and closed and closed[-1] == b:
            closed.pop()
        elif b > 0:
            if closed or not t.recovers or b == kind or _in_category(t, t.shared.err_inside[r], kind):
                return None
            left = True
        if top.loc.start.offset < lo.offset:
            lo = top.loc.start
        if top.loc.end.offset > hi.offset:
            hi = top.loc.end
        top = top.below
    return None


def _recover(h: HandlingError) -> Checkpoint:
    r = _try_recover(h)
    if isinstance(r, Checkpoint):
        return r
    errs = _errs_list(r)
    return Rejected(ParseError(errs or [h._info]), errs)


def _try_recover(h: HandlingError) -> "Checkpoint | _ErrList":
    """yacc-style recovery: pop to a state that can shift error, then shift it.

    The location of the shifted error symbol spans the popped entries and the lookahead.
    The lookahead is discarded when no token has been shifted since the last recovery.
    Before anything is popped, states that can only reduce are reduced (default reductions),
    so phrases completed just before the error are kept.
    Returns the errors so far if there is no such state.
    """
    e = h.env
    t = e._tables
    errors = e._errors
    if h.error is not None:
        errors = _add_err(errors, h.error)
    lo: Pos | None = None
    hi: Pos | None = None

    def cover(loc: Loc) -> None:
        nonlocal lo, hi
        if lo is None or loc.start.offset < lo.offset:
            lo = loc.start
        if hi is None or loc.end.offset > hi.offset:
            hi = loc.end

    top = e._top
    for _ in range(h._pop):
        cover(top.loc)
        assert top.below is not None
        top = top.below
    la = e._lookahead
    nest = 0
    if la is not None:
        cover(la.loc)
        if h._consume:
            la = None
        elif e._err_shifts == _ERR_SHIFTS:
            # Recovery just happened and this token still does not fit: discard it
            if la.kind == 0:
                return errors
            nest = max(e._nest + t.brackets[la.kind], 0)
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
                top = _reduce(_unread(e, top), red)._top
                continue
            except _ActionError as ex:
                errors = _add_err(errors, _action_error(ex, ex.loc))
                for _ in range(t.prods[red][1]):
                    cover(top.loc)
                    assert top.below is not None
                    top = top.below
                popped = True
                continue
        if top.below is None:
            return errors
        cover(top.loc)
        top = top.below
        popped = True
    if lo is None or hi is None:
        lo = hi = top.loc.end
    #@fx
    after = Env(t, _Frame(code, h._info, Loc(lo, hi), top, 0, top.states), la, e._externs, _ERR_SHIFTS, errors, nest, e._max_depth, top.states)
    #@plain
    #- after = Env(t, _Frame(code, h._info, Loc(lo, hi), top), la, e._externs, _ERR_SHIFTS, errors, nest, e._max_depth)
    #@end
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
    # Built directly: dataclasses.replace costs several times as much on this hot path
    #@fx
    x = [env._externs, *env._states]
    top = _reduce_frame(env._tables, env._top, prod, x, env._max_depth)
    states = _States._make(x[1:])
    return Env(env._tables, top._replace(states=states), env._lookahead, env._externs, env._err_shifts, env._errors, env._nest, env._max_depth,
               states, env._read, env._before)
    #@plain
    #- return Env(env._tables, _reduce_frame(env._tables, env._top, prod, env._externs, env._max_depth), env._lookahead, env._externs,
    #-            env._err_shifts, env._errors, env._nest, env._max_depth)
    #@end


def _reduce_frame(t: _ParseTables, f: _Frame, prod: int, externs: _t.Any, max_depth: int) -> _Frame:
    lhs, n, fn, nesting = t.prods[prod]
    if fn is _m_first and n == 1:
        # The production renames its one symbol: the value and location stay
        below = f.below
        assert below is not None
        return _Frame(_goto_row(t, below.state)[lhs], f.value, f.loc, below, f.depth)
    vals: list[_t.Any] = [None] * n
    locs: list[Loc] = [NO_LOC] * n
    depths = [0] * n
    for i in range(n - 1, -1, -1):
        vals[i] = f.value
        locs[i] = f.loc
        depths[i] = f.depth
        assert f.below is not None
        f = f.below
    loc = _covered(locs) if n else Loc(f.loc.end, f.loc.end)
    if any(v is _VOID for v in vals):
        # The action does not run without the values
        return _Frame(_goto_row(t, f.state)[lhs], _VOID, loc, f)
    depth = nesting[0] + max([depths[k] for k in nesting[1]], default=0) if nesting else depths[0] if n == 1 else 0
    if depth > max_depth:
        raise _nested_too_deep(max_depth, loc)
    try:
        value = fn(vals, locs, loc, externs)
    except ActionError as e:
        raise _host_error(e, loc) from None
    return _Frame(_goto_row(t, f.state)[lhs], value, loc, f, depth)


def _reduce_void(h: HandlingError, prod: int) -> Env:
    """The parser after a reduction whose action failed: it goes on without the value."""
    e = h.env
    lhs, n, *_ = e._tables.prods[prod]
    f = e._top
    end = start = f.loc.end
    for _ in range(n):
        if f.loc.start != f.loc.end:
            start = f.loc.start
        assert f.below is not None
        f = f.below
    errors = e._errors if h.error is None else _add_err(e._errors, h.error)
    #@fx
    e = _dc.replace(e, _errors=errors, _states=e._top.states)
    #@plain
    #- e = _dc.replace(e, _errors=errors)
    #@end
    return _push(e, _goto_row(e._tables, f.state)[lhs], _VOID, Loc(start, end), f)


# The reductions one terminal may cause when it is only tried. With more, it counts as taken: an error
# must not cost a walk down a stack as deep as the input is long for each terminal.
_TRIAL_STEPS = 1000


def _feed(t: _ParseTables, top: _Frame, kind: int, most: int = _TRIAL_STEPS) -> "_Frame | None":
    """Run the reductions terminal kind causes, at most `most` (-1: any number), and shift it, on states only (no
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
        if steps == most:
            return top
        steps += 1
        lhs, n, *_ = t.prods[-code - 2]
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


def _describe(t: _ParseTables, at: list[int], kinds: list[int], named: list[int]) -> tuple[str, bool]:
    """What a message says that the states at expect, whose terminals are kinds ("": nothing), and whether that
    is a single category. A category stands for its terminals only if all of them are in kinds; the others are
    named if they are in named."""
    names: list[str] = []
    left = set(kinds)
    rest = set(named)
    for name, terms in [c for s in at for c in _categories(t, s)]:
        if all(k in kinds for k in terms) and not left.isdisjoint(terms):
            left.difference_update(terms)
            rest.difference_update(terms)
            if name not in names:
                names.append(name)
    single = len(names) == 1 and not rest
    names += [t.term_names[k] for k in sorted(rest)]
    if not names or len(names) > _MAX_ALTERNATIVES:
        return "", False
    desc = _text(names[0])
    for i, name in enumerate(names[1:], 2):
        desc = _msg("{0}, {1}" if i < len(names) else "{0} or {1}", desc, _text(name))
    return desc, single


def _unexpected(desc: str, ctx: str, found: str) -> str:
    """The message about a token where desc ("": too much to say) is expected after ctx."""
    ctx = _quote(ctx)
    if not desc:
        return _msg("unexpected {0} after {1}", found, ctx) if ctx else _msg("unexpected {0}", found)
    if not ctx:
        return _msg("expected {0}, found {1}", desc, found)
    return _msg("expected {0} after {1}, found {2}", desc, ctx, found)


def _syntax_error(env: Env) -> SyntaxErrorInfo:
    #@fx
    if env._before is not None:
        env = env._before
    #@end
    la = env._lookahead
    assert la is not None
    t = env._tables
    s = env._top.state
    found = "end of input" if la.kind == 0 else t.term_names[la.kind]
    kinds = _expected(env)
    #@fx
    named = _named(t, kinds)
    #@plain
    #- named = kinds
    #@end
    # Tokens whose insertion would let the parser take the lookahead
    fits = []
    for k in kinds:
        if k > 1:
            f = _feed(t, env._top, k)
            if f is not None and _feed(t, f, la.kind) is not None:
                fits.append(k)
    desc, single = _describe(t, [s], kinds, named)
    if single or len(fits) != 1:
        msg = _unexpected(desc, _context(t, s), _text(found))
    elif la.kind == 0:
        msg = _msg("expected {0} at end of input", _text(t.term_names[fits[0]]))
    else:
        msg = _msg("expected {0} before {1}", _text(t.term_names[fits[0]]), _text(found))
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
                    msg = _msg("{0}; {1} at {2} has no matching {3}", msg, _text(_symbol(t, fr.state)), str(p), _text(t.term_names[b]))
                break
            if pending.pop() != b:
                break
        fr = fr.below
    return _error(la.loc, msg, [t.term_names[k] for k in named], found)


#@fx
def _shiftable(t: _ParseTables, states: list[int], kind: int) -> bool:
    """Whether the parser can shift a terminal after the reductions that it causes, on the states of the stack."""
    # The stack is the first n of states, then more
    n = len(states)
    more: list[int] = []
    while True:
        code = _row(t, more[-1] if more else states[n - 1]).get(kind)
        if code is None or code >= -1:
            return code is not None
        lhs, size, _, _ = t.prods[-code - 2]
        above = min(size, len(more))
        del more[len(more) - above :]
        n -= size - above
        more.append(_goto_row(t, more[-1] if more else states[n - 1])[lhs])


def _fast(tables: _ParseTables, state: int, it: _abc.Iterator[Token], externs: _Host, max_depth: int) -> "tuple[bool, object]":
    """The parsing loop without checkpoints: a mutable stack, no intermediate objects. Returns (True, value) on
    acceptance, and False at the first error."""
    action = tables.action
    goto = tables.goto
    prods = tables.prods
    states = [state]
    values: list[_t.Any] = [None]
    locs: list[Loc] = [NO_LOC]
    depths = [0]
    push_s, push_v, push_l, push_d = states.append, values.append, locs.append, depths.append
    reducing, act_default = tables.reducing, tables.act_default
    # The next token, once it is read
    tok: Token | None = None
    # The terminal as which it is read, and whether that is decided
    kind = -1
    decided = False
    bases, reads, steps, width = tables.bases, tables.reads, tables.steps, len(tables.bases)
    while True:
        if state >= reducing:
            lhs, n, fn, nesting = prods[act_default[state]]
        else:
            if tok is None:
                tok = next(it, None)
                if tok is None:
                    raise _Unreachable()
                kind = tok.kind
                if kind == 1:
                    return False, None
                decided = kind not in bases
            code = None
            if not decided:
                at = reads[state * width + bases[kind]]
                if at:
                    count = steps[at]
                    if count == 0:
                        # Whichever way it is read. Then look again
                        code = -steps[at + 1] - 2
                    else:
                        for y in steps[at + 1 : at + 1 + count]:
                            if y & 1 and not _shiftable(tables, states, y >> 1):
                                continue
                            try:
                                if tables.guard(y >> 1, tok.value, tok.loc, externs):
                                    kind = y >> 1
                                    break
                            except (ActionError, _ActionError):
                                return False, None
                        decided = True
                else:
                    decided = True
            if code is None:
                code = action[state].get(kind)
            if code is None:
                # The row may have been _PENDING, even if another thread has made it since
                code = _row(tables, state).get(kind)
                if code is None:
                    return False, None
            if code >= 0:
                state = code
                push_s(code)
                push_v(tok.value)
                push_l(tok.loc)
                push_d(0)
                tok = None
                continue
            if code == -1:
                return True, values[-1]
            lhs, n, fn, nesting = prods[-code - 2]
        if fn is _m_first and n == 1:
            # The production renames its one symbol: the value and location stay
            state = goto[states[-2]][lhs]
            states[-1] = state
            continue
        if n:
            vals = values[-n:]
            ls = locs[-n:]
            loc = ls[0] if n == 1 else _covered(ls)
            del states[-n:], values[-n:], locs[-n:]
        else:
            vals = []
            ls = []
            end = locs[-1].end
            loc = Loc(end, end)
            if goto[state] is _PENDING:
                # Nothing has looked at its action row
                _fill(tables, state)
        if nesting is None:
            depth = depths[-1] if n == 1 else 0
        else:
            depth = 0
            for k in nesting[1]:
                if depths[k] > depth:
                    depth = depths[k]
            depth += nesting[0]
        try:
            if depth > max_depth:
                raise _nested_too_deep(max_depth, loc)
            value = fn(vals, ls, loc, externs)
        except (ActionError, _ActionError):
            return False, None
        state = goto[states[-1]][lhs]
        push_s(state)
        push_v(value)
        push_l(loc)
        if n:
            del depths[-n:]
        push_d(depth)


#@plain
#- def _fast(tables: _ParseTables, state: int, it: _abc.Iterator[Token], externs: object, max_depth: int) -> "tuple[bool, object, Token | None]":
#-     """The parsing loop without checkpoints: a mutable stack, no intermediate objects.
#-
#-     Returns (True, value, None) on acceptance. At the first error it returns (False, checkpoint, token):
#-     the checkpoint is the one the checkpoint API would have reached there, so recovery and messages
#-     are unchanged. For an error token from the lexer, the checkpoint is InputNeeded and the token is
#-     still to be offered; otherwise the token is None."""
#-     action = tables.action
#-     goto = tables.goto
#-     prods = tables.prods
#-     states = [state]
#-     values: list[_t.Any] = [None]
#-     locs: list[Loc] = [NO_LOC]
#-     depths = [0]
#-     push_s, push_v, push_l, push_d = states.append, values.append, locs.append, depths.append
#-     reducing, act_default = tables.reducing, tables.act_default
#-     # The next token, once it is read
#-     tok: Token | None = None
#-     kind = -1
#-     while True:
#-         if state >= reducing:
#-             lhs, n, fn, nesting = prods[act_default[state]]
#-         else:
#-             if tok is None:
#-                 tok = next(it, None)
#-                 if tok is None:
#-                     raise _Unreachable()
#-                 kind = tok.kind
#-                 if kind == 1:
#-                     return False, InputNeeded(_env_of(tables, states, values, locs, None, externs, depths, max_depth)), tok
#-             code = action[state].get(kind)
#-             if code is None:
#-                 # The row may have been _PENDING, even if another thread has made it since
#-                 code = _row(tables, state).get(kind)
#-                 if code is None:
#-                     seen = _known(tables, tok)
#-                     if seen is not tok:
#-                         return False, InputNeeded(_env_of(tables, states, values, locs, None, externs, depths, max_depth)), seen
#-                     return False, _decide(_env_of(tables, states, values, locs, tok, externs, depths, max_depth)), None
#-             if code >= 0:
#-                 state = code
#-                 push_s(code)
#-                 push_v(tok.value)
#-                 push_l(tok.loc)
#-                 push_d(0)
#-                 tok = None
#-                 continue
#-             if code == -1:
#-                 return True, values[-1], None
#-             lhs, n, fn, nesting = prods[-code - 2]
#-         if fn is _m_first and n == 1:
#-             # The production renames its one symbol: the value and location stay
#-             state = goto[states[-2]][lhs]
#-             states[-1] = state
#-             continue
#-         if n:
#-             sts = states[-n:]
#-             vals = values[-n:]
#-             ls = locs[-n:]
#-             loc = ls[0] if n == 1 else _covered(ls)
#-             del states[-n:], values[-n:], locs[-n:]
#-         else:
#-             sts = []
#-             vals = []
#-             ls = []
#-             end = locs[-1].end
#-             loc = Loc(end, end)
#-             if goto[state] is _PENDING:
#-                 # The state only reduces: nothing has looked at its action row
#-                 _fill(tables, state)
#-         if nesting is None:
#-             depth = depths[-1] if n == 1 else 0
#-         else:
#-             depth = 0
#-             for k in nesting[1]:
#-                 if depths[k] > depth:
#-                     depth = depths[k]
#-             depth += nesting[0]
#-         try:
#-             if depth > max_depth:
#-                 raise _nested_too_deep(max_depth, loc)
#-             value = fn(vals, ls, loc, externs)
#-         except (ActionError, _ActionError) as e:
#-             info = _action_error(e, loc)
#-             env = _env_of(tables, states + sts, values + vals, locs + ls, tok, externs, depths, max_depth)
#-             s = states[-1] if not n else sts[-1]
#-             return False, HandlingError(env, info, info, n, _reduction(tables, s, kind), False), None
#-         state = goto[states[-1]][lhs]
#-         push_s(state)
#-         push_v(value)
#-         push_l(loc)
#-         if n:
#-             del depths[-n:]
#-         push_d(depth)
#-
#-
#- def _reduction(t: _ParseTables, state: int, kind: int) -> int:
#-     """The production by which the state reduces before terminal kind."""
#-     return t.act_default[state] if state >= t.reducing else -_row(t, state)[kind] - 2
#-
#-
#- def _env_of(t: _ParseTables, states: list[int], values: list[_t.Any], locs: list[Loc], la: Token | None, externs: object, depths: list[int], max_depth: int) -> Env:
#-     """The persistent Env of a mutable stack."""
#-     f: _Frame | None = None
#-     for s, v, l, d in zip(states, values, locs, depths):
#-         f = _Frame(s, v, l, f, d)
#-     assert f is not None
#-     return Env(t, f, la, externs, _max_depth=max_depth)
#-
#-
#@end
# How many errors the parse functions look for if the caller does not say
_MAX_ERRORS = 100

_Tokens = _abc.Iterable[Token]


#@fx
def _run(tables: _ParseTables, state: int, tokens: _abc.Callable[[], _Tokens], max_errors: int, max_depth: int, x: _Host) -> tuple[object, _abc.Sequence[SyntaxErrorInfo]]:
    """Parse, and go on after errors, up to max_errors of them (0: the default): the value (_VOID: none) and
    the errors. tokens gives the tokens from the first one on, each time it is called.

    In the fast loop there is one version of the states of the handlers, the current one, in x. To go on after
    an error takes those there were at every frame of the stack, so the parse starts again, with the loop that
    keeps them. (Actions and conversions are pure.)"""
    max_depth = max_depth if max_depth > 0 else _MAX_DEPTH
    cp = _start(tables, state, x).with_max_depth(max_depth)
    it = iter(tokens())
    ok, r = _fast(tables, state, it, x, max_depth) if _SPEEDUPS is None else _SPEEDUPS.parse(tables, state, it, x, max_depth)
    return (r, ()) if ok else _go_on(tables, cp, iter(tokens()), max_errors if max_errors > 0 else _MAX_ERRORS)


#@plain
#- def _run(tables: _ParseTables, state: int, tokens: _Tokens, max_errors: int, max_depth: int, externs: object) -> tuple[object, _abc.Sequence[SyntaxErrorInfo]]:
#-     """Parse, and go on after errors, up to max_errors of them (0: the default): the value (_VOID: none) and
#-     the errors."""
#-     it = iter(tokens)
#-     max_depth = max_depth if max_depth > 0 else _MAX_DEPTH
#-     ok, r, tok = _fast(tables, state, it, externs, max_depth) if _SPEEDUPS is None else _SPEEDUPS.parse(tables, state, it, externs, max_depth)
#-     if ok:
#-         return r, ()
#-     cp = _t.cast(Checkpoint, r)
#-     if tok is not None:
#-         cp = _decide(_offered(_t.cast(InputNeeded, cp).env, tok))
#-     return _go_on(tables, cp, it, max_errors if max_errors > 0 else _MAX_ERRORS)
#-
#-
#@end
def _full(cp: Checkpoint, limit: int) -> "FrozenList[SyntaxErrorInfo] | None":
    """The errors, if there are as many as the caller wants."""
    last = None
    if isinstance(cp, (InputNeeded, AboutToReduce)):
        env = cp.env
    elif isinstance(cp, Shifting):
        env = cp.after
    elif isinstance(cp, HandlingError):
        env, last = cp.env, cp.error
    else:
        return None
    errors = env._errors if last is None else _add_err(env._errors, last)
    return None if errors is None or errors[2] < limit else _errs_list(errors)[:limit]


def _go_on(t: _ParseTables, cp: Checkpoint, it: _abc.Iterator[Token], limit: int) -> tuple[object, FrozenList[SyntaxErrorInfo]]:
    """The rest of a parse, from the first error on.

    With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is
    tried first. If neither helps, the parser still goes on to find more errors, but there is no value
    then: it leaves out a token of a lexical error, does without the value of an action that failed, and
    makes up tokens where one is missing. Actions run only where all their values are there."""
    # The last token read
    last = cp.env._lookahead if isinstance(cp, (HandlingError, AboutToReduce)) else None

    def read() -> Token:
        nonlocal last
        tok = next(it, None)
        if tok is None:
            if last is None:
                raise _Unreachable()
            # EOF again. (It may have been made an ERROR token.)
            tok = Token(0, None, Loc(last.loc.end, last.loc.end), "")
        last = _known(t, tok)
        return last

    # Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
    pending: list[Token | _Insert] = []
    buf: list[Token] = []
    # The token after a repair is not repaired again: an action may fail there, and the parser would
    # find the same repair for ever. So this counts the tokens offered since the last repair.
    since = 2
    # The token being shifted is made up
    void = False
    # There is no value at the end
    lost = False
    while True:
        errors = _full(cp, limit)
        if errors is not None:
            return _VOID, errors
        if isinstance(cp, InputNeeded):
            e = cp.env
            if pending:
                nxt = pending.pop(0)
                if isinstance(nxt, _Insert):
                    # If an action failed since the repair, the stack may be another one, where the nonterminal has no place
                    to = _goto_row(t, e._top.state).get(nxt.nt)
                    if to is None:
                        continue
                    cp = _decide(_push(e, to, nxt.value, nxt.loc, e._top))
                else:
                    void = lost
                    #@fx
                    # It is plain, whatever its guards say
                    cp = _decide(_dc.replace(_offered(e, nxt), _read=nxt.kind))
                    #@plain
                    #- cp = _decide(_offered(e, nxt))
                    #@end
            else:
                since += 1
                cp = _decide(_offered(e, buf.pop(0) if buf else read()))
        elif isinstance(cp, Shifting) and void:
            void = False
            e = cp.after
            cp = _decide(_dc.replace(e, _top=e._top._replace(value=_VOID)))
        elif isinstance(cp, (Shifting, AboutToReduce)):
            cp = cp.resume()
        elif isinstance(cp, HandlingError):
            may = not cp._consume and since >= 2 and not pending and _unfit(cp.env)
            env = _try_repair(cp, True, pending, buf, read) if may and t.repair else None
            if env is not None:
                since = 0
                cp = InputNeeded(env)
                continue
            env = _leave(cp)
            if env is not None:
                cp = _decide(env)
                continue
            if t.recovers:
                r = _try_recover(cp)
                if isinstance(r, Checkpoint):
                    cp = r
                    continue
            lost = True
            if cp._consume:
                # The parser without the lookahead. What follows from that is not reported for some tokens
                cp = InputNeeded(_dc.replace(cp.env, _lookahead=None, _err_shifts=_ERR_SHIFTS))
                continue
            if cp._reduce is not None:
                cp = _decide(_reduce_void(cp, cp._reduce))
                continue
            env = _try_repair(cp, False, pending, buf, read) if may else None
            if env is not None:
                since = 0
                cp = InputNeeded(env)
            else:
                cp = _recover(cp)
        elif isinstance(cp, Accepted):
            return _VOID if lost else cp.value, cp.errors[:limit]
        elif isinstance(cp, Rejected):
            return _VOID, cp.errors[:limit]
        else:
            raise _Unreachable()


# ---------------- Repairs ----------------
#
# At a syntax error, look for the cheapest edit at the error point: delete some of the next tokens, then
# insert symbols. Costs 1 to _REPAIR_COST are tried in turn, and for each the number of deletions from 0 up;
# insertions are enumerated depth-first in symbol order (nonterminals with #[missing] first, as they stand
# for whole phrases, then terminals, each by number). A repair fits if the parser takes the next
# _REPAIR_CHECK tokens after it (or accepts). Of those of the smallest cost, the one with which it gets
# furthest in the next _REPAIR_TOKENS tokens is taken, or else the first. A repair whose value is kept
# (#[repair]) inserts only what has no value or a #[missing] one. The search stops after _REPAIR_BUDGET
# shifts and reductions, which are only simulated, so every language finds the same repair.

_REPAIR_COST = 3
_REPAIR_CHECK = 3
_REPAIR_TOKENS = 12
_REPAIR_BUDGET = 4000


class _Insert(_t.NamedTuple):
    """A nonterminal a repair inserts: pushed onto the stack with its #[missing] value."""

    nt: int
    value: object
    loc: Loc


def _repair_step(t: _ParseTables, top: _Frame, kind: int, budget: int) -> "tuple[int, _Frame, int]":
    """Feed a terminal on states only: 0 after a shift, 1 on accept, 2 on an error or without a budget; the
    frame, and the budget that is left."""
    while True:
        budget -= 1
        code = _row(t, top.state).get(kind)
        if code is None or budget < 0:
            return 2, top, budget
        if code == -1:
            return 1, top, budget
        if code >= 0:
            return 0, _Frame(code, None, NO_LOC, top), budget
        lhs, n, *_ = t.prods[-code - 2]
        f: _Frame | None = top
        for _ in range(n):
            assert f is not None
            f = f.below
        assert f is not None
        top = _Frame(_goto_row(t, f.state)[lhs], None, NO_LOC, f)


class _LrTrial:
    """The stacks that a repair is tried on: here one, in _GlrTrial all that are alive. Nothing but states."""

    __slots__ = ("t",)

    def __init__(self, t: _ParseTables) -> None:
        self.t = t

    def step(self, top: _t.Any, kind: int, budget: int) -> "tuple[int, _t.Any, int]":
        return _repair_step(self.t, top, kind, budget)

    def goto(self, top: _t.Any, nt: int) -> _t.Any:
        """Push a nonterminal. None if it has no place there."""
        to = _goto_row(self.t, top.state).get(nt)
        return None if to is None else _Frame(to, None, NO_LOC, top)


def _repair_search(t: _ParseTables, keep: bool, stacks: "_LrTrial | _GlrTrial", top: _t.Any, toks: list[Token]) -> "tuple[int, list[int]] | None":
    """The repair at the error: (number of tokens deleted, symbols inserted: a terminal k as k, a
    nonterminal n as -n - 1), or None. toks are the erroneous token and the ones after it."""
    terms = t.repair_terms
    cands = [-n - 1 for n, _ in t.repair_nts] if keep else []
    cands += [k for k in range(2, len(terms)) if terms[k] != -1 and not (keep and terms[k] == -3)]
    budget = _REPAIR_BUDGET
    end = len(toks)
    # The best repair so far, and the token that it gets to
    reach = -1
    best: tuple[int, list[int]] | None = None

    #@fx
    def furthest(top: _t.Any, i: int) -> int:
        """The token that the parser gets to from token i, if a token is taken in any reading."""
        nonlocal budget
        far = i
        if i < end:
            for k in _readings(t, toks[i].kind):
                st, after, budget = stacks.step(top, k, budget)
                far = max(far, i if st == 2 else end if st == 1 else furthest(after, i + 1))
                if far == end:
                    break
        return far

    #@end
    def check(top: _t.Any, d: int, seq: list[int]) -> bool:
        """Look at a repair. True if none can be better."""
        nonlocal budget, reach, best
        #@fx
        i = furthest(top, d)
        #@plain
        #- i = d
        #- while i < end:
        #-     st, top, budget = stacks.step(top, toks[i].kind, budget)
        #-     if st == 2:
        #-         break
        #-     i = i + 1 if st == 0 else end
        #@end
        if i >= min(end, d + _REPAIR_CHECK) and i > reach:
            reach, best = i, (d, seq)
        return i == end

    def dfs(top: _t.Any, n: int, seq: list[int], d: int) -> bool:
        nonlocal budget
        if n == 0:
            return check(top, d, seq)
        for c in cands:
            if budget <= 0:
                return True
            if c >= 0:
                st, after, budget = stacks.step(top, c, budget)
                if st != 0:
                    continue
            else:
                budget -= 1
                after = stacks.goto(top, -c - 1)
                if after is None:
                    continue
            if dfs(after, n - 1, seq + [c], d):
                return True
        return False

    for cost in range(1, _REPAIR_COST + 1):
        for d in range(cost + 1):
            if d > 0 and (d >= end or toks[d - 1].kind == 0):
                break
            if dfs(top, cost - d, [], d):
                return best
        if best is not None:
            break
    return best


def _unfit(env: Env) -> bool:
    """Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
    input repairs."""
    la, s = env._lookahead, env._top.state
    #@fx
    return la is not None and s < env._tables.reducing and env._read is not None and env._read not in _row(env._tables, s)
    #@plain
    #- return la is not None and s < env._tables.reducing and la.kind not in _row(env._tables, s)
    #@end


def _try_repair(h: HandlingError, keep: bool, pending: "list[Token | _Insert]", buf: list[Token], read: _abc.Callable[[], Token]) -> Env | None:
    """Repair the error of h if possible: record it, drop the lookahead and see _apply_repair."""
    e = h.env
    t = e._tables
    assert e._lookahead is not None
    #@fx
    x = [e._externs, *e._states]
    #@plain
    #- x = e._externs
    #@end
    how = _apply_repair(t, keep, _LrTrial(t), e._top, e._lookahead, pending, buf, read, x)
    if how is None:
        return None
    errors = e._errors if h.error is None else _add_err(e._errors, _repaired(h.error, keep, how))
    return _dc.replace(_unread(e, e._top), _lookahead=None, _errors=errors)


def _repaired(info: SyntaxErrorInfo, keep: bool, how: str) -> SyntaxErrorInfo:
    return _error(info.loc, _msg("{0} (repaired by {1})", _said(info), how), info.expected, info.found) if keep else info


def _apply_repair(
    t: _ParseTables,
    keep: bool,
    stacks: "_LrTrial | _GlrTrial",
    top: _t.Any,
    la: Token,
    pending: "list[Token | _Insert]",
    buf: list[Token],
    read: _abc.Callable[[], Token],
    externs: _t.Any,
) -> str | None:
    """Look for a repair before the token la. If there is one, drop the deleted tokens (la and the
    first ones of buf, which holds tokens read ahead), queue the inserted symbols in pending, and say
    what it does. None if there is no repair. keep: the value is kept.
    The tokens looked at end at the end of input or before a lexer error token."""
    toks = [la]
    while len(toks) < _REPAIR_TOKENS and toks[-1].kind != 0:
        k = len(toks) - 1
        if k == len(buf):
            buf.append(read())
        if buf[k].kind == 1:
            break
        toks.append(buf[k])
    found = _repair_search(t, keep, stacks, top, toks)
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
                v = None if code < 0 or not keep else t.prods[code][2]([], [], loc, externs)
                inserted.append(Token(c, v, loc, ""))
            else:
                p = next(p for n, p in t.repair_nts if n == -c - 1)
                inserted.append(_Insert(-c - 1, t.prods[p][2]([], [], loc, externs), loc))
    except (ActionError, _ActionError):
        return None
    names = " ".join([_text(t.term_names[c] if c >= 0 else t.nt_names[-c - 1]) for c in seq])
    deleted = " ".join([_text(t.term_names[tok.kind] if tok.kind != 0 else "end of input") for tok in toks[:d]])
    # The deleted tokens: the lookahead and the first d - 1 read-ahead tokens
    if d > 0:
        del buf[: d - 1]
    else:
        buf.insert(0, la)
    pending.extend(inserted)
    if not deleted:
        return _msg("inserting {0}", names)
    if not names:
        return _msg("deleting {0}", deleted)
    return _msg("replacing {0} with {1}", deleted, names)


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
    __slots__ = ("num", "state", "to", "leaf", "derivs", "score", "best", "ties", "done", "void", "value", "loc", "depth")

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
        # There is no value: it has a token made up to find more errors, or its action failed
        self.void = False
        self.depth = 0
        # Set when the score is: the first of the best readings, and how many there are
        self.best: _GDeriv
        self.ties: int
        # Set when it is done
        self.value: object
        self.loc: Loc


class _GWork:
    """Reductions so far, how many there may be, and the number of edges."""

    __slots__ = ("done", "max", "num")

    def __init__(self, max: int = 0) -> None:
        self.done = 0
        self.max = max
        self.num = 0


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
    # for each token, besides those that a symbol was pushed on for, which have no such edge.)
    def find(node: _GNode, k: int) -> None:
        if k == 0 or node.edges and node.edges[0].leaf is not None:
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


def _glr_reduce(t: _ParseTables, live: list[_GNode], kind: int, work: _GWork) -> list[_GNode] | None:
    """Make every reduction that terminal kind allows on the stacks that end in the nodes live. These and
    the nodes the reductions lead to, or None if there are too many."""
    frontier = list(live)
    first = len(live)
    at = live[0].at
    end = live[0].end
    num = work.num
    queue: list[tuple[_GNode, int, _GEdge | None, int]] = []
    empty: list[_GEdge] = []
    for n in live:
        for code in _glr_actions(t, n.state, kind):
            if code <= -2:
                queue.append((n, -code - 2, None, num))
    qi = 0
    while qi < len(queue):
        n, p, via, bound = queue[qi]
        qi += 1
        lhs, size, *_ = t.prods[p]
        paths = _glr_paths(n, size, via, bound, empty, work)
        if work.done > work.max:
            return None
        for pred, kids in paths:
            s2 = _goto_row(t, pred.state)[lhs]
            d = _GDeriv(p, kids, pred.end)
            m = None
            # Not one of live: if a repair inserted a nonterminal, that is a phrase of its own
            for i in range(first, len(frontier)):
                if frontier[i].state == s2:
                    m = frontier[i]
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
    work.num = num
    return frontier


def _glr_push(to: list[_GNode], n: _GNode, state: int, tok: Token, work: _GWork) -> None:
    """Push a symbol on the stacks that end in n: to its state in to, or into a new node there."""
    for m in to:
        if m.state == state:
            break
    else:
        m = _GNode(state, tok.loc.end, n.at + 1)
        to.append(m)
    _GEdge(work.num, m, n, tok, [])
    work.num += 1


def _glr_shift(t: _ParseTables, frontier: list[_GNode], tok: Token, work: _GWork) -> list[_GNode]:
    """The nodes after a terminal: none if no stack takes it."""
    to: list[_GNode] = []
    for n in frontier:
        for code in _glr_actions(t, n.state, tok.kind):
            if code >= 0:
                _glr_push(to, n, code, tok, work)
    return to


def _glr_insert(t: _ParseTables, frontier: list[_GNode], nt: int, tok: Token, work: _GWork) -> list[_GNode]:
    """The nodes after a nonterminal, whose value is in tok."""
    to: list[_GNode] = []
    for n in frontier:
        s = _goto_row(t, n.state).get(nt)
        if s is not None:
            _glr_push(to, n, s, tok, work)
    return to


class _GlrTrial:
    """As _LrTrial. A stack is the list of the nodes that the stacks end in. What is added to the graph for
    this leads to its nodes, but nothing there leads to it."""

    __slots__ = ("t", "work")

    def __init__(self, t: _ParseTables, num: int) -> None:
        self.t = t
        self.work = _GWork()
        self.work.num = num

    def step(self, top: _t.Any, kind: int, budget: int) -> "tuple[int, _t.Any, int]":
        budget -= 1
        if budget < 0:
            return 2, None, budget
        work = self.work
        work.done, work.max = 0, budget
        nodes = _glr_reduce(self.t, top, kind, work)
        budget -= work.done
        if nodes is None:
            return 2, None, budget
        if any(-1 in _glr_actions(self.t, n.state, kind) for n in nodes):
            return 1, nodes, budget
        to = _glr_shift(self.t, nodes, Token(kind, None, NO_LOC, ""), work)
        return 0 if to else 2, to, budget

    def goto(self, top: _t.Any, nt: int) -> _t.Any:
        return _glr_insert(self.t, top, nt, Token(0, None, NO_LOC, ""), self.work) or None


def _glr_takes(t: _ParseTables, live: list[_GNode], kind: int, work: _GWork) -> bool | None:
    """Whether a stack that ends in one of the nodes live takes terminal kind. None if this takes more
    reductions than there may be."""
    nodes = _glr_reduce(t, live, kind, work)
    if nodes is None:
        return None
    return any(code >= -1 for n in nodes for code in _glr_actions(t, n.state, kind))


def _glr_syntax_error(t: _ParseTables, frontier: list[_GNode], live: list[_GNode], tok: Token, num: int) -> SyntaxErrorInfo:
    """live: the nodes of the frontier before the reductions that the token caused. What they take is
    expected. What was just read is that of the first stack that died."""
    kind = tok.kind
    dead = [n for n in frontier if not _glr_actions(t, n.state, kind)] or frontier
    s = dead[0].state
    found = "end of input" if kind == 0 else t.term_names[kind]

    def takes(k: int) -> bool:
        work = _GWork(_TRIAL_STEPS)
        work.num = num
        return _glr_takes(t, live, k, work) is not False

    kinds = [k for k in range(len(t.term_names)) if k != 1 and takes(k)]
    desc, _ = _describe(t, [s] + [n.state for n in frontier], kinds, kinds)
    return _error(tok.loc, _unexpected(desc, _context(t, s), _text(found)), [t.term_names[k] for k in kinds], found)


def _glr_span(e: _GEdge) -> Loc:
    """The input an edge covers, following its first reading (for ambiguity reports)."""

    at = e
    while at.leaf is None and at.derivs[0].kids:
        at = at.derivs[0].kids[-1]
    end = at.derivs[0].end if at.leaf is None else at.leaf.loc.end
    # The first token that is not empty
    todo = [e]
    while todo:
        e = todo.pop()
        if e.leaf is None:
            todo.extend(reversed(e.derivs[0].kids))
        elif e.leaf.loc.start != e.leaf.loc.end:
            return Loc(e.leaf.loc.start, end)
    return Loc(end, end)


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


def _glr_eval(t: _ParseTables, root: _GEdge, errors: list[SyntaxErrorInfo], limit: int, max_depth: int, externs: object, seen: "_Seen | None") -> object:
    """Run the actions of the chosen readings, children first and left to right (as an LR parser would).
    What has no value because of an error is void, and so is what it is a part of, whose action does not
    run. The value (_VOID: none); errors gets the errors, up to limit. If only what the
    readings are made of is asked for (seen), that an action fails is no error."""
    # After a syntax error, only the input as repaired may be ambiguous: the first reading does
    first = bool(errors)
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
            if seen is not None:
                seen(True, e.leaf.kind, e.loc)
            continue
        d = e.best
        info = None
        if e.ties > 1 and not first:
            e.loc = _glr_span(e)
            name = t.nt_names[t.prods[d.prod][0]]
            info = _error(e.loc, _msg("ambiguous input: {0} ways to read this as {1}", str(e.ties), _text(name)), (), "")
        else:
            pending = [k for k in d.kids if not k.done]
            if pending:
                stack.extend(reversed(pending))
                continue
            locs = [k.loc for k in d.kids]
            loc = e.loc = _covered(locs) if locs else Loc(d.end, d.end)
            if seen is not None:
                seen(False, d.prod, loc)
            for k in d.kids:
                if k.void:
                    e.void = True
                    break
            else:
                _, size, fn, nesting = t.prods[d.prod]
                if nesting is None:
                    e.depth = d.kids[0].depth if size == 1 else 0
                else:
                    e.depth = nesting[0] + max([d.kids[size + k].depth for k in nesting[1]], default=0)
                try:
                    if e.depth > max_depth:
                        raise _nested_too_deep(max_depth, loc)
                    e.value = fn([k.value for k in d.kids], locs, loc, externs)
                except (ActionError, _ActionError) as ex:
                    if seen is None:
                        info = _action_error(ex, loc)
                    else:
                        e.void = True
                        e.depth = 0
        if info is not None:
            e.void = True
            e.depth = 0
            errors.append(info)
            if len(errors) >= limit:
                return _VOID
        e.done = True
        stack.pop()
    return _VOID if root.void else root.value


class _Glr:
    """The GLR parser between two tokens."""

    __slots__ = ("t", "work", "history", "error_places", "err_shifts", "nest", "pending", "buf")

    def __init__(self, t: _ParseTables, state: int) -> None:
        self.t = t
        self.work = _GWork()
        # The nodes that the stacks end in after each symbol that was pushed. Nothing changes them, so the
        # parser can go back to any of them.
        self.history = [[_GNode(state, NO_LOC.end, 0)]]
        # For places in it, what error_place found from there
        self.error_places: dict[int, int | None] = {}
        # As in Env
        self.err_shifts = 0
        self.nest = 0
        # Repairs, as in _go_on
        self.pending: list[Token | _Insert] = []
        self.buf: list[Token] = []

    def limited(self) -> _GWork:
        """For what is only tried"""
        work = _GWork(_TRIAL_STEPS)
        work.num = self.work.num
        return work

    def error_place(self) -> int | None:
        """The last place where a stack takes the error symbol, and which is not within brackets that were
        closed since. What is found is kept for the places that were looked at, so each is looked at once."""
        known = self.error_places
        seen = []
        found = None
        i = len(self.history) - 1
        while i >= 0:
            if i in known:
                found = known[i]
                break
            seen.append(i)
            if _glr_takes(self.t, self.history[i], 1, self.limited()):
                found = i
                break
            # Past the brackets that end here
            closed = min(self.bracket(i), 0)
            i -= 1
            while closed < 0 and i >= 0:
                closed += self.bracket(i)
                i -= 1
        for i in seen:
            known[i] = found
        return found

    def leave_place(self, kind: int) -> tuple[int, bool] | None:
        """Where the parser goes on if the token ends what has the error, as _leave: the place, and whether
        the error symbol comes first there."""
        t = self.t
        closes = t.brackets[kind] == -1
        if not (closes or t.recovers):
            return None
        work = self.limited()
        closed = 0
        left = False
        for i in range(len(self.history) - 1, -1, -1):
            if closed == 0:
                if closes:
                    takes = _glr_takes(t, self.history[i], kind, work)
                    if takes is None:
                        return None
                    if takes:
                        return i, False
                if (closes or left) and i + 1 < len(self.history):
                    # Whether a stack takes the error symbol, and then the token
                    work.done += 1
                    nodes = _glr_reduce(t, self.history[i], 1, work)
                    if nodes is None:
                        return None
                    to = _glr_shift(t, nodes, Token(1, None, NO_LOC, ""), work)
                    takes = _glr_takes(t, to, kind, work) if to else False
                    if takes is None:
                        return None
                    if takes:
                        return i, True
            work.done += 1
            if work.done > work.max:
                return None
            closed += self.bracket(i)
            if closed > 0:
                r = t.error[self.history[i][0].state]
                if not t.recovers or t.shared.err_bracket[r] == kind or _in_category(t, t.shared.err_inside[r], kind):
                    return None
                closed = 0
                left = True
        return None

    def bracket(self, place: int) -> int:
        """1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0"""
        b = self.t.shared.err_bracket[self.t.error[self.history[place][0].state]]
        return (b > 0) - (b < 0)

    def back(self, place: int) -> None:
        for i in range(place + 1, len(self.history)):
            self.error_places.pop(i, None)
        del self.history[place + 1 :]

    def recover(self, tok: Token, info: SyntaxErrorInfo) -> bool:
        """Go back to the last place that takes the error symbol, and shift it instead of what was read
        since and, if it is discarded, the token. As _try_recover."""
        # Recovery just happened and this token still does not fit: discard it
        again = tok.kind != 1 and self.err_shifts == _ERR_SHIFTS
        if again and tok.kind == 0:
            return False
        place = self.error_place()
        if place is None:
            return False
        self.nest = max(self.nest + self.t.brackets[tok.kind], 0) if again else 0
        self.shift_error(place, tok.loc, info)
        self.err_shifts = _ERR_SHIFTS
        if not again and tok.kind != 1:
            self.buf.insert(0, tok)
        return True

    def shift_error(self, place: int, last: Loc, info: SyntaxErrorInfo) -> None:
        """Go back to the place, and shift the error symbol instead of what was read since and what is at last."""
        start = last.start
        if place + 1 < len(self.history):
            leaf = self.history[place + 1][0].edges[0].leaf
            assert leaf is not None
            start = leaf.loc.start
        self.back(place)
        work = _GWork(_REPAIR_BUDGET)
        work.num = self.work.num
        nodes = _glr_reduce(self.t, self.history[-1], 1, work)
        assert nodes is not None
        self.history.append(_glr_shift(self.t, nodes, Token(1, info, Loc(start, last.end), ""), work))
        self.work.num = work.num


# Gets what the chosen readings are made of: the tokens (True) and productions (False)
_Seen = _abc.Callable[[bool, int, Loc], None]


def _glr_run(
    t: _ParseTables, state: int, tokens: _Tokens, max_errors: int, limit: int, max_depth: int, externs: object, seen: _Seen | None = None
) -> tuple[object, _abc.Sequence[SyntaxErrorInfo]]:
    """Parse with a GSS, and go on after errors as _go_on, up to max_errors of them: the value (_VOID: none)
    and the errors. limit: reductions per token. (0: the default for both.)"""
    limit = limit or _GLR_LIMIT
    max_errors = max_errors if max_errors > 0 else _MAX_ERRORS
    max_depth = max_depth if max_depth > 0 else _MAX_DEPTH
    it = iter(tokens)

    def read() -> Token:
        return _known(t, next(it))

    p = _Glr(t, state)
    work = p.work
    pending, buf = p.pending, p.buf
    errors: list[SyntaxErrorInfo] = []
    count = _GLR_TOKENS
    terms = len(t.term_names)
    # There is no value at the end
    lost = False
    while True:
        live = p.history[-1]
        made = False
        if pending:
            ins = pending.pop(0)
            if isinstance(ins, _Insert):
                p.history.append(_glr_insert(t, live, ins.nt, Token(0, ins.value, ins.loc, ""), work))
                continue
            tok = ins
            made = lost
        elif buf:
            tok = buf.pop(0)
        else:
            tok = next(it)
        kind = tok.kind
        if not 1 < kind < terms and kind != 0:
            tok = _known(t, tok)
            # An error token from the lexer has already been diagnosed
            info = _token_error(t, tok)
            errors.append(info)
            if len(errors) >= max_errors:
                return _VOID, errors
            if not (t.recovers and p.recover(tok, info)):
                # Leave it out
                lost = True
                p.err_shifts = _ERR_SHIFTS
            continue
        count += 1
        work.max = count * limit
        nodes = _glr_reduce(t, live, kind, work)
        if nodes is None:
            errors.append(_error(tok.loc, _msg("too ambiguous: gave up after {0} reductions", str(work.max)), (), ""))
            return _VOID, errors
        if kind == 0:
            for n in nodes:
                if -1 in _glr_actions(t, n.state, 0):
                    value = _glr_eval(t, n.edges[0], errors, max_errors, max_depth, externs, seen)
                    return _VOID if lost else value, errors
        to = _glr_shift(t, nodes, tok, work)
        if to:
            if made:
                for n in to:
                    for e in n.edges:
                        e.void = True
            p.history.append(to)
            if p.err_shifts:
                p.err_shifts -= 1
            continue
        # No stack takes the token. As in _go_on, right after an error this is not reported
        error = None
        if p.err_shifts == 0:
            error = _glr_syntax_error(t, nodes, live, tok, work.num)
            if len(errors) + 1 >= max_errors:
                errors.append(error)
                return _VOID, errors
        if t.repair:
            how = _apply_repair(t, True, _GlrTrial(t, work.num), live, tok, pending, buf, read, externs)
            if how is not None:
                if error is not None:
                    errors.append(_repaired(error, True, how))
                continue
        if error is not None:
            errors.append(error)
        if p.err_shifts == _ERR_SHIFTS and p.nest == 0:
            to_place = p.leave_place(kind)
            if to_place is not None:
                if to_place[1]:
                    # What was dropped ends where the last symbol ends
                    end = p.history[-1][0].end
                    p.shift_error(to_place[0], Loc(end, end), errors[-1])
                else:
                    p.back(to_place[0])
                buf.insert(0, tok)
                continue
        if t.recovers and p.recover(tok, errors[-1]):
            continue
        lost = True
        if _apply_repair(t, False, _GlrTrial(t, work.num), live, tok, pending, buf, read, externs) is None:
            return _VOID, errors


# #if dialects
# ---------------- Other dialects ----------------
#
# After a syntax error the text is read with the tables of the other configurations of the features,
# the nearest first, until one takes all of it. What that one uses and the chosen one does not have is why the
# text is an error: see docs/DESIGN.md §7.7. Reading runs no actions and makes no values but those of
# tokens. Every runtime does the same.


class _Dialects(_t.NamedTuple):
    """Conditions are numbers, 0 for what is in every dialect."""

    # The tables of a configuration
    table: _abc.Callable[[int], _ParseTables]
    lexer: _abc.Callable[[int], _LexTables]
    # What needs the condition ("": nothing to call it), and its text ("": something else is to blame)
    whens: tuple[tuple[str, str], ...]
    configs: int
    # holds[when * configs + config]: 1 if it holds
    holds: "_array.array[int]"
    # The condition of each production, and where it is in the grammar with those of its symbols
    prods: "_array.array[int]"
    live: "_array.array[int]"
    terms: "_array.array[int]"
    # The conditions of the states of the lexer that accept a skip with one
    skips: dict[int, int]
    # The configurations to try for each: as many for all
    tries: "_array.array[int]"

    def has(self, when: int, config: int) -> bool:
        return when == 0 or self.holds[when * self.configs + config] != 0

    def implies(self, a: int, b: int) -> bool:
        """Whether the condition a is enough for b."""
        return all(self.has(b, k) or not self.has(a, k) for k in range(self.configs))

    def note(self, chosen: int, notes: "list[_Note]", at: Loc, w: int) -> None:
        """Add a place that needs a condition, unless the chosen dialect has it. If something else that begins there
        needs one too, only the stronger one counts, by the better name."""
        if self.has(w, chosen):
            return
        for i, (loc, u) in enumerate(notes):
            if loc.start.offset == at.start.offset:
                enough, needed = self.implies(u, w), self.implies(w, u)
                if needed and (not enough or self.whens[w][0]):
                    notes[i] = (loc, w)
                if enough or needed:
                    return
        notes.append((at, w))


def _load_dialects(table: _abc.Callable[[int], _ParseTables], lexer: _abc.Callable[[int], _LexTables], whens: tuple[tuple[str, str], ...], data: str) -> _Dialects:
    holds, prods, live, terms, skips, tries = _arrays(data)
    return _Dialects(table, lexer, whens, len(holds) // len(whens), holds, prods, live, terms, dict(zip(skips[::2], skips[1::2])), tries)


# A place that needs a condition, by its number
_Note = tuple[Loc, int]


class _Skip(_t.NamedTuple):
    """A piece of the text that a lexer skips: one match, or all until the lexical context that it enters is left."""

    # Where it starts and ends
    start: int
    end: int
    # The skips in it that the chosen dialect does not have
    notes: list[_Note]


def _skips(d: _Dialects, chosen: int, l: _LexTables, text: str) -> list[_Skip]:
    """What the lexer skips in the text."""
    out: list[_Skip] = []
    data = _encode(text)[0]
    n = len(l.trans) // len(l.accept)
    far = _Far()
    pos = START_POS
    # The piece that is being read: where it starts, and what is in it
    piece: tuple[int, list[_Note]] | None = None
    #@if contexts
    # The lexical contexts that were entered; how many there are around the piece, and around the last noted skip
    # while its context lasts (-1: there is none)
    stack: list[int] = []
    around, noted = 0, -1
    #@end
    last = 0
    while last < len(data):
        start = last
        #@if contexts
        state = l.starts[stack[-1]] if stack else l.start
        last, code = far.match(l, state, data, start)
        #@else
        #@- state = l.start
        #@- last, code = far.match(l, data, start)
        #@end
        for i in range(start, last):
            state = l.trans[state * n + l.byte_class[data[i]]]
        last = max(last, start + 1)
        end = _advance(data, pos, start, last)
        #@if contexts
        depth = len(stack)
        kind, _, step = l.special[code - l.special_from] if code >= l.special_from else (code, 0, 0)
        if step > 1:
            stack.append(step - 2)
        elif step and stack:
            stack.pop()
        #@else
        #@- kind = code
        #@end
        #@if kept
        skip = kind == 1 or kind >= l.kinds
        #@else
        #@- skip = kind == 1
        #@end
        if skip:
            if piece is None:
                piece = pos.offset, []
                #@if contexts
                around = depth
                #@end
            #@if contexts
            w = d.skips.get(state, 0) if noted < 0 else 0
            #@else
            #@- w = d.skips.get(state, 0)
            #@end
            if not d.has(w, chosen):
                piece[1].append((Loc(pos, end), w))
                #@if contexts
                noted = depth
            if len(stack) <= noted:
                noted = -1
            if len(stack) <= around:
                out.append(_Skip(piece[0], end.offset, piece[1]))
                piece = None
            #@else
            #@- out.append(_Skip(piece[0], end.offset, piece[1]))
            #@- piece = None
            #@end
        else:
            piece = None
            #@if contexts
            noted = -1
            #@end
        pos = end
    return out


def _note_skips(d: _Dialects, chosen: int, other: int, text: str) -> list[_Note]:
    """The skips of the text as another dialect that the chosen one does not have, unless it skips the same text."""
    if not d.skips or d.lexer(chosen) is d.lexer(other):
        return []
    theirs = [p for p in _skips(d, chosen, d.lexer(other), text) if p.notes]
    if not theirs:
        return []
    notes: list[_Note] = []
    mine = iter(_skips(d, chosen, d.lexer(chosen), text))
    # What the chosen dialect skips without a token between
    start = end = 0
    for p in theirs:
        while end < p.end:
            q = next(mine, None)
            if q is None:
                break
            if q.start != end:
                start = q.start
            end = q.end
        if start > p.start or end < p.end:
            notes += p.notes
    return notes


def _relex(l: _LexTables, text: str, externs: object) -> _abc.Iterator[Token]:
    #@if kept
    return _lex(l, text, externs, None)
    #@else
    #@- return _lex(l, text, externs)
    #@end


# #end
# #if lr-dialects
# A symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1; the tokens it
# stands for, from the first up to the second number; and how many phrases were found up to its end
_Span = tuple[int, int, int, int]


# The work that explaining takes: each phrase is explained once, and at most this many times part of the text is read
_MAX_READS = 1000


class _Phrase(_t.NamedTuple):
    """A phrase of a production that the chosen dialect does not have."""

    prod: int
    span: _Span
    parts: list[_Span]
    # The first phrase in it
    start: int


class _Reading:
    """The text read as another dialect, against the tables of the chosen one."""

    def __init__(self, d: _Dialects, chosen: int) -> None:
        self.d, self.chosen, self.t = d, chosen, d.table(chosen)
        self.tokens: list[tuple[int, Loc]] = []
        # Inner ones and those further left first
        self.phrases: list[_Phrase] = []
        # The symbols on the stack of the other dialect
        self.symbols: list[_Span] = []
        # Stacks of states: each state with the index of the one below it, the bottom with its own
        self.stacks: list[tuple[int, int]] = []
        # For each nonterminal, once it is known, a state that can go on after it and the one that this leads to.
        # What a phrase can be does not depend on the state
        self.starts: dict[int, tuple[int, int] | None] = {}
        # How many parts were read
        self.reads = 0

    def shift(self, kind: int) -> None:
        """The other dialect reads the last token, as this terminal."""
        end = len(self.tokens)
        self.symbols.append((kind, end - 1, end, len(self.phrases)))

    def reduce(self, prod: int, lhs: int, n: int, at: int) -> None:
        """The other dialect reads the last n symbols as the nonterminal, before the token at."""
        symbols = self.symbols
        base = len(symbols) - n
        parts = symbols[base:]
        del symbols[base:]
        upto = len(self.phrases)
        span = (-lhs - 1, parts[0][1] if n else at, at, upto)
        if not self.d.has(self.d.live[prod], self.chosen):
            span = (*span[:3], upto + 1)
            self.phrases.append(_Phrase(prod, span, parts, symbols[-1][3] if symbols else 0))
        symbols.append(span)

    def notes(self, state: int, end: int) -> list[_Note]:
        """What the chosen dialect does not have, at most _MAX_ERRORS. end: the number of tokens before the end of input."""
        d, notes = self.d, _t.cast("list[_Note]", [])
        # Phrases that the chosen dialect does not have, the first one last, each with the token where it fails (None:
        # its condition says nothing)
        todo = self.read(state, None, (0, 0, end, len(self.phrases)), 0)[::-1]
        # Of each phrase: 1 once it was explained, 2 with a token
        explained = bytearray(len(self.phrases))
        while todo and len(notes) < _MAX_ERRORS:
            k, at = todo.pop()
            # (One that contains it may have it too)
            how = 1 if at is None else 2
            if explained[k] >= how:
                continue
            explained[k] = how
            prod, span, parts, start = self.phrases[k]
            if at is not None:
                d.note(self.chosen, notes, self.tokens[at][1] if span[1] <= at < span[2] else self.loc(span), d.prods[prod])
            inner: list[tuple[int, int | None]] = []
            for part in parts:
                sym, first, last, upto = part
                if sym >= 0:
                    d.note(self.chosen, notes, self.loc(part), d.terms[sym])
                else:
                    known = self.start(-sym - 1)
                    if known is not None:
                        inner += self.read(*known, part, start)
                    else:
                        # The chosen dialect does not have the nonterminal at all. So its productions are not what is
                        # missing, but for the one with the token
                        inner.append((upto - 1, at if at is not None and first <= at < last else None))
                start = upto
            todo += reversed(inner)
        return notes

    def start(self, nt: int) -> "tuple[int, int] | None":
        if nt not in self.starts:
            t = self.t
            self.starts[nt] = next(((s, _goto_row(t, s)[nt]) for s in range(len(t.goto_row)) if nt in _goto_row(t, s)), None)
        return self.starts[nt]

    def loc(self, span: _Span) -> Loc:
        _, first, last, _ = span
        start = self.tokens[first][1].start
        return Loc(start, self.tokens[last - 1][1].end if last > first else start)

    def read(self, state: int, goal: int | None, span: _Span, start: int) -> "list[tuple[int, int | None]]":
        """Read the tokens of the span as the chosen dialect does, from the state, up to goal (None: the whole text).
        Where that fails, a phrase of the other dialect is why, which counts as read then. Gives these, each with the
        token. start: the first phrase in the span."""
        found: list[tuple[int, int | None]] = []
        self.reads += 1
        if self.reads > _MAX_READS:
            return found
        self.stacks = [(state, 0)]
        _, first, last, upto = span
        # The stack before each token
        before = [0] * (last - first + 1)
        i = first
        while len(found) < _MAX_ERRORS:
            top, kind = before[i - first], self.tokens[i][0]
            if i < last:
                after = self.take(top, kind, kind)
                if after is not None:
                    i += 1
                    before[i - first] = after
                    continue
            elif self.take(top, 0, 0) is not None if goal is None else self.ends(top, goal, kind):
                break
            # The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token that
            # it does not have must be in the phrase
            new = i < last and not self.d.has(self.d.terms[kind], self.chosen)
            for k in range(start, upto):
                sym, f, e, _ = self.phrases[k].span
                if f <= i <= e and not (e == i and new):
                    after = self.take(before[f - first], sym, self.tokens[f][0])
                    if after is not None:
                        break
            else:
                # Only precedences differ
                break
            found.append((k, i))
            start = k + 1
            i = e
            before[i - first] = after
        return found

    def take(self, top: int, sym: int, nxt: int) -> int | None:
        """The stack after the symbol, or None if it does not fit. nxt: the terminal that causes the reductions before a
        nonterminal."""
        t = self.t
        for _ in range(_TRIAL_STEPS):
            state = self.stacks[top][0]
            code = _row(t, state).get(nxt)
            if sym < 0:
                to = _goto_row(t, state).get(-sym - 1)
            elif code is None:
                return None
            elif code == -1:
                return top
            else:
                to = code if code >= 0 else None
            if to is not None:
                self.stacks.append((to, top))
                return len(self.stacks) - 1
            below = self.reduced(top, code)
            if below is None:
                return None
            top = below
        return None

    def ends(self, top: int, goal: int, nxt: int) -> bool:
        """Whether what is on the stack is a phrase that leads to the state goal."""
        for _ in range(_TRIAL_STEPS):
            state, below = self.stacks[top]
            if state == goal and below == 0 and top != 0:
                return True
            after = self.reduced(top, _row(self.t, state).get(nxt))
            if after is None:
                return False
            top = after
        return False

    def reduced(self, top: int, code: int | None) -> int | None:
        """The stack after a reduction: by the code, if it is one, else by the production that the state reduces by most
        often (what follows a phrase may not be possible where it is read here). None if there is none, or not on this
        stack."""
        t, state = self.t, self.stacks[top][0]
        if code is not None and code <= -2:
            prod = -code - 2
        elif any(c <= -2 for c in _row(t, state).values()):
            prod = t.act_default[state]
        else:
            return None
        lhs, n, *_ = t.prods[prod]
        for _i in range(n):
            if top == 0:
                return None
            top = self.stacks[top][1]
        to = _goto_row(t, self.stacks[top][0]).get(lhs)
        if to is None:
            return None
        self.stacks.append((to, top))
        return len(self.stacks) - 1


#@fx
def _try(d: _Dialects, chosen: int, other: int, state: int, text: str, limits: tuple[int, int], x: _t.Any) -> list[_Note] | None:
    """Read the text as the dialect `other` from the start state, and note what the chosen one does not have.
    None if it is an error there too. The actions run, since what a token is may depend on their effects, and an error
    of one is an error."""
    t, l = d.table(other), d.lexer(other)
    r = _Reading(d, chosen)
    host = x()
    tokens = iter(_relex(l, text, host[0]))
    cp: Checkpoint = _start(t, state, host).with_max_depth(limits[1])
    while True:
        if isinstance(cp, InputNeeded):
            tok = next(tokens)
            if tok.kind == 1:
                return None
            r.tokens.append((tok.kind, tok.loc))
            cp = _decide(_offered(cp.env, tok))
        elif isinstance(cp, Shifting):
            kind = _t.cast(int, cp.before._read)
            r.tokens[-1] = (kind, r.tokens[-1][1])
            r.shift(kind)
            cp = cp.resume()
        elif isinstance(cp, AboutToReduce):
            lhs, n, *_ = t.prods[cp.production]
            r.reduce(cp.production, lhs, n, len(r.tokens) - (cp.env._lookahead is not None))
            cp = cp.resume()
        elif isinstance(cp, Accepted):
            return r.notes(state, len(r.tokens) - 1) + _note_skips(d, chosen, other, text)
        else:
            return None


#@plain
#- def _try(d: _Dialects, chosen: int, other: int, state: int, text: str, limits: tuple[int, int], externs: object) -> list[_Note] | None:
#-     """Read the text as the dialect `other` from the start state, and note what the chosen one does not have.
#-     None if it is an error there too."""
#-     t, l = d.table(other), d.lexer(other)
#-     r = _Reading(d, chosen)
#-     stack = [state]
#-     for tok in _relex(l, text, externs):
#-         kind, _, loc, _ = tok
#-         if kind == 1:
#-             return None
#-         at = len(r.tokens)
#-         r.tokens.append((kind, loc))
#-         while True:
#-             code = _row(t, stack[-1]).get(kind)
#-             if code is None:
#-                 return None
#-             if code == -1:
#-                 return r.notes(state, at) + _note_skips(d, chosen, other, text)
#-             if code >= 0:
#-                 stack.append(code)
#-                 r.shift(kind)
#-                 break
#-             lhs, n, *_ = t.prods[-code - 2]
#-             r.reduce(-code - 2, lhs, n, at)
#-             del stack[len(stack) - n :]
#-             stack.append(_goto_row(t, stack[-1])[lhs])
#-     return None
#-
#-
#@end
# #end
# #if glr-dialects
def _try(d: _Dialects, chosen: int, other: int, state: int, text: str, limits: tuple[int, int], externs: object) -> list[_Note] | None:
    """Read the text as the dialect `other` from the start state, and note what the chosen one does not have.
    None if it is an error there too. The actions do run: which reading is the best is known only then."""
    notes: list[_Note] = []

    def seen(token: bool, i: int, loc: Loc) -> None:
        if len(notes) < _MAX_ERRORS:
            d.note(chosen, notes, loc, d.terms[i] if token else d.prods[i])

    if _glr_run(d.table(other), state, _relex(d.lexer(other), text, externs), 1, limits[0], limits[1], externs, seen)[1]:
        return None
    return notes + _note_skips(d, chosen, other, text)


# #end
# #if dialects
def _dialect(d: _Dialects, chosen: int, state: int, text: str, limits: tuple[int, int], externs: object) -> tuple[int, list[SyntaxErrorInfo]] | None:
    """The nearest dialect that takes the text, and why the chosen one does not, in the order of the text (at most
    _MAX_ERRORS): the first with reasons, else the first (only precedences may differ). None if there is none.
    limits: of a GLR parser and of the depth."""
    n = len(d.tries) // d.configs
    first = None
    for other in d.tries[chosen * n : chosen * n + n]:
        notes: list[_Note] | None = _try(d, chosen, other, state, text, limits, externs)
        if not notes:
            if notes is not None and first is None:
                first = other
            continue
        notes.sort(key=lambda n: n[0].start.offset)
        why = []
        for loc, w in notes[:_MAX_ERRORS]:
            what, when = d.whens[w]
            message = _msg("{0} requires {1}", _text(what), _text(when)) if what else _msg("requires {0}", _text(when))
            why.append(_error(loc, message, (), ""))
        return other, why
    return None if first is None else (first, [])


def _run_dialects(
    parse: "_abc.Callable[[int], tuple[_t.Any, _abc.Sequence[SyntaxErrorInfo]]]", d: _Dialects, chosen: int, state: int, text: str, max_errors: int, limits: tuple[int, int], x: object, lenient: Level | None
) -> "tuple[tuple[_t.Any, _abc.Sequence[SyntaxErrorInfo]], list[Report]]":
    """Parse the text as the chosen dialect. If it is of another one, the errors say so, or with a level it is
    parsed as that: the value with the errors, and the reports of that level. x: what actions get, or a function
    that makes it if there are effects."""
    value, errors = r = parse(chosen)
    # An error that an action made has no `found`
    if all(not e.found for e in errors):
        return r, []
    other = _dialect(d, chosen, state, text, limits, x)
    if other is None:
        return r, []
    config, why = other
    if lenient is None:
        if not why:
            return r, []
        why += [e for e in errors if not e.found]
        why.sort(key=lambda e: e.loc.start.offset)
        return (value, FrozenList(why[: max_errors if max_errors > 0 else _MAX_ERRORS])), []
    out = _Reporter(None)
    if lenient is not Level.NONE:
        # (If it is not known why, the errors tell where)
        for e in why or [e for e in errors if e.found]:
            out.add(lenient, None, _said(e), e.loc)
    return parse(config), out.out


# #end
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


def _sexp(value: object, desc: _Desc, info: dict[type, _SexpInfo]) -> str:
    out: list[str] = []
    # What is left to write, the next last: text, or a value (not recursive: values may be nested deeper than Python's stack)
    todo: "list[str | tuple[object, _Desc]]" = [(value, desc)]
    while todo:
        x = todo.pop()
        if isinstance(x, str):
            out.append(x)
            continue
        v, d = x
        if d == "?":
            if v is None:
                out.append("None")
                continue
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
            out.append(str(v))
        elif d == "f":
            out.append(repr(v))
        elif d == "b":
            out.append("true" if v else "false")
        elif d == "s":
            assert isinstance(v, str)
            out.append(_sexp_str(v))
        elif d == "u":
            out.append("()")
        elif d == "l":
            assert isinstance(v, Loc)
            out.append(f"@{v.start.line}:{v.start.col}-{v.end.line}:{v.end.col}")
        elif d == "N":
            if isinstance(v, _enum.Enum):
                out.append(v.name)
                continue
            name, kind, fields = info[type(v)]
            if not fields and kind != "r":
                out.append(name)
                continue
            out.append(("{" if kind == "r" else "(") + name)
            todo.append("}" if kind == "r" else ")")
            for attr, label, fd in reversed(fields):
                todo.append((getattr(v, attr), fd))
                todo.append(f" :{label} " if label else " ")
        elif v is None:  # an option
            out.append("None")
        elif d[0] == "S" or d[0] == "O":
            out.append("(Some ")
            todo.append(")")
            todo.append((getattr(v, "value") if d[0] == "S" else v, d[1]))
        elif d[0] == "M":
            assert isinstance(v, Map)
            out.append("(Map")
            todo.append(")")
            for k, y in reversed(list(v.items())):
                todo += [")", (y, d[2]), " ", (k, d[1]), " ("]
        else:
            items: "list[tuple[object, _Desc]]" = []
            if d[0] == "L":
                assert isinstance(v, FrozenList)
                items = [(y, d[1]) for y in v]
            else:
                assert isinstance(v, tuple)
                items = list(zip(v, d[1]))
            out.append("[" if d[0] == "L" else "#(")
            todo.append("]" if d[0] == "L" else ")")
            for k in range(len(items) - 1, -1, -1):
                todo.append(items[k])
                if k:
                    todo.append(" ")
    return "".join(out)


# ---------------------------------------------------------------------------
# end of polypact runtime
# ---------------------------------------------------------------------------
