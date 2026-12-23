"""Semantic checks of a parsed translation unit: the constraints of the C standard (and GCC's own
rules) that a context-free grammar cannot express.

    diagnostics = semantics.check(unit, polycparser.features("c11"), text=preprocessed_text)

The parser accepts what the grammar allows; this pass reports, as GCC does with errors, what the
grammar lets through: storage classes where they are not allowed (`auto` at file scope, `static`
parameters, `typedef` function definitions, `_Thread_local` at block scope, ...), invalid
combinations of type specifiers (`long short`, `signed float`, `int char`), `break`, `continue`,
`case` and `default` outside the statements they belong to, duplicate `case` values and labels,
`goto` to undefined labels, redeclarations in one scope, and the like. It does not build types:
each check decides from the declarations as written, and leaves alone what depends on a typedef
name's type.

What GCC reports as an error in every mode is reported in every dialect. What GCC reports as a
pedantic warning (an error with `-pedantic-errors`) is reported in the ISO dialects (`c99`, ...,
the parser's model of `-std=cXX -pedantic-errors`) only, not in the GNU dialects (`-std=gnuXX`),
and not in system headers (linemarker flag 3) or after `__extension__`, as GCC does. As
elsewhere in polycparser, GNU extensions spelled with reserved names (`_Bool` and `_Complex` in
C90, `__int128`, `_Float128`, `_Thread_local` before C11, ...) are not diagnosed.

Messages follow GCC's (with ASCII quotes); positions are those of the construct in error.
"""

from __future__ import annotations

import dataclasses
import re
import sys
import typing as t

from . import c
from .c import (
    AlignofExpr, AlignofType, ArrayBound, AsmItem, AsmLabel, AsmOperand, AsmQual, AsmStmt, AssignExpr, AssocType,
    Atomic, AtomicType, Attributed, BDecl, BDirective, BFunc, Binary, BinOp, BitInt, BLabel, BlockItem, Bool,
    BoolConst, Break, BStmt, Call, Cast, Char, CharConst, Comma, Complex, Compound, CompoundLit, Cond, Const,
    Continue, ConvertVector, DAbstract, DArray, Declaration, Declarator, DAttrs, Decl, DFunc, DIndex, DName,
    DOldFunc, DoWhile, Double, DParen, DRange, Elvis, EnumSpec, Expr, ExprStmt, ExtFloat, Field, FieldAssert,
    FieldDecl, Float, FloatConst, For, ForDecl, ForExpr, FuncDef, FuncSpec, FunctionDef, Generic, Goto, GotoPtr,
    If, IExpr, IList, Imaginary, Index, Init, Initializer, Int, Int128, IntConst, Labeled, LabelAddr, LCase,
    LCaseRange, LDefault, LName, LocalLabels, Loc, Long, Member, NoSize, Offsetof, OIndex, Param, Params,
    PostDec, PostInc, PreDec, PreInc, PtrMember, Qual, Restrict, Return, SAlignExpr, SAlignType, SAttr, SFunc,
    Short, Signed, Size, SizeofExpr, SizeofType, Spec, SQual, SStorage, StaticAssert, StaticAssertDecl, Stmt,
    StmtExpr, Storage, StructKind, StructSpec, SType, Switch, TopDecl, TranslationUnit, Typeof, TypeofExpr,
    TypeofType, TypedefName, TypeName, TypesCompatible, TypeSpec, Unary, UnOp, Unsigned, VaArg, Void, Volatile,
    While,
)
from .preprocessor import Diagnostic

__all__ = ["check"]


def check(unit: TranslationUnit, features: c.Features, *, text: str = "", filename: str = "<stdin>",
          origin: t.Callable[[int], tuple[str, int]] | None = None) -> list[Diagnostic]:
    """The errors in unit, a translation unit parsed in dialect features from text.

    text (the parser's input) gives the spelling of some tokens and, through its linemarkers, the
    system headers; origin maps a line of text to its source (file, line), as
    Preprocessed.origin does (by default, from the linemarkers in text, or filename and the line).
    The diagnostics are in the order of the source."""
    ck = _Checker(features, text)
    # The walk recurses as deep as the AST (GCC's limits tests nest declarators by the thousand)
    limit = sys.getrecursionlimit()
    sys.setrecursionlimit(max(limit, 200000))
    try:
        ck.translation_unit(unit)
    finally:
        sys.setrecursionlimit(limit)
    lines = _Lines(text, filename) if origin is None else None
    out: list[Diagnostic] = []
    seen: set[tuple[int, int, str]] = set()
    for line, col, msg in sorted(ck.errors, key=lambda e: (e[0], e[1])):
        if (line, col, msg) in seen:
            continue
        seen.add((line, col, msg))
        if origin is not None:
            file, src_line = origin(line)
        else:
            assert lines is not None
            file, src_line = lines.origin(line)
        out.append(Diagnostic("error", msg, file, src_line, col))
    return out


# ---------------------------------------------------------------- Lines and system headers

_LINEMARKER = re.compile(r'#\s*(?:line\s+)?(\d+)\s+"((?:[^"\\]|\\.)*)"([\s\d]*)$')


class _Lines:
    """The source (file, line) of each line of a text with linemarkers, and whether it comes from
    a system header."""

    def __init__(self, text: str, filename: str) -> None:
        self.origins: list[tuple[str, int]] = []
        self.system: list[bool] = []
        file, line, system = filename, 1, False
        for ln in text.split("\n"):
            self.origins.append((file, line))
            self.system.append(system)
            m = _LINEMARKER.match(ln.lstrip()) if ln.lstrip().startswith("#") else None
            if m:
                line = int(m.group(1))
                file = m.group(2).replace('\\"', '"').replace("\\\\", "\\")
                system = "3" in m.group(3).split()
            else:
                line += 1

    def origin(self, line: int) -> tuple[str, int]:
        if 1 <= line <= len(self.origins):
            return self.origins[line - 1]
        return self.origins[-1] if self.origins else ("<unknown>", line)

    def in_system_header(self, line: int) -> bool:
        return 1 <= line <= len(self.system) and self.system[line - 1]


# ---------------------------------------------------------------- Integer constant expressions

class _FloatType:
    """The value of a constant expression of floating type."""


FLOATING = _FloatType()
_INT_MIN, _INT_MAX = -(1 << 31), (1 << 31) - 1
_INT_SUFFIX = re.compile(r"(?:[uU](?:ll|LL|[lLzZ]|wb|WB)?|(?:ll|LL|[lLzZ]|wb|WB)[uU]?)?$")
_SIMPLE_ESCAPES = {"n": 10, "t": 9, "r": 13, "a": 7, "b": 8, "f": 12, "v": 11, "e": 27, "E": 27,
                   "\\": 92, "'": 39, '"': 34, "?": 63}


def _int_literal(s: str) -> int | None:
    """The value of an integer constant of type int (None for others: unsigned, too large, ...)."""
    s = s.replace("'", "")
    m = _INT_SUFFIX.search(s)
    suffix = m.group(0) if m else ""
    if "u" in suffix.lower():
        return None
    digits = s[:len(s) - len(suffix)]
    try:
        if digits[:2] in ("0x", "0X"):
            v = int(digits[2:], 16)
        elif digits[:2] in ("0b", "0B"):
            v = int(digits[2:], 2)
        elif digits.startswith("0"):
            v = int(digits, 8)
        else:
            v = int(digits, 10)
    except ValueError:
        return None
    return v if v <= _INT_MAX else None


def _char_values(body: str) -> list[int] | None:
    """The values of the characters of a character constant or string literal body (between
    the quotes), as bytes of the execution character set where they are ASCII; None if there is
    anything else."""
    out: list[int] = []
    i = 0
    while i < len(body):
        ch = body[i]
        if ch != "\\":
            if ord(ch) > 127:
                return None
            out.append(ord(ch))
            i += 1
            continue
        i += 1
        if i >= len(body):
            return None
        e = body[i]
        if e in _SIMPLE_ESCAPES:
            out.append(_SIMPLE_ESCAPES[e])
            i += 1
        elif e in "01234567":
            j = i
            while j < len(body) and j < i + 3 and body[j] in "01234567":
                j += 1
            out.append(int(body[i:j], 8))
            i = j
        elif e == "x":
            j = i + 1
            while j < len(body) and body[j] in "0123456789abcdefABCDEF":
                j += 1
            if j == i + 1:
                return None
            out.append(int(body[i + 1:j], 16))
            i = j
        else:
            return None
    return out


def _char_constant(s: str) -> int | None:
    """The value of a character constant whose value does not depend on the target (one ASCII
    character, as int)."""
    m = re.fullmatch(r"(L|u8|u|U)?'(.*)'", s, re.S)
    if not m or m.group(1) == "U":
        return None
    vs = _char_values(m.group(2))
    if vs is None or len(vs) != 1 or vs[0] > 127:
        return None
    return vs[0]


def _fold(e: Expr) -> int | _FloatType | None:
    """The value of an integer constant expression of type int whose value is the same on all
    targets (as GCC folds it), FLOATING for an arithmetic expression of floating type, or None when
    the value is not known: operands other than literals, casts, sizeof, unsigned arithmetic,
    values outside the range of a 32-bit int, ..."""
    if isinstance(e, IntConst):
        return _int_literal(e._0)
    if isinstance(e, CharConst):
        return _char_constant(e._0)
    if isinstance(e, BoolConst):
        return int(e._0)
    if isinstance(e, FloatConst):
        return FLOATING
    if isinstance(e, Unary):
        v = _fold(e._1)
        if v is None:
            return None
        if isinstance(v, _FloatType):
            return v if e._0 in (UnOp.Neg, UnOp.Pos) else None
        if e._0 == UnOp.Neg:
            return _in_range(-v)
        if e._0 == UnOp.Pos:
            return v
        if e._0 == UnOp.BitNot:
            return ~v
        if e._0 == UnOp.LogNot:
            return int(not v)
        return None
    if isinstance(e, Binary):
        return _fold_binary(e)
    if isinstance(e, Cond):
        cond = _fold(e._0)
        if cond is None or isinstance(cond, _FloatType):
            return None
        a, b = _fold(e._1), _fold(e._2)
        if a is None or b is None:
            return None
        if isinstance(a, _FloatType) or isinstance(b, _FloatType):
            return FLOATING
        return a if cond else b
    return None


def _in_range(v: int) -> int | None:
    return v if _INT_MIN <= v <= _INT_MAX else None


def _fold_binary(e: Binary) -> int | _FloatType | None:
    op = e._0
    a = _fold(e._1)
    if op in (BinOp.LogAnd, BinOp.LogOr) and isinstance(a, int):
        if op == BinOp.LogAnd and not a:
            return 0
        if op == BinOp.LogOr and a:
            return 1
        b = _fold(e._2)
        return int(bool(b)) if isinstance(b, int) else None
    b = _fold(e._2)
    if a is None or b is None:
        return None
    if isinstance(a, _FloatType) or isinstance(b, _FloatType):
        return FLOATING if op in (BinOp.Add, BinOp.Sub, BinOp.Mul, BinOp.Div) else None
    if op == BinOp.Add:
        return _in_range(a + b)
    if op == BinOp.Sub:
        return _in_range(a - b)
    if op == BinOp.Mul:
        return _in_range(a * b)
    if op in (BinOp.Div, BinOp.Mod):
        if b == 0:
            return None
        q = abs(a) // abs(b)
        if (a < 0) != (b < 0):
            q = -q
        return _in_range(q) if op == BinOp.Div else a - b * q
    if op in (BinOp.Shl, BinOp.Shr):
        if a < 0 or not 0 <= b < 31:
            return None
        return _in_range(a << b) if op == BinOp.Shl else a >> b
    if op == BinOp.BitAnd:
        return a & b
    if op == BinOp.BitOr:
        return a | b
    if op == BinOp.BitXor:
        return a ^ b
    if op == BinOp.Lt:
        return int(a < b)
    if op == BinOp.Gt:
        return int(a > b)
    if op == BinOp.Le:
        return int(a <= b)
    if op == BinOp.Ge:
        return int(a >= b)
    if op == BinOp.Eq:
        return int(a == b)
    if op == BinOp.Ne:
        return int(a != b)
    return None


# ---------------------------------------------------------------- Declaration specifiers

_STORAGE_NAMES = {
    Storage.Typedef: "typedef", Storage.Extern: "extern", Storage.Static: "static", Storage.Auto: "auto",
    Storage.Register: "register", Storage.Constexpr: "constexpr", Storage.ThreadLocal: "_Thread_local",
    Storage.GnuThread: "__thread",
}
# Width in bits of the plain integer types, the same on all of GCC's targets (long: at most 64)
_WIDTHS = {"_Bool": 1, "char": 8, "short": 16, "int": 32, "long": 64, "long long": 64, "__int128": 128}


@dataclasses.dataclass
class _Specs:
    """What a list of declaration specifiers says, as far as the checks need it."""

    storage: Storage | None = None           # the storage class (not _Thread_local or constexpr)
    storage_loc: Loc | None = None
    thread: str | None = None                # "_Thread_local" or "__thread" (thread_local: the former)
    constexpr: bool = False
    any_storage: bool = False                # whether any storage class specifier is there
    inline: Loc | None = None
    noreturn: Loc | None = None
    align: Loc | None = None                 # the first alignment specifier
    restrict: Loc | None = None              # `restrict` among the specifiers
    quals: bool = False                      # any type qualifier
    # The type: base is "void", "_Bool", "char", "int", "float", "double", the name of another
    # keyword type, "tag" (struct, union, enum), "other" (typedef name, typeof, _Atomic(...), ...),
    # or None (no type specifier: implicit int, or inferred with C23 auto)
    base: str | None = None
    long: int = 0
    short: bool = False
    signed: bool = False
    unsigned: bool = False
    complex: bool = False
    tags: list[TypeSpec] = dataclasses.field(default_factory=list)  # struct, union and enum specifiers
    any_type: bool = False

    @property
    def is_void(self) -> bool:
        """Exactly `void` (with qualifiers maybe)."""
        return self.base == "void"

    @property
    def known(self) -> bool:
        """Whether the type is known without looking up a typedef name (or typeof)."""
        return self.base != "other"

    def int_width(self) -> int | None:
        """The width of a plain integer type (None for others)."""
        if self.complex:
            return None
        if self.base == "_Bool":
            return 1
        if self.base == "char":
            return 8
        if self.base == "__int128":
            return 128
        if self.base not in (None, "int"):
            return None
        if self.base is None and not (self.long or self.short or self.signed or self.unsigned):
            return None
        if self.short:
            return 16
        if self.long:
            return 64
        return 32


# Contexts of declarations
FILE, BLOCK, FOR, PARAM, KR_PARAM, FIELD, TYPE_NAME = range(7)


@dataclasses.dataclass
class _Declared:
    """What a declarator declares: its name, and the derivations of its type from the name out
    (the first one is the outermost type constructor): "ptr", "array" or "func"."""

    name: str | None
    loc: Loc | None
    chain: list[tuple[str, object]]  # ("ptr", None), ("array", ArrayBound), ("func", Params | DOldFunc)

    @property
    def is_function(self) -> bool:
        return bool(self.chain) and self.chain[0][0] == "func"


def _declared(d: Declarator | None) -> _Declared:
    if d is None:
        return _Declared(None, None, [])
    out = _Declared(None, None, [])
    _derive(d, out)
    return out


def _derive(d: Declarator, out: _Declared) -> None:
    _derive_direct(d.direct, out)
    out.chain.extend(("ptr", None) for _ in d.pointers)


def _derive_direct(d: c.Direct, out: _Declared) -> None:
    if isinstance(d, DName):
        out.name, out.loc = d._0, d.loc
    elif isinstance(d, DParen):
        _derive(d._0, out)
    elif isinstance(d, DArray):
        _derive_direct(d._0, out)
        out.chain.append(("array", d._1))
    elif isinstance(d, DFunc):
        _derive_direct(d._0, out)
        out.chain.append(("func", d._1))
    elif isinstance(d, DOldFunc):
        _derive_direct(d._0, out)
        out.chain.append(("func", d))
    elif isinstance(d, DAttrs):
        _derive_direct(d._0, out)


def _function_params(d: c.Direct) -> Params | DOldFunc | None:
    """The parameter list applied directly to the name a declarator declares."""
    while True:
        if isinstance(d, (DFunc, DOldFunc)) and _names_directly(d._0):
            return d._1 if isinstance(d, DFunc) else d
        if isinstance(d, DParen):
            d = d._0.direct
        elif isinstance(d, (DArray, DFunc, DOldFunc, DAttrs)):
            d = d._0
        else:
            return None


def _names_directly(d: c.Direct) -> bool:
    while isinstance(d, DAttrs):
        d = d._0
    if isinstance(d, DParen) and not d._0.pointers:
        return _names_directly(d._0.direct)
    return isinstance(d, DName)


def _q(name: str | None) -> str:
    return f"'{name}'"


# ---------------------------------------------------------------- Scopes

@dataclasses.dataclass
class _Entry:
    kind: str                 # "object", "function", "typedef", "enumerator", "param", "unknown"
    linkage: str | None       # "none", "internal", "external" (None: not known)
    defined: bool = False
    inline: bool = False      # an inline function (or gnu_inline): definitions are not compared


@dataclasses.dataclass
class _Tag:
    kind: str                 # "struct", "union", "enum"
    defined: bool


class _Scope:
    def __init__(self, kind: str) -> None:
        self.kind = kind      # "file", "block", "func" (parameters and the outermost block), "proto", "for"
        self.names: dict[str, _Entry] = {}
        self.tags: dict[str, _Tag] = {}
        # Nested functions declared `auto` and not yet defined in this block: name -> location
        self.auto_functions: dict[str, Loc] = {}


# ---------------------------------------------------------------- Statements: labels and switches

class _LabelScope:
    """The labels of a function, or those a block declares with __label__."""

    def __init__(self, parent: _LabelScope | None, declared: t.Iterable[str] | None) -> None:
        self.parent = parent
        self.declared = None if declared is None else set(declared)  # None: a function's labels
        self.defined: dict[str, tuple[int, ...]] = {}  # name -> statement expressions it is in

    def owner(self, name: str) -> _LabelScope:
        """The scope a label name belongs to, seen from this one: the innermost that declares it
        with __label__, else the function's (or an outer function's declared label)."""
        s: _LabelScope | None = self
        function: _LabelScope | None = None
        while s is not None:
            if s.declared is not None and name in s.declared:
                return s
            if s.declared is None:
                if function is None:
                    function = s
                    if name in s.defined:
                        return s
            s = s.parent
        assert function is not None
        return function


@dataclasses.dataclass
class _Switch:
    stmt_exprs: int                                   # statement expressions around the switch
    default: bool = False
    values: list[tuple[int, int]] = dataclasses.field(default_factory=list)


@dataclasses.dataclass
class _Function:
    """The state of the statements of a function body."""

    labels: _LabelScope
    loops: int = 0
    switches: list[_Switch] = dataclasses.field(default_factory=list)
    breakable: list[str] = dataclasses.field(default_factory=list)  # "loop" or "switch", innermost last
    stmt_exprs: list[int] = dataclasses.field(default_factory=list)
    # goto and &&label: (label scope, name, location, statement expressions, is a goto)
    # (shared with the nested functions, and resolved at the end of the outermost function)
    uses: list[tuple[_LabelScope, str, Loc, tuple[int, ...], bool]] = dataclasses.field(default_factory=list)


# ---------------------------------------------------------------- The checker

class _Checker:
    def __init__(self, features: c.Features, text: str) -> None:
        self.std = features.std
        self.gnu = features.gnu
        self.strict = not features.gnu
        self.text = text
        self._data: bytes | None = None
        self._lines: _Lines | None = None
        self.errors: list[tuple[int, int, str]] = []
        self.scopes: list[_Scope] = [_Scope("file")]
        self.fn: _Function | None = None
        self.extension = 0         # depth of __extension__
        self.stmt_expr_ids = 0
        self.tags_seen: set[tuple[str, str]] = set()  # every (kind, tag) mentioned so far

    # -- diagnostics

    def error(self, loc: Loc | None, msg: str) -> None:
        if loc is None or loc.start.line == 0:
            return
        self.errors.append((loc.start.line, loc.start.col, msg))

    def pedantic(self, loc: Loc | None, msg: str, extension: bool = True) -> None:
        """A pedantic warning of GCC: an error in the ISO dialects (-pedantic-errors), except in
        system headers and, if extension, after __extension__."""
        if not self.strict or loc is None or loc.start.line == 0:
            return
        if extension and self.extension:
            return
        if self._lines is None:
            self._lines = _Lines(self.text, "")
        if self._lines.in_system_header(loc.start.line):
            return
        self.error(loc, msg)

    @property
    def data(self) -> bytes:
        if self._data is None:
            self._data = self.text.encode("utf-8", "surrogateescape")
        return self._data

    def spelling(self, loc: Loc) -> str:
        """The identifier or keyword at loc in the text."""
        m = re.match(rb"[A-Za-z_0-9]+", self.data[loc.start.offset:loc.start.offset + 64])
        return m.group(0).decode() if m else ""

    def has_extension(self, start: Loc, end: Loc | None) -> bool:
        """Whether `__extension__` stands between two positions."""
        if end is None or not self.text:
            return False
        return b"__extension__" in self.data[start.start.offset:end.start.offset]

    def position_of(self, after: Loc, ch: bytes) -> Loc | None:
        """The location of the first ch in the text after a construct."""
        if not self.text:
            return None
        i = self.data.find(ch, after.end.offset)
        if i < 0:
            return None
        seg = self.data[after.end.offset:i]
        line, col = after.end.line, after.end.col
        nl = seg.rfind(b"\n")
        if nl >= 0:
            line += seg.count(b"\n")
            col = len(seg[nl + 1:].decode("utf-8", "surrogateescape")) + 1
        else:
            col += len(seg.decode("utf-8", "surrogateescape"))
        p = c.Pos(i, line, col)
        return c.Loc(p, p)

    # -- scopes

    @property
    def scope(self) -> _Scope:
        return self.scopes[-1]

    def push(self, kind: str) -> _Scope:
        s = _Scope(kind)
        self.scopes.append(s)
        return s

    def pop(self) -> None:
        s = self.scopes.pop()
        for name, loc in s.auto_functions.items():
            self.error(loc, f"nested function {_q(name)} declared but never defined")

    @property
    def at_file_scope(self) -> bool:
        return self.scope.kind == "file"

    def declare(self, name: str, loc: Loc | None, entry: _Entry) -> None:
        """Enter a name in the current scope, with GCC's errors for redeclarations."""
        scope = self.scope
        prev = scope.names.get(name)
        if prev is None:
            scope.names[name] = entry
            return
        q = _q(name)
        kinds = {prev.kind, entry.kind}
        if prev.kind == "param":
            self.error(loc, f"{q} redeclared as different kind of symbol")
            return
        if "enumerator" in kinds:
            if kinds == {"enumerator"}:
                self.error(loc, f"redeclaration of enumerator {q}")
            else:
                self.error(loc, f"{q} redeclared as different kind of symbol")
            return
        if (prev.kind == "typedef") != (entry.kind == "typedef"):
            self.error(loc, f"{q} redeclared as different kind of symbol")
            return
        if prev.kind == "typedef":
            if self.std <= c.Std.C99:
                self.pedantic(loc, f"redefinition of typedef {q}")
            return
        if {prev.kind, entry.kind} == {"object", "function"}:
            self.error(loc, f"{q} redeclared as different kind of symbol")
            return
        if scope.kind == "file":
            self.redeclare_file_scope(name, loc, prev, entry)
        else:
            self.redeclare_block_scope(name, loc, prev, entry)

    def redeclare_file_scope(self, name: str, loc: Loc | None, prev: _Entry, entry: _Entry) -> None:
        q = _q(name)
        if entry.linkage == "internal" and prev.linkage == "external" and not (prev.inline or entry.inline):
            self.error(loc, f"static declaration of {q} follows non-static declaration")
        elif entry.linkage == "external" and entry.kind == "object" and prev.linkage == "internal":
            self.error(loc, f"non-static declaration of {q} follows static declaration")
        elif prev.defined and entry.defined and not (prev.inline or entry.inline):
            self.error(loc, f"redefinition of {q}")
        if entry.linkage is None or entry.linkage == "inherit":
            entry.linkage = prev.linkage
        entry.defined = entry.defined or prev.defined
        entry.inline = entry.inline or prev.inline
        if entry.kind == "unknown":
            entry.kind = prev.kind
        self.scope.names[name] = entry

    def redeclare_block_scope(self, name: str, loc: Loc | None, prev: _Entry, entry: _Entry) -> None:
        q = _q(name)
        if prev.kind == "function" or entry.kind == "function" or None in (prev.linkage, entry.linkage):
            pass
        elif prev.linkage == "none" and entry.linkage == "none":
            self.error(loc, f"redeclaration of {q} with no linkage")
        elif prev.linkage == "none":
            self.error(loc, f"extern declaration of {q} follows declaration with no linkage")
        elif entry.linkage == "none":
            self.error(loc, f"declaration of {q} with no linkage follows extern declaration")
        self.scope.names[name] = entry

    def lookup_tag(self, name: str) -> _Tag | None:
        for s in reversed(self.scopes):
            tag = s.tags.get(name)
            if tag is not None:
                return tag
        return None

    # -- translation unit

    def translation_unit(self, unit: TranslationUnit) -> None:
        for ext in unit.decls:
            if isinstance(ext, FuncDef):
                self.function_definition(ext._0)
            elif isinstance(ext, TopDecl):
                self.decl(ext._0, FILE)

    # -- declaration specifiers

    def specs(self, specs: t.Sequence[Spec], ctx: int, *, bare: bool = False) -> _Specs:
        """Check a list of declaration specifiers, and what it says. bare: a declaration without
        declarators."""
        info = _Specs()
        c23_auto: Loc | None = None
        quals: dict[str, Loc] = {}
        for s in specs:
            if isinstance(s, SStorage):
                info.any_storage = True
                c23_auto = self.storage_class(info, s._0, s.loc, c23_auto)
            elif isinstance(s, SFunc):
                if s._0 == FuncSpec.Inline:
                    info.inline = info.inline or s.loc
                else:
                    info.noreturn = info.noreturn or s.loc
            elif isinstance(s, SQual):
                info.quals = True
                q = s._0
                name = {Const: "const", Volatile: "volatile", Restrict: "restrict", Atomic: "_Atomic"}.get(type(q))
                if name is None:
                    continue
                if isinstance(q, Restrict):
                    info.restrict = info.restrict or q.loc
                if name in quals and self.std == c.Std.C89:
                    self.pedantic(q.loc, f"duplicate {_q(name)} declaration specifier")
                quals[name] = q.loc
            elif isinstance(s, (SAlignExpr, SAlignType)):
                info.align = info.align or s.loc
                if isinstance(s, SAlignExpr):
                    self.expr(s._0)
                    v = _fold(s._0)
                    if isinstance(v, int) and v != 0 and (v < 0 or v & (v - 1)):
                        self.error(s.loc, f"requested alignment '{v}' is not a positive power of 2")
                else:
                    self.type_name(s._0)
            elif isinstance(s, SType):
                self.type_specifier(info, s._0, s.loc, ctx)
        info.any_type = (info.base is not None or info.long > 0 or info.short or info.signed or info.unsigned
                         or info.complex)
        if c23_auto is not None:
            if not info.any_type:
                pass  # the type is inferred
            elif info.storage is not None:
                self.error(c23_auto, "multiple storage classes in declaration specifiers")
            elif info.constexpr:
                self.error(c23_auto, "'auto' used with 'constexpr'")
            else:
                info.storage, info.storage_loc = Storage.Auto, c23_auto
        self.finish_type(info, specs, ctx)
        for tag in info.tags:
            self.tag(tag, bare)
        return info

    def storage_class(self, info: _Specs, sc: Storage, loc: Loc, c23_auto: Loc | None) -> Loc | None:
        """One storage class specifier, as GCC's declspecs_add_scspec."""
        if sc in (Storage.ThreadLocal, Storage.GnuThread):
            spelling = self.spelling(loc) or "_Thread_local"
            if info.thread is not None:
                self.error(loc, "duplicate '_Thread_local' or '__thread'")
            elif info.storage in (Storage.Auto, Storage.Register, Storage.Typedef):
                self.error(loc, f"{_q(spelling)} used with {_q(_STORAGE_NAMES[info.storage])}")
            elif info.constexpr:
                self.error(loc, f"{_q(spelling)} used with 'constexpr'")
            else:
                info.thread = "__thread" if spelling == "__thread" else "_Thread_local"
            return c23_auto
        if sc == Storage.Constexpr:
            if info.constexpr:
                self.error(loc, "duplicate 'constexpr'")
            elif info.storage in (Storage.Extern, Storage.Typedef):
                self.error(loc, f"'constexpr' used with {_q(_STORAGE_NAMES[info.storage])}")
            elif info.thread is not None:
                self.error(loc, f"'constexpr' used with {_q(info.thread)}")
            else:
                info.constexpr = True
            return c23_auto
        if (sc == Storage.Auto and self.std >= c.Std.C23 and info.base is None
                and not info.long and not info.short and not info.signed and not info.unsigned
                and not info.complex and info.storage != Storage.Typedef):
            # C23: `auto` before any type specifier may mean an inferred type
            if c23_auto is not None:
                self.error(loc, "duplicate 'auto'")
            return loc
        if sc in (Storage.Extern, Storage.Static) and info.thread == "__thread":
            self.error(loc, f"'__thread' before {_q(_STORAGE_NAMES[sc])}")
        if sc == info.storage:
            self.error(loc, f"duplicate {_q(self.spelling(loc) or _STORAGE_NAMES[sc])}")
        elif info.storage is not None:
            self.error(loc, "multiple storage classes in declaration specifiers")
        else:
            info.storage, info.storage_loc = sc, loc
            if sc not in (Storage.Extern, Storage.Static) and info.thread is not None:
                self.error(loc, f"{_q(info.thread)} used with {_q(_STORAGE_NAMES[sc])}")
                info.thread = None
            if sc not in (Storage.Auto, Storage.Register, Storage.Static) and info.constexpr:
                self.error(loc, f"'constexpr' used with {_q(_STORAGE_NAMES[sc])}")
                info.constexpr = False
        return c23_auto

    def type_specifier(self, info: _Specs, ts: TypeSpec, loc: Loc, ctx: int) -> None:
        """One type specifier, as GCC's declspecs_add_type."""
        if isinstance(ts, (StructSpec, EnumSpec)):
            info.tags.append(ts)
        if info.base in ("tag", "other"):
            self.error(loc, "two or more data types in declaration specifiers")
            return
        modifiers = [m for m, on in (("long", info.long > 0), ("short", info.short), ("signed", info.signed),
                                     ("unsigned", info.unsigned), ("complex", info.complex)) if on]
        word = info.base

        def both(a: str, b: str) -> None:
            self.error(loc, f"both {_q(a)} and {_q(b)} in declaration specifiers")

        if isinstance(ts, Long):
            if info.long == 2:
                self.error(loc, "'long long long' is too long for GCC")
            elif info.long == 1:
                if word == "double":
                    both("long long", "double")
                else:
                    info.long = 2
                    if self.std == c.Std.C89 and ctx != TYPE_NAME:
                        self.pedantic(loc, "ISO C90 does not support 'long long'")
            elif info.short:
                both("long", "short")
            elif word in ("__auto_type", "void", "__int128", "_Bool", "char", "float", "_BitInt") or (
                    word is not None and word.startswith(("_Float", "_Decimal"))):
                both("long", word)
            else:
                info.long = 1
            return
        if isinstance(ts, Short):
            dupe = info.short
            if info.long:
                both("long", "short")
            elif word in ("__auto_type", "void", "__int128", "_Bool", "char", "float", "double", "_BitInt") or (
                    word is not None and word.startswith(("_Float", "_Decimal"))):
                both("short", word)
            else:
                info.short = True
            if dupe:
                self.error(loc, f"duplicate {_q(self.spelling(loc) or 'short')}")
            return
        if isinstance(ts, (Signed, Unsigned)):
            sname = "signed" if isinstance(ts, Signed) else "unsigned"
            dupe = info.signed if isinstance(ts, Signed) else info.unsigned
            if info.unsigned if isinstance(ts, Signed) else info.signed:
                both("signed", "unsigned")
            elif word in ("__auto_type", "void", "_Bool", "float", "double") or (
                    word is not None and word.startswith(("_Float", "_Decimal"))):
                both(sname, word)
            elif isinstance(ts, Signed):
                info.signed = True
            else:
                info.unsigned = True
            if dupe:
                self.error(loc, f"duplicate {_q(self.spelling(loc) or sname)}")
            return
        if isinstance(ts, Complex):
            dupe = info.complex
            if word in ("__auto_type", "void", "_Bool", "_BitInt") or (word is not None and word.startswith("_Decimal")):
                both("complex", word)
            else:
                info.complex = True
            if dupe:
                self.error(loc, f"duplicate {_q(self.spelling(loc) or '_Complex')}")
            return
        if isinstance(ts, Imaginary):
            self.error(loc, "imaginary types are not supported")
            info.base = "other"
            return
        # The type itself: one at most
        name: str
        if isinstance(ts, (StructSpec, EnumSpec, Typeof, TypedefName, AtomicType)) or (
                isinstance(ts, ExtFloat) and ts._0.startswith("__")):
            # Not keywords in GCC (or not modified by others)
            if word is not None or modifiers:
                self.error(loc, "two or more data types in declaration specifiers")
            info.base = "tag" if isinstance(ts, (StructSpec, EnumSpec)) else "other"
            if isinstance(ts, Typeof):
                if isinstance(ts.arg, TypeofExpr):
                    self.expr(ts.arg._0)
                else:
                    self.type_name(t.cast(TypeofType, ts.arg)._0)
            elif isinstance(ts, AtomicType):
                self.type_name(ts._0)
            return
        if word is not None:
            self.error(loc, "two or more data types in declaration specifiers")
            return
        if isinstance(ts, Void):
            name, bad = "void", modifiers
        elif isinstance(ts, Bool):
            name, bad = "_Bool", modifiers
        elif isinstance(ts, Char):
            name, bad = "char", [m for m in modifiers if m in ("long", "short")]
        elif isinstance(ts, Int):
            name, bad = "int", []
        elif isinstance(ts, Float):
            name, bad = "float", [m for m in modifiers if m != "complex"]
        elif isinstance(ts, Double):
            name, bad = "double", [m for m in modifiers if m not in ("complex", "long")]
            if info.long == 2:
                bad = ["long long"]
        elif isinstance(ts, Int128):
            name, bad = "__int128", [m for m in modifiers if m in ("long", "short")]
            if bad:
                both("__int128", bad[0])
                return
        elif isinstance(ts, ExtFloat):
            name = ts._0
            allowed = ("complex",) if name.startswith("_Float") else ()
            bad = [m for m in modifiers if m not in allowed]
        elif isinstance(ts, BitInt):
            self.expr(ts._0)
            name, bad = "_BitInt", [m for m in modifiers if m in ("long", "short", "complex")]
        elif isinstance(ts, c.AutoType):
            name, bad = "__auto_type", modifiers
        else:
            name, bad = "other", []
        if bad:
            both(bad[0], name)
            return
        info.base = name

    def finish_type(self, info: _Specs, specs: t.Sequence[Spec], ctx: int) -> None:
        """The checks of GCC's finish_declspecs."""
        if not info.complex:
            return
        loc = next((s.loc for s in specs if isinstance(s, SType) and isinstance(s._0, Complex)), None)
        if info.base is None and not (info.long or info.short or info.signed or info.unsigned):
            self.pedantic(loc, "ISO C does not support plain 'complex' meaning 'double complex'")
        elif info.base in (None, "int", "char", "__int128"):
            self.pedantic(loc, "ISO C does not support complex integer types")

    def tag(self, ts: TypeSpec, bare: bool) -> None:
        """A struct, union or enum specifier: its tag in the scopes, and its members."""
        if isinstance(ts, StructSpec):
            kind = "struct" if ts.kind == StructKind.Struct else "union"
            defines = ts.fields is not None
            name = ts.tag
        else:
            assert isinstance(ts, EnumSpec)
            kind, defines, name = "enum", ts.items is not None, ts.tag
        if name is not None:
            self.tags_seen.add((kind, name))
            here = self.scope.tags.get(name)
            visible = here if defines or bare else self.lookup_tag(name)
            if visible is not None and visible.kind != kind:
                self.error(ts.loc, f"{_q(name)} defined as wrong kind of tag")
            elif visible is not None and defines and here is not None and here.defined:
                if kind == "enum":
                    self.error(ts.loc, f"redeclaration of 'enum {name}'")
                else:
                    self.error(ts.loc, f"redefinition of '{kind} {name}'")
            elif visible is None or (defines and here is None):
                self.scope.tags[name] = _Tag(kind, False)
            if defines and self.scope.tags.get(name) is not None and self.scope.tags[name].kind == kind:
                self.scope.tags[name].defined = True
        if isinstance(ts, StructSpec) and ts.fields is not None:
            self.fields(ts)
        elif isinstance(ts, EnumSpec) and ts.items is not None:
            if ts.underlying is not None:
                self.specs(ts.underlying, TYPE_NAME)
            for e in ts.items:
                if e.value is not None:
                    self.expr(e.value)
                    if _fold(e.value) is FLOATING:
                        self.error(e.value.loc, f"enumerator value for {_q(e.name)} is not an integer constant")
                self.declare(e.name, e.value.loc if e.value is not None else ts.loc, _Entry("enumerator", "none"))

    # -- struct members

    def fields(self, ts: StructSpec) -> None:
        assert ts.fields is not None
        union = ts.kind == StructKind.Union
        members: dict[str, Loc | None] = {}
        items = [f for f in ts.fields if isinstance(f, Field)]
        named = 0
        flexible: list[tuple[Loc | None, bool]] = []  # (location, whether it is the last member)
        for i, f in enumerate(items):
            ext = self.has_extension(f.loc, f.specs[0].loc if f.specs else None)
            self.extension += ext
            try:
                info = self.specs(f.specs, FIELD)
                if not f.declarators:
                    self.anonymous_member(f, info, members)
                    named += 1
                for j, fd in enumerate(f.declarators):
                    d = _declared(fd.decl)
                    if d.name is not None:
                        named += 1
                        if d.name in members:
                            self.error(d.loc, f"duplicate member {_q(d.name)}")
                        members[d.name] = d.loc
                    self.declarator(d, info, FIELD)
                    self.nested_params(fd.decl)
                    loc = d.loc or f.loc
                    if fd.width is not None:
                        self.bit_field(fd.width, d, info, loc)
                    elif d.chain and d.chain[0][0] == "array" and isinstance(t.cast(ArrayBound, d.chain[0][1]).size, NoSize):
                        flexible.append((loc, i == len(items) - 1 and j == len(f.declarators) - 1))
            finally:
                self.extension -= ext
        for fa in ts.fields:
            if isinstance(fa, FieldAssert):
                self.static_assert(fa._0, fa.loc)
        for where, last in flexible:
            if union:
                self.error(where, "flexible array member in union")
            elif not last:
                self.error(where, "flexible array member not at end of struct")
            elif named <= 1:
                self.error(where, "flexible array member in a struct with no named members")
            elif self.std == c.Std.C89:
                self.pedantic(where, "ISO C90 does not support flexible array members")

    def anonymous_member(self, f: Field, info: _Specs, members: dict[str, Loc | None]) -> None:
        tags = [s._0 for s in f.specs if isinstance(s, SType) and isinstance(s._0, StructSpec)]
        if len(tags) != 1 or tags[0].tag is not None or tags[0].fields is None:
            return
        if self.std <= c.Std.C99:
            edition = "C90" if self.std == c.Std.C89 else "C99"
            self.pedantic(tags[0].loc, f"ISO {edition} doesn't support unnamed structs/unions")
        for name in self.member_names(tags[0]):
            if name in members:
                self.error(f.loc, f"duplicate member {_q(name)}")
            members[name] = f.loc

    def member_names(self, ts: StructSpec) -> list[str]:
        out: list[str] = []
        for f in ts.fields or ():
            if not isinstance(f, Field):
                continue
            if not f.declarators:
                tags = [s._0 for s in f.specs if isinstance(s, SType) and isinstance(s._0, StructSpec)]
                if len(tags) == 1 and tags[0].tag is None:
                    out += self.member_names(tags[0])
            for fd in f.declarators:
                n = _declared(fd.decl).name
                if n is not None:
                    out.append(n)
        return out

    def bit_field(self, width: Expr, d: _Declared, info: _Specs, loc: Loc) -> None:
        self.expr(width)
        name = _q(d.name) if d.name is not None else "'<anonymous>'"
        if info.align is not None and d.name is not None:
            self.error(loc, f"alignment specified for bit-field {name}")
        v = _fold(width)
        if v is FLOATING:
            self.error(loc, f"bit-field {name} width not an integer constant")
        elif isinstance(v, int):
            if v < 0:
                self.error(loc, f"negative width in bit-field {name}")
            elif v == 0 and d.name is not None:
                self.error(loc, f"zero width for bit-field {name}")
            elif not d.chain:
                w = info.int_width()
                if w is not None and v > w:
                    self.error(loc, f"width of {name} exceeds its type")

    # -- declarations

    def decl(self, d: Decl, ctx: int, for_loc: Loc | None = None) -> None:
        if isinstance(d, StaticAssertDecl):
            self.static_assert(d._0, d.loc)
            return
        if not isinstance(d, Declaration):
            return
        ext = bool(d.specs) and self.has_extension(d.loc, d.specs[0].loc)
        self.extension += ext
        try:
            self.declaration(d, ctx, for_loc)
        finally:
            self.extension -= ext

    def declaration(self, d: Declaration, ctx: int, for_loc: Loc | None) -> None:
        info = self.specs(d.specs, ctx, bare=not d.inits)
        if ctx == FOR:
            for ts in info.tags:
                name = getattr(ts, "tag", None)
                kind = "enum" if isinstance(ts, EnumSpec) else ("struct" if t.cast(StructSpec, ts).kind == StructKind.Struct else "union")
                defines = (ts.fields if isinstance(ts, StructSpec) else t.cast(EnumSpec, ts).items) is not None
                if name is not None and (defines or (kind, name) not in self.tags_before_for):
                    self.error(for_loc, f"'{kind} {name}' declared in 'for' loop initial declaration")
                if isinstance(ts, EnumSpec) and ts.items is not None:
                    for e in ts.items:
                        self.error(for_loc, f"declaration of non-variable {_q(e.name)} in 'for' loop initial declaration")
        if not d.inits:
            self.empty_declaration(d, info, ctx)
            return
        for init in d.inits:
            decl = _declared(init.decl)
            self.declarator(decl, info, ctx, init.decl, has_init=init.init is not None,
                            asm_name=init.asm_name is not None, for_loc=for_loc, attrs=init.attrs)
            self.nested_params(init.decl)
            if init.init is not None:
                self.initializer(init.init)
            if decl.name is not None:
                self.enter(decl, info, ctx, defined=init.init is not None, attrs=init.attrs)

    def empty_declaration(self, d: Declaration, info: _Specs, ctx: int) -> None:
        """The checks of GCC's shadow_tag_warned."""
        loc = d.specs[0].loc if d.specs else d.loc
        warned = False
        if info.base == "tag":
            for ts in info.tags:
                if isinstance(ts, StructSpec) and ts.tag is None and ctx in (FILE, BLOCK):
                    self.pedantic(ts.loc, "unnamed struct/union that defines no instances", extension=False)
                    warned = True
        elif info.base is not None or info.any_type:
            self.pedantic(loc, "useless type name in empty declaration", extension=False)
            warned = True
        if info.inline is not None:
            self.error(info.inline, "'inline' in empty declaration")
            warned = True
        if info.noreturn is not None:
            self.error(info.noreturn, "'_Noreturn' in empty declaration")
            warned = True
        if info.constexpr:
            self.error(loc, "'constexpr' in empty declaration")
            warned = True
        if ctx == FILE and info.storage == Storage.Auto:
            self.error(info.storage_loc, "'auto' in file-scope empty declaration")
            warned = True
        if ctx == FILE and info.storage == Storage.Register:
            self.error(info.storage_loc, "'register' in file-scope empty declaration")
            warned = True
        if not warned and not info.tags and ctx in (FILE, BLOCK):
            self.pedantic(loc, "empty declaration", extension=False)

    def declarator(self, d: _Declared, info: _Specs, ctx: int, decl: Declarator | None = None, *,
                   has_init: bool = False, asm_name: bool = False, for_loc: Loc | None = None,
                   attrs: t.Sequence[c.Attribute] = (), definition: bool = False) -> None:
        """The checks of one declarator (grokdeclarator): storage classes, function specifiers and
        alignment for what it declares, and its derivations."""
        name = d.name
        q = _q(name)
        loc = d.loc
        sc = info.storage
        function = d.is_function
        typedef = sc == Storage.Typedef
        # What it declares, when known: a function, or an object
        obj = not typedef and not function and (bool(d.chain) or info.known)
        self.derivations(d, info, ctx)
        if ctx in (PARAM, KR_PARAM):
            if info.any_storage and sc != Storage.Register:
                self.error(loc or info.storage_loc,
                           f"storage class specified for parameter {q}" if name else "storage class specified for unnamed parameter")
            if info.inline is not None:
                self.pedantic(loc or info.inline, f"parameter {q} declared 'inline'", extension=False)
            if info.noreturn is not None:
                self.pedantic(loc or info.noreturn, f"parameter {q} declared '_Noreturn'", extension=False)
            if info.align is not None:
                self.error(loc or info.align,
                           f"alignment specified for parameter {q}" if name else "alignment specified for unnamed parameter")
            return
        if ctx == FIELD:
            if function:
                self.error(loc, f"field {q} declared as a function")
            elif not d.chain and info.is_void:
                self.error(loc, f"variable or field {q} declared void")
            return
        if ctx == TYPE_NAME or name is None:
            return
        # Ordinary declarations
        if typedef:
            if has_init:
                self.error(loc, f"typedef {q} is initialized (use '__typeof__' instead)")
            if info.inline is not None:
                self.pedantic(loc, f"typedef {q} declared 'inline'", extension=False)
            if info.noreturn is not None:
                self.pedantic(loc, f"typedef {q} declared '_Noreturn'", extension=False)
            if info.align is not None:
                self.error(loc, f"alignment specified for typedef {q}")
        elif obj:
            if info.inline is not None:
                self.pedantic(loc, f"variable {q} declared 'inline'", extension=False)
            if info.noreturn is not None:
                self.pedantic(loc, f"variable {q} declared '_Noreturn'", extension=False)
        if function:
            if has_init:
                self.error(loc, f"function {q} is initialized like a variable")
            if info.align is not None:
                self.error(loc, f"alignment specified for function {q}")
            if name == "main" and ctx == FILE:
                self.main(info, loc)
        elif info.constexpr and not has_init and not typedef:
            self.error(loc, "'constexpr' requires an initialized data declaration")
        if info.constexpr and function:
            self.error(loc, "'constexpr' requires an initialized data declaration")
        if ctx == FILE:
            if sc == Storage.Auto:
                self.error(loc, f"file-scope declaration of {q} specifies 'auto'")
            elif sc == Storage.Register:
                self.pedantic(loc, f"file-scope declaration of {q} specifies 'register'")
                if function:
                    self.error(loc, f"invalid storage class for function {q}")
                elif not asm_name and not definition:
                    self.error(loc, f"register name not specified for {q}")
            if function and info.thread is not None:
                self.error(loc, f"invalid storage class for function {q}")
            if name == "main" and obj and not d.chain:
                self.pedantic(loc, "'main' is usually a function", extension=False)
        else:
            if function:
                if sc in (Storage.Static, Storage.Register) or info.thread is not None:
                    self.error(loc, f"invalid storage class for function {q}")
                elif sc == Storage.Auto:
                    self.pedantic(loc, f"invalid storage class for function {q}")
                    if ctx == BLOCK and not definition:
                        self.scope.auto_functions.setdefault(name, loc or c.NO_LOC)
            else:
                if info.thread is not None and sc not in (Storage.Static, Storage.Extern) and not typedef:
                    self.error(loc, f"function-scope {q} implicitly auto and declared {_q(info.thread)}")
                if sc == Storage.Extern and has_init:
                    self.error(loc, f"{q} has both 'extern' and initializer")
                if obj and sc not in (Storage.Extern, Storage.Typedef):
                    if not d.chain and info.is_void:
                        self.error(loc, f"variable or field {q} declared void")
                    elif (d.chain and d.chain[0][0] == "array" and not has_init
                          and isinstance(t.cast(ArrayBound, d.chain[0][1]).size, NoSize)):
                        if sc == Storage.Static and self.gnu:
                            self.error(loc, f"storage size of {q} isn't known")
                        else:
                            self.error(loc, f"array size missing in {q}")
                if sc == Storage.Register and info.align is not None and obj:
                    self.error(loc, f"alignment specified for 'register' object {q}")
            if ctx == FOR:
                if typedef or function:
                    self.error(for_loc, f"declaration of non-variable {q} in 'for' loop initial declaration")
                elif sc == Storage.Static:
                    self.error(loc, f"declaration of static variable {q} in 'for' loop initial declaration")
                elif sc == Storage.Extern:
                    self.error(loc, f"declaration of 'extern' variable {q} in 'for' loop initial declaration")

    def main(self, info: _Specs, loc: Loc | None) -> None:
        if info.inline is not None:
            self.pedantic(loc, "cannot inline function 'main'", extension=False)
        if info.noreturn is not None:
            self.pedantic(loc, "'main' declared '_Noreturn'", extension=False)

    def derivations(self, d: _Declared, info: _Specs, ctx: int) -> None:
        """Arrays of functions, functions returning functions or arrays, array sizes, and the
        parameter lists in a declarator."""
        name = d.name
        chain = d.chain
        for i, (kind, node) in enumerate(chain):
            nxt = chain[i + 1][0] if i + 1 < len(chain) else None
            if kind == "array":
                if nxt == "func":
                    self.error(d.loc, f"declaration of {_q(name)} as array of functions" if name
                               else "declaration of type name as array of functions")
                elif nxt is None and info.is_void:
                    self.error(d.loc, f"declaration of {_q(name)} as array of voids" if name
                               else "declaration of type name as array of voids")
                self.array_bound(t.cast(ArrayBound, node), name, d.loc)
            elif kind == "func":
                if nxt == "func":
                    self.error(d.loc, f"{_q(name)} declared as function returning a function" if name
                               else "type name declared as function returning a function")
                elif nxt == "array":
                    self.error(d.loc, f"{_q(name)} declared as function returning an array" if name
                               else "type name declared as function returning an array")
        if info.restrict is not None and info.known:
            self.error(info.restrict, "invalid use of 'restrict'")
            info.restrict = None

    def array_bound(self, b: ArrayBound, name: str | None, loc: Loc | None) -> None:
        if not isinstance(b.size, Size):
            return
        self.expr(b.size._0)
        v = _fold(b.size._0)
        where = loc if loc is not None else b.size._0.loc
        if v is FLOATING:
            self.error(where, f"size of array {_q(name)} has non-integer type" if name
                       else "size of unnamed array has non-integer type")
        elif isinstance(v, int) and v < 0:
            self.error(where, f"size of array {_q(name)} is negative" if name else "size of unnamed array is negative")
        elif v == 0:
            self.pedantic(where, f"ISO C forbids zero-size array {_q(name)}" if name else "ISO C forbids zero-size array")

    def params(self, ps: Params | DOldFunc, own: bool = False) -> None:
        """A parameter list; own: the parameters of a function definition (entered in the scope
        of its body, which the caller has opened)."""
        if not own:
            self.push("proto")
        try:
            if isinstance(ps, DOldFunc):
                if ps._1 and not own:
                    self.pedantic(ps.loc, "parameter names (without types) in function declaration", extension=False)
                return
            names: set[str] = set()
            for i, p in enumerate(ps.params):
                self.param(p, i, ps, names)
        finally:
            if not own:
                self.pop()

    def param(self, p: Param, i: int, ps: Params, names: set[str]) -> None:
        info = self.specs(p.specs, PARAM)
        d = _declared(p.decl)
        if info.is_void and d.name is None and not d.chain:
            loc = p.specs[0].loc if p.specs else None
            if len(ps.params) > 1 or ps.variadic:
                self.error(loc, "'void' must be the only parameter")
            elif any(isinstance(s, SQual) and not isinstance(s._0, c.QAttr) for s in p.specs):
                self.error(loc, "'void' as only parameter may not be qualified")
        self.declarator(d, info, PARAM)
        self.nested_params(p.decl)
        if d.name is not None:
            if d.name in names:
                self.error(d.loc, f"redefinition of parameter {_q(d.name)}")
            names.add(d.name)
            self.scope.names[d.name] = _Entry("param", "none")

    def nested_params(self, decl: Declarator | None, skip: object = None) -> None:
        """The parameter lists inside a declarator (each a prototype scope), but skip."""
        if decl is None:
            return
        for kind, node in _declared(decl).chain:
            if kind == "func" and node is not skip:
                self.params(t.cast("Params | DOldFunc", node))

    def enter(self, d: _Declared, info: _Specs, ctx: int, *, defined: bool,
              attrs: t.Sequence[c.Attribute] = (), function_def: bool = False) -> None:
        """Enter a declared name in the current scope."""
        assert d.name is not None
        sc = info.storage
        if sc == Storage.Typedef:
            kind = "typedef"
        elif d.is_function:
            kind = "function"
        elif d.chain or info.known:
            kind = "object"
        else:
            kind = "unknown"
        inline = info.inline is not None or self.gnu_inline(attrs)
        linkage: str | None
        if self.at_file_scope:
            if sc == Storage.Static:
                linkage = "internal"
            elif sc == Storage.Extern or kind != "object":
                linkage = "inherit"
            else:
                linkage = "external"
        elif kind == "function" or sc == Storage.Extern:
            linkage = "external"
        elif kind == "object":
            linkage = "none"
        else:
            linkage = None
        if kind == "function" and not self.at_file_scope:
            defined = function_def
        entry = _Entry(kind, linkage, defined=defined and (kind != "object" or self.at_file_scope), inline=inline)
        if self.at_file_scope and linkage == "inherit" and d.name not in self.scope.names:
            entry.linkage = "external"
        self.declare(d.name, d.loc, entry)

    @staticmethod
    def gnu_inline(attrs: t.Sequence[c.Attribute]) -> bool:
        return any(item.name.strip("_") == "gnu_inline" for a in attrs
                   if isinstance(a, (c.GnuAttribute, c.StdAttribute)) for item in a._0)

    def initializer(self, i: Initializer) -> None:
        if isinstance(i, IExpr):
            self.expr(i._0)
        elif isinstance(i, IList):
            self.inits(i._0)

    def inits(self, inits: t.Sequence[Init]) -> None:
        for x in inits:
            for d in x.designators:
                if isinstance(d, DIndex):
                    self.expr(d._0)
                elif isinstance(d, DRange):
                    self.expr(d._0)
                    self.expr(d._1)
            self.initializer(x.value)

    def static_assert(self, sa: StaticAssert, loc: Loc) -> None:
        self.expr(sa.cond)
        v = _fold(sa.cond)
        if v != 0 or isinstance(v, _FloatType) or v is None:
            return
        if sa.message is None:
            self.error(loc, "static assertion failed")
            return
        text = ""
        for s in sa.message:
            m = re.fullmatch(r'(?:u8|u|U|L)?"(.*)"', s, re.S)
            vals = _char_values(m.group(1)) if m else None
            if vals is None:
                text += m.group(1) if m else s
                continue
            for v in vals:
                ch = chr(v)
                text += ("\\" + ch) if ch in '"\\' else ch if 32 <= v < 127 else f"\\{v:03o}"
        self.error(loc, f'static assertion failed: "{text}"')

    def type_name(self, tn: TypeName) -> None:
        info = self.specs(tn.specs, TYPE_NAME)
        d = _declared(tn.decl)
        self.declarator(d, info, TYPE_NAME)
        self.nested_params(tn.decl)

    # -- function definitions

    def function_definition(self, f: FunctionDef) -> None:
        nested = not self.at_file_scope
        ext = bool(f.specs) and self.has_extension(f.loc, f.specs[0].loc)
        self.extension += ext
        try:
            self.function(f, nested)
        finally:
            self.extension -= ext

    def function(self, f: FunctionDef, nested: bool) -> None:
        info = self.specs(f.specs, BLOCK if nested else FILE)
        d = _declared(f.decl)
        name, loc = d.name, d.loc
        q = _q(name)
        if not d.is_function:
            where = self.position_of(f.decl.direct.loc, b"{") or loc
            self.error(where, "expected '=', ',', ';', 'asm' or '__attribute__' before '{' token")
        sc = info.storage
        if sc == Storage.Typedef:
            self.error(loc, "function definition declared 'typedef'")
        elif sc == Storage.Register:
            self.error(loc, "function definition declared 'register'")
        elif sc == Storage.Auto and not nested:
            self.pedantic(loc, "function definition declared 'auto'", extension=False)
        elif nested and sc == Storage.Static:
            self.error(loc, f"invalid storage class for function {q}")
        elif nested and sc == Storage.Extern:
            self.error(loc, f"nested function {q} declared 'extern'")
        if info.thread is not None:
            self.error(loc, f"function definition declared {_q(info.thread)}")
        if info.constexpr:
            self.error(loc, "'constexpr' requires an initialized data declaration")
        if info.align is not None:
            self.error(loc, f"alignment specified for function {q}")
        if name == "main" and not nested:
            self.main(info, loc)
        self.derivations(d, info, FILE)
        own = _function_params(f.decl.direct)
        if name is not None and sc != Storage.Typedef:
            if nested:
                self.scope.auto_functions.pop(name, None)
            self.enter(d, info, BLOCK if nested else FILE, defined=True, attrs=f.attrs, function_def=True)
        outer_fn = self.fn
        self.fn = _Function(_LabelScope(outer_fn.labels if outer_fn is not None else None, None))
        if outer_fn is not None:
            self.fn.uses = outer_fn.uses
        self.push("func")
        try:
            self.nested_params(f.decl, skip=own)
            if own is not None:
                self.params(own, own=True)
            self.old_params(f, own, loc)
            self.block_items(f.body, new_scope=False)
            if outer_fn is None:
                self.resolve_labels()
        finally:
            self.pop()
            self.fn = outer_fn

    def old_params(self, f: FunctionDef, own: Params | DOldFunc | None, loc: Loc | None) -> None:
        """K&R parameter declarations."""
        idents = list(own._1) if isinstance(own, DOldFunc) else []
        seen: set[str] = set()
        for n in idents:
            if n in seen:
                self.error(loc, f"multiple parameters named {_q(n)}")
            seen.add(n)
        if f.old_params and isinstance(own, Params):
            self.error(loc, "old-style parameter declarations in prototyped function definition")
            return
        declared: set[str] = set()
        for od in f.old_params:
            if not isinstance(od, Declaration):
                continue
            info = self.specs(od.specs, KR_PARAM)
            for init in od.inits:
                d = _declared(init.decl)
                self.declarator(d, info, KR_PARAM)
                self.nested_params(init.decl)
                if d.name is None:
                    continue
                if d.name in declared:
                    self.error(d.loc, f"redefinition of parameter {_q(d.name)}")
                elif d.name not in seen:
                    self.error(d.loc, f"declaration for parameter {_q(d.name)} but no such parameter")
                declared.add(d.name)
        for n in idents:
            if n not in declared and self.std >= c.Std.C99:
                self.pedantic(loc, f"type of {_q(n)} defaults to 'int'")
            self.scope.names[n] = _Entry("param", "none")

    # -- labels

    def resolve_labels(self) -> None:
        fn = self.fn
        assert fn is not None
        for scope, name, loc, stmt_exprs, goto in fn.uses:
            owner = scope.owner(name)
            where = owner.defined.get(name)
            if where is None:
                self.error(loc, f"label {_q(name)} used but not defined")
            elif goto and not set(where) <= set(stmt_exprs):
                self.error(loc, "jump into statement expression")

    def label_use(self, name: str, loc: Loc, goto: bool) -> None:
        fn = self.fn
        if fn is None:
            return
        fn.uses.append((fn.labels, name, loc, tuple(fn.stmt_exprs), goto))

    def label(self, label: c.Label, loc: Loc) -> None:
        fn = self.fn
        if fn is None:
            return
        if isinstance(label, LName):
            owner = fn.labels.owner(label._0)
            if label._0 in owner.defined:
                self.error(label.loc, f"duplicate label {_q(label._0)}")
            else:
                owner.defined[label._0] = tuple(fn.stmt_exprs)
            return
        if not fn.switches:
            if isinstance(label, LDefault):
                self.error(label.loc, "'default' label not within a switch statement")
            else:
                self.error(label.loc, "case label not within a switch statement")
            return
        sw = fn.switches[-1]
        if sw.stmt_exprs < len(fn.stmt_exprs):
            self.error(label.loc, "switch jumps into statement expression")
            return
        if isinstance(label, LDefault):
            if sw.default:
                self.error(label.loc, "multiple default labels in one switch")
            sw.default = True
            return
        if isinstance(label, LCase):
            self.expr(label._0)
            lo = hi = _fold(label._0)
            rng = False
        else:
            assert isinstance(label, LCaseRange)
            self.expr(label._0)
            self.expr(label._1)
            lo, hi = _fold(label._0), _fold(label._1)
            rng = True
        if lo is FLOATING or hi is FLOATING:
            self.error(label.loc, "case label does not reduce to an integer constant")
            return
        if not isinstance(lo, int) or not isinstance(hi, int) or lo > hi:
            return
        if any(a <= hi and lo <= b for a, b in sw.values):
            self.error(label.loc, "duplicate (or overlapping) case value" if rng else "duplicate case value")
            return
        sw.values.append((lo, hi))

    # -- statements

    def block_items(self, items: t.Sequence[BlockItem], new_scope: bool = True) -> None:
        if new_scope:
            self.push("block")
        fn = self.fn
        local = [x for x in items if isinstance(x, BDecl) and isinstance(x._0, LocalLabels)]
        saved = fn.labels if fn is not None else None
        if fn is not None and local:
            fn.labels = _LabelScope(fn.labels, [n for x in local for n in t.cast(LocalLabels, x._0)._0])
        try:
            for x in items:
                if isinstance(x, BDecl):
                    self.decl(x._0, BLOCK)
                elif isinstance(x, BStmt):
                    self.stmt(x._0)
                elif isinstance(x, BLabel):
                    self.label(x.label, x.loc)
                elif isinstance(x, BFunc):
                    self.function_definition(x._0)
        finally:
            if fn is not None and saved is not None:
                fn.labels = saved
            if new_scope:
                self.pop()

    def stmt(self, s: Stmt) -> None:
        fn = self.fn
        assert fn is not None
        if isinstance(s, Labeled):
            self.label(s._0, s.loc)
            self.stmt(s._1)
        elif isinstance(s, Compound):
            self.block_items(s._0)
        elif isinstance(s, ExprStmt):
            if s._0 is not None:
                self.expr(s._0)
        elif isinstance(s, If):
            self.expr(s._0)
            self.stmt(s._1)
            if s._2 is not None:
                self.stmt(s._2)
        elif isinstance(s, Switch):
            self.expr(s._0)
            fn.switches.append(_Switch(len(fn.stmt_exprs)))
            fn.breakable.append("switch")
            try:
                self.stmt(s._1)
            finally:
                fn.switches.pop()
                fn.breakable.pop()
        elif isinstance(s, (While, DoWhile)):
            body, cond = (s._1, s._0) if isinstance(s, While) else (s._0, s._1)
            self.expr(cond)
            self.loop_body(body)
        elif isinstance(s, For):
            self.push("for")
            try:
                if isinstance(s.init, ForDecl):
                    self.tags_before_for = set(self.tags_seen)
                    self.decl(s.init._0, FOR, s.loc)
                elif isinstance(s.init, ForExpr) and s.init._0 is not None:
                    self.expr(s.init._0)
                if s.cond is not None:
                    self.expr(s.cond)
                if s.step is not None:
                    self.expr(s.step)
                self.loop_body(s.body)
            finally:
                self.pop()
        elif isinstance(s, Goto):
            self.label_use(s._0, s.loc, True)
        elif isinstance(s, GotoPtr):
            self.expr(s._0)
        elif isinstance(s, Continue):
            if "loop" not in fn.breakable:
                self.error(s.loc, "continue statement not within a loop")
        elif isinstance(s, Break):
            if not fn.breakable:
                self.error(s.loc, "break statement not within loop or switch")
        elif isinstance(s, Return):
            if s._0 is not None:
                self.expr(s._0)
        elif isinstance(s, AsmStmt):
            self.asm(s)
        elif isinstance(s, Attributed):
            self.stmt(s._1)

    tags_before_for: set[tuple[str, str]] = set()

    def loop_body(self, body: Stmt) -> None:
        fn = self.fn
        assert fn is not None
        fn.breakable.append("loop")
        try:
            self.stmt(body)
        finally:
            fn.breakable.pop()

    def asm(self, s: AsmStmt) -> None:
        goto = AsmQual.AsmGoto in s._0.quals
        for i, section in enumerate(s._0.sections):
            for item in section:
                if isinstance(item, AsmOperand):
                    self.expr(item.value)
                elif isinstance(item, AsmLabel) and goto and i == 3:
                    self.label_use(item._0, s.loc, False)

    # -- expressions

    def expr(self, e: Expr | None) -> None:
        """The statement expressions, type names and label addresses in an expression."""
        while e is not None:
            if isinstance(e, (Binary, AssignExpr)):
                self.expr(e._1)
                e = e._2
            elif isinstance(e, (Comma, Index, Elvis)):
                self.expr(e._0)
                e = e._1
            elif isinstance(e, Cond):
                self.expr(e._0)
                self.expr(e._1)
                e = e._2
            elif isinstance(e, Unary):
                e = e._1
            elif isinstance(e, (PostInc, PostDec, PreInc, PreDec, SizeofExpr, AlignofExpr, Member, PtrMember)):
                e = e._0
            elif isinstance(e, Call):
                for a in e._1:
                    self.expr(a)
                e = e._0
            elif isinstance(e, Cast):
                self.type_name(e._0)
                e = e._1
            elif isinstance(e, (SizeofType, AlignofType)):
                self.type_name(e._0)
                return
            elif isinstance(e, CompoundLit):
                self.type_name(e.ty)
                self.inits(e.inits)
                return
            elif isinstance(e, StmtExpr):
                self.stmt_expr(e)
                return
            elif isinstance(e, LabelAddr):
                self.label_use(e._0, e.loc, False)
                return
            elif isinstance(e, VaArg):
                self.type_name(e._1)
                e = e._0
            elif isinstance(e, ConvertVector):
                self.type_name(e._1)
                e = e._0
            elif isinstance(e, Offsetof):
                self.type_name(e._0)
                for part in e._1:
                    if isinstance(part, OIndex):
                        self.expr(part._0)
                return
            elif isinstance(e, TypesCompatible):
                self.type_name(e._0)
                self.type_name(e._1)
                return
            elif isinstance(e, Generic):
                for assoc in e.assocs:
                    if isinstance(assoc, AssocType):
                        self.type_name(assoc._0)
                        self.expr(assoc._1)
                    elif isinstance(assoc, c.AssocDefault):
                        self.expr(assoc._0)
                e = e.control
            else:
                return

    def stmt_expr(self, e: StmtExpr) -> None:
        fn = self.fn
        if fn is None:  # at file scope: GCC rejects it ("braced-group within expression allowed only inside a function")
            return
        self.stmt_expr_ids += 1
        fn.stmt_exprs.append(self.stmt_expr_ids)
        try:
            self.block_items(e._0)
        finally:
            fn.stmt_exprs.pop()


# Names used only in annotations or kept for the readers of this module
_UNUSED = (AsmItem, Decl, FieldDecl, DAbstract, Qual, SAttr, TypeofType, ForExpr, BDirective)
