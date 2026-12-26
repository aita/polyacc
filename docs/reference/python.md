# Python

`polypact build notes.polypact --target python` writes one module, `notes.py`. It needs Python 3.10 or
later and no packages, and has type annotations (`mypy --strict` accepts it).
`--opt module=<name>` gives the module another name ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in Python. The
[tutorial](../tutorial.md) has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```python file=main.py
import notes
from notes import Line, Link, Priority, Text


class Externs:
    def unquote(self, text: str) -> str:
        if text == '""':
            raise notes.ActionError("empty text")
        return text[1:-1]


INPUT = """note "milk" ! due 12/24 "whole" link "https://example.org" as "shop";
note "rest" line;"""

for note in notes.parse_notes(INPUT, Externs()):
    print(note.loc.start, note.title, "(high)" if note.priority is Priority.High else "")
    if note.due is not None:
        month, day = note.due
        print(f"  due {month}/{day}")
    for part in note.body:
        match part:
            case Text(s):
                print("  text:", s)
            case Link(url, label):
                print("  link:", url, label)
            case Line():
                print("  line")

try:
    notes.parse_notes('note "";', Externs())
except notes.ParseError as error:
    print(error)
```

```console
$ polypact build notes.polypact --target python
wrote ./notes.py (28 states, 20 productions)
$ python3 main.py
1:1 milk (high)
  due 12/24
  text: whole
  link: https://example.org shop
2:1 rest
  line
1:6: empty text
```

## Functions

For a start rule `notes`. `externs` is there only if the spec has [externs](#externs), `features`
and `levels` only if it has [features or diagnostics](api.md#features-and-levels).

| Function | Result |
|---|---|
| `parse_notes(text, externs, *, max_errors=100, ...)` | The value. Raises `ParseError`. The [options](api.md#options) are `max_errors`, [`max_depth`](api.md#the-limit-of-nesting), and if the spec has a use for them `features`, `levels`, `lenient`, `reports`, `skipped` and `glr_limit` |
| `parse_notes_tokens(tokens, externs, *, ...)` | The same from an iterable of `Token` |
| `check_notes(value, externs, *, levels=...)` | A list of `Report`. Only with `#[check]` |
| `start_notes(externs, *, features=...)` | An `InputNeeded` |
| `tokenize(text, externs, *, features=..., skipped=...)` | An iterator of `Token` |
| `to_sexp(value)` | The [S-expression](cli.md#polypact-run) |

- `ParseError` has `errors`, a list of `SyntaxErrorInfo`, `diagnostics`, a list of `Report`, and
  `value` (`None` if there is none; `has_value` tells it from a value that is `None`).
- `SyntaxErrorInfo` has `loc`, `message`, `expected` and `found`. `str(...)` gives `1:5: message`.
  `ParseError` has these too, for the first error, and `str(...)` also tells how many more there are.
- `Report` has `level` (`Level.WARNING` or `Level.ERROR`), `diagnostic` (or `None`), `message` and
  `loc`.
- `Features(gnu=True, std=Std.C17)` and `Levels(unknown_name=Level.NONE)` are dataclasses with a
  field for each feature or diagnostic. `levels.set("unknown-name", Level.NONE)` takes a name or
  code. `DIAGNOSTICS` lists them, and `diagnostic_info(d)` gives the code and name of a diagnostic.
- `Token` is a named tuple: `kind`, `value`, `loc`, `text`. `TokenKind` has the kinds.
- With [handlers](effects.md), `States` is a named tuple with the state of each, `scopes` for `Scopes`.
  `initial_states([externs])` gives the initial ones of the spec (it raises a `ParseError` if one raises an
  error), and `initial_states()._replace(scopes=...)` a copy with another. The parse functions and
  `start_notes` take the states at the start as `states=...`. `env.states` and the `states` of `Accepted` are
  those at that point.

## Types

| Pact | Python |
|---|---|
| `int`, `float`, `bool`, `string` | `int`, `float`, `bool`, `str` |
| `List<T>` | `FrozenList[T]`, a sequence that cannot be changed. It equals other `FrozenList`s, not lists or tuples |
| `Option<T>` | `T` or `None` |
| `Option<Option<T>>` | `Some[T \| None]` or `None`: `Some(x)`, with the attribute `value` |
| `(A, B)`, `()` | `tuple[A, B]`, `()` |
| `Map<K, V>` | `Map[K, V]`, with `get`, `set`, `remove`, `items`, `len(m)` and `k in m`. (If `V` is an option, `m.get(k)` is `None` also for a key whose value is `None`.) `set` and `remove` give a new map |
| an enumeration | an `Enum`: `Priority.High` |
| a variant type | a base class `Part`, and a frozen dataclass for each constructor: `Text`, `Link`, `Line` |
| a record | a frozen dataclass |
| `loc` | `Loc(start, end)`, of two `Pos(offset, line, col)`. `text[loc.start.offset : loc.end.offset]` is the text |

- Fields without a name are `_0`, `_1` and so on. `match` can take them by position: `case Text(s)`.
- Every constructor of a variant has a `loc`. If you make a value yourself, it is a keyword
  argument: `Text("a", loc=...)`. `==`, `hash` and `repr` leave it out.
- A lone surrogate in the input, as in text that was read with `errors="surrogateescape"`, matches
  as U+FFFD, but strings keep it: `chars` gives the surrogate and `char_code` its number.
- A name that is taken, such as a type and a constructor that are both called `Binop`, gets a `_` at
  the end.

## Types that you have already

If your program has classes for the tree, the parser can make values of those, and nothing has to be converted. The spec
still says what the tree looks like, as for any target. A table says which types your modules have, and what is
called otherwise there. With this spec

```pact file=arith.polypact
grammar Arith

type Expr =
  | Num(int)
  | Bin { left: Expr, op: Op, right: Expr }

type Op = Add | Sub

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" "-"
skip /[ \n]+/

start expr

rule expr =
  | n=NUM             -> Num(n)
  | a=expr o=op n=NUM -> Bin { left: a, op: o, right: Num(n) }

rule op =
  | "+" -> Add
  | "-" -> Sub
```

and these classes

```python file=ast_types.py
import enum
from dataclasses import dataclass


@dataclass
class Location:
    line: int
    column: int
    end_line: int
    end_column: int


class Op(enum.Enum):
    ADD = "+"
    SUB = "-"


@dataclass
class Expr:
    where: Location


@dataclass
class Num(Expr):
    value: int


@dataclass
class Binary(Expr):
    left: Expr
    op: Op
    right: Expr
```

begin with the table that `polypact types` makes from the spec, which says that the module has all types, with the names of
the parser's own classes:

```console
$ polypact types arith.polypact --target python --module ast_types -o arith.types
```

Then give the names of your module with `as`, where they are others, and take out the types that it does not have:

```text file=arith.types
extern python "ast_types"

type loc as Location
type Expr at where = Num(value) | Bin as Binary
type Op = Add as ADD | Sub as SUB
```

- `extern python "ast_types"` names the module of the types after it, up to the next `extern`. It can be in a package:
  `"syntax.ast"`, or `".ast"` for one beside the parser.
- What has the same name in your module can be left out, as the fields of `Bin` here. The names are those of the
  spec, and `as` gives yours: `Bin { left as lhs } as Binary`. A type without other names is just `type Op`.
- `type loc` is the class of locations. It takes `line`, `column`, `end_line` and `end_column`, which count from 1. Other names go
  as in a record: `type loc = { column as col }`. It is needed if some type has a location.
- `at where` says that all constructors of the type have the location in the attribute `where`. Without this, they have none.
- `Num(value)` names fields that have no names in the spec, in their order.
- Your classes need every field of the spec. Fields that the spec does not have need a default value.
- The parser imports the module of your types, so that must not import the parser. Code that uses both goes in another module, as
  `evaluate.py` below.
- A type that is not in the table is generated as before. A type in the table can only contain others that are in it.

With the table, `arith.parse_expr` returns an `ast_types.Expr`:

```python file=evaluate.py
from arith import parse_expr
from ast_types import Binary, Expr, Num, Op


def evaluate(e: Expr) -> int:
    match e:
        case Num(value=n):
            return n
        case Binary(left=left, op=op, right=right):
            return evaluate(left) + (1 if op is Op.ADD else -1) * evaluate(right)
    raise TypeError(e)


e = parse_expr("10 - 4 + 1")
print(f"{evaluate(e)}, up to column {e.where.end_column}")
```

```console
$ polypact build arith.polypact --target python --types arith.types
wrote ./arith.py (8 states, 5 productions)
$ python3 evaluate.py
7, up to column 11
```

The parser does not check your classes when it runs. Make a type checker part of your tests: it finds fields that are missing or
have another type, in the generated module.

```console
$ mypy --strict arith.py
Success: no issues found in 1 source file
```

The parser calls each class with the names of the fields: `Binary(left=.., op=.., right=.., where=..)`. So it can be any class
that takes them, such as a dataclass or a `NamedTuple`. An enumeration is an `enum.Enum`. Where functions of the spec match on a value, its
class must be exactly that of the table, not one derived from it. Lists are `FrozenList`s, for which the annotation `Sequence[Expr]` is right.

A location cannot be inside a list, an option, a map or a tuple of such a type, nor in a field `loc: loc` of one of its
constructors. `--cython` and `--opt style=plain` do not take a table.

## Externs

Pass an object with a method for each `extern`. The class `Externs` of the module is a protocol for
type checkers. A method raises `ActionError(message)` to report an error of the input.

## Checkpoints

The checkpoints are the classes `InputNeeded(env)`, `Shifting(before, after)`,
`AboutToReduce(env, production)`, `HandlingError(env, error)`, `Accepted(value, errors)` and
`Rejected(error, errors)`. In `env`, `state`, `lookahead` and `errors` are attributes, and
`expected_tokens`, `acceptable`, `stack`, `top`, `pop`, `items` and `production` methods.

```python file=complete.py
import notes
from notes import AboutToReduce, Checkpoint, InputNeeded, Shifting, TokenKind


class Externs:
    def unquote(self, text: str) -> str:
        return text[1:-1]


def expected(text: str) -> list[str]:
    cp: Checkpoint = notes.start_notes(Externs())
    for token in notes.tokenize(text, Externs()):
        if token.kind == TokenKind.EOF or not isinstance(cp, InputNeeded):
            break
        cp = cp.offer(token)
        while isinstance(cp, (Shifting, AboutToReduce)):
            cp = cp.resume()
    return cp.env.expected_tokens() if isinstance(cp, InputNeeded) else []


print(expected('note "milk" due 12'))
print(expected('note "milk" link "url"'))
```

```console
$ python3 complete.py
['"/"']
['STRING', '"link"', '"as"', '"line"', '";"']
```

## A faster parser with Cython

With `--cython`, polypact also writes an extension module. If you build it with
[Cython](https://cython.org) and a C compiler, `notes.py` finds it next to itself and uses it. The
results are the same, and parsing is faster
([measurements](../DESIGN.md#67-parser-runtime-all-languages)).

```console
$ polypact build notes.polypact --target python --cython
wrote ./notes.py (28 states, 20 productions)
wrote ./_polypact_notes.pyx (28 states, 20 productions)
$ cythonize -i -q _polypact_notes.pyx
...
$ python3 -c 'import notes; print(notes._SPEEDUPS is not None)'
True
$ python3 main.py
1:1 milk (high)
  due 12/24
  text: whole
  link: https://example.org shop
2:1 rest
  line
1:6: empty text
```

- The module works without the extension too. So you can ship the `.py` alone, or both.
- After each change of the spec, build both again. An extension that does not fit is left alone,
  with a `RuntimeWarning`.
- With `POLYPACT_NO_SPEEDUPS=1` in the environment, the extension is not used.
- With the extension, an AST also takes much less memory. A `Loc` is then no instance of `tuple`, but unpacks and
  compares like one.

## A module for compilers of typed Python

Compilers such as mypyc translate a statically typed part of Python to machine code. `--opt
style=plain` writes a smaller module for them, in simple Python: no `Any`, casts, `getattr` or
`object.__new__`, the tables as lists and dicts, dataclasses that are not frozen, and lists as
`list`.

```python file=plain_main.py
import plain.notes as notes


class Externs(notes.Externs):
    def unquote(self, a0: str) -> str:
        if a0 == '""':
            raise notes.ActionError("empty text")
        return a0[1:-1]


for text in ['note "milk" ! due 12/24;', "note due;"]:
    try:
        for note in notes.parse_notes(text, Externs()):
            print(note.title, note.priority.name, note.due)
    except notes.ParseError as error:
        print(error)
```

```console
$ polypact build notes.polypact --target python --opt style=plain -o plain
wrote plain/notes.py (28 states, 20 productions)
$ mypy --strict plain/notes.py
Success: no issues found in 1 source file
$ python3 plain_main.py
milk High (12, 24)
1:6: expected STRING before "due"
```

What is different:

- The parser stops at the first error, as with `max_errors=1`. `ParseError` has it as `error`. There
  are no repairs, no checkpoints and no `to_sexp`. The options are those that the spec needs, in this
  order, and [`max_depth`](api.md#the-limit-of-nesting): `parse_unit(text, externs, features, states,
  levels, reports, max_depth)`.
- An error does not say that another setting of a [feature](spec.md#feature) accepts the text.
- `States` can be changed. The parser starts with a copy of the one that it is given.
- The reports of [`#[check]`](expressions.md#checks) are added to the list `reports`, those that are
  errors too, and nothing is raised for them. Without a list, the first that is an error is raised as
  a `ParseError`.
- Each type of a map has a class of its own, `Map_str_int` for `Map<string, int>`. It has `get`, `set`,
  `remove`, `items` and `len()`, and no order that is promised.
- A member with the name `field` is `field_`. In `TokenKind`, a name that starts with `__` has one `_`
  there: `_INLINE` for a token `__INLINE`.
- A location is the last argument of a constructor, and has to be given: `notes.Line(loc)`.
- `Externs` is a class to derive from.
- A token holds its value in a class for its type: `Token(TokenKind.STRING, V_str("milk"), loc,
  text)`, and `Value()` if it has none.
- Specs with [`#[glr]`](rules.md#glr-parsers), lexical contexts, skips with a name, locales, or options
  in options are refused.
- Functions of the spec recurse as deep as the values that they walk, and the module does not change
  Python's limit: see [below](#deep-nesting).
- `[x, ..xs]` in a function makes a copy of `xs`, so the time to build a list in this way grows with the
  square of its length: 0.2 seconds for 10,000 elements, 4 seconds for 30,000. So does that of a function
  that calls itself with the rest of a list, unless this is the last thing that it does. Comprehensions,
  lists such as `stmt*`, and rules that add to their own list (`xs=items x=item -> [x, ..xs]`) are not
  affected.
- A text with many comments or strings that are never closed is slow to split into tokens.

Without a compiler such a module takes about one and a half times as long as the usual one.

## Deep nesting

Reading a deeply nested input needs no deep recursion, but walking the tree does, in your own code
too. `sys.setrecursionlimit` raises Python's limit.
