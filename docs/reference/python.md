# Python

`polypact build notes.polypact --target python` writes one module, `notes.py`. It needs Python 3.10 or
later and no packages, and has type annotations (`mypy --strict` accepts it).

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
| `parse_notes(text, externs, *, max_errors=100, ...)` | The value. Raises `ParseError`. The [options](api.md#options) are `max_errors`, [`max_depth`](api.md#the-limit-of-nesting), and if the spec has a use for them `features`, `levels`, `reports` and `glr_limit` |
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

## Deep nesting

Reading a deeply nested input needs no deep recursion, but walking the tree does, in your own code
too. `sys.setrecursionlimit` raises Python's limit.
