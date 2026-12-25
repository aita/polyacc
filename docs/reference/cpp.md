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
