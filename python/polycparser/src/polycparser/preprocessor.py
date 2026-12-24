"""A C preprocessor: C89 to C23, with the GNU extensions GCC's preprocessor has.

It does what translation phases 1 to 4 do: trigraphs (in the ISO modes before C23), line
splicing, comments, preprocessing tokens, directives and macro expansion. The output is text
that a C parser can read, with GCC-style linemarkers (`# 12 "file.h"`) where the source moves to
another file or skips lines, and a map from each output line back to its source line.

Macro expansion follows Prosser's algorithm: each token carries the set of macros whose
expansion produced it (its hide set), and a macro is not expanded in a token whose hide set
names it. Function-like macros, `#` and `##`, variadic macros (`...`, GNU named `args...`, the
GNU `, ## __VA_ARGS__` comma elision and C23 `__VA_OPT__`) are all supported.

Directives: #define, #undef, #include, #include_next, #import, #embed (C23), #if, #ifdef,
#ifndef, #elif, #elifdef, #elifndef (C23), #else, #endif, #line and GCC linemarkers, #error,
#warning, #pragma (once, push_macro, pop_macro, GCC system_header, GCC poison, GCC warning, GCC
error; the others pass through to the output), #ident, #sccs, #assert, #unassert and the null
directive. `_Pragma` works like #pragma.

`#if` expressions are parsed with the parser generated from c_pp.polypact (its `if_expression`
start symbol) once macros are expanded, and evaluated in intmax_t / uintmax_t (64 bits), with
`defined`, `__has_include`, `__has_include_next`, `__has_embed`, `__has_c_attribute`,
`__has_attribute`, `__has_cpp_attribute`, `__has_builtin`, `__has_feature`,
`__has_extension` and GNU assertions (`#machine(x86_64)`).

A source that is not trusted is held by limits (Limits) and, with include_roots, reads only the
files of the directories it may read. Text made by expansion is charged before it is built
(_charge, _charge_text, _join).
"""

from __future__ import annotations

import collections.abc as abc
import dataclasses
import functools
import datetime
import os
import re
import bisect
import subprocess
import sys
import typing as t
import unicodedata

from . import c_pp
from ._safety import AST_DEPTH, UNRESTRICTED, IncludeRoots, Limits, Roots, default_roots, read_regular, recursion_limit

# ---------------------------------------------------------------- Dialects

STD_VERSIONS = {"c89": None, "c94": "199409L", "c99": "199901L", "c11": "201112L", "c17": "201710L", "c23": "202311L"}

_STD_ALIASES = {
    "c89": "c89", "c90": "c89", "ansi": "c89", "iso9899:1990": "c89", "iso9899:199409": "c94",
    "c99": "c99", "c9x": "c99", "iso9899:1999": "c99",
    "c11": "c11", "c1x": "c11", "iso9899:2011": "c11",
    "c17": "c17", "c18": "c17", "iso9899:2017": "c17", "iso9899:2018": "c17",
    "c23": "c23", "c2x": "c23", "iso9899:2024": "c23",
}


def parse_std(std: str) -> tuple[str, bool]:
    """A -std= name ("c99", "gnu17", "ansi", ...) as (edition, gnu): ("c99", False), ("c17", True)."""
    s = std.lower()
    gnu = s.startswith("gnu")
    key = "c" + s[3:] if gnu else s
    if key not in _STD_ALIASES:
        raise ValueError(f"unknown C standard {std!r}")
    return _STD_ALIASES[key], gnu


# ---------------------------------------------------------------- Diagnostics


@dataclasses.dataclass(frozen=True)
class Diagnostic:
    """A message about a source. Its strings are raw: file and message can hold any character of the
    source, so pass them through polycparser.printable before writing them to a terminal."""

    severity: str  # "error" or "warning"
    message: str
    file: str
    line: int
    col: int
    code: str | None = None  # of the semantic checks (PC0101, ...: see SEMANTICS.md)

    def __str__(self) -> str:
        where = f"{self.file}:{self.line}:{self.col}" if self.col else f"{self.file}:{self.line}"
        severity = f"{self.severity}[{self.code}]" if self.code else self.severity
        return f"{where}: {severity}: {self.message}"


class PreprocessError(Exception):
    """Errors that stopped preprocessing, or were found during it."""

    def __init__(self, diagnostics: list[Diagnostic]) -> None:
        self.diagnostics = diagnostics
        errors = [d for d in diagnostics if d.severity == "error"] or diagnostics
        super().__init__("\n".join(str(d) for d in errors))


class _Fatal(Exception):
    pass


# ---------------------------------------------------------------- Tokens

IDENT, NUMBER, CHAR, STRING, PUNCT, OTHER, EOF, PLACEMARKER, LINE, BYTES = range(10)


class _File:
    """A source file, lexed once and shared by all its inclusions."""

    __slots__ = ("path", "name", "dir", "text", "tokens", "guard", "system", "line_delta", "cuts", "cxx_comments")

    def __init__(self, path: str, name: str) -> None:
        self.path = path
        self.name = name  # presumed name (__FILE__, linemarkers); #line changes it
        self.dir = os.path.dirname(path)
        self.text = ""  # after phases 1 and 2
        self.tokens: list[Token] = []
        self.guard: str | None = None  # the include guard macro, if the whole file is one
        self.system = False
        self.line_delta = 0  # presumed line - physical line (#line)
        self.cuts: list[int] = []  # offsets in text where a line splice was removed
        # C89/C94: offsets of `//` that GCC takes as a comment (with an error) in text lines
        self.cxx_comments: set[int] = set()


class Token:
    """A preprocessing token."""

    __slots__ = ("kind", "text", "space", "bol", "file", "line", "col", "off", "hideset", "from_macro", "spelling")

    def __init__(self, kind: int, text: str, file: _File, line: int, col: int, off: int = -1,
                 space: bool = False, bol: bool = False, hideset: int = 0,
                 from_macro: bool = False) -> None:
        self.kind = kind
        self.text = text
        self.space = space  # white space before it
        self.bol = bol  # first on its line
        self.file = file
        self.line = line  # physical line
        self.col = col
        self.off = off  # offset in file.text (-1: made by expansion)
        self.hideset = hideset  # a bit for each macro (Preprocessor.hide)
        self.from_macro = from_macro
        self.spelling: str | None = None  # how an identifier with UCNs was written (text decodes them)

    def copy(self) -> Token:
        tk = Token(self.kind, self.text, self.file, self.line, self.col, self.off, self.space,
                   self.bol, self.hideset, self.from_macro)
        tk.spelling = self.spelling
        return tk

    def __repr__(self) -> str:
        return f"Token({self.text!r})"


_PUNCTUATORS = [
    "%:%:", "...", "<<=", ">>=", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||",
    "*=", "/=", "%=", "+=", "-=", "&=", "^=", "|=", "##", "<:", ":>", "<%", "%>", "%:",
]
_UCN = r"\\u[0-9a-fA-F]{4}|\\U[0-9a-fA-F]{8}"
# Delimited and named UCNs (C2Y; GCC takes them in GNU modes and C23)
_UCN_EXT = _UCN + r"|\\u\{[0-9a-fA-F]+\}|\\N\{[A-Z0-9 -]+\}"


# Characters allowed in identifiers by C11 (Annex D.1), and those not allowed first (D.2)
_C11_ID = [
    (0xA8, 0xA8), (0xAA, 0xAA), (0xAD, 0xAD), (0xAF, 0xAF), (0xB2, 0xB5), (0xB7, 0xBA), (0xBC, 0xBE),
    (0xC0, 0xD6), (0xD8, 0xF6), (0xF8, 0xFF), (0x100, 0x167F), (0x1681, 0x180D), (0x180F, 0x1FFF),
    (0x200B, 0x200D), (0x202A, 0x202E), (0x203F, 0x2040), (0x2054, 0x2054), (0x2060, 0x206F),
    (0x2070, 0x218F), (0x2460, 0x24FF), (0x2776, 0x2793), (0x2C00, 0x2DFF), (0x2E80, 0x2FFF),
    (0x3004, 0x3007), (0x3021, 0x302F), (0x3031, 0x303F), (0x3040, 0xD7FF), (0xF900, 0xFD3D),
    (0xFD40, 0xFDCF), (0xFDF0, 0xFE44), (0xFE47, 0xFFFD),
] + [(p << 16, (p << 16) + 0xFFFD) for p in range(1, 15)]
_C11_NOT_START = [(0x300, 0x36F), (0x1DC0, 0x1DFF), (0x20D0, 0x20FF), (0xFE20, 0xFE2F)]


def _cook_raw(text: str) -> str:
    """A raw string literal written as an ordinary one: u8R"x(a\\b)x" -> u8"a\\\\b"."""
    q = text.index('"')
    open_ = text.index("(", q)
    delim = text[q + 1:open_]
    body = text[open_ + 1:len(text) - len(delim) - 2]
    body = body.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")
    return text[:q - 1] + '"' + body + '"'


def _ident_cut(spelling: str) -> int:
    """Where an identifier matched by the token regex ends before a character (written in UTF-8,
    not as a UCN) that may not be in an identifier, or -1."""
    for m in _IDENT_UNIT.finditer(spelling):
        unit = m.group()
        if len(unit) == 1 and ord(unit) >= 0x80 and not _ident_ok(ord(unit), False):
            return m.start()
    return -1


def _in_ranges(c: int, ranges: list[tuple[int, int]]) -> bool:
    return any(lo <= c <= hi for lo, hi in ranges)


def _ident_ok(c: int, first: bool) -> bool:
    """Whether code point c (not ASCII) may be in an identifier (first: at its start). As GCC
    without -pedantic, in every mode from C99: the characters of C11's Annex D or of Unicode's
    XID_Continue, but not first those of C11's D.2."""
    if not (_in_ranges(c, _C11_ID) or ("a" + chr(c)).isidentifier()):
        return False
    return not (first and _in_ranges(c, _C11_NOT_START))


@functools.lru_cache(maxsize=None)
def _not_ident_class() -> str:
    """The characters outside ASCII that _ident_ok rejects, for a regex class (without surrogates)."""
    gaps: list[tuple[int, int]] = []
    start = 0x80
    for lo, hi in sorted(_C11_ID):
        if start < lo:
            gaps.append((start, lo - 1))
        start = hi + 1
    bad = [c for lo, hi in gaps for c in range(lo, min(hi, 0xFFFF) + 1) if not 0xD800 <= c <= 0xDFFF and not _ident_ok(c, False)]
    ranges = [(lo, hi) for lo, hi in gaps if lo > 0xFFFF] + [(start, 0x10FFFF)]
    for c in bad:
        if ranges and ranges[-1][1] == c - 1:
            ranges[-1] = (ranges[-1][0], c)
        else:
            ranges.append((c, c))
    return "".join(f"\\U{lo:08x}-\\U{hi:08x}" for lo, hi in ranges)


@functools.lru_cache(maxsize=None)
def _ident_rest() -> re.Pattern[str]:
    """What may follow the start of an identifier, but \\N{...}."""
    return re.compile(r"(?:[A-Za-z0-9_$]|[^\x00-\x7f\ud800-\udfff" + _not_ident_class() + "]|" + _UCN + r"|\\u\{[0-9a-fA-F]+\})*")


@functools.lru_cache(maxsize=256)
def _token_regex(line_comments: bool, digit_separators: bool, scope: bool, c99: bool = True,
                 digraphs: bool = True, ucn_ext: bool = False, edition: str = "c17",
                 raw: bool = False, strings: bool = True, chars: bool = True,
                 exact: bool = False) -> re.Pattern[str]:
    """c99: pp-numbers with `p+`, extended identifiers; digraphs: `<:` and the like (strict C89
    has neither); ucn_ext: \\u{...} in identifiers (_lex adds \\N{...} to them, and _check_ident
    reports UCNs that may not be there); exact: characters outside ASCII that may not be in an
    identifier end it (else _lex must look for them); strings, chars: whether there are string
    literals and character constants (_lex turns them off after a `"` or `'` without its match)."""
    ucn = _UCN_EXT if ucn_ext else _UCN
    bad = _not_ident_class() if exact else ""
    ident_ucn = _UCN + r"|\\u\{[0-9a-fA-F]+\}" if ucn_ext else _UCN
    if c99:
        ident_start = r"(?:[A-Za-z_$]|[^\x00-\x7f\ud800-\udfff" + bad + "]|" + ident_ucn + ")"
        ident_cont = r"(?:[A-Za-z0-9_$]|[^\x00-\x7f\ud800-\udfff" + bad + "]|" + ident_ucn + ")"
    else:
        ident_start = r"[A-Za-z_$]"  # C89 has no extended identifiers
        ident_cont = r"[A-Za-z0-9_$]"
    num = (r"\.?[0-9](?:[" + ("eEpP" if c99 else "eE") + r"][+-]|[0-9a-zA-Z_.]"
           + (r"|'[0-9a-zA-Z_]" if digit_separators else "") + (r"|[^\x00-\x7f\ud800-\udfff]|" + ucn if c99 else "") + r")*")
    puncts = _PUNCTUATORS + (["::"] if scope else [])
    if not digraphs:
        puncts = [p for p in puncts if p not in ("%:%:", "<:", ":>", "<%", "%>", "%:")]
    punct = "|".join(re.escape(p) for p in sorted(puncts, key=len, reverse=True))
    return re.compile(
        r"(?P<ws>[ \t\f\v]+)"
        r"|(?P<nl>\n)"
        r"|(?P<bc>/\*.*?\*/)"
        r"|(?P<ubc>/\*.*)"
        + (r"|(?P<lc>//[^\n]*)" if line_comments else "")
        + r"|(?P<num>" + num + ")"
        + (r"|(?P<raw>(?:u8|[uUL])?R\"[^ ()\\\t\v\f\n]{0,16}\()|(?P<rawbad>(?:u8|[uUL])?R\")" if raw else "")
        + (r"|(?P<chr>(?:u8|[uUL])?'(?:[^'\\\n]|\\.)+')" if chars else "")
        + (r"|(?P<str>(?:u8|[uUL])?\"(?:[^\"\\\n]|\\.)*\")" if strings else "")
        + r"|(?P<id>" + ident_start + ident_cont + r"*)"
        r"|(?P<punct>" + punct + r"|[\[\](){}.&*+\-~!/%<>^|?:;=,#])"
        r"|(?P<other>.)",
        re.S,
    )


_KIND = {"num": NUMBER, "chr": CHAR, "str": STRING, "id": IDENT, "punct": PUNCT, "other": OTHER}
_TRIGRAPH = re.compile(r"\?\?([=/'()!<>\-])")
_TRIGRAPHS = {"=": "#", "/": "\\", "'": "^", "(": "[", ")": "]", "!": "|", "<": "{", ">": "}", "-": "~"}
_IDENT_UNIT = re.compile(r"\\u\{[0-9a-fA-F]+\}|\\N\{[A-Z0-9 -]+\}|\\u[0-9a-fA-F]{4}|\\U[0-9a-fA-F]{8}|.", re.S)
_NAMED_UCN = re.compile(r"\\N\{([A-Z0-9 -]+)\}")
_SPLICE = re.compile(r"\\[ \t\f\v]*\n")

# ---------------------------------------------------------------- Feature tests

# __has_c_attribute: the standard attributes (C23 values) and GNU ones under gnu::
_C_ATTRIBUTES = {
    "deprecated": 201904, "fallthrough": 201910, "maybe_unused": 201904, "nodiscard": 202003,
    "noreturn": 202202, "_Noreturn": 202202, "unsequenced": 202207, "reproducible": 202207,
}
_GNU_ATTRIBUTES = set("""
    access alias aligned alloc_align alloc_size always_inline artificial assume assume_aligned
    cleanup cold common const constructor copy counted_by deprecated designated_init destructor
    error externally_visible fallthrough flatten format format_arg gnu_inline hot ifunc interrupt
    leaf malloc may_alias mode no_icf no_instrument_function no_profile_instrument_function
    no_reorder no_sanitize no_sanitize_address no_sanitize_undefined no_split_stack
    no_stack_limit noclone nocommon noinit noinline noipa nonnull nonstring noplt noreturn nothrow
    optimize packed patchable_function_entry persistent pure retain returns_nonnull
    returns_twice scalar_storage_order section sentinel simd strict_flex_array symver
    target target_clones tls_model transparent_union unavailable unused used vector_size
    visibility warn_if_not_aligned warn_unused_result warning weak weakref zero_call_used_regs
    fd_arg fd_arg_read fd_arg_write null_terminated_string_arg nonnull_if_nonzero
""".split())
_FEATURES = {"c_alignas", "c_alignof", "c_atomic", "c_generic_selections", "c_static_assert",
             "c_thread_local", "attribute_deprecated_with_message", "attribute_unavailable_with_message",
             "enumerator_attributes", "tls", "address_sanitizer"}
# Library functions GCC has built in (__has_builtin is 1 for them)
_LIBRARY_BUILTINS = set("""
    abort abs acos acosh asin asinh atan atan2 atanh calloc cbrt ceil copysign cos cosh erf erfc exit
    exp exp2 expm1 fabs fdim floor fma fmax fmin fmod fprintf fputc fputs frexp fscanf fwrite hypot
    ilogb imaxabs isalnum isalpha isascii isblank iscntrl isdigit isgraph islower isprint ispunct
    isspace isupper iswalnum iswalpha iswblank iswcntrl iswdigit iswgraph iswlower iswprint iswpunct
    iswspace iswupper iswxdigit isxdigit labs ldexp lgamma llabs llrint llround log log10 log1p log2
    logb lrint lround malloc memchr memcmp memcpy memmove memset modf nan nearbyint nextafter
    nexttoward pow printf putchar puts realloc remainder remquo rint round scalbln scalbn scanf sin
    sinh snprintf sprintf sqrt sscanf stpcpy strcat strchr strcmp strcpy strcspn strdup strlen
    strncat strncmp strncpy strndup strnlen strpbrk strrchr strspn strstr tan tanh tgamma toascii
    tolower toupper towlower towupper trunc _Exit _exit execl execle execlp execv execve execvp fork
    strftime strfmon gettext dgettext dcgettext fputc_unlocked fputs_unlocked putchar_unlocked
    puts_unlocked printf_unlocked fprintf_unlocked vfprintf vfscanf vprintf vscanf vsnprintf vsprintf
    vsscanf alloca bcmp bcopy bzero ffs index rindex signbit isinf isnan isfinite isnormal
    __builtin_offsetof __builtin_va_arg __builtin_types_compatible_p __builtin_choose_expr
    __builtin_tgmath __builtin_complex __builtin_shuffle __builtin_convertvector __builtin_has_attribute
    __builtin_speculation_safe_value __builtin_c23_va_start __builtin_counted_by_ref
""".split())

_GCC_BUILTINS = set("""
    expect expect_with_probability constant_p unreachable trap assume_aligned prefetch clz clzl clzll
    clzg ctz ctzl ctzll ctzg ffs ffsl ffsll ffsg popcount popcountl popcountll popcountg parity
    parityl parityll parityg clrsb clrsbl clrsbll clrsbg bswap16 bswap32 bswap64 bswap128
    object_size dynamic_object_size frame_address return_address extract_return_addr
    frob_return_addr extend_pointer alloca alloca_with_align alloca_with_align_and_max va_start
    va_end va_copy va_arg va_arg_pack va_arg_pack_len next_arg saveregs classify_type
    add_overflow sub_overflow mul_overflow add_overflow_p sub_overflow_p mul_overflow_p
    sadd_overflow saddl_overflow saddll_overflow ssub_overflow ssubl_overflow ssubll_overflow
    smul_overflow smull_overflow smulll_overflow uadd_overflow uaddl_overflow uaddll_overflow
    usub_overflow usubl_overflow usubll_overflow umul_overflow umull_overflow umulll_overflow
    huge_val huge_valf huge_vall inf inff infl infd32 infd64 infd128 nan nanf nanl nans nansf nansl
    isinf isnan isfinite isnormal isgreater isgreaterequal isless islessequal islessgreater
    isunordered signbit fpclassify isinf_sign iseqsig issignaling setjmp longjmp return apply
    apply_args unwind_init eh_return eh_return_data_regno dwarf_cfa dwarf_sp_column init_dwarf_reg_size_table
    LINE FILE FUNCTION assoc_barrier speculation_safe_value clear_padding stdc_bit_ceil
    stdc_bit_floor stdc_bit_width stdc_count_ones stdc_count_zeros stdc_first_leading_one
    stdc_first_leading_zero stdc_first_trailing_one stdc_first_trailing_zero stdc_has_single_bit
    stdc_leading_ones stdc_leading_zeros stdc_trailing_ones stdc_trailing_zeros free aligned_alloc
    cpu_init cpu_is cpu_supports memcpy_chk memmove_chk memset_chk strcpy_chk stpcpy_chk
    strncpy_chk strcat_chk strncat_chk sprintf_chk snprintf_chk vsprintf_chk vsnprintf_chk
    printf_chk fprintf_chk vprintf_chk vfprintf_chk mempcpy mempcpy_chk __clear_cache
    clear_cache prefetch shuffle shufflevector convertvector complex tgmath choose_expr
    types_compatible_p offsetof has_attribute call_with_static_chain counted_by_ref c23_va_start
    goacc_parlevel_id goacc_parlevel_size bit_complement
""".split())
# C++ only
_CXX_BUILTINS = {"__builtin_is_constant_evaluated", "__builtin_launder", "__builtin_addressof",
                 "__builtin_bit_cast", "__builtin_source_location", "__builtin_is_corresponding_member",
                 "__builtin_is_pointer_interconvertible_with_class", "__builtin_operator_new",
                 "__builtin_operator_delete"}


def _is_builtin(name: str) -> bool:
    """Whether GCC (compiling C) has a built-in function of this name (__has_builtin)."""
    if name in _CXX_BUILTINS:
        return False
    if name.startswith(("__sync_", "__atomic_", "__builtin_ia32_")):
        return True
    if name.startswith("__builtin_"):
        rest = name[len("__builtin_"):]
        return rest in _GCC_BUILTINS or rest in _LIBRARY_BUILTINS
    return name in _LIBRARY_BUILTINS


_HAS_OPERATORS = ("__has_include", "__has_include_next", "__has_embed", "__has_c_attribute",
                  "__has_attribute", "__has_cpp_attribute", "__has_builtin", "__has_feature",
                  "__has_extension")
_DIRECTIVES_IF = ("if", "ifdef", "ifndef")
_DIRECTIVES_ELSE = ("elif", "elifdef", "elifndef", "else")
_MONTHS = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split()
_DAYS = "Mon Tue Wed Thu Fri Sat Sun".split()

_Builtin = abc.Callable[[Token, "_Reader"], "list[Token] | None"]


class Macro:
    __slots__ = ("name", "params", "variadic", "body", "builtin", "file", "line", "index", "_slots")

    def __init__(self, name: str, params: list[str] | None, variadic: bool, body: list[Token],
                 file: str = "<built-in>", line: int = 0, builtin: _Builtin | None = None) -> None:
        self.name = name
        self.params = params  # None: object-like
        self.index = {p: i for i, p in enumerate(params)} if params else {}
        self.variadic = variadic  # the last parameter takes the variable arguments
        self.body = body
        self.builtin = builtin
        self.file = file
        self.line = line
        self._slots: list[int] | None | bool = False  # see slots()

    def slots(self) -> list[int] | None:
        """For a body without `#`, `##` or `__VA_OPT__` operators, the index of the parameter each
        body token names (-1 for none), so that substitution is a plain copy; else None."""
        if self._slots is False:
            ops = ("##", "%:%:") if self.params is None else ("##", "%:%:", "#", "%:")
            index = self.index
            slots: list[int] | None = []
            for tk in self.body:
                if tk.text in ops or (self.variadic and tk.text == "__VA_OPT__"):
                    slots = None
                    break
                assert slots is not None
                slots.append(index.get(tk.text, -1) if tk.kind == IDENT else -1)
            self._slots = slots
        return self._slots  # type: ignore[return-value]

    def definition(self) -> str:
        """The macro as a #define line would give it (without "#define ")."""
        head = self.name
        if self.params is not None:
            ps = list(self.params)
            if self.variadic:
                ps[-1] = "..." if ps[-1] == "__VA_ARGS__" else ps[-1] + "..."
            head += "(" + ", ".join(ps) + ")"
        body = "".join((" " if i and tk.space else "") + tk.text for i, tk in enumerate(self.body))
        return head + (" " + body if body else "")

    def same_as(self, other: Macro) -> bool:
        return (self.params == other.params and self.variadic == other.variadic
                and len(self.body) == len(other.body)
                and all(a.text == b.text and (i == 0 or a.space == b.space)
                        for i, (a, b) in enumerate(zip(self.body, other.body, strict=True))))


class _Reader:
    """Tokens of a file or a list, with a stack of tokens pushed back in front of them."""

    __slots__ = ("tokens", "i", "pushed", "file")

    def __init__(self, tokens: list[Token], file: _File | None) -> None:
        self.tokens = tokens  # ends with EOF
        self.i = 0
        self.pushed: list[Token] = []  # top = next token
        self.file = file  # None for a list (directives are not recognized)

    def next(self) -> Token:
        if self.pushed:
            return self.pushed.pop()
        tok = self.tokens[self.i]
        if tok.kind != EOF:
            self.i += 1
        return tok

    def peek(self) -> Token:
        if self.pushed:
            return self.pushed[-1]
        return self.tokens[self.i]

    def push(self, toks: list[Token]) -> None:
        self.pushed.extend(reversed(toks))

    def at_directive_line_end(self) -> bool:
        """Whether the next token starts a new line (directives end there)."""
        tok = self.peek()
        return tok.bol or tok.kind == EOF


class _Cond:
    __slots__ = ("tok", "taken", "else_seen")

    def __init__(self, tok: Token, taken: bool) -> None:
        self.tok = tok
        self.taken = taken  # whether a group of this #if has been taken
        self.else_seen = False


class _Source:
    """A file being read: one inclusion."""

    __slots__ = ("file", "reader", "conds", "dir_index")

    def __init__(self, file: _File, dir_index: int) -> None:
        self.file = file
        self.reader = _Reader(file.tokens, file)
        self.conds: list[_Cond] = []
        self.dir_index = dir_index  # index of the search directory it was found in (-1: none)


@dataclasses.dataclass
class Preprocessed:
    """The result of preprocessing."""

    text: str
    # Source (presumed file name, line) of each output line (index 0 is line 1)
    origins: list[tuple[str, int]]
    diagnostics: list[Diagnostic]
    # Files read, in the order they were first included
    includes: list[str]
    # Macros defined at the end (name -> definition, as `#define` would give it)
    macros: dict[str, str]

    def origin(self, line: int) -> tuple[str, int]:
        """The source (file, line) of an output line (1-based)."""
        if 1 <= line <= len(self.origins):
            return self.origins[line - 1]
        return self.origins[-1] if self.origins else ("<unknown>", line)

    @property
    def warnings(self) -> list[Diagnostic]:
        return [d for d in self.diagnostics if d.severity == "warning"]


Defines = t.Union[abc.Mapping[str, "str | None"], abc.Iterable[str]]


@functools.lru_cache(maxsize=64)
def _compiler_setup(std: str, compiler: str) -> tuple[str, tuple[str, ...], tuple[str, ...], tuple[str, ...]]:
    """A compiler's predefined macros, include directories ("<...>", then "...") and assertions."""
    args = [compiler, f"-std={std}", "-E", "-x", "c", "-"]
    defs = subprocess.run(args[:2] + ["-dM"] + args[2:], input="", capture_output=True, text=True, check=True).stdout
    verbose = subprocess.run(args[:2] + ["-v"] + args[2:], input="", capture_output=True, text=True, check=True).stderr
    dirs: list[str] = []
    quote: list[str] = []
    target = None
    for line in verbose.splitlines():
        if line.startswith("#include \"...\""):
            target = quote
        elif line.startswith("#include <...>"):
            target = dirs
        elif line.startswith("End of search list"):
            target = None
        elif target is not None and line.startswith(" "):
            target.append(os.path.normpath(line.strip().split(" (")[0]))
    names = {line.split()[1] for line in defs.splitlines() if line.startswith("#define ")}
    asserts = [f"system({s})" for s, m in (("linux", "__linux__"), ("unix", "__unix__"), ("posix", "__unix__"),
                                            ("gnu", "__gnu_hurd__")) if m in names]
    for arch, m in (("x86_64", "__x86_64__"), ("i386", "__i386__"), ("aarch64", "__aarch64__"),
                    ("arm", "__arm__"), ("riscv", "__riscv"), ("powerpc64", "__powerpc64__"),
                    ("s390", "__s390__"), ("mips", "__mips__")):
        if m in names:
            asserts += [f"cpu({arch})", f"machine({arch})"]
    return defs, tuple(dirs), tuple(quote), tuple(asserts)


class Preprocessor:
    """A configured preprocessor. Each preprocess call starts from the configured state.

    std: "c89", "c99", "c11", "c17", "c23" or "gnu89" ... "gnu23" (also "ansi", "c90", "c2x", ...).
    include_dirs: searched for #include "..." and <...> (-I); quote_include_dirs: only for "..."
    (-iquote); system_include_dirs: searched last, their files are system headers (-isystem).
    defines: {"NAME": "value"} (None or "" for an empty definition) or ["NAME", "NAME=value",
    "F(x)=x"] as with -D (a bare NAME is defined as 1); undefines: names to #undef (-U), after
    the predefined macros. predefines: extra `#define` lines run first (from_compiler gives a
    compiler's). files: virtual files, path -> text, looked up before the file system.
    assertions: GNU assertions, as "pred(answer)" (#assert; from_compiler sets system, cpu and
    machine). trigraphs: default on in the ISO modes before C23, as in GCC. date: for __DATE__ and
    __TIME__. cache: keep the files lexed by a run (translation phases 1 to 3) for later runs, as
    long as they are unchanged (same modification time, size and inode, or the same object in
    files); clear_cache() forgets them. cook_raw_strings: write GNU raw string literals
    (R"x(...)x") as ordinary string literals with the same value (for a parser that has no raw
    strings; polycparser's parse functions set it).

    include_roots: the directories whose files a source may read with #include, #embed and the
    `__has_...` operators, given as paths; "unrestricted" (polycparser.UNRESTRICTED) for any file. A
    file outside them, once `..` and symbolic links are followed, is not found, and neither is one
    named by an absolute path outside them. By default (None), preprocess (source given as text) reads
    only from the include directories given above, and preprocess_file is not restricted. files is
    never restricted. limits: the work and memory a source may take (None: no limits). line_directives:
    whether #line (and `# 1 "file"`) changes the file name and line of messages and __FILE__; without,
    they are only checked. Their flags are never followed: `# 1 "x.h" 3` in a source does not make it a
    system header. cache_tokens bounds the cache of lexed files (a token takes about 200 bytes).

    A Preprocessor runs one preprocess call at a time (it is not safe to share between threads).
    """

    def __init__(
        self,
        std: str = "gnu17",
        *,
        include_dirs: abc.Iterable[str] = (),
        quote_include_dirs: abc.Iterable[str] = (),
        system_include_dirs: abc.Iterable[str] = (),
        embed_dirs: abc.Iterable[str] = (),
        defines: Defines = (),
        undefines: abc.Iterable[str] = (),
        predefines: str = "",
        files: abc.Mapping[str, str | bytes] | None = None,
        assertions: abc.Iterable[str] = (),
        trigraphs: bool | None = None,
        date: datetime.datetime | None = None,
        cache: bool = True,
        cook_raw_strings: bool = False,
        include_roots: IncludeRoots = None,
        limits: Limits | None = Limits(),
        line_directives: bool = True,
        cache_tokens: int = 1_000_000,
    ) -> None:
        if isinstance(include_roots, str) and include_roots != UNRESTRICTED:
            raise ValueError(f"include_roots must be a list of directories or {UNRESTRICTED!r}, not {include_roots!r}")
        self.include_roots = include_roots if include_roots is None or isinstance(include_roots, str) else list(include_roots)
        self.limits = limits if limits is not None else Limits.none()
        self.line_directives = line_directives
        self.std, self.gnu = parse_std(std)
        self.cache = cache
        self.cook_raw_strings = cook_raw_strings
        # (path, system) -> (stamp, file, its tokens): files lexed by earlier runs
        # (least recently used first)
        self._lexed: dict[tuple[str, bool], tuple[object, _File, list[Token]]] = {}
        self.cache_tokens = cache_tokens
        self.cached_tokens = 0  # in _lexed
        self.quote_dirs = list(quote_include_dirs)
        self.include_dirs = list(include_dirs)
        self.system_dirs = list(system_include_dirs)
        self.embed_dirs = list(embed_dirs)
        self.defines = defines
        self.undefines = list(undefines)
        self.predefines = predefines
        self.files = {os.path.normpath(k): v for k, v in (files or {}).items()}
        self.initial_assertions = list(assertions)
        self.trigraphs = trigraphs if trigraphs is not None else (not self.gnu and self.std != "c23")
        self.date = date
        c23 = self.std == "c23"
        c99 = self.std not in ("c89", "c94") or self.gnu
        digraphs = self.std != "c89" or self.gnu
        ext = c23 or self.gnu
        # GNU raw string literals, R"delim(...)delim", from gnu99
        raw = self.gnu and self.std not in ("c89", "c94")
        self._re_options = (c23, ext, c99, digraphs, ext, self.std, raw)
        self._re = _token_regex(c99, *self._re_options)
        self._named_ucns = ext and c99
        self.line_comments = c99
        self.elifdef = c23 or self.gnu

    @classmethod
    def from_compiler(cls, std: str = "gnu17", compiler: str = "cc", **kwargs: t.Any) -> Preprocessor:
        """A preprocessor with the predefined macros and system include directories of a
        compiler (GCC or Clang), as `compiler -std=STD` has them (asked once per process)."""
        defs, dirs, quote, asserts = _compiler_setup(std, compiler)
        kwargs.setdefault("assertions", list(asserts))
        kwargs.setdefault("system_include_dirs", list(dirs))
        kwargs.setdefault("quote_include_dirs", list(quote))
        kwargs["predefines"] = defs + kwargs.get("predefines", "")
        return cls(std, **kwargs)

    # ------------------------------------------------------------ Entry points

    def preprocess(self, text: str, filename: str = "<stdin>") -> Preprocessed:
        """Preprocess text, as the file filename (for __FILE__ and quoted includes)."""
        return self._run(filename, text)

    def preprocess_file(self, path: str) -> Preprocessed:
        return self._run(path, None)

    # ------------------------------------------------------------ State

    def _reset(self) -> None:
        # Macro name -> its bit in the hide sets. Bits are given out again once no token has a hide
        # set (_loop), so that the sets stay small
        self.hide: dict[str, int] = {}
        lim = self.limits
        most = sys.maxsize
        self.max_tokens = most if lim.expansion_tokens is None else lim.expansion_tokens
        self.max_text = most if lim.output_bytes is None else lim.output_bytes
        self.max_files = most if lim.included_files is None else lim.included_files
        self.max_source = most if lim.source_bytes is None else lim.source_bytes
        self.max_embed = most if lim.embed_bytes is None else lim.embed_bytes
        self.max_diags = most if lim.diagnostics is None else lim.diagnostics
        self.max_line = self.max_text  # of the line being written, which _end_line counts
        self.n_tokens = self.n_text = self.n_files = self.n_source = self.n_embed = 0
        self.nesting = 0  # of macro arguments being expanded
        self.roots: Roots | None = None
        self.located: dict[str, str] = {}  # with roots: path of a file found -> its real path
        self.included: set[str] = set()
        self.macros: dict[str, Macro] = {}
        self._cache: dict[str, _File] = {}  # files read in this run
        self.diags: list[Diagnostic] = []
        self.sources: list[_Source] = []
        self.once: set[str] = set()
        self.cxx_reported: set[str] = set()  # files with a `//` comment reported (C89, C94)
        self.entered: set[str] = set()
        self.marker_names: dict[int, list[str]] = {}
        self.poisoned: set[str] = set()
        self.pushed_macros: dict[str, list[Macro | None]] = {}
        self.assertions: dict[str, set[str]] = {}
        self.includes: list[str] = []
        self.counter = 0
        self.base_file = ""
        # Output
        self.out: list[str] = []
        self.origins: list[tuple[str, int]] = []
        self.cur_file: _File | None = None
        self.cur_line = 0
        self.out_col = 0
        self.prev: Token | None = None
        self.marker_flag = ""
        now = self.date or datetime.datetime.now()
        self.date_str = f'"{_MONTHS[now.month - 1]} {now.day:2d} {now.year}"'
        self.time_str = f'"{now:%H:%M:%S}"'
        for name, fn in (("__FILE__", self._m_file), ("__LINE__", self._m_line),
                         ("__DATE__", self._m_date), ("__TIME__", self._m_time),
                         ("__COUNTER__", self._m_counter), ("__INCLUDE_LEVEL__", self._m_include_level),
                         ("__BASE_FILE__", self._m_base_file), ("__FILE_NAME__", self._m_file_name),
                         ("__TIMESTAMP__", self._m_timestamp)):
            self.macros[name] = Macro(name, None, False, [], builtin=fn)
        for name in _HAS_OPERATORS:
            self.macros[name] = Macro(name, None, False, [], builtin=self._has)
        self.in_if = False

    def _builtin_defines(self) -> str:
        lines = ["#define __STDC__ 1", "#define __STDC_HOSTED__ 1"]
        version = STD_VERSIONS[self.std]
        if version is not None:
            lines.append(f"#define __STDC_VERSION__ {version}")
        if self.std in ("c11", "c17", "c23"):
            lines += ["#define __STDC_UTF_16__ 1", "#define __STDC_UTF_32__ 1"]
        if self.std == "c23" or self.gnu:
            lines += ["#define __STDC_EMBED_NOT_FOUND__ 0", "#define __STDC_EMBED_FOUND__ 1",
                      "#define __STDC_EMBED_EMPTY__ 2"]
        if not self.gnu:
            lines.append("#define __STRICT_ANSI__ 1")
        return "\n".join(lines) + "\n"

    def _command_line(self) -> str:
        lines: list[str] = []
        items: abc.Iterable[tuple[str, str | None]]
        if isinstance(self.defines, abc.Mapping):
            items = [(k, v if v is not None else "") for k, v in self.defines.items()]
        else:
            items = [(d.split("=", 1)[0], d.split("=", 1)[1]) if "=" in d else (d, "1") for d in self.defines]
        for name, value in items:
            lines.append(f"#define {name} {value}")
        lines += [f"#undef {u}" for u in self.undefines]
        return "\n".join(lines) + "\n"

    def _run(self, path: str, text: str | None) -> Preprocessed:
        self._reset()
        try:
            with recursion_limit(_RECURSION_LIMIT):
                return self._run_main(path, text)
        except RecursionError:
            raise PreprocessError([*self.diags, Diagnostic("error", "nested too deeply", path, 0, 0)]) from None
        finally:
            # A Preprocessor may be kept for long: only the cache stays
            self.out, self.origins, self.sources = [], [], []
            self.macros, self.pushed_macros, self._cache = {}, {}, {}

    def _run_main(self, path: str, text: str | None) -> Preprocessed:
        dirs = self.quote_dirs + self.include_dirs + self.system_dirs + self.embed_dirs
        roots = self.include_roots if self.include_roots is not None else default_roots(text is not None, dirs)
        self.roots = None if roots is None or isinstance(roots, str) else Roots(roots)
        try:
            self._predefine("<built-in>", self._builtin_defines() + self.predefines)
            # A compiler's predefined macros may redefine the standard ones
            self.diags = [d for d in self.diags if d.severity != "warning"]
            self._predefine("<command-line>", self._command_line())
            for a in self.initial_assertions:
                pred, _, answer = a.partition("(")
                self.assertions.setdefault(pred.strip(), set()).add(answer.rstrip(") ").strip())
            if text is None:
                try:
                    text = self._read(path, path)
                except (OSError, ValueError) as e:
                    why = getattr(e, "strerror", None) or "No such file or directory"
                    raise PreprocessError([Diagnostic("error", f"{path}: {why}", path, 0, 0)]) from None
            self.base_file = path
            main = self._file(path, text)
            self.includes.append(path)
            self.included.add(path)
            self._enter(_Source(main, -1), "")
            self._loop()
        except _Fatal:
            pass
        self._newline()
        if any(d.severity == "error" for d in self.diags):
            raise PreprocessError(self.diags)
        return Preprocessed("".join(self.out), self.origins, self.diags, self.includes,
                            {n: m.definition() for n, m in self.macros.items() if m.builtin is None})

    def _predefine(self, name: str, text: str) -> None:
        f = _File(name, name)
        self._lex_into(f, text)
        src = _Source(f, -1)
        self.sources.append(src)
        r = src.reader
        while True:
            tok = r.next()
            if tok.kind == EOF:
                break
            if tok.bol and tok.text in ("#", "%:"):
                self._directive(r, tok)
        self.sources.pop()

    # ------------------------------------------------------------ Diagnostics

    def _diag(self, severity: str, msg: str, tok: Token | None) -> None:
        if len(self.diags) >= self.max_diags:
            if severity != "error":
                return
            where = (tok.file.name, tok.line + tok.file.line_delta, tok.col) if tok is not None else ("<unknown>", 0, 0)
            self.diags.append(Diagnostic("error", msg, *where))
            self.diags.append(Diagnostic("error", f"too many messages (the limit is {self.max_diags}: Limits.diagnostics)", *where))
            raise _Fatal()
        if tok is None:
            src = self.sources[-1].file if self.sources else None
            self.diags.append(Diagnostic(severity, msg, src.name if src else "<unknown>", 0, 0))
        else:
            self.diags.append(Diagnostic(severity, msg, tok.file.name, tok.line + tok.file.line_delta, tok.col))

    def _error(self, msg: str, tok: Token | None) -> None:
        self._diag("error", msg, tok)

    def _warning(self, msg: str, tok: Token | None) -> None:
        self._diag("warning", msg, tok)

    def _fatal(self, msg: str, tok: Token | None) -> t.NoReturn:
        self._diag("error", msg, tok)
        raise _Fatal()

    # ------------------------------------------------------------ Limits

    def _over(self, what: str, limit: int, field: str) -> t.NoReturn:
        """Stop: a limit is exceeded."""
        src = self.sources[-1] if self.sources else None
        tok = None
        if src is not None and src.reader.tokens:
            tok = src.reader.tokens[max(src.reader.i - 1, 0)]
        self._fatal(f"{what} (the limit is {limit}: Limits.{field})", tok)

    def _charge(self, n: int) -> None:
        """Count n tokens of macro expansion."""
        self.n_tokens += n
        if self.n_tokens > self.max_tokens:
            self._over("macro expansion takes too many tokens", self.max_tokens, "expansion_tokens")

    def _charge_text(self, n: int) -> None:
        """Count n characters of output or of text put together, before they are made."""
        self.n_text += n
        if self.n_text > self.max_text:
            self._over("too much output", self.max_text, "output_bytes")

    def _join(self, toks: abc.Sequence[Token], sep: str = "") -> str:
        """The text of tokens (which may share a long text many times over)."""
        self._charge_text(sum(len(tk.text) for tk in toks))
        return sep.join(tk.text for tk in toks)

    # ------------------------------------------------------------ Files

    def _read(self, path: str, disk: str) -> str:
        """The text of a file: that of files, or disk (the path to open). OSError if there is none."""
        data: str | bytes | None = self._virtual(path)
        if data is None:
            room = self.max_source - self.n_source
            data = read_regular(disk, 0, room + 1, follow=self.roots is None or disk == path)
            self._check_source(len(data))
        if isinstance(data, bytes):
            # Bytes that are not UTF-8 become lone surrogates (stray characters), and go back to
            # the same bytes with .encode("utf-8", "surrogateescape")
            return data.decode("utf-8", "surrogateescape")
        return data

    def _read_embed(self, path: str, offset: int, limit: int) -> bytes:
        """At most limit bytes of a resource, from offset."""
        data = self._virtual(path)
        try:
            if data is not None:
                raw = data.encode("utf-8", "surrogateescape") if isinstance(data, str) else data
                return raw[offset:offset + limit]
            return read_regular(self.located.get(path, path), offset, limit, follow=self.roots is None)
        except (OSError, ValueError, OverflowError):
            return b""

    def _virtual(self, path: str) -> str | bytes | None:
        return self.files.get(os.path.normpath(path)) if self.files else None

    def _lookup(self, directory: str, name: str) -> str | None:
        """The path of the file directory/name if there is one that the source may read."""
        path = os.path.join(directory, name)
        if self._virtual(path) is not None:
            return path
        if self.roots is None:
            return path if os.path.isfile(path) else None
        try:
            real = self.roots.locate(directory, name)
        except (OSError, ValueError):
            real = None
        if real is None:
            return None
        self.located[path] = real
        return path

    def _not_found(self, name: str, tok: Token) -> t.NoReturn:
        # The same message whether the file does not exist or may not be read
        note = " (only files in the allowed directories are read: see include_roots)" if self.roots is not None else ""
        self._fatal(f"{name}: No such file or directory{note}", tok)

    def _identity(self, path: str) -> str:
        """What tells whether two paths found are the same file."""
        if self._virtual(path) is not None:
            return path
        try:
            return self.located.get(path) or os.path.realpath(path)
        except (OSError, ValueError):
            return path

    def _stamp(self, key: str) -> object:
        """What tells whether a file changed since it was lexed: its contents in `files`, or
        the modification time, size and inode of a file on disk (None if it cannot be read)."""
        data = self.files.get(key)
        if data is not None:
            return data
        try:
            st = os.stat(key)
        except OSError:
            return None
        return (st.st_mtime_ns, st.st_size, st.st_ino)

    def _file(self, path: str, text: str | None = None, system: bool = False) -> _File:
        disk = self.located.get(path, path)
        key = os.path.normpath(disk) if ".." not in disk or self._virtual(path) is not None else self._identity(path)
        f = self._cache.get(key) if text is None else None
        if f is None and text is None and self.cache:
            # Lexed in an earlier run, unchanged since: phases 1 to 3 are not done again
            stamp = self._stamp(key)
            hit = self._lexed.pop((key, system), None)
            if hit is not None:
                self._lexed[(key, system)] = hit  # most recently used last
            if hit is not None and stamp is not None and (hit[0] is stamp or hit[0] == stamp):
                f = hit[1]
                f.tokens, f.system = hit[2], system
                self._cache[key] = f
        if f is None:
            if text is None:
                stamp = self._stamp(key) if self.cache else None
                try:
                    text = self._read(path, disk)
                except (OSError, ValueError):
                    self._fatal(f"{path}: cannot read", None)
                self._check_source(len(text))
                f = _File(path, path)
                self._cache[key] = f
            else:
                stamp = None
                f = _File(path, path)
            f.system = system
            self._lex_into(f, text)
            f.guard = self._find_guard(f.tokens)
            if stamp is not None:
                # f.tokens may be replaced in a run (#pragma GCC system_header), so the list is kept
                self._keep((key, system), (stamp, f, f.tokens))
        f.name = path
        f.line_delta = 0
        return f

    def _check_source(self, n: int) -> None:
        if self.n_source + n > self.max_source:
            self._over("the source and the files it includes are too long", self.max_source, "source_bytes")

    def _keep(self, key: tuple[str, bool], entry: tuple[object, _File, list[Token]]) -> None:
        """Keep a lexed file for later runs, within cache_tokens."""
        old = self._lexed.pop(key, None)
        if old is not None:
            self.cached_tokens -= len(old[2])
        n = len(entry[2])
        if n > self.cache_tokens:
            return
        self._lexed[key] = entry
        self.cached_tokens += n
        while self.cached_tokens > self.cache_tokens:
            self.cached_tokens -= len(self._lexed.pop(next(iter(self._lexed)))[2])

    def clear_cache(self) -> None:
        """Forget the files lexed by earlier runs."""
        self._lexed.clear()
        self.cached_tokens = 0

    def _search_chain(self) -> list[tuple[str, bool]]:
        return ([(d, False) for d in self.quote_dirs] + [(d, False) for d in self.include_dirs]
                + [(d, True) for d in self.system_dirs])

    def _find(self, name: str, quoted: bool, next_: bool, dirs: list[tuple[str, bool]] | None = None) -> tuple[str, int, bool] | None:
        """Where an #include finds name: (path, index in the search chain, system header)."""
        cur = self.sources[-1] if self.sources else None
        if os.path.isabs(name):
            p = self._lookup("", name)
            return (p, -1, False) if p is not None else None
        chain = self._search_chain() if dirs is None else dirs
        start = 0 if quoted else len(self.quote_dirs) if dirs is None else 0
        if next_ and cur is not None and cur.dir_index >= 0:
            start = cur.dir_index + 1
        elif quoted and cur is not None and not next_:
            p = self._lookup(cur.file.dir, name)
            if p is not None:
                return p, -1, cur.file.system
        for i in range(start, len(chain)):
            d, system = chain[i]
            p = self._lookup(d, name)
            if p is not None:
                return p, i, system
        return None

    # ------------------------------------------------------------ Lexing

    def _lex_into(self, f: _File, text: str) -> None:
        text = text.replace("\r\n", "\n").replace("\r", "\n")
        if text.startswith("\ufeff"):
            text = text[1:]
        if self.trigraphs and "??" in text:
            text = _TRIGRAPH.sub(lambda m: _TRIGRAPHS[m.group(1)], text)
        if text and not text.endswith("\n"):
            text += "\n"
        cuts: list[int] = []
        if "\\" in text:
            parts: list[str] = []
            last = 0
            total = 0
            for m in _SPLICE.finditer(text):
                parts.append(text[last:m.start()])
                total += m.start() - last
                cuts.append(total)
                last = m.end()
            if cuts:
                parts.append(text[last:])
                text = "".join(parts)
        f.text = text
        f.cuts = cuts
        f.tokens = self._lex(text, f, cuts, system=f.system)

    def _lex(self, text: str, f: _File, cuts: abc.Sequence[int] = (), start: int = 0, line: int = 1,
             system: bool = False) -> list[Token]:
        """The tokens of text[start:] (which starts at line), ending with EOF. system: whether it is a
        system header (which may have // comments in every mode).

        The time is linear in the length: where a token regex would look far ahead in vain, again
        and again, another one takes over (see _token_regex)."""
        toks: list[Token] = []
        append = toks.append
        line_comments = self.line_comments or system
        named = self._named_ucns and "\\N{" in text
        strings = chars = True
        exact = named

        def matcher() -> t.Callable[[str, int], re.Match[str] | None]:
            return _token_regex(line_comments, *self._re_options, strings, chars, exact).match

        match = matcher()
        pos = start
        n = len(text)
        line_start = start
        ci = bisect.bisect_right(cuts, start)
        ncuts = len(cuts)
        space = False
        bol = True
        # In C89 and C94, `//` is two `/` tokens; GCC takes it as a comment (and reports an error)
        # outside directives and skipped groups, unless `*` follows (`//* ... */` is `/`)
        cxx = f.cxx_comments if not line_comments else None
        while pos < n:
            m = match(text, pos)
            assert m is not None
            group = m.lastgroup
            end = m.end()
            if group == "ws":
                space = True
            elif group == "nl":
                line += 1
                line_start = end
                bol = True
                space = True
                if not (strings and chars):
                    strings = chars = True
                    match = matcher()
            elif group == "raw" or group == "rawbad":
                tok, end, line, line_start = self._raw_string(text, m, f, line, line_start, space, bol)
                append(tok)
                space = False
                bol = False
                if not (strings and chars) and "\n" in tok.text:
                    strings = chars = True
                    match = matcher()
            elif group == "bc" or group == "lc" or group == "ubc":
                if group == "ubc":
                    while ci < ncuts and cuts[ci] <= pos:
                        line += 1
                        line_start = max(line_start, cuts[ci])
                        ci += 1
                    self._error("unterminated comment", Token(OTHER, "/*", f, line, pos - line_start + 1))
                    end = n - 1  # keep the final newline
                nl = text.count("\n", pos, end)
                if nl:
                    line += nl
                    line_start = text.rindex("\n", pos, end) + 1
                    if not (strings and chars):
                        strings = chars = True
                        match = matcher()
                space = True
            else:
                while ci < ncuts and cuts[ci] <= pos:
                    line += 1
                    line_start = max(line_start, cuts[ci])
                    ci += 1
                spelling = m.group()
                written = None
                if group == "id" or group == "other":
                    if group == "id" and not exact and not spelling.isascii() and _ident_cut(spelling) >= 0:
                        # Characters (not UCNs) that may not be in an identifier end it
                        exact = True
                        match = matcher()
                        m = match(text, pos)
                        assert m is not None
                        group = m.lastgroup
                        end = m.end()
                        spelling = m.group()
                    if named and (group == "id" or spelling == "\\"):
                        e = self._named_ucn_end(text, end if group == "id" else pos)
                        if e > pos + 1 and e != end:
                            group = "id"
                            end = e
                            spelling = text[pos:end]
                    if group == "id":
                        if "\\" in spelling:
                            # One identifier however its UCNs are spelled: \\u00c1 is \\U000000C1 is Á
                            written = spelling
                            spelling = _decode_ucns(spelling)
                    # Without its match on the line, all later ones on it (`\"` to this one) have none
                    elif spelling == '"' and strings:
                        strings = False
                        match = matcher()
                    elif spelling == "'" and chars and not text.startswith("'", end):
                        chars = False
                        match = matcher()
                tok = Token(_KIND[group], spelling, f, line, pos - line_start + 1, pos, space, bol)  # type: ignore[index]
                if written is not None:
                    tok.spelling = written
                    self._check_ident(written, tok)
                elif group == "id" and not spelling.isascii():
                    self._check_ident(spelling, tok)
                if cxx is not None and spelling == "/" and text.startswith("/", end) and not text.startswith("*", end + 1):
                    cxx.add(pos)
                append(tok)
                space = False
                bol = False
            pos = end
        while ci < ncuts:
            line += 1
            ci += 1
        append(Token(EOF, "", f, line, 1, pos, False, True))
        return toks

    @staticmethod
    def _named_ucn_end(text: str, end: int) -> int:
        """The end of an identifier (its part before end has no \\N{...}) with the \\N{...} escapes
        that name characters, and what follows them."""
        rest = _ident_rest()
        while text.startswith("\\N{", end):
            m = _NAMED_UCN.match(text, end)
            if m is None or _named_char(m.group(1)) is None:
                break
            end = m.end()
            r = rest.match(text, end)
            assert r is not None
            end = r.end()
        return end

    def _raw_string(self, text: str, m: re.Match[str], f: _File, line: int, line_start: int, space: bool,
                    bol: bool) -> tuple[Token, int, int, int]:
        """A raw string literal starting at m (group raw), or the identifier before `"` when its
        delimiter is not valid (rawbad, an error): (token, end, line, line_start after it)."""
        pos = m.start()
        col = pos - line_start + 1
        if m.lastgroup == "rawbad":
            q = m.end()  # after R"
            j = q
            while j < len(text) and text[j] != "(" and j - q <= 16:
                ch = text[j]
                if ch == "\n":
                    self._error("invalid new-line in raw string delimiter", Token(OTHER, "", f, line, col))
                    break
                if ch in " )\\\t\v\f":
                    self._error(f"invalid character '{ch}' in raw string delimiter", Token(OTHER, "", f, line, col))
                    break
                j += 1
            else:
                self._error("raw string delimiter longer than 16 characters", Token(OTHER, "", f, line, col))
            end = q - 1  # the prefix is an identifier, then `"` starts a string
            return Token(IDENT, text[pos:end], f, line, col, pos, space, bol), end, line, line_start
        opening = m.group()
        delim = opening[opening.index('"') + 1:-1]
        close = text.find(")" + delim + '"', m.end())
        if close < 0:
            self._error("unterminated raw string", Token(OTHER, "", f, line, col))
            end = len(text) - 1
        else:
            end = close + len(delim) + 2
        tok = Token(STRING, text[pos:end], f, line, col, pos, space, bol)
        nl = text.count("\n", pos, end)
        if nl:
            line += nl
            line_start = text.rindex("\n", pos, end) + 1
        return tok, end, line, line_start

    def _check_ident(self, written: str, tok: Token) -> None:
        """Report a character the identifier may not have (there, or first), as GCC does."""
        for i, m in enumerate(_IDENT_UNIT.finditer(written)):
            unit = m.group()
            ch = _decode_ucns(unit)
            c = ord(ch) if len(ch) == 1 else -1  # (\\u{110000} is no character)
            if 0 <= c < 0x80:
                continue
            where = None
            if c < 0 or not _ident_ok(c, False):
                where = "in an identifier"
            elif i == 0 and not _ident_ok(c, True):
                where = "at the start of an identifier"
            if where is not None:
                what = f"universal character {_clip(unit)}" if unit.startswith("\\") else f"extended character {unit}"
                self._error(f"{what} is not valid {where}", tok)
                return

    def _lex_text(self, text: str, like: Token) -> list[Token]:
        """Tokens of text made during expansion (pasting, _Pragma), located at like."""
        f = _File(like.file.path, like.file.name)
        toks = self._lex(text, f)[:-1]
        for tk in toks:
            tk.file = like.file
            tk.line = like.line
            tk.col = like.col
            tk.off = -1
            tk.bol = False
        return toks

    @staticmethod
    def _find_guard(toks: list[Token]) -> str | None:
        """The macro of an include guard covering the whole file (`#ifndef X ... #endif`)."""
        n = len(toks)
        if n < 4 or not (toks[0].bol and toks[0].text in ("#", "%:")):
            return None
        d = toks[1].text
        if d == "ifndef" and toks[2].kind == IDENT and toks[3].bol:
            guard = toks[2].text
        elif (d == "if" and toks[2].text == "!" and toks[3].text == "defined" and n > 7):
            if toks[4].kind == IDENT and toks[5].bol:
                guard = toks[4].text
            elif toks[4].text == "(" and toks[5].kind == IDENT and toks[6].text == ")" and toks[7].bol:
                guard = toks[5].text
            else:
                return None
        else:
            return None
        depth = 0
        i = 0
        while i < n:
            tk = toks[i]
            if tk.bol and tk.text in ("#", "%:") and i + 1 < n and not toks[i + 1].bol:
                name = toks[i + 1].text
                if name in _DIRECTIVES_IF:
                    depth += 1
                elif name in _DIRECTIVES_ELSE and depth == 1:
                    return None
                elif name == "endif":
                    depth -= 1
                    if depth == 0:
                        j = i + 2
                        while not toks[j].bol:
                            j += 1
                        return guard if toks[j].kind == EOF else None
            i += 1
        return None

    # ------------------------------------------------------------ Main loop

    def _enter(self, src: _Source, flag: str) -> None:
        if len(self.sources) >= 200:
            self._fatal("#include nested depth 200 exceeds maximum of 200", None)
        n = len(src.file.text)
        self._check_source(n)
        self.n_source += n
        self.n_files += 1
        if self.n_files > self.max_files:
            self._over("too many files included", self.max_files, "included_files")
        self.sources.append(src)
        self.marker_flag = flag
        self.cur_file = None  # force a linemarker

    def _loop(self) -> None:
        while self.sources:
            src = self.sources[-1]
            r = src.reader
            tok = r.next()
            if tok.kind == EOF:
                for c in src.conds:
                    self._error(f"unterminated #{c.tok.text}", c.tok)
                self.sources.pop()
                if self.sources:
                    self.marker_flag = " 2"
                    self.cur_file = None
                continue
            if tok.bol and tok.text in ("#", "%:") and not tok.from_macro:
                self._directive(r, tok)
                continue
            if tok.text == "/" and self._cxx_comment(r, tok):
                continue
            if tok.kind == IDENT:
                if self._expand(r, tok):
                    continue
                if tok.text == "_Pragma" and self._pragma_operator(r, tok):
                    continue
                if tok.text in self.poisoned and not tok.from_macro:
                    self._error(f'attempt to use poisoned "{tok.text}"', tok)
            self._emit(tok)

    def _cxx_comment(self, r: _Reader, tok: Token) -> bool:
        """At a `//` comment in C89 or C94 (see _lex): report it (once per file) and skip it."""
        f = tok.file
        if not f.cxx_comments or tok.from_macro or tok.off not in f.cxx_comments or f.system:
            return False
        if f.path not in self.cxx_reported:
            self.cxx_reported.add(f.path)
            self._error("C++ style comments are not allowed in ISO C90", tok)
        while not r.at_directive_line_end():
            r.next()
        return True

    # ------------------------------------------------------------ Output

    def _newline(self) -> None:
        if self.out_col or not self.out:
            self.out.append("\n")
            self.out_col = 0
            self.cur_line += 1

    def _start_line(self, file: _File, line: int) -> None:
        self.origins.append((file.name, line))

    def _emit(self, tok: Token) -> None:
        f = tok.file
        line = tok.line + f.line_delta
        text = tok.text
        if f is not self.cur_file or line < self.cur_line or line - self.cur_line > 8:
            self._end_line(len(f.name) + 8)
            if self.out_col:
                self.out.append("\n")
            flags = self.marker_flag + (" 3" if f.system else "")
            # Entering a file: its marker says line 1 (as GCC), then blank lines lead to the token
            start = 1 if self.marker_flag == " 1" and 1 <= line <= 9 else line
            self.out.append(f'# {start} "{_escape(f.name)}"{flags}\n')
            self.origins.append((f.name, max(start - 1, 1)))
            self.marker_flag = ""
            self.cur_file = f
            self.out_col = 0
            self.origins.append((f.name, start))
            for k in range(line - start):
                self.out.append("\n")
                self.origins.append((f.name, start + k + 1))
            self.cur_line = line
            self.prev = None
        elif line > self.cur_line:
            self._end_line(line - self.cur_line)
            for k in range(line - self.cur_line):
                self.out.append("\n")
                self.origins.append((f.name, self.cur_line + k + 1))
            self.cur_line = line
            self.out_col = 0
            self.prev = None
        if tok.kind == BYTES:
            # (Between the first and the last number of an #embed, see _d_embed)
            self.out.append(text)
            self.out_col += len(text)
            self.prev = None
            if self.out_col > self.max_line:
                self._end_line(0)
            return
        if tok.kind == STRING and self.cook_raw_strings and text[text.index('"') - 1] == "R":
            text = _cook_raw(text)
        if tok.kind == LINE:
            # A directive passed through (#pragma, #ident): a line of its own
            self._end_line(len(text))
            if self.out_col:
                self.out.append("\n")
                self.cur_line += 1
                self.origins.append((f.name, self.cur_line))
            self.out.append(text + "\n")
            for _ in range(text.count("\n") + 1):  # (a raw string literal may have several lines)
                self.cur_line += 1
                self.origins.append((f.name, self.cur_line))
            self.out_col = 0
            self.prev = None
            return
        if self.out_col == 0:
            if not tok.from_macro:
                if tok.col > 1:
                    self.out.append(" " * (tok.col - 1))
                    self.out_col = tok.col - 1
            elif tok.space:
                self.out.append(" ")
                self.out_col = 1
        else:
            prev = self.prev
            if not tok.from_macro and prev is not None and not prev.from_macro and tok.col > self.out_col + 1:
                self.out.append(" " * (tok.col - 1 - self.out_col))
                self.out_col = tok.col - 1
            elif tok.space or (prev is not None and self._would_paste(prev, tok)):
                self.out.append(" ")
                self.out_col += 1
        self.out.append(text)
        self.prev = tok
        if "\n" in text and tok.kind == STRING:
            # A raw string literal over several lines
            nl = text.count("\n")
            for k in range(nl):
                self.origins.append((f.name, self.cur_line + k + 1))
            self.cur_line += nl
            self._end_line(len(text))
            self.out_col = len(text) - text.rindex("\n") - 1
            return
        self.out_col += len(text)
        if self.out_col > self.max_line:
            self._end_line(0)

    def _end_line(self, more: int) -> None:
        """Count the line written so far, and more characters."""
        self._charge_text(self.out_col + more)
        self.max_line = self.max_text - self.n_text

    def _would_paste(self, a: Token, b: Token) -> bool:
        """Whether a and b written without space between them would lex differently."""
        if not (a.from_macro or b.from_macro) and a.file is b.file and b.off == a.off + len(a.text):
            return False  # adjacent in the source
        m = self._re.match(a.text + b.text)
        return m is None or m.end() != len(a.text)

    # ------------------------------------------------------------ Macro expansion

    def _expand(self, r: _Reader, tok: Token) -> bool:
        """Expand tok if it names a macro (the result is pushed back onto r)."""
        name = tok.text
        m = self.macros.get(name)
        if m is None:
            return False
        hidden = tok.hideset
        if hidden and hidden & self.hide.get(name, 0):
            return False
        if m.builtin is not None:
            res = m.builtin(tok, r)
            if res is None:
                return False
            for x in res:
                x.from_macro = True
                x.file = tok.file
                x.line = tok.line
                x.col = tok.col
            if res:
                res[0].space = tok.space
            r.push(res)
            return True
        if m.params is not None and r.peek().text != "(":
            return False
        bit = self.hide.get(name) or self._hide_bit(name, r, tok)
        if m.params is None:
            body = self._subst(m, None, hidden | bit, tok)
            r.push(body)
            return True
        r.next()  # (
        got = self._read_args(r, m, tok)
        if got is None:
            return True
        args, rparen, absent = got
        body = self._subst(m, args, (hidden & rparen.hideset) | bit, tok, absent)
        r.push(body)
        return True

    def _hide_bit(self, name: str, r: _Reader, tok: Token) -> int:
        """A bit for a macro in the hide sets, before tok (which r gave) is expanded."""
        if (len(self.hide) >= 64 and not self.nesting and not tok.hideset and not r.pushed
                and not any(s.reader.pushed for s in self.sources)):
            self.hide.clear()  # no token that may be expanded has a hide set
        bit = self.hide[name] = 1 << len(self.hide)
        return bit

    def _read_args(self, r: _Reader, m: Macro, name_tok: Token) -> tuple[list[list[Token]], Token, bool] | None:
        assert m.params is not None
        nparams = len(m.params)
        args: list[list[Token]] = [[]]
        depth = 0
        while True:
            tok = r.next()
            if tok.kind == EOF:
                self._error(f'unterminated argument list invoking macro "{m.name}"', name_tok)
                r.push([tok])
                return None
            if tok.bol and r.file is not None and tok.text in ("#", "%:") and not tok.from_macro:
                # GCC runs directives inside macro arguments
                self.nesting += 1
                self._directive(r, tok)
                self.nesting -= 1
                continue
            if tok.text == "/" and self._cxx_comment(r, tok):
                continue
            if tok.text == "(":
                depth += 1
            elif tok.text == ")":
                if depth == 0:
                    break
                depth -= 1
            elif tok.text == "," and depth == 0 and not (m.variadic and len(args) == nparams):
                args.append([])
                continue
            if tok.kind == BYTES:
                r.push(self._split_bytes(tok))
                continue
            args[-1].append(tok)
        self._charge(sum(map(len, args)))
        if nparams == 0:
            if len(args) > 1 or args[0]:
                self._error(f'macro "{m.name}" passed {len(args)} arguments, but takes just 0', name_tok)
                return None
            return [], tok, False
        absent = False
        if len(args) < nparams:
            if m.variadic and len(args) == nparams - 1:
                args.append([])  # the variable arguments are absent
                absent = True
            else:
                self._error(f'macro "{m.name}" requires {nparams} arguments, but only {len(args)} given', name_tok)
                return None
        elif len(args) > nparams:
            self._error(f'macro "{m.name}" passed {len(args)} arguments, but takes just {nparams}', name_tok)
            return None
        return args, tok, absent

    def _expand_list(self, toks: list[Token]) -> list[Token]:
        """Fully macro-expand a token list on its own (a macro argument)."""
        eof = Token(EOF, "", toks[0].file if toks else _NOWHERE, 0, 0)
        r = _Reader(toks + [eof], None)
        out: list[Token] = []
        if self.nesting >= _MAX_ARGUMENT_NESTING:
            self._fatal(f"macro arguments nested deeper than {_MAX_ARGUMENT_NESTING}", toks[0] if toks else None)
        self.nesting += 1
        while True:
            tok = r.next()
            if tok.kind == EOF:
                self.nesting -= 1
                return out
            if tok.kind == IDENT and self._expand(r, tok):
                continue
            out.append(tok)

    def _subst(self, m: Macro, args: list[list[Token]] | None, hs: int, inv: Token,
               absent: bool = False) -> list[Token]:
        """The replacement of a macro invocation, before rescanning (absent: the variable
        arguments were left out)."""
        slots = m.slots()
        if slots is not None:
            return self._subst_plain(m, slots, args, hs, inv)
        params = m.params or []
        expanded: dict[int, list[Token]] = {}

        def arg_expanded(i: int) -> list[Token]:
            e = expanded.get(i)
            if e is None:
                assert args is not None
                e = expanded[i] = self._expand_list(args[i])
            return e

        va = len(params) - 1 if m.variadic else -1

        def copies(toks: list[Token]) -> list[Token]:
            self._charge(len(toks))
            return [x.copy() for x in toks]

        def elide_comma() -> bool:
            """GNU `, ## __VA_ARGS__`: whether the comma goes. It does when the variable arguments
            are absent; in GNU modes also when they are empty and the macro has no other parameter."""
            assert args is not None
            if absent:
                return True
            return self.gnu and len(params) == 1 and not args[va]

        def va_nonempty() -> bool:
            return va >= 0 and bool(arg_expanded(va))

        def param(tk: Token) -> int:
            return m.index.get(tk.text, -1) if args is not None and tk.kind == IDENT else -1

        def va_opt_group(seq: list[Token], i: int) -> tuple[list[Token], int]:
            """The tokens inside `__VA_OPT__ ( ... )` starting at seq[i]; and the index after."""
            if i + 1 >= len(seq) or seq[i + 1].text != "(":
                self._error("__VA_OPT__ must be followed by an open parenthesis", seq[i])
                return [], i + 1
            depth = 0
            j = i + 1
            while j < len(seq):
                if seq[j].text == "(":
                    depth += 1
                elif seq[j].text == ")":
                    depth -= 1
                    if depth == 0:
                        return seq[i + 2:j], j + 1
                j += 1
            self._error("unterminated __VA_OPT__", seq[i])
            return seq[i + 2:], len(seq)

        def is_va_opt(tk: Token) -> bool:
            return tk.text == "__VA_OPT__" and va >= 0

        def operand(seq: list[Token], i: int) -> tuple[list[Token], int]:
            """A `##` operand starting at seq[i], unexpanded: (tokens or [placemarker], next index)."""
            tk = seq[i]
            if args is not None and tk.text in ("#", "%:") and i + 1 < len(seq):
                s = stringize(seq, i)
                if s is not None:
                    return s
            p = param(tk)
            if p >= 0:
                raw = copies(args[p]) if args is not None else []
                return (raw or [self._placemarker(tk)]), i + 1
            if is_va_opt(tk):
                inner, j = va_opt_group(seq, i)
                res = subst_seq(inner) if va_nonempty() else []
                return (res or [self._placemarker(tk)]), j
            return [tk.copy()], i + 1

        def stringize(seq: list[Token], i: int) -> tuple[list[Token], int] | None:
            nxt = seq[i + 1]
            p = param(nxt)
            if p >= 0:
                assert args is not None
                return [self._stringize(args[p], seq[i])], i + 2
            if is_va_opt(nxt):
                inner, j = va_opt_group(seq, i + 1)
                res = [x for x in subst_seq(inner) if x.kind != PLACEMARKER] if va_nonempty() else []
                return [self._stringize(res, seq[i])], j
            return None

        def subst_seq(seq: list[Token]) -> list[Token]:
            out: list[Token] = []
            i = 0
            n = len(seq)
            while i < n:
                tk = seq[i]
                text = tk.text
                if text in ("##", "%:%:") and out and i + 1 < n:
                    while i + 2 < n and seq[i + 1].text in ("##", "%:%:"):
                        i += 1  # `a ## ## b` pastes a and b
                    if (seq[i + 1].text == "," and va >= 0 and i + 3 < n and seq[i + 2].text in ("##", "%:%:")
                            and param(seq[i + 3]) == va):
                        if not elide_comma():
                            assert args is not None
                            out.append(seq[i + 1].copy())
                            out.extend(copies(args[va]))
                        i += 4
                        continue
                    rhs, i = operand(seq, i + 1)
                    lhs = out.pop()
                    if lhs.kind == PLACEMARKER:
                        if rhs[0].kind != PLACEMARKER:
                            rhs[0] = rhs[0].copy()
                            rhs[0].space = lhs.space
                        out.extend(rhs)
                    elif rhs[0].kind == PLACEMARKER:
                        out.append(lhs)
                        out.extend(rhs[1:])
                    else:
                        out.extend(self._paste(lhs, rhs[0]))
                        out.extend(rhs[1:])
                    continue
                pasted_next = i + 1 < n and seq[i + 1].text in ("##", "%:%:")
                if args is not None and text in ("#", "%:") and i + 1 < n:
                    s = stringize(seq, i)
                    if s is not None:
                        out.extend(s[0])
                        i = s[1]
                        continue
                if (text == "," and va >= 0 and i + 2 < n and seq[i + 1].text == "##"
                        and param(seq[i + 2]) == va):
                    # GNU comma elision: `, ## __VA_ARGS__`
                    assert args is not None
                    if not elide_comma():
                        out.append(tk.copy())
                        out.extend(copies(args[va]))
                    i += 3
                    continue
                p = param(tk)
                if p >= 0:
                    if pasted_next:
                        assert args is not None
                        raw = copies(args[p])
                        if raw:
                            raw[0].space = tk.space
                        out.extend(raw or [self._placemarker(tk)])
                    else:
                        e = copies(arg_expanded(p))
                        if e:
                            e[0].space = tk.space
                        out.extend(e or [self._placemarker(tk)])
                    i += 1
                    continue
                if is_va_opt(tk):
                    inner, i = va_opt_group(seq, i)
                    res = subst_seq(inner) if va_nonempty() else []
                    if res:
                        res[0].space = tk.space
                    out.extend(res or [self._placemarker(tk)])
                    continue
                out.append(tk.copy())
                i += 1
            return out

        self._charge(len(m.body) + (hs.bit_length() >> 10))
        body = subst_seq(m.body)
        result: list[Token] = []
        last = union = 0
        for tk in body:
            if tk.kind == PLACEMARKER:
                continue
            h = tk.hideset
            if not h:
                tk.hideset = hs
            else:
                if h != last:
                    last = h
                    union = h | hs
                    self._charge(union.bit_length() >> 10)
                tk.hideset = union
            tk.from_macro = True
            tk.bol = False
            tk.file = inv.file
            tk.line = inv.line
            tk.col = inv.col
            result.append(tk)
        if result:
            result[0].space = inv.space
        return result

    def _subst_plain(self, m: Macro, slots: list[int], args: list[list[Token]] | None, hs: int,
                     inv: Token) -> list[Token]:
        """_subst for a body without operators: tokens and fully expanded arguments, copied."""
        result: list[Token] = []
        add = result.append
        file, line, col = inv.file, inv.line, inv.col
        expanded: dict[int, list[Token]] = {}
        last = union = 0  # the last hide set of an argument's token, and its union with hs
        # (A hide set with many macros takes as much memory as tokens do)
        self.n_tokens += len(slots)
        if hs > _LARGE_SET or self.n_tokens > self.max_tokens:
            self._charge(hs.bit_length() >> 10)
        for tk, p in zip(m.body, slots, strict=True):
            if p < 0:
                src = [tk]
            else:
                assert args is not None
                e = expanded.get(p)
                if e is None:
                    e = expanded[p] = self._expand_list(args[p])
                if not e:
                    continue
                src = e
                self.n_tokens += len(e)
                if self.n_tokens > self.max_tokens:
                    self._charge(0)
            first = True
            for x in src:
                h = x.hideset
                if not h:
                    h = hs
                elif h == last:
                    h = union
                else:
                    last = h
                    h = union = h | hs
                    if h > _LARGE_SET:
                        self._charge(h.bit_length() >> 10)
                # The first token takes the space of the body token it replaces
                y = Token(x.kind, x.text, file, line, col, x.off, tk.space if first else x.space, False, h, True)
                y.spelling = x.spelling
                add(y)
                first = False
        if result:
            result[0].space = inv.space
        return result

    @staticmethod
    def _placemarker(like: Token) -> Token:
        return Token(PLACEMARKER, "", like.file, like.line, like.col, -1, like.space)

    def _paste(self, a: Token, b: Token) -> list[Token]:
        self._charge_text(len(a.text) + len(b.text))
        text = a.text + b.text
        m = self._re.match(text)
        if m is not None and m.end() == len(text) and m.lastgroup in _KIND:
            tk = Token(_KIND[m.lastgroup], text, a.file, a.line, a.col, -1, a.space,
                       False, a.hideset & b.hideset, True)
            return [tk]
        self._error(f'pasting "{_clip(a.text)}" and "{_clip(b.text)}" does not give a valid preprocessing token', a)
        return [a, b]

    def _stringize(self, toks: list[Token], like: Token) -> Token:
        self._charge_text(sum(len(tk.spelling or tk.text) + 1 for tk in toks))
        parts: list[str] = []
        for i, tk in enumerate(toks):
            if i and tk.space:
                parts.append(" ")
            if tk.kind in (STRING, CHAR):
                parts.append(tk.text.replace("\\", "\\\\").replace('"', '\\"'))
            else:
                parts.append(tk.spelling or tk.text)
        s = "".join(parts)
        if (len(s) - len(s.rstrip("\\"))) % 2:
            self._warning("invalid string literal, ignoring final '\\'", like)
            s = s[:-1]
        return Token(STRING, '"' + s + '"', like.file, like.line, like.col, -1, like.space)

    # ------------------------------------------------------------ Built-in macros

    def _num(self, text: str, like: Token) -> list[Token]:
        return [Token(NUMBER, text, like.file, like.line, like.col)]

    def _str(self, text: str, like: Token) -> list[Token]:
        return [Token(STRING, text, like.file, like.line, like.col)]

    def _m_file(self, tok: Token, r: _Reader) -> list[Token]:
        return self._str('"' + _escape(self._current().name) + '"', tok)

    def _m_line(self, tok: Token, r: _Reader) -> list[Token]:
        return self._num(str(tok.line + tok.file.line_delta), tok)

    def _m_date(self, tok: Token, r: _Reader) -> list[Token]:
        return self._str(self.date_str, tok)

    def _m_time(self, tok: Token, r: _Reader) -> list[Token]:
        return self._str(self.time_str, tok)

    def _m_counter(self, tok: Token, r: _Reader) -> list[Token]:
        self.counter += 1
        return self._num(str(self.counter - 1), tok)

    def _m_include_level(self, tok: Token, r: _Reader) -> list[Token]:
        return self._num(str(max(len(self.sources) - 1, 0)), tok)

    def _m_base_file(self, tok: Token, r: _Reader) -> list[Token]:
        return self._str('"' + _escape(self.base_file) + '"', tok)

    def _m_file_name(self, tok: Token, r: _Reader) -> list[Token]:
        return self._str('"' + _escape(os.path.basename(self._current().name)) + '"', tok)

    def _m_timestamp(self, tok: Token, r: _Reader) -> list[Token]:
        f = self._current()
        try:
            mt = datetime.datetime.fromtimestamp(os.path.getmtime(f.path))
            s = f"{_DAYS[mt.weekday()]} {_MONTHS[mt.month - 1]} {mt.day:2d} {mt:%H:%M:%S} {mt.year}"
        except (OSError, ValueError, OverflowError):
            s = "??? ??? ?? ??:??:?? ????"
        return self._str(f'"{s}"', tok)

    def _current(self) -> _File:
        for s in reversed(self.sources):
            if not s.file.name.startswith("<"):
                return s.file
        return self.sources[-1].file if self.sources else _NOWHERE

    # ------------------------------------------------------------ Directives

    def _line_tokens(self, r: _Reader) -> list[Token]:
        """The rest of a directive line."""
        toks: list[Token] = []
        while not r.at_directive_line_end():
            toks.append(r.next())
        return toks

    def _directive(self, r: _Reader, hash_tok: Token) -> None:
        line = self._line_tokens(r)
        if not line:
            return  # the null directive
        name_tok = line[0]
        name = name_tok.text
        rest = line[1:]
        src = self.sources[-1]
        if name_tok.kind == NUMBER:
            self._linemarker(name_tok, rest, hash_tok, line)
            return
        handler = _HANDLERS.get(name) if name_tok.kind == IDENT else None
        if name in ("elifdef", "elifndef") and not self.elifdef:
            handler = None
        if handler is None:
            self._error(f"invalid preprocessing directive #{_clip(name)}", name_tok)
            return
        handler(self, src, r, hash_tok, name_tok, rest)

    def _extra(self, toks: list[Token], directive: str) -> None:
        if toks:
            self._warning(f"extra tokens at end of #{directive} directive", toks[0])

    def _d_define(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        if not rest:
            self._error("no macro name given in #define directive", name_tok)
            return
        nt = rest[0]
        if nt.kind != IDENT:
            self._error("macro names must be identifiers", nt)
            return
        name = nt.text
        if name == "defined":
            self._error(f'"{name}" cannot be used as a macro name', nt)
            return
        params: list[str] | None = None
        variadic = False
        i = 1
        if len(rest) > 1 and rest[1].text == "(" and not rest[1].space:
            params = []
            i = 2
            ok = False
            seen: set[str] = set()
            while i < len(rest):
                tk = rest[i]
                if tk.text == ")" and not params and not variadic:
                    ok = True
                    i += 1
                    break
                if tk.text == "...":
                    variadic = True
                    params.append("__VA_ARGS__")
                    i += 1
                elif tk.kind == IDENT:
                    if tk.text in seen:
                        self._error(f'duplicate macro parameter "{tk.text}"', tk)
                        return
                    if tk.text == "__VA_ARGS__":
                        self._error("__VA_ARGS__ can not be used as a parameter name", tk)
                        return
                    params.append(tk.text)
                    seen.add(tk.text)
                    i += 1
                    if i < len(rest) and rest[i].text == "...":
                        variadic = True  # GNU: named variable arguments
                        i += 1
                else:
                    self._error(f'expected parameter name, found "{tk.text}"', tk)
                    return
                if i < len(rest) and rest[i].text == ")":
                    ok = True
                    i += 1
                    break
                if variadic or i >= len(rest) or rest[i].text != ",":
                    found = rest[i].text if i < len(rest) else "end of line"
                    self._error(f"expected ',' or ')', found \"{found}\"", rest[i] if i < len(rest) else nt)
                    return
                i += 1
            if not ok:
                self._error("missing ')' in macro parameter list", nt)
                return
        elif len(rest) > 1 and not rest[1].space and self.std not in ("c89", "c94"):
            self._warning("ISO C99 requires whitespace after the macro name", rest[1])
        body = [tk.copy() for tk in rest[i:]]
        if body:
            body[0].space = False
            if body[0].text in ("##", "%:%:") or body[-1].text in ("##", "%:%:"):
                self._error("'##' cannot appear at either end of a macro expansion", body[0])
                return
            if params is not None:
                names = set(params)
                for j, tk in enumerate(body):
                    if tk.text in ("#", "%:") and (j + 1 >= len(body) or (
                            body[j + 1].text not in names and not (body[j + 1].text == "__VA_OPT__" and variadic))):
                        self._error("'#' is not followed by a macro parameter", tk)
                        return
            if variadic and not self._check_va_opt(body):
                return
        macro = Macro(name, params, variadic, body, nt.file.name, nt.line + nt.file.line_delta)
        old = self.macros.get(name)
        if old is not None and (old.builtin is not None or not old.same_as(macro)):
            self._warning(f'"{name}" redefined', nt)
        self.macros[name] = macro

    def _check_va_opt(self, body: list[Token]) -> bool:
        """Whether the uses of __VA_OPT__ in the body of a variadic macro are well-formed (else
        an error is reported, as GCC does when the macro is defined)."""
        j = 0
        while j < len(body):
            tk = body[j]
            j += 1
            if tk.text != "__VA_OPT__":
                continue
            if j >= len(body) or body[j].text != "(":
                if j >= len(body):
                    self._error("unterminated __VA_OPT__", tk)
                else:
                    self._error("__VA_OPT__ must be followed by an open parenthesis", body[j])
                return False
            start = j + 1
            depth = 0
            while j < len(body):
                x = body[j]
                if x.text == "(":
                    depth += 1
                elif x.text == ")":
                    depth -= 1
                    if depth == 0:
                        break
                elif x.text == "__VA_OPT__":
                    self._error("__VA_OPT__ may not appear in a __VA_OPT__", x)
                    return False
                j += 1
            if j >= len(body):
                self._error("unterminated __VA_OPT__", tk)
                return False
            inner = body[start:j]
            for edge in (inner[:1] + inner[-1:]):
                if edge.text in ("##", "%:%:"):
                    self._error("'##' cannot appear at either end of __VA_OPT__", edge)
                    return False
            j += 1
        return True

    def _d_undef(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        if not rest or rest[0].kind != IDENT:
            self._error("macro names must be identifiers", rest[0] if rest else name_tok)
            return
        name = rest[0].text
        if name == "defined":
            self._error('"defined" cannot be used as a macro name', rest[0])
            return
        m = self.macros.pop(name, None)
        if m is not None and m.builtin is not None:
            self._warning(f'undefining "{name}"', rest[0])
        self._extra(rest[1:], "undef")

    def _header_name(self, toks: list[Token], directive: Token) -> tuple[str, bool, list[Token]] | None:
        """The header name at the start of toks: (name, quoted, tokens after it); macros expanded
        if it is neither "..." nor <...>."""
        if not toks:
            self._error(f'#{directive.text} expects "FILENAME" or <FILENAME>', directive)
            return None
        first = toks[0]
        if first.kind == STRING and first.text.startswith('"'):
            return first.text[1:-1], True, toks[1:]
        if first.text == "<":
            if first.off >= 0 and not first.from_macro:
                text = first.file.text
                nl = text.find("\n", first.off)
                end = text.find(">", first.off + 1, nl if nl >= 0 else len(text))
                if end < 0:
                    # Not a header name: the tokens are macro-expanded (`#include <stddef.h` with h -> h>)
                    exp = [tk.copy() for tk in self._expand_list(toks)]
                    for tk in exp:
                        tk.from_macro = True
                    return self._header_name(exp, directive) if exp and exp[0].text == "<" else None
                after = [tk for tk in toks[1:] if tk.off > end or tk.file is not first.file]
                return text[first.off + 1:end], False, after
            parts: list[str] = []
            for i, tk in enumerate(toks[1:], 1):
                if tk.text == ">":
                    return "".join(parts), False, toks[i + 1:]
                self._charge_text(len(tk.text) + 1)
                parts.append((" " if tk.space and parts else "") + tk.text)
            self._error("missing terminating > character", first)
            return None
        if any(tk.kind == IDENT for tk in toks[:1]):
            exp = [tk.copy() for tk in self._expand_list(toks)]
            if exp and (exp[0].kind == STRING or exp[0].text == "<"):
                for tk in exp:
                    tk.off = -1
                    tk.from_macro = True
                return self._header_name(exp, directive)
        self._error(f'#{directive.text} expects "FILENAME" or <FILENAME>', first)
        return None

    def _d_include(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        d = name_tok.text
        hn = self._header_name(rest, name_tok)
        if hn is None:
            return
        name, quoted, after = hn
        self._extra(after, d)
        if not name:
            self._error(f"empty filename in #{d}", name_tok)
            return
        found = self._find(name, quoted, d == "include_next")
        if found is None:
            self._not_found(name, rest[0])
        path, index, system = found
        key = self._identity(path)
        if key in self.once:
            return
        if d == "import":
            self.once.add(key)
            if key in self.entered:
                return
        self.entered.add(key)
        f = self._file(path, system=system or src.file.system and index < 0)
        if f.guard is not None and f.guard in self.macros:
            return
        if path not in self.included:
            self.included.add(path)
            self.includes.append(path)
        self._enter(_Source(f, index), " 1")

    def _d_embed(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        hn = self._header_name(rest, name_tok)
        if hn is None:
            return
        name, quoted, after = hn
        params = self._embed_params(after, name_tok)
        if params is None:
            return
        found = self._find(name, quoted, False, self._embed_chain())
        if found is None:
            self._not_found(name, rest[0])
        data = self._embed_data(found[0], params, name_tok)
        out: list[Token] = []
        like = name_tok

        def token(kind: int, text: str) -> None:
            out.append(Token(kind, text, like.file, like.line, like.col))

        if data:
            out += [tk.copy() for tk in params.get("prefix", [])]
            if len(data) <= 32:
                self._embed_tokens(data, like, out)
            else:
                # The first and the last byte are tokens; the bytes between them, each after a comma,
                # are a few with the text the output takes (split again in macro arguments)
                token(NUMBER, _BYTE[data[0]])
                for i in range(1, len(data) - 1, 1 << 16):
                    token(BYTES, "," + ",".join([_BYTE[b] for b in data[i:min(i + (1 << 16), len(data) - 1)]]))
                token(PUNCT, ",")
                token(NUMBER, _BYTE[data[-1]])
            out += [tk.copy() for tk in params.get("suffix", [])]
        else:
            out += [tk.copy() for tk in params.get("if_empty", [])]
        for tk in out:
            tk.from_macro = True
            tk.bol = False
        r.push(out)

    @staticmethod
    def _embed_tokens(data: abc.Iterable[int], like: Token, out: list[Token]) -> None:
        """Add the numbers of data, with commas between them, to out."""
        for i, b in enumerate(data):
            if i:
                out.append(Token(PUNCT, ",", like.file, like.line, like.col, from_macro=True))
            out.append(Token(NUMBER, _BYTE[b], like.file, like.line, like.col, from_macro=True))

    def _split_bytes(self, tok: Token) -> list[Token]:
        """A BYTES token of an #embed as tokens: `,1,2` is `,` `1` `,` `2`."""
        self._charge(2 * tok.text.count(","))
        out = [Token(PUNCT, ",", tok.file, tok.line, tok.col, from_macro=True)]
        self._embed_tokens([int(x) for x in tok.text[1:].split(",")], tok, out)
        return out

    def _embed_data(self, path: str, params: dict[str, list[Token]], at: Token, probe: bool = False) -> bytes:
        """The bytes an #embed takes (probe: only the first, for __has_embed)."""
        offset, limit = 0, sys.maxsize
        for name in ("offset", "limit"):
            if name in params:
                v, unsigned = self._eval_tokens(params[name], at)
                if v < 0 and not unsigned:
                    self._error("negative embed parameter operand", at)
                    return b""
                v = min(v & _MASK, sys.maxsize)
                if name == "offset":
                    offset = v
                else:
                    limit = v
        if probe:
            return self._read_embed(path, offset, min(limit, 1))
        room = self.max_embed - self.n_embed
        data = self._read_embed(path, offset, min(limit, room + 1) if room < sys.maxsize else limit)
        if len(data) > room:
            self._over("#embed takes too many bytes", self.max_embed, "embed_bytes")
        self.n_embed += len(data)
        return data

    def _embed_chain(self) -> list[tuple[str, bool]]:
        return [(d, False) for d in self.embed_dirs] + self._search_chain()

    def _embed_params(self, toks: list[Token], at: Token) -> dict[str, list[Token]] | None:
        params: dict[str, list[Token]] = {}
        i = 0
        names = {"limit": "limit", "__limit__": "limit", "prefix": "prefix", "__prefix__": "prefix",
                 "suffix": "suffix", "__suffix__": "suffix", "if_empty": "if_empty",
                 "__if_empty__": "if_empty"}
        while i < len(toks):
            tk = toks[i]
            if tk.kind != IDENT:
                self._error(f'expected a parameter name, found "{tk.text}"', tk)
                return None
            pname = tk.text
            if i + 2 < len(toks) and toks[i + 1].text == "::":
                pname = tk.text.strip("_") + "::" + toks[i + 2].text.strip("_")
                i += 2
            elif i + 3 < len(toks) and toks[i + 1].text == ":" and toks[i + 2].text == ":":
                pname = tk.text.strip("_") + "::" + toks[i + 3].text.strip("_")
                i += 3
            i += 1
            key = names.get(pname) or {"gnu::offset": "offset"}.get(pname)
            if key is None:
                self._error(f'unknown embed parameter "{pname}"', tk)
                return None
            arg: list[Token] = []
            if i < len(toks) and toks[i].text == "(":
                depth = 0
                i += 1
                while i < len(toks):
                    x = toks[i]
                    if x.text == "(":
                        depth += 1
                    elif x.text == ")":
                        if depth == 0:
                            break
                        depth -= 1
                    arg.append(x)
                    i += 1
                if i >= len(toks):
                    self._error("missing ')' after embed parameter", tk)
                    return None
                i += 1
            elif key in ("limit", "offset"):
                self._error(f'"{pname}" requires a parenthesized argument', tk)
                return None
            params[key] = [x.copy() for x in arg]
        return params

    def _cond_value(self, kind: str, rest: list[Token], name_tok: Token) -> bool:
        if kind in ("if", "elif"):
            if not rest:
                self._error(f"#{kind} with no expression", name_tok)
                return False
            v, _ = self._eval_tokens(rest, name_tok)
            return v != 0
        if not rest or rest[0].kind != IDENT:
            self._error(f"no macro name given in #{kind} directive", rest[0] if rest else name_tok)
            return False
        self._extra(rest[1:], kind)
        defined = self._is_defined(rest[0].text)
        return defined if kind in ("ifdef", "elifdef") else not defined

    def _is_defined(self, name: str) -> bool:
        return name in self.macros

    def _d_if(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        v = self._cond_value(name_tok.text, rest, name_tok)
        cond = _Cond(name_tok, v)
        src.conds.append(cond)
        if not v:
            self._skip_group(src, r, cond)

    def _d_else(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        """#elif, #elifdef, #elifndef or #else after a group that was taken."""
        if not src.conds:
            self._error(f"#{name_tok.text} without #if", name_tok)
            return
        cond = src.conds[-1]
        if cond.else_seen:
            self._error(f"#{name_tok.text} after #else", name_tok)
        if name_tok.text == "else":
            cond.else_seen = True
            self._extra(rest, "else")
        self._skip_group(src, r, cond)

    def _d_endif(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        if not src.conds:
            self._error("#endif without #if", name_tok)
            return
        src.conds.pop()
        self._extra(rest, "endif")

    def _skip_group(self, src: _Source, r: _Reader, cond: _Cond) -> None:
        """Skip groups until one is taken or the #endif of cond."""
        toks = r.tokens
        r.pushed.clear()
        i = r.i
        depth = 0
        while True:
            tk = toks[i]
            if tk.kind == EOF:
                r.i = i
                return
            i += 1
            if not (tk.bol and tk.text in ("#", "%:")):
                continue
            nt = toks[i]
            if nt.bol:
                continue
            name = nt.text
            if name in _DIRECTIVES_IF:
                depth += 1
                continue
            if name == "endif":
                if depth:
                    depth -= 1
                    continue
                r.i = i
                self._d_endif(src, r, tk, r.next(), self._line_tokens(r))
                return
            if depth or name not in _DIRECTIVES_ELSE or (name in ("elifdef", "elifndef") and not self.elifdef):
                continue
            r.i = i + 1
            rest = self._line_tokens(r)
            i = r.i
            if cond.else_seen:
                self._error(f"#{name} after #else", nt)
            if name == "else":
                cond.else_seen = True
                self._extra(rest, "else")
                if not cond.taken:
                    cond.taken = True
                    return
            elif not cond.taken and self._cond_value(name, rest, nt):
                cond.taken = True
                return

    def _d_line(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        toks = self._expand_list(rest)
        if not toks or toks[0].kind != NUMBER or not _DIGITS.fullmatch(toks[0].text):
            self._error(f'"{_clip(toks[0].text) if toks else ""}" after #line is not a positive integer', toks[0] if toks else name_tok)
            return
        self._set_line(rest[-1] if rest else name_tok, self._line_number(toks[0]), toks[1:], "line")

    def _linemarker(self, num: Token, rest: list[Token], h: Token, line: list[Token]) -> None:
        if not _DIGITS.fullmatch(num.text):
            self._error(f'"{_clip(num.text)}" after # is not a positive integer', num)
            return
        flags = [tk.text for tk in rest[1:]]
        f = num.file
        # (Flag 3, a system header, is not followed: it would let a source hide its pedantic errors.
        # Text that is preprocessed already is parsed with preprocess=False, which trusts the flags)
        names = self.marker_names.setdefault(id(f), [])
        if "1" in flags:
            names.append(f.name)
        elif "2" in flags and names and self.line_directives:
            f.name = names.pop()
        if rest and rest[0].text == '""':
            rest = []
        self._set_line(line[-1], self._line_number(num), rest[:1], None)

    def _line_number(self, tok: Token) -> int:
        """The number of a #line, modulo 2**32 as in GCC."""
        n = _decimal(tok.text)
        if n >> 32 or len(tok.text.lstrip("0")) > 10:
            self._warning("line number out of range", tok)
        return n & 0xFFFFFFFF

    def _set_line(self, last: Token, n: int, rest: list[Token], directive: str | None) -> None:
        """#line n: the line after the directive (whose last token is last) is line n."""
        f = last.file
        name = f.name
        if rest:
            if len(rest[0].text) > _MAX_FILE_NAME:
                self._error("the file name is too long", rest[0])
            elif rest[0].kind == STRING and rest[0].text.startswith('"'):
                name = _unescape(rest[0].text[1:-1])
            else:
                self._error(f'invalid filename "{_clip(rest[0].text)}"', rest[0])
            if directive:
                self._extra(rest[1:], directive)
        if self.line_directives:
            f.name = name
            f.line_delta = n - (last.line + 1)

    def _raw_rest(self, name_tok: Token) -> str:
        """The source text of a directive after its name (for #error, #warning)."""
        f = name_tok.file
        if name_tok.off < 0:
            return ""
        start = name_tok.off + len(name_tok.text)
        end = f.text.find("\n", start)
        return f.text[start:end if end >= 0 else len(f.text)].strip()

    def _d_error(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        msg = f"#{name_tok.text} {self._raw_rest(name_tok)}".rstrip()
        self._diag("error" if name_tok.text == "error" else "warning", msg, name_tok)

    def _d_pragma(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        self._pragma(rest, name_tok, h, src)

    def _pragma(self, rest: list[Token], name_tok: Token, at: Token, src: _Source) -> None:
        words = [tk.text for tk in rest[:3]]
        if words[:1] == ["once"]:
            f = src.file
            self.once.add(self._identity(f.path))
            return
        if words[:2] == ["GCC", "system_header"]:
            f = src.file
            if len(self.sources) == 1:
                self._warning("#pragma system_header ignored outside include file", rest[1])
                return
            if not f.system and not self.line_comments and src.reader.file is f:
                # The rest of the file may have // comments
                r = src.reader
                nxt = r.tokens[r.i]
                if nxt.kind != EOF:
                    r.tokens = f.tokens = r.tokens[:r.i] + self._lex(f.text, f, f.cuts, nxt.off, nxt.line, True)
            f.system = True
            self.cur_file = None
            self.marker_flag = ""
            return
        if words[:2] == ["GCC", "poison"]:
            for tk in rest[2:]:
                if tk.kind != IDENT:
                    self._error("invalid #pragma GCC poison directive", tk)
                    return
                self.poisoned.add(tk.text)
            return
        if words[:2] in (["GCC", "warning"], ["GCC", "error"]) and len(rest) > 2:
            self._charge_text(sum(len(tk.text) for tk in rest))
            msg = "".join(_unescape(tk.text[1:-1]) for tk in rest[2:] if tk.kind == STRING) or words[2]
            self._diag(words[1], msg, rest[1])
            return
        if words[:1] in (["push_macro"], ["pop_macro"]) and len(rest) >= 4 and rest[2].kind == STRING:
            name = _unescape(rest[2].text[1:-1])
            if words[0] == "push_macro":
                self.pushed_macros.setdefault(name, []).append(self.macros.get(name))
            else:
                stack = self.pushed_macros.get(name)
                if stack:
                    m = stack.pop()
                    if m is None:
                        self.macros.pop(name, None)
                    else:
                        self.macros[name] = m
            return
        if words[:2] == ["GCC", "dependency"]:
            if len(rest) < 3 or (rest[2].kind != STRING and rest[2].text != "<"):
                # GCC points after the pragma's last token (of a #pragma line)
                last = rest[-1]
                where = at if last.from_macro or at is name_tok else Token(
                    OTHER, "", last.file, last.line, last.col + len(last.text))
                self._error('#pragma dependency expects "FILENAME" or <FILENAME>', where)
            return
        self._charge_text(sum(len(tk.text) + 1 for tk in rest))
        text = "#pragma " + "".join((" " if i and tk.space else "") + self._cooked(tk) for i, tk in enumerate(rest))
        self._emit(Token(LINE, text.rstrip(), name_tok.file, name_tok.line, 1))

    def _cooked(self, tk: Token) -> str:
        """The text of a token for a line of its own: with cook_raw_strings, a raw string literal must
        not put lines of its own into the output (`# 1 "x.h" 3` would be read as a linemarker)."""
        if self.cook_raw_strings and tk.kind == STRING and tk.text[tk.text.index('"') - 1] == "R":
            return _cook_raw(tk.text)
        return tk.text

    def _pragma_operator(self, r: _Reader, tok: Token) -> bool:
        """`_Pragma ( string-literal )`: run as #pragma (the operand is macro-expanded)."""
        toks: list[Token] = []
        self.nesting += 1
        while True:
            x = r.next()
            if x.kind == EOF:
                r.push([x])
                break
            if x.bol and r.file is not None and x.text in ("#", "%:") and not x.from_macro:
                self._directive(r, x)
                continue
            if x.kind == IDENT and self._expand(r, x):
                continue
            toks.append(x)
            if len(toks) == 3 or x.text != "(" and len(toks) == 1:
                break
        self.nesting -= 1
        if len(toks) == 3 and toks[0].text == "(" and toks[1].kind == STRING and toks[2].text == ")":
            s = toks[1].text
            self._charge_text(len(s))
            q = s.index('"')
            if q and s[q - 1] == "R":  # a raw string: its text as it is, on one line
                s = s[s.index("(") + 1:s.rindex(")")].replace("\n", " ")
            else:
                s = s[q + 1:-1].replace('\\"', '"').replace("\\\\", "\\")
            rest = self._lex_text(s, tok)
            for x in rest:
                if x.kind == IDENT and x.text in self.poisoned:
                    self._error(f'attempt to use poisoned "{x.text}"', tok)
            self._pragma(rest, tok, tok, self.sources[-1])
            return True
        r.push(toks)
        self._error("_Pragma takes a parenthesized string literal", tok)
        return True

    def _d_ident(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        if not rest or rest[0].kind != STRING:
            self._error(f"invalid #{name_tok.text} directive", name_tok)
            return
        self._extra(rest[1:], name_tok.text)
        self._emit(Token(LINE, f"#ident {self._cooked(rest[0])}", name_tok.file, name_tok.line, 1))

    def _assertion(self, toks: list[Token], at: Token) -> tuple[str, str | None] | None:
        if not toks or toks[0].kind != IDENT:
            self._error("assertion without predicate", at)
            return None
        pred = toks[0].text
        if len(toks) == 1:
            return pred, None
        if toks[1].text != "(":
            self._error("missing '(' after predicate", toks[1])
            return None
        depth = 0
        for j in range(1, len(toks)):
            if toks[j].text == "(":
                depth += 1
            elif toks[j].text == ")":
                depth -= 1
                if depth == 0:
                    if j == 2:
                        self._error("predicate's answer is empty", toks[j])
                        return None
                    self._extra(toks[j + 1:], "assert")
                    return pred, self._join(toks[2:j], " ")
        self._error("missing ')' to complete answer", toks[-1])
        return None

    def _d_assert(self, src: _Source, r: _Reader, h: Token, name_tok: Token, rest: list[Token]) -> None:
        a = self._assertion(rest, name_tok)
        if a is None:
            return
        pred, answer = a
        if name_tok.text == "assert":
            if answer is None:
                self._error("missing '(' after predicate", name_tok)
                return
            self.assertions.setdefault(pred, set()).add(answer)
        elif answer is None:
            self.assertions.pop(pred, None)
        else:
            self.assertions.get(pred, set()).discard(answer)

    # ------------------------------------------------------------ #if expressions

    def _eval_tokens(self, toks: list[Token], at: Token) -> tuple[int, bool]:
        """Evaluate a #if expression: (value, unsigned)."""
        toks = self._expand_if(toks, at)
        self._charge_text(sum(len(tk.text) + 1 for tk in toks))
        parts: list[str] = []
        shown: list[str] = []  # for messages
        for tk in toks:
            text = tk.text
            if tk.kind == IDENT:
                text = "1" if text == "true" and self.std == "c23" else "0"
            shown.append(text)
            if not text.isascii():
                # The parser sees ASCII: anything else is an error, but in a character constant
                if tk.kind == CHAR:
                    text = _ascii_char(text)
                elif tk.kind == NUMBER:
                    self._error(f'#{at.text}: invalid integer constant "{_clip(text)}" in #if', at)
                    return 0, False
                else:
                    text = '""' if tk.kind == STRING else "@"
            parts.append(text)
        source = " ".join(parts)
        try:
            e = c_pp.parse_if_expression(source, max_errors=1, max_depth=AST_DEPTH)
        except c_pp.ParseError as err:
            self._error(f"#{at.text}: {err.message} in `{_clip(' '.join(shown))}`", at)
            return 0, False
        try:
            return _Eval(self, at).eval(e)
        except _EvalError as err:
            self._error(f"#{at.text}: {err}", at)
            return 0, False

    def _expand_if(self, toks: list[Token], at: Token) -> list[Token]:
        """Macro-expand a #if line, evaluating defined, __has_include, ... on the way."""
        outer = self.in_if  # (of the parameters of __has_embed)
        self.in_if = True
        try:
            return self._expand_if_line(toks, at)
        finally:
            self.in_if = outer

    def _expand_if_line(self, toks: list[Token], at: Token) -> list[Token]:
        eof = Token(EOF, "", at.file, at.line, 0)
        r = _Reader(toks + [eof], None)
        out: list[Token] = []
        while True:
            tok = r.next()
            if tok.kind == EOF:
                return out
            if tok.kind == IDENT:
                name = tok.text
                if name == "defined":
                    out.append(self._defined(r, tok))
                    continue
                if self._expand(r, tok):
                    continue
            elif tok.text in ("#", "%:") and r.peek().kind == IDENT:
                # GNU assertion: #machine(x86_64)
                pred = r.next()
                answer: list[Token] = []
                if r.peek().text == "(":
                    r.next()
                    while r.peek().kind != EOF and r.peek().text != ")":
                        answer.append(r.next())
                    r.next()
                    ok = self._join(answer, " ") in self.assertions.get(pred.text, set())
                else:
                    ok = bool(self.assertions.get(pred.text))
                out.append(Token(NUMBER, "1" if ok else "0", tok.file, tok.line, tok.col))
                continue
            out.append(tok)

    def _defined(self, r: _Reader, tok: Token) -> Token:
        nxt = r.next()
        paren = nxt.text == "("
        if paren:
            nxt = r.next()
        if nxt.kind != IDENT:
            self._error('operator "defined" requires an identifier', nxt if nxt.kind != EOF else tok)
            r.push([nxt])
            return Token(NUMBER, "0", tok.file, tok.line, tok.col)
        if paren:
            close = r.next()
            if close.text != ")":
                self._error("missing ')' after \"defined\"", close if close.kind != EOF else tok)
                r.push([close])
        return Token(NUMBER, "1" if self._is_defined(nxt.text) else "0", tok.file, tok.line, tok.col)

    def _has(self, tok: Token, r: _Reader) -> list[Token] | None:
        """__has_include (...), __has_attribute (...), ...: their value."""
        op = tok.text
        if op in ("__has_include", "__has_include_next", "__has_embed") and not self.in_if:
            self._error(f'"{op}" used outside of preprocessing directive', tok)
            return None
        if r.peek().text != "(":
            self._error(f'missing \'(\' after "{op}"', tok)
            return [Token(NUMBER, "0", tok.file, tok.line, tok.col)]
        r.next()
        arg: list[Token] = []
        depth = 0
        while True:
            x = r.next()
            if x.kind == EOF:
                self._error(f"missing ')' after \"{op}\" operand", tok)
                r.push([x])
                break
            if x.text == "(":
                depth += 1
            elif x.text == ")":
                if depth == 0:
                    break
                depth -= 1
            arg.append(x)
        value = 0
        if op in ("__has_include", "__has_include_next", "__has_embed"):
            hn = self._header_name(arg, tok)
            if hn is not None:
                name, quoted, after = hn
                if op == "__has_embed":
                    params = self._embed_params(after, tok)
                    found = self._find(name, quoted, False, self._embed_chain())
                    if found is None or params is None:
                        value = 0
                    else:
                        data = self._embed_data(found[0], params, tok, probe=True)
                        value = 1 if data else 2
                else:
                    value = 1 if self._find(name, quoted, op == "__has_include_next") is not None else 0
        else:
            name = self._join(self._expand_list(arg))
            if op == "__has_c_attribute":
                if "::" in name:
                    ns, _, a = name.partition("::")
                    value = 1 if ns.strip("_") == "gnu" and a.strip("_") in _GNU_ATTRIBUTES else 0
                else:
                    value = _C_ATTRIBUTES.get(name, 0)
            elif op in ("__has_attribute", "__has_cpp_attribute"):
                ns, _, bare = name.rpartition("::")
                bare = bare[2:-2] if bare.startswith("__") and bare.endswith("__") else bare
                if not ns and bare in _C_ATTRIBUTES:
                    value = _C_ATTRIBUTES[bare]
                elif ns.strip("_") in ("", "gnu"):
                    value = 1 if bare in _GNU_ATTRIBUTES else 0
            elif op == "__has_builtin":
                value = 1 if _is_builtin(name) else 0
            else:
                value = 1 if name in _FEATURES else 0
        return [Token(NUMBER, str(value), tok.file, tok.line, tok.col)]


_NOWHERE = _File("<unknown>", "<unknown>")
_NOWHERE.tokens = []


_UCN_ANY = re.compile(r"\\u([0-9a-fA-F]{4})|\\U([0-9a-fA-F]{8})|\\u\{([0-9a-fA-F]+)\}|\\N\{([^}]*)\}")


def _decode_ucns(ident: str) -> str:
    def char(m: re.Match[str]) -> str:
        if m.group(4) is not None:
            return _named_char(m.group(4)) or m.group()
        return chr(int(m.group(1) or m.group(2) or m.group(3), 16))

    try:
        return _UCN_ANY.sub(char, ident)
    except (ValueError, OverflowError):
        return ident


def _named_char(name: str) -> str | None:
    """The character of a Unicode name (not a sequence of several, which Python also looks up)."""
    try:
        ch = unicodedata.lookup(name)
    except KeyError:
        return None
    return ch if len(ch) == 1 else None


def _clip(text: str) -> str:
    """text for a message, not too long."""
    return text if len(text) <= 200 else text[:150] + " ... " + text[-40:]


# The numbers #embed gives
_BYTE = [str(i) for i in range(256)]
_DIGITS = re.compile("[0-9]+")
# Longest file name of a #line (PATH_MAX): it is in every message and linemarker
_MAX_FILE_NAME = 4096
# Macro arguments being expanded inside each other; each takes up to 5 Python frames
_MAX_ARGUMENT_NESTING = 400
_RECURSION_LIMIT = 10_000
# Hide sets above this count as tokens, by their size
_LARGE_SET = 1 << 1024


def _decimal(digits: str) -> int:
    """A decimal number modulo a power of 2 up to 2**64, and still over it if it was, in linear time (Python
    refuses to convert thousands of digits)."""
    digits = digits.lstrip("0")
    if len(digits) <= 64:
        return int(digits or "0")
    return int(digits[-64:]) + 10 ** 64  # 2**64 divides 10**64


def _ascii_char(text: str) -> str:
    """A character constant in ASCII, with the same value: characters as UCNs, and bytes that are not
    UTF-8 (lone surrogates of surrogateescape) as octal escapes."""
    def escape(m: re.Match[str]) -> str:
        c = ord(m.group()[-1])
        if c < 0x80:
            return m.group()
        # (A backslash before it goes: GCC takes an unknown escape as the character)
        return f"\\{c - 0xDC00:03o}" if 0xDC80 <= c <= 0xDCFF else f"\\U{c:08x}"

    return re.sub(r"\\.|[^\x00-\x7f]", escape, text, flags=re.S)


def _escape(s: str) -> str:
    # (A line break could only be in a file name given to the API: it must not end a linemarker)
    return s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\012")


def _unescape(s: str) -> str:
    return re.sub(r"\\(.)", r"\1", s)


_DirectiveHandler = abc.Callable[[Preprocessor, _Source, _Reader, Token, Token, list[Token]], None]
_HANDLERS: dict[str, _DirectiveHandler] = {
    "define": Preprocessor._d_define,
    "undef": Preprocessor._d_undef,
    "include": Preprocessor._d_include,
    "include_next": Preprocessor._d_include,
    "import": Preprocessor._d_include,
    "embed": Preprocessor._d_embed,
    "if": Preprocessor._d_if,
    "ifdef": Preprocessor._d_if,
    "ifndef": Preprocessor._d_if,
    "elif": Preprocessor._d_else,
    "elifdef": Preprocessor._d_else,
    "elifndef": Preprocessor._d_else,
    "else": Preprocessor._d_else,
    "endif": Preprocessor._d_endif,
    "line": Preprocessor._d_line,
    "error": Preprocessor._d_error,
    "warning": Preprocessor._d_error,
    "pragma": Preprocessor._d_pragma,
    "ident": Preprocessor._d_ident,
    "sccs": Preprocessor._d_ident,
    "assert": Preprocessor._d_assert,
    "unassert": Preprocessor._d_assert,
}


# ---------------------------------------------------------------- Evaluation

_MASK = (1 << 64) - 1
_INT_RE = re.compile(r"(0[xX][0-9a-fA-F]+|0[bB][01]+|[0-9]+)((?:[uU](?:ll|LL|l|L|wb|WB|z|Z)?|(?:ll|LL|l|L|wb|WB|z|Z)[uU]?)?)")
_ESCAPES = {"n": 10, "t": 9, "r": 13, "a": 7, "b": 8, "f": 12, "v": 11, "e": 27, "E": 27,
            "\\": 92, "'": 39, '"': 34, "?": 63}


class _EvalError(Exception):
    pass


def _wrap(v: int, unsigned: bool) -> int:
    v &= _MASK
    if not unsigned and v >> 63:
        v -= 1 << 64
    return v


class _Eval:
    def __init__(self, pp: Preprocessor, at: Token) -> None:
        self.pp = pp
        self.at = at

    def eval(self, e: c_pp.PExpr) -> tuple[int, bool]:
        """The value of an expression: (value, unsigned). Without recursion: a source can nest
        expressions as deep as it is long."""
        # What to do next, last first: (step, expression, live). Step 0 evaluates an expression, 1
        # combines the values of its operands, 2 goes on after the first operand of `&&`, `||`, `?:`.
        # live: whether it is evaluated (`0 && 1 / 0` is not an error)
        todo: list[tuple[int, c_pp.PExpr, bool]] = [(0, e, True)]
        values: list[tuple[int, bool]] = []
        while todo:
            step, e, live = todo.pop()
            if step == 0:
                if isinstance(e, c_pp.Number):
                    values.append(self.number(e._0))
                elif isinstance(e, c_pp.CharLit):
                    values.append(self.char(e._0))
                elif isinstance(e, c_pp.Name):
                    values.append((0, False))
                elif isinstance(e, c_pp.Defined):
                    values.append((int(self.pp._is_defined(e._0)), False))
                elif isinstance(e, c_pp.Unary):
                    todo += [(1, e, live), (0, e._1, live)]
                elif isinstance(e, c_pp.Binary):
                    if e._0 in ("&&", "||"):
                        todo += [(2, e, live), (0, e._1, live)]
                    else:
                        todo += [(1, e, live), (0, e._2, live), (0, e._1, live)]
                elif isinstance(e, c_pp.Cond):
                    todo += [(2, e, live), (0, e._0, live)]
                elif isinstance(e, c_pp.MacroCall):
                    raise _EvalError('missing binary operator before token "("')
                else:
                    raise _EvalError("invalid token in preprocessor expression")
            elif step == 2:
                v = values[-1][0]
                if isinstance(e, c_pp.Binary):
                    todo += [(1, e, live), (0, e._2, live and (v != 0) == (e._0 == "&&"))]
                else:
                    assert isinstance(e, c_pp.Cond)
                    todo += [(1, e, live), (0, e._2, live and v == 0), (0, e._1, live and v != 0)]
            elif isinstance(e, c_pp.Unary):
                v, u = values.pop()
                if e._0 == "!":
                    values.append((int(v == 0), False))
                elif e._0 == "~":
                    values.append((_wrap(~v, u), u))
                elif e._0 == "-":
                    values.append((_wrap(-v, u), u))
                else:
                    values.append((v, u))
            elif isinstance(e, c_pp.Binary):
                rhs = values.pop()
                values.append(self.binary(e._0, values.pop(), rhs, live))
            else:
                b, ub = values.pop()
                a, ua = values.pop()
                c, _ = values.pop()
                u = ua or ub
                values.append((_wrap(a if c else b, u), u))
        return values.pop()

    @staticmethod
    def binary(op: str, lhs: tuple[int, bool], rhs: tuple[int, bool], live: bool) -> tuple[int, bool]:
        a, ua = lhs
        b, ub = rhs
        if op == "&&":
            return int(a != 0 and b != 0), False
        if op == "||":
            return int(a != 0 or b != 0), False
        if op == ",":
            return b, ub
        if op in ("<<", ">>"):
            u = ua
            n = b
            if ub:
                n = b & _MASK
            if op == ">>":
                n = -n
            if n >= 0:
                return (_wrap(a << n, u) if n < 64 else 0), u
            n = -n
            if u:
                return ((a & _MASK) >> n if n < 64 else 0), u
            return (a >> n if n < 64 else (-1 if a < 0 else 0)), u
        u = ua or ub
        if u:
            a &= _MASK
            b &= _MASK
        if op in ("<", ">", "<=", ">=", "==", "!="):
            res = {"<": a < b, ">": a > b, "<=": a <= b, ">=": a >= b, "==": a == b, "!=": a != b}[op]
            return int(res), False
        if op == "+":
            return _wrap(a + b, u), u
        if op == "-":
            return _wrap(a - b, u), u
        if op == "*":
            return _wrap(a * b, u), u
        if op in ("/", "%"):
            if b == 0:
                if live:
                    raise _EvalError("division by zero in #if")
                return 0, u
            q = abs(a) // abs(b)
            if (a < 0) != (b < 0):
                q = -q
            return (_wrap(q, u) if op == "/" else _wrap(a - q * b, u)), u
        if op == "&":
            return _wrap(a & b, u), u
        if op == "|":
            return _wrap(a | b, u), u
        if op == "^":
            return _wrap(a ^ b, u), u
        raise _EvalError(f"unknown operator {op}")

    def number(self, text: str) -> tuple[int, bool]:
        s = text.replace("'", "")
        m = _INT_RE.fullmatch(s)
        if m is None:
            if re.fullmatch(r"[0-9.]+([eE][-+]?[0-9]+)?[fFlL]?|0[xX][0-9a-fA-F.]+[pP][-+]?[0-9]+[fFlL]?", s):
                raise _EvalError("floating constant in preprocessor expression")
            raise _EvalError(f'invalid integer constant "{_clip(text)}" in #if')
        digits, suffix = m.group(1), m.group(2)
        if digits[:2] in ("0x", "0X"):
            v = int(digits[2:], 16)
        elif digits[:2] in ("0b", "0B"):
            v = int(digits[2:], 2)
        elif len(digits) > 1 and digits[0] == "0":
            if not all(ch in "01234567" for ch in digits):
                raise _EvalError(f'invalid digit in octal constant "{_clip(text)}"')
            v = int(digits, 8)
        else:
            v = _decimal(digits)
        if v > _MASK:
            self.pp._warning("integer constant is too large for its type", self.at)
            v &= _MASK
        unsigned = "u" in suffix.lower() or v >> 63 == 1
        return _wrap(v, unsigned), unsigned

    def universal(self, values: list[int], cp: int, written: str, prefix: str) -> None:
        """Add the character cp (written as a UCN) to the values of a character constant."""
        if cp > 0x7FFFFFFF or 0xD800 <= cp <= 0xDFFF or cp > 0x10FFFF and prefix in ("u", "u8"):
            raise _EvalError(f"{_clip(written)} is not a valid universal character")
        if cp > 0x10FFFF:
            self.pp._warning(f"{_clip(written)} is outside the UCS codespace", self.at)
        if cp > 0x10FFFF and prefix == "":
            # As the first UTF-8 (RFC 2279), of which the value has the last four bytes
            values.extend([0x80 | cp >> 18 & 0x3F if cp > 0x1FFFFF else 0xF0 | cp >> 18,
                           *(0x80 | cp >> n & 0x3F for n in (12, 6, 0))])
        elif prefix == "":
            values.extend(chr(cp).encode("utf-8"))
        else:
            values.append(cp)

    def char(self, text: str) -> tuple[int, bool]:
        prefix = text[:text.index("'")]
        body = text[len(prefix) + 1:-1]
        values: list[int] = []
        i = 0
        while i < len(body):
            ch = body[i]
            if ch != "\\":
                values.append(ord(ch))  # ASCII (see _ascii_char)
                i += 1
                continue
            i += 1
            e = body[i] if i < len(body) else ""
            if e in "01234567" and e:
                j = i
                while j < len(body) and j < i + 3 and body[j] in "01234567":
                    j += 1
                values.append(int(body[i:j], 8))
                i = j
            elif e in ("x", "o", "u", "N") and body[i + 1:i + 2] == "{":
                # Delimited escapes (C2y, GNU): \x{41}, \o{101}, \u{41}, \N{LATIN SMALL LETTER A}
                j = body.find("}", i)
                inner = body[i + 2:j]
                if j < 0:
                    raise _EvalError(f"\\{e}{{ not terminated with }}")
                if not inner:
                    raise _EvalError("empty delimited escape sequence")
                if e == "N":
                    named = _named_char(inner)
                    if named is None:
                        raise _EvalError(f"\\N{{{_clip(inner)}}} is not a valid universal character")
                    cp = ord(named)
                elif re.fullmatch("[0-7]+" if e == "o" else "[0-9a-fA-F]+", inner) is None:
                    raise _EvalError(f"invalid digit in \\{e}{{{_clip(inner)}}}")
                else:
                    cp = int(inner, 8 if e == "o" else 16)
                if e in ("u", "N"):
                    self.universal(values, cp, body[i - 1:j + 1], prefix)
                else:
                    values.append(cp)
                i = j + 1
            elif e == "x":
                j = i + 1
                while j < len(body) and body[j] in "0123456789abcdefABCDEF":
                    j += 1
                if j == i + 1:
                    raise _EvalError("\\x used with no following hex digits")
                values.append(int(body[i + 1:j], 16))
                i = j
            elif e in ("u", "U"):
                n = 4 if e == "u" else 8
                digits = body[i + 1:i + 1 + n]
                if re.fullmatch("[0-9a-fA-F]{%d}" % n, digits) is None:
                    raise _EvalError(f"incomplete universal character name \\{e}{digits}")
                self.universal(values, int(digits, 16), body[i - 1:i + 1 + n], prefix)
                i += 1 + n
            else:
                values.append(_ESCAPES.get(e, ord(e) if e else 0))
                i += 1
        if prefix in ("u", "U", "u8"):
            bits = {"u": 16, "U": 32, "u8": 8}[prefix]
            return (values[-1] if values else 0) & ((1 << bits) - 1), True
        if prefix == "L":
            v = (values[-1] if values else 0) & 0xFFFFFFFF
            return (v - (1 << 32) if v >> 31 else v), False
        if len(values) == 1:
            v = values[0] & 0xFF
            return (v - 256 if v > 127 else v), False
        v = 0
        for x in values:
            v = ((v << 8) | (x & 0xFF)) & 0xFFFFFFFF
        return (v - (1 << 32) if v >> 31 else v), False
