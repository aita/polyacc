# ---------------- Functions on strings ----------------
# Only in parsers whose spec uses them. Positions count characters.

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


def _str_contains(s: str, t: str) -> bool:
    return t in s


def _str_starts(s: str, t: str) -> bool:
    return s.startswith(t)


def _str_ends(s: str, t: str) -> bool:
    return s.endswith(t)


def _str_slice(s: str, i: int, j: int) -> str:
    return s[i:j]


def _str_replace(s: str, a: str, b: str) -> str:
    return s.replace(a, b) if a else s


def _str_trim(s: str) -> str:
    return s.strip(_SPACE)


def _str_trim_start(s: str) -> str:
    return s.lstrip(_SPACE)


def _str_trim_end(s: str) -> str:
    return s.rstrip(_SPACE)


def _str_lower(s: str) -> str:
    """(Only of ASCII letters)"""
    return s.translate(_LOWER)


def _str_upper(s: str) -> str:
    return s.translate(_UPPER)


def _str_split(s: str, sep: str) -> list[str]:
    return s.split(sep) if sep else [s]


def _str_join(xs: _abc.Iterable[str], sep: str) -> str:
    return sep.join(xs)


def _int_of_base(s: str, base: int, loc: Loc) -> int:
    if not 2 <= base <= 36:
        raise _ActionError(_msg("parse_int: the base {0} is not between 2 and 36", str(base)), loc)
    digits = s[1:] if s[:1] == "-" else s
    if not (digits.isascii() and digits.isalnum() and int(max(digits.lower()), 36) < base):
        raise _ActionError(_msg("parse_int: invalid integer {0}", _py_repr(s)), loc)
    digits = digits.lstrip("0")
    # (int() may refuse, or take long for, many digits)
    v = 2**64 if len(digits) > 64 else int(digits or "0", base)
    if s[0] == "-":
        v = -v
    if not -(2**63) <= v < 2**63:
        raise _ActionError(_msg("parse_int: integer out of range {0}", _py_repr(s)), loc)
    return v


def _hex_float(s: str, loc: Loc) -> float:
    m = _HEX_RE.fullmatch(s)
    if not m:
        raise _ActionError(_msg("parse_float: invalid float {0}", _py_repr(s)), loc)
    sign, number, minus, exp = m.groups()
    exp = (exp or "0").lstrip("0")
    try:
        return float.fromhex(f"{sign}0x{number}p{minus or ''}{exp[:16] or '0'}")
    except OverflowError:
        return float(sign + "inf")


def _unescape(s: str, loc: Loc) -> str:
    def one(m: _re.Match[str]) -> str:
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
        raise _ActionError(_msg("unescape: invalid escape {0}", _py_repr(name)), loc)

    return _ESCAPE_RE.sub(one, s)
