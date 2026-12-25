# The generated parsers

`polypact build` writes a parser that needs nothing but the standard library of its language: the
types of the spec, a lexer, the parser and what they need at run time. This page is about what the
parsers have in common. The names and types of each target are on its page: [C](c.md),
[C++](cpp.md), [Go](go.md), [Java](java.md), [OCaml](ocaml.md), [Python](python.md),
[Rust](rust.md), [TypeScript](typescript.md).

All targets give the same tree, the same errors and the same messages for the same input. There is
one exception: [integers in OCaml](ocaml.md#integers).

Every file begins with a comment that says where it is from. The parts that come from polypact may be
used without restriction: see [LICENSE-GENERATED.md](../../LICENSE-GENERATED.md).

- [Parse functions](#parse-functions)
- [Errors](#errors)
- [Features and levels](#features-and-levels)
- [The limit of nesting](#the-limit-of-nesting)
- [The limit for ambiguous input](#the-limit-for-ambiguous-input)
- [Skipped text](#skipped-text)
- [Your own lexer](#your-own-lexer)
- [The checkpoint API](#the-checkpoint-api)
- [An example for all targets](#an-example-for-all-targets)

## Parse functions

For each [start rule](spec.md#start), here `program`, there are these functions (in the spelling of
Python):

| Function | |
|---|---|
| `parse_program(text)` | Parses the text, all of it, also after errors. Gives the value, or the errors |
| `parse_program_tokens(tokens)` | The same from tokens instead of text |
| `check_program(value)` | Runs the check on a value. Only if the rule has a [`#[check]`](expressions.md#checks) |
| `start_program()` | Starts the [checkpoint API](#the-checkpoint-api) |

and one for all of them, `tokenize(text)`, which gives the tokens with an end-of-input token at the
end.

The parse functions report errors in the way of each language: with an exception in Python, Java,
TypeScript and OCaml, a second result in Go, `false` in C, and a `Parsed` with the value and the
errors in Rust and C++. In all of them you get

- `errors`, the list of [syntax errors](#errors),
- `diagnostics`, the reports of the [check](expressions.md#checks), if the rule has one. Each has a
  level, a message, a location, and the diagnostic if there is one,
- `value`, what was parsed all the same. Beside syntax errors there is one only if the spec says how
  to go on with one: with [`error`](rules.md#recovery) in a rule or with
  [`#[repair]`](rules.md#repair). Beside reports of the check there always is one.

A parse fails if there is a syntax error, or a report at the level of an error. With warnings alone it
does not.

The message of all this in one line is that of the first error, and how many more there are:
`1:5: expected NUM before ";" (and 2 more errors)`.

### Options

The parse functions take options. What you do not give has its default.

| Option | |
|---|---|
| `max_errors` | Stop at the n-th syntax error. The default is 100. With 1, the parser stops at the first one and does nothing to go on |
| `max_depth` | How deep values may be nested, 1000 levels by default. See [below](#the-limit-of-nesting) |
| `features`, `levels` | See [below](#features-and-levels) |
| `lenient` | See [below](#other-dialects) |
| `glr_limit` | See [below](#the-limit-for-ambiguous-input) |
| `reports` | A list that gets the reports of the check. A parse that succeeds may have warnings, and where it gives the value alone, this is the way to see them. Not in Rust, C++ and C, where they are in the result |
| `skipped` | A list that gets the [skipped text](#skipped-text), if skips have names. Not in Rust and C++, where it is in the result |

In Python and OCaml they are named arguments. The other languages have a type `ParseOptions`:

| | |
|---|---|
| Python | `parse_program(text, max_errors=1)` |
| TypeScript | `parseProgram(text, { maxErrors: 1 })` |
| Go | `ParseProgram(text, &ParseOptions{MaxErrors: 1})`, or `nil` for the defaults |
| Java | `parseProgram(text, new ParseOptions().maxErrors(1))` |
| OCaml | `parse_program ~max_errors:1 text` |
| Rust | `ParseOptions { max_errors: 1, ..Default::default() }.parse_program(&arena, text)` |
| C++ | `ParseOptions options; options.max_errors = 1;`, then `parse_program(arena, text, options)` |
| C | `x_parse_program(arena, text, len, &(XParseOptions){.max_errors = 1}, &value, &error)`, or `NULL` for the defaults |
| `polypact run` | `--max-errors 1` |

0 for `max_errors`, `max_depth` or `glr_limit` is the default. For no limit, give the
largest number.

There is a function that turns a value into an [S-expression](cli.md#polypact-run), as `polypact run`
prints it: `to_sexp` or the like.

## Errors

An error has

- `loc`, its [location](rules.md#locations): a start and an end, each with `line` and `col` from 1
  and an `offset` from 0, an [index into the text](rules.md#locations),
- [`message`](rules.md#error-messages), a text,
- `found`, the token that did not fit (empty for errors that an action made),
- `expected`, the tokens that would have fitted. It [may lack some](rules.md#error-messages).

Errors of the lexer, of actions and of externs have the same form. `tokenize` gives an error of the lexer as a
token of the kind `ERROR`, the number 1, whose value is the error.

### Messages in other languages

If the spec has [locales](rules.md#messages-in-other-languages), the messages are English all the same, and there
is a function that gives them in another language. It is given an error, a report of the check, or all
that is wrong with the input (then it gives the message in one line). `LOCALES` lists the languages. With a name
that is not among them, the message is in English.

| | |
|---|---|
| Python | `error.message_in("ja")` |
| TypeScript | `messageIn(error, "ja")` |
| Go | `err.MessageIn("ja")`, and `Locales` |
| Java | `error.messageIn("ja")` |
| OCaml | `message_in "ja" error`, `report_message_in "ja" report`, `parse_error_message_in "ja" error`, and `locales` |
| Rust, C++ | `error.message_in("ja")` |
| C | `x_message_in(arena, error, "ja")`, `x_report_message_in(arena, report, "ja")`, `x_parse_error_string_in(arena, &error, "ja")`, and `x_locales`, with `NULL` at its end |
| `polypact run` | `--locale ja` |

Without locales in the spec, a parser has none of this.

## Features and levels

If a spec has [features](spec.md#feature), the parse functions take a value of the type
`Features` in their options, and `start_program` as an argument, which has a field for each. So does `tokenize`, if tokens depend on them. What
you do not set has its default: off, or the first value (or that of `#[default(...)]`). In the types of the values, the
default comes first, so that it is 0, and then the others as they are declared.

If a spec has [diagnostics](expressions.md#checks), the parse functions take a value of the type
`Levels` in their options, and `check_program` as an argument. It has a field for each diagnostic, for the level to report it at. What you do
not set keeps the level that the check gives. `Levels` also has a method, or a function, to set a
level by the name or code of the diagnostic, for options on a command line. It tells whether there is such a diagnostic. A table lists the names
and codes.

Steps 8 and 9 of the [tutorial](../tutorial.md#step-8-checks) show both in every language.

## The limit of nesting

Code that follows a tree takes stack for each level of it, and the input decides how many levels
there are: `a+a+a+...` is a tree as deep as it is long. That holds for functions of the spec, for S-expressions, for
comparing, copying and printing in most languages, and for your own code. Where the stack ends, a program in C, C++,
Rust or Go stops.

So a value may be nested 1000 levels deep, which fits the stack that the main thread of a program has by
default in every language. (Python also limits the calls in each other, to 1000 by default. `print` and `==` get there
at some hundred levels; `sys.setrecursionlimit` allows more.) With more, the parse has the error `nested too deeply: more than 1000 levels` at the
construct that is too deep, as if its [action failed](rules.md#recovery): the parser goes on after it as after other errors.
The option `max_depth` sets another limit, and `--max-depth` that of `polypact run`.
With a higher one, see to it that there is enough stack.

A level is an alternative whose action makes a record, or a constructor with arguments, of a type that can
contain itself, or calls an extern that gives one, around another such value. Lists and options are no levels, and
neither are alternatives that pass a value on: 100,000 parentheses around a number are none. What
cannot be nested without end does not count either, so many grammars have no levels at all.

The parser sees what the grammar nests, but not what is in a value: a function that turns a list into a nested value
(`fn sum(a: Expr, bs: List<Expr>) -> Expr = match bs with [] -> a | [b, ..r] -> sum(Add(a, b), r)`)
makes one that the limit does not know of. Let the grammar do that, with `| a=e "+" b=t -> Add(a, b)`.

[Lexical contexts](spec.md#lexical-contexts) are nested in the lexer, which makes no values of them. They have a limit of
their own, 10000, that `max_depth` does not change.

### Other dialects

If the text is of [another dialect](spec.md#input-of-another-dialect) than the features choose, the errors say what it
requires. With the option `lenient`, a level, the text is parsed as that dialect. The value is then that of
the other dialect, and the reports have what the chosen one does not allow, at this level, before those of the check.
So with `warning` the parse succeeds, with `error` it fails and has a value, and with `none` nothing is
reported.

| | |
|---|---|
| Python | `parse_program(text, lenient=Level.WARNING, reports=reports)` |
| TypeScript | `parseProgram(text, { lenient: "warning", reports })` |
| Go | `ParseProgram(text, &ParseOptions{Lenient: LevelWarning, Reports: &reports})` |
| Java | `parseProgram(text, new ParseOptions().lenient(Level.WARNING).reports(reports))` |
| OCaml | `parse_program ~lenient:Level.Warning ~reports text` |
| Rust | `ParseOptions { lenient: Some(Level::Warning), ..Default::default() }.parse_program(&arena, text)` |
| C++ | `options.lenient = Level::Warning;` |
| C | `.lenient = X_LEVEL_WARNING` in the options |
| `polypact run` | `--lenient warning` |

A parser whose features do not change its grammar does not have this option.

## The limit for ambiguous input

A [GLR parser](rules.md#glr-parsers) follows all readings of its input, and there may be so many of
them that this takes very long. So it counts the reductions it makes (the alternatives it completes,
in all readings), and gives up when there are more than 200 for each token it has read, and for 1000
more: the parse fails with a syntax error, `too ambiguous: gave up after 245600 reductions`, at the
token it had come to. C++17 with `examples/cpp17/cpp17.polypact` takes about 10 per token. The parse
functions of a GLR parser have an [option](#options) `glr_limit` for another limit than 200, and
`polypact run` has `--glr-limit`.

## Skipped text

If a spec has [skips with names](spec.md#kept-skips), such as `skip COMMENT = /#.*/`, a parse also gives what
they matched. In Rust and C++ it is the field `skipped` of the `Parsed`, a `SkippedList`. The other languages have an option
`skipped` for a list that you make, and `tokenize` takes one in every language. It contains what the last
call has skipped, in the order of the input. Each piece has

- `kind`, a constant like those of the tokens, with the name of the skip,
- `text`,
- `loc`, its location.

Two functions find what is beside a token, or beside a phrase whose location is in the tree:

- `before(loc)` gives what was skipped between the token before `loc` and `loc`,
- `after(loc)` gives what was skipped between `loc` and the next token.

So what is between two tokens is after the one and before the other. The lines in the locations tell whether
a comment belongs to the one or the other.

| | |
|---|---|
| Python | `skipped = SkippedList()`, `parse_program(text, skipped=skipped)`, `skipped.items`, `skipped.before(loc)` |
| TypeScript | `const skipped = new SkippedList()`, `parseProgram(text, { skipped })`, `skipped.items`, `skipped.before(loc)` |
| Go | `var skipped SkippedList`, `ParseProgram(text, &ParseOptions{Skipped: &skipped})`, `skipped.Items`, `skipped.Before(loc)` |
| Java | `var skipped = new SkippedList()`, `parseProgram(text, new ParseOptions().skipped(skipped))`, `skipped.items()`, `skipped.before(loc)` |
| OCaml | `let skipped = skipped_list ()`, `parse_program ~skipped text`, `skipped_items skipped`, `skipped_before skipped loc`. The fields of a piece are `skipped_kind`, `skipped_text` and `skipped_loc` |
| Rust | `let parsed = parse_program(&arena, text)`, `parsed.skipped`, a slice, `parsed.skipped_before(loc)` |
| C++ | `auto parsed = parse_program(arena, text)`, `parsed.skipped.items()`, `parsed.skipped_before(loc)` |
| C | `XSkippedList skipped`, `x_parse_program(arena, text, len, &(XParseOptions){.skipped = &skipped}, &value, &error)`, `skipped.items`, `skipped.len`, `x_skipped_before(&skipped, loc)` |
| `polypact run` | `--tokens --skipped` |

This program shows the comments that stand before each definition:

```pact file=defs.polypact
grammar Defs

type Def = { name: string, value: int, loc: loc }

token NAME(string) = /[a-z]+/
token NUM(int)     = /[0-9]+/ -> parse_int($text)
token "="
skip /[ \n]+/
skip DOC           = /#[^\n]*/

start defs

rule defs = | ds=def* -> ds

rule def = | n=NAME "=" v=NUM -> Def { name: n, value: v, loc: $loc }
```

```python file=defs_main.py
import defs

text = """
# How wide
# (in characters)
width = 80
indent = 2  # for each level
"""
skipped = defs.SkippedList()
for d in defs.parse_defs(text, skipped=skipped):
    doc = [c.text for c in skipped.before(d.loc)]
    beside = [c.text for c in skipped.after(d.loc) if c.loc.start.line == d.loc.end.line]
    print(d.name, doc, beside)
```

```console
$ polypact build defs.polypact --target python
...
$ python3 defs_main.py
width ['# How wide', '# (in characters)'] []
indent [] ['# for each level']
```

A parse that stops early, or that reads tokens instead of text, gives what was skipped up to there, or
nothing.

## Your own lexer

The `..._tokens` functions parse a list of tokens that you make yourself. A token has a kind (one of
the constants of the module), a value of the type that the spec gives the token, a location, and a
text for error messages. The last one has the kind end of input, or you leave it out.

A token without a pattern, `token TYPE_NAME(string)`, is one that only your own lexer makes. You can
also take what `tokenize` gives and change it. This example, in Python, tells names of types from
other names:

```pact file=casts.polypact warns
grammar Casts

type Expr = Name(string) | Cast(string, Expr) | Call(Expr, Expr)

token NAME(string) = /[a-z]+/
token TYPE_NAME(string)
token "(" ")"
skip / /

start expr

rule expr =
  | x=NAME                     -> Name(x)
  | f=expr "(" a=expr ")"      -> Call(f, a)
  | "(" t=TYPE_NAME ")" e=expr -> Cast(t, e)
```

```python file=casts_main.py
import casts
from casts import TokenKind

TYPES = {"int", "float"}


def tokens(text):
    for t in casts.tokenize(text):
        if t.kind == TokenKind.NAME and t.value in TYPES:
            t = t._replace(kind=TokenKind.TYPE_NAME)
        yield t


print(casts.to_sexp(casts.parse_expr_tokens(tokens("(int) x"))))
print(casts.to_sexp(casts.parse_expr_tokens(tokens("f(x)"))))
```

```console
$ polypact build casts.polypact --target python
...
$ python3 casts_main.py
(Cast "int" (Name "x"))
(Call (Name "f") (Name "x"))
```

polypact warns that its own lexer never makes `TYPE_NAME`.

### Inputs of several files

A location has no file. If your input comes from several, with `#include` or the like, number them
through: let the offsets of each file, or of each part between two `#include`s, go on where those of
the part before end. Lines and columns stay those of the file. The offset then tells the file:

```python file=files.py
import bisect

import casts
from casts import Loc, Token, TokenKind


class Files:
    def __init__(self):
        self.names, self.starts, self.size = [], [], 0

    def tokens(self, name, text):
        base = self.size
        self.names.append(name)
        self.starts.append(base)
        self.size += len(text) + 1
        for kind, value, (start, end), token_text in casts.tokenize(text):
            if kind != TokenKind.EOF:
                loc = Loc(start._replace(offset=base + start.offset), end._replace(offset=base + end.offset))
                yield Token(kind, value, loc, token_text)

    def name(self, loc):
        return self.names[bisect.bisect(self.starts, loc.start.offset) - 1]


files = Files()
tokens = [*files.tokens("main", "f("), *files.tokens("argument", "x"), *files.tokens("end", " y)")]
try:
    casts.parse_expr_tokens(tokens)
except casts.ParseError as e:
    print(f"{files.name(e.loc)}:{e}")
```

```console
$ python3 files.py
end:1:2: expected "(" before NAME
```

## The checkpoint API

The parse functions run from the beginning to the end of the input. With the checkpoint API your
program runs the parser, one step at a time, and can look at its state. Use it for completion in an
editor, for input that comes in pieces, or for tokens that depend on what has been parsed.

`start_program()` gives a *checkpoint*, which is one of:

| Checkpoint | The parser | Go on with |
|---|---|---|
| `InputNeeded` | needs the next token | `offer(token)` |
| `Shifting` | takes a token | `resume()` |
| `AboutToReduce` | completes an alternative and runs its action: before it reads the next token, if that makes no difference | `resume()` |
| `HandlingError` | has found an error, which it has too (but for an error of the lexer: that is the value of the token `env.lookahead`) | `resume()`, which [recovers](rules.md#recovery), or gives a `Rejected` |
| `Accepted` | is done, with a value and a list of errors | |
| `Rejected` | could not recover, with an error and a list of errors | |

`offer` and `resume` give the next checkpoint. The old one stays as it is, so you can go back to it
and try something else. `with_max_depth(n)` of the first one gives a parser with another [limit of
nesting](#the-limit-of-nesting).

The first four have an *environment* `env`, the state of the parser (`Shifting` has two, before and
after):

| In `env` | |
|---|---|
| `expected_tokens()` | The names of the tokens that fit: those that are `acceptable`, but for `error` |
| `acceptable(kind)` | Whether this kind of token fits |
| `lookahead` | The token that the parser looks at, if it has read one |
| `errors` | The errors so far |
| `stack()`, `top()`, `pop()` | What has been read and not been put together yet, each with its symbol, value and location; the last of these; the environment without it |
| `items()` | The [items](cli.md#polypact-states) of the state: the alternatives that the parser is in |
| `production(p)` | The alternative with number `p`, such as that of an `AboutToReduce` |

This program says what can follow an unfinished input:

```python file=complete.py
import casts
from casts import AboutToReduce, InputNeeded, Shifting, TokenKind


def complete(text):
    checkpoint = casts.start_expr()
    for token in casts.tokenize(text):
        if token.kind == TokenKind.EOF:
            break
        checkpoint = checkpoint.offer(token)
        while isinstance(checkpoint, (Shifting, AboutToReduce)):
            checkpoint = checkpoint.resume()
        if not isinstance(checkpoint, InputNeeded):
            return []  # an error in the text
    return [kind.name for kind in TokenKind if checkpoint.env.acceptable(kind)]


print(complete("f"))
print(complete("f("))
print(complete("f(x"))
```

```console
$ python3 complete.py
['EOF', 'LPAREN']
['NAME', 'LPAREN']
['LPAREN', 'RPAREN']
```

The state of the lexer is not part of a checkpoint. If the spec has [lexical
contexts](spec.md#lexical-contexts), take the tokens from one call of `tokenize` for the whole input, and
keep the place in them together with the checkpoint, to go back to both.

The checkpoint API runs neither [checks](expressions.md#checks) nor [repairs](rules.md#repair). [GLR
parsers](rules.md#glr-parsers) do not have it.

## An example for all targets

The pages of the targets use this spec, [`notes.polypact`](notes.polypact). It has something of every
kind: an enumeration, a record, a variant type, lists, options, a tuple and an extern.

```pact file=notes.polypact
grammar Notes

type Priority = Low | High

type Note = {
  title: string,
  priority: Priority,
  due: Option<(int, int)>,
  body: List<Part>,
  loc: loc,
}

type Part =
  | Text(string)
  | Link { url: string, label: Option<string> }
  | Line

extern unquote(string) -> string

token STRING(string) = /"[^"\n]*"/ -> unquote($text)
token NUM(int)       = /[0-9]+/ -> parse_int($text)
token "note" "!" "due" "/" "link" "as" "line" ";"
skip /[ \n]+/

start notes

rule notes = | ns=note* -> ns

rule note =
  | "note" t=STRING p=priority d=due? b=part* ";" ->
      Note { title: t, priority: p, due: d, body: b, loc: $loc }

rule priority = | -> Low | "!" -> High

rule due = | "due" m=NUM "/" d=NUM -> (m, d)

rule part =
  | s=STRING                 -> Text(s)
  | "link" u=STRING l=label? -> Link { url: u, label: l }
  | "line"                   -> Line

rule label = | "as" s=STRING -> s
```
<!-- state notes.polypact = docs/reference/notes.polypact -->
