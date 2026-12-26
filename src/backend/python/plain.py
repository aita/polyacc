# ---------------------------------------------------------------------------
# polypact runtime (Python, plain). Generated code; do not edit.
# ---------------------------------------------------------------------------


@_dc.dataclass
class Pos:
    """A source position. offset is an index into the text, a str; line / col are 1-based (col counts characters)."""

    offset: int
    line: int
    col: int


@_dc.dataclass
class Loc:
    """Half-open range [start, end)."""

    start: Pos
    end: Pos


START_POS = Pos(0, 1, 1)
NO_LOC = Loc(START_POS, START_POS)


@_dc.dataclass
class SyntaxErrorInfo:
    """One lexical, syntax or action error."""

    loc: Loc
    message: str
    expected: list[str]
    found: str


class ParseError(Exception):
    """Raised by the parse functions, for the first error."""

    def __init__(self, error: SyntaxErrorInfo) -> None:
        p = error.loc.start
        super().__init__(f"{p.line}:{p.col}: {error.message}")
        self.error = error


class ActionError(Exception):
    """Raised by extern implementations to report an error at the current rule (or token)."""

    def __init__(self, message: str) -> None:
        super().__init__(message)
        self.message = message


class _ActionError(Exception):
    """An error of an action, at a location."""

    def __init__(self, message: str, loc: Loc) -> None:
        super().__init__(message)
        self.message = message
        self.loc = loc


class Value:
    """A value on the parser's stack. There is a class `V_...` for each type, with the value in `v`. The value of
    a token that has none is `Value()`."""


@_dc.dataclass
class V_SyntaxErrorInfo(Value):
    v: SyntaxErrorInfo


@_dc.dataclass
class Token:
    kind: int
    value: Value
    loc: Loc
    text: str

#@@SHARED@@
#@@PARSER@@
# ---------------- Lexing ----------------


def _advance(data: bytes, pos: Pos, start: int, end: int) -> Pos:
    """The position of data[end], if pos is that of data[start]."""
    offset, line, col = pos.offset, pos.line, pos.col
    for i in range(start, end):
        b = data[i]
        if b & 0xC0 != 0x80:
            offset += 1
            col += 1
            if b == 10:
                line += 1
                col = 1
    return Pos(offset, line, col)


# #if !compact
def _match(data: bytes, start: int, seen: set[int]) -> tuple[int, int]:
# #end
# #if compact
def _match(data: bytes, start: int, seen: set[int], first: int) -> tuple[int, int]:
# #end
    """The longest token from start on, as in _lex: its end, and its kind or 0. The scan may look far ahead for
    nothing: a comment that is never closed is known to be none only at the end of the input. So that the next one
    does not do this again, what such a scan came through (every 32 bytes, a position and state after which no token
    ended) is in seen, and a scan that comes there stops."""
    n = len(data)
    states = len(_LEX_ACCEPT)
    end = i = start
# #if !compact
    state = last = _LEX_START
# #end
# #if compact
    state = last = first
# #end
    kind = 0
    while i < n:
# #if !compact
        state = _LEX_TRANS[state][_LEX_CLASS[data[i]]]
# #end
# #if compact
        state = _LEX_TRANS[state].get(_LEX_CLASS[data[i]], _LEX_OTHER[state])
# #end
        if state == 0:
            break
        i += 1
        if _LEX_ACCEPT[state] != 0:
            kind = _LEX_ACCEPT[state]
            end = i
            last = state
        elif i & 31 == 0 and i * states + state in seen:
            break
    if i - end > 64:
        for j in range(end + 1, i):
# #if !compact
            last = _LEX_TRANS[last][_LEX_CLASS[data[j - 1]]]
# #end
# #if compact
            last = _LEX_TRANS[last].get(_LEX_CLASS[data[j - 1]], _LEX_OTHER[last])
# #end
            if j & 31 == 0:
                seen.add(j * states + last)
    return end, kind


# #if !compact
def _lex(text: str, externs: Externs) -> list[Token]:
# #end
# #if compact
def _lex(text: str, externs: Externs, first: int) -> list[Token]:
# #end
    """The tokens of text. The last one is EOF."""
    data, raw = _encode(text)
    n = len(data)
    out: list[Token] = []
    pos = START_POS
    end = 0
    # What _match remembers, which scans before far_end need
    seen: set[int] = set()
    far_end = 0
    while end < n:
        start = i = end
# #if !compact
        state = _LEX_START
# #end
# #if compact
        state = first
# #end
        kind = 0
        while i < n and start >= far_end:
# #if !compact
            state = _LEX_TRANS[state][_LEX_CLASS[data[i]]]
# #end
# #if compact
            state = _LEX_TRANS[state].get(_LEX_CLASS[data[i]], _LEX_OTHER[state])
# #end
            if state == 0:
                break
            i += 1
            if _LEX_ACCEPT[state] != 0:
                kind = _LEX_ACCEPT[state]
                end = i
        if i - end > 64 or start < far_end:
# #if !compact
            end, kind = _match(data, start, seen)
# #end
# #if compact
            end, kind = _match(data, start, seen, first)
# #end
            far_end = max(far_end, i)
        if kind == 0:
            # Lexical error: skip one character and hand an error token to the parser
            ch, width = _bad_char(raw, start)
            end = start + width
            loc = Loc(pos, _advance(data, pos, start, end))
            out.append(Token(1, _error(loc, f"unexpected character {_py_repr(ch)}", _py_repr(ch)), loc, ch))
        else:
            loc = Loc(pos, _advance(data, pos, start, end))
            if kind > 1:
                lexeme = raw[start:end].decode("utf-8", "surrogatepass")
                try:
                    out.append(Token(kind, _convert(kind, lexeme, loc, externs), loc, lexeme))
                except ActionError as e:
                    out.append(Token(1, _error(loc, e.message, _py_repr(lexeme)), loc, lexeme))
                except _ActionError as e:
                    out.append(Token(1, _error(e.loc, e.message, _py_repr(lexeme)), loc, lexeme))
        pos = loc.end
    out.append(Token(0, Value(), Loc(pos, pos), ""))
    return out


#@@PARSER@@
# ---------------- Parsing ----------------


def _error(loc: Loc, message: str, found: str) -> V_SyntaxErrorInfo:
    return V_SyntaxErrorInfo(SyntaxErrorInfo(loc, message, [], found))


# #if compact
def _action(t: _Tables, state: int, kind: int) -> int:
    """What the parser does in a state when this terminal is next."""
    code = _ACTIONS[t.actions[state]].get(kind, _NO_ACTION)
    if code == _NO_ACTION and kind in _REDUCED_ON[t.reduced_on[state]]:
        return -t.reduce[state] - 2
    return code


# #end
# #if !compact
def _feed(states: list[int], kind: int) -> list[int]:
# #end
# #if compact
def _feed(t: _Tables, states: list[int], kind: int) -> list[int]:
# #end
    """The states after the terminal is shifted, with the reductions it causes, or [] if it is an error. A
    terminal that causes very many reductions counts as taken."""
    states = states[:]
    for _ in range(1000):
# #if !compact
        code = _ACTIONS[_ACTION_ROW[states[-1]]].get(kind, _NO_ACTION)
# #end
# #if compact
        code = _action(t, states[-1], kind)
# #end
        if code == _NO_ACTION:
            return []
        if code == -1:
            return states
        if code >= 0:
            states.append(code)
            return states
        p = -code - 2
        if _PROD_LEN[p] > 0:
            del states[-_PROD_LEN[p] :]
# #if !compact
        states.append(_GOTOS[_GOTO_ROW[states[-1]]][_PROD_LHS[p]])
# #end
# #if compact
        states.append(_GOTOS[t.gotos[states[-1]]][_PROD_LHS[p]])
# #end
    return states


# #if fx
def _shiftable(t: _Tables, states: list[int], kind: int) -> bool:
    """Whether the parser can shift a terminal after the reductions that it causes, on the states of the stack."""
    # The stack is the first n of states, then more
    n = len(states)
    more: list[int] = []
    while True:
        code = _action(t, more[-1] if len(more) > 0 else states[n - 1], kind)
        if code >= -1 or code == _NO_ACTION:
            return code != _NO_ACTION
        p = -code - 2
        above = min(_PROD_LEN[p], len(more))
        if above > 0:
            del more[-above:]
        n -= _PROD_LEN[p] - above
        more.append(_GOTOS[t.gotos[more[-1] if len(more) > 0 else states[n - 1]]][_PROD_LHS[p]])


def _named(kinds: list[int]) -> list[int]:
    """The terminals of kinds that a message names: one that stands for a guarded occurrence adds nothing where
    its token is expected too, and several may have the same name."""
    names: list[str] = []
    out: list[int] = []
    for k in kinds:
        if _HIDDEN.get(k, -1) not in kinds and _TERM_NAMES[k] not in names:
            names.append(_TERM_NAMES[k])
            out.append(k)
    return out


def _describe(row: int, kinds: list[int], named: list[int]) -> tuple[str, bool]:
    """What a message says that a state expects, whose terminals are kinds ("": nothing), and whether that is
    a single category. A category stands for its terminals only if all of them are in kinds. The others are
    named if they are in named."""
    names: list[str] = []
    left = kinds
    rest = named
    for c in _EXPECTS[row]:
        name, terms = _CATEGORIES[c]
        if all(k in kinds for k in terms) and any(k in left for k in terms):
            left = [k for k in left if k not in terms]
            rest = [k for k in rest if k not in terms]
# #end
# #if plain-tokens
def _describe(row: int, kinds: list[int]) -> tuple[str, bool]:
# #end
# #if !compact
def _describe(state: int, kinds: list[int]) -> tuple[str, bool]:
# #end
# #if !fx
    """What a message says that the state expects, whose terminals are kinds ("": nothing), and whether that is
    a single category. A category stands for its terminals only if all of them are in kinds."""
    names: list[str] = []
    rest = kinds
# #end
# #if plain-tokens
    for c in _EXPECTS[row]:
# #end
# #if !compact
    for c in _EXPECTS[_ERROR_ROW[state]]:
# #end
# #if !fx
        name, terms = _CATEGORIES[c]
        if all(k in kinds for k in terms) and any(k in rest for k in terms):
            rest = [k for k in rest if k not in terms]
# #end
            if name not in names:
                names.append(name)
    single = len(names) == 1 and len(rest) == 0
    names = names + [_TERM_NAMES[k] for k in rest]
    if len(names) == 0 or len(names) > 8:
        return "", False
    if len(names) == 1:
        return names[0], single
    return ", ".join(names[:-1]) + " or " + names[-1], single


# #if !compact
def _syntax_error(states: list[int], locs: list[Loc], tok: Token) -> SyntaxErrorInfo:
# #end
# #if compact
def _syntax_error(t: _Tables, states: list[int], locs: list[Loc], tok: Token) -> SyntaxErrorInfo:
# #end
    """The error that the token does not fit."""
    state = states[-1]
    found = _TERM_NAMES[tok.kind]
# #if !compact
    kinds = [k for k in sorted(_ACTIONS[_ACTION_ROW[state]]) if k != 1 and len(_feed(states, k)) > 0]
# #end
# #if compact
    row = t.errors[state]
    kinds = [k for k in _ACTIONS[t.actions[state]]] + sorted(_REDUCED_ON[t.reduced_on[state]])
    kinds = [k for k in sorted(kinds) if k != 1 and len(_feed(t, states, k)) > 0]
# #end
    # Tokens whose insertion would let the parser take this one
    fits: list[int] = []
    for k in kinds:
# #if !compact
        if k > 1 and len(_feed(_feed(states, k), tok.kind)) > 0:
# #end
# #if compact
        if k > 1 and len(_feed(t, _feed(t, states, k), tok.kind)) > 0:
# #end
            fits.append(k)
# #if fx
    named = _named(kinds)
    desc, single = _describe(row, kinds, named)
# #end
# #if plain-tokens
    desc, single = _describe(row, kinds)
# #end
# #if compact
    before = _CONTEXTS[row]
# #end
# #if !compact
    desc, single = _describe(state, kinds)
    before = _CONTEXTS[_ERROR_ROW[state]]
# #end
    ctx = f" after {before}" if before != "" else ""
    if not single and len(fits) == 1:
        msg = f"expected {_TERM_NAMES[fits[0]]} " + ("at end of input" if tok.kind == 0 else f"before {found}")
    elif desc != "":
        msg = f"expected {desc}{ctx}, found {found}"
    else:
        msg = f"unexpected {found}{ctx}"
    # The innermost unclosed bracket, if inserting its closing bracket would fix the error
    pending: list[int] = []
    for i in range(len(states) - 1, 0, -1):
# #if !compact
        b = _BRACKETS[_ERROR_ROW[states[i]]]
# #end
# #if compact
        b = _BRACKETS[t.errors[states[i]]]
# #end
        if b < 0:
            pending.append(-b)
        elif b > 0:
            if len(pending) == 0:
                if b in fits:
                    p = locs[i].start
# #if !compact
                    msg += f"; {_OPENING[states[i]]} at {p.line}:{p.col} has no matching {_TERM_NAMES[b]}"
# #end
# #if compact
                    msg += f"; {t.opening[states[i]]} at {p.line}:{p.col} has no matching {_TERM_NAMES[b]}"
# #end
                break
            if pending.pop() != b:
                break
# #if !fx
    return SyntaxErrorInfo(tok.loc, msg, [_TERM_NAMES[k] for k in kinds], found)
# #end
# #if fx
    return SyntaxErrorInfo(tok.loc, msg, [_TERM_NAMES[k] for k in named], found)
# #end


# #if !compact
def _parse(tokens: list[Token], state: int, max_depth: int, externs: Externs) -> Value:
# #end
# #if plain-tokens
def _parse(t: _Tables, tokens: list[Token], state: int, max_depth: int, externs: Externs) -> Value:
# #end
# #if fx
def _parse(t: _Tables, tokens: list[Token], state: int, max_depth: int, externs: _Host) -> Value:
# #end
    """The value of the start rule that begins in the state. It stops at the first error."""
    states = [state]
    values = [Value()]
    locs = [NO_LOC]
    # How deep the values are nested
    depths = [0]
    end = tokens[-1].loc.end if len(tokens) > 0 else START_POS
    eof = Token(0, Value(), Loc(end, end), "")
    at = 0
# #if fx
    # The terminal as which the next token is read, and whether that is decided
    kind = -1
    decided = False
    # The states and locations before the first reduction that the parser made only because the token may be a
    # guarded one: if it is not, the error is about them
    before: list[int] = []
    before_locs: list[Loc] = []
# #end
    while True:
# #if !compact
        if state >= _REDUCING:
            # The state only reduces: that needs no token
            p = _REDUCE[state - _REDUCING]
# #end
# #if compact
        if state >= t.reducing:
            # The state only reduces: that needs no token
            p = t.reduce[state]
# #end
        else:
            tok = tokens[at] if at < len(tokens) else eof
            if tok.kind < 0 or tok.kind >= len(_TERM_NAMES):
                raise ParseError(SyntaxErrorInfo(tok.loc, f"unknown token kind {tok.kind}", [], _py_repr(tok.text)))
            if tok.kind == 1:
                found = tok.value
                raise ParseError(found.v if isinstance(found, V_SyntaxErrorInfo) else SyntaxErrorInfo(tok.loc, "invalid token", [], _py_repr(tok.text)))
# #if !compact
            code = _ACTIONS[_ACTION_ROW[state]].get(tok.kind, _NO_ACTION)
            if code == _NO_ACTION:
                raise ParseError(_syntax_error(states, locs, tok))
# #end
# #if plain-tokens
            code = _ACTIONS[t.actions[state]].get(tok.kind, _NO_ACTION)
            if code == _NO_ACTION:
                code = _action(t, state, tok.kind)
            if code == _NO_ACTION:
                raise ParseError(_syntax_error(t, states, locs, tok))
# #end
# #if fx
            code = _NO_ACTION
            if not decided:
                kind = tok.kind
                step = t.reads[state * len(_BASES) + _BASES[kind]] if kind in _BASES else 0
                count = _STEPS[step]
                if step > 0 and count == 0:
                    # A reduction, whichever way the token is read. Then look again
                    code = -_STEPS[step + 1] - 2
                    if len(before) == 0 and _action(t, state, kind) == _NO_ACTION:
                        before = states[:]
                        before_locs = locs[:]
                else:
                    decided = True
                    if step > 0:
                        try:
                            for y in _STEPS[step + 1 : step + 1 + count]:
                                if (y & 1 == 0 or _shiftable(t, states, y >> 1)) and _guard(y >> 1, tok.value, tok.loc, externs):
                                    kind = y >> 1
                                    break
                        except ActionError as e:
                            raise ParseError(SyntaxErrorInfo(tok.loc, e.message, [], "")) from None
                        except _ActionError as e:
                            raise ParseError(SyntaxErrorInfo(e.loc, e.message, [], "")) from None
            if code == _NO_ACTION:
                code = _ACTIONS[t.actions[state]].get(kind, _NO_ACTION)
            if code == _NO_ACTION:
                code = _action(t, state, kind)
            if code == _NO_ACTION:
                if len(before) > 0:
                    raise ParseError(_syntax_error(t, before, before_locs, tok))
                raise ParseError(_syntax_error(t, states, locs, tok))
# #end
            if code >= 0:
                state = code
                states.append(state)
                values.append(tok.value)
                locs.append(tok.loc)
                depths.append(0)
                at += 1
# #if fx
                decided = False
                before = []
                before_locs = []
# #end
                continue
            if code == -1:
                return values[-1]
            p = -code - 2
        if _PROD_SAME[p]:
            # The value, the location and the depth are those of the only symbol
            del states[-1]
# #if !compact
            state = _GOTOS[_GOTO_ROW[states[-1]]][_PROD_LHS[p]]
# #end
# #if compact
            state = _GOTOS[t.gotos[states[-1]]][_PROD_LHS[p]]
# #end
            states.append(state)
            continue
        n = _PROD_LEN[p]
        base = len(states) - n
        if n > 0:
            loc = _covered(locs[base:])
        else:
            loc = Loc(locs[-1].end, locs[-1].end)
        depth = 0
        for k in _PROD_NESTED[p]:
            depth = max(depth, depths[k])
        depth += _PROD_LEVELS[p]
        if depth > max_depth:
            raise ParseError(SyntaxErrorInfo(loc, f"nested too deeply: more than {max_depth} levels", [], ""))
        try:
            value = _ACTION_FNS[p](values[base:], locs[base:], loc, externs)
        except ActionError as e:
            raise ParseError(SyntaxErrorInfo(loc, e.message, [], "")) from None
        except _ActionError as e:
            raise ParseError(SyntaxErrorInfo(e.loc, e.message, [], "")) from None
        del states[base:], values[base:], locs[base:], depths[base:]
# #if !compact
        state = _GOTOS[_GOTO_ROW[states[-1]]][_PROD_LHS[p]]
# #end
# #if compact
        state = _GOTOS[t.gotos[states[-1]]][_PROD_LHS[p]]
# #end
        states.append(state)
        values.append(value)
        locs.append(loc)
        depths.append(depth)
#@@MAP@@
class _Map:
    """A `_SPEC` of the spec, which never changes: `set` and `remove` return another one.

    The versions of a map share one dict: the newest has it, each older one has the change that turns the dict
    back into that version, and the version after it. Using an older version moves the dict back to it. So the
    usual use, where only the newest version is used, costs a dict operation."""

    def __init__(self) -> None:
        self._dict: dict[_K, _V] = {}
        # Of a version that is not the newest: the key, its value here (none: it has no such key), the next one
        self._keys: list[_K] = []
        self._olds: list[_V] = []
        self._next: _Map | None = None

    def _root(self) -> dict[_K, _V]:
        path: list[_Map] = []
        m = self
        while m._next is not None:
            path.append(m)
            m = m._next
        d = m._dict
        while len(path) > 0:
            v = path.pop()
            k = v._keys[0]
            m._keys = [k]
            m._olds = [d[k]] if k in d else []
            m._next = v
            if len(v._olds) > 0:
                d[k] = v._olds[0]
            elif k in d:
                del d[k]
            v._keys = []
            v._olds = []
            v._next = None
            m = v
        return d

    def _after(self, k: _K) -> _Map:
        """The version after this one, before k is changed in the dict."""
        new = _Map()
        new._dict = self._dict
        self._keys = [k]
        self._olds = [self._dict[k]] if k in self._dict else []
        self._next = new
        return new

    def get(self, k: _K) -> _V | None:
        """The value of k, or None."""
        d = self._root()
        return d[k] if k in d else None

    def set(self, k: _K, v: _V) -> _Map:
        """This map with k bound to v."""
        d = self._root()
        new = self._after(k)
        d[k] = v
        return new

    def remove(self, k: _K) -> _Map:
        """This map without k."""
        d = self._root()
        if k not in d:
            return self
        new = self._after(k)
        del d[k]
        return new

    def items(self) -> list[tuple[_K, _V]]:
        """The entries, in no particular order."""
        return list(self._root().items())

    def __len__(self) -> int:
        return len(self._root())
