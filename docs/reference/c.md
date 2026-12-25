# C

`polypact build notes.polypact --target c` writes `notes.h` and `notes.c`. They are C11 and need only
the standard library. All names start with `notes_`, `Notes` or `NOTES_`, after the grammar.
`--opt module=<name>` and `--opt prefix=<name>` give the files, and what the names start with, other names ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in C. The [tutorial](../tutorial/c.md)
has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```c file=main.c
#include <stdio.h>
#include <string.h>

#include "notes.h"

static const char *unquote(void *ctx, NotesArena *arena, notes_str text, notes_str *out) {
    (void)ctx;
    if (text.len == 2) return "empty text";
    *out = notes_arena_strndup(arena, text.ptr + 1, text.len - 2);
    return NULL;
}

static const char *input =
    "note \"milk\" ! due 12/24 \"whole\" link \"https://example.org\" as \"shop\";\n"
    "note \"rest\" line;";

int main(void) {
    NotesExterns externs = {.unquote = unquote};
    NotesArena *arena = notes_arena_new();
    NotesList_note notes;
    NotesParseError err;
    if (!notes_parse_notes(arena, input, strlen(input), &externs, NULL, &notes, &err)) return 1;
    for (size_t i = 0; i < notes.len; i++) {
        const NotesNote *n = notes.items[i];
        printf("%zu:%zu %s%s\n", n->loc.start.line, n->loc.start.col, n->title.ptr, n->priority == NOTES_PRIORITY_HIGH ? " (high)" : "");
        if (n->due.has) printf("  due %d/%d\n", (int)n->due.val.f0, (int)n->due.val.f1);
        for (size_t k = 0; k < n->body.len; k++) {
            const NotesPart *p = n->body.items[k];
            switch (p->tag) {
            case NOTES_PART_TEXT:
                printf("  text: %s\n", p->u.text.f0.ptr);
                break;
            case NOTES_PART_LINK:
                printf("  link: %s %s\n", p->u.link.url.ptr, p->u.link.label.has ? p->u.link.label.val.ptr : "");
                break;
            case NOTES_PART_LINE:
                printf("  line\n");
                break;
            }
        }
    }

    const char *bad = "note \"\";";
    if (!notes_parse_notes(arena, bad, strlen(bad), &externs, NULL, &notes, &err)) printf("%s\n", notes_parse_error_string(arena, &err));
    notes_arena_free(arena);
    return 0;
}
```

```console
$ polypact build notes.polypact --target c
wrote ./notes.h (28 states, 20 productions)
wrote ./notes.c (28 states, 20 productions)
$ gcc -std=c11 -Wall -Wextra -o main main.c notes.c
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
`options`, `&value` and `&err` can be `NULL`.

| Function | Result |
|---|---|
| `bool notes_parse_notes(arena, text, len[, externs], options, &value, &err)` | True with the value in `value`, or false if something is wrong. What it is goes in `err`, a `NotesParseError` |
| `bool notes_parse_notes_tokens(arena, tokens[, externs], options, &value, &err)` | The same from `NotesTokens` |
| `NotesReports notes_check_notes(arena, value[, externs][, levels])` | Reports. Only with `#[check]` |
| `NotesCheckpoint notes_start_notes(arena[, externs][, features][, &states])` | A checkpoint |
| `NotesTokens notes_tokenize(arena, text, len[, externs][, features][, skipped])` | The tokens |
| `notes_sexp_start_notes(arena, value)`, `notes_sexp_part(arena, value)`, ... | The [S-expression](cli.md#polypact-run), for each start rule and each type |

- `NotesParseOptions` has the members below. All zero is the default, as is `NULL` for the options.
  - `max_errors`: the parse stops at this many syntax errors. 0 stands for 100, and `SIZE_MAX` is no
    limit. With 1, the parser does not try to go on after an error.
  - `max_depth`: how deep values may be [nested](api.md#the-limit-of-nesting). 0 stands for 1000, and `SIZE_MAX` is
    no limit.
  - `features` and `levels`, if the spec has [some](api.md#features-and-levels).
  - `glr_limit`, with [`#[glr]`](api.md): how many reductions the parser may make for each token. 0
    stands for 200, and `SIZE_MAX` is no limit.
- `NotesParseError` has the members `errors` (the syntax errors, in the order of the input),
  `diagnostics` (what `#[check]` reported) and `has_value`. It is filled after a successful parse too,
  where `diagnostics` can have warnings.
  - The parse is successful if there are neither syntax errors nor reports of errors.
  - If it is not, there may be a value all the same, which [recovery](rules.md#recovery) or
    [repair](rules.md#repair) made. `value` is set only if `has_value` is true.
  - `notes_parse_error_string(arena, &err)` gives the first error and how many more there are:
    `1:5: message (and 2 more errors)`. After a successful parse it is empty.
- `NotesSyntaxError` has the members `loc`, `message`, `expected` and `found`.
  `notes_error_string(arena, err)` gives `1:5: message`.
- `errors`, `diagnostics` and the other lists have `len` and `items`.
- `NotesReport` has the members `level` (`NOTES_LEVEL_WARNING` or `NOTES_LEVEL_ERROR`), `diagnostic`
  (or `NULL`), `message` and `loc`.
- `NotesFeatures` and `NotesLevels` have a member for each feature or diagnostic. All zero is the
  default. `notes_check_notes` takes the levels as a pointer, which can be `NULL`.
  `notes_levels_set(&levels, "unknown-name", NOTES_LEVEL_NONE)` takes a name or code.
  `notes_diagnostics` lists the diagnostics, and `notes_diagnostic_info(d)` gives the code and name
  of one.
- With [handlers](effects.md), `NotesStates` has a member for the state of each, `scopes` for `Scopes`.
  `notes_initial_states(arena[, externs])` gives the initial ones of the spec. (If one can raise an
  error, it takes `&states, &err` too, and returns false for an error.) `NotesParseOptions` has a member
  `states`, a pointer to the states at the start, or `NULL` for the initial ones.
  `notes_env_states(cp.env)` gives those of a checkpoint, `NOTES_ACCEPTED` included, and
  `notes_sexp_state_scopes(arena, states->scopes)` the S-expression of one. For each type of map
  there is a function that adds to one, `notes_map_str_bool_set(arena, map, key, value)`. `NULL` is the empty map.
- `NotesToken` has the members `kind`, `value`, `loc` and `text`. The kinds are `NOTES_TOK_EOF`,
  `NOTES_TOK_STRING` and so on. `value` points to the value: `*(int64_t *)t.value`.

## Types

| Pact | C |
|---|---|
| `int`, `float`, `bool` | `int64_t`, `double`, `bool` |
| `string` | [`notes_str`](#strings): a struct with `ptr` and `len`, UTF-8 |
| `List<T>` | `NotesList_part`: a struct with `len` and `items` |
| `Option<T>` | `NULL` for `None` if `T` is a variant or record, otherwise a struct `NotesOpt_str` with `has` and `val` |
| `(A, B)`, `()` | a struct `NotesTup2_int_int` with `f0` and `f1`, `char` |
| `Map<K, V>` | `NotesMap *`, with `notes_map_len(m)`, and for each type `notes_map_str_bool_get(m, key)`: a pointer to the value, or `NULL` |
| an enumeration | an `enum`: `NOTES_PRIORITY_HIGH` |
| a variant type | a pointer to a struct `NotesPart` with `tag`, `loc` and a union `u` that has a member for each constructor |
| a record | a pointer to a struct `NotesNote` |
| `loc` | `NotesLoc { start, end }`, of two `NotesPos { offset, line, col }` |

- Fields without a name are `f0`, `f1` and so on.
- To make a value yourself: `notes_part_text(arena, loc, notes_str_of("a"))`,
  `notes_note_new(arena, ...)`.
- A name that is a keyword or taken gets a `_` at the end, such as `main_`.

### Strings

A `string` is a `notes_str`: `len` bytes at `ptr`. That goes for values, the texts of tokens, and the
`message`, `found` and `expected` of an error. A NUL character in the input is one like any other,
so a string can have some inside.

- After a string from the parser there is a NUL, so `printf("%s", s.ptr)` works, up to the first NUL
  inside. For a string that your extern made, it is there only if you put it there.
- `notes_str_of("a")` makes one from a C string, without a copy. `notes_str_eq(a, b)` compares two.
- `notes_arena_strdup(arena, "a")` copies a C string into the arena, and
  `notes_arena_strndup(arena, ptr, len)` copies `len` bytes and puts a NUL after them.
- What is only there to be read by people is a plain `const char *`: `notes_error_string`, `notes_parse_error_string`,
  `notes_loc_string`, the S-expressions, and the names of symbols, levels and diagnostics.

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

```c file=ast.h
#ifndef AST_H
#define AST_H

#include <stdint.h>

typedef struct {
    int line, column, end_line, end_column;
} Span;

typedef enum { OP_PLUS, OP_MINUS } Op;

typedef struct Expr Expr;

struct Expr {
    enum { EXPR_NUM, EXPR_BINARY } kind;
    Span span;
    union {
        struct {
            int64_t value;
        } num;
        struct {
            const Expr *left, *right;
            Op op;
        } binary;
    } u;
};

#endif
```

begin with the table that `polypact types` makes from the spec, which says that the header has all types, with the usual names:

```console
$ polypact types arith.polypact --target c --module ast.h -o arith.types
```

Then give the names of your header with `as`, where they are others, and take out the types that it does not have:

```text file=arith.types
extern c "ast.h"

type loc as Span
type Expr by kind in u at span = Num(value) | Bin as EXPR_BINARY in binary
type Op = Add as OP_PLUS | Sub as OP_MINUS
```

- `extern c "ast.h"` names the header of the types after it, up to the next `extern`. The usual names are `Expr` for a type,
  `EXPR_BIN` for the constant of a constructor and `bin` for its member of the union. With `extern c "ast.h" prefix my`, they start
  with a prefix: `myExpr` and `MY_EXPR_BIN`. A type without a `typedef` is written in quotes: `type Expr as "struct expr"`.
- What has the same name in your header can be left out, as the fields of `Bin` here. The names are those of the spec,
  and `as` gives yours: `Bin { left as lhs } as EXPR_BINARY in binary`. A type without other names is just `type Op`.
- `type loc` is the struct of locations. Its fields are `line`, `column`, `end_line` and `end_column`, which count from 1, of any
  type of integers. Other names go as in a record: `type loc = { column as col }`. It is needed if some type has a location.
- `by kind in u at span` says that the constant in `kind` tells the constructors of the type apart, that their fields are in the
  union `u`, and that the location is in `span`. Without `in u`, the union has no name (`e->num.value`), and without `at span`,
  there is no location.
- `Bin as EXPR_BINARY in binary` is a constant, and the member of the union that goes with it. The order of the constants does
  not matter.
- `Num(value)` names fields that have no names in the spec, in their order.
- Your structs need every field of the spec. If one is missing, the compiler says so in the generated file: `has no member named
  'value'`. Members that the spec does not have are zero.
- A type that is not in the table is generated as before. A type in the table can only contain others that are in it.

With the table, `arith_parse_expr` gives an `Expr *`:

```c file=evaluate.c
#include "arith.h"
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

static int64_t evaluate(const Expr *e) {
    if (e->kind == EXPR_NUM) return e->u.num.value;
    int64_t left = evaluate(e->u.binary.left), right = evaluate(e->u.binary.right);
    return e->u.binary.op == OP_PLUS ? left + right : left - right;
}

int main(void) {
    const char *input = "10 - 4 + 1";
    ArithArena *arena = arith_arena_new();
    Expr *e;
    if (!arith_parse_expr(arena, input, strlen(input), NULL, &e, NULL)) return 1;
    printf("%" PRId64 ", up to column %d\n", evaluate(e), e->span.end_column);
    arith_arena_free(arena);
}
```

```console
$ polypact build arith.polypact --target c --types arith.types
wrote ./arith.h (8 states, 5 productions)
wrote ./arith.c (8 states, 5 productions)
$ cc -std=c11 -Wall -Wextra -o evaluate evaluate.c arith.c
$ ./evaluate
7, up to column 11
```

`arith.h` includes `ast.h`, which needs nothing of the parser. The types must be written like this:

- A field with a variant type or record is a pointer, to `const` or not, and `NULL` for `None`.
- A string is a struct with `ptr` and `len`, in any order, or a `char *`, to `const` or not. That ends at the first NUL, and an
  [extern](#externs) that makes a string has to put one after it. If it is in an option, `NULL` is `None`.
- A list is a struct with `items` and `len`, and another option one with `has` and `val`, in any order. A tuple has `f0`, `f1` and
  so on. What is in a list is not copied: strings, options and tuples there are structs with the members of the
  [generated ones](#types), in the same order.
- Numbers have 64 bits. The members are not `const`.

The functions of the parser are the same as for the generated types: `arith_sexp_expr(arena, e)`, and to make a value,
`arith_expr_num(arena, loc, 1)`.

A type of a table cannot have a map, nor a list in a list. A location cannot be inside a list, an option or a tuple of
such a type, nor in a field `loc: loc` of one of its constructors. The type of the [diagnostics](expressions.md#checks) is
always generated.

## Externs

`NotesExterns` is a struct with a function pointer for each `extern`, and a pointer `ctx` for your
own use, which each function gets. A function writes its result to `*out` and returns `NULL`, or
returns a message, a C string, to report an error of the input. The parser copies the message, so it
can be in a buffer that you use again. What the function makes goes in the arena
(`notes_arena_alloc`, [`notes_arena_strndup`](#strings)).

## Checkpoints

`NotesCheckpoint` is a struct with a `kind`: `NOTES_INPUT_NEEDED`, `NOTES_SHIFTING`,
`NOTES_ABOUT_TO_REDUCE`, `NOTES_HANDLING_ERROR`, `NOTES_ACCEPTED` or `NOTES_REJECTED`. The other
members are `env`, `after`, `production`, `error`, `value` (a pointer to the value) and `errors`;
the header says which kind has which. `notes_offer(cp, token)` and `notes_resume(cp)` give the next
one. The functions for `env` are `notes_env_state`, `_lookahead`, `_errors`, `_expected_tokens`,
`_acceptable`, `_stack`, `_top`, `_pop`, `_items` (`-1` for the current state) and `_production`.

```c file=complete.c
#include <stdio.h>
#include <string.h>

#include "notes.h"

static const char *unquote(void *ctx, NotesArena *arena, notes_str text, notes_str *out) {
    (void)ctx, (void)arena;
    *out = text;
    return NULL;
}

static void expected(const char *text) {
    NotesExterns externs = {.unquote = unquote};
    NotesArena *arena = notes_arena_new();
    NotesTokens tokens = notes_tokenize(arena, text, strlen(text), &externs);
    NotesCheckpoint cp = notes_start_notes(arena, &externs);
    for (size_t i = 0; tokens.items[i].kind != NOTES_TOK_EOF && cp.kind == NOTES_INPUT_NEEDED; i++) {
        cp = notes_offer(cp, tokens.items[i]);
        while (cp.kind == NOTES_SHIFTING || cp.kind == NOTES_ABOUT_TO_REDUCE) cp = notes_resume(cp);
    }
    if (cp.kind == NOTES_INPUT_NEEDED) {
        NotesList_str names = notes_env_expected_tokens(cp.env);
        for (size_t i = 0; i < names.len; i++) printf("%s ", names.items[i].ptr);
        printf("\n");
    }
    notes_arena_free(arena);
}

int main(void) {
    expected("note \"milk\" due 12");
    expected("note \"milk\" link \"url\"");
    return 0;
}
```

```console
$ gcc -std=c11 -Wall -Wextra -o complete complete.c notes.c
$ ./complete
"/"
STRING "link" "as" "line" ";"
```

## Memory

Everything that a parse makes lives in an arena, strings and errors too: `notes_arena_new()`,
`notes_arena_free(arena)`. The text does not have to live longer than the call. An arena can hold
several parses. `notes_arena_reset(arena)` empties it and keeps memory for the next parse. If there
is no memory left, the program aborts.

An arena is for one thread at a time. The trees never change, so threads can share them, except for
maps: reading an older version of a [`Map`](expressions.md#maps) changes how it is stored. Do not use
versions of the same map in several threads at once.
