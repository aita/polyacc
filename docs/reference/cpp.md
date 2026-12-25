# C++

`polypact build notes.polypact --target cpp` writes `notes.hpp` and `notes.cpp`. They are C++17 and
need only the standard library. Everything is in the namespace `notes`.
`--opt module=<name>` and `--opt namespace=acme::notes` give the files and the namespace other names ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in C++. The
[tutorial](../tutorial/cpp.md) has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```cpp file=main.cpp
#include <iostream>

#include "notes.hpp"

using notes::Part;

struct Externs : notes::Externs {
    notes::Result<std::string_view, std::string> unquote(notes::Arena&, std::string_view text) const override {
        if (text.size() == 2) return notes::err("empty text");
        return text.substr(1, text.size() - 2);
    }
};

const char* input = R"(note "milk" ! due 12/24 "whole" link "https://example.org" as "shop";
note "rest" line;)";

int main() {
    Externs externs;
    notes::Arena arena;
    auto all = notes::parse_notes(arena, input, externs);
    if (!all.ok()) return 1;
    for (const notes::Note& n : *all.value) {
        std::cout << n.loc.start << " " << n.title << (n.priority == notes::Priority::High ? " (high)" : "") << "\n";
        if (n.due) {
            auto [month, day] = *n.due;
            std::cout << "  due " << month << "/" << day << "\n";
        }
        for (const Part& p : n.body) {
            if (auto text = p.get_if<Part::Text>()) {
                std::cout << "  text: " << text->f0 << "\n";
            } else if (auto link = p.get_if<Part::Link>()) {
                std::cout << "  link: " << link->url << " " << link->label.value_or("") << "\n";
            } else {
                std::cout << "  line\n";
            }
        }
    }

    auto bad = notes::parse_notes(arena, "note \"\";", externs).into_result();
    if (!bad) std::cout << bad.error() << "\n";
}
```

```console
$ polypact build notes.polypact --target cpp
wrote ./notes.hpp (28 states, 20 productions)
wrote ./notes.cpp (28 states, 20 productions)
$ g++ -std=c++17 -Wall -Wextra -o main main.cpp notes.cpp
$ ./main
1:1 milk (high)
  due 12/24
  text: whole
  link: https://example.org shop
2:1 rest
  line
1:6: empty text
```

## Functions

For a start rule `notes`. The arguments in brackets are there only if the spec has
[externs](#externs), or [features or diagnostics](api.md#features-and-levels), in this order.
Options, features and levels can be left out.

| Function | Result |
|---|---|
| `parse_notes(arena, text[, externs], options)` | A `Parsed<T, D>` |
| `parse_notes_tokens(arena, tokens[, externs], options)` | The same from a `std::vector<Token>` |
| `check_notes(arena, value[, externs][, levels])` | A `std::vector<Report>`. Only with `#[check]` |
| `start_notes(arena[, externs][, features][, states])` | A `Checkpoint` |
| `tokenize(arena, text[, externs][, features][, skipped])` | A `std::vector<Token>` |
| `to_sexp(value)` | The [S-expression](cli.md#polypact-run) |

- `ParseOptions` has the members below.
  - `max_errors`: the parse stops at this many syntax errors. 0 stands for 100, and `SIZE_MAX` is no
    limit. With 1, the parser does not try to go on after an error.
  - `max_depth`: how deep values may be [nested](api.md#the-limit-of-nesting). 0 stands for 1000, and `SIZE_MAX` is
    no limit.
  - `features` and `levels`, if the spec has [some](api.md#features-and-levels).
  - `glr_limit`, with [`#[glr]`](api.md): how many reductions the parser may make for each token. 0
    stands for 200, and `SIZE_MAX` is no limit.
- `Parsed` has the members `value` (a `std::optional`), `errors` (the syntax errors, in the order of
  the input) and `diagnostics` (what `#[check]` reported). There may be a value beside errors, which
  [recovery](rules.md#recovery) or [repair](rules.md#repair) made.
  - `ok()`: there are neither syntax errors nor reports of errors.
  - `into_result()`: a `Result<T, ParseError>`, with the value if all is `ok()`.
  - `value_or_throw()`: the value if all is `ok()`. Otherwise it throws the `ParseError`.
- A `Result` converts to `bool`. `*r` and `r->` give the value, and `r.error()` the error.
- `ParseError` is a `std::exception` with the members `errors` and `diagnostics`, whose `diagnostic`
  is only the code and name. `what()`, `to_string()` and `<<` give the first error and how many more
  there are: `1:5: message (and 2 more errors)`.
- `SyntaxError` has the members `loc`, `message`, `expected` and `found`. `to_string()` and `<<`
  give `1:5: message`.
- `Report` has the members `level` (`Level::Warning` or `Level::Error`), `diagnostic` (a
  `std::optional`), `message` and `loc`.
- `Features().with_gnu().with_std_(Std::C17)` sets features. `Levels` has a member for each
  diagnostic. Both have a function `set` that takes names. `DIAGNOSTICS` lists the diagnostics, and
  `diagnostic_info(d)` gives the code and name of one.
- With [handlers](effects.md), `States` has a member for the state of each, `scopes` for `Scopes`.
  `initial_states(arena[, externs])` gives the initial ones of the spec, in a `Result` if one can
  raise an error. `ParseOptions` has a member `states` (a `std::optional`) for the states at the
  start. `env.states()` and the member `states` of `Accepted` are those at that point.
- `Token` has the members `kind`, `value`, `loc` and `text`. The kinds are `TOK_EOF`, `TOK_STRING`
  and so on. `value_as<int64_t>(token.value)` gives a pointer, or `nullptr` if it is of another
  type.

## Types

| Pact | C++ |
|---|---|
| `int`, `float`, `bool`, `string` | `int64_t`, `double`, `bool`, `std::string_view` |
| `List<T>` | `List<T>`, a range with `size()` and `[i]` that cannot be changed |
| `Option<T>` | `std::optional<T>` |
| `(A, B)`, `()` | `std::tuple<A, B>`, `Unit` (`std::monostate`) |
| `Map<K, V>` | `Map<K, V>`, with `get`, `set`, `remove`, `size`, `contains` and `entries`. `set` and `remove` give a new map |
| an enumeration | an `enum class`: `Priority::High` |
| a variant type | a class `Part`, with a struct in it for each constructor: `Part::Text`, `Part::Link`, `Part::Line` |
| a record | a `struct`, held by value |
| `loc` | `Loc { start, end }`, of two `Pos { offset, line, col }` |

- `part.is<Part::Text>()` asks which constructor it is, `part.as<Part::Text>()` gives its struct,
  and `part.get_if<Part::Text>()` a pointer or `nullptr`. `part.kind()` is a `std::variant` for
  `std::visit`. `part.loc()` is the location.
- Fields without a name are `f0`, `f1` and so on.
- To make a value yourself: `Part(arena, Part::Text{"a"}, loc)`, `List<Part>::of(arena, {a, b})`,
  `arena.str(s)`.
- A name that is a keyword or taken gets a `_` at the end.

## Types that you have already

If your program has types for the tree, the parser can make values of those, and nothing has to be converted. They are in the
arena too. The spec still says what the tree looks like, as for any target. A table says which types your headers have, and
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

and this header

```cpp file=ast.hpp
#pragma once
#include <cstdint>
#include <variant>

namespace ast {

struct Span {
    int line, column, end_line, end_column;
};

enum class Op { Plus, Minus };

struct Expr;

struct Num {
    int64_t value;
};

struct Binary {
    const Expr* left;
    Op op;
    const Expr* right;
};

struct Expr {
    std::variant<Num, Binary> desc;
    Span span;
};

} // namespace ast
```

begin with the table that `polypact types` makes from the spec, which says that the header has all types, with the
names of the parser's own types:

```console
$ polypact types arith.polypact --target cpp --module ast.hpp -o arith.types
```

Then give the names of your header with `as`, where they are others, and take out the types that it does not have:

```text file=arith.types
extern cpp "ast.hpp" as ast

type loc as Span
type Expr { kind as desc, loc as span } = Num(value) | Bin as Binary
type Op = Add as Plus | Sub as Minus
```

- `extern cpp "ast.hpp" as ast` names the header of the types after it, up to the next `extern`, and their namespace. One in
  another is written in quotes: `as "lib::ast"`. Without `as`, the types are in none.
- What has the same name in your header can be left out, as the fields of `Bin` here. The names are those of the spec,
  and `as` gives yours: `Bin { left as lhs } as Binary`. A type without other names is just `type Op`.
- `type loc` is the struct of locations. Its fields are `line`, `column`, `end_line` and `end_column`, which count from 1, of any
  type of integers. Other names go as in a record: `type loc = { column as col }`. It is needed if some type has a location.
- `{ kind as desc, loc as span }` after the name of a variant type says that it is a struct with these two fields: a
  `std::variant` of the constructors, and the location. With `{ kind }`, there is no location, and without the braces, the
  type itself is the `std::variant`, or a struct derived from one.
- Each constructor is a struct in the namespace. For one that is in another struct, write `Num(value) as "Expr::Num"`. The order
  in the `std::variant` does not matter.
- `Num(value)` names fields that have no names in the spec, in their order.
- Your structs need every field of the spec. If one is missing, the compiler says so in the generated files: `'struct ast::Num'
  has no member named 'value'`. Fields that the spec does not have get their default values, or zero.
- A type that is not in the table is generated as before. A type in the table can only contain others that are in it.

With the table, `arith::parse_expr` gives a `const ast::Expr*`:

```cpp file=evaluate.cpp
#include "arith.hpp"
#include <iostream>

int64_t evaluate(const ast::Expr* e) {
    if (auto* n = std::get_if<ast::Num>(&e->desc)) return n->value;
    auto& b = std::get<ast::Binary>(e->desc);
    int64_t left = evaluate(b.left), right = evaluate(b.right);
    return b.op == ast::Op::Plus ? left + right : left - right;
}

int main() {
    arith::Arena arena;
    const ast::Expr* e = arith::parse_expr(arena, "10 - 4 + 1").value_or_throw();
    std::cout << evaluate(e) << ", up to column " << e->span.end_column << "\n";
}
```

```console
$ polypact build arith.polypact --target cpp --types arith.types
wrote ./arith.hpp (8 states, 5 productions)
wrote ./arith.cpp (8 states, 5 productions)
$ g++ -std=c++17 -Wall -Wextra -o evaluate evaluate.cpp arith.cpp
$ ./evaluate
7, up to column 11
```

`arith.hpp` includes `ast.hpp`, which needs nothing of the parser. The types must be written like this:

- A field with a variant type of the table is a pointer to `const`, `const Expr*`. One with an enumeration or a record is that
  itself, as in the generated types. An enumeration is an `enum class` or an `enum`.
- A field with a list can be of any type that is made from a pointer and a length, or from two pointers, and has `begin()` and
  `size()`: a class of yours that only points to the elements, `std::span<const T>` of C++20, or `std::vector<T>`, which copies them.
- A field with a string is a `std::string_view` or a `std::string`, and one with an option a `std::optional`. The others are
  `int64_t`, `double`, `bool` and `std::tuple`. Other types of numbers must not be narrower.
- All types can be made without arguments, `Expr{}`, and have no `const` members. The parser then assigns the fields.
- The arena runs the destructors of variant types when it is reset or destroyed. That takes time, so `std::string_view` and
  pointers are better. A record must be trivially copyable.

`to_sexp` and `to_owned` work as for the generated types: `to_owned(e)` is an `Owned<const ast::Expr*>`.

A type of a table cannot have a map, nor a list in a list or tuple. A location cannot be inside a list, an option or a tuple of
such a type, nor in a field `loc: loc` of one of its constructors. The type of the [diagnostics](expressions.md#checks) is
always generated.

## Externs

`Externs` is a class with a virtual function for each `extern`. A function returns the result, or
`err("message")` to report an error of the input. A string or list that it makes has to live in the
arena, which it gets as its first argument: `arena.str(s)`.

## Checkpoints

A `Checkpoint` is one of the structs `InputNeeded` (`env`), `Shifting` (`before`, `after`),
`AboutToReduce` (`env`, `production`), `HandlingError` (`env`, `error`), `Accepted` (`value`,
`errors`) and `Rejected` (`error`, `errors`): `cp.is<InputNeeded>()`, `cp.get_if<InputNeeded>()`.
The functions of `Env` are `state`, `lookahead`, `errors`, `expected_tokens`, `acceptable`, `stack`,
`top`, `pop`, `items` and `production`.

```cpp file=complete.cpp
#include <iostream>

#include "notes.hpp"

struct Externs : notes::Externs {
    notes::Result<std::string_view, std::string> unquote(notes::Arena&, std::string_view text) const override {
        return text.substr(1, text.size() - 2);
    }
};

void expected(std::string_view text) {
    Externs externs;
    notes::Arena arena;
    notes::Checkpoint cp = notes::start_notes(arena, externs);
    for (const notes::Token& token : notes::tokenize(arena, text, externs)) {
        if (token.kind == notes::TOK_EOF || !cp.is<notes::InputNeeded>()) break;
        cp = cp.offer(token);
        while (cp.is<notes::Shifting>() || cp.is<notes::AboutToReduce>()) cp = cp.resume();
    }
    if (auto in = cp.get_if<notes::InputNeeded>()) {
        for (const std::string& name : in->env.expected_tokens()) std::cout << name << " ";
        std::cout << "\n";
    }
}

int main() {
    expected("note \"milk\" due 12");
    expected("note \"milk\" link \"url\"");
}
```

```console
$ g++ -std=c++17 -Wall -Wextra -o complete complete.cpp notes.cpp
$ ./complete
"/"
STRING "link" "as" "line" ";"
```

## Memory

Everything that a parse makes lives in an `Arena`. **A value is valid until its arena is destroyed
or reset, and no longer**; the compiler does not check that. (AddressSanitizer finds such mistakes.)
Errors do not refer to the arena. The text is copied, so it does not have to live as long. An arena
can hold several parses, and `arena.reset()` empties it for the next one.

A value that shall outlive its arena goes in an `Owned`, which has an arena of its own:

```cpp file=owned.cpp
#include <iostream>

#include "notes.hpp"

struct Externs : notes::Externs {
    notes::Result<std::string_view, std::string> unquote(notes::Arena&, std::string_view text) const override {
        return text.substr(1, text.size() - 2);
    }
};

using Notes = notes::List<notes::Note>;

notes::Owned<Notes> parse(std::string_view text) {
    notes::Arena arena;
    auto all = notes::parse_notes(arena, text, Externs());
    if (!all.ok()) return {};
    return notes::Owned<Notes>::adopt(std::move(arena), *all.value);
}

int main() {
    notes::Owned<Notes> all = parse("note \"milk\"; note \"rest\";");
    std::cout << all->size() << " " << (*all)[0].title << "\n";
}
```

```console
$ g++ -std=c++17 -Wall -Wextra -o owned owned.cpp notes.cpp
$ ./owned
2 milk
```

- `adopt` takes over the arena. `to_owned(value)` makes a copy.
- Copies of an `Owned` share the arena. `o.sub(part)` is an `Owned` of a part, which shares it too.

## Exceptions and threads

Only `value_or_throw()` throws. With `-fno-exceptions` it is left out.

The trees never change, so threads can share them, except for maps: reading an older version of a
[`Map`](expressions.md#maps) changes how it is stored. Do not use versions of the same map in several
threads at once.
