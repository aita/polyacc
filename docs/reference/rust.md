# Rust

`polypact build notes.polypact --target rust` writes one module, `notes.rs`. Use it with `mod notes;`.
It is Rust 2021 and needs no crates.
`--opt module=<name>` gives the module another name ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in Rust. The
[tutorial](../tutorial/rust.md) has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```rust file=main.rs
mod notes;

use notes::{Arena, PartKind, Priority};

struct Externs;

impl notes::Externs for Externs {
    fn unquote<'a>(&self, _arena: &'a Arena, text: &'a str) -> Result<&'a str, String> {
        match &text[1..text.len() - 1] {
            "" => Err("empty text".to_string()),
            inner => Ok(inner),
        }
    }
}

const INPUT: &str = r#"note "milk" ! due 12/24 "whole" link "https://example.org" as "shop";
note "rest" line;"#;

fn main() -> Result<(), notes::ParseError> {
    let arena = Arena::new();
    for note in notes::parse_notes(&arena, INPUT, &Externs).into_result()? {
        let high = if note.priority == Priority::High { "(high)" } else { "" };
        println!("{} {} {}", note.loc.start, note.title, high);
        if let Some((month, day)) = note.due {
            println!("  due {month}/{day}");
        }
        for part in note.body {
            match part.kind {
                PartKind::Text(s) => println!("  text: {s}"),
                PartKind::Link { url, label } => println!("  link: {url} {label:?}"),
                PartKind::Line => println!("  line"),
            }
        }
    }

    if let Err(e) = notes::parse_notes(&arena, "note \"\";", &Externs).into_result() {
        println!("{e}");
    }
    Ok(())
}
```

```console
$ polypact build notes.polypact --target rust
wrote ./notes.rs (28 states, 20 productions)
$ rustc --edition 2021 main.rs
$ ./main
1:1 milk (high)
  due 12/24
  text: whole
  link: https://example.org Some("shop")
2:1 rest
  line
1:6: empty text
```

## Functions

For a start rule `notes`. The arguments in brackets are there only if the spec has
[externs](#externs), or [features or diagnostics](api.md#features-and-levels), in this order.

| Function | Result |
|---|---|
| `parse_notes(&arena, text[, &externs])` | A `Parsed<T>` |
| `parse_notes_tokens(&arena, tokens[, &externs])` | The same from a `Vec<Token>` |
| `options.parse_notes(&arena, text[, &externs])`, `options.parse_notes_tokens(...)` | The same with `ParseOptions` |
| `check_notes(&arena, value[, &externs][, &levels])` | A `Vec<Report>`. Only with `#[check]` |
| `start_notes(&arena[, &externs][, features])` | A `Checkpoint` |
| `tokenize(&arena, text[, &externs][, features][, &mut skipped])` | A `Vec<Token>` |
| `to_sexp(&value)` | The [S-expression](cli.md#polypact-run) |

- `Parsed` has the fields `value` (an `Option`), `errors` and `diagnostics`. `ok()` tells whether the
  parse succeeded. `into_result()` gives a `Result<T, ParseError>`, for `?`.
- `ParseError` has the fields `errors` and `diagnostics`. It implements `std::error::Error`, prints as
  `1:5: message (and 2 more errors)`, and does not borrow from the arena.
- `ParseOptions` has the fields `max_errors` and [`max_depth`](api.md#the-limit-of-nesting), and if the spec has a use
  for them `features`, `levels` and `glr_limit`. It implements `Default`: `ParseOptions { max_errors: 1, ..Default::default() }`. See
  [Options](api.md#options).
- `SyntaxError` has the fields `loc`, `message`, `expected` and `found`. It implements
  `std::error::Error`, prints as `1:5: message`, and does not borrow from the arena.
- `Report` has the fields `level` (`Level::Warning` or `Level::Error`), `diagnostic` (an `Option`),
  `message` and `loc`.
- `Features` and `Levels` are structs with a field for each feature or diagnostic, and implement
  `Default`. `levels.set("unknown-name", Level::None)` takes a name or code. `DIAGNOSTICS` lists the
  diagnostics, and `d.info()` gives the code and name of one.
- `Token` has the fields `kind`, `value`, `loc` and `text`. The kinds are `TOK_EOF`, `TOK_STRING`
  and so on. `token.value.get::<i64>()` is an `Option`.
- With [handlers](effects.md), `States` has a field for the state of each, `scopes` for `Scopes`.
  `States::new(&arena[, &externs])` gives the initial ones of the spec, in a `Result` if one can raise an
  error. `ParseOptions` has a field `states` for the states at the start, and `start_notes` takes them as its
  last argument (`None`: the initial ones). `env.states()` and the field `states` of
  `Checkpoint::Accepted` are those at that point.

## Types

| Pact | Rust |
|---|---|
| `int`, `float`, `bool`, `string` | `i64`, `f64`, `bool`, `&'a str` |
| `List<T>` | `&'a [T]` |
| `Option<T>` | `Option<T>` |
| `(A, B)`, `()` | `(A, B)`, `()` |
| `Map<K, V>` | `Map<'a, K, V>`, with `get`, `set`, `remove`, `len` and `entries`. `set` and `remove` give a new map |
| an enumeration | an `enum`: `Priority::High` |
| a variant type | `Part<'a>`, with the fields `kind`, an enum `PartKind<'a>`, and `loc` |
| a record | `Note<'a>`, whose fields are those of a struct `NoteData<'a>` |
| `loc` | `Loc { start, end }`, of two `Pos { offset, line, col }` |

- `Part` and `Note` are references into the [arena](#memory). They are `Copy`, so matching on
  `part.kind` gives the fields by value.
- `==` on variants leaves the location out.
- To make a value yourself: `Part::new(&arena, PartKind::Text("a"), loc)`,
  `Note::new(&arena, NoteData { .. })`.
- A name that is a keyword or taken gets a `_` at the end.

## Types that you have already

If your program has types for the tree, the parser can make values of those, and nothing has to be converted. They are in the
arena too. The spec still says what the tree looks like, as for any target. A table says which types your modules have, and
what is called otherwise there. With this spec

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

and this module

```rust file=ast.rs
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Expr<'a> {
    pub desc: Desc<'a>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug)]
pub enum Desc<'a> {
    Num(i64),
    Binary { left: &'a Expr<'a>, op: Op, right: &'a Expr<'a> },
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Plus,
    Minus,
}
```

begin with the table that `polypact types` makes from the spec, which says that the module has all types, with the
names of the parser's own types:

```console
$ polypact types arith.polypact --target rust --module crate::ast -o arith.types
```

Then give the names of your module with `as`, where they are others, and take out the types that it does not have:

```text file=arith.types
extern rust "crate::ast"

type loc as Span
type Expr { kind as desc: Desc, loc as span } = Bin as Binary
type Op = Add as Plus | Sub as Minus
```

- `extern rust "crate::ast"` names the module of the types after it, up to the next `extern`.
- What has the same name in your module can be left out, as `Num` and the fields of `Bin` here. The names are those of the spec,
  and `as` gives yours: `Bin { left as lhs } as Binary`. A type without other names is just `type Op`.
- `type loc` is the struct of locations. Its fields are `line`, `column`, `end_line` and `end_column`, which count from 1, of any
  type of integers. Other names go as in a record: `type loc = { column as col }`. It is needed if some type has a location.
- `{ kind as desc: Desc, loc as span }` after the name of a variant type says that it is a struct with these two fields: one with
  the constructor, whose type is the enum `Desc`, and one with the location. Without `: Desc`, the enum is `ExprKind`. With
  `{ kind }`, there is no location, and without the braces, the type itself is the enum.
- Fields without names in the spec have none here either: `Num(i64)`. With `Num(value)`, it is `Num { value: i64 }`.
- Your types need exactly the fields of the spec. If one is missing, `rustc` says so in the generated module: `struct ast::Expr
  has no field named span`. It also does if there is one that the spec does not have: `missing field`.
- A type that is not in the table is generated as before. A type in the table can only contain others that are in it.

With the table, `arith::parse_expr` gives a `&ast::Expr`:

```rust file=evaluate.rs
mod arith;
mod ast;

use ast::{Desc, Expr, Op};

fn evaluate(e: &Expr) -> i64 {
    match e.desc {
        Desc::Num(n) => n,
        Desc::Binary { left, op: Op::Plus, right } => evaluate(left) + evaluate(right),
        Desc::Binary { left, op: Op::Minus, right } => evaluate(left) - evaluate(right),
    }
}

fn main() -> Result<(), arith::ParseError> {
    let arena = arith::Arena::new();
    let e = arith::parse_expr(&arena, "10 - 4 + 1").into_result()?;
    println!("{}, up to column {}", evaluate(e), e.span.end_column);
    Ok(())
}
```

```console
$ polypact build arith.polypact --target rust --types arith.types
wrote ./arith.rs (8 states, 5 productions)
$ rustc --edition 2021 evaluate.rs
$ ./evaluate
7, up to column 11
```

The types must be written like this:

- A field with another type of the table is a reference, `&'a Expr<'a>`, but an enum without fields is there itself. The others are
  as in the generated types: `&'a [..]` for lists, `&'a str`, `Option<..>`, `i64`, `f64`, `Map<'a, ..>` of the generated module.
- A type has the lifetime `'a` if it contains such a reference, and else none, like `Op` above.
- All are `Copy`, since the arena never runs a `Drop`. So they cannot have a `String`, a `Vec` or a `Box`. If a
  generated type contains one, it also must be `Debug` and `PartialEq`, and if it is the key of a map, `Ord`.
- All fields are visible to the generated module, and there are no others than those in the table.

`to_sexp`, `to_owned` and `Owned` work as for the generated types: `to_owned(e)` is an `Owned<&'static ast::Expr<'static>>`.

A location cannot be inside a list, an option, a map or a tuple of such a type, nor in a field `loc: loc` of one of its
constructors. The type of the [diagnostics](expressions.md#checks) is always generated.

## Externs

`Externs` is a trait with a method for each `extern`. A method returns `Err(message)` to report an
error of the input. A string or list that it makes has to live in the arena: `arena.alloc_str(&s)`,
`arena.alloc_slice(&xs)`.

## Checkpoints

`Checkpoint` is an enum: `InputNeeded(env)`, `Shifting { .. }`, `AboutToReduce { .. }`,
`HandlingError(..)`, `Accepted { value, errors }` and `Rejected { error, errors }`. `offer` and
`resume` are its methods, and panic if they do not fit. The methods of `Env` are `state`,
`lookahead`, `errors`, `expected_tokens`, `acceptable`, `stack`, `top`, `pop`, `items` and
`production`. Values have the type `StackValue`: `value.get::<&[Note]>()` gives an `Option`.

```rust file=complete.rs
mod notes;

use notes::{Arena, Checkpoint};

struct Externs;

impl notes::Externs for Externs {
    fn unquote<'a>(&self, _arena: &'a Arena, text: &'a str) -> Result<&'a str, String> {
        Ok(&text[1..text.len() - 1])
    }
}

fn expected(text: &str) -> Vec<String> {
    let arena = Arena::new();
    let mut cp = notes::start_notes(&arena, &Externs);
    for token in notes::tokenize(&arena, text, &Externs) {
        if token.kind == notes::TOK_EOF || !matches!(cp, Checkpoint::InputNeeded(_)) {
            break;
        }
        cp = cp.offer(token);
        while matches!(cp, Checkpoint::Shifting { .. } | Checkpoint::AboutToReduce { .. }) {
            cp = cp.resume();
        }
    }
    match cp {
        Checkpoint::InputNeeded(env) => env.expected_tokens(),
        _ => vec![],
    }
}

fn main() {
    println!("{:?}", expected("note \"milk\" due 12"));
    println!("{:?}", expected("note \"milk\" link \"url\""));
}
```

```console
$ rustc --edition 2021 complete.rs
$ ./complete
["\"/\""]
["STRING", "\"link\"", "\"as\"", "\"line\"", "\";\""]
```

## Memory

Everything that a parse makes lives in an `Arena`, and is freed with it. The compiler makes sure
that no value outlives it. An arena can hold several parses, and `arena.reset()` empties it for the
next one. The text is copied, so it does not have to live as long.

A value that shall outlive its arena goes in an `Owned`, which has an arena of its own:

```rust file=owned.rs
mod notes;

use notes::{Arena, Note, Owned};

struct Externs;

impl notes::Externs for Externs {
    fn unquote<'a>(&self, _arena: &'a Arena, text: &'a str) -> Result<&'a str, String> {
        Ok(&text[1..text.len() - 1])
    }
}

/// Parses into a new arena
fn parse(text: &str) -> Result<Owned<&'static [Note<'static>]>, notes::ParseError> {
    Owned::try_new(|arena| notes::parse_notes(arena, text, &Externs).into_result())
}

/// Copies a part of a tree
fn first(text: &str) -> Result<Owned<Note<'static>>, notes::ParseError> {
    let arena = Arena::new();
    let all = notes::parse_notes(&arena, text, &Externs).into_result()?;
    Ok(notes::to_owned(all[0]))
}

fn main() -> Result<(), notes::ParseError> {
    let all = parse("note \"milk\"; note \"rest\";")?;
    let last = all.map::<Note>(|notes| notes[1]);
    println!("{} {}", all.get().len(), last.get().title);
    println!("{}", first("note \"milk\";")?.get().title);
    Ok(())
}
```

```console
$ rustc --edition 2021 owned.rs
$ ./owned
2 rest
milk
```

- `get()` gives the value. `map` gives an `Owned` of a part, which shares the arena.
- An `Owned` can be cloned, which copies nothing, and sent to other threads.
