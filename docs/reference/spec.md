# Declarations

A spec is a file that describes a language: its tokens, its grammar, and the tree that parsing
gives. It is written in Pact. This page is about the declarations a spec is made of.
[Rules](rules.md) and [expressions](expressions.md) have pages of their own.

```pact file=list.polypact
// Lists of numbers and names, like [1, two, [3]]
grammar Lists

type Item =
  | Num(int)
  | Name(string)
  | Sub(List<Item>)

token NUM(int)     = /[0-9]+/ -> parse_int($text)
token NAME(string) = /[a-z]+/
token "[" "]" ","
skip /[ \n]+/

start items

rule items = | "[" xs=separated_list(",", item) "]" -> xs

rule item =
  | n=NUM    -> Num(n)
  | x=NAME   -> Name(x)
  | xs=items -> Sub(xs)

test items "[1, two]" = [Num(1), Name("two")]
```

```console
$ polypact run list.polypact -e '[1, two, [3]]'
[(Num 1) (Name "two") (Sub [(Num 3)])]
$ polypact test list.polypact
list.polypact:23:1: test items "[1, two]" ... ok
1 passed; 0 failed
```

- [Overview](#overview)
- [Lexical structure](#lexical-structure)
- [Layout](#layout)
- [`grammar`](#grammar)
- [`import`](#import)
- [`type`](#type)
- [`token` and `skip`](#token-and-skip)
- [Regular expressions](#regular-expressions)
- [`start`](#start)
- [`extern`](#extern)
- [`feature`](#feature)
- [`test`](#test)
- [Attributes](#attributes)

## Overview

| Declaration | Example | Declares |
|---|---|---|
| `grammar` | `grammar Calc` | The name of the parser. Comes first, exactly once |
| `import` | `import "tokens.polypact"` | [The declarations of another file](#import) |
| `type` | `type Expr = Num(int) \| Neg(Expr)` | [A type](#type) of the tree |
| `token` | `token NUM(int) = /[0-9]+/ -> parse_int($text)` | [A token](#token-and-skip) |
| `skip` | `skip /[ \n]+/` | [Text between tokens](#token-and-skip) |
| `inside` | `inside template =` | [Tokens that exist only in some places](#lexical-contexts) |
| `precedence` | `precedence = left "+"  left "*"` | [Precedences](rules.md#precedence) of operators |
| `start` | `start program` | [Where parsing starts](#start) |
| `rule` | `rule sum = \| a=NUM "+" b=NUM -> a + b` | [A rule](rules.md) of the grammar |
| `extern` | `extern unquote(string) -> string` | [A function in the target language](#extern) |
| `fn` | `fn double(n: int) -> int = 2 * n` | [A function](expressions.md#functions) |
| `diagnostic` | `diagnostic(E001) UnknownName(string)` | [A kind of report](expressions.md#checks) of a check |
| `effect`, `handler` | | [Effects](effects.md) |
| `locale` | `locale ja = \| "end of input" -> "入力の終わり"` | [Messages in another language](rules.md#messages-in-other-languages) |
| `feature` | `feature gnu` | [A choice between dialects](#feature) |
| `test` | `test program "1 + 2" = 3` | [A test](#test) |

Except for `grammar`, declarations can come in any order, and may use what is declared after them.
The order matters in two places: of tokens that match the same text, [the first one
wins](#which-token-wins), and the first `start` rule is the default of `polypact run`.

## Lexical structure

- Comments are `// ...`, up to the end of the line, and `/* ... */`, which nest.
- Line breaks and indentation [have a meaning](#layout).
- Names consist of ASCII letters, digits and `_`. Names of grammars, types, constructors and tokens
  start with a capital letter. Names of rules, fields, functions, variables, features, effect
  operations and handler states start with a small letter or `_`.
- These words cannot be names: `let in if then else match with error true false`. Others, such as
  `type`, `rule` and `test`, are special only at the start of a declaration.
- Strings are written in double quotes, with the escapes `\n \t \r \0 \" \\` and `\u{3b1}` (the
  number of a character). They may contain any Unicode character, but no line break.
- Integers are decimal, up to 9223372036854775807. Floats have digits on both sides of the point,
  `1.5`, and no exponent.

## Layout

Lines and columns show what belongs together, as in Python or Haskell.

- **Declarations** start at the beginning of a line. The lines that go on with one are indented.
- **Lists with `|`**: the alternatives of a rule, the arms of a `match`, the constructors of a type
  and so on can be written on one line, or on lines of their own. The `|` that start lines stand
  below each other. Those of a list inside another are further to the right.
- **Blocks.** After `=` or `->`, several steps can follow on the next lines, all in the same column.
  They are evaluated in order, and the last one is the value. A `let` holds for the rest of
  the block.
- **Long lines.** What goes on with a line is indented more than the line. This is also so if it starts
  with an operator.
- Inside `(...)`, `[...]` and `{...}` the columns start afresh.

<!-- context
grammar T
token NUM(int) = /[0-9]+/ -> parse_int($text)
token "/"
start ratio
type Ratio = { num: int, den: int }
-->
```pact
rule ratio =
  | n=NUM           -> Ratio { num: n, den: 1 }
  | a=NUM "/" b=NUM ->
      let d = gcd([1, 2, 3, 4, 5, 6, 7, 8, 9], a, b, 1)
      let num = a / d
      Ratio { num, den: b / d }

fn gcd(candidates: List<int>, a: int, b: int, best: int) -> int =
  match candidates with
  | [] -> best
  | [d, ..rest] ->
      let divides_both =
        a % d == 0
          && b % d == 0
      gcd(rest, a, b, if divides_both then d else best)
```

A block can be written on one line too, with `in` after a `let` and `;` after the other steps:
`let d = a - b in d * d`, `declare(n); Name(n)`. And on one line, a `|` belongs to the innermost
`match`, so a nested one before another arm needs parentheses.

[`polypact fmt`](cli.md#polypact-fmt) lays a spec out in one style.

## `grammar`

```pact
grammar Calc

token "x"

start x

rule x = | "x" -> ()
```

The name is the name of the generated module, in the way of each target: `calc.py`, `calc.go` in
package `calc`, `Calc.java` and so on, whatever the spec's file is called. The attributes
[`#[glr]`](rules.md#glr-parsers), [`#[expect(N)]`](rules.md#conflicts) and
[`#[repair]`](rules.md#repair) go before `grammar`.

## `import`

`import "file"` stands for the declarations of another file. This is `names.polypact`,

```pact file=names.polypact part
token NAME(string) = /[a-z]+/
token "," ";"
skip /[ \n]+/

rule names = | xs=separated_nonempty_list(",", NAME) -> xs
```

and this is a spec that uses it:

```pact file=uses.polypact
grammar Uses

import "names.polypact"

start uses

rule uses = | xs=(ns=names ";" -> ns)* -> xs
```

```console
$ polypact run uses.polypact -e 'a, b; c;'
[["a" "b"] ["c"]]
```

- It is as if the declarations of the file were there. The names of all files have to be different.
- A file that is only imported needs no `grammar`. If it has one, that line, its `start` rules and
  its tests are left out, so you can import a complete spec too.
- The path is relative to the file with the `import`. The file has to be in the directory of the
  main spec or below. To allow another directory, use [`--import-root`](cli.md#imports).
- A file is read once, even if several files import it.
- polypact does not warn of unused declarations in imported files.

## `type`

<!-- context
grammar T
token "x"
start s
rule s = | "x" -> ()
type Expr = Num(int)
-->
```pact
type Color = Red | Green | Blue  // an enumeration

type Shape =                          // a variant type
  | Point
  | Circle(int)                       // positional fields
  | Rect { width: int, height: int }  // named fields
  | Group(List<Shape>)

type Def = { name: string, body: Expr, loc: loc }  // a record type
```

A **variant type** is a choice of *constructors*. A value of it is made by one of them, with its
fields, by position or by name. A variant type all of whose constructors have no fields is an
**enumeration**.

A **record type** has one constructor, which has the name of the type: a `Def` is made by
`Def { name: "f", body: b, loc: $loc }`. Its fields can be read as `d.name`. (The fields of a
variant's constructor can only be read by [`match`](expressions.md#match-and-patterns), since the value may
be made by another one.)

- Every value of a variant type remembers its [location](rules.md#locations). Values of enumerations
  and records do not. Give a record a field of type `loc` for it.
- Types may refer to each other, in any order.
- The name of a constructor belongs to one type only. A record type and a constructor cannot have
  the same name either, but a type and a constructor of another type can.
- Types have no parameters of their own, and there are no abbreviations of types.

These types are built in:

| Type | Values |
|---|---|
| `int` | Integers of 64 bits |
| `float` | Floating-point numbers of 64 bits. There is no arithmetic on them, only comparison: they are data for the tree |
| `bool` | `true`, `false` |
| `string` | Unicode text |
| `loc` | A [location](rules.md#locations): a range of the input |
| `()` | Only `()`, for "nothing" |
| `(A, B)`, `(A, B, C)`, ... | Tuples, of at most 12 elements |
| `List<T>` | Lists |
| `Option<T>` | `None` or `Some(x)` |
| `Map<K, V>` | [Maps](expressions.md#maps). `K` is `int`, `string`, `bool` or an enumeration |
| `SyntaxError` | The value of [`error`](rules.md#recovery): a record `{ loc: loc, message: string, expected: List<string>, found: string }` |
| `Diagnostic` | In a spec with [diagnostics](expressions.md#checks), the variant type of all of them |

The pages of the targets say what each becomes in [C](c.md#types), [C++](cpp.md#types),
[Go](go.md#types), [Java](java.md#types), [OCaml](ocaml.md#types), [Python](python.md#types),
[Rust](rust.md#types) and [TypeScript](typescript.md#types).

## `token` and `skip`

```pact file=tokens.polypact
grammar Tokens

token NUM(int)     = /[0-9]+/ -> parse_int($text)  // a pattern, and a value made from the text
token RATIO(float) = /[0-9]+\.[0-9]+/ -> parse_float($text)
token NAME(string) = /[a-zA-Z_][a-zA-Z0-9_]*/
token HEX(int)     = /0x[0-9a-f]+/ -> hex($text)   // the value is made by the function `hex`
token ELLIPSIS     = /\.\.+/                       // no value
token "let" "=" ";"                                // literals
token ARROW        = "->"                          // a literal with a name
token LBRACKET     = "[" | "<:"                    // a literal with another spelling
token "]"

skip /[ \t\n]+/
skip /#[^\n]*/

extern hex(string) -> int

start text

rule text = | word* -> ()

rule word =
  | NUM   -> () | RATIO -> () | NAME -> () | HEX  -> () | ELLIPSIS -> ()
  | "let" -> () | "="   -> () | ";"  -> () | "->" -> () | "["      -> () | "]" -> ()
```

```console
$ polypact run tokens.polypact --tokens --table -e 'let letter = <: 1.5 -> ... ]'
1:1-1:4	"let"	"let"
1:5-1:11	NAME	"letter"
1:12-1:13	"="	"="
1:14-1:16	"["	"<:"
1:17-1:20	RATIO	"1.5"
1:21-1:23	"->"	"->"
1:24-1:27	ELLIPSIS	"..."
1:28-1:29	"]"	"]"
1:29-1:29	end of input	""
```

- `token NAME(T) = /pattern/` declares a token by a [regular expression](#regular-expressions).
  `(T)` is the type of its value, which is made from the text. Without `(T)` it has no value.
- `token "text"` declares a token that is always spelled the same. One `token` can declare several
  of these.
- A literal can have a name too: `token ARROW = "->"`. Rules may use the one or the other. Error
  messages show the literal, and the generated code has a constant with the name (`TokenKind.ARROW`
  in Python). Literals without a name get one made from their characters (`MINUS_GT` for `"->"`,
  `T_123` for `"123"`).
- A literal with a name can have other spellings, literals or patterns, after a `|`:
  `token LBRACKET = "[" | "<:"`. Rules and messages use the first one, here `"["`.
- A declaration with `=` is for one token. There is no `=` or `|` after a literal without a name.
- `token NAME(T)` without a pattern declares a token that the generated lexer never makes. It is for
  parsers that get their tokens [from another lexer](api.md#your-own-lexer).
- `skip /pattern/` declares text that is thrown away, such as white space and comments.
- `skip NAME = /pattern/` declares text that the parser does not see either, but
  [your program can get](#kept-skips).

### Values of tokens

`token X(string)` has the matched text as its value. For any other type, write the value after the
pattern and `->`, as an [expression](expressions.md), in which `$text` is the matched text, a `string`,
and `$loc` its location: `token NUM(int) = /[0-9]+/ -> parse_int($text)`. An error in it is a syntax
error at the token:

```console exit=1
$ polypact run tokens.polypact -e '99999999999999999999'
<-e>:1:1: error: parse_int: integer out of range '99999999999999999999'
```

There are [functions](expressions.md#built-in-functions) for the usual conversions, such as numbers in
other bases and the escapes of strings. The expression can call functions and [externs](#extern), but no [operations of effects](effects.md),
since the lexer may be ahead of the parser.

```pact file=words.polypact
grammar Words

token WORD(string) = /[a-z]+/ -> "<" ++ $text ++ ">"
token SWITCH(bool) = "on" | "off" -> $text == "on"
token MARK(int)    = /![0-9]*/ -> if $text == "!" then 1 else 2

skip / /

type Item = Word(string) | Switch(bool) | Mark(int)

start items

rule items = | xs=item* -> xs

rule item = | w=WORD -> Word(w) | s=SWITCH -> Switch(s) | m=MARK -> Mark(m)
```

```console
$ polypact run words.polypact -e 'light off !'
[(Word "<light>") (Switch false) (Mark 1)]
```

### Which token wins

At each place, the lexer takes the **longest match** of all the patterns. If several match the same
text, a **literal** wins over a pattern, and otherwise the one that is **declared first**. So with
the spec above, `let` is `"let"`, `letter` is a `NAME`, and `1.5` is a `RATIO` and not a `NUM`.

polypact warns of a token that can never win:

```pact file=shadowed.polypact warns
grammar Shadowed

token NAME(string) = /[a-z]+/
token IF           = /if/

start s

rule s = | IF NAME -> ()
```

```console
$ polypact check shadowed.polypact
warning: token `IF` can never be produced by the lexer
  --> shadowed.polypact:4:7
  |
4 | token IF           = /if/
  |       ^^^^^^^^^^^^^^^^^^^
  --> shadowed.polypact:3:7
  |
3 | token NAME(string) = /[a-z]+/
  |       ^^^^^^^^^^^^^^^^^^^^^^^ every input it matches is taken by token `NAME`, which has higher priority
   = note: for the same match length, literal tokens win, then the token declared first

shadowed.polypact: ok (1 warning(s))
```

(As a literal, `token IF = "if"`, it would win.)

Text that no pattern matches is an error. The lexer skips one character and goes on.

### Lexical contexts

In `` `sum: ${ a + b }` `` the characters between the backquotes are text, but for what is between
`${` and `}`, where the usual tokens are. Such places are lexical contexts. `inside NAME =` declares
one, with its `token` and `skip` declarations below it, indented. What is outside of any `inside` is the
context `main`, where the lexer starts.

```pact file=templates.polypact
grammar Templates

type Expr = Name(string) | Template(List<Part>) | Record(List<Expr>)

type Part = Text(string) | Hole(Expr)

token NAME(string) = /[a-z]+/
#[enter(template)]
token "`"
#[enter(main)]
token "{"
#[leave]
token "}"
skip / +/

#[name = "a template string"]
inside template =
  #[leave]
  token "`"
  #[enter(main)]
  token "${"
  token CHARS(string) = /[^`$\\]+|\$|\\./

start expr

rule expr =
  | x=NAME           -> Name(x)
  | "`" ps=part* "`" -> Template(ps)
  | "{" xs=expr* "}" -> Record(xs)

rule part =
  | s=CHARS         -> Text(s)
  | "${" e=expr "}" -> Hole(e)
```

```console
$ polypact run templates.polypact -e '`a ${ {b `c`} } d`'
(Template [(Text "a ") (Hole (Record [(Name "b") (Template [(Text "c")])])) (Text " d")])
```

- `#[enter(NAME)]`, before a token or a skip, makes the lexer go on in that context after it.
- `#[leave]` makes it go back to the context before. The contexts are on a stack, so they can be nested,
  up to 10000 deep. If there is nothing to go back to, as after a `}` too many, the token is like any
  other.
- [Which token wins](#which-token-wins) is decided among the tokens and skips of the context. Nothing is
  inherited: in `template` there are no names, and spaces are not skipped.
- A token can be declared in several contexts, like `` "`" `` above. It is one token for the rules, known
  by its name or its text, and its value has the same type everywhere. The pattern, how the value is made,
  and `#[enter]` and `#[leave]` can differ.

polypact warns if `{` stands beside a `}` with `#[leave]`, but has no `#[enter]`: then the first `}` would
leave, whatever it closes.

If the input ends inside a context that has a name, there is one error for that. It says what the context
is called: `#[name = "..."]`, or its own name without that.

```console exit=1
$ polypact run templates.polypact -e '`a ${ b'
<-e>:1:8: error: end of input inside a template string, which begins at 1:1
```

`#[when(...)]` before `inside` makes the whole context [depend on features](#feature). The tokens that enter
it need the same condition.

The lexer does not look at the grammar: only the tokens decide on the context, also where the input has
syntax errors. [Repairs](rules.md#repair) insert and delete tokens for the parser alone.

A context can have only skips. This way comments can be nested:

```pact file=comments.polypact
grammar Comments

token WORD(string) = /[a-z]+/
skip /[ \n]+/
skip LINE          = /\/\/[^\n]*/
#[enter(comment)]
skip BLOCK         = /\/\*/

#[name = "a comment"]
inside comment =
  #[enter(comment)]
  skip /\/\*/
  #[leave]
  skip /\*\//
  skip /[^*\/]+|[*\/]/

start words

rule words = | xs=WORD* -> xs
```

```console
$ polypact run comments.polypact -e 'a /* b /* c */ d */ e'
["a" "e"]
```

```console exit=1
$ polypact run comments.polypact -e 'a /* b /* c */'
<-e>:1:15: error: end of input inside a comment, which begins at 1:3
```

### Kept skips

Comments are not part of the tree, but a formatter needs them, and so does a program that reads
documentation comments. A `skip` with a name keeps them, like `LINE` and `BLOCK` above: the parser does not
see them, and actions cannot use them, but your program gets [their list](api.md#skipped-text), with
the kind, the text and the location of each.

```console
$ polypact run comments.polypact --tokens --skipped --table -e 'a /* b /* c */ d */ e // f'
1:1-1:2	WORD	"a"
1:3-1:20	BLOCK	"/* b /* c */ d */"
1:21-1:22	WORD	"e"
1:23-1:27	LINE	"// f"
1:27-1:27	end of input	""
```

- The names are shared with the tokens: a skip and a token cannot have the same one. Rules cannot use that of
  a skip.
- If a skip with a name enters a context, all up to the `#[leave]` is one piece, with what is nested in
  it. Such a context can have only skips without names.
- A parser whose spec has no names for its skips does not do anything for this.

## Regular expressions

Regular expressions are written between slashes: `/[0-9]+/`.

| Syntax | Matches |
|---|---|
| `a`, `é`, `日` | The character itself, except for the special ones: `\ / . [ ] ( ) { } \| * + ? ^ $` |
| `\n` `\t` `\r` `\0` | Line feed, tab, carriage return, NUL |
| `\/`, `\.`, `\\`, ... | A special character |
| `\u{3B1}` | The character with this code point |
| `\xHH` | The character with this code point up to `\x7F`, above that the **byte** with this value (see below) |
| `.` | Any character but a line feed |
| `[abc]`, `[a-z]` | One of these characters |
| `[^abc]` | Any other character |
| `\d` `\w` `\s` | `[0-9]`, `[0-9a-zA-Z_]`, white space (space, `\t`, `\n`, `\r`, vertical tab, form feed): ASCII only |
| `\D` `\W` `\S` | Any other character |
| `\p{Lu}`, `\P{Lu}` | A character that has, or does not have, this Unicode property |
| `(r)` | `r` |
| `r s`, without the space | `r`, then `s` |
| `r\|s` | `r` or `s` |
| `r*` `r+` `r?` | Any number of `r`, at least one, at most one |
| `r{3}` `r{2,}` `r{2,5}` | This many (at most 1000) |

Spaces are matched like other characters. There are no anchors, no lookahead, no lazy repetitions
such as `.*?`, and no flags. For a text up to the next quote, say what is in it: `/"[^"]*"/`.

The properties are

- the general categories, by their short or long names: `L` or `Letter`, `Nd` or `Decimal_Number`,
- `XID_Start` and `XID_Continue`, the characters of identifiers:
  `/[\p{XID_Start}_]\p{XID_Continue}*/` matches the identifiers of Python and Rust,
- the scripts: `Script=Hiragana` or `sc=Hira`. With `Script_Extensions=Hiragana` or `scx=Hira`,
  characters that several scripts share, such as `ー`, are there too,
- `White_Space` and `Any`.

```pact file=unicode.polypact
grammar Unicode

token WORD(string)  = /\p{L}+/
token QUOTE(string) = /«[^«»]*»/
token STR(string)   = /"[^"\n]*"/

skip / /

start text

rule text = | xs=word* -> xs

rule word = | x=WORD -> x | x=QUOTE -> x | x=STR -> x
```

```console
$ polypact run unicode.polypact -e 'λόγος «日本» "é"'
["λόγος" "«日本»" "\"é\""]
```

**Bytes.** The input is UTF-8, and a token never starts or ends inside a character. `\xHH` above
`\x7F` is for bytes that are not text, or for a byte order mark, `/\xEF\xBB\xBF/`. A pattern of
bytes that could end inside a character is an error. If the input is not valid UTF-8, each wrong
byte counts as the character U+FFFD.

It is an error if a pattern matches the empty text, or if it is so large that the lexer would not
fit in a reasonable amount of memory.

## `start`

```pact file=starts.polypact
grammar Starts

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+"
skip / /

start sum
start number

rule sum = | xs=separated_nonempty_list("+", number) -> xs

rule number = | n=NUM -> n
```

Parsing starts at a start rule, and has to reach the end of the input. A spec has one or more, which
get parse functions of their own (`parse_sum`, `parse_number`):

```console
$ polypact run starts.polypact -e '1 + 2'
[1 2]
$ polypact run starts.polypact --start number -e '1'
1
```

`start sum number` declares both at once.

## `extern`

An `extern` is a function that you write in the target language. It is for what Pact cannot do, or
for a function that you have already:

```pact file=versions.polypact
grammar Versions

type Version = { major: int, minor: int }

extern read_version(string) -> Version

token VERSION(Version) = /v[0-9]+\.[0-9]+/ -> read_version($text)

start version

rule version = | v=VERSION -> v
```

The generated parse functions then take an object with the implementations, in the way of the
target. In Python:

```python file=versions_main.py
import versions


class Externs:
    def read_version(self, text: str) -> versions.Version:
        major, minor = text[1:].split(".")
        if int(major) > 9:
            raise versions.ActionError("there is no such version")
        return versions.Version(int(major), int(minor))


print(versions.parse_version("v1.12", Externs()))
try:
    versions.parse_version("v10.0", Externs())
except versions.ParseError as error:
    print(error)
```

```console
$ polypact build versions.polypact --target python
wrote ./versions.py (4 states, 2 productions)
$ python3 versions_main.py
Version(major=1, minor=12)
1:1: there is no such version
```

- An extern reports an error of the input in the way of its target ([the pages of the
  targets](README.md) say how). The error is located at the token, or at the rule whose action calls
  it.
- An extern must not have effects that anyone can see, and must give the same result for the same
  arguments. The parser may call it more or less often than you expect, or not at all.
- `polypact run` cannot call externs. An action that does is an error:

```console exit=1
$ polypact run versions.polypact -e 'v1.2'
<-e>:1:1: error: extern `read_version` is not available in `polypact run`
```

## `feature`

A feature is a choice that the user of the parser makes. A spec with features describes several
languages at once:

```pact file=dialects.polypact
grammar Dialects

feature macros                // on or off
feature std = | v1 | v2 | v3  // one of these

token NAME(string) = /[a-z]+/
token ";"

#[when(std >= v2)]
token "async"

skip / /

start program

rule program = | xs=stmt* -> xs

rule stmt =
  | x=NAME ";"                                     -> x
  | #[when(std >= v2)] "async" x=NAME ";"          -> "async " ++ x
  | #[when(macros && std != v1)] a=NAME b=NAME ";" -> a ++ " " ++ b
```

```console
$ polypact run dialects.polypact -e 'async;'
["async"]
$ polypact run dialects.polypact -e 'async f;' -F std=v2
["async f"]
$ polypact run dialects.polypact -e 'define f;' -F std=v3 -F macros
["define f"]
```

`feature name` is off by default. `feature name = | a | b | ...` has the first value by default, or
the one that `#[default(...)]` names:

<!-- context
grammar T
token "x"
start s
rule s = | #[when(std >= c99)] "x" -> () | "x" "x" -> ()
-->
```pact
#[default(c17)]
feature std = | c89 | c99 | c17 | c23
```

`#[when(...)]` goes before a `rule`, a `token` or a `skip`, or after the `|` of an alternative. Its
condition is one of:

| Condition | True if |
|---|---|
| `macros` | the feature is on |
| `std == v2`, `std != v2` | the feature has this value, or another one |
| `std < v2`, `<=`, `>`, `>=` | its value comes earlier or later in the declaration |
| `c && d`, `c \|\| d`, `!c` | both are, one of them is, it is not |

`&&` binds more tightly than `||`, and there are parentheses, as in the expressions of Pact.

- Where the condition is false, it is as if the declaration or alternative were not there.
  Alternatives that use a token or rule that is not there are left out too. In the first command
  above, `async` is a `NAME`.
- A name can be declared only once, also if the conditions exclude each other. Write one rule with an
  alternative for each, or tokens with different names.
- Every combination of features gets its own parse table (combinations with the same grammar share
  one), and polypact checks all of them. A problem that only some have is reported with the
  combinations. A spec can have up to 64 combinations.
- The parse functions take the features ([in every target](api.md#features-and-levels)). Actions
  cannot see them. A spec that needs to know them can put them in the tree, by a rule that has one
  alternative for each:

<!-- context
grammar T
feature std = | v1 | v2
token "x"
start s
rule s = | v=version "x" -> v
type Version = V1 | V2
-->
```pact
rule version =
  | #[when(std == v1)] -> V1
  | #[when(std == v2)] -> V2
```

### Input of another dialect

After a syntax error, a parser with features looks whether the text would be right with others. If so, the
errors are what the text requires that the chosen features do not have, with the condition of the `#[when]`:

```console exit=1
$ polypact run dialects.polypact -e 'x; async f; define g;'
<-e>:1:4: error: "async" requires std >= v2
<-e>:1:20: error: requires macros && std != v1
```

An alternative is reported where the text first differs from what the chosen features have: here at `g`. This one has
no name that a message could give. `#[name = "..."]` beside its `#[when]` gives it
one:

<!-- context
grammar T
feature macros
token NAME(string) = /[a-z]+/
token ";"
start s
rule s =
  | a=NAME ";"             -> a
  | u=macro                -> u
-->
```pact
rule macro =
  | #[when(macros)] #[name = "a macro"] a=NAME b=NAME ";" -> a ++ b
```

Then the message is `a macro requires macros`.

A program can also have such text parsed all the same, with the option [`lenient`](api.md#other-dialects) of the
parse functions, or on the command line:

```console
$ polypact run dialects.polypact -e 'x; async f; define g;' --lenient warning
<-e>:1:4: warning: "async" requires std >= v2
<-e>:1:20: warning: requires macros && std != v1
["x" "async f" "define g"]
```

- The parser tries the other combinations of features, up to 16, and takes the first one that reads the whole text
  and tells what it needs.
  Those come first that change least: later values of `std` before `macros` turned on, and features set back
  to an earlier value, or off, last.
- If there is none, the errors are those of the chosen features. A combination may read the whole text though nothing
  that it needs can be named, for example where only a precedence differs. The errors stay the same then too, and
  with `lenient` they are the reports.
- The value beside the errors is that of the chosen features, with what [recovery](rules.md#recovery) and repairs made of
  the text, even where the errors do not tell of these.
- A place is reported once, with the strongest condition, by the name of the token if that has the same one. There
  are at most 100 places.
- A `skip` with a condition, such as that of a comment, is reported too, by its name, or by the `#[name]` of the context
  that it enters. What is in such a context is not reported again, and neither is a text that the chosen features skip as
  well, by another `skip`.
- What the chosen features can read in another way needs nothing. So an alternative that has a `#[when]` only because it
  is written in two ways is not reported.
- In a part that the chosen features have no rule for at all, only the place where it begins to differ is reported, and
  tokens that they do not have.
- This costs time only after a syntax error, and the tables of the conditions. A
  spec whose features change nothing in its grammar has neither. The `..._tokens` functions do not try other
  features: the tokens are already made.
- Trying runs no actions, but for specs with [effects](effects.md) and `#[glr]`: what a token is, or which reading is
  the best, is known only from them. With effects an action that fails there is an error like others.
  With `#[glr]` it is none, and every alternative with a false condition is reported, also if there is another way to read
  the text.

## `test`

```pact file=tested.polypact
grammar Tested

feature minus

type Expr = Num(int) | Add(Expr, Expr) | Sub(Expr, Expr)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" "-"
skip / /

precedence = left "+" "-"

start expr

rule expr =
  | n=NUM                            -> Num(n)
  | a=expr "+" b=expr                -> Add(a, b)
  | #[when(minus)] a=expr "-" b=expr -> Sub(a, b)

test expr "1 + 2" = Add(Num(1), Num(2))

test expr "1 +" fails

test expr "1 + +" fails "expected"

#[features(minus)]
test expr "1 - 2" = Sub(Num(1), Num(2))
```

```console
$ polypact test tested.polypact
tested.polypact:20:1: test expr "1 + 2" ... ok
tested.polypact:22:1: test expr "1 +" ... ok
tested.polypact:24:1: test expr "1 + +" ... ok
tested.polypact:26:1: test expr "1 - 2" ... ok
4 passed; 0 failed
```

- `test rule "input" = value` parses the input from this rule, which has to be a start rule, and
  compares the value. Locations are not compared, and a field of type `loc` may be left out.
- `test rule "input" fails` expects an error, and `fails "text"` one whose message contains the
  text.
- `#[features(...)]` sets features for the test.

[`polypact test`](cli.md#polypact-test) runs them. The generated parsers do not contain them.

## Attributes

An attribute stands before what it is about: on a line before a declaration, or after the `|` of an
alternative.

| Attribute | On | Meaning |
|---|---|---|
| `#[glr]` | `grammar` | Make a [GLR parser](rules.md#glr-parsers) |
| `#[expect(N)]` | `grammar` | The grammar has N [conflicts](rules.md#conflicts) |
| `#[repair]` | `grammar` | [Repair](rules.md#repair) syntax errors |
| `#[name = "an expression"]` | a rule, `inside` | Its name in [error messages](rules.md#error-messages) |
| `#[name = "a macro"]` | an alternative with `#[when]` | What [requires other features](#input-of-another-dialect) |
| `#[inline]` | a rule | [Put its alternatives](rules.md#inline) where it is used |
| `#[check(f)]` | a start rule | Run the [check](expressions.md#checks) `f` on its value |
| `#[missing = value]` | a rule or a token | [Repairs](rules.md#repair) may insert it, with this value |
| `#[when(condition)]` | a rule, a token, a skip, `inside`, an alternative | [Only with these features](#feature) |
| `#[enter(context)]`, `#[leave]` | a token, a skip | [Go on in another lexical context](#lexical-contexts), or in the one before |
| `#[default(v)]` | a feature with values | [Its default](#feature) |
| `#[prec(X)]` | an alternative | Its [precedence](rules.md#precedence) is that of X |
| `#[prefer]` | an alternative | In a GLR parser, [the reading to prefer](rules.md#glr-parsers) |
| `#[features(gnu, std = v2)]` | a test | The features to [test](#test) with |
