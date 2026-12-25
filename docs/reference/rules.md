# Rules

A rule describes a part of the language, and says what value it has.

```pact file=pairs.polypact
grammar Pairs

type Value =
  | Num(int)
  | Pair { key: string, value: Value }

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
token "(" ")" ":"
skip / /

start value

rule value =
  | n=NUM              -> Num(n)
  | k=NAME ":" v=value -> Pair { key: k, value: v }
  | "(" v=value ")"    -> v
```

```console
$ polypact run pairs.polypact -e 'a: (b: 1)'
(Pair :key "a" :value (Pair :key "b" :value (Num 1)))
```

- [Alternatives](#alternatives)
- [Lists and options](#lists-and-options)
- [Groups](#groups)
- [Inline rules](#inline)
- [Rules with parameters](#rules-with-parameters)
- [Standard rules](#standard-rules)
- [Locations](#locations)
- [Conflicts](#conflicts)
- [Precedence](#precedence)
- [GLR parsers](#glr-parsers)
- [Error messages](#error-messages)
- [Recovery](#recovery)
- [Repair](#repair)

## Alternatives

A rule has one or more alternatives. Each starts with `|` (the first may do without), and has

1. [attributes](spec.md#attributes), if any,
2. the symbols it consists of, in order: tokens (`NUM`, `"("`), rules (`value`), [lists and the
   like](#lists-and-options), [groups](#groups), and [`error`](#recovery). There may be none; then
   the alternative matches nothing,
3. an action after `->`: an [expression](expressions.md), whose value is the value of the rule. It can be
   [left out](#without-an-action) where it would only pass on a value.

`name=symbol` gives the value of a symbol a name for the action. Names that the action does not use
get a warning, unless they start with `_`. Tokens without a value need no name.

### Without an action

The value of an alternative without an action is that of its only symbol, or of the only one that has
a value. Tokens without a type have none; everything else has one.

```pact file=sums.polypact
grammar Sums

type Expr = Num(int) | Add(Expr, Expr)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" "(" ")"
skip / /

start expr

rule expr =
  | term  // as | t=term -> t
  | a=expr "+" b=term -> Add(a, b)

rule term =
  | n=NUM -> Num(n)
  | "(" expr ")"  // as | "(" e=expr ")" -> e
```

```console
$ polypact run sums.polypact -e '1 + (2 + 3)' --compact
(Add (Num 1) (Add (Num 2) (Num 3)))
```

If two symbols have a value, or if there are several symbols and none has one, the alternative needs
an action.

### Types

Rules may use themselves and each other in any order. The type of a rule is not written down:
polypact infers it from the actions, which must all have the same type. `polypact dump` shows the
types:

```console
$ polypact dump pairs.polypact
...
# rules
  value: Value  (3 alternative(s))  [start]
...
```

If the actions do not say enough, polypact asks for a type, which `let` can give:

<!-- context
grammar T
token "x"
start s
-->
```pact
rule s = | "x" -> let nothing: List<int> = [] in nothing
```

Actions run in the order in which the parser completes the rules: from left to right, the parts
before the whole.

## Lists and options

| Symbol | Matches | Value |
|---|---|---|
| `x?` or `option(x)` | nothing or an `x` | `Option<T>` |
| `x*` or `list(x)` | any number of `x` | `List<T>` |
| `x+` or `nonempty_list(x)` | one `x` or more | `List<T>` |
| `separated_list(",", x)` | any number of `x` with `","` between them | `List<T>` |
| `separated_nonempty_list(",", x)` | one `x` or more with `","` between them | `List<T>` |

`T` is the type of `x`, which can be any symbol, also one of these. Instead of `","`, any symbol can
separate the elements.

```pact file=calls.polypact
grammar Calls

type Call = { name: string, args: List<int>, comment: Option<string> }

token NUM(int)        = /[0-9]+/ -> parse_int($text)
token NAME(string)    = /[a-z]+/
token COMMENT(string) = /#[^\n]*/
token "(" ")" "," ";"
skip /[ \n]+/

start calls

rule calls = | xs=call* -> xs

rule call =
  | f=NAME "(" xs=separated_list(",", NUM) ")" ";" c=COMMENT? ->
      Call { name: f, args: xs, comment: c }
```

```console
$ polypact run calls.polypact -e 'f(1, 2); # two arguments
> g();'
[{Call :name "f" :args [1 2] :comment (Some "# two arguments")}
  {Call :name "g" :args [] :comment None}]
```

- `?`, `*`, `+` and the parenthesis of `list(...)` follow the symbol without a space.
- A symbol takes one of `?`, `*` and `+`. Write `(x+)?` for two.

## Groups

Parentheses hold alternatives in the middle of another one, so that you need no rule for them:

```pact file=groups.polypact
grammar Groups

type Op = Add | Sub

type Expr =
  | Num(int)
  | Bin(Op, Expr, Expr)

type Let = { name: string, ty: Option<string>, value: Expr }

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
token "let" "=" ":" "+" "-"
skip / /

precedence = left "+" "-"

start let_

rule let_ = | "let" x=NAME t=(":" t=NAME -> t)? "=" e=expr -> Let { name: x, ty: t, value: e }

rule expr =
  | n=NUM                                     -> Num(n)
  | a=expr o=("+" -> Add | "-" -> Sub) b=expr -> Bin(o, a, b)
```

```console
$ polypact run groups.polypact -e 'let x : int = 1 - 2'
{Let :name "x" :ty (Some "int") :value (Bin Sub (Num 1) (Num 2))}
```

- An action can be [left out](#without-an-action) as in a rule: `(NAME | "*" -> "all")` is a
  `string`, and so is `(":" NAME)`.
- An action in a group sees only the names in its own alternative, and `$loc` is the location of
  what the group matches.
- A group behaves like an [inline](#inline) rule. If one of its actions can fail or has
  [effects](effects.md), it behaves like an ordinary rule.

## Inline

`#[inline]` puts the alternatives of a rule in the places where the rule is used, as if they were
written there:

```pact file=inline.polypact
grammar Inline

type Op = Add | Mul

type Expr = Num(int) | Bin(Op, Expr, Expr)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" "*"
skip / /

precedence = left "+"  left "*"

start expr

rule expr =
  | n=NUM              -> Num(n)
  | a=expr o=op b=expr -> Bin(o, a, b)

#[inline]
rule op = | "+" -> Add | "*" -> Mul
```

```console
$ polypact run inline.polypact -e '1 + 2 * 3'
(Bin Add (Num 1) (Bin Mul (Num 2) (Num 3)))
```

The rule for binary operations is then two alternatives, `a=expr "+" b=expr` and
`a=expr "*" b=expr`, and the [precedences](#precedence) of the operators apply to them. That is the
most common use. Inlining also removes [conflicts](#conflicts) where the parser would have to choose
the rule too early.

An inline rule cannot use itself, nor be a start rule.

## Rules with parameters

A rule can have parameters, which stand for symbols:

```pact file=parameters.polypact
grammar Parameters

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
token "(" ")" "," "="
skip / /

start program

rule two(x, separator) = | "(" a=x separator b=x ")" -> (a, b)

rule program = | p=two(NUM, ",") q=two(NAME, "=") -> (p, q)
```

```console
$ polypact run parameters.polypact -e '(1, 2) (a = b)'
#(#(1 2) #("a" "b"))
```

- Each different use, such as `two(NUM, ",")`, is a rule of its own, with types of its own.
- A parameter can be written in small or capital letters, and cannot have arguments itself.
- A rule may use itself with other arguments, as long as that comes to an end.

## Standard rules

These rules with parameters are there in every spec:

| Rule | Matches | Value |
|---|---|---|
| `delimited(l, x, r)` | `l x r` | that of `x` |
| `preceded(l, x)` | `l x` | that of `x` |
| `terminated(x, r)` | `x r` | that of `x` |
| `pair(x, y)` | `x y` | a tuple of both |
| `separated_pair(x, s, y)` | `x s y` | a tuple of `x` and `y` |
| `terminated_list(x, s)` | any number of `x s` | a list of the `x` |
| `trailing_list(s, x)` | like `separated_list(s, x)`, and there may be another `s` at the end | `List<T>` |
| `trailing_nonempty_list(s, x)` | the same with one `x` or more | `List<T>` |
| `ioption(x)` | like `x?`, but [inline](#inline), which helps where `x?` is a [conflict](#conflicts) | `Option<T>` |

```pact file=objects.polypact
grammar Objects

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
token "{" "}" ":" ","
skip /[ \n]+/

start object

rule object = | xs=delimited("{", trailing_list(",", separated_pair(NAME, ":", NUM)), "}") -> xs
```

```console
$ polypact run objects.polypact -e '{ a: 1, b: 2, }'
[#("a" 1) #("b" 2)]
```

All but the lists are inline. If your spec has a rule with one of these names, yours counts.

## Locations

A location is a range of the input: where something starts, and where it ends (the end is not part
of it). Both are positions with

- a line and a column, which count from 1. Columns count characters (code points), in every language.
- an offset, which counts from 0 and is an index into the text, in what the strings of the language
  are made of: characters in Python, UTF-16 units in Java and TypeScript, and bytes in Go, Rust, C,
  C++, OCaml and `polypact run`.

So the text of a phrase is a slice of the input, such as `text[loc.start.offset : loc.end.offset]`
in Python.

A location is written as `1:5-1:8`: from line 1, column 5, to just before column 8.

**Variants have a location.** An action that builds a value of a variant type gives it the location
of the rule. You find it in the generated types as a field or method called `loc` or the like,
without declaring it. `test`, S-expressions, and the equality of most targets leave it out. To have
a location in the tree in another place, such as a record, use a field of type `loc`:

```pact file=locations.polypact
grammar Locations

type Expr = Name(string) | Add(Expr, Expr)

type Def = { name: string, name_loc: loc, body: Expr, loc: loc }

token NAME(string) = /[a-z]+/
token "=" "+"
skip /[ \n]+/

start def

rule def = | x=NAME "=" e=sum -> Def { name: x, name_loc: $loc(x), body: e, loc: $loc }

rule sum =
  | x=NAME           -> Name(x)
  | a=sum "+" x=NAME -> Add(a, at($loc(x), Name(x)))
```

```console
$ polypact run locations.polypact -e 'f =
>   a + b' --width 60
{Def
  :name "f"
  :name_loc @1:1-1:2
  :body (Add (Name "a") (Name "b"))
  :loc @1:1-2:8}
```

- `$loc` is the location of the whole alternative: from the start of its first symbol that is not
  empty to the end of its last one. White space around it does not belong to it, also if the
  alternative begins with an optional symbol that is not there.
- `$loc(x)` is the location of the symbol with the name `x`.
- `loc_of(e)` is the location of `e`, a value of a variant type, and `at(l, e)` is `e` with the
  location `l`. In the example, `Add(a, Name(x))` would give `Name(x)` the location of the whole
  sum.
- `same_start(l, m)` is true if the locations `l` and `m` begin at the same place. As parentheses are
  not in the tree, `same_start($loc(e), loc_of(e))` is false for the `e` in `(a)`: it shows that `e`
  was written in them. Locations cannot be compared with `==`.
- An alternative that matches nothing has an empty location, where the previous token ends.

If a constructor has a field of its own that is called `loc` and is of type `loc`, that field is the
location of the value.

## Conflicts

The parser reads the input from left to right, and decides what to do from the next token. If a
grammar leaves it a choice there, that is a *conflict*. polypact shows it with an input for which it
matters:

```pact file=dangling.polypact warns
grammar Dangling

type Stmt = If(Stmt, Option<Stmt>) | Skip

token "if" "else" "skip"
skip / /

start stmt

rule stmt =
  | "skip"                    -> Skip
  | "if" a=stmt               -> If(a, None)
  | "if" a=stmt "else" b=stmt -> If(a, Some(b))
```

```console
$ polypact check dangling.polypact
warning: shift/reduce conflict on `"else"` (resolved as shift)
  --> dangling.polypact:12:5
   |
12 |   | "if" a=stmt               -> If(a, None)
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = note: reduce: stmt -> "if" stmt .
   = note: shift:  stmt -> "if" stmt . "else" stmt
   = note: example (reduce): `"if" ["if" stmt .] "else" stmt`
   = note: example (shift): `"if" stmt . "else" stmt`
   = note: `"if" "if" stmt "else" stmt` is ambiguous
   = note: declare precedences with `precedence = left ...  right ...` (and `#[prec(...)]`) to resolve it

dangling.polypact: ok (1 warning(s))
```

- In a **shift/reduce** conflict the parser can read on, or first complete a rule. polypact warns,
  and the parser reads on. (Here that is what most languages want: `else` belongs to the nearest
  `if`.)
- In a **reduce/reduce** conflict it can complete two different alternatives. That is an error.

You can

- change the grammar,
- declare [precedences](#precedence), which decide shift/reduce conflicts. Here
  `precedence = nonassoc "if"  nonassoc "else"` says that `else` binds tighter,
- accept the shift: `#[expect(1)]` before `grammar` says that the grammar has one conflict. Then
  there is no warning, but an error if the number changes,
- make a [GLR parser](#glr-parsers), which tries both.

polypact makes LR(1) parsers (with IELR(1) tables). So every LR(1) grammar works, and every conflict
that you see is one of the grammar. (Only with `#[glr]` there can be a few more.)

[`polypact states`](cli.md#polypact-states) and [`polypact graph`](cli.md#polypact-graph) show the
states of the parser that the messages talk about.

## Precedence

```pact file=precedence.polypact
grammar Precedence

type Expr =
  | Num(int)
  | Bin(string, Expr, Expr)
  | Neg(Expr)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "==" "+" "-" "*" "**"
skip / /

precedence =
  nonassoc "=="
  left     "+" "-"
  left     "*"
  right    UMINUS
  right    "**"

start expr

rule expr =
  | n=NUM                      -> Num(n)
  | a=expr "==" b=expr         -> Bin("==", a, b)
  | a=expr "+" b=expr          -> Bin("+", a, b)
  | a=expr "-" b=expr          -> Bin("-", a, b)
  | a=expr "*" b=expr          -> Bin("*", a, b)
  | a=expr "**" b=expr         -> Bin("**", a, b)
  | #[prec(UMINUS)] "-" e=expr -> Neg(e)
```

```console
$ polypact run precedence.polypact -e '1 - 2 - 3' --compact
(Bin "-" (Bin "-" (Num 1) (Num 2)) (Num 3))
$ polypact run precedence.polypact -e '2 ** 3 ** 4' --compact
(Bin "**" (Num 2) (Bin "**" (Num 3) (Num 4)))
$ polypact run precedence.polypact -e '-2 ** 2' --compact
(Neg (Bin "**" (Num 2) (Num 2)))
```

```console exit=1
$ polypact run precedence.polypact -e '1 == 2 == 3'
<-e>:1:8: error: expected end of input, "+", "-", "*" or "**" after `== ...`, found "=="
```

The levels, on lines of their own or on one, go from the loosest to the tightest. Operators on the
same level bind equally tight:

- `left`: `a - b - c` is `(a - b) - c`
- `right`: `a ** b ** c` is `a ** (b ** c)`
- `nonassoc`: `a == b == c` is an error

An alternative has the precedence of the last token in it that has one, or that of `X` with
`#[prec(X)]`. `X` is a token, or a name that exists only in the precedence declaration, such as
`UMINUS`. When the parser could either complete an alternative or read on, the alternative's
precedence is compared with that of the next token: the tighter one wins. If both are on the same
level, `left` completes, `right` reads on, and `nonassoc` is an error.

A spec can have several `precedence` declarations. Only levels of the same one are compared.
Between tokens of different ones there is no order, whichever comes first in the file, and a conflict
between them is reported like any other. So keep in one declaration what belongs together. A
declaration can have a name, which such a report shows:

```pact file=separate.polypact
grammar Separate

type Stmt = Print(Expr) | If(Expr, Stmt, Option<Stmt>)

type Expr = Num(int) | Add(Expr, Expr) | Mul(Expr, Expr)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "if" "then" "else" "+" "*"
skip /[ \n]+/

precedence sums =
  left "+"
  left "*"
precedence dangling_else =
  nonassoc "then"
  nonassoc "else"  // belongs to the nearest `if`

start stmt

rule stmt =
  | e=expr                                  -> Print(e)
  | "if" c=expr "then" a=stmt               -> If(c, a, None)
  | "if" c=expr "then" a=stmt "else" b=stmt -> If(c, a, Some(b))

rule expr =
  | n=NUM             -> Num(n)
  | a=expr "+" b=expr -> Add(a, b)
  | a=expr "*" b=expr -> Mul(a, b)
```

```console
$ polypact run separate.polypact -e 'if 1 then if 2 then 3 else 4 + 5' --compact
(If (Num 1) (If (Num 2) (Print (Num 3)) (Some (Print (Add (Num 4) (Num 5))))) None)
```

Precedences do more than operators: any shift/reduce conflict where both sides have one is decided
so, without a warning. Declare no more than you need, as they can hide a mistake in the grammar.

## GLR parsers

Some languages are ambiguous, or need more than one token to decide. With `#[glr]`, polypact makes a
parser that follows all readings at once:

```pact file=casts.polypact
#[glr]
#[expect(1)]
grammar Casts

type Expr =
  | Name(string)
  | Neg(Expr)
  | Sub(Expr, Expr)
  | Cast(string, Expr)

token NAME(string) = /[a-z]+/
token "(" ")" "-"
skip / /

start expr

rule expr =
  | e=unary            -> e
  | a=expr "-" b=unary -> Sub(a, b)

rule unary =
  | x=NAME                           -> Name(x)
  | "-" e=unary                      -> Neg(e)
  | "(" e=expr ")"                   -> e
  | #[prefer] "(" t=NAME ")" e=unary -> Cast(t, e)
```

`(a) - b` is a cast of `-b`, or `a` minus `b`. This grammar prefers the cast:

```console
$ polypact run casts.polypact -e '(a) - b'
(Cast "a" (Neg (Name "b")))
$ polypact run casts.polypact -e '(a - b) - c'
(Sub (Sub (Name "a") (Name "b")) (Name "c"))
```

- Conflicts are not decided but tried. `#[expect(N)]` has to give their number, so that a new one
  does not go unnoticed. [Precedences](#precedence) still decide first, where they are declared.
- If the whole input has several readings, the one with the most alternatives marked `#[prefer]`
  wins. If there are several of those, the input is ambiguous, which is an error:

```pact file=ambiguous.polypact
#[glr]
#[expect(1)]
grammar Ambiguous

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "-"
skip / /

start difference

rule difference =
  | n=NUM                         -> n
  | a=difference "-" b=difference -> a - b
```

```console exit=1
$ polypact run ambiguous.polypact -e '3 - 2 - 1'
<-e>:1:1: error: ambiguous input: 2 ways to read this as a difference
```

- A rule that can consist of just itself, in a circle, is an error, as it would have endless
  readings.
- Actions run after the whole input is read, for the reading that won.
- Ambiguous parts take time: that of a sum as above grows with the third power of its length. There
  is a [limit](api.md#the-limit-for-ambiguous-input), which 114 numbers in one sum reach. The
  parse then fails with a syntax error, `too ambiguous: ...`.
- After an error it goes on as other parsers do, with all its readings, and can [recover](#recovery) and
  [repair](#repair). If the repaired input has several readings that `#[prefer]` does not decide
  between, it takes one of them, always the same, and does not report it.
- Errors of actions come after all syntax errors, as the actions run at the end. `error` does not catch
  them: a value that depends on a failed action is missing, and so is that of the parse.
- [`--trace`](cli.md#traces-of-glr-parsers) shows what the parser tries, and which readings it chooses.
- A GLR parser has no [checkpoint API](api.md#the-checkpoint-api), and no [effects](effects.md).

## Error messages

A syntax error has a location, a message, the token that was *found*, and the list of the tokens
that were *expected*. polypact writes the messages from the grammar. With this one

```pact file=messages.polypact
grammar Messages

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
token "if" "(" ")" "=" ";" "{" "}" "+"
skip / /

start program

rule program = | stmt* -> ()

#[name = "a statement"]
rule stmt =
  | "if" "(" sum ")" stmt -> ()
  | NAME "=" sum ";"      -> ()
  | "{" stmt* "}"         -> ()

rule sum = | value -> () | sum "+" value -> ()

rule value = | NUM -> () | NAME -> () | "(" sum ")" -> ()
```

you get:

```console exit=1
$ polypact run messages.polypact -e 'if (a) ;'
<-e>:1:8: error: expected a statement after `if (...)`, found ";"
```

```console exit=1
$ polypact run messages.polypact -e 'if a) x = 1;'
<-e>:1:4: error: expected "(" before NAME
```

```console exit=1
$ polypact run messages.polypact -e 'x = (1 + 2;'
<-e>:1:11: error: expected ")" before ";"; "(" at 1:5 has no matching ")"
```

- If the expected tokens are those that a rule can start with, the message has the name of the rule.
  It is made from the rule's own: `sum` gives `a sum`, and `assignment_expression` gives
  `an assignment expression`. `#[name = "..."]` before a rule gives it another name.
- After it comes what was read just before, with `...` for the parts in between.
- If a single token before the wrong one would make it fit, the message names only this one (`expected "(" before
  NAME`), though others may be possible too. The field `expected` of the error has them all.
- If an opening bracket has no partner, the message points to it. polypact finds out from the grammar
  which tokens are pairs; `polypact states` lists them at the end.

An action can make its own error with [`fail`](expressions.md#errors). When the parser can only complete an
alternative, whatever comes next, it does so before it reads the next token. So the error of the
action then comes first, also if the next token is wrong.

A token in the list of expected tokens is one that the parser would have taken there. So this list
has no `)`, which can follow a `sum` elsewhere:

```console exit=1
$ polypact run messages.polypact -e 'x = 1 }'
<-e>:1:7: error: expected ";" or "+" after `= ...`, found "}"
```

- An LR parser may leave a token out: before it finds an error it may have put things together that
  another token could have continued. The list of a [GLR](#glr-parsers) parser is complete.
- With [guards](effects.md), a token is in the list if some reading of it fits. No guard is asked.
- If trying a token takes more than 1000 steps, because something very deep ends there, it counts as
  expected.

### Messages in other languages

`locale` gives a parser messages in another language, by the English ones. A file of its own is a good
place for it, which the spec [imports](spec.md#import):

```pact file=ja.polypact part
locale ja =
  | "expected {0}, found {1}" -> "{0}が必要ですが、{1}があります"
  | "expected {0} after {1}, found {2}" -> "{1}の後には{0}が必要ですが、{2}があります"
  | "expected {0} before {1}" -> "{1}の前に{0}が必要です"
  | "expected {0} at end of input" -> "入力の終わりに{0}が必要です"
  | "unexpected {0}" -> "予期しない{0}です"
  | "unexpected {0} after {1}" -> "{1}の後に予期しない{0}があります"
  | "{0}; {1} at {2} has no matching {3}" -> "{0}（{2}の{1}に対応する{3}がありません）"
  | "{0}, {1}" -> "{0}、{1}"
  | "{0} or {1}" -> "{0}か{1}"
  | "end of input" -> "入力の終わり"
  | "{0} (and 1 more error)" -> "{0}（他に1個のエラー）"
  | "{0} (and {1} more errors)" -> "{0}（他に{1}個のエラー）"
  | "unexpected character {0}" -> "予期しない文字{0}です"
  | "parse_int: invalid integer {0}" -> "{0}は整数ではありません"
  | "parse_int: integer out of range {0}" -> "整数{0}は大きすぎます"
  | "a program" -> "プログラム"
  | "a statement" -> "文"
  | "a sum" -> "和"
  | "a value" -> "値"
  | "NUM" -> "整数"
  | "NAME" -> "名前"
```

```pact edit=messages.polypact before=token
import "ja.polypact"
```

```console exit=1
$ polypact run messages.polypact -e 'if (a) ;' --locale ja
<-e>:1:8: error: `if (...)`の後には文が必要ですが、";"があります
```

```console exit=1
$ polypact run messages.polypact -e 'x = (1 + 2;' --locale ja
<-e>:1:11: error: ";"の前に")"が必要です（1:5の"("に対応する")"がありません）
```

The message of an error stays English, and [the generated parsers](api.md#messages-in-other-languages)
translate it when the program asks for it. So one parser can have several languages.

- `{0}`, `{1}` stand for the parts of a message. They can come in any order. (The text `{0}` itself is
  written `{{0}`.)
- What has to be translated are the messages of the parser, the names of rules, tokens and
  [lexical contexts](spec.md#lexical-contexts) in them, and those that the spec makes: the texts of `fail` and of the reports of [checks](expressions.md#checks).
- A message that the spec puts together has a placeholder for each value.
  `"there is no month " ++ int_to_string(m)` is `"there is no month {0}"`, and `x ++ " is not " ++ y`
  is `"{0} is not {1}"`. This is also so if a function of the spec makes the message. A value that
  is text of the spec, such as that of `if feminine then "she" else "he"`, is translated by itself. Values from the input are not.
- "a, b or c" is `"{0} or {1}"` with `"{0}, {1}"` in place of its `{0}`.
- The message of an extern is translated as a whole.
- What a locale does not translate stays English.
- A locale can have several declarations. A name that is no word is written as a string, `locale "pt-BR"`.

`polypact check` warns if a message has no translation, if a translation is for no message of the parser
(unless the spec has externs, whose messages polypact does not know), and if one leaves out a placeholder. A
placeholder that the message does not have is an error. `polypact locale` prints what is missing, to be
translated and pasted:

```console
$ polypact locale messages.polypact de
locale de =
  | "expected {0}, found {1}" -> "expected {0}, found {1}"
...
```

## Recovery

After a syntax error the parser goes on to find the other errors, up to 100 or the
[number you give](api.md#options). For that it leaves out tokens and makes up missing ones, whatever
lets it read on, but it does not make up values: without further measures there is no value at the
end, only the errors.

With the symbol `error` in a rule, there can be a value all the same:

```pact file=recovery.polypact
grammar Recovery

type Stmt =
  | Set(string, int)
  | Bad { message: string, skipped: loc }

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
token "=" ";"
skip /[ \n]+/

start program

rule program = | ss=stmt* -> ss

rule stmt =
  | x=NAME "=" n=NUM ";" -> Set(x, n)
  | e=error ";"          -> Bad { message: e.message, skipped: $loc(e) }
```

```console exit=1
$ polypact run recovery.polypact -e 'a = 1; b = = 2; c = 3;'
<-e>:1:12: error: expected NUM after `=`, found "="
[(Set "a" 1) (Bad :message "expected NUM after `=`, found \"=\"" :skipped @1:8-1:15) (Set "c" 3)]
```

`error` stands for input with an error in it. When the parser finds an error, it

1. records it,
2. goes back to the last place where a rule can have an `error`, and drops what it had read since,
3. skips tokens until one comes that can follow the `error`, here `;`.

After a recovery, syntax errors are not reported until three tokens in a row have been read, as they
are likely to be consequences of the first one.

- The value of `error` is a record, `SyntaxError`, with the fields `loc`, `message`, `expected` and
  `found`. `$loc(e)` is all of what was dropped and skipped.
- Skipping does not run past the end of the brackets around the error. If what is in the brackets can
  end there, the parser drops only the part with the error, and goes on in the brackets.
- Brackets that are never closed do not cost the rest of the input either. In `x = (a b; y = 2;` the rule
  `"(" error ")"` waits for a `)`, but no `;` can be in these brackets. So if a rule outside of them has
  `error ";"`, its `error` takes the place of everything from its start, and the parser goes on at the `;`. In
  brackets where the token can be, as `;` in `for (;;)` or in a block, the parser keeps looking for the end.
- If there is no place to go back to, the parser goes on without a value, as if there were no `error`.
- Errors of the lexer, and those of actions (`fail`, a division by zero, an extern), are treated
  alike.

A good place for `error` is before a token that ends something, such as `;` or `)`.

## Repair

With `#[repair]` before `grammar`, the parser first looks for a small change that makes the input
fit, and then gives a value with this change:

```pact file=repair.polypact
#[repair]
grammar Repair

type Stmt = Set(string, Expr) | Bad(string)

type Expr = Num(int) | Add(Expr, Expr) | Missing

token NUM(int)     = /[0-9]+/ -> parse_int($text)
#[missing = "?"]
token NAME(string) = /[a-z]+/
token "=" ";" "+"
skip /[ \n]+/

precedence = left "+"

start program

rule program = | ss=stmt* -> ss

rule stmt =
  | x=NAME "=" e=expr ";" -> Set(x, e)
  | e=error ";"           -> Bad(e.message)

#[missing = Missing]
rule expr =
  | n=NUM             -> Num(n)
  | a=expr "+" b=expr -> Add(a, b)
```

```console exit=1
$ polypact run repair.polypact -e 'a = 1 + ; c = = 3 + 4; = 3; d = 4'
<-e>:1:9: error: expected NUM before ";" (repaired by inserting an expr)
<-e>:1:15: error: expected NUM after `=`, found "=" (repaired by deleting "=")
<-e>:1:24: error: expected NAME before "=" (repaired by inserting NAME)
<-e>:1:34: error: expected ";" at end of input (repaired by inserting ";")
[(Set "a" (Add (Num 1) Missing))
  (Set "c" (Add (Num 3) (Num 4)))
  (Set "?" (Num 3))
  (Set "d" (Num 4))]
```

- A repair inserts, deletes or replaces up to three tokens, and the next three tokens have to fit
  after it. The parser takes one of the smallest: the one with which it can read furthest in the next
  tokens. If there are several, it prefers inserting to deleting. The message of the error says what it did.
- It can insert tokens without a value. A token with a value, or a whole rule, can be inserted if it
  has a `#[missing = value]`. The value is an [expression](expressions.md) of its type.
- If there is no such repair, the parser [recovers](#recovery) with `error`. It does so too if an action
  fails, and for an error at the first token after a repair.

Repaired or not, an error is an error: the parse gives a value, and the list of errors.
