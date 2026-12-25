# ---------------------------------------------------------------------------
# polypact pyref runtime: a generic, table-driven parser that interprets the polypact IR
# (`polypact::ir::Ir`, embedded as JSON in IR_JSON above). Standard library only.
#
# It follows the runtime semantics of docs/IR.md: lexing, LR parsing with checkpoints, yacc-style
# recovery, repairs, GLR, syntax error messages, evaluation of the typed action IR, and reports.
# ---------------------------------------------------------------------------

import json as _json
import re as _re
import sys as _sys
from typing import NamedTuple as _NamedTuple

IR = _json.loads(IR_JSON)


class Pos(_NamedTuple):
    offset: int
    line: int
    col: int

    def __str__(self):
        return f"{self.line}:{self.col}"


class Loc(_NamedTuple):
    start: Pos
    end: Pos

    def __str__(self):
        return f"{self.start}-{self.end}"


START_POS = Pos(0, 1, 1)
NO_LOC = Loc(START_POS, START_POS)

# ---------------- Values ----------------


class _Unit:
    __slots__ = ()

    def __repr__(self):
        return "()"


UNIT = _Unit()


class Lst(tuple):
    """A list value"""


class Tup(tuple):
    """A tuple value"""


class Some:
    __slots__ = ("v",)

    def __init__(self, v):
        self.v = v


class Ctor:
    """A constructor of a variant type, with the location of the action that built it"""

    __slots__ = ("ty", "ctor", "args", "loc")

    def __init__(self, ty, ctor, args, loc):
        self.ty = ty
        self.ctor = ctor
        self.args = args
        self.loc = loc


class Map:
    """`Map<K, V>`: a persistent map. Each version owns its dict (copied on `set`/`remove`):
    simpler than the rerooted tables of the built-in targets, with the same results."""

    __slots__ = ("d",)

    def __init__(self, d=None):
        self.d = {} if d is None else d  # key identity -> (key, value)

    @staticmethod
    def ident(k):
        """A hashable identity of a key: an int, string, bool or enum value"""
        if isinstance(k, Ctor):
            return ("enum", k.ty, k.ctor)
        return (type(k).__name__, k)

    def get(self, k):
        e = self.d.get(Map.ident(k))
        return None if e is None else Some(e[1])

    def set(self, k, v):
        d = dict(self.d)
        d[Map.ident(k)] = (k, v)
        return Map(d)

    def remove(self, k):
        i = Map.ident(k)
        if i not in self.d:
            return self
        d = dict(self.d)
        del d[i]
        return Map(d)

    def items(self):
        """In key order: integers by value, strings by code point, false before true, enum
        constructors in declaration order"""

        def order(e):
            k = e[0]
            return k.ctor if isinstance(k, Ctor) else k

        return sorted(self.d.values(), key=order)


class Rec:
    __slots__ = ("ty", "fields")

    def __init__(self, ty, fields):
        self.ty = ty
        self.fields = fields


class _BNode:
    """A list under construction: a reversed linked list (None is empty)"""

    __slots__ = ("elem", "rest")

    def __init__(self, elem, rest):
        self.elem = elem
        self.rest = rest


class _BuilderNil:
    __slots__ = ()


BNIL = _BuilderNil()


def _builder_items(b):
    items = []
    while isinstance(b, _BNode):
        items.append(b.elem)
        b = b.rest
    items.reverse()
    return items


# ---------------- Messages ----------------

# The messages in other languages, by the English ones. With some, a message is made as a source that keeps
# its template and arguments apart (docs/IR.md, "Locales")
LOCALES = {l["name"]: {e[0]: e[1] for e in l["messages"]} for l in IR["locales"]}


def _fill(template, args):
    """The template with its arguments in place of {0}, {1}, ...; {{0} stands for the text {0}"""

    def place(m):
        if m[1]:
            return m[0][1:]
        k = int(m[2])
        return args[k] if k < len(args) else m[0]

    return _re.sub(r"\{(\{?)([0-9]+)\}", place, template)


def _quote(s):
    """Text that is not translated, as an argument of _msg"""
    return _re.sub("[\x01-\x04]", lambda m: "\x04" + chr(ord(m[0]) + 0x40), s) if LOCALES else s


def _text(s):
    """A message or a name without arguments"""
    return f"\x01{_quote(s)}\x03" if LOCALES else s


def _msg(template, *args):
    """A message: a template and its arguments, from _msg, _text and _quote"""
    return "\x01" + "\x02".join((template, *args)) + "\x03" if LOCALES else _fill(template, args)


def _render(source, table):
    if not LOCALES:
        return source
    stack = [[""]]
    for part in _re.split("([\x01-\x03]|\x04.)", source):
        if part == "\x01":
            stack.append([""])
        elif part == "\x02":
            stack[-1].append("")
        elif part == "\x03":
            t, *args = stack.pop()
            t = table.get(t, t)
            stack[-1][-1] += _fill(t, args) if args else t
        else:
            stack[-1][-1] += chr(ord(part[1]) - 0x40) if part[:1] == "\x04" else part
    return stack[0][0]


class SyntaxErrorInfo:
    """`source`: a message that _text or _msg made"""

    __slots__ = ("loc", "source", "message", "expected", "found")

    def __init__(self, loc, source, expected=(), found=""):
        self.loc = loc
        self.source = source
        self.message = _render(source, {})
        self.expected = tuple(expected)
        self.found = found

    def message_in(self, locale):
        return _render(self.source, LOCALES.get(locale, {}))

    def with_message(self, m):
        return SyntaxErrorInfo(self.loc, m, self.expected, self.found)

    def __str__(self):
        return f"{self.loc.start}: {self.message}"


class ParseError(Exception):
    """The errors, the reports of the check, and the value, if there is one all the same."""

    def __init__(self, errors, reports, has_value, value):
        self.errors, self.reports, self.has_value, self.value = errors, reports, has_value, value
        found = [*errors, *(r for r in reports if r.level == "error")]
        more = len(found) - 1
        m = found[0].source
        if more:
            m = _msg("{0} (and 1 more error)", m) if more == 1 else _msg("{0} (and {1} more errors)", m, str(more))
        self.loc, self.source = found[0].loc, m
        super().__init__(self.message_in(None))

    def message_in(self, locale):
        return f"{self.loc.start}: {_render(self.source, LOCALES.get(locale, {}))}"


class ActionError(Exception):
    """Raised by extern implementations: an error at the rule being reduced (or the token)."""

    def __init__(self, message):
        super().__init__(message)
        self.message = message


class _ActionError(Exception):
    """`message`: from _text or _msg"""

    def __init__(self, message, loc):
        super().__init__(message)
        self.message = message
        self.loc = loc


class Report(_NamedTuple):
    level: str
    diagnostic: object
    source: str
    loc: Loc

    @property
    def message(self):
        return _render(self.source, {})

    def message_in(self, locale):
        return _render(self.source, LOCALES.get(locale, {}))


def equals(a, b):
    """Structural equality (`==` in actions); constructors' locations are ignored."""
    if isinstance(a, Ctor):
        return isinstance(b, Ctor) and a.ty == b.ty and a.ctor == b.ctor and _all_eq(a.args, b.args)
    if isinstance(a, Rec):
        return isinstance(b, Rec) and a.ty == b.ty and _all_eq(a.fields, b.fields)
    if isinstance(a, (Lst, Tup)):
        return type(a) is type(b) and _all_eq(a, b)
    if isinstance(a, Some):
        return isinstance(b, Some) and equals(a.v, b.v)
    if a is None or a is UNIT:
        return a is b
    return type(a) is type(b) and a == b


def _all_eq(xs, ys):
    return len(xs) == len(ys) and all(equals(x, y) for x, y in zip(xs, ys))


# ---------------- The IR, decoded ----------------

TYPES = IR["types"]
SYNTAX_ERROR_TYPE = IR["syntax_error_type"]
TERMINALS = IR["terminals"]
NONTERMS = IR["nonterminals"]
PRODS = IR["productions"]
RULES = IR["rules"]
FUNCTIONS = IR["functions"]
EXTERNS = IR["externs"]
EFFECTS = IR["effects"]
HANDLERS = IR["handlers"]
GUARDS = IR["guards"]
STRIDES = IR["strides"]
TERM_NAMES = [t["name"] for t in TERMINALS]
NT_NAMES = [n["display"] for n in NONTERMS]


def _type_def(ty):
    return TYPES[ty]


def _record_fields(ty):
    return TYPES[ty]["kind"]["fields"]


def _ctors(ty):
    return TYPES[ty]["kind"]["ctors"]


def _sym_name(s):
    if s["k"] == "T":
        return "EOF" if s["id"] == 0 else TERMINALS[s["id"]]["name"]
    return NONTERMS[s["id"]]["name"]


PROD_SYMS = [(NONTERMS[p["lhs"]]["name"], tuple(_sym_name(s) for s in p["rhs"])) for p in PRODS]
REPAIR_TERMS = IR["repair_tables"]["terminals"]
REPAIR_NTS = [tuple(x) for x in IR["repair_tables"]["nonterminals"]]
REPAIR = IR["repair"]
# Whether a rule has the error symbol
RECOVERS = any(s["k"] == "T" and s["id"] == 1 for p in PRODS for s in p["rhs"])
BRACKETS = IR["repair_tables"]["brackets"]
PREFER = [p["prefer"] for p in PRODS]


def _error_value(e):
    """The `SyntaxError` record of an error"""
    out = []
    for f in _record_fields(SYNTAX_ERROR_TYPE):
        n = f["name"]
        out.append(e.loc if n == "loc" else e.message if n == "message" else Lst(e.expected) if n == "expected" else e.found if n == "found" else UNIT)
    return Rec(SYNTAX_ERROR_TYPE, tuple(out))


def _val(v):
    """A value on the stack as actions see it: errors become `SyntaxError` records."""
    return _error_value(v) if isinstance(v, SyntaxErrorInfo) else v


# ---------------- Built-in functions ----------------

_INT_RE = _re.compile(r"-?[0-9]+", _re.ASCII)
_FLOAT_RE = _re.compile(r"[-+]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][-+]?[0-9]+)?", _re.ASCII)


def py_repr(s):
    """Quote like Python's repr() for printable text, escaping only ASCII control characters."""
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


def _int_of_string(s, loc):
    if not _INT_RE.fullmatch(s):
        raise _ActionError(_msg("parse_int: invalid integer {0}", py_repr(s)), loc)
    v = int(s)
    if not -(2**63) <= v < 2**63:
        raise _ActionError(_msg("parse_int: integer out of range {0}", py_repr(s)), loc)
    return v


def _float_of_string(s, loc):
    if not _FLOAT_RE.fullmatch(s):
        raise _ActionError(_msg("parse_float: invalid float {0}", py_repr(s)), loc)
    return float(s)


# The functions on strings: positions count characters
_SPACE = " \t\n\r\x0b\x0c"
_LOWER = {c: c + 32 for c in range(65, 91)}
_UPPER = {c: c - 32 for c in range(97, 123)}
_HEX_RE = _re.compile(r"([-+]?)(?:0[xX])?((?=\.?[0-9a-fA-F])[0-9a-fA-F]*(?:\.[0-9a-fA-F]*)?)(?:[pP]([-+]?)([0-9]+))?")
_ESCAPES = {
    "n": "\n",
    "t": "\t",
    "r": "\r",
    "0": "\0",
    "a": "\x07",
    "b": "\x08",
    "f": "\x0c",
    "v": "\x0b",
    "/": "/",
    "\\": "\\",
    '"': '"',
    "'": "'",
    "`": "`",
}
_ESCAPE_RE = _re.compile(
    r"\\(?:x([0-9a-fA-F]{2})|u\{([0-9a-fA-F]{1,6})\}"
    r"|u([dD][89abAB][0-9a-fA-F]{2})\\u([dD][c-fC-F][0-9a-fA-F]{2})|u([0-9a-fA-F]{4})|(.?))",
    _re.DOTALL,
)


def _str_trim(s):
    return s.strip(_SPACE)


def _str_trim_start(s):
    return s.lstrip(_SPACE)


def _str_trim_end(s):
    return s.rstrip(_SPACE)


def _str_lower(s):
    """(Only of ASCII letters)"""
    return s.translate(_LOWER)


def _str_upper(s):
    return s.translate(_UPPER)


def _int_of_base(s, base, loc):
    if not 2 <= base <= 36:
        raise _ActionError(_msg("parse_int: the base {0} is not between 2 and 36", str(base)), loc)
    digits = s[1:] if s[:1] == "-" else s
    if not (digits.isascii() and digits.isalnum() and int(max(digits.lower()), 36) < base):
        raise _ActionError(_msg("parse_int: invalid integer {0}", py_repr(s)), loc)
    digits = digits.lstrip("0")
    # (int() may refuse, or take long for, many digits)
    v = 2**64 if len(digits) > 64 else int(digits or "0", base)
    if s[0] == "-":
        v = -v
    if not -(2**63) <= v < 2**63:
        raise _ActionError(_msg("parse_int: integer out of range {0}", py_repr(s)), loc)
    return v


def _hex_float(s, loc):
    m = _HEX_RE.fullmatch(s)
    if not m:
        raise _ActionError(_msg("parse_float: invalid float {0}", py_repr(s)), loc)
    sign, number, minus, exp = m.groups()
    exp = (exp or "0").lstrip("0")
    try:
        return float.fromhex(f"{sign}0x{number}p{minus or ''}{exp[:16] or '0'}")
    except OverflowError:
        return float(sign + "inf")


def _unescape(s, loc):
    def one(m):
        x, braces, high, low, u, name = m.groups()
        if high:
            return chr(0x10000 + ((int(high, 16) & 0x3FF) << 10) + (int(low, 16) & 0x3FF))
        if name is None:
            c = int(x or braces or u, 16)
            if c <= 0x10FFFF and not 0xD800 <= c <= 0xDFFF:
                return chr(c)
            name = "u"
        elif name in _ESCAPES:
            return _ESCAPES[name]
        name = "\\" + name
        raise _ActionError(_msg("unescape: invalid escape {0}", py_repr(name)), loc)

    return _ESCAPE_RE.sub(one, s)


def _i64(x):
    return ((x + 0x8000000000000000) & 0xFFFFFFFFFFFFFFFF) - 0x8000000000000000


def _int_div(a, b, loc):
    if b == 0:
        raise _ActionError(_text("division by zero"), loc)
    if b == -1 and a == -(2**63):
        raise _ActionError(_text("integer overflow in division"), loc)
    q = abs(a) // abs(b)
    return -q if (a < 0) != (b < 0) else q


def _int_rem(a, b, loc):
    if b == 0:
        raise _ActionError(_text("division by zero"), loc)
    r = abs(a) % abs(b)
    return -r if a < 0 else r


def _shift_count(b, loc):
    if not 0 <= b < 64:
        raise _ActionError(_msg("shift count out of range: {0}", str(b)), loc)
    return b


# The integer operators of the IR (`Binary`), by name: 64-bit two's complement
INT_OPS = {
    "add": lambda a, b, loc: _i64(a + b),
    "sub": lambda a, b, loc: _i64(a - b),
    "mul": lambda a, b, loc: _i64(a * b),
    "div": _int_div,
    "rem": _int_rem,
    "bit_and": lambda a, b, loc: a & b,
    "bit_or": lambda a, b, loc: a | b,
    "bit_xor": lambda a, b, loc: a ^ b,
    "shl": lambda a, b, loc: _i64(a << _shift_count(b, loc)),
    "shr": lambda a, b, loc: a >> _shift_count(b, loc),
    "lt": lambda a, b, loc: a < b,
    "le": lambda a, b, loc: a <= b,
    "gt": lambda a, b, loc: a > b,
    "ge": lambda a, b, loc: a >= b,
}

UNARY_OPS = {
    "neg": lambda a: _i64(-a),
    "bit_not": lambda a: ~a,
}


def _char_of(n):
    return chr(n) if 0 <= n <= 0x10FFFF and not 0xD800 <= n <= 0xDFFF else "\ufffd"


def _b_trace(a, loc):
    print(f"trace {loc}: {sexp(a[0])}", file=_sys.stderr)
    return a[0]


def _b_at(a, loc):
    x = a[1]
    args = x.args
    own = _ctors(x.ty)[x.ctor]["own_loc"]
    if own is not None:
        args = args[:own] + (a[0],) + args[own + 1 :]
    return Ctor(x.ty, x.ctor, args, a[0])


BUILTINS = {
    "parse_int": lambda a, loc: _int_of_string(a[0], loc),
    "parse_float": lambda a, loc: _float_of_string(a[0], loc),
    "int_to_string": lambda a, loc: str(a[0]),
    "concat": lambda a, loc: "".join(a[0]),
    "reverse": lambda a, loc: Lst(reversed(a[0])),
    "len": lambda a, loc: len(a[0]),
    "trace": _b_trace,
    "loc_of": lambda a, loc: a[0].loc,
    "at": _b_at,
    "same_start": lambda a, loc: a[0].start == a[1].start,
    "chars": lambda a, loc: Lst(a[0]),
    "char_code": lambda a, loc: ord(a[0][0]) if a[0] else -1,
    "char_of": lambda a, loc: _char_of(a[0]),
    "int_to_float": lambda a, loc: float(a[0]),
    "float_to_string": lambda a, loc: repr(a[0]),
    "parse_int_base": lambda a, loc: _int_of_base(a[0], a[1], loc),
    "parse_hex_float": lambda a, loc: _hex_float(a[0], loc),
    "contains": lambda a, loc: a[1] in a[0],
    "starts_with": lambda a, loc: a[0].startswith(a[1]),
    "ends_with": lambda a, loc: a[0].endswith(a[1]),
    "slice": lambda a, loc: a[0][a[1] : a[2]],
    "replace": lambda a, loc: a[0].replace(a[1], a[2]) if a[1] else a[0],
    "trim": lambda a, loc: _str_trim(a[0]),
    "trim_start": lambda a, loc: _str_trim_start(a[0]),
    "trim_end": lambda a, loc: _str_trim_end(a[0]),
    "to_lower": lambda a, loc: _str_lower(a[0]),
    "to_upper": lambda a, loc: _str_upper(a[0]),
    "split": lambda a, loc: Lst(a[0].split(a[1]) if a[1] else [a[0]]),
    "join": lambda a, loc: a[1].join(a[0]),
    "unescape": lambda a, loc: _unescape(a[0], loc),
    "quote": lambda a, loc: _quote(a[0]),
    "map_empty": lambda a, loc: Map(),
    "map_get": lambda a, loc: a[0].get(a[1]),
    "map_set": lambda a, loc: a[0].set(a[1], a[2]),
    "map_remove": lambda a, loc: a[0].remove(a[1]),
}

# ---------------- Evaluating the action IR ----------------


class _Cx:
    """What an expression sees: slots, their locations, `$loc`, the externs, the reports and the states of the
    handlers (a list that operations change)."""

    __slots__ = ("slots", "locs", "loc", "x", "reports", "levels", "states")

    def __init__(self, slots, locs, loc, x, reports=None, levels=None, states=None):
        self.slots = slots
        self.locs = locs
        self.loc = loc
        self.x = x
        self.reports = reports
        self.levels = levels
        self.states = states


def _matches(p, v, env):
    k = p if isinstance(p, str) else p["k"]
    if k == "Wild" or k == "Unit":
        return True
    if k == "Var":
        env.append((p["name"], v))
        return True
    if k == "As":
        env.append((p["name"], v))
        return _matches(p["pat"], v, env)
    if k in ("Int", "Str", "Bool"):
        return v == p["value"]
    if k == "Tuple":
        return _match_all(p["items"], v, env)
    if k == "Ctor":
        return v.ctor == p["ctor"] and _match_all(p["args"], v.args, env)
    if k == "Record":
        return _match_all(p["fields"], v.fields, env)
    if k == "Nil":
        return len(v) == 0
    if k == "Cons":
        return len(v) > 0 and _matches(p["head"], v[0], env) and _matches(p["tail"], Lst(v[1:]), env)
    if k == "None":
        return v is None
    if k == "Some":
        return isinstance(v, Some) and _matches(p["value"], v.v, env)
    raise NotImplementedError(f"pattern {k}")


def _match_all(ps, vs, env):
    # A loop, not all(...): a generator adds C stack frames to deep recursions
    for q, x in zip(ps, vs):
        if not _matches(q, x, env):
            return False
    return True


# Pact functions recurse as deep as the values they walk, and each call is a few Python frames
_DEPTH = 2000000


def _deep(f, *args):
    """Call f with the recursion limit raised to _DEPTH (run deep inputs on a thread with a large
    stack: see run_deep)"""
    limit = _sys.getrecursionlimit()
    if limit >= _DEPTH:
        return f(*args)
    _sys.setrecursionlimit(_DEPTH)
    try:
        return f(*args)
    finally:
        _sys.setrecursionlimit(limit)


def run_deep(f, *args):
    """f(*args) on a thread with a 1 GiB stack, for inputs that nest deeply"""
    import threading

    out = []
    err = []

    def body():
        try:
            out.append(_deep(f, *args))
        except BaseException as e:  # re-raised in the calling thread
            err.append(e)

    old = threading.stack_size(1 << 30)
    try:
        t = threading.Thread(target=body)
        t.start()
        t.join()
    finally:
        threading.stack_size(old)
    if err:
        raise err[0]
    return out[0]


def _lookup(env, name):
    for n, v in reversed(env):
        if n == name:
            return v
    raise KeyError(name)


def ev(e, cx, env):
    k = e["k"]
    if k == "Slot":
        return cx.slots[e["slot"]]
    if k == "Local":
        return _lookup(env, e["name"])
    if k in ("Int", "Float", "Str", "Bool"):
        return e["value"]
    if k == "Unit":
        return UNIT
    if k == "Ctor":
        args = tuple(ev(a, cx, env) for a in e["args"])
        # A constructor's own `loc: Loc` field is its location
        own = _ctors(e["type"])[e["ctor"]]["own_loc"]
        return Ctor(e["type"], e["ctor"], args, cx.loc if own is None else args[own])
    if k == "Record":
        return Rec(e["type"], tuple(ev(a, cx, env) for a in e["fields"]))
    if k == "Field":
        return ev(e["expr"], cx, env).fields[e["field"]]
    if k == "Tuple":
        return Tup(ev(a, cx, env) for a in e["items"])
    if k == "List":
        return Lst(ev(a, cx, env) for a in e["items"])
    if k == "Cons":
        h = ev(e["head"], cx, env)
        return Lst((h,) + tuple(ev(e["tail"], cx, env)))
    if k == "Append":
        a = ev(e["left"], cx, env)
        return Lst(tuple(a) + tuple(ev(e["right"], cx, env)))
    if k == "None":
        return None
    if k == "Some":
        return Some(ev(e["value"], cx, env))
    if k == "Call":
        return _call(e["callee"], e["args"], cx, env)
    if k == "Let":
        v = ev(e["value"], cx, env)
        depth = len(env)
        _matches(e["pat"], v, env)
        try:
            return ev(e["body"], cx, env)
        finally:
            del env[depth:]
    if k == "If":
        return ev(e["then"] if ev(e["cond"], cx, env) else e["else"], cx, env)
    if k == "Match":
        v = ev(e["scrutinee"], cx, env)
        depth = len(env)
        for arm in e["arms"]:
            try:
                if _matches(arm["pat"], v, env) and (arm["guard"] is None or ev(arm["guard"], cx, env)):
                    return ev(arm["body"], cx, env)
            finally:
                del env[depth:]
        raise RuntimeError("non-exhaustive match")
    if k == "Binary":
        op = e["op"]
        a = ev(e["left"], cx, env)
        if op == "and":
            return a and ev(e["right"], cx, env)
        if op == "or":
            return a or ev(e["right"], cx, env)
        if op == "eq":
            return equals(a, ev(e["right"], cx, env))
        if op == "ne":
            return not equals(a, ev(e["right"], cx, env))
        return INT_OPS[op](a, ev(e["right"], cx, env), cx.loc)
    if k == "Unary":
        return UNARY_OPS[e["op"]](ev(e["expr"], cx, env))
    if k == "Not":
        return not ev(e["expr"], cx, env)
    if k == "Fail":
        raise _ActionError(ev(e["message"], cx, env), ev(e["loc"], cx, env))
    if k == "Loc":
        return cx.loc if e["slot"] is None else cx.locs[e["slot"]]
    raise NotImplementedError(f"expression {k}")


def _call(callee, args, cx, env):
    ck = callee["k"]
    if ck == "Report":
        # The message and location are evaluated only if the report is kept
        d = ev(args[0], cx, env)
        diag = d.v if isinstance(d, Some) else None
        level = callee["level"]
        if diag is not None and cx.levels is not None and diag.ctor in cx.levels:
            level = cx.levels[diag.ctor]
        if level != "none":
            msg = ev(args[1], cx, env)
            loc = ev(args[2], cx, env)
            cx.reports.append(Report(level, diag, msg, loc))
        return UNIT
    a = [ev(x, cx, env) for x in args]
    if ck == "Builtin":
        return BUILTINS[callee["name"]](a, cx.loc)
    if ck == "Extern":
        return _call_extern(callee["id"], a, cx.loc, cx.x)
    if ck == "Function":
        f = FUNCTIONS[callee["id"]]
        fenv = [(p[0], v) for p, v in zip(f["params"], a)]
        return ev(f["body"], _Cx([], [], cx.loc, cx.x, cx.reports, cx.levels), fenv)
    if ck == "Operation":
        h = EFFECTS[callee["effect"]]["handler"]
        handler = HANDLERS[h]
        clause = handler["clauses"][callee["op"]]
        cenv = [(handler["state"], cx.states[h])] + list(zip(clause["params"], a))
        # The clause gives the result and the new state. If it fails, the state stays
        result, cx.states[h] = ev(clause["body"], _Cx([], [], cx.loc, cx.x), cenv)
        return result
    raise NotImplementedError(f"callee {ck}")


def _call_extern(i, a, loc, x):
    name = EXTERNS[i]["name"]
    f = getattr(x, name, None)
    if f is None:
        raise _ActionError(_text(f"extern `{name}` is not implemented"), loc)
    try:
        return f(*a)
    except ActionError as e:
        raise _ActionError(_text(e.message), loc) from None


def _covered(locs):
    """The location of a right-hand side: from its first symbol that is not empty to its last one"""
    end = locs[-1].end
    return Loc(next((x.start for x in locs if x.start != x.end), end), end)


def _range_loc(locs, lo, hi, loc):
    if lo < hi:
        return _covered(locs[lo:hi])
    p = locs[lo - 1].end if lo > 0 else loc.start
    return Loc(p, p)


def _user_action(ua, vals, locs, loc, x, states):
    slots = []
    slocs = []
    for s in ua["slots"]:
        if s["k"] == "Rhs":
            slots.append(vals[s["pos"]])
            slocs.append(locs[s["pos"]])
        else:
            inner = s["action"]
            il = _range_loc(locs, inner["range"][0], inner["range"][1], loc)
            slots.append(_user_action(inner, vals, locs, il, x, states))
            slocs.append(il)
    alt = RULES[ua["rule"]]["alts"][ua["alt"]]
    return ev(alt["action"], _Cx(slots, slocs, loc, x, states=states), [])


def production(p, vals, locs, loc, x, states):
    """The value of a reduction by production p. Its action may change states, a list."""
    vals = [_val(v) for v in vals]
    a = PRODS[p]["action"]
    k = a if isinstance(a, str) else a["k"]
    if k == "Accept":
        return UNIT
    if k == "Identity":
        return vals[0]
    if k == "OptNone":
        return None
    if k == "OptSome":
        return Some(vals[0])
    if k == "ListEmpty":
        return Lst()
    if k == "BuilderNil":
        return BNIL
    if k == "BuilderSingle":
        return _BNode(vals[0], BNIL)
    if k == "BuilderCons":
        return _BNode(vals[a["elem"]], vals[a["list"]])
    if k == "ListFreeze":
        return Lst(_builder_items(vals[0]))
    if k == "User":
        return _user_action(a["action"], vals, locs, loc, x, states)
    raise NotImplementedError(f"production action {k}")


def initial_states(x=None, given=None):
    """The initial states of the handlers: those given by name, else the declared ones. An initial value
    that fails raises _ActionError."""
    given = {} if given is None else given
    return tuple(given[h["name"]] if h["name"] in given else ev(h["init"], _Cx([], [], NO_LOC, x), []) for h in HANDLERS)


def run_check(f, v, x, levels=None):
    """The reports of check function f on v, in order; an error raised in f is the last."""
    reports = []
    try:
        ev(FUNCTIONS[f]["body"], _Cx([], [], NO_LOC, x, reports, levels), [(FUNCTIONS[f]["params"][0][0], v)])
    except _ActionError as e:
        reports.append(Report("error", None, e.message, e.loc))
    return reports


# ---------------- S-expressions ----------------


def sexp_str(s):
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


_ERROR_ORDER = ["loc", "message", "expected", "found"]


def sexp(v):
    if v is UNIT:
        return "()"
    if v is None:
        return "None"
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, float):
        return repr(v)
    if isinstance(v, str):
        return sexp_str(v)
    if isinstance(v, Loc):
        return f"@{v.start.line}:{v.start.col}-{v.end.line}:{v.end.col}"
    if isinstance(v, Lst):
        return "[" + " ".join(sexp(x) for x in v) + "]"
    if isinstance(v, Tup):
        return "#(" + " ".join(sexp(x) for x in v) + ")"
    if isinstance(v, Some):
        return f"(Some {sexp(v.v)})"
    if isinstance(v, Map):
        return "(Map" + "".join(f" ({sexp(k)} {sexp(x)})" for k, x in v.items()) + ")"
    if isinstance(v, Ctor):
        ct = _ctors(v.ty)[v.ctor]
        if not v.args:
            return ct["name"]
        parts = [ct["name"]]
        for f, a in zip(ct["fields"], v.args):
            parts.append(f":{f['name']} {sexp(a)}" if ct["labeled"] else sexp(a))
        return "(" + " ".join(parts) + ")"
    if isinstance(v, Rec):
        fs = [f["name"] for f in _record_fields(v.ty)]
        parts = list(zip(fs, v.fields))
        if v.ty == SYNTAX_ERROR_TYPE:
            parts.sort(key=lambda p: _ERROR_ORDER.index(p[0]) if p[0] in _ERROR_ORDER else len(_ERROR_ORDER))
        return "{" + TYPES[v.ty]["name"] + "".join(f" :{n} {sexp(x)}" for n, x in parts) + "}"
    if isinstance(v, (_BNode, _BuilderNil)):
        return sexp(Lst(_builder_items(v)))
    if isinstance(v, SyntaxErrorInfo):
        return sexp(_error_value(v))
    raise TypeError(f"no S-expression for {v!r}")


def to_sexp(v):
    """The canonical S-expression of a value; at the top level an option is shown as its value."""
    return sexp(v.v if isinstance(v, Some) else v)


# ---------------- Lexing ----------------

LEXERS = IR["lexers"]


class Token(_NamedTuple):
    kind: int
    value: object
    loc: Loc
    text: str


def _advance(data, pos, start, end):
    """The position of data[end], if pos is that of data[start]. Offsets are indexes into the str."""
    off, line, col = pos
    for b in data[start:end]:
        off += b & 0xC0 != 0x80
        if b == 10:
            line += 1
            col = 1
        elif b & 0xC0 != 0x80:
            col += 1
    return Pos(off, line, col)


def _convert(c, text, loc, x):
    """A token's value from its text, by the conversion of the pattern (UNIT if it has none)"""
    if c is None:
        return UNIT
    if c == "Identity":
        return text
    if c["k"] == "Builtin":
        return BUILTINS[c["name"]]([text], loc)
    if c["k"] == "Extern":
        return _call_extern(c["id"], [text], loc, x)
    return ev(c["expr"], _Cx([text], [loc], loc, x), [])


class SkippedText(_NamedTuple):
    """A text that a skip with a name matched"""

    kind: int
    text: str
    loc: Loc
    after: int  # where the token before it ends
    before: int  # where the one after it starts


# Lexical contexts nested deeper than this are an error
MAX_CONTEXTS = 10_000


def tokenize(text, config=0, x=None, skipped=None, scan=None):
    """The tokens of text; the last is the end of input. Lexical errors are ERROR tokens. The list skipped gets
    what the skips with names matched, the list scan every match: its pattern,
    its place, and how many contexts there are before and after it."""
    lx = LEXERS[IR["configs"][config]["lexer"]]
    cls, trans, accept, patterns = lx["byte_class"], lx["trans"], lx["accept_pattern"], lx["patterns"]
    data = text.encode("utf-8")
    n = len(data)
    pos = START_POS
    out = []
    # The contexts that were entered, and where; the kept skip that is being read: its kind, where it
    # starts and how many contexts are around it
    stack = []
    piece = None
    kept = []

    def skip(kind, start, end):
        lexeme = text[start.offset : end.offset]
        kept.append(SkippedText(kind, lexeme, Loc(start, end), out[-1].loc.end.offset if out else 0, -1))

    def emit(tok):
        for i in range(len(kept) - 1, -1, -1):
            if kept[i].before >= 0:
                break
            kept[i] = kept[i]._replace(before=tok.loc.start.offset)
        out.append(tok)

    after = 0
    while after < n:
        start = after
        state = lx["starts"][stack[-1][0] if stack else 0]
        i = start
        last_len = -1
        last = last_k = None
        while i < n:
            state = trans[state][cls[data[i]]]
            if state < 0:
                break
            i += 1
            if accept[state] is not None:
                last_len = i - start
                last_k = accept[state]
                last = patterns[last_k]
        if last_len < 0:
            ch = data[start : start + 4].decode("utf-8", "replace")[:1]
            w = 1 if 0x80 <= data[start] < 0xC0 else len(ch.encode("utf-8"))
            after = start + w
            end = _advance(data, pos, start, after)
            loc = Loc(pos, end)
            info = SyntaxErrorInfo(loc, _msg("unexpected character {0}", py_repr(ch)), (), py_repr(ch))
            emit(Token(1, info, loc, data[start:after].decode("utf-8", "replace")))
            pos = end
            continue
        after = start + last_len
        end = _advance(data, pos, start, after)
        lexeme = data[start:after].decode("utf-8", "replace")
        loc = Loc(pos, end)
        target, step = last["target"], last["step"]
        depth = len(stack)
        kind = None if target["k"] != "Skip" or target["kept"] is None else IR["kept"][target["kept"]]["kind"]
        entered = step != "Leave" and step != "Stay"
        if entered and len(stack) == MAX_CONTEXTS:
            # The rest of the input is not read
            message = _msg("lexical contexts are nested too deeply (more than {0})", str(MAX_CONTEXTS))
            emit(Token(1, SyntaxErrorInfo(loc, message, (), py_repr(lexeme)), loc, lexeme))
            stack = []
            pos = _advance(data, end, after, n)
            break
        if entered:
            if kind is not None:
                piece = kind, pos, len(stack)
            stack.append((step["context"], pos))
        elif step == "Leave" and stack:
            stack.pop()
        if scan is not None:
            scan.append((last_k, loc, depth, len(stack)))
        if piece is not None:
            if len(stack) == piece[2]:
                skip(piece[0], piece[1], end)
                piece = None
        elif kind is not None:
            skip(kind, pos, end)
        elif target["k"] == "Token":
            try:
                emit(Token(target["terminal"], _convert(last["convert"], lexeme, loc, x), loc, lexeme))
            except _ActionError as e:
                emit(Token(1, SyntaxErrorInfo(e.loc, e.message, (), py_repr(lexeme)), loc, lexeme))
        pos = end
    for context, at in reversed(stack):
        if context:
            loc = Loc(pos, pos)
            message = _msg("end of input inside {0}, which begins at {1}", _text(IR["contexts"][context]["shown"]), str(at))
            emit(Token(1, SyntaxErrorInfo(loc, message, (), "end of input"), loc, ""))
            break
    emit(Token(0, UNIT, Loc(pos, pos), ""))
    if skipped is not None:
        skipped[:] = kept
    return out


# ---------------- Parse tables ----------------


# How deep a value may be nested, unless the caller says so
MAX_DEPTH = 1000


class Tables:
    """The tables of a configuration"""

    def __init__(self, t, x):
        self.action = [dict((k, c) for k, c in row) for row in t["action"]]
        self.goto = [dict((n, s) for n, s in row) for row in t["goto"]]
        self.extra = {(st, tm): tuple(codes) for st, tm, codes in t["glr_extra"]}
        self.state_symbols = ["" if s is None else _sym_name(s) for s in t["state_symbol"]]
        self.state_items = [[tuple(it) for it in items] for items in t["state_items"]]
        e = t["errors"]
        self.categories, self.err_expects, self.err_ctx, self.err_bracket = e["categories"], e["expects"], e["ctx"], e["bracket"]
        self.err_inside = e["inside"]
        self.start_states = t["start_states"]
        self.reducing = t["reducing"]
        self.classify = [dict((k, c) for k, c in row) for row in t["classify"]]
        self.x = x
        self.max_depth = MAX_DEPTH

    def prod(self, p):
        """(lhs, rhs length)"""
        pr = PRODS[p]
        return pr["lhs"], len(pr["rhs"])

    def depth(self, p, depths, loc):
        """How deep the value of a reduction is nested. The action does not run if that is over the limit."""
        nesting = PRODS[p]["nesting"]
        if nesting is None:
            return 0
        depth = max([depths[j] for j in nesting["of"]], default=0) + nesting["adds"]
        if depth > self.max_depth:
            raise _ActionError(_msg("nested too deeply: more than {0} levels", str(self.max_depth)), loc)
        return depth

    def act(self, p, vals, locs, loc, states):
        return production(p, vals, locs, loc, self.x, states)

    def holds(self, terminal, tok, states):
        """Whether the guard of a hidden terminal is true for a token. It may change states, a list."""
        g = GUARDS[TERMINALS[terminal]["guard"]]
        return ev(g["expr"], _Cx([tok.value], [tok.loc], tok.loc, self.x, states=states), [])


def _readings(kind):
    """The terminals that a token may be read as: its own, then the hidden ones of its guarded occurrences."""
    return [kind] + [g["terminal"] for g in GUARDS if g["token"] == kind]


def _named(kinds):
    """The terminals of kinds that a message or a list of expected tokens names: a hidden one adds nothing
    where its token is expected too, and several may have the same name."""
    named = {}
    for k in kinds:
        g = TERMINALS[k]["guard"]
        if g is None or GUARDS[g]["token"] not in kinds:
            named.setdefault(TERM_NAMES[k], k)
    return list(named.values())


_TABLES = {}


def tables(config, x):
    t = IR["configs"][config]["table"]
    key = (t, id(x))
    if key not in _TABLES:
        _TABLES[key] = Tables(IR["tables"][t], x)
    return _TABLES[key]


# ---------------- LR parsing (checkpoints) ----------------


class _Frame(_NamedTuple):
    state: int
    value: object
    loc: Loc
    below: object
    # The states of the handlers after the step that made the frame. (Frames that are only tried have none)
    states: tuple = ()
    # How deep the value is nested, if that is known to matter
    depth: int = 0


_ERR_SHIFTS = 3
# The value of what has none: a token that a repair made up, or a phrase whose action failed
_VOID = object()


def _add_err(e, info):
    """The errors, newest first: None or (info, rest, how many)"""
    return info, e, 1 + (e[2] if e is not None else 0)


def _errs_list(e):
    out = []
    while e is not None:
        out.append(e[0])
        e = e[1]
    out.reverse()
    return out


class Env:
    __slots__ = ("t", "top", "la", "err_shifts", "errors", "nest", "states", "read", "before")

    def __init__(self, t, top, la, err_shifts=0, errors=None, nest=0, states=(), read=None, before=None):
        self.t = t
        self.top = top
        self.la = la
        self.err_shifts = err_shifts
        self.errors = errors
        # The brackets opened in the tokens that recovery dropped since the error symbol was shifted
        self.nest = nest
        # The states of the handlers
        self.states = states
        # The terminal as which the lookahead is read, once that is decided
        self.read = read
        # The parser before the first reduction that it made only because guarded readings of the lookahead
        # make it: if the token turns out to be plain, the error is about this state
        self.before = before

    def replace(self, **kw):
        return Env(*(kw.get(k, getattr(self, k)) for k in self.__slots__))

    def unread(self, top):
        """The parser with top as its stack and the states of that frame: what has been dropped has no
        effects. Nothing is decided about the lookahead."""
        return self.replace(top=top, states=top.states, read=None, before=None)

    def push(self, state, value, loc, below):
        """The parser with one more frame on below, a part of its stack"""
        return self.replace(top=_Frame(state, value, loc, below, self.states))

    def expected_tokens(self):
        return [TERM_NAMES[k] for k in _named(_expected(self))]

    def acceptable(self, kind):
        """Whether a token can be shifted next, in some reading. (Guards are not evaluated.)"""
        return any(_feed(self.t, self.top, k) is not None for k in _readings(kind))


class InputNeeded:
    def __init__(self, env):
        self.env = env

    def offer(self, tok):
        return _decide(self.offered(tok))

    def offered(self, tok):
        """The parser with a token as its lookahead, whose reading is undecided"""
        e = self.env
        errs = e.errors
        if tok.kind == 1:
            errs = _add_err(errs, _token_error(tok))
        return e.replace(la=tok, errors=errs, read=None, before=None)


class Shifting:
    def __init__(self, before, after):
        self.before = before
        self.after = after

    def resume(self):
        return _decide(self.after)


class AboutToReduce:
    def __init__(self, env, prod):
        self.env = env
        self.production = prod

    def resume(self):
        try:
            return _decide(_reduce(self.env, self.production))
        except _ActionError as e:
            info = SyntaxErrorInfo(e.loc, e.message, (), "")
            return HandlingError(self.env, info, info, self.env.t.prod(self.production)[1], self.production, False)


class HandlingError:
    def __init__(self, env, error, info, pop, reduce, consume):
        self.env = env
        self.error = error
        self.info = info
        self.pop = pop
        # The production whose action failed
        self.reduce = reduce
        self.consume = consume

    def resume(self):
        env = _leave(self)
        return _recover(self) if env is None else _decide(env)


class Accepted:
    def __init__(self, value, errors, states):
        self.value = value
        self.errors = errors
        self.states = states


class Rejected:
    def __init__(self, error, errors):
        self.error = error
        self.errors = errors


def start(t, state, states=()):
    """The parser before the first token, with the initial states of the handlers"""
    return InputNeeded(Env(t, _Frame(state, None, NO_LOC, None, states), None, states=states))


def _token_error(tok):
    if isinstance(tok.value, SyntaxErrorInfo):
        return tok.value
    return SyntaxErrorInfo(tok.loc, _text("invalid token"), (), py_repr(tok.text))


def _read(env):
    """Decide how to read the lookahead: by the first guard that is true, or plainly. Something else may come
    first: a reduction, which the token causes whichever way it is read, or the error of a guard."""
    if env.read is not None:
        return env
    t, la = env.t, env.la
    step = t.classify[env.top.state].get(la.kind)
    if step is None:
        return env.replace(read=la.kind)
    if step["k"] == "Reduce":
        if env.before is None and la.kind not in t.action[env.top.state]:
            env = env.replace(before=env)
        return AboutToReduce(env, step["production"])
    states = list(env.states)
    read = la.kind
    for g in step["tries"]:
        if g["probe"] and _feed(t, env.top, g["terminal"], None) is None:
            continue
        try:
            holds = t.holds(g["terminal"], la, states)
        except _ActionError as e:
            info = SyntaxErrorInfo(e.loc, e.message, (), "")
            return HandlingError(env, info, info, 0, None, False)
        if holds:
            read = g["terminal"]
            break
    return env.replace(read=read, states=tuple(states))


def _decide(env):
    la = env.la
    t = env.t
    # The states from `reducing` on only reduce, by one production: that needs no token. Right after a
    # recovery the token is read first: if the action fails, it is discarded, so recovery comes to an end
    if env.top.state >= t.reducing and (la is not None or env.err_shifts < _ERR_SHIFTS):
        return AboutToReduce(env, _only_reduction(t.action[env.top.state]))
    if la is None:
        return InputNeeded(env)
    env = _read(env)
    if not isinstance(env, Env):
        return env
    code = t.action[env.top.state].get(env.read)
    if code is None:
        if la.kind == 1:
            return HandlingError(env, None, _token_error(la), 0, None, True)
        info = _syntax_error(env)
        if env.err_shifts == 0:
            return HandlingError(env, info, info, 0, None, False)
        last = env.errors[0] if env.errors is not None else info
        return HandlingError(env, None, last, 0, None, False)
    if code >= 0:
        if la.kind == 1:
            value = _token_error(la)
            n = _ERR_SHIFTS
        else:
            value = la.value
            n = max(env.err_shifts - 1, 0)
        top = _Frame(code, value, la.loc, env.top, env.states)
        return Shifting(env, Env(t, top, None, n, env.errors, env.nest, env.states))
    if code == -1:
        return Accepted(env.top.value, _errs_list(env.errors), env.states)
    return AboutToReduce(env, -code - 2)


def _reduce(env, prod):
    top = _reduce_frame(env.t, env.top, prod, env.states)
    return env.replace(top=top, states=top.states)


def _reduce_frame(t, f, prod, states):
    lhs, n = t.prod(prod)
    vals = [None] * n
    locs = [NO_LOC] * n
    depths = [0] * n
    for i in range(n - 1, -1, -1):
        vals[i] = f.value
        locs[i] = f.loc
        depths[i] = f.depth
        f = f.below
    loc = _covered(locs) if n else Loc(f.loc.end, f.loc.end)
    if any(v is _VOID for v in vals):
        return _Frame(t.goto[f.state][lhs], _VOID, loc, f, states)
    depth = t.depth(prod, depths, loc)
    states = list(states)
    try:
        value = t.act(prod, vals, locs, loc, states)
    except ActionError as e:
        raise _ActionError(_text(e.message), loc) from None
    return _Frame(t.goto[f.state][lhs], value, loc, f, tuple(states), depth)


def _reduce_void(h, prod):
    """The parser after a reduction whose action failed: it goes on without the value."""
    e = h.env
    lhs, n = e.t.prod(prod)
    f = e.top
    start = end = f.loc.end
    for _ in range(n):
        if f.loc.start != f.loc.end:
            start = f.loc.start
        f = f.below
    errors = e.errors if h.error is None else _add_err(e.errors, h.error)
    return e.replace(errors=errors, states=e.top.states).push(e.t.goto[f.state][lhs], _VOID, Loc(start, end), f)


def _can_be_inside(t, state, kind):
    """Whether a terminal can be in the brackets whose opening one the state is entered on"""
    return kind in t.categories[t.err_inside[state]]["terminals"]


def _leave(h):
    """If recovery would drop a token that ends what has the error: the parser after it. Inside the brackets,
    without what has the error, if the token closes them. If it cannot be in them, outside of them where the
    token fits, after an error symbol in place of what has the brackets if that is taken there. Else None."""
    e = h.env
    t = e.t
    if e.la is None or h.consume or h.pop > 0 or h.error is not None or e.err_shifts != _ERR_SHIFTS or e.nest > 0:
        return None
    kind = e.la.kind
    closes = BRACKETS[kind] == -1
    if not (closes or RECOVERS):
        return None
    budget = _TRIAL_STEPS
    closed = []
    left = False
    lo, hi = e.top.loc.start, e.top.loc.end
    top = e.top.below
    while top is not None and budget > 0:
        budget -= 1
        if closes:
            st, _, budget = _repair_step(t, top, kind, budget)
            if st != 2:
                return e.unread(top)
        code = t.action[top.state].get(1)
        if (closes or left) and code is not None and code >= 0:
            error = _Frame(code, h.info, Loc(lo, hi), top, top.states)
            st, _, budget = _repair_step(t, error, kind, budget)
            if st != 2:
                return Env(t, error, e.la, _ERR_SHIFTS, e.errors, 0, top.states)
        b = t.err_bracket[top.state]
        if b < 0:
            closed.append(-b)
        elif b > 0 and closed and closed[-1] == b:
            closed.pop()
        elif b > 0:
            if closed or not RECOVERS or b == kind or _can_be_inside(t, top.state, kind):
                return None
            left = True
        lo = min(lo, top.loc.start, key=lambda p: p.offset)
        hi = max(hi, top.loc.end, key=lambda p: p.offset)
        top = top.below
    return None


def _recover(h):
    r = _try_recover(h)
    if isinstance(r, Shifting):
        return r
    errs = _errs_list(r)
    return Rejected(errs[0] if errs else h.info, errs)


def _try_recover(h):
    """yacc-style recovery (docs/IR.md); the errors if no state takes the error symbol"""
    e = h.env
    t = e.t
    errors = e.errors
    if h.error is not None:
        errors = _add_err(errors, h.error)
    span = [None, None]

    def cover(loc):
        if span[0] is None or loc.start.offset < span[0].offset:
            span[0] = loc.start
        if span[1] is None or loc.end.offset > span[1].offset:
            span[1] = loc.end

    top = e.top
    for _ in range(h.pop):
        cover(top.loc)
        top = top.below
    la = e.la
    nest = 0
    if la is not None:
        cover(la.loc)
        if h.consume:
            la = None
        elif e.err_shifts == _ERR_SHIFTS:
            if la.kind == 0:
                return errors
            nest = max(e.nest + BRACKETS[la.kind], 0)
            la = None
    popped = False
    while True:
        row = t.action[top.state]
        code = row.get(1)
        if code is not None and code >= 0:
            break
        red = _only_reduction(row) if not popped else None
        if red is not None:
            try:
                top = _reduce_frame(t, top, red, top.states)
                continue
            except _ActionError as ex:
                errors = _add_err(errors, SyntaxErrorInfo(ex.loc, ex.message, (), ""))
                for _ in range(t.prod(red)[1]):
                    cover(top.loc)
                    top = top.below
                popped = True
                continue
        if top.below is None:
            return errors
        cover(top.loc)
        top = top.below
        popped = True
    lo, hi = span
    if lo is None or hi is None:
        lo = hi = top.loc.end
    states = top.states
    return Shifting(e, Env(t, _Frame(code, h.info, Loc(lo, hi), top, states), la, _ERR_SHIFTS, errors, nest, states))


def _only_reduction(row):
    prod = None
    for code in row.values():
        if code > -2 or (prod is not None and -code - 2 != prod):
            return None
        prod = -code - 2
    return prod


# The reductions a terminal may cause when it is only tried; with more, it counts as taken
_TRIAL_STEPS = 1000


def _feed(t, top, kind, most=_TRIAL_STEPS):
    """Feed a terminal on states only, with at most `most` reductions (None: any number): the frame after
    shifting it, the same frame on accept, None on an error."""
    steps = 0
    while True:
        code = t.action[top.state].get(kind)
        if code is None:
            return None
        if code == -1:
            return top
        if code >= 0:
            return _Frame(code, None, top.loc, top)
        if steps == most:
            return top
        steps += 1
        lhs, n = t.prod(-code - 2)
        f = top
        for _ in range(n):
            f = f.below
        top = _Frame(t.goto[f.state][lhs], None, f.loc, f)


def _expected(env):
    """The terminals the parser would take with this stack: a lookahead of a reduction may fail after it."""
    t = env.t
    return [k for k in sorted(t.action[env.top.state]) if k != 1 and _feed(t, env.top, k) is not None]


def _describe(t, at, kinds):
    """What the states at expect, whose terminals are kinds ("": say nothing), and whether that is a single category.
    A category stands for its terminals only if all of them are in kinds; the others are named as by _named."""
    names = []
    left = set(kinds)
    rest = set(_named(kinds))
    for c in [c for s in at for c in t.err_expects[s]]:
        c = t.categories[c]
        if all(k in kinds for k in c["terminals"]) and not left.isdisjoint(c["terminals"]):
            left.difference_update(c["terminals"])
            rest.difference_update(c["terminals"])
            if c["name"] not in names:
                names.append(c["name"])
    single = len(names) == 1 and not rest
    names += [TERM_NAMES[k] for k in sorted(rest)]
    if not names or len(names) > 8:
        return "", False
    desc = _text(names[0])
    for i, name in enumerate(names[1:], 2):
        desc = _msg("{0}, {1}" if i < len(names) else "{0} or {1}", desc, _text(name))
    return desc, single


def _unexpected(desc, ctx, found):
    """The message about a token where desc ("": too much to say) is expected after ctx"""
    ctx = _quote(ctx)
    if not desc:
        return _msg("unexpected {0} after {1}", found, ctx) if ctx else _msg("unexpected {0}", found)
    return _msg("expected {0} after {1}, found {2}", desc, ctx, found) if ctx else _msg("expected {0}, found {1}", desc, found)


def _syntax_error(env):
    if env.before is not None:
        env = env.before
    la = env.la
    t = env.t
    s = env.top.state
    found = TERM_NAMES[la.kind]
    kinds = _expected(env)
    desc, single = _describe(t, [s], kinds)
    fits = []
    for k in kinds:
        if k > 1:
            f = _feed(t, env.top, k)
            if f is not None and _feed(t, f, la.kind) is not None:
                fits.append(k)
    if single or len(fits) != 1:
        msg = _unexpected(desc, t.err_ctx[s], _text(found))
    elif la.kind == 0:
        msg = _msg("expected {0} at end of input", _text(TERM_NAMES[fits[0]]))
    else:
        msg = _msg("expected {0} before {1}", _text(TERM_NAMES[fits[0]]), _text(found))
    pending = []
    fr = env.top
    while fr is not None and fr.below is not None:
        b = t.err_bracket[fr.state]
        if b < 0:
            pending.append(-b)
        elif b > 0:
            if not pending:
                if b in fits:
                    p = fr.loc.start
                    msg = _msg("{0}; {1} at {2} has no matching {3}", msg, _text(t.state_symbols[fr.state]), str(p), _text(TERM_NAMES[b]))
                break
            if pending.pop() != b:
                break
        fr = fr.below
    return SyntaxErrorInfo(la.loc, msg, [TERM_NAMES[k] for k in _named(kinds)], found)


def run(t, state, tokens, max_errors=100, states=()):
    """Parse from the initial states, and go on after errors, up to max_errors of them: the value (_VOID:
    none), the errors and the last states of the handlers (() without a value)."""
    it = iter(tokens)
    cp = start(t, state, states)
    while isinstance(cp, (InputNeeded, Shifting, AboutToReduce)):
        cp = cp.offer(next(it)) if isinstance(cp, InputNeeded) else cp.resume()
    return _go_on(t, cp, it, max_errors)


class _Insert(_NamedTuple):
    nt: int
    value: object
    loc: Loc


def _full(cp, limit):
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
    errors = env.errors if last is None else _add_err(env.errors, last)
    return None if errors is None or errors[2] < limit else _errs_list(errors)[:limit]


def _go_on(t, cp, it, limit):
    """The rest of a parse, from the first error on.

    With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is
    tried first. If neither helps, the parser still goes on to find more errors, but there is no value
    then: it leaves out a token of a lexical error, does without the value of an action that failed, and
    makes up tokens where one is missing. Actions run only where all their values are there."""
    # The last token read
    last = cp.env.la if isinstance(cp, (HandlingError, AboutToReduce)) else None

    def read():
        nonlocal last
        tok = next(it, None)
        if tok is None:
            if last is None:
                raise RuntimeError("the tokens must end with EOF")
            # EOF again. (It may have been made an ERROR token.)
            tok = Token(0, UNIT, Loc(last.loc.end, last.loc.end), "")
        last = tok
        return last

    # Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
    pending = []
    buf = []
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
            return _VOID, errors, ()
        if isinstance(cp, InputNeeded):
            e = cp.env
            if pending:
                nxt = pending.pop(0)
                if isinstance(nxt, _Insert):
                    # If an action failed since the repair, the stack may be another one, where the nonterminal has no place
                    to = t.goto[e.top.state].get(nxt.nt)
                    if to is None:
                        continue
                    cp = _decide(e.push(to, nxt.value, nxt.loc, e.top))
                else:
                    void = lost
                    # It is plain, whatever its guards say
                    cp = _decide(cp.offered(nxt).replace(read=nxt.kind))
            else:
                since += 1
                cp = cp.offer(buf.pop(0) if buf else read())
        elif isinstance(cp, Shifting) and void:
            void = False
            e = cp.after
            cp = _decide(e.replace(top=e.top._replace(value=_VOID)))
        elif isinstance(cp, (Shifting, AboutToReduce)):
            cp = cp.resume()
        elif isinstance(cp, HandlingError):
            may = not cp.consume and since >= 2 and not pending and _unfit(cp.env)
            env = _try_repair(cp, True, pending, buf, read) if may and REPAIR else None
            if env is not None:
                since = 0
                cp = InputNeeded(env)
                continue
            env = _leave(cp)
            if env is not None:
                cp = _decide(env)
                continue
            if RECOVERS:
                r = _try_recover(cp)
                if isinstance(r, Shifting):
                    cp = r
                    continue
            lost = True
            if cp.consume:
                # The parser without the lookahead. What follows from that is not reported for some tokens
                cp = InputNeeded(cp.env.replace(la=None, err_shifts=_ERR_SHIFTS))
                continue
            if cp.reduce is not None:
                cp = _decide(_reduce_void(cp, cp.reduce))
                continue
            env = _try_repair(cp, False, pending, buf, read) if may else None
            if env is not None:
                since = 0
                cp = InputNeeded(env)
            else:
                cp = _recover(cp)
        elif isinstance(cp, Accepted):
            return (_VOID, cp.errors[:limit], ()) if lost else (cp.value, cp.errors[:limit], cp.states)
        elif isinstance(cp, Rejected):
            return _VOID, cp.errors[:limit], ()
        else:
            raise RuntimeError("the tokens must end with EOF")


# ---------------- Repairs ----------------

_REPAIR_COST = 3
_REPAIR_CHECK = 3
_REPAIR_TOKENS = 12
_REPAIR_BUDGET = 4000


def _repair_step(t, top, kind, budget):
    """Feed a terminal on states only: 0 after a shift, 1 on accept, 2 on an error or without a budget; the
    frame, and the budget that is left."""
    while True:
        budget -= 1
        code = t.action[top.state].get(kind)
        if code is None or budget < 0:
            return 2, top, budget
        if code == -1:
            return 1, top, budget
        if code >= 0:
            return 0, _Frame(code, None, NO_LOC, top), budget
        lhs, n = t.prod(-code - 2)
        f = top
        for _ in range(n):
            f = f.below
        top = _Frame(t.goto[f.state][lhs], None, NO_LOC, f)


class _LrTrial:
    """The stacks that a repair is tried on: here one, in _GlrTrial all that are alive. Nothing but states."""

    def __init__(self, t):
        self.t = t

    def step(self, top, kind, budget):
        return _repair_step(self.t, top, kind, budget)

    def goto(self, top, nt):
        """Push a nonterminal. None if it has no place there."""
        to = self.t.goto[top.state].get(nt)
        return None if to is None else _Frame(to, None, NO_LOC, top)


def _repair_search(keep, stacks, top, toks):
    """The repair at the error: (number of tokens deleted, symbols inserted: a terminal k as k, a
    nonterminal n as -n - 1), or None. toks are the erroneous token and the ones after it."""
    terms = REPAIR_TERMS
    cands = [-n - 1 for n, _ in REPAIR_NTS] if keep else []
    cands += [k for k in range(2, len(terms)) if terms[k] != -1 and not (keep and terms[k] == -3)]
    budget = _REPAIR_BUDGET
    end = len(toks)
    # The best repair so far, and the token that it gets to
    reach = -1
    best = None

    def furthest(fr, i):
        """The token that the parser gets to from token i, if a token is taken in any reading."""
        nonlocal budget
        far = i
        if i < end:
            for k in _readings(toks[i].kind):
                st, nf, budget = stacks.step(fr, k, budget)
                far = max(far, i if st == 2 else end if st == 1 else furthest(nf, i + 1))
                if far == end:
                    break
        return far

    def check(fr, d, seq):
        """Look at a repair. True if none can be better."""
        nonlocal reach, best
        i = furthest(fr, d)
        if i >= min(end, d + _REPAIR_CHECK) and i > reach:
            reach, best = i, (d, seq)
        return i == end

    def dfs(fr, n, seq, d):
        nonlocal budget
        if n == 0:
            return check(fr, d, seq)
        for c in cands:
            if budget <= 0:
                return True
            if c >= 0:
                st, nf, budget = stacks.step(fr, c, budget)
                if st != 0:
                    continue
            else:
                budget -= 1
                nf = stacks.goto(fr, -c - 1)
                if nf is None:
                    continue
            if dfs(nf, n - 1, seq + [c], d):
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


def _unfit(env):
    """Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
    input repairs."""
    return env.la is not None and env.top.state < env.t.reducing and env.read is not None and env.read not in env.t.action[env.top.state]


def _try_repair(h, keep, pending, buf, read):
    e = h.env
    how = _apply_repair(e.t, keep, _LrTrial(e.t), e.top, e.la, pending, buf, read, list(e.states))
    if how is None:
        return None
    errors = e.errors if h.error is None else _add_err(e.errors, _repaired(h.error, keep, how))
    return e.unread(e.top).replace(la=None, errors=errors)


def _repaired(info, keep, how):
    return info.with_message(_msg("{0} (repaired by {1})", info.source, how)) if keep else info


def _apply_repair(t, keep, stacks, top, la, pending, buf, read, states=()):
    """Look for a repair before the token la. If there is one, drop the deleted tokens (la and the first
    ones of buf, which holds tokens read ahead), queue the inserted symbols in pending, and say what it
    does. None if there is no repair."""
    toks = [la]
    while len(toks) < _REPAIR_TOKENS and toks[-1].kind != 0:
        k = len(toks) - 1
        if k == len(buf):
            buf.append(read())
        if buf[k].kind == 1:
            break
        toks.append(buf[k])
    found = _repair_search(keep, stacks, top, toks)
    if found is None:
        return None
    d, seq = found
    at = toks[d].loc.start
    loc = Loc(at, at)
    inserted = []
    try:
        for c in seq:
            if c >= 0:
                code = REPAIR_TERMS[c]
                v = UNIT if code < 0 or not keep else t.act(code, [], [], loc, states)
                inserted.append(Token(c, v, loc, ""))
            else:
                p = next(p for n, p in REPAIR_NTS if n == -c - 1)
                inserted.append(_Insert(-c - 1, t.act(p, [], [], loc, states), loc))
    except (ActionError, _ActionError):
        return None
    names = " ".join([_text(TERM_NAMES[c] if c >= 0 else NT_NAMES[-c - 1]) for c in seq])
    deleted = " ".join([_text(TERM_NAMES[tok.kind]) for tok in toks[:d]])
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

# The reductions that the parser may make for each token it has read, and the tokens to add to those
_GLR_LIMIT = 200
_GLR_TOKENS = 1000


class _GNode:
    __slots__ = ("state", "end", "edges")

    def __init__(self, state, end):
        self.state = state
        self.end = end
        self.edges = []


class _GDeriv(_NamedTuple):
    prod: int
    kids: tuple
    end: Pos


class _GEdge:
    __slots__ = ("to", "leaf", "derivs", "score", "done", "void", "value", "loc", "depth")

    def __init__(self, to, leaf, derivs):
        self.to = to
        self.leaf = leaf
        self.derivs = derivs
        self.score = -1
        self.done = False
        # There is no value: it has a token made up to find more errors, or its action failed
        self.void = False
        self.depth = 0
        self.value = None
        self.loc = NO_LOC


def _glr_actions(t, state, kind):
    code = t.action[state].get(kind)
    if code is None:
        return ()
    return (code,) + t.extra.get((state, kind), ())


def _glr_paths(n, k, via):
    out = []
    kids = []

    def go(node, k, used):
        if k == 0:
            if via is None or used:
                out.append((node, tuple(reversed(kids))))
            return
        for e in node.edges:
            kids.append(e)
            go(e.to, k - 1, used or e is via)
            kids.pop()

    go(n, k, False)
    return out


def _glr_reduce(t, live, kind, limit):
    """Make every reduction that a terminal allows on the stacks that end in the nodes live: these and the
    nodes the reductions lead to, or None if there are more than limit reductions; and how many there are."""
    frontier = list(live)
    end = live[0].end
    work = 0
    queue = []
    for n in live:
        for code in _glr_actions(t, n.state, kind):
            if code <= -2:
                queue.append((n, -code - 2, None))
    qi = 0
    while qi < len(queue):
        n, p, via = queue[qi]
        qi += 1
        lhs, size = t.prod(p)
        for pred, kids in _glr_paths(n, size, via):
            s2 = t.goto[pred.state][lhs]
            d = _GDeriv(p, kids, pred.end)
            # Not one of live: if a repair inserted a nonterminal, that is a phrase of its own
            m = next((x for x in frontier[len(live) :] if x.state == s2), None)
            if m is None:
                work += 1
                m = _GNode(s2, end)
                m.edges.append(_GEdge(pred, None, [d]))
                frontier.append(m)
                for code in _glr_actions(t, s2, kind):
                    if code <= -2:
                        queue.append((m, -code - 2, None))
                continue
            old = next((e for e in m.edges if e.to is pred), None)
            if old is not None:
                if d not in old.derivs:
                    old.derivs.append(d)
                    work += 1
                continue
            work += 1
            e = _GEdge(pred, None, [d])
            m.edges.append(e)
            for x in frontier:
                for code in _glr_actions(t, x.state, kind):
                    if code <= -2 and t.prod(-code - 2)[1] > 0:
                        queue.append((x, -code - 2, e))
        if work > limit:
            return None, work
    return frontier, work


def _glr_push(live, states, tok):
    """The nodes after a symbol, which leads from a state to states(state)"""
    to = []
    for n in live:
        for state in states(n.state):
            m = next((x for x in to if x.state == state), None)
            if m is None:
                m = _GNode(state, tok.loc.end)
                to.append(m)
            m.edges.append(_GEdge(n, tok, []))
    return to


def _glr_shift(t, live, tok):
    return _glr_push(live, lambda s: [c for c in _glr_actions(t, s, tok.kind) if c >= 0], tok)


def _glr_insert(t, live, nt, tok):
    return _glr_push(live, lambda s: [t.goto[s][nt]] if nt in t.goto[s] else [], tok)


class _GlrTrial:
    """As _LrTrial. A stack is the list of the nodes that the stacks end in."""

    def __init__(self, t):
        self.t = t

    def step(self, top, kind, budget):
        budget -= 1
        if budget < 0:
            return 2, None, budget
        nodes, work = _glr_reduce(self.t, top, kind, budget)
        budget -= work
        if nodes is None:
            return 2, None, budget
        if any(-1 in _glr_actions(self.t, n.state, kind) for n in nodes):
            return 1, nodes, budget
        to = _glr_shift(self.t, nodes, Token(kind, UNIT, NO_LOC, ""))
        return 0 if to else 2, to, budget

    def goto(self, top, nt):
        return _glr_insert(self.t, top, nt, Token(0, UNIT, NO_LOC, "")) or None


def _glr_takes(t, live, kind, steps):
    """Whether a stack that ends in one of the nodes live takes a terminal (None: that takes more than steps
    reductions), and the steps left."""
    nodes, work = _glr_reduce(t, live, kind, steps)
    takes = None if nodes is None else any(code >= -1 for n in nodes for code in _glr_actions(t, n.state, kind))
    return takes, steps - work


def _glr_syntax_error(t, frontier, live, tok):
    """live: the frontier before the reductions the token caused. What it takes is expected."""
    kind = tok.kind
    dead = [n for n in frontier if not _glr_actions(t, n.state, kind)] or frontier
    s = dead[0].state
    found = TERM_NAMES[kind]
    kinds = [k for k in range(len(TERM_NAMES)) if k != 1 and _glr_takes(t, live, k, _TRIAL_STEPS)[0] is not False]
    desc, _ = _describe(t, [s] + [n.state for n in frontier], kinds)
    return SyntaxErrorInfo(tok.loc, _unexpected(desc, t.err_ctx[s], _text(found)), [TERM_NAMES[k] for k in kinds], found)


def _glr_span(e):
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


def _glr_scores(t, root):
    stack = [(root, False)]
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
        e.score = max(_glr_deriv_score(d) for d in e.derivs)


def _glr_deriv_score(d):
    return (1 if PREFER[d.prod] else 0) + sum(k.score for k in d.kids)


def _glr_choose(e):
    """The first of the best readings, and how many there are"""
    cands = [d for d in e.derivs if _glr_deriv_score(d) == e.score]
    return cands[0], len(cands)


def _glr_eval(t, root, errors, limit, seen):
    """Run the actions of the chosen readings. What has no value because of an error is void, and so is
    what it is a part of, whose action does not run. The value (_VOID: none); errors gets the errors, up to
    limit. If only what the readings are made of is asked for, that an action fails is no error: seen gets the
    tokens (True) and productions (False)."""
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
            if seen:
                seen(True, e.leaf.kind, e.loc)
            continue
        d, ties = _glr_choose(e)
        info = None
        if ties > 1 and not first:
            e.loc = _glr_span(e)
            name = NT_NAMES[t.prod(d.prod)[0]]
            info = SyntaxErrorInfo(e.loc, _msg("ambiguous input: {0} ways to read this as {1}", str(ties), _text(name)), (), "")
        else:
            pend = [k for k in d.kids if not k.done]
            if pend:
                stack.extend(reversed(pend))
                continue
            vals = [k.value for k in d.kids]
            locs = [k.loc for k in d.kids]
            e.loc = _covered(locs) if locs else Loc(d.end, d.end)
            if seen:
                seen(False, d.prod, e.loc)
            e.void = any(k.void for k in d.kids)
            if not e.void:
                try:
                    e.depth = t.depth(d.prod, [k.depth for k in d.kids], e.loc)
                    e.value = t.act(d.prod, vals, locs, e.loc, [])
                except (ActionError, _ActionError) as ex:
                    e.void, e.depth = True, 0
                    info = None if seen else SyntaxErrorInfo(ex.loc if isinstance(ex, _ActionError) else e.loc, ex.message if isinstance(ex, _ActionError) else _text(ex.message), (), "")
        if info is not None:
            e.void = True
            errors.append(info)
            if len(errors) >= limit:
                return _VOID
        e.done = True
        stack.pop()
    return _VOID if root.void else root.value


class _Glr:
    """The GLR parser between two tokens"""

    def __init__(self, t, state):
        self.t = t
        # The nodes that the stacks end in after each symbol that was pushed. Nothing changes them, so the
        # parser can go back to any of them.
        self.history = [[_GNode(state, NO_LOC.end)]]
        # For places in it, what error_place found from there
        self.error_places = {}
        self.err_shifts = 0
        self.nest = 0
        self.pending = []
        self.buf = []

    def error_place(self):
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
            if _glr_takes(self.t, self.history[i], 1, _TRIAL_STEPS)[0]:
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

    def leave_place(self, kind):
        """Where the parser goes on if the token ends what has the error, as _leave: the place, and whether
        the error symbol comes first there."""
        t = self.t
        closes = BRACKETS[kind] == -1
        if not (closes or RECOVERS):
            return None
        steps = _TRIAL_STEPS
        closed = 0
        left = False
        for i in range(len(self.history) - 1, -1, -1):
            if closed == 0:
                if closes:
                    takes, steps = _glr_takes(t, self.history[i], kind, steps)
                    if takes is None:
                        return None
                    if takes:
                        return i, False
                if (closes or left) and i + 1 < len(self.history):
                    # Whether a stack takes the error symbol, and then the token
                    nodes, work = _glr_reduce(t, self.history[i], 1, steps - 1)
                    steps -= 1 + work
                    if nodes is None:
                        return None
                    to = _glr_shift(t, nodes, Token(1, None, NO_LOC, ""))
                    takes, steps = _glr_takes(t, to, kind, steps) if to else (False, steps)
                    if takes is None:
                        return None
                    if takes:
                        return i, True
            steps -= 1
            if steps < 0:
                return None
            closed += self.bracket(i)
            if closed > 0:
                state = self.history[i][0].state
                if not RECOVERS or t.err_bracket[state] == kind or _can_be_inside(t, state, kind):
                    return None
                closed = 0
                left = True
        return None

    def bracket(self, place):
        """1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0"""
        b = self.t.err_bracket[self.history[place][0].state]
        return (b > 0) - (b < 0)

    def back(self, place):
        for i in range(place + 1, len(self.history)):
            self.error_places.pop(i, None)
        del self.history[place + 1 :]

    def recover(self, tok, info):
        """Go back to the last place that takes the error symbol, and shift it instead of what was read
        since and, if it is discarded, the token. As _try_recover."""
        # Recovery just happened and this token still does not fit: discard it
        again = tok.kind != 1 and self.err_shifts == _ERR_SHIFTS
        if again and tok.kind == 0:
            return False
        place = self.error_place()
        if place is None:
            return False
        self.nest = max(self.nest + BRACKETS[tok.kind], 0) if again else 0
        self.shift_error(place, tok.loc, info)
        self.err_shifts = _ERR_SHIFTS
        if not again and tok.kind != 1:
            self.buf.insert(0, tok)
        return True

    def shift_error(self, place, last, info):
        """Go back to the place, and shift the error symbol instead of what was read since and what is at last."""
        start = last.start
        if place + 1 < len(self.history):
            start = self.history[place + 1][0].edges[0].leaf.loc.start
        self.back(place)
        nodes, _ = _glr_reduce(self.t, self.history[-1], 1, _REPAIR_BUDGET)
        self.history.append(_glr_shift(self.t, nodes, Token(1, info, Loc(start, last.end), "")))


def _glr_run(t, state, tokens, max_errors=100, seen=None):
    """Parse with a graph-structured stack, and go on after errors as _go_on, up to max_errors of them: the
    value (_VOID: none) and the errors."""
    it = iter(tokens)
    p = _Glr(t, state)
    pending, buf = p.pending, p.buf
    errors = []
    work = 0
    count = _GLR_TOKENS
    # There is no value at the end
    lost = False
    while True:
        live = p.history[-1]
        made = False
        if pending:
            tok = pending.pop(0)
            if isinstance(tok, _Insert):
                p.history.append(_glr_insert(t, live, tok.nt, Token(0, tok.value, tok.loc, "")))
                continue
            made = lost
        else:
            tok = buf.pop(0) if buf else next(it)
        kind = tok.kind
        if kind == 1:
            info = _token_error(tok)
            errors.append(info)
            if len(errors) >= max_errors:
                return _VOID, errors
            if not (RECOVERS and p.recover(tok, info)):
                # Leave it out
                lost = True
                p.err_shifts = _ERR_SHIFTS
            continue
        count += 1
        limit = _GLR_LIMIT * count
        nodes, more = _glr_reduce(t, live, kind, limit - work)
        work += more
        if nodes is None:
            errors.append(SyntaxErrorInfo(tok.loc, _msg("too ambiguous: gave up after {0} reductions", str(limit)), (), ""))
            return _VOID, errors
        if kind == 0:
            for n in nodes:
                if -1 in _glr_actions(t, n.state, 0):
                    value = _glr_eval(t, n.edges[0], errors, max_errors, seen)
                    return _VOID if lost else value, errors
        to = _glr_shift(t, nodes, tok)
        if to:
            if made:
                for n in to:
                    for e in n.edges:
                        e.void = True
            p.history.append(to)
            p.err_shifts = max(p.err_shifts, 1) - 1
            continue
        # No stack takes the token. As in _go_on, right after an error this is not reported
        error = _glr_syntax_error(t, nodes, live, tok) if p.err_shifts == 0 else None
        if error is not None and len(errors) + 1 >= max_errors:
            return _VOID, errors + [error]
        if REPAIR:
            how = _apply_repair(t, True, _GlrTrial(t), live, tok, pending, buf, lambda: next(it))
            if how is not None:
                if error is not None:
                    errors.append(_repaired(error, True, how))
                continue
        if error is not None:
            errors.append(error)
        if p.err_shifts == _ERR_SHIFTS and p.nest == 0:
            place = p.leave_place(kind)
            if place is not None:
                if place[1]:
                    # What was dropped ends where the last symbol ends
                    end = p.history[-1][0].end
                    p.shift_error(place[0], Loc(end, end), errors[-1])
                else:
                    p.back(place[0])
                buf.insert(0, tok)
                continue
        if RECOVERS and p.recover(tok, errors[-1]):
            continue
        lost = True
        if _apply_repair(t, False, _GlrTrial(t), live, tok, pending, buf, lambda: next(it)) is None:
            return _VOID, errors


# ---------------- Other dialects ----------------

# (docs/IR.md, "Other dialects")
_DIALECTS = IR["dialects"]


def _has(when, config):
    """Whether a condition holds"""
    return _DIALECTS["conditions"][when]["holds"][config]


def _why(when):
    return _DIALECTS["conditions"][when]["text"]


def _pieces(chosen, config, scan):
    """What the lexer of a configuration skips, in pieces: one match, or all until the context that it enters is
    left. Of each, where it starts and ends, and the skips in it that the chosen dialect does not have; but none
    in a context that such a skip entered."""
    lexer = IR["configs"][config]["lexer"]
    patterns, whens = LEXERS[lexer]["patterns"], _DIALECTS["skips"][lexer]
    out, piece, noted = [], None, None
    for k, loc, before, after in scan:
        if patterns[k]["target"]["k"] != "Skip":
            piece = noted = None
            continue
        if piece is None:
            piece = loc.start.offset, before, []
        if noted is None and not _has(whens[k], chosen):
            piece[2].append((loc, whens[k]))
            noted = before
        if noted is not None and after <= noted:
            noted = None
        if after <= piece[1]:
            out.append((piece[0], loc.end.offset, piece[2]))
            piece = None
    return out


def _note_skips(chosen, other, text, x, scan):
    """The skips of the text as another dialect that the chosen one does not have, unless it skips the same text"""
    if IR["configs"][chosen]["lexer"] == IR["configs"][other]["lexer"]:
        return []
    notes, mine = [], []
    tokenize(text, chosen, x, scan=mine)
    mine = iter(_pieces(chosen, chosen, mine))
    # What the chosen dialect skips without a token between
    start = end = 0
    for a, b, more in _pieces(chosen, other, scan):
        if not more:
            continue
        while end < b:
            q = next(mine, None)
            if q is None:
                break
            start, end = start if q[0] == end else q[0], q[1]
        if start > a or end < b:
            notes += more
    return notes


def _usual_reduction(t, state):
    """The production by which a state reduces most often, or None"""
    prods = [-c - 2 for c in t.action[state].values() if c <= -2]
    return max(prods, key=lambda p: (prods.count(p), -p)) if prods else None


# The most places that are reported
_MAX_NOTES = 100
# The work that explaining takes: each phrase is explained once, and at most this many times part of the text is read
_MAX_READS = 1000


def _implies(a, b):
    """Whether the condition a is enough for b"""
    return all(_has(b, k) for k in range(len(IR["configs"])) if _has(a, k))


def _note(chosen, notes, at, w):
    """Add a place that needs a condition, unless the chosen dialect has it. If something else that begins there needs
    one too, only the stronger one counts, by the better name."""
    if _has(w, chosen):
        return
    for i, (loc, u) in enumerate(notes):
        if loc.start.offset != at.start.offset:
            continue
        enough, needed = _implies(u, w), _implies(w, u)
        if needed and (not enough or _DIALECTS["conditions"][w]["what"]):
            notes[i] = (loc, w)
        if enough or needed:
            return
    notes.append((at, w))


# A symbol of the text read as another dialect is (sym, first, last, upto): a terminal k as k, a nonterminal n as
# -n - 1; the tokens it stands for, from `first` up to `last`; and how many phrases were found up to its end.
# A phrase of a production that the chosen dialect does not have is (production, symbol, its parts, the first phrase
# in it).
class _Reading:
    """The text read as another dialect, against the tables of the chosen one."""

    def __init__(self, chosen, t):
        self.chosen, self.t = chosen, t
        self.tokens = []
        # Inner ones and those further left first
        self.phrases = []
        # The symbols on the stack of the other dialect
        self.symbols = []
        # How many parts were read
        self.reads = 0
        # Stacks of states: each state with the index of the one below it, the bottom with its own
        self.stacks = []
        # For each nonterminal, once it is known, a state that can go on after it and the one that this leads to.
        # What a phrase can be does not depend on the state
        self.starts = {}

    def shift(self, kind):
        """The other dialect reads the last token, as this terminal."""
        self.symbols.append((kind, len(self.tokens) - 1, len(self.tokens), len(self.phrases)))

    def reduce(self, prod, lhs_n, at):
        """The other dialect reads the last n symbols as the nonterminal, before the token at."""
        (lhs, n), symbols = lhs_n, self.symbols
        base = len(symbols) - n
        parts = symbols[base:]
        del symbols[base:]
        live = _has(_DIALECTS["productions"][prod][1], self.chosen)
        span = (-lhs - 1, parts[0][1] if n else at, at, len(self.phrases) + (not live))
        if not live:
            self.phrases.append((prod, span, parts, symbols[-1][3] if symbols else 0))
        symbols.append(span)

    def notes(self, state, end):
        """What the chosen dialect does not have, at most 100. end: the number of tokens before the end of input."""
        notes = []
        # Phrases that the chosen dialect does not have, the first one last, each with the token where it fails (None:
        # its condition says nothing)
        todo = self.read(state, None, (0, 0, end, len(self.phrases)), 0)[::-1]
        # Of each phrase: 1 once it was explained, 2 with a token
        explained = bytearray(len(self.phrases))
        while todo and len(notes) < _MAX_NOTES:
            k, at = todo.pop()
            # (One that contains it may have it too)
            how = 1 if at is None else 2
            if explained[k] >= how:
                continue
            explained[k] = how
            prod, span, parts, start = self.phrases[k]
            if at is not None:
                _note(self.chosen, notes, self.tokens[at][1] if span[1] <= at < span[2] else self.loc(span), _DIALECTS["productions"][prod][0])
            inner = []
            for part in parts:
                sym, first, last, upto = part
                if sym >= 0:
                    _note(self.chosen, notes, self.loc(part), _DIALECTS["terminals"][sym])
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

    def start(self, nt):
        if nt not in self.starts:
            t = self.t
            self.starts[nt] = next(((s, row[nt]) for s, row in enumerate(t.goto) if nt in row), None)
        return self.starts[nt]

    def loc(self, span):
        _, first, last, _ = span
        start = self.tokens[first][1].start
        return Loc(start, self.tokens[last - 1][1].end if last > first else start)

    def read(self, state, goal, span, start):
        """Read the tokens of the span as the chosen dialect does, from the state, up to goal (None: the whole text).
        Where that fails, a phrase of the other dialect is why, which counts as read then. Gives these, each with the
        token. start: the first phrase in the span."""
        found = []
        self.reads += 1
        if self.reads > _MAX_READS:
            return found
        self.stacks = [(state, 0)]
        _, first, last, upto = span
        # The stack before each token
        before = [0] * (last - first + 1)
        i = first
        while len(found) < _MAX_NOTES:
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
            new = i < last and not _has(_DIALECTS["terminals"][kind], self.chosen)
            for k in range(start, upto):
                sym, f, e, _ = self.phrases[k][1]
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

    def take(self, top, sym, nxt):
        """The stack after the symbol, or None if it does not fit. nxt: the terminal that causes the reductions before a
        nonterminal."""
        t = self.t
        for _ in range(_TRIAL_STEPS):
            state = self.stacks[top][0]
            code = t.action[state].get(nxt)
            if sym < 0:
                to = t.goto[state].get(-sym - 1)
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

    def ends(self, top, goal, nxt):
        """Whether what is on the stack is a phrase that leads to the state goal."""
        for _ in range(_TRIAL_STEPS):
            state, below = self.stacks[top]
            if state == goal and below == 0 and top != 0:
                return True
            after = self.reduced(top, self.t.action[state].get(nxt))
            if after is None:
                return False
            top = after
        return False

    def reduced(self, top, code):
        """The stack after a reduction: by the code, if it is one, else by the production that the state reduces by most
        often (what follows a phrase may not be possible where it is read here). None if there is none, or not on this
        stack."""
        t, state = self.t, self.stacks[top][0]
        prod = -code - 2 if code is not None and code <= -2 else _usual_reduction(t, state)
        if prod is None:
            return None
        lhs, n = t.prod(prod)
        for _i in range(n):
            if top == 0:
                return None
            top = self.stacks[top][1]
        to = t.goto[self.stacks[top][0]].get(lhs)
        if to is None:
            return None
        self.stacks.append((to, top))
        return len(self.stacks) - 1


def _try(chosen, other, start, text, x, states, max_depth):
    """Read the text as the dialect `other` from the start rule, and note what the chosen one does not have.
    None if it is an error there too. The actions run only if there are effects, since what a token is may depend on
    them."""
    t, chosen_t = tables(other, x), tables(chosen, x)
    t.max_depth = max_depth
    r = _Reading(chosen, chosen_t)
    scan = []
    toks = tokenize(text, other, x, scan=scan)
    if any(tok.kind == 1 for tok in toks):
        return None
    if HANDLERS or IR["guards"]:
        cp = globals()["start"](t, t.start_states[start], initial_states(x, states))
        it = iter(toks)
        while not isinstance(cp, Accepted):
            if isinstance(cp, InputNeeded):
                tok = next(it)
                r.tokens.append((tok.kind, tok.loc))
                cp = cp.offer(tok)
                continue
            if isinstance(cp, Shifting):
                kind = cp.before.read
                r.tokens[-1] = (kind, r.tokens[-1][1])
                r.shift(kind)
            elif isinstance(cp, AboutToReduce):
                r.reduce(cp.production, t.prod(cp.production), len(r.tokens) - (cp.env.la is not None))
            else:
                return None
            cp = cp.resume()
    else:
        stack = [t.start_states[start]]
        for at, (kind, _, loc, _) in enumerate(toks):
            r.tokens.append((kind, loc))
            while True:
                code = t.action[stack[-1]].get(kind)
                if code is None:
                    return None
                if code >= -1:
                    break
                lhs, n = t.prod(-code - 2)
                r.reduce(-code - 2, (lhs, n), at)
                del stack[len(stack) - n :]
                stack.append(t.goto[stack[-1]][lhs])
            if code >= 0:
                stack.append(code)
                r.shift(kind)
    return r.notes(chosen_t.start_states[start], len(toks) - 1) + _note_skips(chosen, other, text, x, scan)


def _try_glr(chosen, other, start, text, x, states, max_depth):
    """_try with the GLR parser. The actions do run: which reading is the best is known only then."""
    notes = []

    def seen(token, i, loc):
        if len(notes) < _MAX_NOTES:
            _note(chosen, notes, loc, _DIALECTS["terminals"][i] if token else _DIALECTS["productions"][i][0])

    t = tables(other, x)
    t.max_depth = max_depth
    scan = []
    if _glr_run(t, t.start_states[start], tokenize(text, other, x, scan=scan), 1, seen)[1]:
        return None
    return notes + _note_skips(chosen, other, text, x, scan)


def _dialect(chosen, start, text, x, states, max_depth):
    """The nearest dialect that takes the text, and why the chosen one does not, in the order of the text (at most
    100): the first with reasons, else the first (only precedences may differ). None if there is none."""
    first = None
    for other in _DIALECTS["tries"][chosen]:
        notes = (_try_glr if IR["glr"] else _try)(chosen, other, start, text, x, states, max_depth)
        if not notes:
            if notes is not None and first is None:
                first = other, []
            continue
        notes.sort(key=lambda n: n[0].start.offset)
        why = []
        for loc, w in notes[:_MAX_NOTES]:
            what, when = _DIALECTS["conditions"][w]["what"], _text(_why(w))
            why.append(SyntaxErrorInfo(loc, _msg("{0} requires {1}", _text(what), when) if what else _msg("requires {0}", when)))
        return other, why
    return first


# ---------------- API ----------------


def _start_of(name):
    for k, s in enumerate(IR["starts"]):
        if s["name"] == name:
            return k, s
    raise KeyError(f"`{name}` is not a start rule")


def check(start_rule, value, x=None, levels=None):
    """The reports of the start rule's `#[check]` function on a value (empty without one)."""
    _, s = _start_of(start_rule)
    if s["check"] is None:
        return []
    return run_check(s["check"], value, x, levels)


def parse(start_rule, text, config=0, x=None, levels=None, max_errors=100, max_depth=MAX_DEPTH, reports=None, states=None, last_states=None, lenient=None):
    """Parse and give the value. Errors and error-level reports of the check raise ParseError. `reports`
    gets all reports. If the text is of another configuration, the errors say what it requires, or with a level
    in `lenient` it is parsed as that, and what it requires is reported at this level. `states` are the initial
    states of the handlers, by name; the others start with the declared ones. `last_states`, a dict, gets the
    states at the end, if there is a value."""
    k, _ = _start_of(start_rule)
    value, errors, last = _parse(k, text, config, x, max_errors, max_depth, states)
    found = []
    # An error that an action made has no `found`
    if _DIALECTS is not None and any(e.found for e in errors):
        dialect = _dialect(config, k, text, x, states, max_depth)
        if dialect is not None:
            other, why = dialect
            if lenient is None:
                errors = errors if not why else sorted(why + [e for e in errors if not e.found], key=lambda e: e.loc.start.offset)[:max_errors]
            else:
                why = why or [e for e in errors if e.found]
                value, errors, last = _parse(k, text, other, x, max_errors, max_depth, states)
                found = [Report(lenient, None, e.source, e.loc) for e in why if lenient != "none"]
    if last_states is not None and value is not _VOID:
        last_states.update(zip([h["name"] for h in HANDLERS], last))
    has_value = value is not _VOID
    if has_value:
        found += check(start_rule, value, x, levels)
    if reports is not None:
        reports.extend(found)
    if errors or any(r.level == "error" for r in found):
        raise ParseError(errors, found, has_value, value if has_value else None)
    return value


def _parse(start, text, config, x, max_errors, max_depth, states):
    """The value (_VOID: none), the errors and the last states of the handlers"""
    t = tables(config, x)
    t.max_depth = max_depth
    toks = tokenize(text, config, x)
    if IR["glr"]:
        return *_glr_run(t, t.start_states[start], toks, max_errors), ()
    try:
        first = initial_states(x, states)
    except _ActionError as e:
        return _VOID, [SyntaxErrorInfo(e.loc, e.message, (), "")], ()
    return run(t, t.start_states[start], toks, max_errors, first)
