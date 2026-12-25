# Expressions

The expressions of Pact, in actions, functions, checks and tests, are a small functional language.
It is pure: an expression has a value, and nothing else happens. Variables do not change, there are
no loops, and every evaluation ends. So polypact can check the actions, and translate them to every
target with the same result.

```pact file=shapes.polypact
grammar Shapes

type Shape =
  | Circle(int)
  | Rect { width: int, height: int }

token NUM(int) = /[0-9]+/ -> parse_int($text)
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
$ polypact run shapes.polypact -e '4 x 3'
(Rect :width 3 :height 4)
$ polypact run shapes.polypact --start size -e 'circle 10'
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
token NUM(int) = /[0-9]+/ -> parse_int($text)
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
- polypact checks that the arms cover all values, and shows one that they miss. It warns of arms that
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

```pact file=missing.polypact error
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
$ polypact check missing.polypact
error: this `match` is not exhaustive
  --> missing.polypact:12:3
   |
12 |   match c with
   |   ^^^^^^^^^^^^
   = note: for example, `Blue` is not matched

missing.polypact: 1 error(s), 0 warning(s)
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
  ends. polypact rejects anything else:

```pact file=endless.polypact error
grammar Endless

token NUM(int) = /[0-9]+/ -> parse_int($text)

start s

rule s = | n=NUM -> count(n)

fn count(n: int) -> int = if n == 0 then 0 else 1 + count(n - 1)
```

```console exit=1
$ polypact check endless.polypact
error: this recursive call to `count` is not structural
  --> endless.polypact:9:53
  |
9 | fn count(n: int) -> int = if n == 0 then 0 else 1 + count(n - 1)
  |                                                     ^^^^^^^^^^^^
   = note: a recursive call must pass, at a fixed parameter position, a variable bound by a pattern inside a `match` on that parameter (a strict part of it), e.g. `| [x, ..rest] -> f(rest)`; this keeps every function terminating

endless.polypact: 1 error(s), 0 warning(s)
```

A function that calls itself as the last thing it does, like `add_all`, runs as a loop. Others need
stack for each level. For a long list, write the function in the first way, with the result so far
as a parameter.

## Built-in functions

Numbers and strings:

| Function | Result |
|---|---|
| `parse_int(s: string) -> int` | The number that `s` is in decimal, perhaps after a `-`. An [error](#errors) if it is none, or too large |
| `parse_int(s, base: n)` | The same in base `n`, 2 to 36. There is no prefix in `s`, such as `0x`, and no `_` |
| `parse_float(s: string) -> float` | The same for floats, also `1e3`, and after a `+` |
| `parse_float(s, base: 16)` | A float in hexadecimal, `1.8p3`, perhaps after `0x`. The exponent after the `p` is a power of two in decimal, and may be left out |
| `int_to_float(n: int) -> float` | The float nearest to `n` |
| `int_to_string(n: int) -> string` | `n` in decimal |
| `float_to_string(x: float) -> string` | The shortest decimal number that is read as `x`: `1.0`, `5e-324`, `inf` |
| `unescape(s: string) -> string` | `s` with its [escapes](#escapes) replaced. An error if there is an unknown one |
| `chars(s: string) -> List<string>` | The characters of `s` (code points), each as a string |
| `char_code(s: string) -> int` | The code point of the first character of `s`, `-1` for `""` |
| `char_of(n: int) -> string` | The character with the code point `n`, U+FFFD if there is none |
| `len(s: string) -> int` | The number of characters |
| `slice(s: string, from: int, to: int) -> string` | The characters from position `from` up to `to`, without the one at `to`. Positions begin at 0; a negative one counts from the end. Without `to`, up to the end. Positions outside of `s` mean its start or end |
| `contains(s: string, t: string) -> bool` | Whether `t` is in `s` |
| `starts_with(s: string, t: string) -> bool`<br>`ends_with(s: string, t: string) -> bool` | Whether `s` begins, or ends, with `t` |
| `replace(s: string, t: string, u: string) -> string` | `s` with `u` in place of each `t`, from left to right. For `t` = `""`, `s` |
| `remove(s: string, t: string) -> string` | `replace(s, t, "")` |
| `trim(s: string) -> string`<br>`trim_start(s: string) -> string`<br>`trim_end(s: string) -> string` | `s` without the white space at both ends, or one: spaces, `\t`, `\n`, `\r`, `\v` and `\f` |
| `to_lower(s: string) -> string`<br>`to_upper(s: string) -> string` | `s` with its ASCII letters in lower, or upper, case. Others stay |
| `split(s: string, by: string) -> List<string>` | The parts of `s` between each `by`. At least one, `[""]` for `""`. For `by` = `""`, `[s]` |
| `join(xs: List<string>, by: string) -> string` | The strings joined, with `by` between them |
| `concat(xs: List<string>) -> string` | The strings joined |

Lists, for which there are also [comprehensions](#list-comprehensions):

| Function | Result |
|---|---|
| `len(xs: List<T>) -> int` | The number of elements |
| `reverse(xs: List<T>) -> List<T>` | The list backwards |
| `first(xs: List<T>) -> Option<T>`<br>`last(xs: List<T>) -> Option<T>` | The first, or last, element, `None` for `[]` |
| `contains(xs: List<T>, x: T) -> bool` | Whether an element `== x`. `T` is a type with `==` |

Others:

| Function | Result |
|---|---|
| `loc_of(x: T) -> loc` | The [location](rules.md#locations) of `x`, a value of a variant type |
| `at(l: loc, x: T) -> T` | `x`, a value of a variant type, with the location `l` |
| `same_start(l: loc, m: loc) -> bool` | Whether two locations begin at the same place |
| `trace(x: T) -> T` | `x`. `polypact run` also prints it, for debugging |
| `map_empty() -> Map<K, V>` | [A map](#maps) without entries |
| `map_get(m: Map<K, V>, k: K) -> Option<V>` | The value for `k` |
| `map_set(m: Map<K, V>, k: K, v: V) -> Map<K, V>` | `m` with the value `v` for `k` |
| `map_remove(m: Map<K, V>, k: K) -> Map<K, V>` | `m` without a value for `k` |

Your functions, externs and effect operations cannot have these names. The functions on strings are
for the [values of tokens](spec.md#values-of-tokens). An example with numbers in several bases, with
`_` between digits, and strings:

```pact file=lexemes.polypact
grammar Lexemes

type Value = Int(int) | Float(float) | String(string)

token INT(int)        = /[0-9][0-9_]*/ -> parse_int(remove($text, "_"))
token BASED(int)      = /0[xob][0-9a-fA-F_]+/ -> based($text)
token FLOAT(float)    = /[0-9]+\.[0-9]+(e-?[0-9]+)?/ -> parse_float($text)
token HEXFLOAT(float) = /0x[0-9a-f]+(\.[0-9a-f]+)?p-?[0-9]+/ -> parse_float($text, base: 16)
token STRING(string)  = /"([^"\\]|\\.)*"/ -> unescape(slice($text, 1, -1))
skip / +/

fn based(s: string) -> int =
  let digits = remove(slice(s, 2), "_")
  match slice(s, 0, 2) with
  | "0x" -> parse_int(digits, base: 16)
  | "0o" -> parse_int(digits, base: 8)
  | _ -> parse_int(digits, base: 2)

start s

rule s = | xs=value* -> xs

rule value =
  | n=INT      -> Int(n)
  | n=BASED    -> Int(n)
  | x=FLOAT    -> Float(x)
  | x=HEXFLOAT -> Float(x)
  | s=STRING   -> String(s)
```

```console
$ polypact run lexemes.polypact -e '1_000 0xff_ff 0b101 1.5e3 0x1.8p3 "a\"b\u3042"'
[(Int 1000) (Int 65535) (Int 5) (Float 1500.0) (Float 12.0) (String "a\"bあ")]
```

### Escapes

`unescape` knows `\n`, `\t`, `\r`, `\0`, `\a`, `\b`, `\f`, `\v`, `\\`, `\"`, `\'`, `` \` `` and `\/`, and
characters by their code point in hexadecimal: `\x41`, `\u3042` and `\u{1F600}`. Two `\u` with a
surrogate pair, as in JSON, are one character, and one half of a pair alone is an error. `\0` is the character 0 and takes no digits after it.
For other rules, write a function on the characters:

```pact file=strings.polypact
grammar Strings

token STRING(string) = /"([^"\\]|\\.)*"/ -> plain(chars(slice($text, 1, -1)), [])

start s

rule s = | s=STRING -> s

// A `\` stands for the character after it
fn plain(cs: List<string>, done: List<string>) -> string =
  match cs with
  | [] -> concat(reverse(done))
  | ["\\", c, ..rest] -> plain(rest, [c, ..done])
  | [c, ..rest] -> plain(rest, [c, ..done])
```

```console
$ polypact run strings.polypact -e '"a\"b\n\\"'
"a\"bn\\"
```

## List comprehensions

`[e | x <- xs]` is the list of `e` for each `x` in the list `xs`. After the `|` come any number of
parts, separated by `,` and read from left to right:

| Part | Meaning |
|---|---|
| `p <- xs` | For each element of `xs`. If `p` is a [pattern](#match-and-patterns) that does not match an element, it is left out |
| `cond` | Go on only if this `bool` is true |
| `let p = e` | A name for a value |

A later `<-` runs through its list once for each element of the ones before it.

```pact file=comprehensions.polypact
grammar Comprehensions

type Item = Num(int) | Name(string)

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
skip / /

start s

rule s =
  | xs=item* ->
      let nums = [n | Num(n) <- xs]
      let names = [to_upper(s) | Name(s) <- xs, len(s) > 1]
      (nums, names, [(n, s) | n <- nums, let m = n * n, m > 5, s <- names])

rule item =
  | n=NUM  -> Num(n)
  | s=NAME -> Name(s)
```

```console
$ polypact run comprehensions.polypact -e '1 ab 3 c de 4'
#([1 3 4] ["AB" "DE"] [#(3 "AB") #(3 "DE") #(4 "AB") #(4 "DE")])
```

A comprehension can call functions and use `$loc`, but not call [operations](effects.md). In a function
that calls itself, the variables of a `p <- xs` are parts of `xs`, so
`| List(xs) -> List([simplify(x) | x <- xs])` is [allowed](#functions) in `simplify`. A `match` before the
`|` needs parentheses, since the `|` would begin another arm.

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

## Errors

`fail("message")` ends the evaluation with an error of the input. In an action it is a syntax error
with this message, at the location of the alternative. The parser stops there or
[recovers](rules.md#recovery), as for other errors. `fail` can stand in for a value of any type.
`loc:` gives the error another [location](rules.md#locations), such as `$loc(x)` for the symbol `x`,
or `loc_of(e)` for the value `e`.

```pact file=dates.polypact
grammar Dates

type Date = { month: int, day: int }

token NUM(int) = /[0-9]+/ -> parse_int($text)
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
$ polypact run dates.polypact -e '13/1'
<-e>:1:1: error: there is no month 13
```

```console exit=1
$ polypact run dates.polypact -e '12/32'
<-e>:1:4: error: there is no day 32
```

`parse_int`, `parse_float`, some [operators](#operators) and externs can fail in the same way.

## Checks

A check looks at the whole tree after parsing, and reports what is wrong with it: a name that is not
defined, a `break` outside a loop.

```pact file=checks.polypact
grammar Checks

type Item = Def(string, int) | Use(string)

diagnostic(CH01) UnknownName(string)
diagnostic(CH02) SmallNumber { name: string, value: int }

token NAME(string) = /[a-z]+/
token NUM(int)     = /[0-9]+/ -> parse_int($text)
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
$ polypact run checks.polypact -e 'a = 5; a; b;'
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
$ polypact run checks.polypact -e 'a = 5; a; b;' -W unknown-name=warning -W CH02=none
<-e>:1:11: warning[CH01]: unknown name b
[(Def "a" 5) (Use "a") (Use "b")]
```

An error makes the parse fail, a warning does not. [In the generated
parsers](api.md#features-and-levels), levels are an argument of the parse functions.

Features are not visible in checks. [Put them in the tree](spec.md#feature) if a check depends on
them.
