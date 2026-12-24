# Pact, the action language

Actions, functions, checks and the values in tests are written in Pact, a small functional language.
It is pure: an expression has a value, and nothing else happens. Variables do not change, there are
no loops, and every evaluation ends. So polyacc can check the actions, and translate them to every
target with the same result.

```pact file=shapes.polyacc
grammar Shapes

type Shape =
  | Circle(int)
  | Rect { width: int, height: int }

token NUM(int) = /[0-9]+/
token "circle" "x"
skip / /

start shape
start size

rule shape =
  | "circle" r=NUM -> Circle(r)
  | w=NUM "x" h=NUM ->
      if w == 0 || h == 0 then
        fail("a side is 0")
      else
        let (a, b) = sorted(w, h)
        Rect { width: a, height: b }

rule size = | s=shape -> area(s)

fn sorted(a: int, b: int) -> (int, int) = if a <= b then (a, b) else (b, a)

fn area(s: Shape) -> int =
  match s with
  | Circle(r) -> 355 * r * r / 113
  | Rect { width, height } -> width * height
```

```console
$ polyacc run shapes.polyacc -e '4 x 3'
(Rect :width 3 :height 4)
$ polyacc run shapes.polyacc --start size -e 'circle 10'
314
```

- [Expressions](#expressions)
- [Operators](#operators)
- [`let` and `if`](#let-and-if)
- [`match` and patterns](#match-and-patterns)
- [Functions](#functions)
- [Built-in functions](#built-in-functions)
- [Maps](#maps)
- [Errors](#errors)
- [Checks](#checks)

## Expressions

| Expression | Value |
|---|---|
| `12`, `1.5`, `"text"`, `true`, `false`, `()` | [Literals](spec.md#lexical-structure) |
| `x` | A variable: a symbol of the alternative, a parameter, or bound by `let` or `match` |
| `Num(1)`, `Red`, `Some(x)`, `None` | A constructor with its fields, by position |
| `Rect { width: 1, height: h }` | A constructor or a record with its fields, by name |
| `Rect { width, height }` | The same as `Rect { width: width, height: height }` |
| `{ r with name: "x" }` | A copy of the record `r` with some fields replaced |
| `r.name` | A field of a record |
| `(a, b)` | A tuple |
| `[a, b, c]` | A list |
| `[a, b, ..rest]` | A list: `a`, `b` and then the elements of the list `rest` |
| `f(a, b)` | A call of a [built-in](#built-in-functions), your own [function](#functions), an [extern](spec.md#extern) or an [effect operation](effects.md) |
| `let p = a`, and `b` on the next line; `let p = a in b` | [`let`](#let-and-if) |
| `if a then b else c` | [`if`](#let-and-if) |
| `match a with ...` | [`match`](#match-and-patterns) |
| `$loc`, `$loc(x)` | The [location](rules.md#locations) of the alternative, or of a symbol; in actions only |
| `a + b`, `!a`, ... | [Operators](#operators) |
| `a`, and `b` on the next line; `a; b` | `b`, after `a`, which has the type `()`. For [reports](#checks) and [effects](effects.md) |
| `fail("message")`, `fail("message", loc: l)` | [An error](#errors) |

Arguments are evaluated from left to right. Types are inferred inside an expression, and nothing is
converted automatically.

## Operators

From the loosest to the tightest:

| Operators | On | Notes |
|---|---|---|
| `;` | | `a; b; c` |
| `\|\|` | `bool` | Evaluates the right side only if needed |
| `&&` | `bool` | The same |
| `\|` | `int` | Bitwise or |
| `^` | `int` | Bitwise exclusive or |
| `&` | `int` | Bitwise and |
| `==` `!=` | `int`, `float`, `bool`, `string`, enumerations | Do not chain |
| `<` `<=` `>` `>=` | `int` | Do not chain |
| `++` | strings, lists | Joins two of the same type |
| `<<` `>>` | `int` | `>>` keeps the sign |
| `+` `-` | `int` | |
| `*` `/` `%` | `int` | |
| `!` `-` `~` before an operand | `bool`; `int`; `int` | Not, negation, bitwise not |
| `.name` | records | |

This is the precedence of C. So `a & 1 == 0` is `a & (1 == 0)`, which has a type error. Write
`(a & 1) == 0`.

**Integers** have 64 bits in every target (but see [OCaml](ocaml.md#integers)). `+`, `-` and `*`
wrap around. `/` rounds toward zero, and `%` has the sign of the left side: `-7 / 2` is `-3` and
`-7 % 2` is `-1`. A division by zero, a shift by less than 0 or more than 63 bits, and
`(-9223372036854775807 - 1) / -1` are [errors](#errors).

There is no arithmetic on `float`.

## `let` and `if`

<!-- context
grammar T
token NUM(int) = /[0-9]+/
start s
-->
```pact
rule s =
  | a=NUM b=NUM ->
      let sum = a + b
      let (low, high) = if a < b then (a, b) else (b, a)
      let empty: List<int> = []
      (sum, high - low, empty)
```

`let` takes a [pattern](#match-and-patterns) that always matches, such as a name, `_`, or a tuple of
names. It holds for the lines below it in the same [block](spec.md#layout). On one line, write
`let p = a in b`. A type is needed only where nothing else determines it. `if` always has an `else`, and both
sides have the same type.

On one line, `let`, `if` and `match` reach as far to the right as possible. The exception is `;` after `else`:
`if a then b else c; d` is `(if a then b else c); d`.

## `match` and patterns

`match` compares a value with the patterns of its arms, from the first to the last, and takes the
first that matches.

<!-- context
grammar T
token "x"
start s
rule s = | "x" -> simplify(Num(1))
type Op = Add | Mul
type Expr =
  | Num(int)
  | Var(string)
  | Bin { op: Op, lhs: Expr, rhs: Expr }
-->
```pact
fn simplify(e: Expr) -> Expr =
  match e with
  | Bin { op: Add, lhs: Num(0), rhs: x } | Bin { op: Add, lhs: x, rhs: Num(0) } -> x
  | Bin { op: Mul, lhs: Num(a), rhs: Num(b) } if a < 1000 && b < 1000 -> Num(a * b)
  | Bin { op: Mul, lhs: zero @ Num(0), .. } -> zero
  | _ -> e
```

| Pattern | Matches |
|---|---|
| `x` | Anything, and binds it to `x` |
| `_` | Anything |
| `12`, `"text"`, `true`, `false`, `()` | This value. (Not negative numbers or floats) |
| `Num(p)`, `Red`, `Some(p)`, `None` | This constructor, if its fields match |
| `Num(..)` | This constructor, whatever its fields are |
| `Bin { op: p, lhs }` | The same with names. `lhs` alone is `lhs: lhs`. All fields have to be there ... |
| `Bin { op: p, .. }` | ... unless `..` says that there are more |
| `(p, q)` | A tuple |
| `[]`, `[p, q]` | A list with exactly these elements |
| `[p, ..rest]`, `[p, ..]` | A list that starts so. `rest` is the rest |
| `x @ p` | What `p` matches, and binds it to `x` |
| `p \| q` | What one of them matches. Both have to bind the same names |

- `pattern if condition -> ...` takes the arm only if the condition is true.
- polyacc checks that the arms cover all values, and shows one that they miss. It warns of arms that
  can never be taken.
- A `match` can be nested in an arm. The arms of each stand below each other, those of the inner one
  further to the right: a `|` at the start of a line belongs to the `match` with its column. On one
  line, a `|` belongs to the innermost `match`, so put a nested one in parentheses there.

<!-- context
grammar T
token "x"
start s
rule s = | "x" -> both(None, None)
-->
```pact
fn both(a: Option<int>, b: Option<int>) -> int =
  match a with
  | Some(x) ->
      match b with
      | Some(y) -> x + y
      | None -> x
  | None -> match b with Some(y) -> y | None -> 0
```

A missing case is an error:

```pact file=missing.polyacc error
grammar Missing

type Color = Red | Green | Blue

token "x"

start s

rule s = | "x" -> name(Red)

fn name(c: Color) -> string =
  match c with
  | Red -> "red"
  | Green -> "green"
```

```console exit=1
$ polyacc check missing.polyacc
error: this `match` is not exhaustive
  --> missing.polyacc:12:3
   |
12 |   match c with
   |   ^^^^^^^^^^^^
   = note: for example, `Blue` is not matched

missing.polyacc: 1 error(s), 0 warning(s)
```

## Functions

<!-- context
grammar T
token "x"
start s
rule s = | "x" -> (total([1, 2]), depth(Leaf))
type Tree = Leaf | Node(Tree, Tree)
-->
```pact
fn total(xs: List<int>) -> int = add_all(xs, 0)

fn add_all(xs: List<int>, sum: int) -> int =
  match xs with
  | [] -> sum
  | [x, ..rest] -> add_all(rest, sum + x)

fn depth(t: Tree) -> int =
  match t with
  | Leaf -> 0
  | Node(a, b) -> 1 + max(depth(a), depth(b))

fn max(a: int, b: int) -> int = if a > b then a else b
```

- Parameters and the result have types. Functions can be used before they are declared.
- Functions are not values: they can be called, but not passed on.
- `$loc` is not available in functions. Pass it as an argument of type `loc`.
- A function may call itself, or several functions each other, but only on a **part** of an argument
  that `match` or `let` took out of it, like `rest`, `a` and `b` above. That is why every evaluation
  ends. polyacc rejects anything else:

```pact file=endless.polyacc error
grammar Endless

token NUM(int) = /[0-9]+/

start s

rule s = | n=NUM -> count(n)

fn count(n: int) -> int = if n == 0 then 0 else 1 + count(n - 1)
```

```console exit=1
$ polyacc check endless.polyacc
error: this recursive call to `count` is not structural
  --> endless.polyacc:9:53
  |
9 | fn count(n: int) -> int = if n == 0 then 0 else 1 + count(n - 1)
  |                                                     ^^^^^^^^^^^^
   = note: a recursive call must pass, at a fixed parameter position, a variable bound by a pattern inside a `match` on that parameter (a strict part of it), e.g. `| [x, ..rest] -> f(rest)`; this keeps every function terminating

endless.polyacc: 1 error(s), 0 warning(s)
```

A function that calls itself as the last thing it does, like `add_all`, runs as a loop. Others need
stack for each level. For a long list, write the function in the first way, with the result so far
as a parameter.

## Built-in functions

| Function | Result |
|---|---|
| `parse_int(s: string) -> int` | The number that `s` is in decimal, perhaps after a `-`. An [error](#errors) if it is none, or too large |
| `parse_float(s: string) -> float` | The same for floats, also `1e3`, and after a `+` |
| `int_to_string(n: int) -> string` | `n` in decimal |
| `concat(xs: List<string>) -> string` | The strings joined |
| `chars(s: string) -> List<string>` | The characters of `s` (code points), each as a string |
| `char_code(s: string) -> int` | The code point of the first character of `s`, `-1` for `""` |
| `char_of(n: int) -> string` | The character with the code point `n`, U+FFFD if there is none |
| `len(xs: List<T>) -> int` | The number of elements |
| `reverse(xs: List<T>) -> List<T>` | The list backwards |
| `loc_of(x: T) -> loc` | The [location](rules.md#locations) of `x`, a value of a variant type |
| `at(l: loc, x: T) -> T` | `x`, a value of a variant type, with the location `l` |
| `same_start(l: loc, m: loc) -> bool` | Whether two locations begin at the same place |
| `trace(x: T) -> T` | `x`. `polyacc run` also prints it, for debugging |
| `map_empty() -> Map<K, V>` | [A map](#maps) without entries |
| `map_get(m: Map<K, V>, k: K) -> Option<V>` | The value for `k` |
| `map_set(m: Map<K, V>, k: K, v: V) -> Map<K, V>` | `m` with the value `v` for `k` |
| `map_remove(m: Map<K, V>, k: K) -> Map<K, V>` | `m` without a value for `k` |

Your functions, externs and effect operations cannot have these names. An example that reads the
escapes of a string:

```pact file=strings.polyacc
grammar Strings

token STRING(string) = /"([^"\\]|\\.)*"/

start s

rule s = | s=STRING -> unescape(chars(s), [])

fn unescape(cs: List<string>, done: List<string>) -> string =
  match cs with
  | [] -> concat(reverse(done))
  | ["\\", "n", ..rest] -> unescape(rest, ["\n", ..done])
  | ["\\", c, ..rest] -> unescape(rest, [c, ..done])
  | ["\"", ..rest] -> unescape(rest, done)
  | [c, ..rest] -> unescape(rest, [c, ..done])
```

```console
$ polyacc run strings.polyacc -e '"a\"b\n\\"'
"a\"b\n\\"
```

## Maps

<!-- context
grammar T
token NAME(string) = /[a-z]+/
skip / /
start s
-->
```pact
rule s = | xs=NAME* -> count(xs, map_empty())

fn count(xs: List<string>, seen: Map<string, int>) -> Map<string, int> =
  match xs with
  | [] -> seen
  | [x, ..rest] ->
      let n = match map_get(seen, x) with Some(n) -> n | None -> 0
      count(rest, map_set(seen, x, n + 1))
```

Maps are values like all others: `map_set` makes a new one, and the old one stays as it was. Keys
are of type `int`, `string`, `bool` or an enumeration. Maps cannot be compared or matched, and there
is no function that lists the entries.

Python cannot represent an option of an option, and so no map whose values are options either. Do
without `Option<Option<T>>` and `Map<K, Option<V>>` in a spec for this target.
`polyacc build` rejects them in the types of the tree and of functions.

## Errors

`fail("message")` ends the evaluation with an error of the input. In an action it is a syntax error
with this message, at the location of the alternative. The parser stops there or
[recovers](rules.md#recovery), as for other errors. `fail` can stand in for a value of any type.
`loc:` gives the error another [location](rules.md#locations), such as `$loc(x)` for the symbol `x`,
or `loc_of(e)` for the value `e`.

```pact file=dates.polyacc
grammar Dates

type Date = { month: int, day: int }

token NUM(int) = /[0-9]+/
token "/"

start date

rule date =
  | m=NUM "/" d=NUM ->
      if m < 1 || m > 12 then
        fail("there is no month " ++ int_to_string(m))
      else if d < 1 || d > 31 then
        fail("there is no day " ++ int_to_string(d), loc: $loc(d))
      else
        Date { month: m, day: d }
```

```console exit=1
$ polyacc run dates.polyacc -e '13/1'
<-e>:1:1: error: there is no month 13
```

```console exit=1
$ polyacc run dates.polyacc -e '12/32'
<-e>:1:4: error: there is no day 32
```

`parse_int`, `parse_float`, some [operators](#operators) and externs can fail in the same way.

## Checks

A check looks at the whole tree after parsing, and reports what is wrong with it: a name that is not
defined, a `break` outside a loop.

```pact file=checks.polyacc
grammar Checks

type Item = Def(string, int) | Use(string)

diagnostic(CH01) UnknownName(string)
diagnostic(CH02) SmallNumber { name: string, value: int }

token NAME(string) = /[a-z]+/
token NUM(int)     = /[0-9]+/
token "=" ";"
skip /[ \n]+/

start items

#[check(check_items)]
rule items = | xs=item* -> xs

rule item =
  | x=NAME "=" n=NUM ";" -> Def(x, n)
  | x=NAME ";"           -> Use(x)

fn check_items(xs: List<Item>) -> () = check_rest(xs, map_empty())

fn check_rest(xs: List<Item>, known: Map<string, bool>) -> () =
  match xs with
  | [] -> ()
  | [d @ Def(x, n), ..rest] ->
      if n < 10 then
        warning(SmallNumber { name: x, value: n }, "a small number", loc: loc_of(d))
      else
        ()
      check_rest(rest, map_set(known, x, true))
  | [u @ Use(x), ..rest] ->
      match map_get(known, x) with
      | Some(_) -> ()
      | None -> error(UnknownName(x), "unknown name " ++ x, loc: loc_of(u))
      check_rest(rest, known)
```

```console exit=1
$ polyacc run checks.polyacc -e 'a = 5; a; b;'
<-e>:1:1: warning[CH02]: a small number
<-e>:1:11: error[CH01]: unknown name b
[(Def "a" 5) (Use "a") (Use "b")]
```

`#[check(f)]` before a start rule names a function from the type of the rule to `()`. The parse
functions run it on their result.

**Reports.** The function, and those it calls, can report something:

| Call | Reports |
|---|---|
| `error(d, "message", loc: l)` | an error |
| `warning(d, "message", loc: l)` | a warning |
| `none(d, "message", loc: l)` | nothing, unless the user of the parser turns this diagnostic on |

- `d` is a value of the type `Diagnostic`. It can be left out, `error("message", loc: l)`. Then the
  user cannot change its level.
- `loc: l` can be left out too, but then the report is at the start of the input.
- The value of a report is `()`, so several can be [steps](spec.md#layout) of a block. A report does not end the check,
  but `fail` does.
- Reports cannot be made in actions, only in checks.

**Diagnostics.** `diagnostic(CH01) UnknownName(string)` declares a constructor of the type
`Diagnostic`, with fields like those of a variant type. The code in parentheses is optional. The
codes of a spec have the same letters and the same number of digits. A program that uses the parser
gets the values, and can look at their fields.

**Levels.** The user of a parser can give each diagnostic another level, `none`, `warning` or
`error`, by its code or its name. The name is that of the constructor in small letters with dashes,
`unknown-name`:

```console
$ polyacc run checks.polyacc -e 'a = 5; a; b;' -W unknown-name=warning -W CH02=none
<-e>:1:11: warning[CH01]: unknown name b
[(Def "a" 5) (Use "a") (Use "b")]
```

An error makes the parse fail, a warning does not. [In the generated
parsers](api.md#features-and-levels), levels are an argument of the parse functions.

Features are not visible in checks. [Put them in the tree](spec.md#feature) if a check depends on
them.
