# polypact design document (v0.4)

> **polypact**: one yacc-style spec, parsers for many (*poly*) target languages. Spec files use the extension `.polypact`.
> Status: code generation for **Python (also with Cython), Go, Rust, C, C++, OCaml, TypeScript and Java**, with cross-language conformance tests. See §11. For users there are the [tutorial](tutorial.md) and the [reference](reference/README.md).

## 1. Goals

polypact is a yacc-style LR parser generator (with GLR parsers for ambiguous grammars, §6.8) with two additions:

1. **The AST is defined as algebraic data types** (`type` declarations with Rust-like constructors). Types are defined once, and type definitions for each target language are generated.
2. **Semantic actions are written in a small expression language inside the DSL, not in the target language.** One specification therefore yields parsers and lexers for **Python, Go, Rust, C, C++, OCaml, TypeScript and Java**. Actions are type-checked, so mistakes are caught before any code is generated.

```
calc.polypact ──► polypact ──┬─► calc.py          (types + lexer + parser + runtime)
                           ├─► calc.go
                           ├─► calc.h / calc.c
                           ├─► calc.hpp / calc.cpp
                           ├─► calc.rs
                           ├─► calc.ml
                           ├─► calc.ts
                           └─► calc/Calc.java
```

### Non-goals (v1)

- Actions with side effects (e.g. updating a symbol table in the target language). What a parser has to know about earlier input is a state in Pact (effects, §3.8), and semantic checks are functions on the tree (`#[check]`, §3.5); everything else is written on top of the generated AST.
- Incremental reparsing (partial reparsing for editors). The interactive API in §8 is the foundation for it, though.

## 2. Architecture

```
          ┌────────────┐   ┌──────────────┐   ┌────────────────┐
 .polypact ──► │ Front-end  │──►│ Elaboration  │──►│ Grammar core   │
          │ lexer.rs   │   │ elab/        │   │ EBNF expansion │
          │ parser.rs  │   │ name resol.  │   │ LR(1) tables   │
          │ → ast.rs   │   │ type check   │   │ conflicts      │
          └────────────┘   │ exhaustive-  │   ├────────────────┤
                           │ ness, grammar│   │ lexgen/        │
                           │ checks       │   │ regex → DFA    │
                           └──────────────┘   └───────┬────────┘
                                                      ▼
                                       ┌───────────────────────────┐
                                       │  Core IR (lang-neutral)    │
                                       │  types / LR tables / DFA   │
                                       │  action IR (ANF)           │
                                       │  LR items per state (§8)   │
                                       └──┬──────┬──────┬──────┬───┘
                                          ▼      ▼      ▼      ▼
                                        Python   Go    C/C++   ...    ← emitter + embedded runtime (8 targets)
```

Backends **only see the Core IR**. Adding a language means writing an emitter and a small runtime.

## 3. Specification language: Pact (.polypact)

The specification language is called **Pact**: all of a spec, its declarations, its grammar and the actions, which are written in a small **pure functional language**. (A pact is an agreement: here on what a text of the language is, and on the tree it stands for.) Pact has no side effects. Information that flows from earlier to later parts of the input (C's typedef names, scopes) is expressed with **algebraic effects** whose handlers are written in Pact too (§3.8), so parsers stay deterministic, and checkpoints, error recovery and every target language agree on what happens. Spec files have the extension `.polypact`; `.pact` is that of another language named Pact, for smart contracts.

The declaration part follows yacc. Types use a Rust-like syntax: constructors take their arguments in parentheses (`Num(n)`, `If(c, t, None)`), records are built as `Name { field: value }`, and `List<T>` / `Option<T>` are the built-in type formers. Control expressions are ML-like: `let x = e`, `if c then a else b`, `match e with | p -> e | ...`. What belongs together is shown by the layout (§3.11): bodies follow `=` or `->`, and braces are only for records and record updates (`{ r with f: e }`). Rules carry no type annotation: their result types are **inferred** from the actions.

Complete examples:

- [`examples/calc/calc.polypact`](../examples/calc/calc.polypact): a small expression language (55 states).
- [`examples/c/c.polypact`](../examples/c/c.polypact): C from C89 to C23 with the GNU extensions, as two features (`std = | c89 | c99 | c11 | c17 | c23` and `gnu`, 10 configurations with a table each, 9202 states). Without `gnu` a dialect is ISO C as GCC accepts it with `-std=cXX -pedantic-errors`: the standard's grammar plus the extensions GCC knows in every mode because they are spelled with reserved names (`__attribute__`, `__extension__`, `__asm__`, `__typeof__`, `_Float128`, ...). Each dialect parses exactly its own language: keywords of later editions are identifiers in earlier ones (unless their names are reserved, like `_Bool`), `//` comments, declarations after statements, implicit `int`, K&R definitions, `f()` meaning `f(void)` in C23, digraphs, and so on. `gnu` adds the rest of what GCC accepts with `-std=gnuXX`: `asm`, statement expressions, `?:`, case ranges, labels as values, local labels, nested functions, `__int128`, empty structs, designated-initializer ranges and the obsolete forms, `[[...]]` before C23, implicit `int` and K&R definitions in every edition (as GCC 13), and more. The AST keeps declarations as written (specifier lists and declarators), with attributes, and preprocessing directives become DIRECTIVE tokens that may stand between declarations, statements and struct members (linemarkers are skipped). The scopes of typedef names are the state of a handler (§3.8): the rules that open and close scopes (blocks, function bodies with their parameters, prototypes, `for`) and declare names (declarators, parameters, enumerators, function heads) perform its operations, and `IDENT if is_typedef(x)` is a typedef name in scope. Following Jourdan and Leroy ("A simple, possibly correct LR parser for C11"), specifier lists are written so that a typedef name is a type specifier only before any other, and the parser itself knows that `T` is declared in `unsigned T;` and `T T;`. It parses GCC's preprocessed output of glibc's headers in every dialect, Lua and Redis (the files that compile on their own), and the GCC C torture tests that GCC accepts in the same dialect (with `-pedantic-errors` for the ISO dialects; three of them fail there, as they put other GNU syntax inside `__extension__`, which GCC allows and a grammar cannot follow) ([polycparser's `test_c.py`](https://github.com/aita/polycparser/blob/main/python/tests/test_c.py) has the details and what each dialect accepts). [`examples/c/c.input`](../examples/c/c.input) is a sample translation unit. The constraints of C that the grammar cannot express, as GCC enforces them (storage classes, specifier combinations, declarators, members, redeclarations in a scope, `break` and `case` placement, labels, and what constant evaluation finds: duplicate `case` values, array sizes, bit-field widths, static assertions), are checked in Pact by `check_unit`, the `#[check]` function of `translation_unit` (about 1500 lines, in `c_checks.polypact`: structurally recursive walks that thread a state record with scopes in `Map`s), with a `diagnostic` per check (`PC0101` ... `PC0913`; [polycparser's `SEMANTICS.md`](https://github.com/aita/polycparser/blob/main/SEMANTICS.md) lists them), so every generated parser has them.
- [polycparser](https://github.com/aita/polycparser), in a repository of its own: a Python package around the C grammar: a C preprocessor (macro expansion with hide sets, includes, `#if` evaluated through `c_pp.polypact`'s `if_expression`, `#embed`, the GNU directives and pragmas) that gives the same tokens as `gcc -E` on GCC's preprocessor tests and the torture tests, and `parse_file` / `preprocess_file` with GCC's or Clang's predefined macros and system headers.
- [`examples/c/c_pp.polypact`](../examples/c/c_pp.polypact): C's preprocessing directives, unexpanded: `#if` sections with their groups and expressions (`defined`, `__has_include`, the other `__has_*`), macro definitions (function-like only when `(` follows the name without a space), includes, `#embed`, `#elifdef`, the GNU directives, and text lines as token lists. It parses all of glibc's and GCC's headers. With `c.polypact` it covers C source before preprocessing: the C grammar takes each directive line as a token and this grammar parses it. [`tests/python/test_c_pp.py`](../tests/python/test_c_pp.py).
- [`examples/cpp17/cpp17.polypact`](../examples/cpp17/cpp17.polypact): C++17 (ISO/IEC 14882:2017 Annex A, 785 productions, 1496 states) as a GLR grammar (§6.8): expressions with lambdas, fold expressions, `new`/`delete` and named casts; declarators with references, pointers to members, trailing return types and packs; classes with bases, access specifiers, bit-fields, virt-specifiers and constructor initializers; enumerations, templates (parameters, explicit specializations and instantiations, deduction guides), namespaces, using-declarations, structured bindings, `if constexpr`, init-statements, range-`for`, `try`, attributes and `alignas`. It does no name lookup: every name is an `IDENT`, and `#[prefer]` reads the classic ambiguities the way most code means them (`a * b;` and `a<b> c;` declare, `f(x);` calls, `f<a>(b)` calls a template, `T x(y);` initializes in a block and declares a function at namespace scope, `sizeof(x)` takes a type); the comment at the top of the spec lists the rules and where they differ from the standard, which decides with name lookup. `>>` is two `>` tokens. [`tests/python/test_cpp17.py`](../tests/python/test_cpp17.py) pins these readings down; [`examples/cpp17/cpp17.input`](../examples/cpp17/cpp17.input) is a sample translation unit.

Extern implementations report errors in a language-specific way: Python raises `ActionError(message)`, Go panics with `*ActionError`, Rust returns `Err(message)`, C returns the message (NULL on success), and Java throws `ActionError(message)`. The error is located at the rule being reduced, or at the token for a token conversion.

### 3.1 Declarations

| Declaration | Example | Meaning |
|---|---|---|
| Header | `grammar Calc` | Module name of the output. Exactly once, at the top of the file; a file that is only imported needs none |
| Imports | `import "tokens.polypact"` | The declarations of another file (below) |
| Variant types | `type Expr = Num(int) \| ...` | Algebraic data types (§3.2) |
| Record types | `type Def = { name: string, body: Expr }` | Records (§3.2) |
| Tokens | `token NUM(int) = /[0-9]+/ -> parse_int($text)` | Value type and pattern (§3.6) |
| Skip | `skip /[ \t\n]+/` | Whitespace, comments |
| Precedence | `precedence = left "+" "-"  right UMINUS` | As yacc's `%left` / `%right` / `%nonassoc`; later levels bind tighter |
| Start symbols | `start program` | Several allowed; one entry point per start symbol |
| Externals | `extern parse_hex(string) -> int` | Implemented by the user in each language; must be pure (deterministic, no observable effects) |
| Functions | `fn leaves(t: Tree) -> List<int> = match t with ...` | Pure functions in Pact, structurally recursive (§3.5) |
| Diagnostics | `diagnostic(PC0801) BreakOutside` | What `#[check]` functions report: constructors of the built-in type `Diagnostic`, with an optional code (§3.5) |
| Effects | `effect Scope = \| declare(string, bool) -> () \| ...` | Operations actions and guards may call (§3.8) |
| Handlers | `handler Scopes(s: T = e) : Scope = ...` | The meaning of an effect's operations, as a state machine in Pact (§3.8) |
| Guarded terminals | `n=IDENT if is_typedef(n)` in a rule | A token taken only if a condition holds (§3.6) |
| Rules | `rule expr = \| ... -> action` | The result type is inferred. `#[inline] rule` also exists |
| Features | `feature gnu` / `feature std = \| c11 \| c17` | Grammar variants chosen when parsing (§3.7) |
| Parser kind | `#[glr]` before `grammar` | Generate a GLR parser (§6.8) |
| Conflict count | `#[expect(2)]` before `grammar` | The grammar has exactly 2 conflicts (§4.1) |
| Repairs | `#[repair]` before `grammar`; `#[missing = "_"]` on a token or rule | Automatic error repair (§7.3) |

Comments are `// ...` to the end of the line and `/* ... */`, which nest. Keywords: `let in if then else match with error true false`. The words that start declarations (`grammar`, `type`, `token`, `skip`, `start`, `rule`, `extern`, `feature`, `fn`, `diagnostic`, `effect`, `handler`, `precedence`, `test`, `import`) mean something only there, and `state` only after a handler's header; elsewhere they are names, since a tree often has a field `type` or `rule`.

**Imports.** `import "file.polypact"` stands for the declarations of that file, in the place where it is written:

```rust
grammar C
import "c/tokens.polypact"    // `token`, `skip`, `precedence`, `type`, `rule`, `fn`, `effect`, ...
start translation_unit
```

- The result is the same as if the text of the file were there: the order of the tokens and skips (which decides between equal matches, §3.6), of the precedence levels, of the features and of the diagnostics follows from the place of the `import`. There is one name space: a name declared in two files is an error that shows both places, and declarations refer to each other across files in both directions.
- What makes the file a grammar of its own is not imported: its `grammar` line with the attributes before it (`#[glr]`, `#[expect]`, `#[repair]`), its `start` symbols and its `test`s. So a complete grammar can be imported too. A file without a `grammar` line can only be imported; `polypact fmt` formats it like any other.
- The path is relative to the file it is written in. A file is read once, however often and by whatever path it is imported; files may import each other.
- Unused tokens, rules, types and functions of an imported file are not warned about: other grammars may use them.
- Errors in an imported file are shown in that file.
- **Which files.** An import names files of the main file's directory and below, and nothing else: an absolute path, a `..` that leaves the directory and a symbolic link out of it are errors. Otherwise checking a grammar from someone else could show lines of any file in an error message. `--import-root <dir>`, for every command that reads a spec, gives another directory, e.g. a parent with shared files.
- **In the library**, `polypact::check(name, src)` and the `compile_*` functions read imports from the disk by the same rule, relative to `name`. `check_with(name, src, files)` takes them from an implementation of the trait `imports::Files` (or none: `imports::NoFiles`).
- Imports are resolved before elaboration (`src/imports.rs`), so the IR (docs/IR.md) and the backends, plugins included, see one spec.

### 3.2 Types

```rust
type Binop = Add | Sub | Mul | Div                  // only nullary constructors → enum

type Expr =
  | Num(int)                                        // positional fields
  | Binop { op: Binop, lhs: Expr, rhs: Expr }       // named fields
  | If(Expr, Expr, Option<Expr>)

type Def = { name: string, params: List<string>, body: Expr, loc: loc }   // record type
```

- Built-in types: `int` (64-bit), `float`, `bool`, `string`, `loc`, `()`, `SyntaxError` (§7).
- Type formers: `List<T>`, `Option<T>`, tuples `(A, B)`, of at most 12 elements (Rust has no `Debug` and `PartialEq` for wider ones). A constructor with a single tuple argument is written `Tag((string, int))`.
- `type T = | C1 | C2(...) | ...` declares a **variant type** (an enum if all constructors are nullary); the leading `|` is optional.
- `type T = { f: A, g: B }` declares a **record type**: it becomes a plain record (dataclass, struct) in every target, and its fields can be read with `e.field`. Its values are always built with the type name: `T { f: a, g: b }`.
- Type names are **visible in the whole file** (mutual recursion needs no special syntax).
- **Constructor names must be unique across the whole specification** (a record type's name counts as its constructor). This lets constructors determine their type. `Some` and `None` are built in.
- Named fields of a variant constructor are not a first-class record value; they can be read by pattern matching only.
- No user-defined type parameters or type synonyms in v1.

### 3.3 Rules and actions

```rust
#[name = "an expression"]                                   // name in syntax error messages, §7.4
rule expr =
  | a=expr o=binop b=expr      -> Binop { op: o, lhs: a, rhs: b }
  | #[prec(UMINUS)] "-" e=expr -> Neg(e)
  | "(" e=expr ")"             -> e
  | e=error                    -> ErrorExpr(e.loc)  // error recovery, §7
```

- Right-hand-side symbols are bound with `name=symbol`; there is no `$1`. Bound but unused names are warned about (except `_x`).
- **Attributes** are the one way to modify a declaration, as in Rust (there are no yacc `%` directives): they go on the lines before it, one per attribute, or right after the `|` of an alternative.
  - The grammar (before `grammar`): `#[glr]` (§6.8), `#[expect(N)]` (§4.1), `#[repair]` (§7.3).
  - An alternative: `#[name = "a macro"]` beside `#[when(...)]`, what messages say requires the condition (§7.7).
  - A rule: `#[name = "an expression"]`, its name in syntax error messages (§7.4); `#[when(...)]`, which makes it depend on features (§3.7); `#[inline]` (§3.4); `#[missing = e]` (§7.3); on a start rule, `#[check(f)]` (§3.5, semantic checks).
  - A token or skip: `#[when(...)]`; a token also `#[missing = e]` (on a `token` line declaring one token).
  - A feature with values: `#[default(c17)]` (§3.7).
  - An alternative: `#[when(...)]`, `#[prefer]` (§6.8), `#[prec(UMINUS)]`, which gives it the precedence of that token or name (yacc's `%prec`).
  - Unknown and misplaced attributes are errors; a `%left`-style directive is an error that says how to write it now.
- `precedence` has its levels after `=`, on one line (`precedence = left "+" "-"  left "*" "/"  right UMINUS`) or below each other, loosest first, as in yacc. They are no alternatives, so there is no `|`. A spec may have several such declarations. Each is an order of its own: levels are compared only within one declaration, and a conflict between tokens of different ones stays a conflict. (One order for the whole spec, as in yacc, would relate `"else"` to `"+"` by accident and hide conflicts between them; imported files bring theirs without a say over the others.) The report of such a conflict shows both levels. A declaration may have a name for it, `precedence dangling_else = ...`. `precedence` and `left` / `right` / `nonassoc` are keywords only there.
- `$loc` is the location of the whole rule, `$loc(x)` that of binder `x` (spaces are allowed: `$loc (x)`).
- An action is one expression or a block of steps (§3.5, §3.11), after `->` as in the arms of a `match`. An action was in braces before; the arrow says the same as in the other places where a right-hand side follows.
- **Result types are inferred.** Every rule gets a type variable; all actions are checked against these with one shared unifier, callees first (a depth-first order over rule references), and exhaustiveness and comparability checks run once all types are known. A rule whose actions never pin its type down (e.g. it only ever returns `[]` and no use constrains it) is an error; give the value a type with `let`: `-> let v: List<int> = [] in v`.

### 3.4 EBNF sugar

| Sugar | Value type |
|---|---|
| `option(X)` | `Option<T>` |
| `list(X)` / `nonempty_list(X)` | `List<T>` |
| `separated_list(S, X)` / `separated_nonempty_list(S, X)` | `List<T>` |
| `X?`, `X*`, `X+` | Short for `option(X)`, `list(X)`, `nonempty_list(X)` |
| `( ... \| ... )` | A group: alternatives in place (below) |
| `#[inline] rule` | Expanded at each use site (must not be recursive) |

**Suffixes.** `x?`, `x*` and `x+` go on any symbol: `IDENT?`, `","*`, `separated_pair(K, ":", V)+`, or a group. They mean exactly the long forms, so `xs=item*` has the type `List<T>`, and both can be mixed. A suffix touches its symbol (`item *` is an error, as a forgotten pair of quotes is more likely), and a symbol takes one: `(item+)?` rather than `item+?`.

**Groups.** Parentheses in a right-hand side hold alternatives, written as those of a rule:

```rust
rule def =
  | "let" x=IDENT t=(":" t=ty -> t)? "=" e=expr ";" -> Let(x, t, e)
  | "use" xs=(IDENT | "*" -> "all")+ ";"            -> Use(xs)
rule expr =
  | a=expr op=("+" -> Add | "-" -> Sub) b=expr -> Binary(op, a, b)
```

- An alternative of a group or a rule may leave its action out: the value is that of its only symbol, or of the only one that has a value, so `(IDENT | "*" -> "all")` is a `string`, `("a" | "b")` is `()` and `"(" expr ")"` is what `expr` is. Tokens without a type have no value; everything else counts, also a rule whose value is `()`, so that the types of rules, which are inferred, do not decide it. Otherwise an action is needed: which value is meant is not guessed. (To drop them, write `-> ()`.) `(x)` is `x`.
- Without an action, an alternative ends at the next `|` or declaration.
- The actions see the names of their own alternative only, not those bound outside the group. `$loc` is the location of what the group read. Attributes (`#[when]`, `#[prec]`, `#[prefer]`) and guards work as in a rule.
- A group is expanded in place, like an `#[inline]` rule: it brings no conflicts of its own, and the precedence of the operators above applies. Its actions then run when the alternative around it is reduced. If they do more than compute a value (`fail`, `error(...)`, operations of effects, externs, and functions that do), a group is an ordinary rule instead, reduced where it ends, so that they run in the order of the input. As the argument of `list` and the like it is always one.
- Two groups with the same text are one rule, so `(":" t=ty -> t)?` at the start of two alternatives is no conflict.
- Groups have no names. Syntax error messages show what a group starts with (`expected ":" or "="`), never the group; conflict reports, `polypact dump` and the IR call it by its text without names and actions, `(":" ty)`.

**Standard rules.** These parameterized rules are known in every spec. They are written in Pact ([`src/elab/std.polypact`](../src/elab/std.polypact)); one that is not used costs nothing.

| Rule | Reads | Value |
|---|---|---|
| `delimited(L, X, R)` | `L X R` | that of `X` |
| `preceded(L, X)`, `terminated(X, R)` | `L X`, `X R` | that of `X` |
| `pair(X, Y)`, `separated_pair(X, S, Y)` | `X Y`, `X S Y` | `(x, y)` |
| `terminated_list(X, S)` | `X S X S ...`, or nothing | `List` |
| `trailing_list(S, X)`, `trailing_nonempty_list(S, X)` | as `separated_list` and `separated_nonempty_list`, with one more `S` allowed at the end (`[1, 2,]`) | `List` |
| `ioption(X)` | as `option(X)`, but expanded in place, where `option` would be a conflict | `Option` |

- All but the three lists are `#[inline]`, so they nest without conflicts: `delimited("{", trailing_list(",", separated_pair(IDENT, ":", expr)), "}")`.
- A rule of the same name in the spec replaces the standard one, with parameters of its own.
- Like groups, they are shown by their contents in syntax error messages.

**Parameterized rules.** A rule can take parameters, which stand for grammar symbols, as in Menhir:

```rust
rule two(X, S) = | a=X S b=X -> (a, b)

rule stmt =
  | "pair" p=delimited("(", two(expr, ","), ")") ";" -> let (a, b) = p in Pair(a, b)
  | "pair" p=two(WORD, "=") ";"                       -> let (a, b) = p in Pair(Word(a), Word(b))
```

- A parameter is written in either case and stands for any symbol: a token, a literal, a rule or an application. Parameters cannot themselves be applied (`F(x)`), so there are no higher-order rules.
- They are expanded before elaboration: every distinct application, such as `two(expr, ",")`, becomes an ordinary rule of that name, a copy with the arguments in place of the parameters. Each copy is type-checked on its own, so a parameterized rule is polymorphic in the types of its arguments (the `two` above gives `(E, E)` and `(string, string)`).
- `#[inline]`, `#[when]` and `#[name]` carry over to every copy. Without `#[name]`, error messages call a copy after the rule (`a two`), not `two(expr, ",")`.
- A rule may apply itself with other arguments, as long as the expansion ends; one that applies itself to ever larger arguments (`rule r(X) = ... r(list(X))`) is an error. So are `#[inline]` rules and groups that expand to more than 50,000 productions (five groups of ten alternatives in a row). Applying with the wrong number of arguments, using a parameterized rule unapplied or as a start rule, and a parameterized rule that is never used are reported.

### 3.5 Expressions

A **pure, always-terminating** expression language: Rust-like constructors and records, ML-like control expressions, and top-level functions. No lambdas, no statements. The only effect is the write-only one of reporting diagnostics, in `#[check]` functions (below). Persistent maps are built in. Rule actions and guards may also call the operations of the spec's effects (§3.8).

```
e ::= x | 123 | 1.5 | "s" | true | false | ()
    | C | C(e, ...)                 -- constructor, fully applied (also None, Some(e))
    | C { l: e, l, ... }            -- named fields (`l` alone is short for `l: l`); records: T { ... }
    | { e with l: e, l, ... }       -- a copy of record e with these fields replaced
    | e.l                           -- field of a record type
    | (e, e, ...) | [e, ...]
    | [e, ..., ..xs]                -- the elements prepended to the list xs
    | let p (: T)? = e in e         -- p must be irrefutable; in a block, a line without `in`
    | if e then e else e
    | match e with | p -> e | ...   -- checked for exhaustiveness and redundancy; the first `|` is optional
    | match e with | p if e -> e    -- an arm with a guard
    | f(e, ...)                     -- built-in, extern or `fn` function, fully applied
    | fail(e) | fail(e, loc: e)     -- e: string; stops with an error (a syntax error in an action), at `$loc` unless `loc:` says where
    | error(d, e, loc: e)           -- report a diagnostic (also warning(...), none(...)); in checks only
    | e; e                          -- sequencing: the first is `()`; in a block, two lines
    | !e | -e | ~e                  -- not (bool); negation and bitwise not (int)
    | e + e | e - e | e * e | e / e | e % e      -- int
    | e << e | e >> e | e & e | e ^ e | e | e   -- int
    | e < e | e <= e | e > e | e >= e           -- int only
    | e ++ e                        -- concatenates lists or strings
    | e == e | e != e               -- int / float / bool / string / enum types only
    | e && e | e || e
    | $loc | $loc(x)

p ::= x | _ | 123 | "s" | true | false | ()
    | C | C(p, ...) | C(..)         -- also None, Some(p); C(..) ignores all arguments
    | C { l: p, l, .. }             -- named fields; `..` ignores the fields not mentioned
    | (p, ...) | [p, ...] | [p, ..., ..rest]
    | x @ p                         -- as-pattern
    | p | p                         -- or-pattern (in `match` only); every alternative binds the same variables
```

- Precedence, loosest first, as in C (with `++` between the comparisons and the shifts):

  | Level | Operators | Associativity |
  |---|---|---|
  | 1 | `;` | right |
  | 2 | `\|\|` | left |
  | 3 | `&&` | left |
  | 4 | `\|` | left |
  | 5 | `^` | left |
  | 6 | `&` | left |
  | 7 | `==` `!=` | none |
  | 8 | `<` `<=` `>` `>=` | none |
  | 9 | `++` | right |
  | 10 | `<<` `>>` | left |
  | 11 | `+` `-` | left |
  | 12 | `*` `/` `%` | left |
  | 13 | prefix `!` `-` `~` | |
  | 14 | `.field` | |

  So `a & 1 == 0` is `a & (1 == 0)`, as in C, which the types reject (with a note): write `(a & 1) == 0`. Comparisons do not chain: `a < b < c` and `a == b != c` are syntax errors.
- **Integers.** The operators work on 64-bit two's complement values in every target. `+`, `-`, `*` and prefix `-` wrap around; `&`, `|`, `^`, `~` are bitwise; `/` truncates toward zero and `%` has the sign of the dividend (`a == a / b * b + a % b`); `<<` is a logical and `>>` an arithmetic shift. Errors (like `fail`, a syntax error in an action, the last report in a check), with the same message in every target: a zero divisor of `/` or `%` (`division by zero`), the smallest integer divided by -1 (`integer overflow in division`; the smallest integer `% -1` is 0), and a shift count outside 0..63 (`shift count out of range: 64`): shift counts are checked rather than masked, so that a bad count is found where it happens. `<`, `<=`, `>`, `>=` compare integers only (other types: `==` and `!=`). There are no negative literals: `-1` is `-` applied to `1`, and the smallest integer is `-9223372036854775807 - 1`. One exception to the 64-bit rule: OCaml's default `int` has 63 bits (§6.10), and there every result that does not fit, of `parse_int` or of an operator, is an error instead (`parse_int: integer out of range '...'`, `integer overflow`); results are never wrapped, so an output that OCaml gives is the one the other targets give.
- **`|` in `match` arms.** In an arm, a `|` that is not inside brackets starts the next arm, so the bitwise or is parenthesized there: `| A -> (a | b) | B -> ...`. Inside `( )`, `[ ]`, `{ }`, call arguments and the parts of `let`, `if` and `match` that end with a keyword, `|` is the operator again.
- **Lexing.** `/` after an operand (a name, a literal, `)`, `]`, `}`) is division, elsewhere it starts a regex (`skip /.../`, `token X = /.../`); `%` after an operand is the remainder, and `%name` at the start of a line or `%prec` is a yacc directive (reported with a hint). `<<`, `>>`, `<=` and `>=` are two adjacent tokens (so that `List<List<int>>` still closes two type arguments).
- **Targets.** The operators are generated inline where the target's own arithmetic matches (Go `int64` and C through `uint64_t` for wrapping; Python wraps `+ - *` with `_i64`; Rust uses `i64::wrapping_*`; Java `long` arithmetic wraps), and `/`, `%`, `<<`, `>>` call a runtime helper that raises the action error: Python `_int_div/_int_rem/_int_shl/_int_shr(a, b, loc)`, Go `tyIntDiv(a, b, loc)` (and `tyIntAdd/Sub/Mul`, functions so that Go does not fold constant operands, where an overflow is a compile-time error), Rust `ty_int_div(a, b, loc)?`, Java `tyIntDiv(a, b, loc)` (throws the internal `TyActionFailure`), C and C++ `ty_int_op(cx, op, a, b, loc, &out)` (C++: `out` by reference; op `'/'`, `'%'`, `'<'`, `'>'`; C++ wraps `+ - *` through `uint64_t` like C), TypeScript `$intDiv/$intRem/$intShl/$intShr(a, b, loc)` on `bigint` (with `$i64` = `BigInt.asIntN(64, ...)` around `+ - *` and unary `-`), hoisted like a failing call. OCaml with `int=int64` uses `Int64.add/sub/mul/logand/...` inline (`Int64` wraps) and `ty_int_div/ty_int_rem/ty_int_shl/ty_int_shr a b loc`, which raise the action error; with the default `int`, `land lor lxor lnot` and comparisons are inline and exact, and `ty_int_add/sub/mul/neg/div/rem/shl/shr` (in `src/backend/ocaml/native.ml`) raise `integer overflow` when the exact result needs more than 63 bits: sign tests for `+ -` (`(a lxor s) land (b lxor s) < 0`), a range test then a division for `*`, shifting back for `<<`; `>>` is exact. A literal beyond 63 bits is `integer overflow` where it is evaluated, and a `match` arm with such a literal pattern is left out (no `int` equals it). Operands that can fail are `let`-bound in source order (§6.10). The interpreter shares the Rust runtime's helpers.
- `let`, `if` and `match` extend as far to the right as possible, also as the right operand of an operator. Where a line ends them is a matter of the layout (§3.11). A `|` within a line belongs to the innermost `match`, as in OCaml, and a nested one needs parentheses there: `| A -> (match y with ...) | B -> ...`.
- **Sequencing.** `e1; e2`, or `e1` and `e2` as lines of a block, evaluates `e1`, which must have type `()`, then `e2`, whose value it has. It binds loosest of all and associates to the right, so a `let` body, a `match` arm and the `then` branch of an `if` take a whole sequence (`| N(a, b) -> visit(a); visit(b)`). The `else` branch does not, as in OCaml: `if c then a else b; d` is `(if c then a else b); d`, so `d` runs either way; parenthesize to put a sequence there (`else (b; d)`). A sequence is a `let _ = e1 in e2`, so the targets need nothing new. It is how a check function reports several things; M7's effect operations will use it in actions too (`-> declare(n, t); d`).
- **Keyword arguments.** A call may end with `name: e` arguments, after the positional ones. Only the report operations take one (`loc:`); any other function given one is an error.
- Or-patterns are expanded into one alternative each during elaboration (the body is shared), so the backends never see them. Redundancy is reported per alternative.
- **Guards.** `| p if c -> e` takes the arm only if the pattern matches and `c`, a `bool` that sees the pattern's variables, is true; otherwise the next arms are tried. A guard on an or-pattern applies to every alternative. Since a guard may be false, a guarded arm does not count toward exhaustiveness and makes no later arm unreachable (`| A(n) if n == 0 -> ... | A(n) -> ...` is fine); a guarded arm that earlier arms already cover is still reported as unreachable.
- **Record updates.** `{ r with f: e, g }` is a copy of `r`, a value of a record type (`type T = { ... }`), with fields `f` and `g` replaced (`g` alone is short for `g: g`); the other fields are `r`'s. `r` is evaluated first, then the new values in the fields' declaration order. The record type comes from `r`'s type, else from the expected type, else from the first field name if only one record type has it. Unknown fields, a field given twice, values of the wrong type and an `r` that is not a record (including variants with named fields) are errors.
- **Functions.** `fn name(x: A, y: B) -> R = e` declares a function at top level. Parameter and result types are required; the body is checked against them. Functions are called like built-ins, `name(e, ...)`, fully applied, from actions, `#[missing]` values and other functions, declared before or after; they are not values. A function cannot use `$loc` (pass a `loc` parameter instead). Its errors (`fail(...)`, a failing `parse_int` or extern) are reported at the rule being reduced. Function names share one namespace with built-ins and externs, and must not be capitalized (those are constructors). Parameters that are never used are warned about (except `_x`). Every target gets an ordinary function (`_fn_name` in Python, `tyFn_name` in Go, `ty_fn_name` in Rust and C) that takes the externs and the location of the rule being reduced before its parameters (in Python only if it needs them), and reports errors as actions do (Rust returns a `Result`; C returns `false` and stores its result through a pointer, allocating in the parse's arena).
- **Structural recursion.** Functions may call themselves and each other, so that Pact stays always-terminating, only **structurally**: in each cycle of calls, every function `f` has a fixed parameter `d(f)` such that every call from `f` to a function `g` of the cycle passes, as `g`'s parameter `d(g)`, a variable bound by a pattern strictly inside a `match` (or `let`) on `f`'s parameter `d(f)`: `| [x, ..rest] -> f(rest)`, `| Node(l, r) -> f(l) ++ f(r)`. Matching a tuple of parameters works component by component (`match (xs, ys) with | ([_, ..r], _) -> f(r, ys)`); variables bound by nested matches on such a part are smaller too, and a plain alias (`let u = t in`, `| ys ->`) is as large as what it names. Values are finite trees, so every call terminates. `trace(e)` counts as `e`. Other recursion is an error, at the offending call or, when each call decreases some parameter but no choice of `d` fits all of them, at the function.
- **Semantic checks.** `#[check(f)]` on a start rule runs `fn f(x: T) -> ()` on the value of each successful parse from that rule (`T` is the rule's type). `f` and the functions it calls **report** what they find; the reports are the parse's diagnostics. This is where checks that a context-free grammar cannot express go (a C `break` outside a loop, a duplicate `case`, conflicting storage classes): they see the whole tree, are written once in Pact for every target, and give positions with `loc_of`. The checkpoint API does not run them.
- **Diagnostics.** `diagnostic(PC0801) BreakOutside`, `diagnostic(PC0901) DuplicateCase(int)`, `diagnostic Lucky { leaf: int }`: each declaration adds a constructor to the built-in variant type `Diagnostic` (the constructor syntax of `type`, §3.2). Diagnostics are ordinary values: `match` (with exhaustiveness), `loc_of`, `at` and `to_sexp` work on them, and as variant values they always carry a location, even without arguments. They carry no message and no level: the check gives both when it reports, and the hosts may format the value themselves. The code in parentheses is optional; the codes a spec gives must all have the same letters and the same number of digits (`PC0101`, `PC0902`), and be distinct. A diagnostic's **name** is its constructor in kebab-case (`break-outside`); names and codes both select it in `Levels` and `-W`. Errors: a duplicate code, a malformed or inconsistent code, a constructor name used by a type, a user type named `Diagnostic` in a spec that declares diagnostics (in other specs the name is free); a diagnostic that nothing reports is warned about.
- **Reports.** `error(d, msg, loc: l)`, `warning(d, msg, loc: l)` and `none(d, msg, loc: l)` record a report at that level and return `()`: `d` is a `Diagnostic` and may be left out (`warning("msg", loc: l)`: a report with no code and no name, which levels cannot change), `msg` is a `string`, and `loc:` defaults to `$loc`, which in a function is the location it was called with (for the check function itself, the empty location at the start of the input). The level given is the default: the levels the host passes (`Levels`, `-W`) override it per diagnostic. Level `none` drops the report, so a `none(...)` diagnostic is off unless a host turns it on. The level is decided first: the diagnostic is evaluated, then the message and the location only if the report is kept, so a dropped report costs no message (and a `fail` in its message is never reached). A report has the level (never `none`), the diagnostic if any, the message and the location; reports are kept in the order they are made, the same in every target. `fail(msg)` inside a check stops it: the reports so far are kept, and the failure is the last one, an error with that message and no diagnostic.
- **The report effect.** Reporting is a write-only effect, the first effect Pact implements (§3.8). A function **reports** if it calls a report operation or a function that reports (inferred, through any chain of calls, mutual recursion included). Reports are allowed only in `#[check]` functions and what they call: a report operation in an action, a `#[missing]` value or a test, or a call there of a function that reports, is an error, as is one in a guard, with a note saying so. In every target a function that reports takes one hidden parameter more, the collector of the reports (a Python list, a Go `*tyReporter`, a Rust `&TyReporter`, a Java `TyReporter`; in C the collector is in the action context); other functions are unchanged. The collector has two operations, which the generated code calls in this order: *level* (the level of a report of a diagnostic at the level the call gives, after the host's overrides; Python `__r.level(Level.X, d)`, Go `r_.level(LevelX, d)`, Rust `r_.level(Level::X, d.as_ref())`, Java `r_.level(Level.X, d)`, C `ty_report_level(cx, LEVEL, d)`) and, unless that is `none`, *add* (evaluate the message and the location, then record the report at that level: `add(l, d, msg, loc)`, C `ty_report_add`). A dropped report is never built or stored.
- **Levels and the parse functions.** In a spec that declares diagnostics, every target has `Levels`, one field per diagnostic (the snake_case of the constructor) that is unset by default (keep the level the check gives) or a level (`none` drops it), with a method to set one by name or code; a table of the declarations (`DIAGNOSTICS`, with code and name); and a way to get a value's entry. The levels are an option of the parse functions (§7.5). An error-level report makes the parse fail like a syntax error, and all reports are in its `diagnostics`; those of a successful parse are in the result (Rust, C++, C) or go to the list given as the option `reports`. Hosts that want their own wording (python/polycparser keeps GCC's) call `check_*` and format the reports from the diagnostic values.
- **Check entry points.** For a start rule with `#[check(f)]`, every target also exports a function that runs `f` on a value and returns its reports: Python `check_<start>(value[, externs][, *, levels])` returning `FrozenList[Report]`, Go `Check<Start>([x, ]value[, levels]) []Report`, Rust `check_<start>(&arena, value[, x][, &levels]) -> Vec<Report<Diagnostic<'a>>>`, C `<P>Reports <prefix>check_<start>(a, value[, x][, levels])` (allocated in the arena), C++ `check_<start>(arena, value[, x][, levels])`, Java `check<Start>(value[, x][, levels]) -> List<Report>`. A program that builds the tree through the checkpoint API, which runs no checks, calls these afterwards. Check functions are compiled to ordinary functions, so a check recurses as deep as the value it walks, on the calling thread's stack (Go grows it; Python needs a high enough recursion limit, which from 3.11 on bounds only memory; elsewhere the host chooses the stack size: with the default one, 8 MB for native programs, `examples/c/c.polypact`'s checks and the parser's own walks take blocks nested about 15000 deep in C, 10000 in Rust, 3500 in C++, 1000 in Java and 800 in TypeScript). Along a list a self tail call takes no stack (next item).
- **Memory of the checks.** In C, C++ and Rust, the values that a check function makes are not part of the result, so they do not go in the caller's arena: the check runs in a *scratch* arena, the reports (messages, and diagnostics with everything in them) are copied into the caller's when they are made, and the scratch is freed when the check returns. If the caller's arena has been reset, so that it serves several parses, it keeps the scratch for the next one. So a check may not store its values anywhere (an extern that keeps a pointer into the arena it was given would find it freed). The hash tables of C and C++ maps need care: a new version of a map moves the table to it, also when the older version belongs to the result. The scratch remembers those maps and moves their tables back before it goes (`ty_map_lend`, `Arena::Lent`; tests/cross/checkmaps.polypact).
- **Self tail calls are loops.** A walk over a list is a function that calls itself on the rest, usually as the last thing it does; compiled to a call, that takes a frame per element. So a call of a function to itself in **tail position** assigns the parameters and starts the body again, in every target and in the interpreter (OCaml compiles tail calls itself). `lower` decides which calls those are, once for all backends: tail position goes through the branches of `if` (so also the right operands of `&&` and `||`) and the arms of `match` (not guards or the value matched), the body of `let` and the last expression of a sequence; a call inside `at(...)`, `trace(...)`, an argument, a constructor or an operator is not one, since something is left to do after it. Arguments are evaluated from left to right, all of them, before a parameter changes (`f(b, a)`), and the location and the reporter are the same in every round. Only calls of the function to itself count: mutual recursion and a call that is not in tail position (`[x, ..f(rest)]`, `f(rest) ++ s`) still take a frame each, so write a walk over a long list with an accumulator.
- **`at(l, e)`** is `e`, a value of a variant type, with its location replaced by `l`. Check functions run at the empty location, so a constructor built there (a diagnostic, say) has that location; `at(loc_of(s), BreakOutside)` puts it where it belongs.
- **Features as values.** Functions cannot read the features. A spec that needs them in its checks records them in the tree with an empty rule that has one alternative per configuration, as `examples/c/c.polypact` does: `rule dialect = | #[when(std == c89 && !gnu)] -> Dialect { std: C89, gnu: false } | ...`, used first in the start rule (`d=dialect ds=list(external_declaration)`). Exactly one alternative is left in each configuration, so the parser reduces it before reading anything, with no conflicts and no change to the runtimes.
- Built-in functions: `at(loc, x) -> x` (above), `parse_int(string) -> int`, `parse_float(string) -> float`, `int_to_string(int) -> string`, `concat(List<string>) -> string`, `reverse(List<T>) -> List<T>`, `len(List<T>) -> int`, `loc_of(x) -> loc` (the location of the action that built `x`, which must be a value of a variant type that is not an enum; enums and records carry no location), `same_start(loc, loc) -> bool` (whether two locations begin at the same position; there is no `==` on locations, nor access to their numbers, so that their form can change). Characters: `chars(string) -> List<string>` (each character, a code point, as a string; an invalid UTF-8 byte gives U+FFFD, in Python its surrogate escape), `char_code(string) -> int` (the code point of the first character, -1 for `""`) and `char_of(int) -> string` (U+FFFD for a value that is not a code point). `trace(e)` is `e`; `polypact run` also prints its value and location (to standard error, or between the steps of `--trace`), a debugging aid that costs nothing in generated parsers. `s1 ++ s2` on strings is `concat([s1, s2])`.
- Functions for the text of tokens. Numbers: `parse_int(s, base: n)` (2 to 36), `parse_float(s, base: 16)` (C's `%a`, correctly rounded), `int_to_float`, `float_to_string` (Python's `repr`). Strings: `len`, `slice` (Python's `s[i:j]`), `contains`, `starts_with`, `ends_with`, `replace`, `remove`, `trim`, `trim_start`, `trim_end`, `to_lower`, `to_upper`, `split`, `join`, `unescape`. Positions count characters. Case and white space are ASCII's, so that the result does not depend on the target's version of Unicode. A generated parser has the runtime of these functions (`src/backend/*/strings.*`) only if its spec calls one.
- **Nothing is converted without being asked for**: a token of type `int` needs `-> parse_int($text)`. The type alone cannot say what `0x1f`, `1_000` or `010` are.
- **List comprehensions**: `[e | p <- xs, cond, let p = e, ...]`, as in Haskell, also in that an element which `p` does not match is left out. They take the place of `map`, `filter` and `concat_map`, which would need functions as values. Each becomes a tail-recursive function that builds the list backwards, and a `reverse` (`elab/desugar.rs`); its free variables are the parameters. `first`, `last` and `contains` on lists are made in the same way, one function for each element type, so none of the backends has code for them. In the termination check an element of a part of a parameter is a part of it.

Type checking is bidirectional (a rule's result type flows down as the expected type) combined with unification. Types that cannot be fully inferred (e.g. `let x = [] in ...` with `x` unused) are errors. Whether `++` works on lists or strings is decided by its operands.

- **Persistent maps** (implemented). `Map<K, V>` for `K` among `int`, `string`, `bool` and enum types (other key types are errors, where the type is written and where a `map_*` call fixes it), with the built-ins `map_empty() -> Map<K, V>`, `map_get(Map<K, V>, K) -> Option<V>`, `map_set(Map<K, V>, K, V) -> Map<K, V>` and `map_remove(Map<K, V>, K) -> Map<K, V>`. Maps are values: `map_set` returns a new map and leaves the old one as it was, and any version stays usable. They cannot be compared with `==` or matched (other than by a variable or `_`). `to_sexp` prints `(Map (k v) ...)` in key order: integers by value, strings by code point (byte order of UTF-8), `false` before `true`, enum constructors in declaration order.
- **Map implementation.** Every target implements a map as a mutable hash table shared by all versions of the map, with **rerooting** (Baker's trick, as for persistent arrays): the newest version holds the table, and each older version holds one change (a key and its previous value, or its absence) and a pointer to the next newer version. `set` and `remove` update the table, make a new version that holds it, and turn the old version into a change; using an older version first walks to the holder and undoes the changes back to it, reversing the pointers. The common use, where only the newest version of a map is used again, costs one hash table operation; going back and forth between distant versions costs the changes in between. Results never depend on it. The keys often come from the input, so C and C++ hash them with SipHash-1-3 and a random secret of the process (in C from `/dev/urandom`, or addresses and clocks where there is none; in C++ from `std::random_device`): with a fixed hash function, an input of keys that collide would take quadratic time. An input that does little but use a map of 20000 strings takes 9 % longer for it in C, and no longer in C++. Per target (the API the generated code uses, for new backends to match):
  - Python: `class Map(Generic[K, V])` in the runtime (a public name), around a `dict`: `Map()`, `m.get(k)` (None if absent, or if None is its value: `Map<K, Option<V>>`), `m.set(k, v)`, `m.remove(k)`, `len(m)`, `k in m`, `m.items()` (key order; an enum key by its position in the enum), `==` by contents, hashable. Type `Map[K, V]`.
  - Go: `type Map[K comparable, V any] struct` around a Go map, used as `*Map[K, V]` (nil is the empty map): `tyMapEmpty[K, V]()`, `tyMapGetN(m, k)` (the value or nil, for values that can be nil) or `tyMapGetP(m, k)` (a pointer, nil if absent), `m.Set(k, v)`, `m.Remove(k)`, `m.Len()`, `m.Keys(less)`; `to_sexp` passes `tyLessBool` or `<` as `less`.
  - Rust: `pub struct Map<'a, K, V>` (`Copy`), a persistent AVL tree like OCaml's (path copying, nodes in the arena, ordered by `Ord`; enums derive it in declaration order), since a hash table would need `Drop`: `Map::new()`, `m.get(&k) -> Option<V>`, `m.set(&arena, k, v)`, `m.remove(&arena, &k)`, `m.len()`, `m.entries()` (key order), `PartialEq`, `Debug`, `ToSexp`. Threads may share it, as it never changes.
  - C: one opaque type for all maps, `<P>Map *` (NULL is the empty map; `<prefix>map_len(m)` is public), an open-addressing table of `int64_t` keys (int, bool, enum) or string keys and boxed values, all in the arena. Per map type the generated code has `ty_mapget_<m>(m, k)` (an option of the value), `ty_mapset_<m>(arena, m, k, v)` (boxes `v`) and `ty_mapremove_<m>(arena, m, k)` over the runtime's `ty_map_get`, `ty_map_with` and `ty_map_keys` (sorted keys, for `to_sexp`).
  - Java: `public static final class Map<K, V>` nested in the generated class (it hides `java.util.Map` there), around a `HashMap` (keys `Long`, `String`, `Boolean` or the enum): `Map.empty()`, `m.get(k) -> Optional<V>` (so `Map<K, Option<V>>` works), `m.set(k, v)`, `m.remove(k)`, `m.containsKey(k)`, `m.size()`, `m.keys()` (key order; strings compared by code point with `tyCompareCodePoints`, not `String.compareTo`, which compares UTF-16 units), `equals` by contents. Not thread-safe: reading an old version reroots the shared table.
  - OCaml is the exception: `('k, 'v) Pmap.t` in the runtime is a persistent AVL tree (the standard library's `Map` algorithm, made polymorphic and ordered by `Stdlib.compare`) with `Pmap.empty`, `Pmap.find_opt k m`, `Pmap.add k v m`, `Pmap.remove k m`, `Pmap.bindings m` (key order) and `Pmap.cardinal m`. A tree is persistent by itself, costs O(log n) per operation whichever versions are used, and is what OCaml programmers expect; `Stdlib.compare` orders every allowed key type as `to_sexp` requires (`int64` by value, strings by bytes, `false` < `true`, constant constructors by declaration), so one polymorphic map serves every key type. `Map.Make` would need a functor application per key type, and an enum key type is declared in the same recursive group as the types that hold such maps, before any module could be applied to it.
  - TypeScript: `class PersistentMap<K, V>` in the runtime (a public name; `Map` is JavaScript's), around a JS `Map` (keys `bigint`, `string`, `boolean`, and enum values as strings, all compared by value): `new PersistentMap<K, V>()`, `$mapGet(m, k)` (the value or null) or `$mapGetW(m, k)` (`{ some: v }` or null, for values that are options, so `Map<K, Option<V>>` is supported), `m.set(k, v)`, `m.remove(k)`, `m.has(k)`, `m.get(k)`, `m.size`, `m.entries(cmp)`; `toSexp` passes `$cmpInt`, `$cmpBool`, `$cmpStr` (code point order) or the enum's `$cmpEnum_<n>` (declaration order).
  - C++: `template <class K, class V> class Map` in the runtime (public): `Map()` is the empty map, `m.get(k) -> std::optional<V>`, `m.set(arena, k, v)`, `m.remove(arena, k)`, `size()`, `contains(k)`, `entries()` (key order: `operator<`, which is declaration order for the enum classes), around a `std::unordered_map` (the one object in the arena with a destructor) owned by the newest version, with older versions as diff nodes in the arena pointing toward it; `ty_sexp` is a template.
  - The interpreter has a map of its own (`src/interp/map.rs`: a `HashMap` in an `Rc`, rerooted) with keys `MapKey` (`Int`, `Str`, `Bool`, `Enum(type, constructor)`); `--json` prints a map as an array of `[key, value]` pairs in key order.

**Effect operations** are called like functions (`declare(n, true)`), in rule actions and guards only (§3.6, §3.8). Functions, built-ins, externs and operations share one namespace.

**Planned: polymorphic functions.** Type parameters, `fn name<T, ...>(x: A, ...) -> B = e`.

### 3.6 Lexing

```rust
token NUM(int)      = /[0-9]+/ -> parse_int($text)                 // a value, made from the text
token IDENT(string) = /[a-zA-Z_][a-zA-Z0-9_]*/
token HEX(int)      = /0x[0-9a-f]+/ -> hex($text)  // the value, an expression
token "+" "let"                                // literals: the text is the pattern
token PLUS          = "+"                      // named literal
token LBRACKET      = "[" | "<:"               // two spellings: rules write "[", the lexer also takes <:
token EXT(string)                              // no pattern: supplied by an external lexer
skip /[ \t\r\n]+/
skip /#[^\n]*/
```

- A token's value type is written in parentheses after its name, like a constructor's argument: `NUM(int)`. A token without one carries no value. Rules bind the value as before: `n=NUM`.
- `/.../` is a regex literal; `//` and `/*` start comments.
- **Longest match.** For equal lengths, **literal > regex**, then **declaration order** (tokens and `skip` patterns together). So `"let"` beats IDENT, and `letx` is an IDENT.
- **Literals and names.** `token "+" "-"` declares literals, any number of them; `token NAME = ...` defines one token, by a pattern or by a literal, which can have other spellings after it, literals or patterns, with `|` (C's digraphs: `"[" | "<:"`). Rules write the first literal or the name, and error messages show the literal. A token without a name has no `=` and no `|`: what it is called and what it matches would not be told apart.
- **Values.** `-> e` after the pattern is the value of the token, an expression of its type with `$text`, the matched text, and `$loc`. Only a `string` token can do without it: its value is the text. The expression is pure and cannot call operations: the lexer may be ahead of the parser. It is lowered to a function of the text and the location (`FunKind::Token`), like an action; only `parse_int($text)`, `parse_float($text)` and `f($text)` with an extern `f` are calls of the lexer itself (`Convert::Builtin`, `Convert::Extern`).
- Regexes match characters. Supported: `. [..] [^..] ( ) | * + ? {n} {n,} {n,m}`, `\n \t \r \0 \xHH \u{H...} \d \w \s \D \W \S`, `\p{..} \P{..}`, and escaped punctuation. No anchors. `\d \w \s` are ASCII-only. `.` (any character but a newline), a class, `[^...]` and `\D \W \S` match one whole character.
- **Unicode.** Any character may appear, as a literal and in classes, and `\u{3B1}` names one by its code point. `\p{...}` is a Unicode property and `\P{...}` its complement (Unicode 15.1):
  - a general category by its short or long name (`L`, `Letter`, `Lu`, `Uppercase_Letter`, `Nd`, `Sm`, `Zs`, ..., or with its key, `gc=Lu`; not `Cn` or `Cs`); a one-letter category can be written `\pL`;
  - `XID_Start` and `XID_Continue` (identifiers as in Rust and Python: `/[\p{XID_Start}_]\p{XID_Continue}*/`), `White_Space`, `Any`;
  - a script, `\p{Script=Hiragana}` or `\p{sc=Hira}`, by its long or short name, and `\p{Script_Extensions=Hiragana}` or `\p{scx=Hira}`, which also has the characters that several scripts share: `ー` is `sc=Common`, and in both `scx=Hira` and `scx=Kana`.

  Names are case-sensitive; a misspelled one gets a suggestion (`\p{Hiragana}`: "did you mean `Script=Hiragana`?"). The tables are in src/lexgen/unicode.rs, generated by scripts/gen_unicode.py from Python's `unicodedata` and, for the scripts, the npm packages it names; the data is under the Unicode license (LICENSE-UNICODE.txt).
- **Tokens never split a character.** The lexer is a byte DFA and the runtimes cut the input where a token ends, so the DFA is built such that in valid UTF-8 no token starts or ends inside a character (the construction is described in lexgen/mod.rs).
  - **Invalid UTF-8**, which only the parsers in C, C++, Go and OCaml can get (the other languages' strings are always valid): a byte that belongs to no character **counts as U+FFFD**. `.`, `[^"]` and the other classes with U+FFFD in them match it, `\p{L}` does not, and where nothing matches it is one lexical error per byte, as for any unexpected character (reported as `'�'`). So a comment or a string in Latin-1 passes as it is. Python (text read with `errors="surrogateescape"`), TypeScript and Java (lone surrogates) follow the same rule. One exception follows from the longest match reading no further than the token: if a pattern would end with a byte that may start a character, and would not match that character in its place (`/[^é]/` on the byte C3), the byte is not matched.
  - `\xHH` above `\x7F` names a **byte**, for signatures such as `/\xEF\xBB\xBF/`, and a class with such a byte is a set of bytes (`[\x80-\xFF]+`). It cannot be in one class with characters that are not ASCII. A pattern of bytes whose match may end inside a character, such as `/[\x80-\xFF]/`, is an error.
  - This costs nothing where the pattern takes any character, as the bodies of comments and strings do: `[^"]*` is still one state that loops on every byte but `"`. The lexers of the C and C++17 grammars have the same states as when classes were sets of bytes. States are added only where a pattern counts or tells characters apart.
- Pipeline: Thompson NFA → byte equivalence classes → subset construction → Hopcroft minimization. The calc example yields 31 states and 24 byte classes.
- Static checks:
  - A pattern matching the empty string is an error (the lexer would loop).
  - Patterns whose automata would be too large are errors: a repetition count above 1000, more than 200,000 NFA states with the repetitions written out (`/((a{1000}){1000}){1000}/`), a lexer of more than 50,000 DFA states (`/(a|b)*a(a|b){22}/`; the C grammar's has 1100), parentheses and repetitions nested deeper than 200.
  - A token that **can never be produced** because it always loses on priority is warned about, naming the winner (e.g. `/abc/` shadowed by an earlier IDENT).
  - Mixing pattern-less tokens with the generated lexer is warned about.
  - Conversion functions must have type `(string) -> T`; types other than `string` need one.
- **Positions** (`Pos`). `line` and `col` count from 1, and `col` counts code points, the same in every target. `offset` is an index into the text in the units of the language's strings, so that slicing the input by a location gives the text of a token: code points in Python, UTF-16 units in Java and TypeScript, bytes in Go, Rust, C, C++, OCaml and the interpreter. The lexers of the first three run on UTF-8 bytes and count both while they count columns: every byte but a continuation byte begins a character, and one of 0xF0 or more is two UTF-16 units. For ASCII text Python's lexer takes byte offsets as they are. The drivers of `tests/cross.rs` check for each token of each input, also those that are not Unicode text, that its text is the slice.
- **Why locations are not smaller.** `Loc` is two positions of three numbers, in the native targets 48 bytes. Two alternatives were measured on `bench/bench.py`'s C, scaled to 384,000 tokens, with nodes that nearly all have a location (peak memory of a parse, in MB, and time in ms; the times vary by 10 %):

  | | As it is | Lines and columns of 32 bits | All of 32 bits |
  |---|---|---|---|
  | C | 99, 63 | 86, 60 | 78, 70 |
  | C++ | 72, 88 | 65, 82 | 62, 82 |
  | Rust | 95, 79 | 82, 66 | 74, 85 |
  | Go | 131, 198 | 123, 177 | 97, 184 |

  That is not worth its price: conversions (`text[a as usize..b as usize]` in Rust, `int(...)` in Go), other formats for `printf`, and a limit on the size of the input. Two offsets alone, with a table of the lines, would save more in Python, where positions take two thirds of a tree's memory, though only 7 % of the time of a parse; but `loc.start.line` then needs the table, so each location would refer to it, and a location that the user makes, a comparison, a pickle and a tree that outlives its input would each need a rule.
- **Several files** (`#include`, `#line`). A location has no file. A lexer of the user's own lets the offsets go on from one part of the input to the next, and a table of where the parts start gives the file, as in Go's `token.FileSet`; lines and columns are the file's (docs/reference/api.md has an example). The runtimes only compare offsets with each other, and never use them as indexes into the text after lexing, so this needs nothing from them.
- **Lexical contexts** are described below, and kept skips.
- Lexical error recovery: skip one character, record the error, continue. The parser receives an `error` token (§7).
- `polypact lex spec.polypact input` runs the DFA directly. It is the reference implementation for cross-language tests.

#### Lexical contexts

```rust
#[enter(template)]
token "`"

#[name = "a template string"]
inside template =
  #[leave]
  token "`"
  #[enter(main)]
  token "${"
  token CHARS(string) = /[^`$\\]+/
```

- `inside NAME =` has indented `token` and `skip` declarations and nothing else. Those outside form the context `main`. Longest match and priorities apply within one context, and nothing is inherited. A token is identified by its name or its literal, and may be declared once in each context, with one value type. Its pattern, conversion and `#[enter]` / `#[leave]` may differ (`Checked::lex` has the declarations, `TokenInfo` what they share). If one has a name and a literal, the others may use either.
- `#[enter(c)]` pushes a context and `#[leave]` pops one. With an empty stack `#[leave]` does nothing. There is no switch without a stack, and a token cannot do both.
- **The lexer decides alone**, by the tokens. The parser does not influence it, so tokenizing on demand and `tokenize` give the same tokens, a repair (§7.3) never changes the context, and the stack belongs to the source of the tokens, not to checkpoints, which are given their tokens by the host. A host that goes back to an older checkpoint keeps the tokens and its place in them.
- **The end of the input** in a context with a name is one lexical error, an ERROR token with an empty text before EOF. It names the innermost such context, by its `#[name]` or as `` `template` ``, and where the text that entered it starts. `main` is not named: after `` `a ${ b `` the error is about the template; after `{ b`, where all is `main`, the parser says that `}` is missing. The parser's own error at EOF does not follow: a syntax error within three tokens of a lexical error is not reported (§7).
- **Depth.** At most 10,000 contexts are nested. The next one is a lexical error, and the rest of the input is not read. (A constant in each runtime, `TY_MAX_CONTEXTS`.)
- `#[when]` on `inside` applies to all in it. Each configuration is checked by itself.
- Errors: an unknown context, or one that does not exist where the token does; a context that is entered and has no `#[leave]`; `#[leave]` in `main` if nothing enters `main`; two of `#[enter]` and `#[leave]` on one declaration; two value types. Warnings: a context that nothing enters; a context of skips only in which some character alone matches nothing (`Dfa::unmatched_char`), such as the `*` in a comment whose text is `/[^*]+/`; and a `{`, `(` or `[` that enters nothing in a context where the bracket that closes it leaves.
- **Implementation.** The DFAs of the contexts of a configuration are merged into one with a start state for each (`lexgen::merge`), as those of the configurations are, so equal states are shared. What a state accepts is a number: 1 for a skip, the terminal, a kept skip, or from `special_from` on an index into a table with the kind, the conversion and the step of the stack (`layout::Special`). So a token that does nothing else costs one comparison more than without contexts.
- The runtimes have this code in parts that only the specs that use it get (`backend::runtime_for`). The generated code of all others is the same as if there were no contexts.

#### Kept skips

- `skip NAME = /re/` is kept, `skip /re/` is thrown away. The names are in the namespace of the tokens; the kinds are constants after those of the terminals. Rules cannot use them, and actions cannot see them.
- A kept skip that enters a context covers everything up to its leave as one piece, nested comments included. So the contexts reachable from it have no tokens and no named skips (an error). A piece that is not closed is not in the list; there is a lexical error for it.
- The caller gets the list, `SkippedList`, of `SkippedText`s (kind, text, location) in input order. In Rust and C++ it is a field of `Parsed`, with `skipped_before(loc)` and `skipped_after(loc)`; where the parse functions return the value or raise an error it is an option that takes a list, as `reports` does, with the lookups as its methods. `tokenize` takes the list too. A call replaces what the list had.
- For the lookups the list notes for each piece where the token before it ends and the one after it starts, and searches by these offsets. All pieces between two tokens are after the one and before the other: whether a comment belongs to the line it is on is for the program to decide. ERROR tokens count as tokens.

#### Guarded terminals

A terminal in a rule may carry a condition, a **guard**, written after it with `if`. The rule then takes the token only if the guard holds. This is how a parser classifies tokens by context, without a token for each class:

```rust
rule type_name =
  | n=IDENT if is_typedef(n) -> n

rule type_specifier =
  | n=type_name              -> TNamed(n)
  | "int"                    -> TInt
  | ...
```

- The guard is a Pact expression of type `bool`. It sees the binder of the terminal it guards (here `n`, the token's value), `$loc` and `$loc(0)`, and may call functions and effect operations (§3.8), typically a query of a handler's state. It extends up to the next symbol of the alternative or its action, so an operand that could be read as the next symbol needs parentheses.
- **Hidden terminals.** Each distinct guarded occurrence becomes a hidden terminal: `IDENT if is_typedef(n)` in all rules that write it is one terminal, whatever its binder is called. So the construction of the tables and the conflicts are as with a declared token (`TYPE_NAME`), and features (`#[when]`) apply per configuration. The tokens of the lexer (and of an external lexer) are the declared ones; the parser reads a token either **plainly** or as one of its hidden terminals. Two occurrences with different guards that lead to the same rule are not a conflict for the tables: the order of the guards decides.
- **When a guard runs.** When a token becomes the lookahead, the parser evaluates the guards of the hidden terminals it could take in its state, in the order in which the guards first appear in the spec. The first that holds decides, and if none holds the token is plain. In a state that can take the token only plainly, no guard runs; in one that can take it only through a guard that fails, the token is a syntax error. So a guard never needs to ask whether the parser could take the token: C's "a typedef name is an identifier where no type can stand" comes for free. The reading is decided once per token and holds until it is shifted.
- **"Could take" means: could shift, after its reductions.** LALR(1) lookaheads are merged, so a state may offer a reduction for a hidden terminal that leads to an error. If the action of a hidden terminal is a reduction, the parser therefore first simulates the reductions on the states of the stack (what `env.acceptable` does); the guard is evaluated only if they end in a shift. Which guards need the simulation is computed with the tables; a shift needs none. No candidate is missed by looking only at the state where the guards run: a hidden terminal that can be shifted after the plain reading's reductions from there is in that state's LALR lookahead too.
- **Deferred classification.** Before evaluating guards, the parser performs the reductions that the token causes whichever way it is taken: while all the readings with an action in the state reduce by the same production, it reduces. In C, `for (int T;;) ; T x;` reduces the `for` statement, whose scope declares `T` a variable, before the guard asks about `T`, so `T` is classified with that scope closed. These reductions are the same in every reading, so this never changes how the input parses; it only lets the guard see their effects. (Jourdan and Leroy get the same with a second token after each name.)
  - If the readings with an action reduce but the plain one has none there, the token may still turn out to be plain, and so an error. The message is then about the state before that reduction, as if it had not been made; recovery starts from the state after it, as a default reduction would.
- **Where the reductions differ by reading**, a guard sees the states before them. If such a reduction performs an operation that changes the state of an effect that the guard uses, the guard may be asked too early, and polypact warns ("this guard may be evaluated before a reduction that changes the state of `Scope`"). Operations whose clause always returns the state as it was do not count. Moving the operation to another rule, or an empty marker rule, resolves it; `examples/c/c.polypact` has no such place.
- **A guard cannot see the next token.** Where the choice depends on it, the grammar has both readings and lets the parser decide. C's labels are the example: in a block, `T` before `:` may be a label though `T` is a typedef name. `c.polypact` has a rule `typedef_label = IDENT if is_typedef(x)` that, like the type name, is followed by its own token (`:`), so no lookahead is needed (as in Jourdan and Leroy's grammar).
- **Guards that change states or fail.** A guard may call any operation; its effects stay, whatever its value. An error raised in a guard is a syntax error at the token with that message; recovery follows at once, without a search for a repair.
- **Names.** A hidden terminal is called by the `#[name]` of the rule of its first occurrence, else `IDENT (type_name)`, after that rule (which may be `#[inline]`). In messages and expected-token sets it is left out where the token itself is expected too ("expected IDENT" covers it). A syntax error names the token found as the declared token (`found IDENT`), whatever guards were tried, and takes it plainly when it guesses that one token is missing before it.
- **`acceptable(IDENT)`** of the checkpoint API (§8) is true if the token can be taken in some reading. No guard is evaluated, so it is an upper bound.
- **Recovery and repair:** see §3.8.
- Checks: guards are allowed on terminals only, not on `error`, and not in GLR parsers (§6.8). A guard that no table ever evaluates is warned about. Value conversions stay with the token (`token HEX(int) = /0x[0-9a-f]+/ -> parse_hex($text)`).
- **Where it is computed.** `grammar/classify.rs` computes for each state and token what comes first, a common reduction or a list of guards, each with whether it needs the simulation. The interpreter follows this table and the IR carries it (`Table::classify`, docs/IR.md), so no backend repeats the reasoning.

### 3.7 Features

One spec can describe several dialects, chosen when parsing:

```rust
feature gnu                                   // on or off (default: off)
#[default(c17)]                               // (without it, the default is the first value)
feature std = | c11 | c17 | c23               // one of several values, ordered as written

#[when(std >= c17)]                           // the whole rule
rule static_assert = | ...

rule stmt =
  | e=expr ";"                 -> SExpr(e)
  | #[when(gnu && std != c11)]             // one alternative
    "asm" "(" s=STRING ")" ";" -> Asm(s)
```

- Conditions: a boolean feature (`gnu`), a comparison of an enumerated feature with one of its values (`std == c17`, `!=`, `<`, `<=`, `>`, `>=`), and `&&`, `||`, `!` and parentheses: the operators of Pact, with its precedences. A boolean feature cannot be compared and an enumerated one cannot stand alone; unknown features and values are errors, and a feature no `#[when]` uses is warned about.
- An alternative whose condition fails is left out; so is a rule, and with it every alternative that uses it (and so on, as with rules that cannot derive a finite input). `#[inline]` rules and their alternatives may carry conditions too; they apply where they are expanded.
- **One table per configuration.** Each combination of feature values gets its own grammar and LR(1) table, so each dialect parses — and reports syntax errors — exactly as if the left-out parts had never been written. Configurations with the same productions share a table. Symbol and production numbers are the same in every table, so the semantic actions are generated once, and the tables share equal rows and one lexer (§6.7). At most 64 combinations are allowed.
- **Every combination is checked** when the spec is compiled: a start rule that matches nothing in some configuration is an error, and conflicts are checked per table. A problem that appears only in some configurations is reported once, with a note saying where (`only when `gnu` is on and `std = c23``).
- **Tokens and skips can depend on features** too, with `#[when(...)]` before their declaration (it applies to every token of a `token` line):
  ```rust
  #[when(gnu)]
  token "asm" "__attribute__"
  #[when(std >= c23)]
  token "**"
  #[when(gnu)]
  skip /#[^\n]*/
  ```
  Where the condition fails, the lexer does not have the pattern at all: `asm` lexes as an IDENT, `**` as two `*` tokens, and `#` starts no comment. Alternatives that use the token are left out, as with a disabled rule. Each distinct set of patterns gets its own lexer DFA (configurations with the same set share one), chosen by the features like the parse tables; then `tokenize` takes the features as well. Without `#[when]` on tokens and skips, there is one lexer and `tokenize` does not take them. Skips take `#[when]`, `#[enter]` and `#[leave]`; tokens also take `#[missing]` (§7.3).
- The generated code has a `Features` type (one field per feature; enumerated features get an enum type named after the feature), taken by every parse and `start_*` function: Python `parse_unit(text, features=Features(gnu=True, std=Std.C17))` (keyword-only, defaults to `Features()`), Go `ParseUnit(text, Features{Gnu: true, Std: StdC17})`, Rust `parse_unit(text, Features { gnu: true, std: Std::C17 })` (`Features` implements `Default`), Java `parseUnit(text, new Features().withGnu(true).withStd(Std.C17))` (a record; `new Features()` is the defaults), C `p_parse_unit(a, text, len, (PFeatures){.gnu = true, .std = P_STD_C17}, &out, &err)` (zero-initialized means the defaults). Specs without features generate the same API as before.
- `polypact states` prints each table with the configurations that use it, and `polypact dump` each lexer. `polypact lex` runs the lexer of the default configuration. The cross-language tests run every case of `tests/cross/dialects.polypact` in five configurations, and of `tests/cross/lexdialects.polypact` (tokens and skips with `#[when]`) in four.

### 3.8 Effects and handlers

Some languages cannot be parsed without information from earlier parts of the input: in C, whether `T * x;` declares `x` depends on whether `T` was declared a typedef name in a scope still open. Pact expresses this without side effects, with **algebraic effects**: an **effect** declares operations; rule actions and guards (§3.6) call them; a **handler**, written in Pact, gives them their meaning as a state machine over a state value.

```rust
effect Scope =
  | declare(string, bool) -> ()       // a name, and whether it is a typedef name
  | enter() -> ()                     // open a scope
  | leave() -> ()                     // close the innermost scope
  | is_typedef(string) -> bool

handler Scopes(scopes: List<Map<string, bool>> = [map_empty()]) : Scope =
  | declare(n, t) -> scopes := match scopes with | [s, ..up] -> [map_set(s, n, t), ..up] | [] -> []
  | enter()       -> scopes := [map_empty(), ..scopes]
  | leave()       -> scopes := match scopes with | [_, ..up] -> up | [] -> []
  | is_typedef(n) -> lookup(scopes, n)

fn lookup(scopes: List<Map<string, bool>>, n: string) -> bool =
  match scopes with
  | [] -> false
  | [s, ..up] -> match map_get(s, n) with Some(t) -> t | None -> lookup(up, n)

rule open_scope = | -> enter()                    // an empty rule as a marker, reduced where it stands
rule compound_statement = | "{" open_scope items=list(block_item) "}" -> leave(); Compound(items)
rule declarator_varname = | d=declarator -> declare(declared_name(d), typedef_here(d)); d
rule type_name = | n=IDENT if is_typedef(n) -> n
```

The interpreter and the parsers of all targets have effects. `examples/c/c.polypact`, the C grammar, has its typedef scopes in Pact. An external backend gets specs with effects or guards only if it says that it supports them (`Backend::supports_effects`).

- **Effects.** `effect E = | op(A, ...) -> B | ...` declares operations with their types. An operation is called like a function, fully applied. Each action's and guard's **effect set** (the effects it may perform, through operations it calls) is inferred; `polypact dump` prints it. Rules need no annotation, as with result types.
- **Handlers.** `handler H(x: T = initial) : E = | op(a, ...) -> e | ...` declares the one handler of effect E, its state (the initial value is a Pact expression) and one clause per operation. The head is written like that of a function and the body like a `match`. A clause that ends with a `match` needs no parentheses, also on one line: `| op(`, with a small letter, cannot start a pattern, so it is the next clause. A clause's body sees the operation's arguments (`_` for one it does not need) and the state (by its name), and its value is the operation's result. `x := e` changes the state `x`. It is a step like the operations in an action, before others, at the end (the result is then `()`), or as such in a branch of `if` or `match`; what follows sees the new state. It is not a mutable variable but another way to write the pair of the result and the new state, which is what elaboration makes of the clause (`effects::clause_body`): `n := n + 1; n` is `let n = n + 1 in (n, n)`. So handler bodies are pure: they may call functions, built-ins and externs, but no operations. An effect whose operations are called must have exactly one handler.
- **Operations in functions** are not allowed, though reports are (below). A function's value depends only on its arguments, so it can be called anywhere: in handlers, in `#[check]` functions, in the values of repairs and tests, where there is no state or the state is being computed. Reports can go through functions because they never influence a value. A function that needs an answer takes it as an argument. For the same reasons operations are not allowed in `#[missing]` values, tests, initial states and the guards of `match` arms (`let` the result first). The error says so.
- **Only state.** An operation returns to its caller at once with its result (handlers are *tail-resumptive*): there are no captured continuations, so an effect cannot abort, backtrack or resume twice. That is all context-dependent parsing needs, and it keeps an operation call an ordinary function call in every target language. Errors still go through `fail(...)`: one raised in a clause is an action error of the rule that called the operation, at its `$loc`.
- **Reports** are the other effect, built in and write-only: the operations `error`, `warning` and `none` of `#[check]` functions (§3.5). Its "handler" is the collector the targets pass to the functions that report.
- **Order.** Effects happen in parse order, which is deterministic: rule actions when their production is reduced, guards when their token becomes the lookahead (§3.6), left to right inside an action (§3.5). The action of an `#[inline]` rule runs when the alternative it was expanded into is reduced, before that alternative's own. Every target language performs the same operations in the same order with the same states. An effect that should happen when a token is *shifted* is written as an empty marker rule after it (`open_scope` above), which is reduced at once if the parser can do nothing else there (§6.7), and otherwise when the next token arrives, before that token is classified. An effect at the end of a rule goes in the rule's action. Syntax error messages (§7.4) look through markers, that is, rules that are always empty and whose action calls an operation: they describe what may follow as if the marker were not there.
- **Initial states.** `polypact run --init 'Scopes=[map_set(map_empty(), "T", true)]'` (repeatable) starts the parse with the value of a Pact expression as a handler's state instead of the declared one. The generated parsers have a type `States` with a field for each handler. The options of the parse functions, `states`, and an argument of `start_*` give the states at the start; without it, or with the function that gives the initial ones (`States::new(&arena)` in Rust, `NewStates()` in Go, `initial_states()` in Python and OCaml, `new States()` in Java), they are those of the spec. `Accepted` and `env` have the states as they are at that point (`states`, `env.states()`; in the interpreter's Rust API `Outcome::states`).
- **Debugging.** `polypact run --trace` prints each guard that is evaluated (`guard   IDENT (type_name) => true`) and each state that a step changes (`effect  Scopes = ...`).

#### Semantics with checkpoints, recovery and GLR

- **States are part of the parser configuration.** Each stack frame keeps the handlers' states as they were after its shift or reduction (a pointer to a persistent value), and `env` the current ones. A checkpoint is a value as before: resuming an old one resumes its states, so backtracking and speculative parsing need no undo.
- **Error recovery** (§7.2) pops frames; the states then become those of the frame left on top, so the effects of the discarded input are undone, as are those of an action that failed half way. The `error` symbol's frame gets the same states. If recovery keeps the lookahead, it is **classified again**, from the declared token, in the state and with the states that recovery led to: a name declared in the discarded input is no longer known.
- **Error repair** (§7.3) searches without running actions or effects, so it has no states for the tokens after the repair. It takes such a token to fit if any of its readings does. It inserts declared tokens only, never a hidden terminal (a repair cannot promise that a guard holds), and those are taken plainly. This only affects **which repair is chosen**, never how the input is parsed: the parser then goes on from the state of the error, runs the actions, and classifies each token by its guards. If the first token after the repair turns out not to fit after all, recovery handles that error (it is not repaired again, so that the parser always gets on).
- **GLR** parsers (§6.8) run actions after choosing among the derivations, so effects could not influence parsing there: specs with `#[glr]` may not use effects or guards.

#### Implementation

- **Values.** `Map` is the persistent map of §3.5 (rerooted hash tables). A state is shared, never copied, so storing it on every frame costs one pointer.
- **Two loops.** Until the first error no state is ever used twice: each operation takes the current state and leaves a new one. So the fast loop of the parse functions (§6.7) keeps no states on its stack; the current ones are variables that the actions change in place, and an operation costs what its clause does. To go on after an error, the parser needs the states at every frame. It gets them by starting again: the parse runs a second time from the first token, with the loop of the checkpoint API, whose frames keep the states. (Actions, conversions and externs are pure, so nobody sees it. It happens once in a parse, and only if there is an error.) Nothing about undecided lookaheads or the state before a reduction has to be passed from one loop to the other either.
- **What a grammar does not use costs nothing.** The runtimes mark the parts for effects and guards (`//@fx` ... `//@plain` ... `//@end`, `backend::runtime_for`, which also takes the parts of lexical contexts, §3.6), and a parser gets one of the two versions. The interpreter includes the one of Rust with effects, for all specs.
- **Reading a token** (`layout::Classify`). For each state and each terminal that has hidden ones there is a number, 0 where the token is plain, else a place in a shared table of steps. A token of another terminal costs one look at a small array.
- **Elaboration.** Effect sets are inferred with the rule types (§3.3). Errors: unknown and duplicate effects, operations and handlers; a handler missing a clause or with a clause for an unknown operation; an effect that is used but has no handler; operations where they are not allowed; non-structural recursion; effects or guards with `#[glr]`; a guard on a nonterminal, or not of type `bool`. Warnings: an effect, operation or clause argument that is never used; a guarded occurrence that is never tried; a guard that may be asked too early (§3.6).
- **Tests.** `tests/cross/effects.polypact` and `effects_repair.polypact` (states per frame, markers, guards in several orders, guards that fail, deferred classification, recovery, repair, features, initial states) and `examples/c/c.polypact` with typedef names are in the conformance manifest, with expected outputs from the interpreter checked by hand. `guards.polypact` has guards without effects, and `effects_init.polypact` an initial state that raises an error. The drivers of tests/cross.rs print the states that the checkpoint API gives at the end of a parse. An external backend joins by returning true from `supports_effects`.

### 3.9 Tests

A spec can carry its own tests, which `polypact test spec.polypact` runs with the interpreter (§6.9) without generating code:

```rust
test program "1 + 2 * 3" =
  Program { defs: [], main: Binop { op: Add, lhs: Num(1), rhs: Binop { op: Mul, lhs: Num(2), rhs: Num(3) } } }
test program "1 +" fails "expected an expression"
#[features(gnu, std = c11)]
test translation_unit "int x = __alignof__(int);" = ...
```

- `test rule "input" = expr` parses the input from `rule`, which must be a start rule (the parsers have entry points only for those), stopping at the first error, and compares the value with `expr` structurally. Locations are not compared, neither those of constructors nor fields and other values of type `loc`; fields of this type may be left out of `expr`.
- `test rule "input" fails` expects the parse to fail; `fails "text"` also expects the first error's message to contain the text.
- `expr` is checked against the rule's type like an action with no bindings. `#[features(...)]` sets features (`gnu`, `std = c11`); the others take their first value (booleans: off).
- `test` is a keyword only at the start of a declaration followed by a rule name and a string. The generated parsers ignore tests.
- `polypact test` prints `file:line:col: test rule "input" ... ok` or `FAILED` with the expected and found values, then the counts; the exit code is 1 if a test failed. `polypact check` type-checks tests but does not run them.

### 3.10 Formatting: `polypact fmt`

`polypact fmt` prints specs in one style, like `rustfmt` or `gofmt`:

```
polypact fmt spec.polypact ...       rewrite the files in place (a file already formatted is not written)
polypact fmt --check spec.polypact   write nothing; list the files that would change, exit code 1 if any
polypact fmt -                      format standard input to standard output
polypact fmt --width 80 ...         the line width (default 100)
```

A file with syntax errors is reported with the usual diagnostics and left as it is; the exit code is then 2. The repository's specs are formatted, except the UI tests' (`tests/ui/*.polypact`), whose expected diagnostics give lines and columns of deliberately written layouts; `tests/fmt.rs` checks it.

**Meaning and comments.** The formatter prints the AST, taking from the source what the AST does not keep, so that the printed tokens parse as the source did:

- String literals, regexes, numbers and token literals are printed as written (escapes included).
- Parentheses in expressions and patterns are kept as written (redundant ones too, except a second pair around the same expression and parentheses around types): precedence is never re-derived, and operators need no table. The exception are parentheses that only the one-line form needs: those of an action or of an arm's body that is a block or a `match` go when it is written over lines. What would mean something else on one line (a `match` with another in an arm before the last, say) is broken over lines even if it would fit in one.
- Comments are found between the tokens. A comment with code before it on its line stays at the end of that line (after the code it followed; a comma between them is allowed). Any other comment goes on its own line before the next item: a declaration, an attribute, an alternative, a constructor, a record field, a precedence level, a match arm or an element of a list or of arguments. A comment before a closing bracket stays before it, on its own line. A comment inside a right-hand side goes before its alternative; one inside an attribute, a declaration that fits on a line (`token`, `skip`, `start`, `extern`, `feature`, `diagnostic`) or the head of a `fn` or `test` goes before it; any other comment without a place of its own (in a pattern, say) goes on its own line before the next item, and at the latest right after its declaration. Block comments are printed verbatim (one after code stays there, its other lines as written). No comment is dropped.
- `tests/fmt.rs` formats every spec of the repository (at widths 100, 60 and 40) and checks that the multiset of comments, the AST without spans, the diagnostics and `polypact dump` are unchanged, that formatting the output again changes nothing, and that no line is longer than the width but comments, lines with a string or a regex, and items that cannot break (a symbol of a right-hand side with its guard, a field and its type, an attribute). It also fuzzes: every spec, and tests/fmt/all_forms.polypact with every syntax form, get comments between their tokens and other line breaks, and are formatted at widths from 20 to 200 (`POLYPACT_FMT_FUZZ=<rounds>` runs longer, with the big grammars). Widths count characters, not display columns: a line with wide characters (CJK) may look longer.

**Layout.**

- Width 100 (`--width`), 2-space indentation, no trailing spaces, a newline at the end. Blank lines between declarations, alternatives, constructors and fields are kept; several in a row become one.
- Attributes go on lines of their own before their declaration (`#[name = "..."]`, `#[when(...)]`, `#[features(...)]` before a `test`, `#[glr]` before `grammar`), except those of an alternative, which follow its `|`: on the `|` line before the symbols if written so and it fits, else on a line of their own with the symbols on the next line, under the attributes.
- Expressions use a Wadler-style pretty printer (src/fmt/doc.rs: text, line breaks, groups, nesting and alignment): a group goes on one line if it fits, with what follows it up to the first place where that may break, else its breaks become newlines. Arguments, lists and tuples break after the opening bracket with the elements indented by 2; records `C { f: e }` one field per line with a trailing comma; operator chains before each operator; a sequence `a; b; c` and a `let p = e in b` become the lines of a block, without `;` and `in`, or stay on one line if written so and they fit; `if c then a else b` as `if c then` / `a` / `else` / `b`. A `match` goes on one line (`match e with p -> a | q -> b`) if it fits and was written on one line; else one arm per line, `| p -> e`, under `match`, with a body that is a block or too long for the arm's line on the next line, indented by 4.
- Constructs that the author wrote on one line stay on one line if they fit: a type declaration (`type Binop = Add | Sub`), a record type, a rule (`rule op = | "+" -> Add | "-" -> Sub`), a precedence declaration, a row of constructors or of alternatives within a broken declaration (`| Mul | Div | Mod`). What does not fit breaks: a type declaration into rows of constructors after `type T =` (as many on a row as fit; a record type, or a record constructor too long for its line, one field per line); a rule into one row per line. The leading `|` is dropped in one-line type declarations and always written in rules and features.
- Patterns break like expressions (arguments, tuples, lists and records; an or-pattern before each `|`), but only where the arm's body on the next line does not make room. `fn` and `extern` put their parameters one per line when their head is too long.
- `fn f(x: T) -> R = body` puts the body on the next line, indented by 2, if it does not fit after `=` or was written so. `test r "input" = value` likewise.
- The symbols of a group stay on a line if they fit, else it breaks before a `|`, and in an alternative longer than half the width between any two symbols, as the right-hand side does; its actions are always on one line and take no part in the alignment. A suffix or the long form is kept as written.
- `token` lines with several tokens, `start` and `feature` fill lines and continue with an indentation of 6. A wrapped right-hand side continues under its first symbol (see below).

**Alignment.** Columns are aligned where the examples did it by hand; each rule says what a too-long line does, so that one outlier never pushes a column to the far right:

- *Rule actions.* In a rule whose alternatives are on lines of their own, the `->` of the actions that fit on the line of their right-hand side start in one column: one past the longest of these right-hand sides (with `  | ` and the alternative's attributes when on the same line). Any other action goes on the lines after its `->`, indented by 6, and does not count for the column. A right-hand side longer than the width wraps, continuing under its first symbol (column 4).
- *Rows of alternatives* (`| "+" -> Add | "-" -> Sub`): when a rule has several, their cells are aligned as a grid if it fits in the width, else printed as written; consecutive rows that do not all fit are refilled, as many alternatives per row as fit.
- *Token patterns.* In a run of `token` and `skip` declarations not separated by a blank line, the `=` of single-token declarations is aligned one past the longest `token NAME(T)` among those that end by column 60 and fit with their pattern. A pattern too long for the line goes on the next one, indented by 2, and so does a value `-> ...`, indented by 4, that does not fit after its pattern.
- *Lexical contexts.* The declarations below `inside NAME =` are indented by 2 and laid out like those outside. A comment after the last one belongs to the context if it is indented.
- *Trailing comments.* Trailing comments start 2 spaces after their code. Within a block they are aligned in one column, 2 past the longest code among their lines that end by column 60; longer lines keep 2 spaces. A block is a type declaration, a rule, a precedence declaration, or a run of one-line declarations not separated by a blank line. Comments are not wrapped, so an aligned comment may go past the width.

The symbols of precedence levels are aligned after the longest associativity, if the levels are on lines of their own. The `=` of consecutive type declarations are not aligned.

### 3.11 Layout

Lines and columns have a meaning in the whole language, an *offside rule* as in Haskell, F# or Python. It replaces the braces, `in`, `;` and parentheses that would say the same a second time:

- **Declarations** start in column 0, and whatever starts there, but a closing bracket, starts a declaration. The other lines of a declaration are indented. So an error never goes on into the next declaration, and a word like `test` or `fn` is a keyword there and a name elsewhere.
- **Lists.** The items of a `type`, `feature`, `rule`, `effect`, `handler` or `match` are separated by `|`. Those at the start of a line stand in one column, that of the first of them; one that does not is an error, not a guess. The lines of an item are further to the right than its `|`, so a nested list is too, and a `|` in the column of an outer list ends the inner ones. The levels of a `precedence` stand in one column too, without `|`.
- **Blocks.** After `=`, `->`, `then` and `else`, an expression that starts on the next line is a block of steps: each line in the column of the first starts the next step. A `let` without `in` holds for the steps after it, and a step before others has the type `()`. `let p = a in b` and `a; b` are the forms for one line; the parser takes them at the end of a line as well, and `polypact fmt` writes the lines.
- **Continuations.** A line further to the right than the block goes on with the step above, also if it starts with an operator. One further to the left ends the block.
- **Brackets** `( )`, `[ ]`, `{ }` start afresh: inside, only what is inside counts.

A `|` within a line belongs to the innermost list that can go on. If a nested `match` has no column yet and a line starts with `|`, it is not clear which is meant, which is an error. (In a handler, `| op(` within a line starts the next clause, as no pattern starts so.)

*Implementation.* The lexer notes for each token its column and whether it is the first of its line. The parser keeps one `Edge`, the column that lines have to be to the right of (or, in a block, at least in), and `peek` gives the virtual token `Outdent` for a token that starts a line outside it. So every rule of the grammar ends where the layout ends it, without tokens put in by the lexer. A tab goes to the next column that is a multiple of 8.

## 4. Static checks (elaboration)

| Area | Checks |
|---|---|
| Names | Duplicate / undefined types, constructors, fields, tokens, literals, rules, externs, functions, parameters and precedence names. Built-in names cannot be redefined; a function cannot share its name with an extern or be capitalized (a constructor's name) |
| Types | Unknown types, type arguments on anything but `List`, `Option` and `Map`, key types that a `Map` cannot have, rule result types that cannot be inferred |
| Actions | Bidirectional type checking, constructor arity and named fields, missing / extra fields, unbound variables, unknown functions, argument counts; record updates of unknown fields, of a field twice, with a value of the wrong type, or of a value that is not a record |
| Functions | Missing parameter or result types (syntax), body against the declared result type, `$loc` in a function, unused parameters (warning), recursion that is not structural (§3.5) |
| Patterns | `match` **exhaustiveness** (Maranget's algorithm, with a counterexample; guarded arms do not count), unreachable alternatives (also inside or-patterns; a guarded arm hides no later arm), guards that are not `bool`, or-pattern alternatives binding different variables, duplicate binders, refutable patterns in `let`, record patterns that omit fields without `..` |
| Grammar | Rules that cannot derive a finite input (error), recursive `#[inline]` (error), rules unreachable from the start symbols, unused tokens, unused precedence names |
| Imports | Files that cannot be read or are outside of the import root, names declared in two files (§3.1) |
| GLR | `#[glr]` / `#[expect]` declared twice, symbols that derive themselves, `#[prefer]` on a rule or with arguments, `#[prefer]` without `#[glr]` (warning) |
| Repairs | `#[repair]` declared twice, `#[missing]` declared twice, on an unknown or `#[inline]` rule, or with a value of the wrong type; `#[missing]` on a token without a value or without `#[repair]` (warnings) |
| Features | Duplicate features and values, single-valued features, unknown features and values in `#[when]`, misused conditions, unused features, start rules that match nothing in some configuration (§3.7) |
| Lexing | §3.6 |
| LR(1) conflicts | §4.1 |

### 4.1 LR(1) tables and conflicts

- The tables do **exactly what canonical LR(1) tables do**, conflict resolution by precedence included, with close to the number of states of LALR(1) tables: **IELR(1)** (Denny and Malloy, 2010; bison has it too). A grammar that is LR(1) has no conflicts, and every conflict reported is one of the canonical tables. A grammar whose LALR(1) tables do that already, like nearly all the specs of this repository, gets those, state numbers included.
- First the LR(0) automaton and its LALR(1) lookaheads, by **DeRemer–Pennello** (DR / reads / includes / lookback and digraph; `grammar/lalr.rs`). The digraph traversal uses an explicit stack, so deep grammars cannot overflow the call stack.
- Then the states whose merged lookaheads change what the parser does are **split** (`grammar/ielr.rs`):
  1. *Requirements.* An LALR state stands for all the canonical states with the same items, which differ in the lookaheads of their kernel items. That matters only for a token on which the state has several contributions (a shift, reductions): canonical states that have only some of them may decide otherwise than the merged state does. For each such token the generator notes which kernel items' lookaheads each reduction depends on, and carries that back along the transitions, as a condition on the kernel items of the predecessors. Wherever the outcome is the same for all possible lookaheads, the requirement is settled and goes no further; most are at once (in `e "+" e .` within `e`, the `"+"` can always follow).
  2. *Splitting.* The automaton is built again from the start states, carrying the lookaheads the requirements ask about. States with the same items are merged unless some requirement has different outcomes for the two, or for one of them and their union. When lookaheads that arrive later at a state change those of its successors, a transition may move to another copy; states no longer reached are dropped. States are then numbered breadth-first, as in the LR(0) automaton, and the lookaheads computed again, by the same DeRemer–Pennello.
- **Why this is canonical LR(1).** Take a state M of the result and a canonical state c that it stands for (the same symbols lead to both), and a token t.
  - If t has a contribution in c, M has the same action. The requirement of M for t was compared whenever lookaheads joined: each part had the outcome of the whole, or no contribution at all. By induction along the transitions that holds for each canonical state in it, since the condition at a predecessor is the exact condition for the state after the transition, and a settled one holds for any lookaheads. The final lookaheads may be fewer than those compared (a transition moved away), but if every canonical state in M agrees with the union of them all, it agrees with the union of any part of them: the actions are resolved in the order of the items, and what decides is the first reduction that beats the shift (or that `nonassoc` makes an error), and the smallest production from there on.
  - If t has none, it is an error in c. M may reduce on t, but never shifts it, however many reductions come first: a stack from which t can be shifted is a viable prefix with t after it, so the reductions leading there have t as a lookahead in the canonical states as well, resolved or not.

  So both parsers accept the same inputs with the same reductions, and find an error at the same token; the merged one may make some reductions before (as LALR parsers do). Pager's method (merging by weak compatibility) does not give this: it avoids new reduce/reduce conflicts, but looks at lookaheads before precedences are applied. In `s = "a" x "a" | "b" x "b"`, `x = "a" | "a" "a"` with `left "a"`, it merges the states after the second `"a"`, as LALR does, and `b a a b` is then a syntax error without any report.
- **Split states** have the same items. `polypact states` and `polypact graph` mark a copy with `(split from state N)`, N being the first with these items. A conflict that several copies have is reported, and counted by `#[expect]`, once.
- **GLR tables** (`#[glr]`) are split only where precedence is involved: for every canonical state, the merged state must perform those of its actions that precedence leaves, and none of those that it takes out. (An LALR table can lose a reading, when a precedence meant for another context removes the shift that this one needs.) Reductions that belong to another context may join them. They cost a stack that dies before the token is shifted, and splitting them off would be a poor trade: `cpp17.polypact` would have about 5 % more states than its 1,496, with the same 79 conflicts. So with `#[glr]`, a conflict reported may be one of the merged tables only.
- **Cost.** c.polypact: 9,202 states in 10 tables (canonical LR(1): 63,663); c_pp.polypact 422 (1,131); cpp17.polypact 1,496 (45,051). The analysis takes 1 to 15 ms per table.
- Each start symbol gets an augmented rule `S' -> rule EOF`; shifting EOF there means accept. Several start symbols give several start states.
- **Production precedence** = the alternative's `#[prec]` > the `#[prec]` of an inlined alternative > the **rightmost terminal on the right-hand side that has a declared precedence**.
- Shift/reduce conflicts: resolved by the yacc rules when both sides have a precedence from the same `precedence` declaration (`nonassoc` at the same level turns that combination into an error). Unresolvable ones are **warnings** and shift is chosen.
- Reduce/reduce conflicts are **errors**. The table keeps the **earlier-declared alternative** (reachable rules are expanded in declaration order, so production numbers follow declaration order).
- **`#[expect(N)]`** declares that the grammar has exactly N conflicts (counted as reported, after grouping). With the right count the shift/reduce warnings are silenced; with another count it is an error. Reduce/reduce conflicts stay errors without `#[glr]`.
- **With `#[glr]`** no conflict is resolved arbitrarily: the losing actions are kept in the table (precedence declarations still resolve conflicts first), every conflict is a warning saying that the GLR parser tries both, and the grammar must declare their number with `#[expect]` (an error otherwise). So a new conflict never slips in unnoticed.
- Reports group conflicts of the same state and production into one diagnostic and list the items involved. Conflicts in productions created by expansion (e.g. `option(...)`) point to the user alternative that uses that symbol.
- **Counterexamples.** Each action of a conflict gets a derivation from a start symbol that reaches its item with the conflicting token after it: a breadth-first search backwards over (state, item, lookahead) triples, from an item to the one it was shifted from in a predecessor state, or for an item with the dot at the start to the item that predicted it, carrying the token that must follow until a symbol after the predicting nonterminal can start with it (in the spirit of bison's counterexamples). If both derivations yield the same symbols, the grammar is ambiguous and the report shows the two readings with their phrases in brackets:
  ```
  note: ambiguous: `e "+" e "*" e` is both `[e "+" e] "*" e` (reduce) and `e "+" [e "*" e]` (shift)
  ```
  Otherwise each action gets its example (`example (reduce to e): `"a" ["e" .] "c"``), and an example that has two parse trees anyway (counted on the sentential form) is pointed out. Empty `list(...)`/`option(...)` symbols are left out of examples. The search is bounded; past the bound the report falls back to the shortest symbol sequence reaching the state. Counterexamples are computed only for conflicts that are reported, not for those silenced by `#[expect]`.
- `polypact states spec.polypact` prints the items and action / goto entries of every state.
- `polypact graph spec.polypact` prints the automaton as a Graphviz graph (`| dot -Tsvg > lr.svg`): a box per state with its kernel items, reductions (with their lookaheads) and accept; shifts are solid edges, gotos dashed; start states are bold and states with a conflict red. `--state N --depth K` draws only the states within K transitions of state N (default 2), for large grammars; `-F` chooses the configuration's table. `--lexer` draws the lexer DFA instead, with byte ranges on the edges and accepting states labeled with their token. `--rules` prints which rules refer to which instead (start rules bold, `#[inline]` rules dashed, unreachable ones gray); what a group or a standard rule contains counts for the rule it is written in.
- Verification: `tests/ielr.rs` compares the tables with canonical LR(1) tables built in the test, by walking both automata together (so for inputs of any length) and by parsing all short words, for 11,500 random grammars, textbook ones and the specs of the repository; it also checks that no state is split where LALR(1) tables are right. `tests/cross/lr1.polypact`, which needs split states, runs in every language. The UI tests include a grammar that is LALR(1) but not SLR(1) (Dragon Book example 4.48) and one that is LR(1) but not LALR(1) (example 4.58).

**Untrusted specs.** Checking a spec takes bounded memory: besides the limits on regexes (§3.6), configurations (§3.7) and expansions (§3.4), expressions, patterns, types and symbols nest at most 500 levels deep (`a + b + c` has two, each `else if` one), since the passes over them recurse. An or-pattern in a `match` stands for at most 1000 patterns without `|`. An `import` reads only files under the main file's directory (§3.1). Control characters (C0, DEL, C1) and characters that reorder text (bidirectional marks, embeddings, overrides and isolates) in a spec or an input are escaped in messages and source excerpts (`\x1b`, `\u{202e}`), with the caret still under the right column; wide characters count as two columns there. Output files are written to a temporary file in the same directory that is renamed over the target, so a symbolic link in the output directory is replaced, not followed; a file named on the command line (`polypact fmt`, `polypact ir -o`) is changed where its link leads. Temporary directories are made exclusively, for the user alone.

Diagnostics always carry a source location. There is a human-oriented rendering (source line with carets) and a one-line form (`--short`). After a syntax error in a spec file the parser skips to the next declaration, so several errors are reported at once.

## 5. Core IR

```text
TypeIR      = the type table (elab::types::TypeTable as is)
TokenIR     = { name, literal, ty, convert }
LexerIR     = { byte_class[256], trans[state][class], accept[state] → token | skip }
ParserIR    = { productions, action[state][term], goto[state][nonterm], starts,
                items[state] (LR(0) kernel items, for the inspection API in §8 and error messages),
                error_states }
Production  = { id, lhs, rhs, action: ActionIR, result_ty, origin (which .polypact rule it came from) }
ActionIR    = the typed action (elab::texpr::TExpr), or lowered to A-normal form (§5.1)
```

**The backend IR** (`polypact::ir::Ir`, docs/IR.md) is this data as public Rust types, for backends added from outside (`polypact::plugin::Backend`, `polypact::cli::main_with`): types, terminals, productions with their actions (typed expressions with operators and built-ins by name), lexer DFAs, the tables of every configuration (also packed), syntax error message data and repair tables. `polypact ir` dumps it (S-expression or JSON). The built-in emitters do not read it yet; it is computed from the same data with the same shared functions, and `examples/backend-plugin` (a Python runtime that interprets it) passes the conformance tests.

The grammar IR (`grammar/mod.rs`) and the LR tables (`grammar/lalr.rs`, `grammar/ielr.rs`) are language-neutral.

Grammar IR essentials:
- Terminal numbers: 0 = EOF, 1 = `error`, 2.. = tokens in declaration order.
- `#[inline]` is expanded into all combinations. An action slot is `SlotSrc::Rhs(i)` or `SlotSrc::Inline(…)`, the latter being the result of the inlined alternative's action. The inlined `$loc` is computed from the part of the expanded right-hand side it covers.
- List sugar expands into a left-recursive helper symbol (a reversed linked list) plus a rule that freezes it. This keeps the stack shallow and preserves the persistence of `Env` (§8).
- **Evaluation order is left to right.** Calls that may fail (`parse_int`, externs) and `error` are always lifted into statements, so every language evaluates them in the same order and reports the same error.

### 5.1 The action IR

The aim is one lowering of actions, functions, guards and handlers for all targets. **State:** `lower` makes the action IR, `ir::verify` checks it, the interpreter runs it, and `emit` has what backends share to print it. All the built-in backends print it. The `Ir` for external backends keeps the typed expressions: a backend that walks a tree (`examples/backend-plugin`) is simpler with them, and nothing else depends on their form.

`ir::code` is in A-normal form: every operation takes variables and literals and gives its value a name, so the order of evaluation is the order of the statements, and nothing is left for a backend to decide.

- A **block** is a list of statements and an end. Statements: `Let` (the value of an operation), `Do` (an operation of type `()`), `Unpack` (take a value apart by a pattern that always matches), `Join` (run a branch, whose `Yield`s give values to variables, and go on), `Report`, `SetState`. Ends: `Yield`, `Again` (assign parameters and start the function again, for self tail calls), `Fail`, `If`, `Match`.
- **Failing** is explicit: only `Checked` operations (division, shifts, `parse_*`), externs, calls of functions that fail, and `Fail` stop an action. Where `int` has 63 bits (OCaml), `Arith` and `Wide` literals can fail too. All of these carry the location of the error. Operands never fail.
- **Patterns** stay nested. `p | q` is one arm with alternatives, unless the arm has a guard and the alternatives overlap: then a guard that fails for one must be tried for the other, so they are arms of their own. The last arm has no guard and needs no test. There are no decision trees: in the C grammar one switch on the head decides 182 of 217 matches.
- **Units**: no variable has type `()`, except parameters; functions and joins of type `()` yield nothing.
- `&&`, `||`, record updates, effects and handlers are lowered to simpler things. A clause of a handler is a function that returns the result, the new state or the pair, whichever changes (`Gives`). An inlined rule's action is part of the action around it. Productions with equal actions share a function; one that only passes a symbol's value on has none (`ProdAction::Pick`).
- `Flags` say what a function does, itself or in what it calls: fail, report, read and write states, use locations and externs, allocate, recurse.

`ir::verify` checks scopes, types, tail positions, that matches are exhaustive, that there are no useless forms (a variable without a use, a join without a branch), and that the flags are right. It runs on every lowering in debug builds and tests. The lowering does not inline functions or move code. It drops what is not used and cannot fail. That includes arithmetic: where `int` has 63 bits, an overflow in a value that nothing uses is no error.

`polypact ir --code` prints the IR:

```text
// production 1
action a0 "expr -> expr \"/\" NUM"(a: int = rhs 0, b: int = rhs 2) -> int   fails, loc
  t = div a, b
  yield t
```

**`emit`**, for backends:

- `Program` puts together what a backend reads: the lowered code, the facts about its types and the names.
- `nest` turns the IR back into expressions. An operation without an effect whose value is used once may be printed at its use, wherever that is. One with an effect only goes into a later statement of its block, and only if what is evaluated in between, in the target's order, has no effect. A `NestPolicy` says how many effects an expression may have (none: C, C++; one: OCaml; from left to right: the others), which operations take statements, whether `c ? a : b` exists (or only `&&` and `||`), whether an enum from the host may be none of its constructors (then the last arm of a match needs its test), and how deep expressions may get. `POLYPACT_NEST=0` puts every value in a variable, to tell a fault of `nest` from others.
- `flow` turns a function into structured statements: declarations, assignments, `if`, `switch`, blocks that a branch leaves early, `return`. A target with statements prints these one by one and decides nothing about control flow. The value of a function is returned where it is found, or, for the actions of C and C++, put in a variable at one place (`Exit`). What `nest` and `flow` left without a reader is removed, but not its effects. (A target whose expressions have matches and bindings, such as OCaml or Rust, reads the plan of `nest` and needs no `flow`.)
- `matching` splits a match into a switch on one value and the tests that are left, or into a chain of tests, with the parts of values that several arms test, to be named once.
- `moves` orders the assignments of an `Again`, with temporaries where they form a cycle.
- `names` claims all public names in one fixed order; a `Style` per target (`backend/<target>/style.rs`) says how they are spelled and what is reserved. Names that differ in the spec stay different: of two that come out the same (`new` and `new_`, `aB` and `a_b`), the later one gets a `_`. The backends already take the names of externs, features, levels and start rules from here, and use `field_names` for fields. `locals` gives the variables of a function their names: those of the spec where there is one.
- `header` has the first lines of every generated file: which spec it is from, and that the parts from polypact may be used without restriction. `line_header` and `block_header` make a comment of them.
- `ir::facts` has what backends ask about types: which are used, which the host sees, which hold strings or nodes, which contain themselves by value.

## 6. Mapping to target languages

### 6.1 Types

| polypact | Python (3.10+) | Go (1.21+) | C (C11) | Rust (2021) | OCaml (4.14+) | TypeScript (§6.11) | Java (21, §6.12) | C++ (C++17, §6.13) |
|---|---|---|---|---|---|---|---|---|
| `int` | `int` | `int64` | `int64_t` | `i64` | `int` (63-bit; `int64` with `--opt int=int64`) | `bigint` (64-bit) | `long` (`Long` as a type argument) | `int64_t` |
| `float` | `float` | `float64` | `double` | `f64` | `float` | `number` | `double` (`Double`) | `double` |
| `bool` | `bool` | `bool` | `bool` | `bool` | `bool` | `boolean` | `boolean` (`Boolean`) | `bool` |
| `string` | `str` | `string` | `calc_str`, `struct { const char *ptr; size_t len; }` (UTF-8, in the arena) | `&'a str` (in the arena) | `string` (UTF-8 bytes) | `string` | `String` | `std::string_view` (in the arena) |
| `List<T>` | **`FrozenList[T]`** (§6.2) | `[]T` | `struct { size_t len; T *items; }` (`CalcList_<t>`) | `&'a [T]` | `t list` | `readonly T[]` | `List<T>`, unmodifiable | `List<T>`: an immutable slice of an array in the arena (O(1) copies and tails) |
| `Map<K, V>` | `Map[K, V]` (§3.5) | `*Map[K, V]` | `<P>Map *` | `Map<'a, K, V>` | `(k, v) Pmap.t` | `PersistentMap<K, V>` | `Map<K, V>` (runtime class) | `Map<K, V>` (runtime class template) |
| `Option<T>` | `T \| None`; `Some[T] \| None` (`Some(value)`) when `T` is an option | `T` (nil) for variants and records, `*T` otherwise (`**T` for an option of an option of another type) | `T *` (NULL) for variants and records, `struct { bool has; T val; }` otherwise | `Option<T>` | `t option` | `T \| null`; `Some<T> \| null` (`{ some: T }`) when `T` is an option | `Optional<T>` (nested options work) | `std::optional<T>` |
| `(A, B)` | `tuple[A, B]` | `Tuple2[A, B]` (generic struct, `F0`, `F1`) | `struct { A f0; B f1; }` (`CalcTup2_<a>_<b>`) | `(A, B)` | `a * b` | `readonly [A, B]` | `Tuple2<A, B>` (generic record, `f0()`, `f1()`) | `std::tuple<A, B>` |
| `()` | `tuple[()]` | `struct{}` | `char` (always 0) | `()` | `unit` | `Unit` (`undefined`) | `Unit` (enum, `Unit.UNIT`) | `Unit` (`std::monostate`) |
| enum | `enum.Enum` | `type Binop int` + `const` (with `String()`) | `typedef enum` | `#[derive(Copy, Eq, ..)] enum` | `type binop = Add \| Sub` | union of string literals (`"Add" \| "Sub"`) | `enum` (constants in UPPER_SNAKE_CASE) | `enum class` |
| variant | base class + `@dataclass(frozen=True, slots=True)` per constructor | sealed interface + one struct per constructor (values are `*Ctor`) | pointer to `struct { tag; loc; union {...} u; }` | `struct Expr<'a>(&'a ExprNode<'a>)` (`Copy`) with `kind: ExprKind<'a>` and `loc` | `type expr = expr_kind node` (`{ kind; loc }`), `expr_kind` a variant (named fields: inline records) | union of readonly interfaces discriminated by `tag`, a constructor function each | `sealed interface` + one `record` per constructor nested in it (`Expr.Num`), with the location `loc` last | class `Expr` holding a pointer to a node in the arena: `std::variant` of one struct per constructor (`Expr::Binop`) and `loc` |
| record | `@dataclass(frozen=True, slots=True)` | `*struct` | pointer to `struct` | `struct Def<'a>(&'a DefData<'a>)` (`Copy`; derefs to the fields) | record type | readonly interface with `tag`, and a constructor function | `record` | `struct` (held by value) |
| `SyntaxError` | `SyntaxErrorInfo` | `*SyntaxError` (implements `error`) | `CalcSyntaxError *` | `ErrorValue<'a>` (a parse's own errors are `SyntaxError`s, which own their strings) | `syntax_error` | `SyntaxErrorInfo` | `SyntaxError` (record) | `ErrorValue` (likewise) |
| `loc` | `Loc` (NamedTuple) | `Loc` struct | `CalcLoc` struct | `Loc` (`Copy`) | `loc` (`{ start; end_ }`) | `Loc` class | `Loc` (record) | `Loc` struct |

Generated code for the constructor `Binop` (assuming the enum type is called `BinopKind`):

```python
# Python
@_dc.dataclass(frozen=True, slots=True)
class Binop(Expr):
    op: BinopKind
    lhs: Expr
    rhs: Expr
    loc: Loc = _dc.field(default=NO_LOC, compare=False, repr=False, kw_only=True)
```

```go
// Go
type Expr interface {
	tyTag() int
	Location() Loc
}

type Binop struct {
	Op  BinopKind
	Lhs Expr
	Rhs Expr
	L   Loc // automatic location (not compared by ToSexp)
}

func (*Binop) tyTag() int         { return 3 }
func (n *Binop) Location() Loc    { return n.L }
```

```c
/* C (grammar Calc: every public name starts with Calc / calc_ / CALC_) */
struct CalcExpr {
    CalcExprTag tag;            /* CALC_EXPR_NUM, CALC_EXPR_BINOP, ... */
    CalcLoc loc;
    union {
        struct { int64_t f0; } num;
        struct { CalcBinop op; CalcExpr *lhs; CalcExpr *rhs; } binop;
        /* ... */
    } u;
};
CalcExpr *calc_expr_binop(CalcArena *a, CalcLoc loc, CalcBinop op, CalcExpr *lhs, CalcExpr *rhs);
```

```rust
// Rust
#[derive(Clone, Copy)]
pub struct Expr<'a>(&'a ExprNode<'a>);  // Deref to ExprNode; equality ignores locations
pub struct ExprNode<'a> { pub kind: ExprKind<'a>, pub loc: Loc }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExprKind<'a> {
    Num(i64),
    Binop { op: Binop, lhs: Expr<'a>, rhs: Expr<'a> },
    If(Expr<'a>, Expr<'a>, Option<Expr<'a>>),
    // ...
}
```

```cpp
// C++ (in namespace calc)
class Expr {                            // a handle: copies share the immutable node (in an arena)
public:
    struct Num; struct Binop; struct If; /* ... */
    using Kind = std::variant<Num, Binop, If /* ... */>;
    Expr(Arena& a, Binop c, Loc loc = NO_LOC);  // one constructor per constructor struct
    const Kind& kind() const;           // std::visit(f, e.kind())
    Loc loc() const;
    template <class C> bool is() const; // e.is<Expr::Binop>(), e.as<Expr::Binop>().lhs, e.get_if<...>()
};
struct Expr::Binop { ::calc::Binop op; ::calc::Expr lhs; ::calc::Expr rhs; };
```

**Name clashes**: each language's reserved words and naming conventions (exported names are capitalized in Go, C needs prefixes, Rust has `type`, `fn`, ...) are handled by each emitter's namer, which appends `_` on a clash (Rust `fn` → `fn_`, C `main` → `main_`, a C type `Pos` → `CalcPos_` because the runtime defines `CalcPos`; in C++ a type `Token` → `Token_` because the runtime defines `Token`, and a constructor named like its type → `Pos::Pos_`). In Python, a clash appends `_` (e.g. if both a type `Binop` and a constructor `Binop` exist, the constructor class becomes `Binop_`). The names of the runtime that would often clash with a syntax tree have a prefix instead: `LrItem`, `StackElement`, `StackValue`.

### 6.2 Python `FrozenList`

Lists are neither tuples nor `list`; the runtime includes a **dedicated immutable list type**.

```python
class FrozenList(Sequence[T]):
    __slots__ = ("_items", "_off", "_hash")
    def __init__(self, items: Iterable[T] = ()) -> None: ...
    def __getitem__(self, i): ...          # slicing returns a FrozenList
    def __len__(self) -> int: ...
    def __iter__(self) -> Iterator[T]: ...
    def __eq__(self, other) -> bool: ...   # only equal to other FrozenLists (never to tuple or list)
    def __hash__(self) -> int: ...         # computed lazily and cached
    def __repr__(self) -> str: ...         # FrozenList([...])
    def __add__(self, other: "FrozenList[T]") -> "FrozenList[T]": ...
    def prepend(self, head: T) -> "FrozenList[T]": ...   # `head : self` in the spec
```

- Values remain hashable and immutable when nested in frozen dataclasses.
- Type hints distinguish it from `tuple`, so AST lists and tuples (`(A, B)` → `tuple[A, B]`) never mix.
- Internally a `tuple` and an offset (the elements are `_items[_off:]`); attribute assignment raises. As a `Sequence`, it also works with Python sequence patterns.
- A tail (`xs[k:]`) shares the tuple of its list, so matching `[x, ..rest]` down a list takes linear time.
- `list(X)` and friends are built as a reversed linked list of pairs during parsing and frozen once at the end (O(n), and safe for persistent `Env`s).
- `prepend` takes constant time: it makes a cell (`_FrozenCons`, a subclass; in the extension of `--cython`, another form of the same class) that shares the list. A stack or an accumulator built one element at a time takes linear time and memory. Length, iteration, first elements and tails walk the cells; the other methods make the tuple, once, and so does indexing after it has walked as many cells as the list has elements, so a loop over the indexes is linear.

#### Prepending in the other targets

In OCaml a list is made of cells, as here. In C++, Rust, Go and Java a list is a view of an array, so that a rest costs nothing, and `[x, ..xs]` uses the array of `xs` when it can:

- An array made by a prepend may have **room at its front**. A prepend to the newest list in such an array (the one that starts at the lowest element in use) puts the element right before it. Any other prepend copies the list. An element is written once and never again, so older lists do not change, and their public types say nothing about it (a Go slice has its length as its capacity, so `append` copies).
- A copy has room for twice as many elements as were prepended in a row to get the list, and at most for as many as the list has. So a stack or an accumulator takes amortized constant time per element, while the first prepend to any other list makes an array of just the right size. Lists of fewer than 8 elements are always copied to such an array, which costs less than keeping track of them. The parser's own lists (`list(X)`) are never made this way.
- How a list finds its array: in C++ and Rust the **arena** remembers the last 8 lists made by prepends, by their start address (forgotten by `reset`); in Go a table like it belongs to whichever goroutine is prepending (a `sync.Pool`, so a goroutine that moves to another thread may copy once); in Java the list is an object of its own (`TyStack`) with the array and its lowest element in use, which is claimed atomically, since threads may share a list.
- What remains linear is an element put on a list whose front is taken: after a pop, or in place of the top (`[f(x), ..rest]`). A deep stack that is used like that should be a chain of the spec's own (`type Scopes = NoScope | InScope(Scope, Scopes)`), which is what `examples/c/c.polypact` has for its scopes.

In TypeScript the user sees arrays, which cannot share elements. There the list types that **cannot reach the user** (they are not part of the value of a rule or a token, of a diagnostic, or of an extern's signature) are linked lists (`$List<T>`, cells with their length): a prepend, a rest, the first element and the length take constant time. The other list types are arrays, for which `[x, ..xs]` and a rest are copies, except the rest of a list that a loop only walks (§3.5: it counts instead). The type is what decides: a `List<string>` in a check is an array if some rule has one in its value.

### 6.3 Python output

`polypact build calc.polypact --target python -o out/` writes a single file `out/calc.py`. It has no dependencies, runs on Python 3.10+, and **passes `mypy --strict`**.

| Public name | Purpose |
|---|---|
| `parse_<start>(text[, externs], *, max_errors=100, max_depth=1000, ...)` | Parse the whole input; raises `ParseError` if it has errors (§7.5). The other options, where the spec has a use for them: `features`, `levels`, `reports`, `glr_limit` |
| `parse_<start>_tokens(tokens[, externs])` | Parse a token sequence produced by an external lexer |
| `ParseError` | `errors: FrozenList[SyntaxErrorInfo]`, `diagnostics: FrozenList[Report]` (§3.5, `#[check]`), `value` and `has_value` (§7.5); `loc`, `message`, `expected` and `found` are those of the first error |
| `check_<start>(value[, externs][, *, levels])` | Only for a start rule with `#[check]`: its reports on a value (§3.5) |
| `Level`, `Report`, `DiagnosticInfo` | `Level.NONE` / `WARNING` / `ERROR`; `Report(level, diagnostic, message, loc)` (`diagnostic` is None without one) |
| `Levels`, `DIAGNOSTICS`, `diagnostic_info(d)` | With `diagnostic` declarations: the levels (fields `Level \| None`, `set(name_or_code, level) -> bool`), passed as `levels=` to the parse functions; the table; a value's `DiagnosticInfo(code, name)` (`code` is None without one) |
| `SyntaxErrorInfo` | One error: `loc`, `message`, `expected`, `found`. Also the value of `error` in actions |
| `tokenize(text[, externs])` | Split the input into tokens with the generated lexer |
| `start_<start>([externs])` | Entry point of the checkpoint API (§8) |
| `to_sexp(value)` | Canonical S-expression (for cross-language tests) |
| `TokenKind` | `IntEnum` of terminals (`EOF`, `ERROR`, `NUM`, `PLUS`, `LET`, ...) |
| types | enum → `Enum`; variant → base class + one frozen dataclass per constructor; record → frozen dataclass |
| `Externs` | `Protocol` for the `extern` declarations (only if there are any; `externs` is then required) |
| `ParseError` | Has `loc`, `message`, `expected`, `found`; `ParseError.of(info)` / `.info` convert to and from `SyntaxErrorInfo` |
| `ActionError(message)` | Raised by extern implementations to report an error at the current rule (or token) |
| `Pos`, `Loc`, `FrozenList`, `Token`, `Env`, `StackElement`, `LrItem`, `Checkpoint` and its cases | Runtime |

- Every variant constructor automatically gets a `loc` field (keyword-only, excluded from comparison and repr). If the constructor already has its own `loc: loc` field, none is added; if it has a `loc` field of another type, the automatic one is `loc_`.
- Pact functions recurse as deep as the values they walk (not along lists, where self tail calls are `while True:` loops, §3.5), so actions and `#[check]` call them through `_deep`, which raises the recursion limit to 200000 while they run.
- Actions and functions are printed from the lowered code by way of `emit` (§5.1): `body.rs` has expressions and statements, for the module and for the extension module below, and `types.rs` annotations, constructors and descriptors for `to_sexp`. Productions with the same action share its function. An extern (or a function that calls one) in the action of an inlined rule is called by way of `_located`, which gives its errors the location of that rule.
- `match` is compiled to tag tests and bindings. A constructor's class has a private attribute `_ctor_`, the class itself, which `match` compares (`_k is Num`): faster than `isinstance`, and a subclass, which inherits it, still matches. The value matched is annotated `Any`, because `typing.cast` is a call; the variables it binds have their types. What several arms test (the class, a list's length and first element) is computed once. Python's `match` statement is not used because it cannot tell `Some(x)` from `None` in `T | None`.
- `Option<Option<T>>` is `Some[T | None] | None`: an option whose content can be `None` is wrapped in `Some`, a small generic frozen dataclass (`some.py`), and all others are the value itself. `map_get` on a `Map<K, Option<V>>` gives such an option (`_map_some`). The class is in the module, and its name reserved, only if the spec has such a type, so that others can call a type of their own `Some`. (It is invariant: mypy refuses a covariant type variable in a dataclass for Python 3.13, whose `__replace__` takes the field.)
- A `str` can hold surrogates, which UTF-8 cannot encode: undecodable bytes of a file read with `errors="surrogateescape"`. The lexer matches one as U+FFFD (one character in offsets and columns), so it is accepted in a string literal or a comment and is an unexpected character elsewhere, and the text of tokens keeps the surrogate itself (messages show it as `\udcff`).
- A token whose `kind` is none of the grammar's (from a lexer of the user's own) is an error, `unknown token kind 99`, as if the lexer had reported it (`_known`). No row of the tables has an entry for it, so it is looked for only when there is no action.
- The runtime lives in `src/backend/python/runtime.py` and is embedded verbatim.
- The tables are ints of 8, 16 or 32 bits in the layout of §6.7, compressed (base64 of a zlib stream, which the module decodes into `array`s with the standard library); strings in them are indexes into one tuple. This keeps the file small (the C grammar's parser is 0.9 MB) and the import fast. With features, the shared rows, each configuration's tables and the lexer are loaded when first used; the rows of a state are made when a parse first comes to it.

#### A plain module: `--opt style=plain`

For compilers of a statically typed subset of Python (mypyc, Snakehead), which refuse or slow down what the usual module does to be fast in the interpreter. `plain.rs` writes it, with a runtime of its own, `plain.py` (640 lines, of which a module gets those that its spec needs, as in `runtime.py`): the lexer, the parsing loop and the message of the first error, all over plain lists of `int`. The functions that both runtimes have (`_int_of_string`, `_int_div`, `_py_repr`, ...) are taken from `runtime.py` by name.

- **Values on the stack** are in a dataclass for each type, `V_list_Expr(Value)`; an action takes a list of them and returns one. `_p_get_list_Expr` takes the value out and checks the class.
- **Types and actions** are printed by the same `types.rs` and `body.rs`; where `Cx::plain` is set, the printer writes for each step into a value what a type checker can follow, as it does for Cython: a function that checks the class (`_p_as_Num(e)._0`) or that an option is not None (`_p_some_opt_int`), so nothing depends on how far a type checker narrows types. Only the helpers that the code needs are written.
- **Lists** are `list`s, and those under construction are the lists themselves, as only one stack entry has them. So are the lists of rules that add to their own, `[x, ..xs]` or `xs ++ ys` with `xs` of the same rule (`body::growing`): in front, the list on the stack is backwards, and whoever takes it from there turns it, which `reverse(xs)` cancels. A list that a loop only walks (`Param::walked`) stays, and an index moves, and a comprehension appends to its result. Any other rest of a list, or `[x, ..xs]`, is a copy, so a `fn` that uses these for a whole list takes quadratic time; a list with shared tails, like `FrozenList`, would avoid it, but it would be no `list` for the user.
- **Maps** have a class for each type, `Map_str_int`, as Snakehead takes neither every use of a generic class nor `Generic` beside a type of the spec with that name (the C grammar has one). The versions of a map are around one dict as in `runtime.py`, but without `Any` or a sentinel.
- **Features and effects.** With either, the tables are in a compact form, since the C grammar has 9,200 rows of actions in ten configurations: a `_Tables` for each configuration with the numbers of shared rows; a row has its most frequent reduction left out, whose terminals are in a shared set, so nothing is reduced that the full row would not; and a row of the lexer is a dict beside its most frequent target. This is a third of the size (1.6 MB for the C grammar) at a small cost for each token, so other specs have the full rows.
- **States and guards.** Actions get a `_Host` with the externs and the `States`, a dataclass with a field for each handler. The guards of a token are tried as in the usual module (§3.6), also the reductions before them and what an error message says then.
- **`#[check]`** runs after the parse, with a `_Reporter`. The index of a diagnostic is found with `isinstance`, as a dict with classes as keys is no plain Python.
- **Left out**, to keep it small: everything after the first error, the checkpoint API, `to_sexp`, the search for another configuration that accepts the text, and with an error message from `polypact build` options in options, GLR, lexical contexts, named skips and locales. The lexer notes where long scans were in vain (§6.7) in a function of its own, `_match`, so that the usual scan stays as short as it is.
- mypyc compiles it. For 57,000 tokens of calc, parsing takes 0.24 s with the usual module, 0.38 s with the plain one and 0.19 s with that compiled by mypyc.
- The cross tests run it on all inputs of the specs that it supports (43 of the repository's) and compare the value or the first error and the tokens with the interpreter's; each module passes `mypy --strict`, and has no `Any`, `cast`, `getattr`, `__new__` or `frozen`.
- Tried by hand with Snakehead: its executable of the module for the C grammar parses 1.2 MB of preprocessed C (395,000 tokens) in 0.7 s, CPython the same module in 6.4 s and the usual one in 3.8 s.

#### Compiled with Cython

`polypact build calc.polypact --target python --cython -o out/` also writes `out/_polypact_calc.pyx`, an extension module for this grammar (`_polypact_<module>`, one per parser). Built in the same directory, `calc.py` uses it; nothing else changes:

```sh
polypact build c.polypact --target python --cython -o pkg/
cythonize -i pkg/_polypact_c.pyx      # or cythonize() in setup.py; needs a C compiler
```

- **The `.py` is the same** with or without `--cython`, and still runs and type-checks without Cython: its AST classes are the frozen dataclasses of §6.3, which is what a type checker sees. At import it looks for the extension in its own package (or at top level for a top-level module) and hands it its globals (`attach(globals())`); the extension then puts its own classes in place of the dataclasses. An extension built from another version or grammar (`ABI`, a fingerprint of the runtime and the generated source) is ignored with a `RuntimeWarning`; `POLYPACT_NO_SPEEDUPS=1` in the environment turns it off. An extension serves one loaded copy of its module: a second copy under another name runs as plain Python.
- **Nodes** are `cdef class`es with one C field per constructor or record field, read through member descriptors. Allocating and filling one is a few stores, where the dataclass needs `object.__new__` and a call for each slot. Their API is that of the dataclasses: constructor signature, keyword-only `loc`, errors for wrong arguments and for assignment, `==` and `hash` without `loc`, `repr`, `__match_args__`, `isinstance` on the base class of a variant, `copy`, `pickle` (both ways between compiled and plain modules), `dataclasses.fields` / `replace` / `asdict` / `is_dataclass`.
- **Locations.** The compiled `Loc` is one object of 48 bytes, where the named tuples `Loc` and `Pos` and their integers take about 200; it makes a `Pos` when `start` or `end` is read. Most nodes have a location, so on 580 KiB of C this took the AST from 43 to 16 MiB and the parse from 0.15 s to 0.11 s. It unpacks, compares, hashes, copies and pickles as the named tuple does, but is not an instance of `tuple`, and a line, a column or an offset has to be an integer (the offset of 64 bits, the others of 32). Actions share one empty list.
- **What differs from the dataclasses:** error messages that the interpreter writes name the class `calc.Num` instead of `Num`; the class has one more base (`Node`) in its `__mro__`; `X.__init__` is a slot wrapper, and `X.__annotations__` may be missing (`inspect.get_annotations(X)` works); `X.__new__(X)` without `__init__` gives fields that are None, not unset; a subclass that is itself `@dataclass(frozen=True)` does not work, a plain subclass does; pickles of protocols 0 and 1 written by the plain module cannot be loaded by the compiled one; `gc.get_objects()` and `gc.get_referrers()` do not show untracked nodes; an extern that returns a value of the wrong type can raise `TypeError` where the plain module would carry the value on.
- **Actions.** Most actions only pick, build a node, a tuple or a list, or make a `Some`; these are bytecode in a table that one C loop runs (`ty_run`), so they add no C code. The others (20 of the C grammar's, 41 of the C++ grammar's) and all Pact functions become Cython functions, written by the printer that writes the Python ones (`body.rs`; it has a flag for the dialect). A test that Pact's types make needless is not in the lowered code, but an extern can return anything, so reading a field, an element or the rest of a list checks the class and the length (`TypeError`), and nothing is read out of bounds. Compiled functions keep the plain module's semantics (integers, errors, order of evaluation). They recurse on the C stack only 400 deep (the rounds of a self tail loop count as one call); below that the Python version of the function takes over, so deep values do not overflow it. On an input that spends its time in functions, compiling them makes the parse 1.6 to 1.9 times as fast as calling the Python ones.
- **The lexer and the loop.** The lexer reads the input through a C pointer and a flat transition table indexed by `(state << 8) | byte`. The parser keeps its states in a C array, looks actions and gotos up in dense `int` tables, and reads token kind, value and location from the lexer without building `Token`s. A `Loc` is made only when a node, an action or an error needs it. `tokenize`, the lexer behind `parse_*`, the loop up to the first error (`_fast`), are compiled; error recovery and the rest of the checkpoint API are the plain module's Python. The GLR parser uses the compiled lexer, nodes, actions and functions.
- **Garbage collection.** CPython's collector visits every tracked container again and again while a parse allocates, which took half of the time with the C grammar. The values a parse builds are immutable and built bottom-up, so only an object from an extern can close a reference cycle. The compiled code therefore untracks each value an action built (`ty_settle`) if it consists only of types that cannot hold what an extern returned (computed from the types, `Cx::open`), and everything below it is a plain value or untracked by the same rule; objects made by externs, and all that refers to them, stay tracked. The plain Python parser cannot do this (there is no Python API for it) and does not touch the collector's settings, which belong to the caller; a caller who parses large inputs can use `gc.disable()` or `gc.freeze()` around the call.
- **Build cost** (Cython and gcc, one core; Python 3.13): calc 10 s and 256 MB of memory for 31k lines of C, the C++17 grammar 26 s and 370 MB for 77k. The extensions are 1.7 and 4.4 MB. The C grammar, with its 190 functions of semantic checks, takes 121 s and 1 GB for 174k lines, and its extension is 15 MB; most of that is debug information, which Python's own compiler flags ask for: with `-g0`, gcc takes 70 s instead of 97 and 570 MB instead of 950, and the extension is 3.4 MB. Compiling the generated `.py` itself instead is not practical for large grammars: every class, action and table entry becomes C, 360k lines for the C grammar, which gcc does not compile within ten minutes.
- Tested by `cargo test --test python` and `cargo test --test cross` (§10), when `python3 -m Cython.Build.Cythonize`, setuptools and `cc` are available.

### 6.4 Go output

`polypact build calc.polypact --target go -o out/calc` writes a single file `out/calc/calc.go`: `package calc`, standard library only, Go 1.21+ (generics). The output passes `go vet`; when `gofmt` is on the `PATH` the CLI also formats it.

| Public name | Purpose |
|---|---|
| `Parse<Start>(text[, x], opts *ParseOptions) (T, error)` | Parse the whole input (§7.5); the error is a `*ParseError`, and beside it there may be a value |
| `Parse<Start>Tokens(tokens []Token[, x], opts *ParseOptions) (T, error)` | Parse a token sequence produced by an external lexer |
| `ParseOptions` | `MaxErrors`, `MaxDepth`, `Features`, `Levels`, `GlrLimit`, `Reports *[]Report`; `nil` and zero fields are the defaults |
| `ParseError` | `Errors []*SyntaxError`, `Diagnostics []Report`, `HasValue`; `Unwrap() []error` for `errors.As` |
| `Check<Start>([x, ]value[, levels]) []Report` | Only with `#[check]` (§3.5) |
| `Level`, `Report`, `DiagnosticInfo` | `LevelDefault` (in `Levels`: keep the check's level), `LevelNone`, `LevelWarning`, `LevelError`; `Report{Level, Diagnostic any, Message, Loc}` (`Diagnostic` is nil without one) |
| `Levels`, `Diagnostics`, `DiagnosticInfoOf(d)` | With `diagnostic` declarations: the levels (a field per diagnostic, `Set(nameOrCode, level) bool`), an option of the parse functions, and an argument `*Levels` (nil: the check's levels) of `Check<Start>`; the table; a value's `DiagnosticInfo{Code, Name}` (`Code` is "" without one) |
| `Tokenize(text[, x]) []Token` | Run the generated lexer; the last token is EOF |
| `Start<Start>([x]) *InputNeeded` | Entry point of the checkpoint API (§8) |
| `ToSexp(v any) string` | Canonical S-expression, identical to the Python backend's `to_sexp` |
| `TokEOF`, `TokERROR`, `TokNUM`, `TokPLUS`, ... | Terminal numbers (`Token.Kind`) |
| `Externs` | Interface of the `extern` declarations (methods are capitalized: `hex` → `Hex`). An implementation may panic with `*ActionError` to report an error at the current rule |
| `Pos`, `Loc`, `Token`, `SyntaxError`, `Env`, `StackElement`, `LrItem`, `Checkpoint` and its cases | Runtime |

- Naming: type and constructor names keep their spelling; on a clash the later name gets `_` (calc's constructor `Binop` becomes `Binop_`, as in Python). Record fields and constructor labels are CamelCase; positional arguments are `F0`, `F1`, ...
- Every constructor struct has `Location() Loc`. It returns the automatic field `L` (`NoLoc` if it was left zero, as by an extern that builds a node), or the user's own `loc : loc` field when there is one.
- **Actions** are printed by `backend/go/body.rs` from the statements of `flow` (§5.1). Calls stay in expressions, also those that can fail, as Go evaluates calls from left to right; `if` and `match` are statements, since Go has no conditional expressions. A match is a `switch` on the type or value (`switch n_ := e.(type)`), or tests in an `if` (`if n_, ok := e.(*Num); ok`). Where Go would compute with constants itself, and refuse an overflow, a function of the runtime does it (`tyIntAdd`).
- An error that an extern reports is at the rule reduced, which the runtime knows; in an inlined rule the call goes through `tyExternAt`, which gives it the location.
- A token whose `Kind` is none of the grammar (from a lexer of the user's own) is an error, `unknown token kind 99`, as if the lexer had reported it: the tables have no entries for such a kind.
- Action errors and failing conversions panic with an internal error value that the runtime recovers. User code never sees the panic: it becomes a `SyntaxError` and enters recovery exactly as in Python.
- Lists are slices and are treated as immutable: `++` copies, and so does `[x, ..xs]` unless there is room in front of `xs` (§6.2).
- The tables are slices of the narrowest unsigned types that fit, in the layout shared with C, C++ and Rust (§6.7).
- The runtime lives in `src/backend/go/runtime.go` and is embedded verbatim. All internal names start with `ty`, so they cannot clash with generated names.
- Messages are byte-identical to Python's, including the shared Python-`repr`-style quoting in lexer and `parse_int` messages (only ASCII control characters are escaped, in every language) and Python's float formatting in `ToSexp`.
- A start rule whose function names would clash with the runtime (`pos` → `StartPos`) gets `_` (`ParsePos_`, `StartPos_`).

### 6.5 Rust output

`polypact build calc.polypact --target rust -o out/` writes a single module file `out/calc.rs` (use it with `mod calc;`). No external crates; it compiles with `-D warnings`.

There is one set of types and one API. The parser builds its values in an `Arena` that the caller owns and lends to it; values are `Copy` handles and references into that arena. A value that has to live longer goes in an `Owned`, which has an arena of its own.

```rust
let arena = calc::Arena::new();
let prog = calc::parse_program(&arena, &text)?;        // Program<'_>: borrows the arena, not the text
let kept = calc::to_owned(prog.defs[3]);               // Owned<Def<'static>>: a deep copy
let all: calc::Owned<calc::Program<'static>> =
    calc::Owned::try_new(|a| calc::parse_program(a, &text))?;  // parsed into its own arena: no copy
let main = all.map::<calc::Expr>(|p| p.main);          // a part, which shares the arena
```

#### The arena

```rust
pub struct Arena;                      // a bump allocator: chunks of 64 KiB, doubling
impl Arena {
    pub fn new() -> Arena;
    pub fn reset(&mut self);           // free everything, keep the largest chunk for reuse
    pub fn allocated_bytes(&self) -> usize;
    pub fn alloc<T: Copy>(&self, v: T) -> &T;           // also alloc_slice, alloc_slice_with, alloc_str
}
```

- Every value has the arena's lifetime `'a`, so the borrow checker keeps it from outliving the arena, and `reset(&mut self)` is only possible when no value borrows from it any more.
- **One arena can hold several parses** (of the same input or of others): parse a batch of files into one arena and free them together, or `reset` between files to reuse the memory (a server, an editor re-parsing on each keystroke).
- Only `Copy` values go in (`alloc<T: Copy>`), which is what guarantees that nothing needs `Drop`.
- **The text is copied into the arena** at the start of a parse, and strings (`&'a str`) are slices of that copy or strings that an action made. So the input may be dropped at once, and a parse in `Owned::try_new` needs nothing from outside. The copy costs little: 0.14 ms of the 92 ms that parsing and checking 905 KiB of C take (0.15 %).

#### Types

| Spec type | Rust |
|---|---|
| `string` | `&'a str` |
| `List<T>` | `&'a [T]` |
| `Map<K, V>` | `Map<'a, K, V>`: a persistent AVL tree in the arena (§3.5) |
| variant | `struct Expr<'a>(&'a ExprNode<'a>)` (`Copy`, `Deref` to `ExprNode { kind, loc }`), `ExprKind<'a>`; `Expr::new(&arena, kind, loc)` |
| record | `struct Def<'a>(&'a DefData<'a>)`; `Def::new(&arena, DefData { .. })` |
| enum | `enum Binop` (`Copy`) |
| `SyntaxError` | `ErrorValue<'a>`, the error as a value in the arena (`ErrorValue::new(&arena, &error)`, `to_error()`) |
| `int`, `float`, `bool`, `loc`, `()`, options, tuples | as in §6.1 |

`ExprKind` and `DefData` take the lifetime only when one of their fields does; a handle always does (`Expr<'a>`). Pattern matching is by value: `match e.kind { ExprKind::Binop { op, lhs, rhs } => ..., ExprKind::Num(n) => ... }` (fields are `Copy`). Equality of handles ignores locations.

#### Owned values

`Owned<T>` is a value and the arena it is in, behind an `Arc`. `T` names the type at `'static` (`Owned<Expr<'static>>`), and `get()` gives it at the lifetime of the borrow.

| | |
|---|---|
| `to_owned(v) -> Owned<..>` | A deep copy of any value, strings included, in a new arena that starts small. (A function: the name of the trait's method `ToOwned::to_owned` is taken) |
| `Owned::new(\|a\| ...)`, `Owned::try_new(\|a\| ...)` | Makes the value in the new arena; the closure may parse there. Nothing is copied |
| `Owned::new_parsed(\|a\| parse_x(a, ...))` | The same for all that a parse gives: the `Parsed` with its value and each report's diagnostic as `Owned`s of one arena |
| `o.get()` | The value, borrowed from `o` |
| `o.map::<U>(\|v\| v.main)` | A part of the value (or a new value made of references into it), which shares the arena. The closure gets a `Borrowed<'a, T>`, which derefs to the value |

- It is `Clone` (a reference count), `Send` and `Sync`, and has `Debug`, `PartialEq` and `to_sexp`. It has no `Deref`: a reference to a `T` at `'static` would let its parts out of the borrow.
- The arena is freed with the last clone or part. So a small part keeps the whole arena: `to_owned(o.get().defs[3])` when that matters.
- **Why it is sound.** The closures are higher-ranked in the arena's lifetime, so what they return can refer to nothing but that arena and `'static` data, and nothing of the arena can leave them. `get()` shortens the lifetime, which is only right for covariant types: `Family`, the `unsafe` trait that names a type at each lifetime, has a method `shorten` whose body is the value itself, so the compiler checks it for every generated type. Only the generated code implements `Family`. The value is in a `MaybeUninit`, since references that are passed around must be valid until the function returns, also in the one that frees the arena. Miri runs the API tests without an error (by hand: tests/rust/calc_api.rs says how).

#### Public API

| Public name | Purpose |
|---|---|
| `parse_<start><'a>(arena: &'a Arena, text: &str[, x]) -> Parsed<T<'a>, D>` | Parse the whole input (§7.5) |
| `ParseOptions { max_errors, max_depth, features, levels, glr_limit }` | `Default`; has the parse functions as methods: `options.parse_<start>(arena, text[, x])` |
| `parse_<start>_tokens(arena, tokens: Vec<Token<'a>>, ...)` | From the tokens of an external lexer (each token's value must have its terminal's type: checked, panics otherwise) |
| `tokenize(arena, text[, x]) -> Vec<Token<'a>>` | The generated lexer: `Token { kind, value: StackValue<'a>, loc, text: &'a str }` |
| `check_<start>(arena, value: T<'a>[, x][, &levels]) -> Vec<Report<D>>` | Only with `#[check]` (§3.5) |
| `start_<start>(arena[, x][, features]) -> Checkpoint<'a>` | Entry point of the checkpoint API (§8) |
| `SyntaxError` | `loc`, `message: String`, `expected: Vec<String>`, `found: String`: independent of the arena |
| `Parsed<T, D = ()>` | `value: Option<T>`, `errors: Vec<SyntaxError>`, `diagnostics: Vec<Report<D>>` (`D` is `Diagnostic<'a>` in a spec that declares some), `ok()`, `into_result() -> Result<T, ParseError>` |
| `ParseError` | `errors`, `diagnostics` (`Vec<Report<DiagnosticInfo>>`): independent of the arena |
| `Level`, `Report<D>`, `DiagnosticInfo` | `Level::None` / `Warning` / `Error`; `Report { level, diagnostic: Option<D>, message, loc }`: the diagnostic borrows from the arena, the rest does not |
| `Levels`, `DIAGNOSTICS`, `Diagnostic::info()` | With `diagnostic` declarations: the levels (fields `Option<Level>`, `Default`, `set(name_or_code, level) -> bool`), an option of the parse functions, and an argument `&Levels` of `check_<start>`; the table; `d.index()`, `d.info()`, `d.code()` ("" without one), `d.name()` |
| `to_sexp(&v)` | Canonical S-expression |
| `TOK_EOF`, `TOK_NUM`, ... | Terminal numbers (`Token::kind`) |
| `Externs` | Trait of the `extern` declarations: `fn f<'a>(&self, arena: &'a Arena, a0: &'a str, ...) -> Result<T<'a>, String>` (an `Err` is reported at the current rule); what it makes goes in `arena`. The parse functions borrow it for the call (`&dyn Externs`), and `start_<start>` for as long as the arena |
| `StackValue<'a>`, `ArenaValue<'a>` | A value on the stack (`StackElement::value`, `Checkpoint::Accepted`): `v.get::<Program>() -> Option<_>`, checked: `ArenaValue` (an `unsafe` trait, implemented for every type) names the type at `'static`, whose `TypeId` the value carries |

- **Actions** are functions `ty_a<n>` and `ty_fn_<name>`. Every value is `Copy`, so a variable is used without a clone, the tail of `[x, ..rest]` is a subslice (`&xs[1..]`; `[x, ..xs]`: §6.2), and what an action builds goes in the arena. They are printed from the lowered code (§5.1, `rust/body.rs`): a `match` keeps its patterns, which go through the handles (`Expr(&ExprNode { kind: ExprKind::Num(n), .. })`; if only constructors of one value are looked at, the match is on its `kind`), operands are evaluated from left to right, and `?` propagates errors. A function that cannot fail returns its value, others a `TyResult`; a function takes the location, the context and the reporter only if it needs them.
- **Tokens are made one at a time**, as the parser asks for them. So the conversion of a token after the last error that `max_errors` lets the parser look for does not run (externs are pure, §3.1), as in C and C++.
- **The stack.** `StackValue<'a>` is two words of data plus a type tag (a `fn() -> TypeId` of the value's `'static` twin): a value of up to 16 bytes (an `i64`, a handle, a slice, a `&str`) is kept inline, a larger one is put in the arena. The generated actions read it unchecked (`ty_get::<T>`, checked under `debug_assertions`; the cross tests build with them); the public `get` checks the tag, and tokens from outside (`*_tokens`, `offer`) are checked against their terminal's type.
- **Lists of EBNF expansions** (`list(x)`, `separated_list`) are built as a linked list in the arena (one cell per element) and frozen into an `&'a [T]` with one allocation.
- **The checkpoint API** (§8): `start_<start>(&arena)` returns `Checkpoint<'a>`, `offer` takes a `Token<'a>` (from `tokenize`), and `Accepted { value }` / `StackElement::value` are `StackValue<'a>`. The persistent stack is an `Rc` linked list of frames whose values live in the arena, so a saved checkpoint stays usable (as long as the arena) and resuming it twice builds two values side by side in the arena.
- The tables use the layout of §6.7, as byte strings, which compile much faster than arrays of numbers. Their types (`TyActBase`, `TyLexTrans`, ...) are aliases of `TyNums<W>` and `TyCells<W>` before the runtime.
- Variants are a wrapper struct plus a `…Kind` enum whose variants are named after the constructors, so they need no renaming. A type of the spec with the name of a runtime type gets a `_` (`LrItem_`, `Map_`, `Owned_`).
- At first there were two sets of types, `Rc` nodes with `String`s and those of a module `arena`, with a copy between them (the *owned tier* and the *arena tier* in the measurements of §6.7 from that time).

### 6.6 C output

`polypact build calc.polypact --target c -o out/` writes `out/calc.h` and `out/calc.c`: C11, the standard library only, clean with `gcc`/`clang -std=c11 -Wall -Wextra -Werror -pedantic`. All public names start with a prefix derived from the grammar name (`Calc`, `calc_`, `CALC_`); internal ones are `static` and start with `ty`.

| Public name | Purpose |
|---|---|
| `calc_arena_new()` / `calc_arena_free(a)` | Every value, string, token and parser state lives in an arena and is freed with it |
| `calc_arena_reset(a)` | Empties the arena and keeps its largest chunk for the next parse |
| `calc_str`, `calc_str_of(s)`, `calc_str_eq(a, b)`, `calc_arena_strdup(a, s)`, `calc_arena_strndup(a, s, n)` | A string; one from a C string, without a copy; equality; copies in the arena |
| `bool calc_parse_<start>(a, text, len[, x], const CalcParseOptions *opts, T *value, CalcParseError *err)` | Parse the whole input; true if there are neither syntax errors nor error-level reports. `opts` (NULL: the defaults), `value` and `err` may be NULL |
| `calc_parse_<start>_tokens(a, tokens[, x], opts, value, err)` | Parse a token sequence produced by an external lexer |
| `CalcParseOptions` | Zero-initialized: the defaults. `max_errors` (0: 100), `max_depth` (0: 1000), `features`, `levels`, and with `#[glr]` `glr_limit` (0: 200) |
| `CalcParseError`, `calc_parse_error_string(a, &err)` | `errors` (`CalcErrors`), `diagnostics` (`CalcReports`), `has_value`: `*value` is set, with errors beside it if recovery (§7.2) or a repair gave a value; the first error and the number of the others |
| `CalcReports calc_check_<start>(a, value[, x][, levels])` | Only with `#[check]` (§3.5) |
| `CalcLevel`, `CalcReport`, `CalcDiagnosticInfo` | `CALC_LEVEL_DEFAULT` (in `CalcLevels`: keep the check's level), `CALC_LEVEL_NONE`, `_WARNING`, `_ERROR`, `calc_level_name`; `CalcReport { level, diagnostic, message, loc }` (`diagnostic` points to a `CalcDiagnostic`, NULL without one) |
| `CalcLevels`, `calc_diagnostics`, `calc_diagnostic_info(d)` | With `diagnostic` declarations: the levels (zero-initialized: the check's levels; `calc_levels_set(&l, name_or_code, level)`), passed in the options, and to `calc_check_<start>` as `const CalcLevels *` (NULL allowed); the table; a value's entry (`code` is "" without one) |
| `CalcTokens calc_tokenize(a, text, len[, x])` | Run the generated lexer |
| `CalcCheckpoint calc_start_<start>(a[, x])`, `calc_offer`, `calc_resume` | Checkpoint API (§8): a struct with a `kind` (`CALC_INPUT_NEEDED`, ...) and an immutable `env` |
| `calc_env_*` | Inspection: `expected_tokens`, `acceptable`, `top`, `pop`, `stack`, `items`, `errors`, `lookahead` |
| `calc_sexp_<type>(a, v)`, `calc_sexp_start_<start>(a, v)`, `calc_sexp_syntax_error(a, e)` | Canonical S-expressions |
| `calc_<type>_<ctor>(a, loc, ...)`, `calc_<record>_new(a, ...)` | Constructors (for externs and tests) |
| `CALC_TOK_*` | Terminal numbers (`CalcToken.kind`) |
| `CalcExterns` | A struct of function pointers plus `void *ctx`. Each function receives `ctx` and the arena, writes its result to `*out` and returns NULL, or returns an error message (a C string) reported at the current rule |

- Semantic values on the stack are `void *` pointing to a value in the arena (`*(T *)value`), so the runtime is untyped; the generated actions and helpers (`ty_cons_<t>`, `ty_freeze_<t>`, ...) are typed. A list under construction (`list(x)`) is the exception: the pointer is its last cell.
- **What the arena promises.** Everything a function returns lives until `calc_arena_free` or `calc_arena_reset` (under AddressSanitizer, the memory that a reset keeps is poisoned until it is allocated again, so that a use of an earlier value is reported): strings are copies, and nothing points into the input, which may be freed as soon as a function returns. `calc_arena_alloc` gives zeroed memory aligned for any type. The generated code uses an internal allocator (`ty_alloc`) whose memory is not zeroed and has the 8-byte alignment that the generated types need, and takes strings, without alignment, from the other end of the chunk. Chunks double from 64 KiB to 4 MiB; something large gets a chunk of its own. A size that overflows, or an allocation that fails, aborts, here and in the memory of the parser's own that is not in the arena.
- **Strings have a length** (`calc_str`), so a NUL character in the input, a token or a string is one like any other, as in the other targets. (Before, they were `const char *`, and a NUL in the input was a lexical error.) `ptr[len]` is a NUL in every string that the generated code makes, so that `printf("%s", s.ptr)` works; the generated code does not rely on it, since a string from an extern need not have one. `{0}` is an empty string. Everything that is a `string` in the spec has this type: values, tokens' texts, and also the members of `SyntaxError` and the message of a report, which can hold text of the input and are strings in actions. Two things stay C strings. What is made to be printed (`calc_error_string`, `calc_loc_string`, `calc_item_string`, S-expressions, names of symbols) goes into `printf` nearly always; of these only `calc_error_string` can be cut by a NUL, one that an action or extern put in a message (messages of the parser show characters of the input escaped), and `message` has all of it. And the error an extern returns: NULL means that there is none, and `return "no such type";` is all it takes.
- **Text is copied only when something can see it.** `calc_parse_<start>` makes tokens one at a time, as the parser needs them, and copies the text only of tokens that have a value; after an error, it puts the tokens that are left in an array, unless `max_errors` is 1: the conversion of a token after the first error does not run then (externs are pure, §3.1). `calc_tokenize`, whose tokens the caller sees, copies the text of each token.
- **Productions that only pass on the value of one symbol** (`e=x -> e`, `"(" e=x ")" -> e`) have no function: the table names the symbol (`TyProd.pick`), and the value stays on the stack or moves down it. Actions and `fn` functions take the location by pointer.
- **Prepending** (`[x, ..xs]`) makes a new array with the items of `xs` after `x`; if `xs` has 8 items or more, the new array also gets about as many free slots at its front as it has items. The arena keeps a hash table of the buffers with free slots, by the address of their lowest used slot, and prepending to a list that starts there takes the next slot in place. So building a list, or pushing on a stack, takes O(1) amortized per item, whatever other lists grow in between. A slot is written once, so older lists that share the buffer do not change. Lists built by the parser have no free slots, and `CalcList_<t>` is still a pointer and a length. Replacing the first item (`match xs with [_, ..up] -> [y, ..up]`) copies the list, since the slot of the old item is taken: keep the top of a deep stack that changes often in a field of its own. For 20000 nested blocks in a C function, parsing and checking with `examples/c/c.polypact` took 2.2 GB and 0.79 s before, and takes 34 MB and 0.03 s; with a declaration in each block, which replaces the top scope once per block, 4.8 GB and 1.45 s before, 1.8 GB and 0.50 s now, nearly all of it those copies.
- Actions return `bool`: a failing conversion, extern or `error` stores the message and returns false, and the value goes to `*out`. Calls that can fail are statements in source order, so errors match the other languages. A `fn` has only the parameters it needs: it is `static T ty_fn_f(...)` if it cannot fail and like an action otherwise, with the context `cx` only if it fails, reports, allocates or calls externs, and with `loc_` only if something in it uses the location.
- Actions and functions are printed from the lowered code by way of `emit` (§5.1): `body.rs` has expressions and statements, `types.rs` the types, their constructors and the helpers of each list, option and map type.
- `match` compiles to tag tests (`v->tag == CALC_EXPR_NUM`) and field accesses (`v->u.binop.lhs`); strings are compared with `ty_streq`, by length and bytes; literals are `TY_STR("int")`, whose length the compiler computes.
- A variant's `loc` is the automatic location, or the constructor's own `loc: loc` field when it has one.
- Nested options are supported (`Option<Option<T>>` is a `has`/`val` struct around a nullable pointer or another struct).
- The tables use the layout of §6.7. Their number types (`TyActBase`, `TyLexTrans`, ...) are `typedef`s at the top of the `.c` file, before the runtime.
- The runtime lives in `src/backend/c/runtime.h`, `runtime_api.h` and `runtime.c`. The emitter replaces the placeholder prefixes `TyP` / `tyP_` / `TYP_` with the grammar's prefix.

### 6.7 Parser runtime (all languages)

Each target embeds a **dependency-free runtime** in the generated output.

- Table-driven LR driver: shift / reduce / goto / accept / error
- Lexer DFA driver (longest match). It may look far ahead for nothing: that `/*` begins no comment, because
  none is closed, shows only at the end of the input, and then the next `/*` is looked at. So that this is not
  quadratic, a scan that went on for more than 64 bytes after the last place where a token could end leaves a
  note at every 32nd byte that it came through in vain: the state it had there. A scan that comes to a noted
  position in the noted state stops there (Reps, "Maximal-munch" tokenization in linear time; that notes every
  byte). The notes take at most one entry (4 to 60 bytes, by target) per 32 bytes of input and state that a token can
  be unfinished in for long, of which few are possible at one place: one for each kind of comment that may be
  open. Without such scans the lexer does nothing more than compare two numbers twice per token
  (C parser, 40 KB of C: +0.6 % instructions in C, +0.8 % in C++, less than before in Rust).
- Reduce: dispatch on the production number and run the expanded ANF action
- The runtime is built on the checkpoint API of §8. The parse functions do not step through checkpoints: they run a fast loop with the stack in plain arrays and no intermediate states, and at the first error build the checkpoint the API would have reached there and continue from it (recovery, messages and results are unchanged).
- **Reducing before the next token.** In a state whose only action is one and the same reduction, the next token decides nothing, so the parser reduces before it reads the token, as yacc, bison and Menhir do. After `(a, b :=` in a grammar with `"(" s ":=" -> fail("cannot assign")`, the error is `cannot assign`, whatever comes next. Details below.
- All targets share one table layout (below). Python stores the same shared rows but looks actions up in a dict per state, which is faster there. The Python lexer folds byte classes into per-state rows of 256 entries and counts lines with `bytes.count` when the input is ASCII.
- Python: an action that only returns one of its symbols (`e=x -> e`, common in expression grammars) is `_m_first` / `_m_pick(i)`, and a production that renames its one symbol is reduced without a call (the value and location stay on the stack). Actions build values of user types with `object.__new__` and the slots' setters instead of the dataclass constructor (about twice as fast), and a token whose value is its text skips the converter call.

**States that only reduce** (`Tables::reducing`). A state is one of them if all entries of its row reduce by the same production, except that

- a state where `nonassoc` makes a token an error is not one: the state after the reduction may have an action for that token, and `a < b < c` would be accepted. For all other tokens an LR(1) parser finds after the reductions that they do not fit, without shifting them.
- a state that reduces an empty production whose action only makes a value (`idle`: it cannot fail, report, trace, or call an operation or an extern) is not one: nobody sees when it is reduced, and an error found before it is described better. In C, `if (x) else` is `` expected a statement after `if (...)` `` before the empty list of attributes of the statement, and `expected ";"` after it. So an action that comes after such an empty rule, without a token in between, still waits for the next token.
- a start state is not one, so `start` gives `InputNeeded`, and neither is a state that accepts.

It holds for every grammar, without an attribute: the parser accepts the same inputs with the same values. What a user can notice:

- **Which error comes first.** An error of an action comes before a syntax or lexical error at the next token. A syntax error at the next token is found after the reductions, so the message is that of the state after them: it can name a larger category (`expected a declaration or end of input`, not `` unexpected "." after `;` ``), and the context is that of the larger phrase (``after `{ ...` `` for ``after `{` ``), or none. The expected tokens are nearly always the same, since only those that can follow are listed (§7.4).
- **Order.** Actions, with their reports, `trace` and effects, run before the next token is read, not after. A guard sees the effects of all that comes before its token either way (§3.6), but the lexer of a host that makes tokens itself can now depend on them as well.
- **Checkpoints** (§8). The API is the same, but `AboutToReduce` of such a state comes right after the shift, and its `env` has no lookahead; `InputNeeded` comes when a token is needed. A host sees the end of a statement when its `";"` is offered, not one token later. The end of input still has to be offered: the state after the start rule accepts only then.
- **Recovery** (§7.2). After an action that failed without a lookahead, the parser reads one only to go on after `error`. Right after a recovery (no token shifted since) the parser reads the token first: `error "!" -> fail("again")` would otherwise fail for ever, since no token is discarded while there is none. The location of `error` then does not cover a token that was not read. A repair (§7.3) needs the next tokens anyway, and is not looked for without a lookahead; an action error is not repaired in any case.
- **Locations** are the same: an empty production is located at the end of the symbol before it. Any other production starts where its first symbol that is not empty starts, as Menhir's `$symbolstartpos` (yacc and bison take the first symbol, so a declaration without the optional attributes before it would start at the end of the declaration before). The runtimes see that a symbol is empty from its location, not from the tables; a token without characters, such as an inserted one, counts as empty too.
- **Speed.** The loops do not look up the row of these states. On `bench/bench.py`'s C (300 functions), a parse executes 0.6 % fewer instructions in C, 0.1 % in Rust, 1.8 % in C++ and 8 % in Go, and 0.4 % more in OCaml. Python, Java and TypeScript are not slower.
- The table of each configuration has its own number, as it has its own states. GLR parsers (§6.8) do not use it: they run the actions after the parse.

**The limit of nesting.** What follows a value (Pact functions, S-expressions, copies, comparison, the program's own code) takes stack for each level, and `a+a+a...` is nested as deep as it is long, while the parser's stack stays shallow. So the parsers keep the depth of each value beside it on their stack, and an action whose value would be nested more than `max_depth` levels deep does not run: it fails, with `nested too deeply: more than 1000 levels`, and what follows is as after any action that fails, recovery and checkpoints included. GLR parsers do this when they run the actions of the readings they chose.

- **What counts** (`ir/nesting.rs`). A production adds a level if its action, or a function it calls, makes a record or a constructor with arguments of a type that contains itself, or calls an extern that returns one, and uses the value of a symbol that may be nested. The depth of a value is the largest of its symbols' values, plus that level. Only nonterminals whose values can hold each other's in a cycle through such a production count, and what contains one of these: everything else is nested as deep as the grammar says. So a calculator that computes numbers, a list of records, or a chain of parentheses has nothing to keep, and the stack a level takes is bounded by the grammar.
- **Cost.** A production of one symbol that adds no level, the most frequent kind, leaves the depth where it is, and has no entry. The others look at the depths of one or two symbols. On `bench/bench.py`'s C a parse takes 4 % more instructions and 1 % more time in C. In C++ and Rust, productions of one symbol now change the top of the stack in place, which saves more than that (7 % and 8 % of the time).
- **The default** of 1000 levels is what the smallest default stacks bear, those of Node (984 KB) and of Java's threads (1 MB), with the checks and the S-expressions of `examples/c/c.polypact` in 18 kinds of nested C, where one `{` or `else if` is two levels. C and C++ take 128 KB to 1 MB for that, so a thread with a small stack (128 KB with musl) needs a lower limit or a larger stack.
- **What it does not see.** A function that makes a nested value from a list (`fold`) makes more than the one level that its production counts.

**Table layout** (`backend/layout.rs`; `polypact run` reads it too, through the Rust runtime). The tables of all configurations are packed together and decode to exactly the LR(1) tables, so nothing about errors, recovery or the checkpoint API depends on the packing:

- An action or goto row is packed by row displacement into one array of *cells* for all configurations. A cell holds its column and its code, and different rows never have the same base, so the entry is there iff the cell at `base[state] + column` holds `column`. States with equal rows have the same base: sharing a row costs no load, and a lookup reads one cell where it used to read `check[]` and `value[]`.
- The reduction a state has most often is kept per state (`act_default`) and its cells hold the code 0 instead. States that differ only in the production they reduce on the same lookaheads then share a row. By itself this is not a default reduction: a terminal without an action has no cell. Only in the states that do nothing but reduce does the parser go by `act_default` without looking at the row.
- Those states come last: the states from `reducing` on, one number per table. A parsing loop has to compare the state with it, not to look for the property.
- There are no other copies of the rows: expected tokens and messages read the cells of a state in terminal order. The symbol of a state comes from its kernel items; kernels and error messages are shared records, by number.
- The lexers of all configurations are merged into one minimal DFA with a start state for each. State 0 is dead.
- Each table has the narrowest type that holds it, chosen when it is generated: numbers of 8, 16 or 32 bits, and cells of 2 × 16 bits, or 2 × 32 if a state or production needs it (`tests/layout.rs` builds such a grammar, with 35,000 states; `polypact run` always uses the wide format).
- A lexer of the user's own can make a token whose `kind` is none of the grammar's. The tables have no rows for it, and C and C++ read them without a check, so such a token is replaced where it enters (`parse_<start>_tokens`, `offer`) by an error token, `unknown token kind 99`, and the loops need no test; `acceptable` is false for it.
- Rust gets the tables as byte strings, read as `[u8; W]` items (little-endian, no alignment needed). C, C++ and Go have plain initializers: for C and C++ these cost about 0.4 s of the C grammar's compile time, so string literals (at most 4095 characters each in pedantic C11) would gain little.
- Java and TypeScript keep the columns and the codes of the cells in two typed arrays, and the code "reduce by the production after the last" stands for `act_default`. OCaml reads string literals in place, so nothing is decoded or allocated at run time and domains share the tables without a lock; the numbers have an offset that makes most bytes printable, because `\ddd` escapes would double the source.
- Python stores the distinct rows without the packing. A state's dict is made when a parse first comes to the state (the C file of `bench/bench.py` comes to 229 of the 760 states of its configuration), and so are the lexer's rows of 256 entries. Until then the state has an empty dict that all such states share, so the loop notices only when a lookup fails and the usual path has no extra step. Two threads that make the same row at the same time store equal rows, and a failed lookup is repeated on the state's own row before it counts as an error, since another thread may have made the row in between (`tests/python/test_calc.py` does this with 4 threads). With `--cython`, the extension expands the rows of a configuration into its dense tables in C.

What this saves, for `examples/c/c.polypact` (10 configurations, 9020 states, 709 productions when this was measured; 9202 and 718 now, with the typedef scopes in the grammar):

| | Before | Now |
|---|---|---|
| Action entries | 410,867, stored twice (sorted rows, and 603,431 slots) | 39,459 in 62,606 cells |
| Action rows | 9020 (7679 distinct within their configuration, 3613 in all) | 1673 |
| Goto entries | 26,422, stored twice (45,676 slots) | 15,740 in 27,488 cells (1395 rows) |
| Lexer states | 6358 in 6 DFAs, 1.17 M transitions | 1142 in one, 210 k transitions |
| Kernels, error records | one per state | 1151 and 870 |

Merging states of different configurations by their kernels would add little (3 % fewer action entries, counted before the default reductions are taken out), so state numbers stay per configuration.

Generated code, gcc 13 / rustc 1.97 / Go 1.24, `-O2` / `-O`; CPU time, best of two runs on a shared machine (the C++ times vary by up to 20 %), and peak memory; for Go the object file is the package archive:

| | Source, MB | Object file, MB | Compile time, s | Peak memory, MB |
|---|---|---|---|---|
| C grammar, C | 17.0 → 2.4 | 15.1 → 1.5 | 7.5 → 3.2 | 281 → 146 |
| C grammar, C++ | 16.9 → 2.3 | 17.2 → 3.6 | 19.9 → 16.5 | 1548 → 928 |
| C grammar, Rust | 17.6 → 2.9 | 17.1 → 3.6 | 24.2 → 9.7 | 2170 → 342 |
| C grammar, Go | 16.2 → 2.1 | 33.2 → 7.7 | 26.1 → 2.4 | 2003 → 204 |
| C++17 grammar, C | 2.4 → 1.3 | 1.8 → 0.8 | 3.6 → 3.4 | 157 → 144 |
| C++17 grammar, C++ | 2.2 → 1.2 | 3.1 → 2.1 | 11.5 → 10.5 | 664 → 653 |
| C++17 grammar, Rust | 2.5 → 1.5 | 5.1 → 3.5 | 11.0 → 11.5 | 500 → 371 |
| C++17 grammar, Go | 2.1 → 1.1 | 10.9 → 8.1 | 4.8 → 2.7 | 391 → 193 |

What is left is the actions and types, not the tables. Parsing and tokenizing speed is the same within the noise in all four languages (under cachegrind the benchmark programs in C, C++ and Rust execute the same number of instructions within 1 %, with 12 to 22 % fewer L1 misses); a Go program no longer builds the tables' maps at start (18 ms → 1 ms).

Java, TypeScript, OCaml and Python had compressed tables per configuration before. CPU time, best of 2 (compiling) and 15 runs (first parse) on a shared machine, OpenJDK, Node, OCaml 4.14 and Python 3.13. The output is the `.class` files, the `.js` file, the `.o` file, the `.pyc` file and the extension; the first parse is of a small file (`examples/c/c.input`, `examples/cpp17/cpp17.input`) and includes starting the process:

| | Source, KB | Output, KB | Compile time, s | First parse, ms |
|---|---|---|---|---|
| C grammar, Java | 1696 → 1263 | 1779 → 1172 | 8.9 → 8.7 | 158 → 150 |
| C grammar, TypeScript | 1764 → 959 | 1614 → 808 | 3.8 → 3.9 | 128 → 78 |
| C grammar, OCaml | 6778 → 1955 | 6439 → 2373 | 1.8 → 1.6 | 4.2 → 1.9 |
| C grammar, Python | 1325 → 917 | 1306 → 949 | 0.2 → 0.2 | 217 → 195 |
| C grammar, Python with `--cython` | 1325 → 917 | 3358 → 3354 | 60 → 64 | 172 → 180 |
| C++17 grammar, Java | 657 → 681 | 734 → 687 | 6.9 → 6.9 | 257 → 228 |
| C++17 grammar, TypeScript | 655 → 569 | 530 → 444 | 3.1 → 3.4 | 178 → 142 |
| C++17 grammar, OCaml | 1129 → 849 | 1881 → 1513 | 1.3 → 1.2 | 11.9 → 8.0 |
| C++17 grammar, Python | 552 → 527 | 557 → 535 | 0.1 → 0.1 | 171 → 168 |
| C++17 grammar, Python with `--cython` | 552 → 527 | 959 → 955 | 19 → 18 | 158 → 152 |

Differences below about 10 % in the times are noise; counted in instructions, a first parse with `--cython` takes 5 % fewer. `calc` stays within 7 % in size. Parsing speed is the same within the noise in Java and TypeScript, and in Python, which executes 2 to 3 % fewer instructions on `bench/bench.py`'s C. OCaml executes 2 to 6 % more on these inputs: about a third of that is the lookup in strings, the rest the garbage collector, whose major cycles come more often because the tables no longer count as heap (with a minor heap of 8 M words, C parses as fast as before).

Python with and without the extension built by Cython (§6.3), on Python 3.13; milliseconds, best of two runs of 7 (CPU time, on a shared machine), parsing includes tokenizing (`tokenize` also builds the `Token`s, which the parser does without). calc: 206 KiB, 96k tokens; C: `bench/bench.py`'s generated C, 134 KiB, 58k tokens, `parse_translation_unit` with `std=C11`:

| | calc tokenize | calc parse | C tokenize | C parse |
|---|---|---|---|---|
| CPython | 283 | 320 | 94 | 256 |
| Before: one extension for all grammars, Python classes and actions | 95 | 103 | 33 | 85 |
| With `--cython` | 34 | 27 | 20 | 26 |

Benchmark (`python3 bench/bench.py`, the C11 parser on 905 KiB of generated C; seconds, parsing includes tokenizing):

| Language | Tokenize before | Tokenize after | Parse before | Parse after |
|---|---|---|---|---|
| Python | 1.30 | 1.19 | 10.71 | 3.78 |
| Go | 0.07 | 0.09 | 0.55 | 0.17 |
| Rust | 0.06 | 0.05 | 0.46 | 0.20 |
| C | 0.04 | 0.05 | 0.36 | 0.12 |

All targets measured together (same input; best of three, one program at a time on a quiet 4-core machine). Parsing includes the grammar's `#[check]`, the C semantic checks, which are about 190 Pact functions, and its typedef scopes, which are an effect; the measurements elsewhere in this section are from before the grammar had them:

| Language | Tokenize | Parse and check | Relative to C |
|---|---|---|---|
| C | 0.017 | 0.089 | 1.0 |
| Rust (§6.5) | 0.022 | 0.104 | 1.2 |
| C++ (§6.13) | 0.025 | 0.106 | 1.2 |
| OCaml | 0.100 | 0.162 | 1.8 |
| Java (warmed up; the first parse takes 0.6) | 0.015 | 0.163 | 1.8 |
| Go | 0.081 | 0.208 | 2.3 |
| TypeScript (Node 22) | 0.080 | 0.352 | 4.0 |
| Python with `--cython` (§6.3) | 0.140 | 0.374 | 4.2 |
| Python | 1.445 | 5.476 | 62 |

**Rust: values in an arena (§6.5).** Before that, every Rust value was an `Rc` (each node, each list, each `Rc<dyn Any>` on the parser's stack, each builder cell of `list(...)`), every string and every token's text a `String`, all freed by reference counting. Callgrind on a tenth of the input (90 KiB), instructions executed by the whole program:

| | Before | Arena tier | Owned tier (arena + copy) |
|---|---|---|---|
| Total | 155.8 M | 47.5 M | 77.7 M |
| Lexing | 38.9 M, of which `malloc`/`free` 24 M (a `String` per token, an `Rc` per value) | 9.7 M (no allocation: text and string values borrow the input) | 9.7 M |
| `malloc` / `free` (whole parse) | 76.4 M (49 %) | 0.02 M (arena chunks) | 25 M (the copy) |
| `Rc` drops (`drop_slow`) | 9.0 M (5.8 %) | 0 | 1.7 M |
| Parsing loop, table lookups and stack (inlined) | 37.5 M (24 %) | about 34 M | about 34 M |
| Actions | 14.2 M (9 %) | 3.7 M (8 %) | 3.7 M |
| `to_owned_value` | — | — | about 3.5 M besides `malloc` and drops |

Wall clock, the same benchmark (905 KiB, best of 5, run back to back on a loaded 4-core machine; seconds):

| | Tokenize | Parse |
|---|---|---|
| C | 0.036 | 0.115 |
| Rust before (owned values only) | 0.039 | 0.178 |
| Rust, arena tier (`tokenize_in`, `parse_translation_unit_in`) | 0.019 | 0.065 |
| Rust, owned tier (`tokenize`, `parse_translation_unit`: arena, then a copy) | 0.057 | 0.122 |

The owned tier, a copy of each result in `Rc` nodes, was removed later: `Owned` (§6.5) gives values with a life of their own for less, or for nothing.

**C: the arena and the fast loop (§6.6).** The benchmark's input, including the grammar's `#[check]`. Times are the best of 4 alternating runs of `bench/bench.py`'s program (load average about 2); instructions are callgrind's for one parse of a tenth of the input:

| | Before | After |
|---|---|---|
| Tokenize, s | 0.027 | 0.016 |
| Parse and check, s | 0.163 | 0.076 |
| Peak memory of one parse, MB | 237 | 94 |
| Page faults of one parse | 23,700 | 6,300 |
| Instructions of one parse, M | 77.5 | 35.8 |
| of them in the arena's allocator, `memset` included | 25.7 | inlined, no `memset` |
| in the checks | 17.1 | 9.6 |

A third of the instructions and more of the time went into memory: `calloc`ed chunks, sizes rounded up to `sizeof(max_align_t)` (32 bytes for a boxed pointer of 8), the copy of every token's text, and an array of 72-byte tokens whose outgrown copies stayed in the arena. The loop is faster because its stack is three parallel arrays that the actions read in place (as in C++), and because a production that passes on a value calls nothing. Of what is left, 27 % is the checks, 23 % the lexer, and the rest the loop and the actions.

**Rust, C and C++: tokens on demand, and the checks' own memory (§3.5, §6.5).** The parse functions of Rust and C++ used to make an array of all tokens first, as C did before; and what the checks made stayed in the arena of the result. The same input, before and after (CPU time, best of 5 alternating runs of 8 parses each, on a machine with a load average of about 20; memory in MiB, of a process that parses once, of which 3 to 5 are the process itself):

| | Parse and check, ms | Peak memory | Memory with the result alive |
|---|---|---|---|
| Rust | 97 → 86 | 94 → 95 | 94 → 40 |
| C | 81 → 85 | 96 → 96 | 96 → 47 |
| C++ | 145 → 102 | 114 → 73 | 73 → 63 |

The peak is that of the checks, whose values are alive at the same time as the tree: in Rust and C it did not change, and in C++ the tokens were on top of it. What the caller keeps is halved. In C, parsing executes 3.7 % more instructions, nearly all of them the keyed hash of maps (§3.5), and an arena that is reset instead of freed saves about 20 % of the time (108 → 86 ms in one series), since its pages are not given back. `python3 bench/bench.py --memory` measures the peak in every language.

The C++ parser (§6.13) uses the same fast loop. Measured later, back to back on the same machine (best of 5, `examples/c/c.polypact` on a 905 KiB input, load average ~2–3), C took 0.113 s to parse and 0.036 s to tokenize, Rust 0.178 s and 0.038 s, and C++ 0.077 s and 0.025 s. C++ started at 0.333 s and 0.094 s with `shared_ptr` nodes and `std::string`s; most of the gain is memory: the caller's arena (§6.13), no reference counts, values of a few words (those over 32 bytes boxed in the arena) and an in-place stack, so a reduction copies no values.

### 6.8 GLR parsing

`#[glr]` makes the generated parsers GLR parsers, for grammars that are not LR(1) — C++ above all, where `T(x);` is a declaration or an expression depending on what `T` is.

```rust
#[glr]
#[expect(4)]
grammar Cpp

rule stmt =
  | #[prefer] d=decl ";"   -> DeclS(d)  // `T(x);` is a declaration
  | e=expr ";"             -> ExprS(e)
```

- **Algorithm.** A graph-structured stack (Tomita): one node per (input position, state), one edge per stack entry, so stacks that reach the same state at the same position are merged. Each token first runs every reduction it allows on every stack (each production on every path of its length; when an edge is added to an existing node, the reductions through that edge are run, from its node and from those that empty readings lead there from, which handles empty rules anywhere on the right-hand side), then shifts it on every stack that can. A token no stack can shift is a syntax error.
- **Late actions.** Reductions are recorded on edges as derivations and actions run only after the whole input is accepted, children first and left to right as in an LR parser. Actions are pure (§3.5), so the values and locations are the same as an LR parser would compute; on input without ambiguities, the result is what the LR parser would produce if it had chosen right.
- **Ambiguities.** Two readings of the same symbol over the same input meet on the same edge. Each reading scores the number of productions with `#[prefer]` it contains, at any depth (`#[prefer]` on an `#[inline]` alternative counts for the alternatives it is expanded into), and the highest score wins. So `#[prefer]` on a declaration statement makes `T(x);` a declaration, and `#[prefer]` on a template-id makes `f<a>(b)` a call of a template wherever the readings meet (at the call, not at the template-id). If several readings share the best score, parsing fails with `ambiguous input: 2 ways to read this as an expression`, located at the input in question. Ambiguities in parts of the input that no complete parse uses do not matter. A rule that looks at the top production of the readings first, and only then at the score, was tried and dropped: of 10,325 declarations of libstdc++ it read 38 differently, all wrongly.
- **Cycles.** With `#[glr]`, a symbol that can derive itself (`a -> b`, `b -> a`, or `list(option(x))`) is an error: it would have infinitely many readings.
- **Errors.** A token that no stack can shift is a syntax error; from there the parser goes on as an LR parser does (§7.5), see below. A syntax error is described as in §7.4, with what was just read from the first stack that died on the token and the categories of all, but without the missing-token and unclosed-bracket checks; `expected` lists what any of the stacks would have taken.
- **After an error.** The order is that of §7.5: a repair with a value (`#[repair]`), the end of the brackets, `error`, a repair without a value. Each works on all readings at once:
  - The parser continues from the stacks as they were before the wrong token: what the reductions for that token added to the graph is forgotten. So neither repairs nor recovery depend on them.
  - **A repair** (§7.3) is tried on all the stacks alive at the error together, in the graph itself, with the code that parses: a token fits if any stack takes it. What was tried is taken back. The same candidates, order and budget as in LR; a reduction counts for each path. Inserted tokens and rules are then pushed on every stack that takes them. A rule (`#[missing]`) can only be inserted where one of these stacks has a place for it, without reductions first.
  - **`error`** goes to a place in the input, not to a stack. The parser remembers which nodes the stacks ended in after each token. It goes back to the last place where some reading that was alive *there* can take `error`, after the reductions that `error` allows; places within brackets that were closed before the error do not count, so a finished block is not opened again. All the readings of that place then go on with `error`, also those that had died since: the tokens that spoke against them are dropped. So readings never recover at different places, and there is nothing to merge: the `error` symbols of all readings stand for the same input. In LR, the parser pops its stack to the nearest state that takes `error`, which nearly always is the same place.
  - **The end of the brackets**, and brackets that were not closed (§7.2), are found in the same way: the last place where a reading takes the token, or takes it after `error`.
  - **Several readings** of a repaired input are decided by `#[prefer]` as usual. If it leaves several, the first one counts (the one whose reduction was made first), without a report: after a syntax error only the input as mended may be ambiguous, and such reports would be follow-up errors. All languages make the reductions in the same order, so they choose the same reading.
- **Errors of actions.** Actions run at the end, for the reading that won, also after syntax errors, if the parser came to the end of the input. So their errors come after the syntax errors. One that fails, or whose value would be nested deeper than `max_depth`, leaves its phrase without a value, and the actions of what contains it do not run; the others do, so several errors are found, up to `max_errors`. The same goes for an ambiguous phrase, in which nothing runs. An LR parser with `error` recovers from a failed action; here the input has been read by then, so there is no value.
- **What it costs.** Without errors, one entry for each token: the nodes after it (C++17 in Rust, C, C++, Go, Java, TypeScript and OCaml: no difference beyond the noise, but for 1 to 3 % in C). After an error, the reductions tried are limited for each error: 4000 for a repair, 1000 for a bracket and for each token that may be expected. The way back to `error` may be long, so what it finds is remembered for each place it looks at, with at most 1000 reductions for each. Those of the parser itself count toward the limit below. A place once dropped is not looked at again. So the time stays linear (`tests/growth.rs`).
- **How good it is.** `tests/glr_recovery.rs` reads LR grammars also as GLR ones, and compares: of 5135 wrong inputs, mostly random tokens, 98.8 % have errors at the same places. (Most of the others have actions that fail.) In `examples/cpp17/cpp17.input` with one token deleted, inserted or replaced, 1.17 errors are found on average if there is one, and 3 at most, about as with the LR parser for C11 (1.22, and 5).
- **API.** `parse_*` as for LR; there is no checkpoint API (§8), which steps through a single stack.
- `examples/cpp17/cpp17.polypact` shows how far this goes: a C++17 grammar with 79 conflicts that parses C++ without name lookup (§3).
- All the runtimes run exactly the same algorithm in the same order, so results, ambiguity reports and errors are identical across languages (`tests/cross/glr.polypact`).
- **Cost.** Linear on deterministic input, but every token and reduction is kept until the end. On ambiguous input the time is about proportional to the number of reductions, one for each production and path of edges, which is the number of ways to split parts of the input: n³/6 for n numbers in `e = e "+" e`. Two things keep it there, and not a power higher. Each path is found once: edges are numbered as they are made, and a reduction takes only edges older than itself, or with the new edge it is run for only older ones besides, so there is no need to look for a derivation among those that an edge has. And whether a node has an edge to another one is found without going through its edges. (400 numbers without a limit: 1.8 s in the interpreter, 39 s without these two.)
- **Limit.** After 200 reductions for each token read, and for 1000 more, the parse ends with the error `too ambiguous: gave up after 245600 reductions` at that token. All languages count the same, so they stop at the same token. That the limit grows with the input lets long inputs pass, and the 1000 lets short ones be very ambiguous. C++17 (`examples/cpp17/cpp17.polypact`) needs much less: on the 13,000 declarations of the preprocessed standard library of gcc and of C++ parsers that polypact generated, parsed one by one, 7 to 9 reductions per token on average, 27 at most (one of 81 tokens), and 10.5 for the longest (64,768 tokens). With the 1000 tokens that are added, none came to more than 10.3, a twentieth of the limit. A sum in `e = e "+" e` reaches the limit at 114 numbers. C++ gets there with a chain of 374 casts or subtractions `(a) - (a) - ...` in one expression, or with template arguments nested 85 deep. The parse functions take another limit, or 0 for none, as an option or last argument; in C, C++ and Rust, where all arguments are positional and the arena is made by the caller, it is set on the arena, so that calls stay as they are (`docs/reference/api.md`).

### 6.9 Interpreter: `polypact run`

`polypact run spec.polypact input` parses input with a spec without generating code, and prints the value of the start rule as an S-expression (the canonical form of §10, laid out by `--width` (default 100) and `--indent` (default 2): a form, record or list stays on one line if it fits from the column where it starts, otherwise its items go on their own lines, the constructor name and `:field value` pairs staying together; `--compact`, or `--indent 0`, keeps it on one line) and the errors as `input:line:col: error: message`, then the reports of `#[check]` as `input:line:col: error[PC0801]: message` or `input:line:col: warning: message` (the code in brackets when the diagnostic has one), in every mode, `--json` included. The exit code is 0 when the input was accepted without errors or error-level reports, 1 otherwise, 2 for a usage error; warnings do not change it. `-W <name|code>=<none|warning|error>` (repeatable) sets a diagnostic's level, by its name (`duplicate-case`) or its code; `--werror` reports warnings, those set with `-W` included, as errors. `polypact test` ignores warnings and counts an error-level report as a failure.

```
polypact run examples/calc/calc.polypact -e '1 + 2 * x'
polypact run examples/c/c.polypact file.i -F std=c11 -F gnu --start translation_unit
polypact run spec.polypact input --trace
```

- The input is a file, `-e <text>`, or standard input. `--start` chooses the start rule (default: the first), `-F name` / `-F name=value` sets a feature (others take their default).
- `--max-errors <n>` stops at the n-th syntax error (default 100), like the option `max_errors` of the parse functions (§7.5), and `--max-depth <n>` sets how deep values may be nested (default 1000, §6.7).
- `--tokens` prints the tokens instead of parsing, laid out as values are: a list of `{Token :kind "NUM" :text "12" :value 12 :loc @1:1-1:3}` (no `:value` for a token without one; an ERROR token's value is its error, a `SyntaxError` record). `--tokens --table` prints the former listing, one token per line (location, terminal, text, tab-separated). A lexical error fails the run (exit code 1). `polypact lex spec input` is `run --tokens` on a file that also reports the lexical errors on standard error.
- `--cst` prints the concrete syntax tree in place of the value: `(expr 4 (expr 1 (NUM "1")) "+" (expr 1 (NUM "2")))` is the fourth alternative of `expr`, whose children are those of its symbols. A token that is its own text is a string, any other `(NUM "1")`; what `list`, `option` and the like read is a list in brackets, separators included; `#[inline]` rules have nodes of their own, while a group or a standard rule has none: what it reads is where it is written. What recovery skips is `(error "text")`, what a repair inserts `(missing expr)` or a token without text. With `--json`: `{"rule": "expr", "alternative": 4, "children": [...], "loc": ...}`, `{"kind": "NUM", "text": "1", "loc": ...}`, `{"missing": "expr", "loc": ...}` and arrays; `--no-locs` leaves out all the locations. In a GLR parse it is the tree of the reading that wins. The actions still run, since they may reject the input.
- `--trace` prints every step of the parse through the checkpoint API (§8): each token read, shift and reduction, with the value each reduction computes and the state entered, the guards evaluated and the handlers' states when they change (§3.8), then the errors and recovery steps. `--trace-items` also prints the LR(0) kernel items of each state. After the parse, the start rule's `#[check]` runs as without `--trace`, and its errors are printed. The checkpoint API recovers with the `error` symbol only, so a traced parse makes no repairs (`#[repair]`, §7.3) and its recovery can differ from the untraced one. GLR parsers have no checkpoint API: their loop tells the steps to `interp/rt/glr_trace.rs`, in parts of the runtime that generated parsers do not have (`#if trace`). Stacks are numbered by the node they end in; reductions that the parser takes back are not shown, and what is chosen between readings comes before the value.
- **JSON.** `--json` prints the value — the AST — as JSON in place of the S-expression, for tools that consume the tree; errors are still reported on standard error, and the exit code is as without it. `()` and `None` are `null` and `Some(x)` is `x` (`{"some": null}` for `Some(None)`); lists and tuples are arrays and records objects of their fields; an enum value is its constructor's name as a string, any other constructor `{"ctor": "Add", "args": [...], "loc": ...}`, or with named fields `{"ctor": "Binop", "fields": {...}, "loc": ...}`; a location is `{"start": {"line", "col", "offset"}, "end": {...}}`, with 1-based lines and columns and 0-based byte offsets. `--no-locs` leaves out the constructors' locations; `--width`, `--indent` and `--compact` lay it out as the S-expression (an array or object stays on one line if it fits). Infinite and NaN floats, which JSON lacks, are the strings `"inf"`, `"-inf"` and `"nan"`. With `--tokens`, `--json` prints the tokens as an array of objects `{"kind", "text", "value", "loc"}` (always objects, laid out by the same rules): `kind` is the token's display name (`NUM`, `"+"`, `end of input`), `value` is present for tokens that carry one, and an ERROR token's value is its error, `{"loc", "message", "expected", "found"}`. `--json` cannot be combined with `--trace`.
- **Implementation.** The interpreter is not a second parser: it builds the Rust backend's runtime (`backend/rust/runtime.rs`) into polypact with `include!`, so lexing, LR parsing, recovery, repairs, GLR and error messages are the code the generated parsers run. The tables are built at run time with the same functions as the Rust emitter and leaked to get the `'static` lifetime the runtime expects. Only the actions differ. The runtime calls actions and token conversions through `TyActionFn` / `TyConvertFn`, which the includer defines: a `fn` pointer in a generated parser, a closure here that runs the lowered action (§5.1) over dynamic values (`interp::Val`). `interp/machine.rs` does that: it has the variables of a function in registers, and a stack of its own for calls and joins, so the recursion of Pact functions takes no stack of the host. Values are compared structurally, ignoring the locations of constructors, like `==` in the generated code.
- **Externs** cannot run, since they are written in the target languages: calling one is an action error. A host embedding the interpreter as a library (`polypact::interp::Interp`) can implement them with `set_extern`, as the conformance tests do.
- **Conformance.** The cross-language tests run every case with the interpreter as one more implementation and compare its output with the generated parsers' (§10).

### 6.10 OCaml output

`polypact build calc.polypact --target ocaml [--opt int=int64] -o out/` writes a single module `out/calc.ml` (module `Calc`; a grammar whose name is a standard library module's, such as `List`, gets `p_list.ml`). OCaml 4.14 or later, standard library only (no ocamlfind, dune or other packages): `ocamlopt calc.ml main.ml -o main` builds it. It compiles without warnings with `-w +a-4-9-40-41-42-44-45-70` (the module itself turns off the warnings generated code cannot avoid: unused variables, fragile matches, type-directed disambiguation).

| Public name | Purpose |
|---|---|
| `parse_<start> [?max_errors] [?max_depth] [?features] [?levels] [?glr_limit] [?reports] [~externs] text` | Parse the whole input; raises `Parse_error e` if it has errors (§7.5) |
| `parse_<start>_tokens ... (tokens : token list)` | Parse a token sequence produced by an external lexer (EOF, kind 0, may be left out at the end) |
| `parse_error` | `{ errors : syntax_error list; diagnostics : 'd report list; value : 'v option }`. An exception cannot have a type parameter, so `'v` is a polymorphic variant with a tag for each start rule (`` `Program of program ``); `string_of_parse_error e` |
| `check_<start> [?levels] [~externs] value` | Only with `#[check]` (§3.5): `diagnostic report list` |
| `Level.t`, `report`, `diagnostic_info` | `Level.None` / `Warning` / `Error` (`Level.name`, `level_of_name`); `{ level; diagnostic : 'd option; message; loc }` (`'d` is `unit` in a spec without diagnostics) |
| `levels`, `default_levels`, `levels_set`, `diagnostics`, `diagnostic_info d`, `diagnostic_index d` | With `diagnostic` declarations: a record of `Level.t option` per diagnostic; `levels_set "duplicate-case" Level.Error l` returns `Some l'` (`None` for an unknown name or code); the table; a value's entry |
| `features`, `default_features` | With features: a record with a `bool` per boolean feature and a polymorphic variant per enumerated one (`` { default_features with std = `C17 } ``), passed as `?features` |
| `tokenize [?features] [~externs] text : token list` | Run the generated lexer; the last token is EOF; `?features` only when tokens depend on features |
| `start_<start> [?features] [~externs] () : t checkpoint` | Checkpoint API (§8): `InputNeeded env`, `Shifting (before, after)`, `AboutToReduce (env, p)`, `HandlingError h`, `Accepted (value, errors)`, `Rejected (error, errors)`, with `offer` and `resume`, as Menhir names them; `env_expected_tokens`, `env_acceptable`, `env_top`, `env_pop`, `env_stack`, `env_items`, `env_production`, `env_errors`, `env_lookahead`, `string_of_item` |
| `sexp_<type> v`, `to_sexp_<start> v`, `sexp_syntax_error e` | Canonical S-expressions (§10); `to_sexp_<start>` shows an option as its value |
| `tok_eof`, `tok_error`, `tok_num`, ... | Terminal numbers (`token.kind`) |
| `externs` | A record of functions, one per `extern` (`{ hex : string -> int; ... }`), passed as `~externs`; `unit` and no parameter without externs. An implementation raises `Action_error message` to report an error at the current rule (or token) |
| `token`, `make_token kind value loc text`, `pos`, `loc`, `string_of_pos`, `string_of_loc`, `string_of_syntax_error`, `env`, `stack_element`, `lr_item` | Runtime |

- **Types.** A variant type is `type expr = expr_kind node`, where `'k node = { kind : 'k; loc : loc }` carries the location of the action that built it, and `expr_kind` is an ordinary variant (`Num of int | Binop of { op : binop; lhs : expr; rhs : expr } | ...`; named fields are inline records): `match e.kind with Num n -> ...`, `loc_of(e)` is `e.loc`, `at(l, e)` is `{ e with loc = l }`. An enum is a plain variant; a record type an OCaml record. `List` is an immutable `list` (Pact's lists are built by prepending and matched as `[x, ..rest]`, which is what OCaml lists do in O(1)); `Option` is `option`, nested ones included (so `Map<K, Option<V>>` works, unlike Go); `Map<K, V>` is the runtime's persistent `(k, v) Pmap.t` (§3.5); tuples are tuples. OCaml's structural `=` on these values compares locations too, unlike the other targets' equality; Pact's `==` only compares scalars, so the generated code is not affected.
- **Integers.** By default Pact's `int` is OCaml's native 63-bit `int`, which is what OCaml code expects and does not allocate. It never silently differs from the 64-bit targets: a result that does not fit in [-2^62, 2^62) is an action error rather than a wrapped value. `parse_int` (and token conversions) reject numbers outside that range (`parse_int: integer out of range '4611686018427387904'`); `+`, `-`, `*`, unary `-` and `<<` raise `integer overflow` when the exact result needs more bits, and `/` raises `integer overflow in division` for `min_int / -1`; `& | ^ ~` and `>>` are exact. So every output OCaml gives within 63 bits is the one the other targets give, and a computation that needs the 64th bit stops with an error. The checks are sign and range tests on `int` (§3.5), not `Int64` arithmetic.
- **`--opt int=int64`** (`OcamlOptions { int64: true }` in the library, `polypact::compile_ocaml_with`) makes `int` the boxed `int64`, bit-identical with the other targets: `parse_int` accepts the 64-bit range and `+ - *` wrap (`Int64.add`, ...; `/` by -1 of the smallest integer is the action error "integer overflow in division", as in the other targets, though `Int64.div` would give `min_int`). Literals are then `42L`, and externs and token values take `int64`. Both modes are cross-tested (§10).
- **Names.** Types are the snake_case of their names (`expr`, `binop`; a clash with a predefined or runtime type, or an OCaml keyword, appends `_`); constructors keep their names unless they clash with predefined or runtime constructors (`Ok`, `Error`, `Accepted`, ...: `_` appended); fields are snake_case (`end` → `end_`). Locals of actions are renamed freely.
- **Actions** are OCaml expressions, printed by `backend/ocaml/body.rs` from the lowered code (§5.1) and the plan of `nest`: `if`, `match` (OCaml's own pattern matching, guards as `when`), `let`, record and constructor expressions. A type is written where OCaml would not know it, so that labels shared by several record types resolve. If the patterns of a match only look at constructors, it is on the `kind` of the value. Errors (`fail`, `parse_int`, externs) raise an internal exception caught by the runtime, which turns it into a syntax error at the rule. **Evaluation order**: OCaml evaluates the operands of an application, constructor or tuple in no specified order (from right to left in practice), while Pact evaluates them from left to right. So an expression has at most one operation that can fail, report or call an extern (`EffectsInExpr::One`), and the others get a `let` before it.
- **Functions** come after those they call; only functions that call themselves or each other are `let rec`. They take the location of their errors, the externs and the collector of the reports only if they need them. A self tail call is a tail call.
- **Built-ins and operators** are generated in `Body::op` and `Body::prim`, one `match` arm for each operation of the lowered code.
- **Semantic values on the stack** are `Obj.t`, as in Menhir's table back end: the generated actions read them at their known types, and the API is typed (`t checkpoint` is a phantom type for the value of `Accepted`); `stack_element.value` in the inspection API is untyped.
- **The parsing loop** (`ty_loop`) runs without checkpoints up to the first error. The stack is a linked list of immutable blocks (`ty_stack`), which cost an allocation each but nothing when they die, as most do before the next minor collection; an array of values costs a `caml_modify` for each element written, and keeps dead values alive. The top entry is in the arguments of the loop, so that a production of one symbol allocates nothing for the stack. The loop comes after the actions: `ty_reduce` has a `match` arm for each production, printed by `Emitter::arms`, which finds the symbols, calls the action (or does what it does, if that is a list cell), and knows what else there is to do: where the location starts, whether the depth of the value counts, whether the action can fail. An action gets the last symbol and the stack below it, so two productions share an action only if they are equally long. **Chains of reductions are folded** (`grammar::chains`): the passing on of a value, from `primary` to `test` in 6 steps in a grammar of Python, is one step, since the table names the nonterminal at the end of the chain. Where that depends on the state below, the state has copies, one for each way the chains go (100 for the 609 states of that grammar). Only the loop sees this: `ty_action` and `ty_goto`, by which the checkpoint API, error messages, recovery and repairs go, give the production and the state that the table's entry is made from. Folding is off with `#[glr]` and in specs with effects or guards, where what a token is read as depends on the states on the way. Tokens are read as the parser needs them, from the text too, unless an extern converts some: then all are converted first, since the extern could tell. The rest of a token list (`parse_x_tokens`) is an argument of the loop too: a `ref` that moves along the list costs a `caml_modify` for each token, and checking the kinds first another walk through a list that is larger than the caches (together 9 % of the instructions). For the 2.2 million tokens of a compiler's Python sources (OCaml 5.3, the same tree and locations), the loop takes 44 ns a token, and the parser that Menhir generates (code, not tables) 46 to 54, depending on how the lexer hands it the positions; before the folding and the arms it was 83.
- **Unchecked reads** (`String.unsafe_get` and the like) are only of tables, and of the text below its length. States, productions and nonterminals come from the tables themselves, and the cells reach a whole row beyond the last base (`Cells::pack`), so every terminal is a valid column. The kinds of tokens that the user makes are checked when the parser comes to them (`ty_known`, `offer`): another one is an `Invalid_argument`.
- **Tables** use the layout of §6.7, as string literals that the parser reads in place (`String.get_uint16_le` and the like), so there is nothing to decode when a program starts and nothing for the garbage collector to scan. The C grammar (10 configurations, 9020 states) gives a 2.0 MB module that `ocamlopt` compiles in about 1.5 s.
- The runtime lives in `src/backend/ocaml/runtime.ml` and `fast.ml` (the parsing loop, with the place of the arms) and is embedded verbatim. The first is in two parts: the part before `(*@@ENGINE@@*)` (positions, locations, errors, reports, built-ins, S-expressions) goes before the spec's types, which use it; the lexer, the LR and GLR parsers, recovery, repairs and the checkpoint API go after the `externs` type, which they take. Internal names start with `ty_` / `Ty_`.

Example:

```ocaml
let () =
  match Calc.parse_program "def f(x) = x * 2; f(21)" with
  | p -> print_endline (Calc.to_sexp_program p)
  | exception Calc.Parse_error e -> prerr_endline (Calc.string_of_parse_error e)

let () =
  match C.parse_translation_unit ~features:{ C.default_features with std = `C17; gnu = true } src with
  | _ -> ()
  | exception C.Parse_error e -> List.iter (fun e -> prerr_endline (C.string_of_syntax_error e)) e.errors
```

### 6.11 TypeScript output

`polypact build calc.polypact --target ts -o out/` writes a single ES module `out/calc.ts` with the runtime (`src/backend/ts/runtime.ts`) embedded, and no dependencies. It type-checks with `tsc --strict --noUncheckedIndexedAccess --erasableSyntaxOnly` against the ES2022 library alone (no DOM, no `@types/node`), so it runs either compiled by `tsc` or directly with `node --experimental-strip-types` (Node 22.6+; the tests use the latter, after type-checking with `tsc --noEmit`). Import it as `./calc.ts` (with `allowImportingTsExtensions`) or, compiled, as `./calc.js`.

| Public name | Purpose |
|---|---|
| `parse<Start>(text[, externs][, options])` | Parse the whole input; throws `ParseError` if it has errors (§7.5) |
| `parse<Start>Tokens(tokens: Iterable<Token>[, externs][, options])` | Parse a token sequence produced by an external lexer (read lazily) |
| `ParseError` | `errors: readonly SyntaxErrorInfo[]`, `diagnostics: readonly Report[]`, `value: unknown` (`undefined` without one) |
| `ParseOptions` | `{ maxErrors?, maxDepth?, features?, levels?, glrLimit?, reports? }`, those the spec has a use for |
| `Features` | One optional field per `feature`: `boolean`, or a union of the value names (`{ std: "c11", gnu: true }`) |
| `check<Start>(value[, externs][, levels])` | Only with `#[check]` (§3.5) |
| `Level`, `Report<D>`, `DiagnosticInfo` | `"none" \| "warning" \| "error"`; `{ level, diagnostic: D \| null, message, loc }`; `{ code: string \| null, name }` |
| `Levels`, `DIAGNOSTICS`, `diagnosticInfo(d)` | With `diagnostic` declarations: a class with a `Level \| null` field per diagnostic (camelCase) and `set(nameOrCode, level): boolean`; the table; a value's entry |
| `tokenize(text[, externs][, options])` | Run the generated lexer; the last token is EOF (`options` only when tokens depend on features) |
| `start<Start>([externs][, options])` | Entry point of the checkpoint API (§8): `Checkpoint<T>` is a union of classes discriminated by `kind` (`"InputNeeded"`, ...) with `offer` / `resume`; `Env` has the inspection methods. Not generated for `#[glr]` |
| `toSexp(v)`, `toSexp<Start>(v)` | Canonical S-expressions: `toSexp` reads the shape of any value (an enum value is a string to it); `toSexp<Start>` knows the start rule's type, and shows a top-level option as its value |
| `TokenKind` | Terminal numbers (`TokenKind.EOF`, `TokenKind.NUM`, ...), a `const` object and the union of its values |
| `Externs` | Interface of the `extern` declarations; an implementation may throw `ActionError(message)` to report an error at the current rule |
| `Pos`, `Loc`, `NO_LOC`, `PersistentMap`, `Token`, `SyntaxErrorInfo`, `ParseError`, `ActionError`, `Env`, `StackElement`, `LrItem` | Runtime |

- `int` is `bigint`, so values are exact 64-bit integers as in every other language; `+ - *` and unary `-` wrap with `$i64` (`BigInt.asIntN(64, ...)`), `& | ^ ~ < <= > >=` are JavaScript's own (exact on 64-bit values), and `/ % << >>` go through `$intDiv` / `$intRem` / `$intShl` / `$intShr`, which throw the action errors of §3.5. `number` would lose precision above 2^53 and diverge from the others. Literals are `5n`.
- Values are plain immutable objects, and lists arrays (but `$List`s in the types that only the module's own functions see, §6.2). A variant constructor is an interface `{ readonly tag: "Binop"; readonly op: Binop; ...; readonly loc: Loc }` and a function of the same name that builds it (`Binop(op, lhs, rhs, loc = NO_LOC)`); positional fields are `_0`, `_1`, ... The automatic `loc` is replaced by the constructor's own `loc: loc` field when it has one, and is `loc_` when it has a `loc` field of another type. A field named `tag` is `tag_`. Records have `tag` too (the type's name), so `toSexp` recognizes them. Names keep their spelling; one that clashes with an earlier one or with the runtime gets `_` (calc's constructor `Binop` is `Binop_`, its interface and its function).
- Enums are string unions, so they compare with `===` and need no import.
- `Map<K, V>` is `PersistentMap<K, V>` (§3.5), including maps of options (`map_get` then gives `{ some: v } | null`).
- Options are `T | null`; only an option of an option wraps the inner value (`{ some: x }`) so that `Some(None)` differs from `None`.
- **Actions** are functions `(v, l, loc, x)` over the stack's values (cast to their types) and locations; productions with equal actions share one. `backend/ts/body.rs` prints them and the `fn` declarations (`$fn_<name>([$x, ][$loc, ][$r, ]...)`, with what they need of the three) from the statements of `flow` (§5.1). Calls stay in expressions, also those that can fail, as JavaScript evaluates operands from left to right. A match is a `switch` on the tag, string or number, or tests in an `if`. `fail` and action errors throw an internal value (not an `Error`) that the runtime turns into a syntax error, as in Python; `$externAt` gives an extern in an inlined rule its location, as in Go. Reports are lazy (§3.5): the message and location are evaluated only if the collector's `level` isn't `"none"`.
- TypeScript narrows types by the tests around some code, and refuses a comparison that cannot hold by what it knows, as when a second `match` looks at the same value. `Body` notes what TypeScript knows: it reads `e._0` after a test of `e.tag` without a cast, and writes `(e as Expr).tag` where the knowledge would be in the way.
- A list that a loop only walks (§5.1, `walked` in the IR) is an array that stays, with the number of the element where its rest starts (`$i_xs`). The function of a comprehension (`FunInfo::collects`) pushes the elements on one array (`$push`), which nothing else has yet, so no `reverse` is left.
- A token without a value holds `null` in `Token.value`, but `()` is `undefined`: the productions of `"a"?` and `list("a")` put `undefined` there, so that `Some(())` is not `None`.
- A token of an unknown kind is an error as in Go, also in `offer`; `acceptable` is false for it.
- Adding a built-in function or an operator means a case in `Body::prim` or `Body::op` of `src/backend/ts/body.rs` (helpers such as `$charOf` go in the runtime's "Built-in functions" section).
- Tables use the layout of §6.7. They are stored as base64 of fixed-Huffman zlib streams of little-endian numbers of 8, 16 or 32 bits (the Python backend's encoder, `python/deflate.rs`) and decoded by a small inflater in the runtime into typed arrays: what all configurations share and the lexer once, and a configuration's own tables when it is first used. `examples/c/c.polypact` (10 configurations) is 0.9 MiB of TypeScript.
- The lexer works on the UTF-8 bytes of the input (encoded by the runtime, as `TextEncoder` isn't in ES2022), so errors and Unicode classes match the other languages; offsets count UTF-16 units (§3.6), and the text of a token is a slice of the input, which keeps a lone surrogate (messages show it as `\udcff`).
- Internal names start with `$`, which Pact identifiers cannot contain.

Performance (`examples/c/c.polypact` with `std: "c11"` on `bench/bench.py`'s generated C, 905 KiB; seconds, best of 3, on a loaded 4-core machine, so only the ratios are meaningful): TypeScript (Node 22) tokenize 0.41–0.64, parse 0.77–1.10; Go 0.32–0.40 / 0.70–1.08; Python 2.50 / 7.78. Loading the module and the first parse take about 0.2 s.

### 6.12 Java output

`polypact build calc.polypact --target java -o src/main/java` writes `src/main/java/calc/Calc.java`: package `calc` (the grammar name in lower case, as Go's package), one `public final class Calc` (the grammar name in CamelCase) holding everything else as nested types and static methods. Java 21 (records, sealed interfaces, pattern `switch`), `java.base` only; it compiles with `javac -Xlint:all -Werror` and needs no build tool. Users `import calc.Calc;` and, for the nested types, `import calc.Calc.*;`.

| Public name | Purpose |
|---|---|
| `parse<Start>(text[, x][, ParseOptions]) -> T` | Parse the whole input; throws `ParseError` (unchecked) if it has errors (§7.5) |
| `parse<Start>Tokens(List<Token> tokens[, x][, ParseOptions])` | Parse a token sequence produced by an external lexer |
| `ParseOptions` | Immutable: `new ParseOptions().maxErrors(1).maxDepth(n).features(f).levels(l).glrLimit(n).reports(list)` |
| `ParseError` | `errors()`, `diagnostics()`, `value()`, `hasValue()` |
| `check<Start>(value[, x][, levels]) -> List<Report>` | Only with `#[check]` (§3.5) |
| `Level`, `Report`, `DiagnosticInfo` | `Level.DEFAULT` (in `Levels`: keep the check's level), `NONE`, `WARNING`, `ERROR` (`toString()` is `warning`, ...); `Report(level, Optional<Diagnostic> diagnostic, message, loc)` |
| `Levels`, `DIAGNOSTICS`, `diagnosticInfo(d)` | With `diagnostic` declarations: the levels (a mutable class, a `Level` field per diagnostic, `get(index)`, `set(nameOrCode, level)`), an option of the parse functions, and an argument of `check<Start>` (`null`: the check's levels); the table, a `List<DiagnosticInfo>`; a value's entry. Without declarations `Diagnostic` is an empty interface |
| `Features` | A record with a component per feature (enumerated features are enums named after them); `new Features()` is the defaults, `withStd(Std.C17)` and the like change one, `with("std", "c17")` sets one by the spec's names |
| `tokenize(text[, x][, features]) -> List<Token>` | Run the generated lexer; the last token is EOF |
| `start<Start>([x][, features]) -> InputNeeded` | Entry point of the checkpoint API (§8); `Checkpoint` is a sealed interface of `InputNeeded` (`offer(token)`), `Shifting`, `AboutToReduce`, `HandlingError` (`resume()`), `Accepted`, `Rejected` |
| `Env` | Immutable: `state()`, `lookahead()`, `errors()`, `expectedTokens()`, `acceptable(kind)`, `top()`, `pop()` (both `Optional`), `stack()`, `items(state)` (negative: the current one), `production(p)` |
| `toSexp(Object v)` | Canonical S-expression (by the value's run-time class; a top-level `Optional` is shown as its value) |
| `TOK_EOF`, `TOK_NUM`, ... | Terminal numbers (`Token.kind()`) |
| `Externs` | Interface of the `extern` declarations (methods in lowerCamelCase: `parse_hex` → `parseHex`); an implementation throws `ActionError` to report an error at the current rule. Specs without externs have an empty `Externs` and the parameter is left out |
| `Pos`, `Loc`, `NO_LOC`, `Token`, `SyntaxError`, `StackElement`, `LrItem`, `Unit` | Runtime (records; `Token.value()` is null for tokens without a value) |

- **Types.** An enum becomes a Java `enum` with its constants in UPPER_SNAKE_CASE (`Binop.ADD`; `toSexp` still prints `Add`). A variant type becomes a `sealed interface Expr permits Expr.Num, ...` with one `record` per constructor nested in it, so `switch (e) { case Expr.Num(var n, var loc) -> ... }` is exhaustive. The record's components are the constructor's arguments (`f0`, `f1`, ... for positional ones, lowerCamelCase for named ones) followed by the automatic location `loc`, unless the constructor has its own `loc: loc` field, which is then the location. Each record also has a constructor without the location (`new Expr.Num(1)` is at `NO_LOC`), and `equals` / `hashCode` that ignore the automatic location, as in the other targets. The interface declares `loc()` and `withLoc(loc)` (Pact's `at`); `Diagnostic` also `index()`. A record type is a `record`. Nesting keeps constructor names as written: `type Binop` and the constructor `Expr.Binop` do not clash (Go and Python rename the constructor).
- **Values.** `int` is `long`, `float` `double`, `bool` `boolean`, boxed where they are type arguments. `Map<K, V>` is the runtime's persistent `Map<K, V>` (§3.5). Lists are unmodifiable `List`s (`[x, ..xs]`: §6.2; a tail is a `subList` view). Options are `Optional`, never null, so `Option<Option<T>>` works. Tuples are generic records `Tuple2<A, B>` and so on, generated for the arities the spec uses; `()` is `Unit.UNIT`. No generated value is ever null.
- **Naming.** Generated types avoid the names the class uses unqualified (`java.lang`'s, the imported `java.util` ones, the runtime's: `Loc`, `Token`, `Level`, ...) and the class's own name, by appending `_` (a feature `level` gives the enum `Level_`). Record components and extern methods avoid Java's keywords and `Object`'s methods the same way. Internal names start with `ty` / `Ty`.
- **Actions.** Each user action is a static method `tyA<p>(Object[] v, Loc[] l, int b, Loc loc, Externs x)` that reads its symbols at `v[b + i]` (so the fast loop passes its value stack without copying); `tyAction(p, ...)` dispatches with `switch`es of at most 512 cases per method (a method's bytecode is limited to 64 KiB). `backend/java/body.rs` prints the statements of `flow` (§5.1). Calls stay in expressions, also those that can fail, as Java evaluates operands from left to right. A match on an enum or string is a `switch`; on a variant it is a chain of `instanceof` with a name for the record (`e instanceof Expr.Num n_`), as a `switch` on types starts slowly. What comes out of a list, option or tuple is boxed (`Long`), and `==` of two such values goes through `tyEqInt` and the like. `fn` declarations are static methods `tyFn_<name>([x, ][loc, ][reporter, ]...)`. Errors are exceptions: `fail`, `parse_int` and the like throw an internal `TyActionFailure` without a stack trace, externs throw `ActionError`; the runtime catches both where Go recovers its panics, and `tyExternAt` gives an extern in an inlined rule its location, as in Go. A token of an unknown kind is an error as in Go.
- **Tables.** Java limits a method to 64 KiB of bytecode and a class to 65535 constants, so array initializers cannot hold a large grammar's tables (javac would compile one `int[]` entry at a time into the static initializer). The tables have the layout of §6.7 and are compressed with zlib into string constants of Latin-1 characters, one per byte, which `String.getBytes` copies without decoding (base64 took longer to load); `java.util.zip.Inflater` unpacks them and bulk copies fill arrays of the narrowest type. What all configurations share (`TySh`), the lexer (`TyLex`) and each configuration's own tables (`TyTab3`) live in nested holder classes, so the JVM decodes them when they are first used, once and safely for threads. `examples/c/c.polypact` gives a 1.3 MB `.java` file.
- **Text.** The input is a `String`; the lexer runs on its UTF-8 bytes, but `Pos.offset` counts UTF-16 units (§3.6), and the text of a token is a `substring`, which keeps a lone surrogate (messages show it as `\udcff`). `chars`, `char_code` and `char_of` work on code points, not UTF-16 units. `toSexp` formats floats like Python's `repr` from `Double.toString`'s digits, which are the shortest that identify the double since Java 19 except that there are always at least two (`4.9E-324` for Python's `5e-324`: the runtime tries one digit first). Integer operators use Java's `long` arithmetic, which wraps; `/`, `%`, `<<` and `>>` call `tyIntDiv` and the like, which throw the action errors of §3.5.
- **Performance.** `python3 bench/bench.py --only go,rust,c,java` (905 KiB of generated C, `std=c11`; seconds, best of 3, measured on a shared 4-core machine under heavy load, so only the ratios mean much): tokenize Go 0.11, Rust 0.08, C 0.06, Java 0.08; parse Go 0.34, Rust 0.30, C 0.21, Java 0.53. Java is timed after five warm-up runs; its first parse, which loads the classes, decodes one configuration's tables and runs interpreted, takes about 1.9 s.
- **Recursion.** Pact functions are compiled to Java methods, so a structurally recursive function on a very long list can overflow the thread's stack (the JVM's default is about 1 MB; run with `-Xss` or in a thread with a larger stack). Parsing itself is not recursive.
- The runtime lives in `src/backend/java/runtime.java` (members of the class, embedded verbatim). Adding a built-in function or an operator means a case in `Body::prim` or `Body::op` of `src/backend/java/body.rs` (helpers go in the runtime, named `ty...`).

### 6.13 C++ output

`polypact build calc.polypact --target cpp -o out/` writes `out/calc.hpp` and `out/calc.cpp`: C++17, the standard library only, clean with `g++` and `clang++ -std=c++17 -Wall -Wextra -Werror`, and with or without exceptions (`-fno-exceptions` leaves out only the throwing `value_or_throw`). Everything, the runtime included, is in `namespace calc` (the file name, `_` appended to a C++ keyword), so several parsers link into one program; internal names are `static` and start with `ty`/`Ty`. It is a native C++ backend, not a wrapper of the C one.

**Memory.** The parse functions take an `Arena&` from the caller, and the values of a parse live in it:

```cpp
calc::Arena arena;                                 // owned by the caller
auto r = calc::parse_program(arena, text);         // Parsed<calc::Program>
if (r.ok()) use(r.value->main_);                   // nodes point at each other with plain pointers
arena.reset();                                     // drops everything; keeps the memory for the next parse
```

- `Arena` is a bump allocator (blocks from 64 KiB doubling to 64 MiB). It is movable (values stay valid: the memory does not move) and not copyable; `reset()` drops everything but keeps its largest block; one arena may hold the results of several parses, tokenizations and checkpoints. Destructors run only for the few objects that have one (`Map` tables), registered by `make`.
- The input text is copied into the arena once; tokens' texts, strings (`std::string_view`), lists (`List<T>`: pointer and length), variant nodes (`const TyNode*` in the handle) and the diagnostics of reports all point into it. Errors and the messages of reports do not: a `SyntaxError` owns its strings, as does a `ParseError`, so they may be returned, or caught, after the arena is gone. (The spec type `SyntaxError`, the value of the `error` symbol, is an `ErrorValue`, whose strings are in the arena.) Nothing is reference-counted, so copying a value is copying a few words, and freeing a parse is freeing a few blocks.
- **Lifetime rule: a value is valid until its arena is reset or destroyed, and no longer.** Under AddressSanitizer the memory an arena keeps at `reset()` is poisoned until reused, so reading a value after a reset is reported (`use-after-poison`) like reading one after the arena was destroyed (`heap-use-after-free`); `tests/cpp/calc_misuse.cpp` checks both.
- **`Owned<T>`** keeps a value with an arena of its own: `to_owned(v)` makes a deep copy, and `Owned<T>::adopt(std::move(arena), v)` takes over the arena of a parse without one. `*o`, `o->` and `o.get()` refer into the `Owned`, so they do not compile on a temporary one (`to_owned(v).get()`). Copies share the arena through an atomic reference count and may be used and destroyed in different threads; the arena is freed with the last. `o.sub(part)` is an `Owned` of a part, which shares the arena.
- `adopt` and `sub` have a **precondition**: the value is in the arena. Without `NDEBUG` an assertion checks it (`ty_in`, generated for every type: the first pointers of the value, to nodes, lists and maps, must lie in the arena's blocks); strings are not checked, since they may be static.
- **Threads.** Values never change, so threads may read them at the same time, except maps: reading a map may move its table (§3.5), so two threads must not use versions of the same map at once, not even through copies of an `Owned`. An arena is for one thread at a time.
- Constructing values in user code takes the arena too: `Expr(arena, Expr::Num{1})`, `e.with_loc(arena, l)`, `List<Expr>::of(arena, {a, b})`, `m.set(arena, k, v)`, `arena.str(s)`.
- Differences from Rust (§6.5): no borrow ties a value to its arena, hence the check by AddressSanitizer and the assertions.

| Public name | Purpose |
|---|---|
| `Parsed<T, D> parse_<start>(arena, text[, x], const ParseOptions& = {})` | Parse the whole input (`std::string_view`, copied into the arena). No exceptions |
| `parse_<start>_tokens(arena, const std::vector<Token>&[, x], options)` | Parse a token sequence produced by an external lexer |
| `ParseOptions` | `max_errors` (0: 100), `max_depth` (0: 1000), `features`, `levels`, and with `#[glr]` `glr_limit` (0: 200) |
| `Parsed<T, D>` | `value` (`std::optional<T>`; beside errors if recovery (§7.2) or a repair gave one), `errors`, `diagnostics` (`std::vector<Report<D>>`; `D` is `Diagnostic`, or `Unit` without `diagnostic` declarations), `ok()` (neither syntax errors nor error-level reports), `into_result()`, `value_or_throw()` (only when exceptions are enabled) |
| `Result<T, E>`, `ParseError` | A value or an `Err<E>`: `ok()` / `operator bool`, `*r`, `r->`, `r.error()`. All that is wrong, as a `std::exception` that owns what it holds: `errors`, `diagnostics` (with `DiagnosticInfo`s), `what()` (the first error and the number of the others) |
| `check_<start>(arena, const T&[, x][, levels]) -> std::vector<Report<D>>` | Only with `#[check]` (§3.5) |
| `Level`, `Report<D>`, `DiagnosticInfo`, `level_name` | `enum class Level { None, Warning, Error }` (printable with `<<`); `Report { level, diagnostic (std::optional<D>, in the arena), message (std::string), loc }` |
| `Levels`, `DIAGNOSTICS`, `diagnostic_index(d)`, `diagnostic_info(d)` | With `diagnostic` declarations: the levels (`std::optional<Level>` fields, `get(index)`, `set(name_or_code, level) -> bool`), passed in the options (default: none set); the table; a diagnostic's index and entry |
| `std::vector<Token> tokenize(arena, text[, x][, features])` | Run the generated lexer; `Token { kind, value, loc, text }`. (The parse functions make tokens one at a time instead, from a `TySource`, so with `max_errors` 1 the conversion of a token after the first error does not run) |
| `Checkpoint start_<start>(arena[, x][, features])` | Checkpoint API (§8): `Checkpoint` wraps a `std::variant<InputNeeded, Shifting, AboutToReduce, HandlingError, Accepted, Rejected>` (`is<C>()`, `get_if<C>()`, `variant()`), with `offer(token)` and `resume()`; `Env` is persistent (`expected_tokens`, `acceptable`, `top`, `pop`, `stack`, `items`, `production`, `errors`, `lookahead`) |
| `to_sexp(v)` | Canonical S-expression of any generated or built-in type (a top-level option shows its value). It calls the `ty_sexp(std::string&, const T&)` overloads, found by argument-dependent lookup |
| `TOK_EOF`, `TOK_NUM`, ... | Terminal numbers (`Token::kind`), `inline constexpr int` |
| `Externs` | Abstract class of the `extern` declarations: `virtual Result<T, std::string> name(Arena& a, args) const = 0` (scalars and strings by value, others by `const&`); a value returned must live in `a` or be static (`a.str(s)`); `return err("message");` reports an error at the current rule. `x` is a `const Externs&`, which must outlive the checkpoints started with it. Without externs the parameter is absent |
| `Features` | The spec's `feature` declarations: a struct with the defaults, `enum class`es for enumerated features (`Std::C11`), chainable setters (`Features().with_std_(Std::C11).with_gnu()`; C++17 has no designated initializers), and `set(name, value) -> bool` by the spec's names (`f.set("std", "c11")`). A field named after a keyword gets `_` |
| `StackValue`, `value_as<T>(v)` | Semantic values on the stack and in tokens: a `std::variant` of the grammar's value types, those over 32 bytes held by pointer into the arena (`value_as` returns a pointer, null for another type) |
| `Arena`, `Owned<T>`, `to_owned(v)` | The memory of a parse and values that have their own (above); `arena.contains(p)` |
| `SyntaxError`, `ErrorValue` | An error (`loc`, `message`, `expected` (`std::vector<std::string>`), `found`, `to_string()`) and the same as a value in an arena (`ErrorValue::of(arena, e)`, `to_error()`) |

- **Variants** are handle classes holding a `const TyNode*` into the arena; the node holds `Kind`, a `std::variant` of one struct per constructor (`Expr::Num { int64_t f0; }`, `Expr::Binop { Binop op; Expr lhs; Expr rhs; }`), and the location. Constructing a node: `Expr(arena, Expr::Binop{op, l, r}, loc)` (the location defaults to `NO_LOC`); a constructor with its own `loc: loc` field takes its location from it, and `with_loc` (`at`) replaces that field too. Inspection is type-safe: `e.is<Expr::Num>()`, `e.as<Expr::Num>().f0`, `e.get_if<...>()`, `std::visit(f, e.kind())`, `e.index()`; `e.with_loc(arena, l)` is the `at` built-in. A default-constructed handle is empty (a placeholder). Constructor structs whose name would clash with the class or its members (`Kind`, `kind`, `loc`, ...) get `_`. Field types inside the class scope are fully qualified (`::calc::Binop`), since a constructor struct named like a type (`Expr::Binop`) hides it there.
- Types with only nullary constructors are `enum class`es. **Records** are plain structs held by value, defined after the records they contain; a record cannot contain itself through options or tuples (`unsupported` reports it; through a list or a variant is fine). **Lists** are `List<T>`: an immutable slice (pointer, length) of an array in the arena, so copying and taking the tail of `[x, ..rest]` are O(1); `List<T>::of(arena, {a, b})`, iteration, `size()`, `operator[]`, `tail(k)`, `to_vector()`. `[x, ..xs]` uses `Arena::prepend` (§6.2). Strings are `std::string_view`s.
- **Actions** (`cpp/body.rs`) are printed from the lowered code through `flow` (§5.1), as in C: functions `ty_a<n>` returning `bool` that store their value in a `Value&` and leave the error in the context. What can fail is a statement, so that it is done in the order of the spec; the rest are expressions. A `match` is a `switch` on `index()` or an enum, or tests with `is<>()`. A block that a branch leaves early is in braces, with a label after them, since C++ has no jump past the start of a variable. A variable for an option, tuple or record that is a part of a variable refers to it (`const&`); other values are copied, being a few words. A Pact function that cannot fail returns its value, `static T ty_fn_<name>([TyCtx&,] [Loc,] [TyReporter<D>&,] params...)`; others are `static bool ty_fn_<name>(..., T& out)`. They take only what they need of the first three. Integer operators (§3.5) wrap through unsigned arithmetic (no undefined behavior); `/`, `%`, `<<` and `>>` call `ty_int_op`, which reports division by zero, overflow and shift counts out of range like the other languages.
- **Where to add an operator or a built-in**: one that cannot fail is an arm of `Body::prim` in `src/backend/cpp/body.rs`, one that can (`Op::Checked`) of `Body::try_`, usually a call to a `ty_*` helper added to `runtime.cpp`. A new built-in type needs a case in `Cx::ct_q` in `cpp/types.rs` (its C++ type) and a `ty_sexp` overload in `runtime.hpp`, as `Map` has (§3.5).
- **Tables** use the layout of §6.7; their number types are `typedef`s at the top of the `.cpp` file, before the runtime.
- **Runtime.** `runtime.hpp` (public types: `Pos`, `Loc`, `List`, `SyntaxError`, `Result`, `Level`, `Report`, `Parsed`, `ParseError`, the `ty_sexp` templates), `runtime_api.hpp` (included after the generated `Value`: `Token`, `Env`, the checkpoints) and `runtime.cpp` (lexer, LR driver with the fast loop of §6.7, recovery, repairs, GLR, EBNF actions, S-expressions). It is a port of the C runtime's algorithms with the same flat tables (row-displacement lookups), so messages, expected sets, recovery and S-expressions (floats included: shortest round-trip digits, Python's repr) are identical. The fast loop keeps states, values and locations in three parallel arrays and passes the action pointers into them, so no value is moved or copied per reduction; values are a few words (large ones are boxed in the arena), so the stack is cheap. The persistent `Env` of the checkpoint API is a `shared_ptr` linked list whose values point into the arena. No exceptions are thrown on any path.
- **Tests.** Every conformance case of every spec runs through a C++ driver built with `-fsanitize=address,undefined -fno-sanitize-recover=all` when the compiler can link them (`CXX=clang++` selects clang), plus `tests/cpp/calc_api.cpp` (typed results, `std::visit`, errors, constructors, checkpoints, several parses in one arena, `reset`, moving an arena, `Owned` outliving its arena, in several threads and with values of another arena, errors outliving the arena), `tests/cpp/calc_misuse.cpp` (the lifetime rule under ASan) and the `check_api` test. The conformance driver also checks copies: for each accepted value, `to_owned` is taken, the arena is destroyed, and the copy must print the same S-expression.

## 7. Error recovery

Principle: **recovery results must not depend on the language.** Cross-language tests guarantee that all the languages return **the same error list and the same AST** for the same input. Only deterministic recovery algorithms are used, and they live entirely in the runtime.

### 7.1 Levels

| Level | Approach |
|---|---|
| L0 | Go on after an error to find more, without a value (§7.5); each is a structured error (location, found token, expected tokens) |
| L1 | **yacc-compatible `error` symbol** (below) |
| L2 | **Automatic repair** (search over token insertions, deletions, replacements; `#[repair]`, §7.3) |
| Aux | **Automatic error messages** derived from the automaton (§7.4) |

### 7.2 L1: the `error` symbol

```rust
rule stmt =
  | e=expr ";"        -> Expr(e)
  | e=error ";"       -> Bad { loc: e.loc, msg: e.message }
```

- Binding `error` gives a value of the built-in record type **`SyntaxError`**:
  ```rust
  type SyntaxError = { loc: loc, message: string, expected: List<string>, found: string }
  ```
- Whether the AST has error nodes is up to the user, who adds a constructor to the ADT (`Bad` above). Error nodes go into the tree **without giving up type safety**.
- The driver behaves like bison:
  1. Record the error, unless fewer than 3 tokens have been shifted since the previous error (then the report is suppressed).
  2. If no token has been shifted since the last recovery, discard the lookahead (at end of input: give up).
  3. **Default reductions**: while the top state can only reduce by a single production, reduce, so a phrase completed just before the error (e.g. the previous statement) is kept. This is done only before anything has been popped.
  4. Pop the stack until a state that can shift `error`; if the stack is exhausted, give up.
  5. Shift `error` and continue with the lookahead. Steps 2–5 repeat until a token fits, so input is discarded one token at a time.
- **Value and location of `error`**: the value is the most recently reported `SyntaxError` (also while reports are suppressed and while tokens are being discarded), so `e.loc` is where the error was detected. `$loc(e)` spans everything the error symbol replaced: the popped stack entries, the offending lookahead and the discarded tokens.
- **Lexical errors**: the lexer skips one character and passes an `error` token (kind 1) whose value is the `SyntaxError`. The parser records it once (never suppressed). If the state can shift `error`, the token is shifted as the `error` symbol; otherwise recovery starts and the token is consumed. Conversion failures in token conversion functions (e.g. integer overflow) are handled the same way.
- **Action errors** (`fail(message)`, `fail(message, loc: l)`, `parse_int` failure, ...) work like bison's `YYERROR`: the error is recorded (never suppressed), the right-hand side of the failed reduction is popped and recovery continues from step 2.
- Recovery always terminates: every round either consumes input, or shifts `error` with `err_shifts = 3`, after which a failing lookahead is discarded.
- **Brackets.** Discarding tokens does not run past the end of what has the error. This is looked at right after a recovery (nothing shifted since, and no bracket opened in the tokens discarded since), before the lookahead is discarded:
  - **The brackets are closed.** `{ a = 1; b = = 2 } c = 3;` with `stmt = ... | error ";"` must not lose the `}`. If the lookahead is a closing bracket (§7.4), the entries of the stack above and including the `error` symbol are popped, up to the one from which the closing bracket can be shifted, and the parse goes on there.
  - **The brackets are not closed.** `x = (a b; y = 2;` with `expr = ... | "(" error ")"` would drop everything up to the next `)`, as yacc and bison do. But a `;` cannot be in these brackets. So the parser leaves them, for the nearest entry of the stack that can shift `error` and then the lookahead, here that of `error ";"`; a closing bracket may also fit without `error`, so in `{ x = (a b }` the block ends at the `}`.
  - **What can be in brackets** is found from the grammar, for each state entered on an opening bracket: the tokens that can come before the closing one, not counting those in brackets within them (`ErrorInfo::inside`). In `for (a b; c)` and in a block, a `;` can be there, so the parser stays and looks for the end of the brackets. The closing one of the brackets themselves always belongs to them. So the parser leaves only at a token that is wrong there in any case.
  - If there is no such entry, the token is discarded. All this takes at most 1000 steps for a token.

### 7.3 L2: automatic repair

In the spirit of grmtools' CPCT+, the parse functions look at a syntax error for a **cheapest repair** at the error point: delete some of the next tokens, then insert symbols, so that the parse goes on. With `#[repair]` they do so first, the repaired parse has a value, and only when there is no repair does L1 (§7.2) take over. Without it, repairs come after L1 and only serve to find more errors (§7.5); they may then insert any terminal but end of input and `error`, and no nonterminals.

```rust
#[repair]
grammar Calc

#[missing = "_"]
token IDENT(string) = /[a-z]+/

#[missing = Missing]
rule expr = ...
```

- **What can be inserted**: tokens without a value, valued tokens with a `#[missing]`, and nonterminals with a `#[missing]` (inserting `expr` stands for a whole phrase: `1 + ;` becomes `Bin("+", Num(1), Missing)`). Valued tokens and nonterminals without `#[missing]` are never inserted, which keeps repairs type-safe. `error` and end of input are never inserted; end of input is never deleted.
- **`#[missing = e]`** on a token or rule `SYM`: `e` is an action with no bindings, checked against the type of `SYM` (a token or a rule, not `#[inline]`). It is evaluated when the repair is applied, with `$loc` the empty location at the first token kept. Internally it is the action of a hidden rule `#[missing] SYM` with one empty production, which is in no state. An action error there (e.g. `fail(...)`) cancels the repair.
- **Search** (identical in every language):
  - Cost 1, 2, then 3 (the number of edits). For each cost, the number of deletions goes from 0 up (so insertions are preferred), and the deleted tokens are always the next ones.
  - Insertions are enumerated depth-first in a fixed order: nonterminals with `#[missing]` first (whole phrases read better than a single token), then terminals, each by number. Of the sequences of the smallest cost that pass, the one with which the parser gets furthest in the next 12 tokens wins, or else the first.
  - The search ends at once with a candidate that gets to the end of these tokens.
  - A candidate passes if the next 3 tokens after it (fewer at the end of input) are all accepted, or the input is accepted earlier. The simulation runs on states only, with the LR tables, so no action runs during the search.
  - Every simulated shift and reduction costs one unit of a budget of 4000 per error, so that a deep stack or many candidates cannot take long; when it runs out, the best candidate so far is taken. The tokens looked at end at a lexer error token.
- **Report**: the error is recorded as usual (L1's suppression rule included), with `#[repair]` with the repair added to its message: `expected ";" at end of input (repaired by inserting ";")`, likewise `(repaired by deleting "let")` and `(repaired by replacing NUM with ",")`. Inserted symbols are then offered (terminals) or pushed with their `goto` (nonterminals), and parsing goes on.
- A repair is tried only for a syntax error at a token (not for lexer error tokens, action errors, or while inserted symbols are still pending). An action error is one whose lookahead has an action in the state.
- **Termination**: the search runs no action, so an action may fail between a repair and the first token kept (an empty rule, say, that always fails). The parser would then be back at the same token and find the same repair for ever. So an error at the first token offered after a repair is not repaired, but recovered from: L1 discards the token at its second try, so each token is reached by at most one repair (`tests/cross/repair_fails.polypact`).
- The checkpoint API is unchanged: `HandlingError.resume()` still performs L1; the repair lives in the loop of the parse functions.
- How a GLR parser repairs is in §6.8. `#[missing]` without `#[repair]` is warned about.
- Tests: `tests/cross/repair*.polypact` (cross-language) and `tests/ui/repair_*.polypact`.

### 7.4 Automatic error messages

`SyntaxError.message` is built from the LR automaton, so a parser gets readable messages without any extra input. Everything that depends only on the state is computed at generation time (`grammar::errors`) and embedded as per-state tables; the runtime adds what needs the actual stack. All the runtimes compose the message the same way, so messages are identical across languages.

| Input (C11) | Message |
|---|---|
| `int x = ;` | `` expected an initializer after `=`, found ";" `` |
| `if (x) else y();` | `` expected a statement after `if (...)`, found "else" `` |
| `return 1 }` | `expected ";" before "}"` |
| `g(1, 2;` | `expected ")" before ";"; "(" at 1:17 has no matching ")"` |

- **Categories.** The expected tokens are grouped into the rules the state is about to parse: if FIRST(N) of a rule N after the dot of a closure item is included, those tokens are shown as N's name (`an initializer`), nearest to the kernel first; categories contained in another are dropped, and rules with a single FIRST token are shown as that token. `list(X)`, `option(X)` and the like are named after X. A rule's name is derived from its identifier (`assignment_expression` → `an assignment expression`) unless the rule gives one with an attribute, `#[name = "an expression"]`. C11 names all its expression levels `an expression`. With more than 8 alternatives the list is left out.
- **Context.** From the kernel item with the longest prefix, what was just read: literal tokens as their text, everything else as `...`, leading `...` dropped (`` after `if (...)` ``). Omitted if nothing but `...` remains.
- **Missing token.** At parse time every expected token is tried as an insertion: if exactly one lets the parser go on to take the lookahead (simulated on states only), the message is `expected ";" before "}"` (or `at end of input`). A state whose expectation is exactly one category keeps the category message instead (`` expected a statement after `if (...)` ``, not `expected ";"`).
- **Unclosed brackets.** Bracket pairs are inferred from the grammar, not from token text: terminals a, b nest like brackets in every production containing either (as many b as a, no b before its a). Each terminal takes one role; wider pairs win, so `( x , y )` pairs `(` with `)`. C gets `( )`, `[ ]`, `{ }`; calc also gets `let`/`in`, `if`/`then`, `def`/`;`. `polypact states` lists them. At parse time the stack is scanned for the innermost opening bracket without its closing one; if inserting that closing bracket would fix the error, the message gets `; "(" at 1:9 has no matching ")"`.
- Otherwise: `expected <description><context>, found <token>`, or `unexpected <token><context>` when there is no usable description.
- `SyntaxError.expected` and `found` list the terminals one by one.
- **Only what can follow.** The row of a state may list tokens that would be errors too: a state stands for several canonical LR(1) states, and is split only where an *action* depends on it (§4.1), so it has reductions on tokens that fail after them. The runtime therefore tries each token of the row on the states of the stack, without actions or values: it is expected if it is shifted after its reductions. `expected`, the description, the missing token and `env.expected_tokens` and `env.acceptable` (§8.2) all rest on this one test, so they agree.
  - The categories of a state (names, and the terminals each stands for) are tables; the description is put together when an error is found. A category stands for its tokens only if all of them can follow, else those that can are named one by one. Categories come from rules after the dot, whose first tokens always can, but for what precedences and `#[when]` have removed; so what is dropped is nearly always a lookahead of a reduction. The limit of 8 alternatives counts what is left.
  - A token is tried for at most 1000 reductions; then it counts as possible. Without a limit, every error under a deep stack would cost a walk to its bottom for each token.
  - A guard is not evaluated: a hidden terminal counts if it could be shifted (§3.6).
  - GLR: a token is expected if any stack takes it. The graph still has the nodes from before the reductions of the wrong token, and the tokens are tried from these, so the set is exact. The categories are those of all stacks.
- **What is still inexact: a token may be missing.** The reductions made before the error was found have left out some alternatives. No token is listed that would fail. `src/interp/rt/expected_tests.rs` compares the sets with brute force (each token at the place of the error) on random inputs with 3600 errors in c.polypact: 2.4% lack a token; 48% of the rows had one too many. In the other specs of the test up to 6% lack one, and none in GLR.
- **Not done: trying the tokens on the stack as it was before those reductions**, which would make the LR sets exact too. The fast loop overwrites that stack. To rebuild it, the loop would have to note the production of each reduction since the last shift: a store and an addition per reduction, 3.7% more instructions in C on the input of `bench/bench.py` (7.74 M to 8.03 M with 40 functions, under callgrind). The checkpoints of the API have the old stack at no cost, but then the first error of a parse, which the fast loop finds, would have another set than the later ones.

### 7.5 The parse functions

There is one function per start rule (and one for tokens). It goes on after an error, as a compiler should report all errors at once, and it fails if there was one.

- **Order.** At an error, the first of these that applies: a repair with a value (`#[repair]`); the end of the brackets, then `error` (§7.2), if a rule has it; else the parse goes on **without a value**: it leaves out the token of a lexical error, counts a failed action as done, or makes a repair whose tokens have no value.
- **No value, no action.** What has no value on the stack is marked as void, and so is every phrase with such a part; its action does not run. So actions never see a value that is not in the input, and there are no follow-up errors from made-up values. A parse that went on like this has no value at the end, also if it recovers with `error` later.
- **`max_errors`** (default 100) bounds the errors, and with them the time after errors: with 1, nothing is done to go on. Errors are counted as they are recorded, in a list that shares its tail, so that n errors take linear time.
- **The result.** Syntax errors and the reports of `#[check]` are kept apart; the parse fails if there is a syntax error or an error-level report. A value is there beside syntax errors if the parser never had to go on without one, and always beside reports. How this looks depends on the language: `Parsed<T>` in Rust and C++, with `into_result()`; `(T, error)` in Go; an exception in Python, Java, TypeScript and OCaml; `false` in C. The message in one line is the first error and the number of the others.
- **Options** are named arguments in Python and OCaml, and a value `ParseOptions` whose zero is the default elsewhere: `max_errors`, `max_depth` (§6.7), `features`, `levels`, `glr_limit`, and `reports`, a list for the reports, where a successful parse gives nothing but the value.
- **GLR parsers** do the same on all their stacks (§6.8), but their actions run at the end.
- **Not here:** the checkpoint API leaves going on to its caller, but for `resume` of `HandlingError` (§7.2).

### 7.6 Messages in other languages

```rust
locale ja =
  | "expected {0}, found {1}" -> "{0}が必要ですが、{1}があります"
  | "an expression" -> "式"
```

- **Keys are the English texts**: the templates of the runtimes (`elab/locale.rs` lists them), the names of rules and tokens, the messages of `fail` and of reports. So a spec needs no identifiers for its messages, and without a translation the English text is there. Entries come from any number of declarations, also in imported files.
- **Every message is made of templates**, also in English and without locales: `ty_msg("expected {0} after {1}, found {2}", ...)`. What depends on the state only (the names of categories, the context) is a table, as before, but the context is the text alone (`` `if (...)` ``), not ``after `if (...)` ``. Lists are put together from two templates, `"{0}, {1}"` and `"{0} or {1}"`.
- **The source of a message.** In a parser with locales, an error keeps beside its message the *source*, a string with its template and arguments apart: `\1 t \3` is the message t, and `\1 t \2 a \2 b \3` the template t with the arguments a and b, which are sources too. What is outside of these is not translated; `\1` to `\4` in it are written as `\4` and `A` to `D`. The English message is made from it at once, and the others on request (`ty_render`), so errors know no language. A structure of nodes would say the same with a type of its own in every target, in arenas for some.
- **Messages of the spec.** The elaborator turns the argument of `fail` and of reports into its source (`Elab::message_sources`): a chain of literals and values becomes a template, `if` and `match` have one in each branch, and a function that gives a message gets a second version, `f_message`, that gives its source. The result is an expression like others (`++` on strings, and the built-in `quote`), so the backends print it without knowing about locales. An argument is translated only if it is text of the spec: what comes from the input is never looked up.
- **No cost without locales.** The runtimes have the code for sources between `#if locale` and `#end`, and `backend::select` leaves it out if a spec has no locale: the errors have no other field, and the tables are the same. The English message goes through a template then, too, which takes a small part of what an error costs (its expected tokens). The interpreter always has it.
- **Checks.** Missing translations and translations of nothing are warnings, since what is not translated stays English; an extern may make any message, so with externs there is no warning of the second kind. A placeholder that is not in the message is an error, one that is left out a warning. The levels of reports and `line:col` are not translated.
- **Tests.** `tests/cross/locales.polypact` in all targets: every message in English and in two locales.

### 7.7 Input of another dialect

`requires std >= v2` in place of `unexpected token`: with features (§3.7), a syntax error may only mean that the text is of another configuration.

- **When.** The parse with the chosen features runs as ever. If it finds an error with a `found`, that is one that no action made, the text is read again with the tables of other configurations, one after the other, until one takes all of it. Nothing is tried for tokens given by the caller.
- **Order.** The nearest first (`grammar::dialects`): by the number of features set back (off, or to an earlier value), then of booleans turned on, then of steps to later values. Configurations with the same tables and lexer count once. At most 16 are tried, which bounds the time after an error; C's 10 configurations are all tried.
- **What is reported.** A phrase that the chosen dialect does not have need not be a reason: dialects often restructure a rule (`#[when(c23)] a? b | #[when(!c23)] b`), and an alternative that only has a twin with another condition is nothing the text needs. The reasons are where the chosen dialect cannot go on, so its tables read the text too:
  1. The other dialect reads the text, and keeps its tokens and the phrases of productions that the chosen dialect does not have (`TyPhrase`), inner ones first.
  2. The chosen tables read the tokens. Where they fail, the reason is the innermost phrase with this token, or up to it, whose nonterminal the chosen parser can take where the phrase begins. It counts as read then, and the parser goes on after it.
  3. Each such phrase is explained: the condition of its production is reported at the token that failed, that of a token in it at the token, and each nonterminal in it is read like the text in 2, from a state with a goto on it, since what is in there may need something too. A nonterminal that the chosen dialect does not have at all is explained by its own phrase, but the condition of this counts only if the token is in it.

  So `for (int i ...)` is reported at `int`, and `x ? : y` at the `:`. Of conditions at the same place, only the strongest counts, by a name if there is one: `#[name]` on the alternative, or the token. At most 100 places are reported.
- **Why the text is read again from the top.** The first version asked for each phrase, when it was reduced, whether the chosen tables can read it as the same nonterminal. But whether a phrase is one that the text needs depends on what is around it, so it gave reasons that were none: for `case 1:` in C17 a condition of C23, whose labels are built in another way.
- **What it does not find.** Inside a phrase whose nonterminal the chosen dialect does not have, only the place that failed and tokens that it does not have are reported: there is nothing to compare the rest with. In C89, for example, a declaration after a statement is one place for the block.
- **One table of conditions** (`Dialects::conditions`): what needs it, its text and the configurations where it holds. Productions, terminals and lexer states that accept such a skip have its number.
- **The result.** The errors are these reports, in the order of the text, with those that actions made. The value stays that of the strict parse. With the option `lenient`, a level, the text is parsed once more by the other configuration, now with actions, and the reports are diagnostics of this level before those of the check.
- **Reading runs no actions**, only the conversions of tokens, with two exceptions. With effects (§3.8), what a token is may depend on the states of the handlers, so the text is read with the steps of the checkpoint API, whose actions run, and an error of one is an error; the tokens that the chosen tables read are those that the guards chose. And in a GLR parser the best reading is known only when the ambiguities are resolved, so the parser runs as it is, and notes what the chosen reading is made of. There every production with a false condition counts, without the test above.
- **Skips** are no tokens, so if a dialect takes the text, and there are skips with conditions, the text is read once more by its lexer alone, and by that of the chosen one (`TySkip`). What both skip needs nothing, whichever declaration does it: `skip /[ \t]+/` beside `skip / +/`, or a comment that only the other dialect could nest. A comment that is a lexical context is one place, where it begins. These scans remember what they looked at in vain, as the lexers do, so they are linear (§6).
- **The work is linear**, but for a constant. Phrases contain each other, and a sum of n terms has n that begin at the same place, each with all of the smaller ones. So each phrase is explained once, though many parts of the text have it (once more, if it was found without the token that fails first), and at most 1000 times a part is read. (Without that the time doubled with each term.) `tests/growth.rs` measures it.
- **Alternatives.** One automaton for all configurations, with the conditions on its edges, would need one parse, but it has the conflicts of all dialects at once: C17 with K&R definitions and C23 cannot be merged. Guessing from the state of the error (`would this token fit in another table`) fails where the error comes late, as with `inline` in C89, which is a name there.
- **On by default**, as it costs nothing before an error, and little space. The runtimes have the code between `#if dialects` and `#end`, so parsers of other specs do not have it. For the C grammar (10 configurations) the generated files grow by about 1 % in C, C++, Go, OCaml and Rust and by about 2 % in Python, TypeScript and Java (compiled C: 21 KB of 1.63 MB). The C parser with 905 KB of input: 0.10 s without an error, as before; 1.4 s with an error at the very end that is right in another dialect (0.33 s for the strict parse alone); 2.7 s if it is wrong in all, about 0.25 s for each of the 9 others. That grammar has effects; one without them, which is read without actions, took 0.19 s and 0.32 s for the same.
- **Checked against gcc** (13, `-std=... -pedantic-errors`) with 39 small programs of one feature each, in C89 to C23: 162 of 195 are accepted or rejected alike. In the others the C grammar takes more on purpose, such as `_Bool` or `_Generic` in every standard. The places reported are nearly all the same.
- **Tests.** `tests/cross/requires.polypact`, and all specs with features, in all targets: the drivers print the lenient parse too.

## 8. Interactive API (like Menhir's incremental / inspection API)

The parser is exposed as a **value**, not a loop. Uses: editor integration, completion, custom error recovery, multi-line input in a REPL.

### 8.1 Checkpoints

```
start_<rule>() -> Checkpoint
Checkpoint =
  | InputNeeded(env)                 -- needs the next token
  | Shifting(env_before, env_after)  -- about to shift (observation point)
  | AboutToReduce(env, production)   -- about to reduce (observation point); without a lookahead
                                     --   if the state only reduces (§6.7)
  | HandlingError(env, error)        -- an error was detected; intervention point
                                     --   error: the error reported by this step (None if suppressed / already reported)
  | Accepted(value, errors)
  | Rejected(error, errors)          -- recovery failed; error is the first reported error
offer(checkpoint, token) -> Checkpoint   -- only on InputNeeded
resume(checkpoint) -> Checkpoint
```


- **`env` is persistent.** The stack is a linked list with shared tails, so a saved `env` lets you return to that point in O(1) (backtracking, speculative parsing).
  - Python: linked list of tuples (implemented)
  - Go: immutable linked list
  - C: linked stack allocated in an arena, freed with the arena
  - Rust: `Rc` linked list of frames whose values live in the arena the checkpoint borrows (`Checkpoint<'a>`, §6.5)
  - C++: `shared_ptr` linked list (the values in it point into the caller's arena)
- The ordinary `parse()` is the loop "on `InputNeeded` offer the next token from the lexer, otherwise `resume`". L1 recovery is implemented as a handler of `HandlingError`: `HandlingError.resume()` performs one L1 recovery round (§7.2) and returns `Shifting` (of `error`) or `Rejected`. A caller that wants to stop at the first error simply does not resume it.
- `env.errors` is the list of errors reported so far; it is part of the persistent state.

### 8.2 Inspection

```
acceptable(env, token) -> bool               -- would this token be accepted? (for completion)
expected_tokens(env) -> [Terminal]           -- the acceptable ones (§7.4)
top(env) -> Option<StackElement>                  -- top of stack (state, symbol, value, location)
pop(env) -> Option<Env>
state_items(state) -> [(Production, dot)]    -- LR(0) items of the state
production_rhs / production_lhs / symbol_name
```

- Semantic values on the stack are untyped, or typed by a check when they are read: `object` in Python, `any` in Go, `unknown` in TypeScript, `Object` in Java, `void *` in C and `Obj.t` in OCaml; `Value` in Rust (`v.get::<T>()`) and C++ (`value_as<T>(v)`).
- The Core IR keeps the kernel items of each state for this (§5).
- In Python: `env.acceptable(kind)`, `env.expected_tokens()`, `env.top() -> StackElement | None`, `env.pop() -> Env | None`, `env.stack() -> list[StackElement]` (bottom to top), `env.items(state=None) -> list[LrItem]` (kernel items; `str(item)` prints `expr -> "(" . expr ")"`), `env.production(p) -> Item` (production `p` as a completed item, for `AboutToReduce.production`), `env.errors` (the other targets have the same in their own spelling, §6). `StackElement` is `(state, symbol, value, loc)`; `symbol` is the display name of the grammar symbol, including helper symbols created by EBNF expansion (e.g. `list_rev(stmt)`).

### 8.3 Example (Python)

```python
cp: calc.Checkpoint = calc.start_program()
tokens = calc.tokenize(src)
while not isinstance(cp, (calc.Accepted, calc.Rejected)):
    if isinstance(cp, calc.InputNeeded):
        tok = next(tokens)
        if not cp.env.acceptable(tok.kind):
            suggest(cp.env.expected_tokens())   # completion or error message
        cp = cp.offer(tok)
    elif isinstance(cp, calc.HandlingError):
        log(cp.error, cp.env.stack())           # inspect, then let L1 recovery run
        cp = cp.resume()
    else:
        cp = cp.resume()
```

## 9. Implementation (Rust)

```
polypact/
  src/
    span.rs, diag.rs      locations and diagnostics (human-oriented and one-line rendering)
    lexer.rs, parser.rs   lexer and recursive-descent parser for .polypact (recovers per declaration)
    ast.rs                spec AST
    elab/
      mod.rs              declaration collection, name resolution, grammar checks
      types.rs            type table, unification, built-in functions
      expr.rs             bidirectional type checking of actions and function bodies
      funs.rs             `fn` declarations and the structural recursion check
      effects.rs          effects, handlers and guards of terminals (§3.8)
      texpr.rs            typed actions (input to the lowering)
      exhaust.rs          exhaustiveness and redundancy checking
      checks_tests.rs     tests of inference, exhaustiveness and structural recursion against their definitions
      contexts.rs         lexical contexts, kept skips and the lexer DFAs (§3.6)
      features.rs         features, `#[when]` conditions and configurations
      params.rs           expansion of parameterized rules and groups
      std.polypact         the standard parameterized rules (§3.4)
    lexgen/
      regex.rs            regex parser, sets of bytes and of characters, their UTF-8 sequences
      unicode.rs          Unicode property and script tables (generated by scripts/gen_unicode.py)
      mod.rs              NFA → DFA → minimization on whole characters, reference longest-match
    grammar/
      mod.rs              EBNF / #[inline] expansion, grammar IR
      ielr.rs             IELR(1): splits the LALR states that would not do what canonical LR(1) states do
      lalr.rs             LR(0), DeRemer–Pennello, conflict resolution and reports
      chains.rs           folds chains of reductions that only pass a value on, for a parsing loop (OCaml, §6.10)
      classify.rs         what to do first with a token that may be a guarded terminal (§3.6)
      table_tests.rs      tests of the tables by their behaviour, and against a canonical LR(1) construction
      counterexample.rs   counterexamples and ambiguity proofs for conflicts
      cycles.rs           which nodes of a graph are on a cycle
      errors.rs           automatic syntax error messages (§7.4)
      dot.rs              Graphviz drawings of the LR automaton, the rules' references and lexer DFAs
    backend/
      mod.rs              naming shared by all languages (TokenKind names, ...)
      output.rs           the names of the output that `--opt module=...` and the like set
      layout.rs           the table layout of all backends and `polypact run` (§6.7)
      <target>/style.rs   how the target spells public names (`emit::names`)
      python/mod.rs       Python emitter (body.rs: functions and actions, also of the extension; types.rs: types)
      python/cython.rs    the extension module of `--cython`
      python/speedups.pyx its runtime
      python/runtime.py   Python runtime (embedded in the output); some.py: the class for options in options
      go/mod.rs           Go emitter (body.rs: functions and actions; types.rs: types and S-expressions)
      go/runtime.go       Go runtime (embedded in the output)
      rust/mod.rs         Rust emitter (body.rs: functions and actions; types.rs: types, S-expressions and copies)
      rust/runtime.rs     Rust runtime (embedded in the output)
      c/mod.rs            C emitter; c/body.rs prints actions and functions, c/types.rs types and helpers, c/expr.rs
                          has the operators of C and C++
      c/runtime.h, runtime_api.h, runtime.c
                          C runtime (prefixes substituted, embedded in the output)
      ocaml/mod.rs        OCaml emitter (body.rs: functions and actions; types.rs: types and S-expressions)
      ocaml/runtime.ml, fast.ml
                          OCaml runtime and its parsing loop (embedded in the output)
      ts/mod.rs           TypeScript emitter (body.rs: functions and actions; types.rs: types and S-expressions)
      ts/runtime.ts       TypeScript runtime (embedded in the output)
      java/mod.rs         Java emitter (§6.12) (body.rs: functions and actions; types.rs: types and S-expressions)
      java/runtime.java   Java runtime (members of the generated class, embedded in the output)
      cpp/mod.rs          C++ emitter (body.rs: functions and actions; types.rs: types, S-expressions and copies)
      cpp/runtime.hpp, runtime_api.hpp, runtime.cpp
                          C++ runtime (embedded in the output, in the grammar's namespace)
    interp/
      mod.rs              `polypact run`: S-expressions, tracing, externs, levels (§6.9)
      cst.rs              concrete syntax trees, `--cst`
      machine.rs          runs the lowered actions
      map.rs              persistent maps
      oracle.rs           an evaluator of the typed actions, for tests of the lowering
      nested.rs           runs functions as `emit` says to print them, for tests
      rt.rs               the Rust runtime included with closures as actions, tables built at run time
      rt/expected_tests.rs  expected tokens against brute force (§7.4)
    generate.rs           `polypact generate`: random valid inputs from the grammar (§10)
    fmt/
      doc.rs              Wadler-style document algebra and renderer (aligns trailing comments)
      comments.rs         the comments of a spec, between its tokens
      printer.rs          the formatter: AST (with the source's spellings, parentheses and comments) to a document (§3.10)
    lower/
      mod.rs              typed actions → action IR (§5.1)
      clean.rs, flags.rs  removes what is not used; what functions do
      random.rs           random specs, for tests
    ir/
      mod.rs, tree.rs     the backend IR (§5, docs/IR.md) and its S-expression / JSON dumps
      code.rs, text.rs, verify.rs
                          the action IR, its text form and its invariants (§5.1)
      facts.rs            facts about types, for backends
      nesting.rs          which productions nest values deeper (§6.7)
    emit/                 what backends share to print the action IR: nest, flow, matching, moves, names (§5.1)
    imports.rs            `import`: finding, reading and joining the files (§3.1)
    files.rs              writing files (temporary file and rename) and private temporary directories
    plugin.rs             the Backend trait for external backends; `build -t <added target>`
    conformance.rs        `polypact conformance`: the cross tests' cases through any backend's driver
    cli.rs                `polypact::cli::main_with`; the commands themselves are in main.rs (kept
                          at that path, included as a module of cli)
    main.rs               CLI: check / dump / lex / states / graph / build / run / test / generate / fmt / ir / conformance
    bin/polypact.rs        the binary: `main_with(vec![])`
  tests/ui/               UI tests for diagnostics: *.polypact with the expected *.stderr (BLESS=1 updates them)
  tests/effects.rs        effects and guarded terminals in the interpreter
  tests/python.rs         Python end-to-end tests: generate → run with python3 → mypy --strict
  tests/python/           specs and test scripts for the end-to-end tests (calc, feat, recover, externs, options, kinds, c_pp, cpp17)
  tests/cross.rs          cross-language conformance (Python vs Go, Rust, C, OCaml, TypeScript, Java, C++ and `polypact run`) and per-language API tests
  tests/generate.rs       every generated input of every spec parses; the `polypact generate` command line
  tests/common/           what the tests share: tools, slots, kept builds, Cython extensions
  tests/zz_tools.rs       the last test program: lists what was skipped for want of tools
  tests/run.rs            the `polypact run` command line
  tests/depth_limit.rs    the limit of nesting as each target takes it (§6.7)
  tests/hostile_specs.rs  specs made to take long; tests/tool_fuzz.rs mutates those of the repository
  tests/bytes.rs          input that is not valid UTF-8, in C, C++, Go and OCaml
  tests/kinds.rs          tokens of kinds that the grammar has not, in C, C++ and Rust
  tests/lean.rs           checks the proofs in proofs/, and compares their model of Pact with the interpreter and the checks
  tests/docs.rs           runs every spec, program and command of README.md, docs/tutorial* and docs/reference
  tests/ielr.rs           the tables against canonical LR(1) tables, on random and textbook grammars and the specs
  tests/layout.rs         the shared table layout decodes to the LR(1) tables and lexers of every spec; a grammar that needs 32-bit cells
  tests/conformance.rs    `polypact ir` dumps, `polypact conformance`, and the reference backend in examples/backend-plugin
  tests/cross/conformance.manifest
                          the cross specs and how their cases are made, for `polypact conformance`
  examples/backend-plugin/ the reference external backend (`pyref`): a separate crate using `main_with`
  tests/fmt.rs            `polypact fmt` keeps comments and meaning, is idempotent, and the specs are formatted
  tests/cross/            hand-written inputs (*.inputs) and specs used only by the conformance tests
  tests/go/, tests/rust/, tests/c/, tests/ocaml/, tests/ts/, tests/cpp/
                          API tests for the generated calc parser (go test, rustc --test, gcc / g++ with ASan/UBSan, ocamlopt, tsc + node); tests/ts/ also has TypeScript map tests; tests/ocaml/ also has the integer-mode test (ints.polypact); tests/cpp/ also has the arena lifetime misuse test
```

Still a single crate with no external crates. Splitting it into `polypact-core` and `polypact-backend-*` is deferred until the crate gets hard to navigate.

## 10. Testing strategy

- Unit tests: regexes, DFA (state count after minimization, longest match, shadowed-token detection), lexing
- UI tests: one `.polypact` per diagnostic scenario paired with the expected `.stderr`
- Cross-language conformance tests (`tests/cross.rs`; OCaml runs twice per spec, with `int=int64` compared exactly and with its default 63-bit `int` compared case by case by `compare_native`, which lets a case differ only by an overflow error where an integer beyond 63 bits is involved, and `ocaml_ints` checks the overflow errors of the default mode):
  1. Each backend also generates a function converting the AST to a **canonical S-expression**.
  2. The same inputs are parsed in every language. For each input the driver prints: whether there is a value, its S-expression, every error (as a `SyntaxError` S-expression), the result with `max_errors` 1, and the token kinds and locations. The outputs must be byte-identical.
  3. Inputs are the hand-written cases in `tests/cross/<spec>.inputs`, 400 random token sequences per spec (fixed seed), mostly erroneous, which exercises recovery, and generated valid inputs (below). For the first two the output must also match `tests/cross/<spec>.expected` (`BLESS=1` updates it), so a change in every language at once is caught too. Specs: `examples/calc/calc.polypact`, `tests/cross/strs.polypact` (an `extern` conversion that reports errors), `tests/python/feat.polypact` (every action-language feature, externs), `tests/python/recover.polypact` (error recovery), `tests/cross/glr.polypact` (GLR: `#[prefer]`, ambiguities, empty rules), `tests/cross/glr_recover.polypact` and `tests/cross/glr_repair.polypact` (GLR parsers after errors), `tests/cross/dialects.polypact` (features), `tests/cross/lexdialects.polypact` (tokens and skips that depend on features), `tests/cross/params.polypact` (parameterized rules), `tests/cross/unicode.polypact` (Unicode classes), `tests/cross/nuls.polypact` (NUL characters), `tests/cross/repair.polypact` (L2 repairs and `#[missing]`), `tests/cross/shapes.polypact` (tuples, all kinds of options), `tests/cross/names.polypact` (tokens whose texts are no names in some target, a start rule without the check of the other), `tests/cross/reserved.polypact` (400 names that mean something in some target, for everything a spec names; it says which it leaves out), `tests/cross/optstart.polypact` (start rules whose values are options of options), `tests/cross/hostile.polypact` (strings and messages that try to leave the literals and comments of generated code), `examples/c/c.polypact` (a large grammar with features, in three dialects; its inputs use no typedef names), `examples/c/c_pp.polypact` (two start symbols) and `examples/cpp17/cpp17.polypact` (a large GLR grammar).
  4. The interpreter (`polypact run`, §6.9) runs every case first; its output is the one the targets are compared with. The targets of a spec are built and run side by side.
  5. The drivers of the arena languages parse every other input in an arena that was reset, and the others in a new one. Those of Rust and C++ also copy each accepted value with `to_owned` and compare the copy; Rust also parses again with `Owned::new_result`. The Rust driver is built with debug assertions, which check the type of every value read from the parser's stack, and those of C and C++ with the sanitizers.
  6. Java runs when `javac` and `java` are on the `PATH`; the driver and the generated parser are compiled with `javac -Xlint:all -Werror`.
  7. Python runs twice: plain, and with the extension of `--cython` (§6.3).
  8. `polypact conformance --target <name>` runs the same cases through an external backend's driver (docs/IR.md); `tests/conformance.rs` runs it for the interpreter and the reference backend `pyref`.
  9. **Valid inputs.** For every start rule and every configuration of the features, as many generated inputs as use every production, and 60 more per seed, nested up to 3, 5 or 10 deep by the seed; a third of them once more with one or two words deleted, repeated, exchanged or replaced, for errors and recovery deep in the input. `POLYPACT_SEEDS=20` runs seeds 1 to 20 instead of 1, `POLYPACT_SEEDS=21..40` those.
  10. **Hostile inputs.** 200 mutants of all these inputs per seed (`mutants` in `tests/cross.rs`): pieces repeated, removed, copied from other inputs, brackets, quotes, unusual characters, integers at the limits. They are compared like the others. 60 inputs that are not Unicode text go where strings can hold them, and must not crash: bytes that are not UTF-8 in C, C++, Go and OCaml, where the first three must agree with each other, and lone surrogates in Python, TypeScript and Java, which must give what the interpreter gives for U+FFFD.
- **Generated inputs** (`src/generate.rs`; `polypact generate <spec> [--start s] [--count n] [--seed k] [--depth d] [-F feature] [--json] [-o dir]`; without `--count`, as many as use every production). A sentence is derived at random from the start symbol, each time toward a production not used much yet, and beyond the depth by the shortest derivation. Token texts are made from the tokens' regular expressions, and the whole text is lexed again: what does not give the same tokens gets spaces, other texts, or is dropped. The same seed gives the same inputs. Not every sentence of the *grammar* is one of the *parser*, which resolves conflicts. So each derivation is replayed on the parse table. Where the table does something else and a precedence, a nonassociative operator or a reported conflict explains it, the sentence is kept only if the parser accepts it (with another tree), and with GLR dropped. An unexplained difference is an error in the tables and fails the command and the tests. Productions that no input used are listed with the reason (`error`, tokens without a pattern, precedence). Actions, conversions and checks may still reject an input, and GLR may find it ambiguous: the tests demand that all targets do so alike. `tests/generate.rs` checks for every spec of the repository that all inputs parse and every production is used, except those of `error` and of tokens without a pattern.
- **Parse tables** (`src/grammar/table_tests.rs`): textbook grammars by accepted words, parse trees and conflicts, and 12,000 random small grammars whose moves are compared with a plain canonical LR(1) construction in the test, and whose language, when there are no conflicts, is compared with the grammar's by enumeration. Nothing there depends on the states, so the tests hold for a stronger construction too; the constant `LR1` says which strength they demand.
- **Expected tokens** (`src/interp/rt/expected_tests.rs`): the set of an error against each token tried at its place (§7.4). `tests/cross` compares the sets and messages of all targets, those at the limit of 1000 reductions included.
- **Checks of Pact** (`src/elab/checks_tests.rs`): exhaustiveness against the enumeration of all small values, structural recursion against the definition in §3.5, on random programs, and unification against all small ground solutions.
- **Proofs about Pact** (`proofs/`, Lean 4; `proofs/README.md` says what is proved and what is not): for a model of Pact, the exhaustiveness check is exact, well-typed programs are never stuck, structural recursion terminates, expanding or-patterns changes nothing, functions depend on their arguments alone, the integer operators do what §3.5 says, and a model of the lowering to the action IR (§5.1) keeps values, the first error, the order of reports and the states. `tests/lean.rs` checks the proofs and compares the model with polypact on the specs of the repository and on random programs: what the checks accept and report, and the values, errors, reports and states that code comes to in the interpreter. It needs `lake`, of the version in `proofs/lean-toolchain`.
- **The lowering** (§5.1): every spec of the repository lowers to code that verifies. Random specs (`src/lower/random.rs`) that use all of Pact, whose externs record their calls, and every case of `tests/cross` run through the interpreter and through an evaluator of the typed actions (`src/interp/oracle.rs`), which must agree in values, errors, reports, states and the order of the calls. The same specs run as `emit` would print them, for eleven policies like those of the backends (`src/interp/nested.rs`), where a target without an order of operands evaluates the last one first. `POLYPACT_SEEDS=1..2000` runs other seeds. `tests/random.rs` compiles such specs for the backends that print the lowered code, with `POLYPACT_NEST=0` too, and compares them with the interpreter. `emit::names` gives the names that the backends have now for every spec, and for one made of names that are taken.
- **Tools.** A test that needs a missing tool is skipped, and says so once per test program on standard error, past the capture of the test harness; the last program, `tests/zz_tools.rs`, lists everything that was skipped. `POLYPACT_REQUIRE=all` makes missing tools failures, as does a list such as `POLYPACT_REQUIRE=python,cython,go` for those: `python`, `cython`, `mypy`, `go`, `rust`, `c`, `c-sanitizers`, `cpp`, `cpp-sanitizers`, `ocaml`, `ts`, `java`, `lean`. `CXX` selects the C++ compiler.
- **Time.** All programs the tests run share 4 places (fewer with fewer CPUs), and a large C++ parser with the sanitizers takes several, for its memory. Built drivers are kept in `target/tmp/built`, keyed by their files, the commands and the versions of the compilers, so a spec whose generated code did not change is not compiled again (remove the directory to force it). `POLYPACT_TIMES=1` prints how long each program took.
- **Fuzzing** (`tests/fuzz.rs`, `tests/fuzz/`): the C and C++ parsers of a dozen specs under AddressSanitizer and UndefinedBehaviorSanitizer. The engine is a small one of our own (gcc's `-fsanitize-coverage=trace-pc`; libFuzzer needs clang): it keeps inputs that reach new edges, and mutates them with the words of the grammar and with sentences from `src/generate.rs`. Each input goes through the strict and the recovering parse, the token entry points (also with the tokens shuffled), the checkpoints, driven to the end and resumed from old ones, the inspection functions, and arenas used again after `reset`; the harness also checks that these agree. A normal run takes a fixed number of inputs with a fixed seed, about 30 s of CPU. `POLYPACT_FUZZ=600` fuzzes each parser for 600 s instead, with longer inputs and `examples/c/c.polypact` too, and `POLYPACT_FUZZ_SEED` chooses other mutations. A failure prints the input and how to run it again.
- **Growth** (`tests/growth.rs`, `tests/growth/`): the time of a parse grows with the length of the input, not faster, in every target, plain, with `#[repair]`, and with `#[glr]` (ambiguous statements, a sum beyond the limit, lists that recurse on the right, errors with and without `error`): tokens, blanks, comments, comments that are never closed, long tokens, lexical and syntax errors, with and without places to recover, in deep nesting, maps, lists, 200,000 nested brackets. A driver per language doubles an input until it takes 5 ms of CPU time and measures one 8 times as long; more than 36 times the time, in five attempts, is a failure (linear is 8, with the memory leaving the cache up to 24; quadratic 64). What is known to grow faster is listed there with its reason, and measured to see that the test would notice.
- **Extreme input**: `tests/cross/deep.polypact` has values nested to the limit of §6.7 and beyond it, in every way a value can be nested, run with the stack that programs get by default; `tests/depth_limit.rs` sets other limits, and the parsers under the fuzzer get random ones, with pieces repeated up to 4000 times.
- **Fuzzing polypact itself** (`tests/tool_fuzz.rs`): the specs of the repository with tokens left out, repeated up to 300 times, swapped, taken from other specs, moved to other lines and changed. Checking, formatting and generating end within a minute without a panic, and the formatter's output has the syntax tree of its input. `POLYPACT_TOOL_FUZZ=600` runs for 600 s, `POLYPACT_TOOL_FUZZ_SEED` chooses other mutations. `tests/hostile_specs.rs` has files of hundreds of kilobytes made to take long: polypact ends within a minute and prints no more than some times the size of the file.
- **Hostile specs** (`tests/hostile.rs`): the generated code of every target without its strings and comments has nothing of the strings, comments, messages and the file name of a spec, NUL characters included; externs and features may have nearly any name; the output of `polypact graph` and of `--json` is well formed. `tests/python/test_hostile.py` passes wrong tokens, values and checkpoints to a Python parser, with and without the extension: exceptions, but no crash.
- **Miri**: `scripts/miri.sh` runs the Rust drivers of the cross-language specs under Miri, on about 25 short inputs per spec, half of them mutants, `to_owned` and `Owned` included, and the API test. It needs a nightly toolchain with Miri, so it isn't part of `cargo test`.
- Python (`tests/python.rs`): scripts in `tests/python` on the generated parsers, each run plain and with the extension of `--cython`. polycparser runs its tests with the revision of polypact it names. An extension takes 10 to 30 s to build, so `tests/common` builds each once and keeps it in the target directory, keyed by its source and the versions of the tools; all the test programs share it. Every extension a test uses is also compared with the plain module member by member (`tests/python/test_typed.py`): signatures, attributes, errors, equality, hashes, `repr`, copies, pickles, matching, subclasses. `tests/python/test_gc.py` checks what the garbage collector tracks, and that cycles through extern objects are collected.
- LR tables (`tests/ielr.rs`, §4.1): against canonical LR(1) tables.
- Table layout (`tests/layout.rs`, §6.7): for every spec, each action, goto, kernel, error record and lexer transition read through the shared layout equals the original table, in the 16-bit and the 32-bit format; a grammar with 35,000 states, whose cells need 32 bits, runs in every target. The two-array form and Python's rows are checked against the tables in the same way.
- Effects and guarded terminals (`tests/effects.rs`, §3.8): the interpreter's command line, the refusals of the backends. The cases of `tests/cross/effects*.polypact` run with the conformance kit.
- Suffixes, groups, standard rules and imports: `tests/cross/sugar.polypact`, with the files it imports in `tests/cross/parts`.
- Formatter (`tests/fmt.rs`, §3.10): every spec of the repository is formatted at several widths, and the comments, the AST, the diagnostics and `polypact dump` must be unchanged and the output a fixed point; the specs outside `tests/ui` must be formatted already.
- Linting generated code: `mypy --strict`, `go vet`, `rustc -D warnings`, `gcc -std=c11 -Wall -Wextra -Werror -pedantic`, `ocamlopt -w +a-4-9-40-41-42-44-45-70 -warn-error +a` (the generated module, the drivers and the API test), `tsc --strict --noUncheckedIndexedAccess --erasableSyntaxOnly`, `javac -Xlint:all -Werror`, `g++ -std=c++17 -Wall -Wextra -Werror` (`CXX=clang++` runs the C++ part of the conformance tests with clang instead)
- TypeScript runs only when `node` (22.6+, for `--experimental-strip-types`) and `tsc` are on the PATH; otherwise it is skipped with a message.
- Java runs only when `javac` and `java` (21+) are on the PATH; otherwise it is skipped with a message.
- The C API test, `tests/c/prepend.c` (prepending against a model, and its memory) and the C conformance drivers run under AddressSanitizer and UndefinedBehaviorSanitizer when they are available (but for the drivers of the two specs with long inputs, `c` and `tail`, which need a normal stack). The C++ conformance drivers and API tests do too (`-fsanitize=address,undefined -fno-sanitize-recover=all`, whenever the compiler can link them), so every case of every spec is also a memory-safety and UB check of the C++ runtime and the generated actions.
- The Rust API test (`tests/rust/calc_api.rs`, `rustc --test`; also under Miri, above) covers typed values, errors, an arena holding several parses and `reset`, `Owned` (its constructors, `map`, clones in other threads), the checkpoint API (persistence, `Value::get`, a token of the wrong type), and the persistence of `Map`. `tests/rust/calc_misuse.txt` has programs that must not compile, such as a value that outlives its arena or leaves the closure of `Owned::map`, each with the code of the error.

## 11. Milestones

M0 to M6 are finished: the front end, the lexer, the LR tables, recovery and repair, features, GLR and the backends. The current one:

| Milestone | Scope | Status |
|---|---|---|
| M7 | **Pact**: functions, match guards and record updates, sequencing, `Map`, diagnostics, **effects and handlers** (§3.8), **guarded terminals** (§3.6); `c.polypact` with its typedef scopes in Pact and no driver | done, but for polymorphic functions (§3.5) and `loop` / `loop_handle` of the checkpoints (§8) |

## 12. Open questions

1. ~~**Arithmetic in expressions**~~: decided: integer operators with C's precedence (§3.5); grammar literals such as `"+"` are strings, so there is no confusion in practice.
2. ~~**LALR(1) vs. IELR / canonical LR(1)**~~: decided: IELR(1), the behaviour of canonical LR(1) with the size of LALR(1) (§4.1).
3. **Node identity**: should AST nodes get unique IDs (to use as dictionary keys in later analyses)?
4. ~~**Options in options, in Python**~~: decided: `Some` in the runtime for the inner one, as in TypeScript, present only in modules that need it.
5. ~~**Go options**: pointers, or an `Option[T]` in the runtime?~~ Decided: nil for variants and records, `*T` otherwise. So an option of an option is a pointer to a pointer (`**int64`, or `*Expr` for a variant), and `Some(None)` a pointer to nil.
