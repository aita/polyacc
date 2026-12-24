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
- [The limit for ambiguous input](#the-limit-for-ambiguous-input)
- [Your own lexer](#your-own-lexer)
- [The checkpoint API](#the-checkpoint-api)
- [An example for all targets](#an-example-for-all-targets)

## Parse functions

For each [start rule](spec.md#start), here `program`, there are these functions (in the spelling of
Python):

| Function | |
|---|---|
| `parse_program(text)` | Parses the text, up to the first error. Gives the value, or fails with the error |
| `try_parse_program(text)` | Parses the text and goes on after errors, if the spec has [recovery](rules.md#recovery) or [repair](rules.md#repair). Gives a result with the value, if there is one, all errors, and the reports of the [check](expressions.md#checks). Does not fail |
| `parse_program_tokens(tokens)`, `try_parse_program_tokens(tokens)` | The same from tokens instead of text |
| `check_program(value)` | Runs the check on a value. Only if the rule has a [`#[check]`](expressions.md#checks) |
| `start_program()` | Starts the [checkpoint API](#the-checkpoint-api) |

and one for all of them, `tokenize(text)`, which gives the tokens with an end-of-input token at the
end.

The **result** of `try_parse_program` has

- `value`, which is missing if the parser could not recover,
- `errors`, the list of syntax errors,
- `accepted`: whether there is a value,
- `diagnostics`, the reports of the check, each with a level, a message, a location, and the
  diagnostic if there is one,
- `ok`: whether there is a value and no error, neither among `errors` nor among `diagnostics`. (Not
  in C.)

`parse_program` also runs the check. A report at the level of an error makes it fail like a syntax
error, and warnings are lost.

There is a function that turns a value into an [S-expression](cli.md#polypact-run), as `polypact run`
prints it: `to_sexp` or the like.

## Errors

An error has

- `loc`, its [location](rules.md#locations): a start and an end, each with `line` and `col` from 1
  and a byte `offset` from 0,
- [`message`](rules.md#error-messages), a text,
- `found`, the token that did not fit (empty for errors that an action made),
- `expected`, the tokens that would have fitted. It [may lack some](rules.md#error-messages).

Errors of the lexer, of actions and of externs have the same form.

## Features and levels

If a spec has [features](spec.md#feature), the parse functions and `start_program` take a value of
the type `Features`, which has a field for each. So does `tokenize`, if tokens depend on them. What
you do not set has its default: off, or the first value.

If a spec has [diagnostics](expressions.md#checks), the parse functions and `check_program` take a value of
the type `Levels`. It has a field for each diagnostic, for the level to report it at. What you do
not set keeps the level that the check gives. `Levels` also has a method, or a function, to set a
level by the name or code of the diagnostic, for options on a command line. A table lists the names
and codes.

Steps 8 and 9 of the [tutorial](../tutorial.md#step-8-checks) show both in every language.

## The limit for ambiguous input

A [GLR parser](rules.md#glr-parsers) follows all readings of its input, and there may be so many of
them that this takes very long. So it counts the reductions it makes (the alternatives it completes,
in all readings), and gives up when there are more than 200 for each token it has read, and for 1000
more: the parse fails with a syntax error, `too ambiguous: gave up after 245600 reductions`, at the
token it had come to. C++17 with `examples/cpp17/cpp17.polypact` takes about 10 per token. The parse
functions of a GLR parser take another limit than 200, or 0 for none:

| | |
|---|---|
| Python | `parse_program(text, glr_limit=1000)` |
| TypeScript | `parseProgram(text, { glrLimit: 1000 })` |
| Go | `ParseProgram(text, 1000)`: a last argument, which may be left out |
| Java | `parseProgram(text, 1000)`: the same. With it, features and levels cannot be left out |
| OCaml | `parse_program ~glr_limit:1000 text` |
| Rust | `arena.set_glr_limit(1000)`, for all parses into this arena |
| C++ | `arena.set_glr_limit(1000)`, the same |
| C | `x_arena_set_glr_limit(arena, 1000)`, the same, where `x` is the prefix of the parser |
| `polypact run` | `--glr-limit 1000` |

## Your own lexer

The `..._tokens` functions parse a list of tokens that you make yourself. A token has a kind (one of
the constants of the module), a value of the type that the spec gives the token, a location, and a
text for error messages. The last one has the kind end of input.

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

## The checkpoint API

<!-- soon: the parameter `watch` of offer and resume in Python is going away and is left out here; loop and loop_handle will come -->

The parse functions run from the beginning to the end of the input. With the checkpoint API your
program runs the parser, one step at a time, and can look at its state. Use it for completion in an
editor, for input that comes in pieces, or for tokens that depend on what has been parsed.

`start_program()` gives a *checkpoint*, which is one of:

| Checkpoint | The parser | Go on with |
|---|---|---|
| `InputNeeded` | needs the next token | `offer(token)` |
| `Shifting` | takes a token | `resume()` |
| `AboutToReduce` | completes an alternative and runs its action: before it reads the next token, if that makes no difference | `resume()` |
| `HandlingError` | has found an error | `resume()`, which [recovers](rules.md#recovery) |
| `Accepted` | is done, with a value and a list of errors | |
| `Rejected` | could not recover, with an error and a list of errors | |

`offer` and `resume` give the next checkpoint. The old one stays as it is, so you can go back to it
and try something else.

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
token NUM(int)       = /[0-9]+/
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
