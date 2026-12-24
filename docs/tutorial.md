# Tutorial: a calculator

This tutorial builds the parser of a small calculator language, one step at a time:

```text
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
```

Each step changes the spec, tries it with `polypact run`, which needs no generated code, and then
uses the generated parser from Python. The same programs in other languages are on pages of their
own: [C](tutorial/c.md), [C++](tutorial/cpp.md), [Go](tutorial/go.md), [Java](tutorial/java.md),
[OCaml](tutorial/ocaml.md), [Rust](tutorial/rust.md) and [TypeScript](tutorial/typescript.md). Read
the tutorial with the page of your language beside it, and skip the Python parts if you like.

You need the `polypact` command ([how to install it](../README.md#installation)) and, for the Python
parts, Python 3.10 or later. The spec as it is after step *N* is in the file
[`tutorial/stepN.polypact`](tutorial), so you can start anywhere.

1. [Tokens](#step-1-tokens)
2. [Rules](#step-2-rules)
3. [A syntax tree](#step-3-a-syntax-tree)
4. [Precedence](#step-4-precedence)
5. [Statements and locations](#step-5-statements-and-locations)
6. [Error messages](#step-6-error-messages)
7. [Recovery and repair](#step-7-recovery-and-repair)
8. [Checks](#step-8-checks)
9. [Features](#step-9-features)

## Step 1: tokens

A parser reads its input in two stages: a *lexer* cuts the text into tokens, and the parser proper
puts the tokens together. One spec describes both. Make a directory and write this file,
`calc.polypact`, in it:

```pact file=calc.polypact
grammar Calc

token NUM(int) = /[0-9]+/ -> parse_int($text)
skip /[ \t\r\n]+/

start program

rule program = | n=NUM -> n
```
<!-- state calc.polypact = docs/tutorial/step1.polypact -->

- `grammar Calc` names the generated module. It comes first in every spec.
- `token NUM(int) = /[0-9]+/ -> parse_int($text)` declares a token by a regular expression. It carries an `int`, made
  from the matched text.
- `skip` declares what is thrown away between tokens.
- `start program` says where parsing starts: at the rule `program`, which for now is a single
  number. Step 2 explains rules.

`polypact check` looks for mistakes, and `polypact run --tokens` shows what the lexer does. The input
is a file, or the text after `-e`:

```console
$ polypact check calc.polypact
calc.polypact: ok (0 warning(s))
$ polypact run calc.polypact --tokens --table -e '12 345'
1:1-1:3	NUM	"12"
1:4-1:7	NUM	"345"
1:7-1:7	end of input	""
```

Each line has the place of the token (from line 1, column 1, to just before line 1, column 3), its
kind and its text. `end of input` is a token too.

Without `--tokens` the input is parsed, and the value of `program` is printed:

```console
$ polypact run calc.polypact -e '12'
12
```

**From Python.** `polypact build` generates the parser, a single file without dependencies:

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (4 states, 2 productions)
```

```python file=tokens.py
import calc

for token in calc.tokenize("12 345"):
    print(token.loc, calc.TokenKind(token.kind).name, repr(token.text), token.value)
```

```console
$ python3 tokens.py
1:1-1:3 NUM '12' 12
1:4-1:7 NUM '345' 345
1:7-1:7 EOF '' None
```

In [C](tutorial/c.md#step-1) · [C++](tutorial/cpp.md#step-1) · [Go](tutorial/go.md#step-1) ·
[Java](tutorial/java.md#step-1) · [OCaml](tutorial/ocaml.md#step-1) ·
[Rust](tutorial/rust.md#step-1) · [TypeScript](tutorial/typescript.md#step-1)

## Step 2: rules

A rule has *alternatives*, each after a `|`. An alternative lists the symbols it is made of, tokens
and other rules, and ends with an *action* after `->`, which computes the value of the rule. This
spec calculates while it parses:

```pact file=calc.polypact
grammar Calc

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" "-" "*" "/" "(" ")"
skip /[ \t\r\n]+/

start program

rule program = | e=sum -> e

rule sum =
  | a=sum "+" b=product -> a + b
  | a=sum "-" b=product -> a - b
  | e=product           -> e

rule product =
  | a=product "*" b=operand -> a * b
  | a=product "/" b=operand -> a / b
  | e=operand               -> e

rule operand =
  | n=NUM         -> n
  | "-" e=operand -> -e
  | "(" e=sum ")" -> e
```
<!-- state calc.polypact = docs/tutorial/step2.polypact -->

- `token "+" "-" ...` declares tokens that are always spelled the same. Rules write them as they
  are.
- `a=sum` gives the value of a symbol a name for the action. A symbol without a name, such as `"+"`,
  is only matched.
- The rules nest as the operators bind: a `sum` is made of `product`s, and a `product` of
  `operand`s, so `1 + 2 * 3` is `1 + (2 * 3)`.
- Rules have no types to declare. polypact infers them from the actions, and checks that all
  alternatives of a rule agree: here all are `int`.

```console
$ polypact run calc.polypact -e '1 + 2 * (3 - -4)'
15
```

Actions are written in Pact too, the language of the whole spec, and not in Python or C, so the same
spec works for every target. Pact has no side effects. An action can fail, though, which is an error of the
input:

```console exit=1
$ polypact run calc.polypact -e '1 / 0'
<-e>:1:1: error: division by zero
```

**From Python.** For the start rule `program` there is a function `parse_program`:

```python file=calculate.py
import calc

print(calc.parse_program("1 + 2 * (3 - -4)"))
```

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (20 states, 11 productions)
$ python3 calculate.py
15
```

In [C](tutorial/c.md#step-2) · [C++](tutorial/cpp.md#step-2) · [Go](tutorial/go.md#step-2) ·
[Java](tutorial/java.md#step-2) · [OCaml](tutorial/ocaml.md#step-2) ·
[Rust](tutorial/rust.md#step-2) · [TypeScript](tutorial/typescript.md#step-2)

## Step 3: a syntax tree

Most parsers do not calculate. They build a tree of the input, for the rest of the program to work
on. The `type` declarations say what is in the tree:

```pact edit=calc.polypact before=token
type Op = Add | Sub | Mul | Div

type Expr =
  | Num(int)
  | Neg(Expr)
  | Bin { op: Op, lhs: Expr, rhs: Expr }

rule sum =
  | a=sum "+" b=product -> Bin { op: Add, lhs: a, rhs: b }
  | a=sum "-" b=product -> Bin { op: Sub, lhs: a, rhs: b }
  | e=product           -> e

rule product =
  | a=product "*" b=operand -> Bin { op: Mul, lhs: a, rhs: b }
  | a=product "/" b=operand -> Bin { op: Div, lhs: a, rhs: b }
  | e=operand               -> e

rule operand =
  | n=NUM         -> Num(n)
  | "-" e=operand -> Neg(e)
  | "(" e=sum ")" -> e
```
<!-- state calc.polypact = docs/tutorial/step3.polypact -->

(Put the types after `grammar Calc`, and replace the three rules. From here on, the tutorial shows
only what changes.)

An `Expr` is one of three things: a number, a negation, or a binary operation. `Num`, `Neg` and
`Bin` are its *constructors*. A constructor has its parts in parentheses, by position, or in braces,
by name. `Op` has only constructors without parts, so it is an enumeration.

```console
$ polypact run calc.polypact -e '1 + 2 * 3'
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
```

This notation for values, S-expressions, is the same in every target. `--json` prints JSON instead.

Actions are type-checked, so a mistake is found before any code is generated. Say the action for
`"-"` forgets that `Neg` takes an expression:

```pact file=wrong.polypact error
grammar Wrong

type Expr = Num(int) | Neg(Expr)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "-"

start expr

rule expr =
  | n=NUM     -> Num(n)
  | "-" n=NUM -> Neg(n)
```

```console exit=1
$ polypact check wrong.polypact
error: type mismatch: expected `Expr`, found `int`
  --> wrong.polypact:12:22
   |
12 |   | "-" n=NUM -> Neg(n)
   |                      ^

wrong.polypact: 1 error(s), 0 warning(s)
```

**From Python.** The types of the spec are classes of the generated module: an `Enum` for `Op`, and
for `Expr` a base class with a frozen dataclass for each constructor. Python's `match` takes them
apart:

```python file=evaluate.py
import calc
from calc import Bin, Expr, Neg, Num, Op


def evaluate(e: Expr) -> int:
    match e:
        case Num(n):
            return n
        case Neg(a):
            return -evaluate(a)
        case Bin(op, lhs, rhs):
            a, b = evaluate(lhs), evaluate(rhs)
            match op:
                case Op.Add:
                    return a + b
                case Op.Sub:
                    return a - b
                case Op.Mul:
                    return a * b
                case Op.Div:
                    return a // b
    raise AssertionError(e)


tree = calc.parse_program("1 + 2 * 3")
print(tree)
print(evaluate(tree))
```

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (20 states, 11 productions)
$ python3 evaluate.py
Bin(op=<Op.Add: 'Add'>, lhs=Num(_0=1), rhs=Bin(op=<Op.Mul: 'Mul'>, lhs=Num(_0=2), rhs=Num(_0=3)))
7
```

In [C](tutorial/c.md#step-3) · [C++](tutorial/cpp.md#step-3) · [Go](tutorial/go.md#step-3) ·
[Java](tutorial/java.md#step-3) · [OCaml](tutorial/ocaml.md#step-3) ·
[Rust](tutorial/rust.md#step-3) · [TypeScript](tutorial/typescript.md#step-3)

## Step 4: precedence

One rule for each level of operators gets tedious. A single rule reads better, but it is ambiguous.
Replace `sum`, `product` and `operand`:

```pact file=calc.polypact warns
grammar Calc

type Op = Add | Sub | Mul | Div

type Expr =
  | Num(int)
  | Neg(Expr)
  | Bin { op: Op, lhs: Expr, rhs: Expr }

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" "-" "*" "/" "(" ")"
skip /[ \t\r\n]+/

start program

rule program = | e=expr -> e

rule expr =
  | n=NUM              -> Num(n)
  | a=expr o=op b=expr -> Bin { op: o, lhs: a, rhs: b }
  | "-" e=expr         -> Neg(e)
  | "(" e=expr ")"     -> e

#[inline]
rule op = | "+" -> Add | "-" -> Sub | "*" -> Mul | "/" -> Div
```

polypact reports each place where the parser would have to guess, and shows an input that can be read
in two ways:

```console
$ polypact check calc.polypact
warning: shift/reduce conflict on `"+"`, `"-"`, `"*"`, `"/"` (resolved as shift)
  --> calc.polypact:20:5
   |
20 |   | a=expr o=op b=expr -> Bin { op: o, lhs: a, rhs: b }
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = note: reduce: expr -> expr "+" expr .
   = note: shift:  expr -> expr . "+" expr
   = note: shift:  expr -> expr . "-" expr
   = note: shift:  expr -> expr . "*" expr
   = note: shift:  expr -> expr . "/" expr
   = note: ambiguous: `expr "+" expr "+" expr` is both `[expr "+" expr] "+" expr` (reduce) and `expr "+" [expr "+" expr]` (shift)
   = note: declare precedences with `precedence = left ...  right ...` (and `#[prec(...)]`) to resolve it

warning: shift/reduce conflict on `"+"`, `"-"`, `"*"`, `"/"` (resolved as shift)
  --> calc.polypact:20:5
   |
20 |   | a=expr o=op b=expr -> Bin { op: o, lhs: a, rhs: b }
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = note: reduce: expr -> expr "-" expr .
   = note: shift:  expr -> expr . "+" expr
   = note: shift:  expr -> expr . "-" expr
   = note: shift:  expr -> expr . "*" expr
   = note: shift:  expr -> expr . "/" expr
   = note: ambiguous: `expr "-" expr "+" expr` is both `[expr "-" expr] "+" expr` (reduce) and `expr "-" [expr "+" expr]` (shift)
   = note: declare precedences with `precedence = left ...  right ...` (and `#[prec(...)]`) to resolve it

warning: shift/reduce conflict on `"+"`, `"-"`, `"*"`, `"/"` (resolved as shift)
  --> calc.polypact:20:5
   |
20 |   | a=expr o=op b=expr -> Bin { op: o, lhs: a, rhs: b }
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = note: reduce: expr -> expr "*" expr .
   = note: shift:  expr -> expr . "+" expr
   = note: shift:  expr -> expr . "-" expr
   = note: shift:  expr -> expr . "*" expr
   = note: shift:  expr -> expr . "/" expr
   = note: ambiguous: `expr "*" expr "+" expr` is both `[expr "*" expr] "+" expr` (reduce) and `expr "*" [expr "+" expr]` (shift)
   = note: declare precedences with `precedence = left ...  right ...` (and `#[prec(...)]`) to resolve it

warning: shift/reduce conflict on `"+"`, `"-"`, `"*"`, `"/"` (resolved as shift)
  --> calc.polypact:20:5
   |
20 |   | a=expr o=op b=expr -> Bin { op: o, lhs: a, rhs: b }
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = note: reduce: expr -> expr "/" expr .
   = note: shift:  expr -> expr . "+" expr
   = note: shift:  expr -> expr . "-" expr
   = note: shift:  expr -> expr . "*" expr
   = note: shift:  expr -> expr . "/" expr
   = note: ambiguous: `expr "/" expr "+" expr` is both `[expr "/" expr] "+" expr` (reduce) and `expr "/" [expr "+" expr]` (shift)
   = note: declare precedences with `precedence = left ...  right ...` (and `#[prec(...)]`) to resolve it

warning: shift/reduce conflict on `"+"`, `"-"`, `"*"`, `"/"` (resolved as shift)
  --> calc.polypact:21:5
   |
21 |   | "-" e=expr         -> Neg(e)
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = note: reduce: expr -> "-" expr .
   = note: shift:  expr -> expr . "+" expr
   = note: shift:  expr -> expr . "-" expr
   = note: shift:  expr -> expr . "*" expr
   = note: shift:  expr -> expr . "/" expr
   = note: ambiguous: `"-" expr "+" expr` is both `["-" expr] "+" expr` (reduce) and `"-" [expr "+" expr]` (shift)
   = note: declare precedences with `precedence = left ...  right ...` (and `#[prec(...)]`) to resolve it

calc.polypact: ok (5 warning(s))
```

A `precedence` declaration says which reading is right. The levels go from the loosest to the
tightest:

```pact edit=calc.polypact before=start
precedence =
  left  "+" "-"
  left  "*" "/"
  right UMINUS

rule expr =
  | n=NUM                      -> Num(n)
  | a=expr o=op b=expr         -> Bin { op: o, lhs: a, rhs: b }
  | #[prec(UMINUS)] "-" e=expr -> Neg(e)
  | "(" e=expr ")"             -> e
```
<!-- state calc.polypact = docs/tutorial/step4.polypact -->

- `left` makes `1 - 2 - 3` mean `(1 - 2) - 3`, `right` would make it `1 - (2 - 3)`, and `nonassoc`
  an error.
- An alternative has the precedence of the last token in it that has one. The sign of `-1` should
  bind tighter than the `-` of `2 - 1`, so that alternative gets a level of its own, by
  `#[prec(UMINUS)]`. `UMINUS` is no token, only a name.
- `#[inline]` puts the alternatives of `op` into the rule that uses it, as if there were an
  alternative `a=expr "+" b=expr`, one with `"-"`, and so on. Otherwise `a=expr o=op b=expr` would
  have no token in it, and so no precedence.

`#[prec]` and `#[inline]` are *attributes*. They say something about the declaration or the
alternative that follows.

```console
$ polypact check calc.polypact
calc.polypact: ok (0 warning(s))
$ polypact run calc.polypact -e '-1 * 2 - 3 - 4'
(Bin
  :op Sub
  :lhs (Bin :op Sub :lhs (Bin :op Mul :lhs (Neg (Num 1)) :rhs (Num 2)) :rhs (Num 3))
  :rhs (Num 4))
```

A spec can have tests, which `polypact test` runs. Add these at the end:

```pact edit=calc.polypact
test program "-1 * 2" = Bin { op: Mul, lhs: Neg(Num(1)), rhs: Num(2) }

test program "1 + " fails "after `+`"
```

```console
$ polypact test calc.polypact
calc.polypact:32:1: test program "-1 * 2" ... ok
calc.polypact:34:1: test program "1 + " ... ok
2 passed; 0 failed
```

**From Python.** The types have not changed, so the program of step 3 works with the new parser as
it is:

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (18 states, 9 productions)
$ python3 evaluate.py
Bin(op=<Op.Add: 'Add'>, lhs=Num(_0=1), rhs=Bin(op=<Op.Mul: 'Mul'>, lhs=Num(_0=2), rhs=Num(_0=3)))
7
```

## Step 5: statements and locations

A program shall now be a list of statements, with variables and comments:

```pact file=calc.polypact
grammar Calc

type Stmt =
  | Let(string, Expr)
  | Print(Expr)

type Op = Add | Sub | Mul | Div

type Expr =
  | Num(int)
  | Var(string)
  | Neg(Expr)
  | Bin { op: Op, lhs: Expr, rhs: Expr }

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z][a-z0-9_]*/
token "let" "print" "=" ";"
token "+" "-" "*" "/" "(" ")"
skip /[ \t\r\n]+/
skip /#[^\n]*/

precedence =
  left  "+" "-"
  left  "*" "/"
  right UMINUS

start program

rule program = | ss=stmt* -> ss

rule stmt =
  | "let" x=NAME "=" e=expr ";" -> Let(x, e)
  | "print" e=expr ";"          -> Print(e)

rule expr =
  | n=NUM                      -> Num(n)
  | x=NAME                     -> Var(x)
  | a=expr o=op b=expr         -> Bin { op: o, lhs: a, rhs: b }
  | #[prec(UMINUS)] "-" e=expr -> Neg(e)
  | "(" e=expr ")"             -> e

#[inline]
rule op = | "+" -> Add | "-" -> Sub | "*" -> Mul | "/" -> Div
```
<!-- state calc.polypact = docs/tutorial/step5.polypact -->

- `stmt*` is any number of statements. Its value is a `List<Stmt>`. There is also `stmt+` for one or
  more, `stmt?` for an optional one, and `separated_list(",", stmt)` ([the
  reference](reference/rules.md#lists-and-options) has them all).
- `let` also matches the pattern of `NAME`. Tokens spelled out in the spec win over patterns, so it
  is the keyword. The longest match goes first, so `letter` is a `NAME`.

Put this in `area.calc`:

```calc file=area.calc
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
print height / (width - 4);
```

```console
$ polypact run calc.polypact area.calc
[(Let "width" (Num 4))
  (Let "height" (Bin :op Mul :lhs (Var "width") :rhs (Num 3)))
  (Print (Bin :op Mul :lhs (Var "width") :rhs (Bin :op Add :lhs (Var "height") :rhs (Num 1))))
  (Print (Bin :op Div :lhs (Var "height") :rhs (Bin :op Sub :lhs (Var "width") :rhs (Num 4))))]
```

The last line of `area.calc` divides by zero. To say where, a program needs to know the place that a
part of the tree comes from. Every value of a type like `Stmt` and `Expr` has one, its *location*,
without any work in the spec. `run --json` shows them:

```console
$ polypact run calc.polypact -e 'print 7;' --json
[
  {
    "ctor": "Print",
    "args": [
      {
        "ctor": "Num",
        "args": [7],
        "loc": {
          "start": {"line": 1, "col": 7, "offset": 6},
          "end": {"line": 1, "col": 8, "offset": 7}
        }
      }
    ],
    "loc": {"start": {"line": 1, "col": 1, "offset": 0}, "end": {"line": 1, "col": 9, "offset": 8}}
  }
]
```

(An enumeration such as `Op` has no location, and a record type has one only if it declares a field
for it: [the reference](reference/rules.md#locations) says more.)

**From Python.** The location is the attribute `loc`:

```python file=interpret.py
import sys

import calc
from calc import Bin, Expr, Let, Neg, Num, Op, Print, Var


class CalcError(Exception):
    pass


def evaluate(e: Expr, names: dict[str, int]) -> int:
    match e:
        case Num(n):
            return n
        case Var(x):
            if x not in names:
                raise CalcError(f"{e.loc.start}: {x} is not defined")
            return names[x]
        case Neg(a):
            return -evaluate(a, names)
        case Bin(op, lhs, rhs):
            a, b = evaluate(lhs, names), evaluate(rhs, names)
            match op:
                case Op.Add:
                    return a + b
                case Op.Sub:
                    return a - b
                case Op.Mul:
                    return a * b
                case Op.Div:
                    if b == 0:
                        raise CalcError(f"{e.loc.start}: division by zero")
                    return a // b
    raise AssertionError(e)


names: dict[str, int] = {}
with open(sys.argv[1]) as f:
    program = calc.parse_program(f.read())
try:
    for s in program:
        match s:
            case Let(x, e):
                names[x] = evaluate(e, names)
            case Print(e):
                print(evaluate(e, names))
except CalcError as error:
    print(error)
```

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (29 states, 15 productions)
$ python3 interpret.py area.calc
52
4:7: division by zero
```

In [C](tutorial/c.md#step-5) · [C++](tutorial/cpp.md#step-5) · [Go](tutorial/go.md#step-5) ·
[Java](tutorial/java.md#step-5) · [OCaml](tutorial/ocaml.md#step-5) ·
[Rust](tutorial/rust.md#step-5) · [TypeScript](tutorial/typescript.md#step-5)

## Step 6: error messages

The parser has error messages already. polypact makes them from the grammar:

```console exit=1
$ polypact run calc.polypact -e 'print (1 + 2;'
<-e>:1:13: error: expected ")" before ";"; "(" at 1:7 has no matching ")"
```

```console exit=1
$ polypact run calc.polypact -e 'print 1 print 2;'
<-e>:1:9: error: expected ";" before "print"
```

```console exit=1
$ polypact run calc.polypact -e 'let x = ;'
<-e>:1:9: error: expected an expr after `let ... =`, found ";"
```

The messages use the names of the rules. Where a name does not read well, `#[name]` gives a better
one:

```pact edit=calc.polypact
#[name = "a statement"]
rule program = | ss=stmt* -> ss

#[name = "an expression"]
rule expr =
  | n=NUM                      -> Num(n)
  | x=NAME                     -> Var(x)
  | a=expr o=op b=expr         -> Bin { op: o, lhs: a, rhs: b }
  | #[prec(UMINUS)] "-" e=expr -> Neg(e)
  | "(" e=expr ")"             -> e
```
<!-- state calc.polypact = docs/tutorial/step6.polypact -->

```console exit=1
$ polypact run calc.polypact -e 'let x = ;'
<-e>:1:9: error: expected an expression after `let ... =`, found ";"
```

```console exit=1
$ polypact run calc.polypact -e 'x = 1;'
<-e>:1:1: error: expected a statement or end of input, found NAME
```

**From Python.** `parse_program` raises a `ParseError`, which has the message, the place, the token
that was found, and the tokens that were expected (for an editor's completion, say):

```python file=errors.py
import calc

try:
    calc.parse_program("let x = ;")
except calc.ParseError as error:
    print(error)
    print(error.loc.start.line, error.loc.start.col)
    print(error.message)
    print("found:", error.found)
    print("expected:", ", ".join(error.expected))
```

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (29 states, 15 productions)
$ python3 errors.py
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM, NAME, "-", "("
```

In [C](tutorial/c.md#step-6) · [C++](tutorial/cpp.md#step-6) · [Go](tutorial/go.md#step-6) ·
[Java](tutorial/java.md#step-6) · [OCaml](tutorial/ocaml.md#step-6) ·
[Rust](tutorial/rust.md#step-6) · [TypeScript](tutorial/typescript.md#step-6)

## Step 7: recovery and repair

So far an error means that there is no tree. The parser goes on after it, but only to look for more
errors. An editor, for example, wants to work with the rest of the program. The symbol `error` in a
rule says where to continue. It stands for whatever could not be parsed:

```pact edit=calc.polypact
type Stmt =
  | Let(string, Expr)
  | Print(Expr)
  | Bad(string)

rule stmt =
  | "let" x=NAME "=" e=expr ";" -> Let(x, e)
  | "print" e=expr ";"          -> Print(e)
  | e=error ";"                 -> Bad(e.message)
```

After an error in a statement, the parser drops what it has of the statement, and the input up to
the next `;`. The tree gets a `Bad` in its place. Put a program with mistakes in `wrong.calc`:

```calc file=wrong.calc
let a = 2
let b = a * ;
print (a + b;
print b;
```

```console exit=1
$ polypact run calc.polypact wrong.calc
wrong.calc:2:1: error: expected ";" before "let"
wrong.calc:3:13: error: expected ")" before ";"; "(" at 3:7 has no matching ")"
[(Bad "expected \";\" before \"let\"")
  (Bad "expected \")\" before \";\"; \"(\" at 3:7 has no matching \")\"")
  (Print (Var "b"))]
```

The first mistake, a missing `;`, cost the parser the whole second line, and so it did not see the
mistake there. Often it is better to assume what is missing. The attribute `#[repair]` makes the
parser look for a small change that lets it go on, by inserting, deleting or replacing tokens,
before it falls back to `error`:

```pact edit=calc.polypact
#[repair]
grammar Calc

type Expr =
  | Num(int)
  | Var(string)
  | Neg(Expr)
  | Bin { op: Op, lhs: Expr, rhs: Expr }
  | Missing

#[name = "an expression"]
#[missing = Missing]
rule expr =
  | n=NUM                      -> Num(n)
  | x=NAME                     -> Var(x)
  | a=expr o=op b=expr         -> Bin { op: o, lhs: a, rhs: b }
  | #[prec(UMINUS)] "-" e=expr -> Neg(e)
  | "(" e=expr ")"             -> e
```
<!-- state calc.polypact = docs/tutorial/step7.polypact -->

A token like `;` can be inserted as it is. A rule can be inserted if `#[missing = ...]` says what
its value is then. Here a missing expression becomes `Missing`.

```console exit=1
$ polypact run calc.polypact wrong.calc
wrong.calc:2:1: error: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: error: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: error: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
[(Let "a" (Num 2))
  (Let "b" (Bin :op Mul :lhs (Var "a") :rhs Missing))
  (Print (Bin :op Add :lhs (Var "a") :rhs (Var "b")))
  (Print (Var "b"))]
```

Now all three mistakes are reported, and the tree has all four statements.

**From Python.** `parse_program` still raises a `ParseError`, but it has the tree as well:

```python file=recover.py
import calc

with open("wrong.calc") as f:
    source = f.read()
try:
    program = calc.parse_program(source)
except calc.ParseError as e:
    for error in e.errors:
        print(f"wrong.calc:{error.loc.start}: {error.message}")
    program = e.value
if program is not None:
    print(len(program), "statements")
```

`value` is `None` if there is no tree.

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (31 states, 17 productions)
$ python3 recover.py
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

In [C](tutorial/c.md#step-7) · [C++](tutorial/cpp.md#step-7) · [Go](tutorial/go.md#step-7) ·
[Java](tutorial/java.md#step-7) · [OCaml](tutorial/ocaml.md#step-7) ·
[Rust](tutorial/rust.md#step-7) · [TypeScript](tutorial/typescript.md#step-7)

## Step 8: checks

Some mistakes are not a matter of grammar. `print x;` is wrong only if no `let x` comes before. Step
5 found this in Python while the program ran. A *check* in the spec finds it right after parsing,
for every target:

```pact edit=calc.polypact
#[name = "a statement"]
#[check(check_program)]
rule program = | ss=stmt* -> ss

diagnostic(CALC001) UndefinedName(string)
diagnostic(CALC002) DivisionByZero

fn check_program(ss: List<Stmt>) -> () = check_stmts(ss, map_empty())

fn check_stmts(ss: List<Stmt>, defined: Map<string, bool>) -> () =
  match ss with
  | [] -> ()
  | [Let(x, e), ..rest] -> check_expr(e, defined); check_stmts(rest, map_set(defined, x, true))
  | [Print(e), ..rest] -> check_expr(e, defined); check_stmts(rest, defined)
  | [Bad(_), ..rest] -> check_stmts(rest, defined)

fn check_expr(e: Expr, defined: Map<string, bool>) -> () =
  match e with
  | Var(x) ->
      match map_get(defined, x) with
      | Some(_) -> ()
      | None -> error(UndefinedName(x), "`" ++ x ++ "` is not defined", loc: loc_of(e))
  | Neg(a) -> check_expr(a, defined)
  | Bin { op, lhs, rhs } ->
      check_expr(lhs, defined)
      check_expr(rhs, defined)
      match (op, rhs) with
      | (Div, Num(0)) -> warning(DivisionByZero, "division by zero", loc: loc_of(e))
      | _ -> ()
  | Num(_) | Missing -> ()
```
<!-- state calc.polypact = docs/tutorial/step8.polypact -->

- `#[check(check_program)]` on a start rule runs the function on the value of each parse.
- `fn` declares a function. Its parameters and result have types. `()` is the type, and the value,
  of nothing.
- `match` takes a value apart. The compiler checks that the arms cover every case.
- Variables cannot change. `check_stmts` hands the names defined so far, a `Map`, on to the rest of
  the list. Functions may call themselves on parts of their argument only, so every check ends.
- `error(...)` and `warning(...)` report a *diagnostic*, with a message and a location. `diagnostic`
  declares the kinds, here with a code for each. `a; b` does one thing after the other.

```console exit=1
$ polypact run calc.polypact -e 'let a = 2; print a + b; print a / 0;'
<-e>:1:22: error[CALC001]: `b` is not defined
<-e>:1:31: warning[CALC002]: division by zero
[(Let "a" (Num 2))
  (Print (Bin :op Add :lhs (Var "a") :rhs (Var "b")))
  (Print (Bin :op Div :lhs (Var "a") :rhs (Num 0)))]
```

The user of the parser can change the level of a kind of diagnostic, by its code or its name, or
turn it off (`none`):

```console
$ polypact run calc.polypact -e 'let a = 2; print a + b; print a / 0;' -W undefined-name=warning -W CALC002=none
<-e>:1:22: warning[CALC001]: `b` is not defined
[(Let "a" (Num 2))
  (Print (Bin :op Add :lhs (Var "a") :rhs (Var "b")))
  (Print (Bin :op Div :lhs (Var "a") :rhs (Num 0)))]
```

**From Python.** A report at the level of an error makes `parse_program` raise a `ParseError`, which has the
reports in `diagnostics`. If there are only warnings, it returns the tree. To see these, give it a list for
the `reports`. The levels are another parameter:

```python file=diagnose.py
import calc

SOURCE = "let a = 2; print a + b; print a / 0;"

try:
    calc.parse_program(SOURCE)
except calc.ParseError as e:
    for report in e.diagnostics:
        print(f"{report.loc.start}: {report.level.value}: {report.message}")
        match report.diagnostic:
            case calc.UndefinedName(name):
                print("  the name is", name)

levels = calc.Levels(undefined_name=calc.Level.WARNING, division_by_zero=calc.Level.NONE)
warnings: list[calc.Report] = []
program = calc.parse_program(SOURCE, levels=levels, reports=warnings)
print(len(program), "statements,", len(warnings), "warning")
```

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (31 states, 17 productions)
$ python3 diagnose.py
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
3 statements, 1 warning
```

In [C](tutorial/c.md#step-8) · [C++](tutorial/cpp.md#step-8) · [Go](tutorial/go.md#step-8) ·
[Java](tutorial/java.md#step-8) · [OCaml](tutorial/ocaml.md#step-8) ·
[Rust](tutorial/rust.md#step-8) · [TypeScript](tutorial/typescript.md#step-8)

## Step 9: features

Languages have versions and dialects. *Features* describe them in one spec, and the user of the
parser chooses. Say our calculator has an optional operator `**`, and comments that start with `#`
or with `//`:

```pact edit=calc.polypact before=type warns
feature power
feature comments = | hash | slashes

type Op = Add | Sub | Mul | Div | Pow
```

`power` is on or off, and off unless told otherwise. `comments` has one of two values, by default
the first. The attribute `#[when(...)]` makes tokens, rules and alternatives depend on them:

```pact edit=calc.polypact before=precedence
token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z][a-z0-9_]*/
token "let" "print" "=" ";"
token "+" "-" "*" "/" "(" ")"
skip /[ \t\r\n]+/

#[when(power)]
token "**"

#[when(comments == hash)]
skip /#[^\n]*/

#[when(comments == slashes)]
skip /\/\/[^\n]*/

precedence =
  left  "+" "-"
  left  "*" "/"
  right UMINUS
  right "**"

#[inline]
rule op = | "+" -> Add | "-" -> Sub | "*" -> Mul | "/" -> Div | #[when(power)] "**" -> Pow
```
<!-- state calc.polypact = docs/tutorial/step9.polypact -->

(The `skip` for comments is no longer in the first group.) Where a feature is off, it is as if its
parts had never been written: without `power`, `**` is two `*` tokens, and a syntax error.

```console
$ polypact run calc.polypact -e 'print 2 ** 3 ** 2;  // 512' -F power -F comments=slashes
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Bin :op Pow :lhs (Num 3) :rhs (Num 2))))]
```

polypact makes a table for each combination of features, and checks all of them.

**From Python.** The generated module holds all combinations, and the parse functions take the one
to use:

```python file=features.py
import calc
from calc import Comments, Features

features = Features(power=True, comments=Comments.SLASHES)
program = calc.parse_program("print 2 ** 10;  // 1024", features=features)
print(calc.to_sexp(program))
```

```console
$ polypact build calc.polypact --target python
wrote ./calc.py (64 states in 2 tables, 18 productions)
$ python3 features.py
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```

In [C](tutorial/c.md#step-9) · [C++](tutorial/cpp.md#step-9) · [Go](tutorial/go.md#step-9) ·
[Java](tutorial/java.md#step-9) · [OCaml](tutorial/ocaml.md#step-9) ·
[Rust](tutorial/rust.md#step-9) · [TypeScript](tutorial/typescript.md#step-9)

## Where to go from here

- The [reference](reference/README.md) describes Pact, the command line and the API of
  each target.
- [`examples/`](../examples) has larger specs: C from C89 to C23
  ([`c.polypact`](../examples/c/c.polypact)), its preprocessor
  ([`c_pp.polypact`](../examples/c/c_pp.polypact)) and C++17
  ([`cpp17.polypact`](../examples/cpp17/cpp17.polypact)), whose grammar is ambiguous and uses a [GLR
  parser](reference/rules.md#glr-parsers).
- `polypact run --trace` prints each step of the parser, which helps when a grammar does not do what
  you expect.
