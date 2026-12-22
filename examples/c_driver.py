"""A C parser: the parser generated from examples/c.polyacc plus typedef names and their scopes.

Generate the parser first (it is imported as the module `c`):

    polyacc build examples/c.polyacc --target python -o examples

Then:

    python3 examples/c_driver.py --std c17 --gnu file.c        # parse, print the AST
    python3 examples/c_driver.py --std c11 --check file.i      # parse, print only errors

or from Python: `c_driver.parse(text, std=c.Std.C11, gnu=True)`.

The grammar cannot know which identifiers name types (that depends on the declarations seen so
far), so it takes typedef names as a separate token, TYPE_NAME, and this driver supplies them.
It runs the parser through the checkpoint API and keeps a stack of scopes:

* An IDENT whose text is a typedef name in scope becomes TYPE_NAME where the parser can take a
  TYPE_NAME. The grammar takes one only where it would be a type specifier (no other type
  specifier before it), so `unsigned T;` and `T T;` declare variables named T. One exception: a
  typedef name followed by `:` where a label may stand is a label.
* Declared names enter the innermost scope right after their declarator (`declarator_varname`),
  as typedef names when the declaration's specifiers contain `typedef`, otherwise as ordinary
  identifiers that hide an outer typedef name. So do parameters (`parameter_declaration`) and
  enumeration constants (`enumerator`).
* Scopes: blocks (`{` ... `}` of a compound statement), parameter lists (from `(` to `)` of a
  declarator), `for` statements, and function bodies, which start with the parameters of the
  function (`function_head` is reduced right before the body).
* The typedef names GCC has built in (`__builtin_va_list`, ...) are predefined.
"""

from __future__ import annotations

import argparse
import sys
import typing as t

import c
from c import (
    AboutToReduce, Accepted, Checkpoint, DArray, DAttrs, DFunc, DName, DOldFunc, DParen, Direct,
    Env, HandlingError, InputNeeded, ParseError, Rejected, Shifting, SStorage, Storage, Token,
    TokenKind,
)

# Typedef names GCC predefines (in every mode, as the names are reserved)
BUILTIN_TYPEDEFS = ("__builtin_va_list", "__builtin_ms_va_list", "__int128_t", "__uint128_t")

# Nonterminals whose `(` opens a parameter list (a prototype scope)
DECLARATOR_RULES = ("direct_declarator", "direct_abstract_declarator")
FUNCTION_HEADS = ("function_head", "implicit_int_function_head")


class Scopes:
    """Ordinary identifiers in scope: name -> True for a typedef name, False otherwise."""

    def __init__(self, typedefs: t.Iterable[str]) -> None:
        self.stack: list[dict[str, bool]] = [{n: True for n in typedefs}]

    def is_typedef(self, name: str, hidden: int = 0) -> bool:
        """Whether name is a typedef name, ignoring the innermost `hidden` scopes."""
        for s in reversed(self.stack[:len(self.stack) - hidden]):
            v = s.get(name)
            if v is not None:
                return v
        return False

    def declare(self, name: str, typedef: bool) -> None:
        self.stack[-1][name] = typedef

    def push(self, names: t.Iterable[str] = ()) -> None:
        self.stack.append({n: False for n in names})

    def pop(self) -> None:
        if len(self.stack) > 1:
            self.stack.pop()


def declared_name(d: Direct) -> str | None:
    """The identifier a declarator declares (None for an abstract one)."""
    while True:
        if isinstance(d, DName):
            return d._0
        if isinstance(d, DParen):
            d = d._0.direct
        elif isinstance(d, (DArray, DFunc, DOldFunc, DAttrs)):
            d = d._0
        else:
            return None


def parameter_names(d: Direct) -> list[str]:
    """Names of the parameters of the function a declarator declares: those of the parameter
    list applied directly to the name (in `int (*f(int a))(int b)`, that is `a`)."""
    while True:
        if isinstance(d, (DFunc, DOldFunc)) and declares_name_directly(d._0):
            if isinstance(d, DOldFunc):
                return list(d._1)
            names = []
            for p in d._1.params:
                n = declared_name(p.decl.direct) if p.decl is not None else None
                if n is not None:
                    names.append(n)
            return names
        if isinstance(d, DParen):
            d = d._0.direct
        elif isinstance(d, (DArray, DFunc, DOldFunc, DAttrs)):
            d = d._0
        else:
            return []


def declares_name_directly(d: Direct) -> bool:
    while isinstance(d, DAttrs):
        d = d._0
    if isinstance(d, DParen) and not d._0.pointers:
        return declares_name_directly(d._0.direct)
    return isinstance(d, DName)


def env_of(cp: Checkpoint) -> Env | None:
    if isinstance(cp, Shifting):
        return cp.before
    if isinstance(cp, (InputNeeded, AboutToReduce, HandlingError)):
        return cp.env
    return None


class Driver:
    def __init__(self, features: c.Features, typedefs: t.Iterable[str]) -> None:
        self.scopes = Scopes([*BUILTIN_TYPEDEFS, *typedefs])
        self.features = features
        # One entry per `(` being parsed: whether it opened a scope that `)` closes
        self.parens: list[bool] = []
        # Parameters of the function whose body comes next
        self.pending: list[str] | None = None
        # Number of `for` statements being parsed (each has a scope)
        self.fors = 0

    def classify(self, env: Env, tok: Token, next_tok: Token) -> Token:
        if tok.kind != TokenKind.IDENT or not self.scopes.is_typedef(tok.text):
            return tok
        if self.fors and not self.scopes.is_typedef(tok.text, self.closing_fors(env, tok)):
            return tok
        if env.acceptable(TokenKind.TYPE_NAME):
            # `T:` where a label may stand is a label
            if next_tok.kind == TokenKind.COLON and env.acceptable(TokenKind.IDENT):
                return tok
            return tok._replace(kind=TokenKind.TYPE_NAME)
        return tok

    @staticmethod
    def closing_fors(env: Env, tok: Token) -> int:
        """How many `for` statements the parser reduces before it shifts tok.

        The scope of a `for` ends with its body, but the parser reduces the statement only once it
        has seen the next token, which must then be classified with that scope closed. The
        reductions are the same whether tok is IDENT or TYPE_NAME, so this runs the (persistent)
        parser ahead on tok as it is.
        """
        n = 0
        cp = InputNeeded(env).offer(tok)
        while isinstance(cp, AboutToReduce):
            rhs = cp.env.production(cp.production).rhs
            if rhs and rhs[0] == '"for"':
                n += 1
            cp = cp.resume()
        return n

    def shifted(self, cp: Shifting) -> None:
        la = cp.before.lookahead
        assert la is not None
        kind = la.kind
        if kind == TokenKind.LBRACE:
            if any(i.lhs == "compound_statement" and i.dot == 1 for i in cp.after.items()):
                self.scopes.push(self.pending or ())
                self.pending = None
        elif kind == TokenKind.RBRACE:
            if any(i.lhs == "compound_statement" and i.dot == len(i.rhs) for i in cp.after.items()):
                self.scopes.pop()
        elif kind == TokenKind.LPAREN:
            items = cp.after.items()
            if any(i.dot == 2 and i.rhs[0] == '"for"' for i in items):
                # The scope of a `for` lasts to the end of its body (closed on its reduction)
                self.scopes.push()
                self.fors += 1
                self.parens.append(False)
            elif any(i.lhs in DECLARATOR_RULES and i.rhs[i.dot - 1] == '"("' for i in items):
                self.scopes.push()
                self.parens.append(True)
            else:
                self.parens.append(False)
        elif kind == TokenKind.RPAREN:
            if self.parens.pop():
                self.scopes.pop()

    def reduced(self, lhs: str, rhs: tuple[str, ...], after: Env) -> None:
        top = after.top()
        assert top is not None
        if lhs == "declarator_varname":
            name = declared_name(t.cast(c.Declarator, top.value).direct)
            if name is not None:
                self.scopes.declare(name, self.declares_typedef(after))
        elif lhs == "parameter_declaration":
            p = t.cast(c.Param, top.value)
            name = declared_name(p.decl.direct) if p.decl is not None else None
            if name is not None:
                self.scopes.declare(name, False)
        elif lhs == "enumerator":
            self.scopes.declare(t.cast(c.Enumerator, top.value).name, False)
        elif lhs in FUNCTION_HEADS:
            decl = t.cast(tuple[object, object, c.Declarator, object], top.value)[2]
            name = declared_name(decl.direct)
            if name is not None:
                self.scopes.declare(name, False)
            self.pending = parameter_names(decl.direct)
        elif rhs and rhs[0] == '"for"':
            self.scopes.pop()
            self.fors -= 1

    @staticmethod
    def declares_typedef(env: Env) -> bool:
        """Whether the nearest declaration specifiers on the stack contain `typedef`."""
        for el in reversed(env.stack()):
            if el.symbol in ("declaration_specifiers", "declaration_specifiers_ext"):
                specs = t.cast(c.FrozenList[c.Spec], el.value)
                return any(isinstance(s, SStorage) and s._0 == Storage.Typedef for s in specs)
        return False

    def run(self, text: str) -> c.TranslationUnit:
        tokens = c.tokenize(text, features=self.features)
        tok = next(tokens)
        cp: Checkpoint = c.start_translation_unit(features=self.features)
        while True:
            if isinstance(cp, InputNeeded):
                nxt = next(tokens) if tok.kind != TokenKind.EOF else tok
                cp = cp.offer(self.classify(cp.env, tok, nxt))
                tok = nxt
            elif isinstance(cp, Shifting):
                self.shifted(cp)
                cp = cp.resume()
            elif isinstance(cp, AboutToReduce):
                prod = cp.env.production(cp.production)
                lhs, rhs = prod.lhs, prod.rhs
                cp = cp.resume()
                env = env_of(cp)
                if env is not None:
                    self.reduced(lhs, rhs, env)
            elif isinstance(cp, HandlingError):
                info = cp.error if cp.error is not None else cp.env.errors[-1]
                raise ParseError.of(info)
            elif isinstance(cp, Accepted):
                return t.cast(c.TranslationUnit, cp.value)
            elif isinstance(cp, Rejected):
                raise cp.error
            else:
                raise AssertionError(cp)


def parse(text: str, std: c.Std = c.Std.C17, gnu: bool = False, typedefs: t.Iterable[str] = ()) -> c.TranslationUnit:
    """Parse a translation unit (preprocessed C, or C with directives between declarations)."""
    return Driver(c.Features(std=std, gnu=gnu), typedefs).run(text)


def read_source(path: str) -> str:
    """The text of a source file: UTF-8, or else Latin-1 (any byte sequence)."""
    with open(path, "rb") as f:
        data = f.read()
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return data.decode("latin-1")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("files", nargs="+")
    ap.add_argument("--std", default="c17", choices=[s.name.lower() for s in c.Std])
    ap.add_argument("--gnu", action="store_true")
    ap.add_argument("--typedef", action="append", default=[], help="a typedef name declared beforehand")
    ap.add_argument("--check", action="store_true", help="print only errors")
    args = ap.parse_args()
    std = c.Std[args.std.upper()]
    status = 0
    for path in args.files:
        text = read_source(path)
        try:
            unit = parse(text, std=std, gnu=args.gnu, typedefs=args.typedef)
        except ParseError as e:
            print(f"{path}:{e}", file=sys.stderr)
            status = 1
            continue
        if not args.check:
            print(c.to_sexp(unit))
    return status


if __name__ == "__main__":
    sys.exit(main())
