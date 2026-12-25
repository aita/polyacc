# The command line

| Command | Does |
|---|---|
| [`polypact check`](#polypact-check) | Looks for mistakes in a spec |
| [`polypact run`](#polypact-run) | Parses input without generating code |
| [`polypact lex`](#polypact-lex) | Splits input into tokens |
| [`polypact locale`](#polypact-locale) | Lists messages to translate |
| [`polypact test`](#polypact-test) | Runs the tests of a spec |
| [`polypact build`](#polypact-build) | Generates a parser |
| [`polypact fmt`](#polypact-fmt) | Formats specs |
| [`polypact generate`](#polypact-generate) | Makes random valid inputs |
| [`polypact dump`](#polypact-dump) | Shows types, tokens and rules |
| [`polypact states`](#polypact-states) | Shows the states of the parser |
| [`polypact graph`](#polypact-graph) | Draws the states of the parser or lexer |
| [`polypact ir`](#polypact-ir) | Writes the data that backends work from |
| [`polypact conformance`](#polypact-conformance) | Tests a backend of your own |

`polypact help` lists all options, and `polypact --version` prints the version. The examples on this page use this spec, `sums.polypact`:

```pact file=sums.polypact
grammar Sums

feature minus

type Expr = Num(int) | Add(Expr, Expr) | Sub(Expr, Expr)

diagnostic(S1) Large(int)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" ";"
skip /[ \n]+/

#[when(minus)]
token "-"

start sums

#[check(check_sums)]
rule sums = | xs=line* -> xs

rule line = | e=sum ";" -> e | error ";" -> Num(0)

#[name = "a sum"]
rule sum =
  | n=NUM                          -> Num(n)
  | a=sum "+" n=NUM                -> Add(a, Num(n))
  | #[when(minus)] a=sum "-" n=NUM -> Sub(a, Num(n))

fn check_sums(xs: List<Expr>) -> () =
  match xs with
  | [n @ Num(x), ..rest] ->
      if x > 100 then warning(Large(x), "a large number", loc: loc_of(n)) else ()
      check_sums(rest)
  | [_, ..rest] -> check_sums(rest)
  | [] -> ()

test sums "1 + 2;" = [Add(Num(1), Num(2))]
```

**Exit codes**: 0 if all went well, 1 if there is an error in the spec or the input (or a test
failed), 2 if the command itself is wrong or a file cannot be read or written. (`polypact fmt` also
gives 2 for a spec with syntax errors.)

The value of a long option can also follow a `=`: `--max-errors=3`. An option that takes one value is an error if it is given twice. `-F` (once for each feature), `-W`,
`--opt` and `--init` can be repeated; of two `-W` for a diagnostic, the last one counts.

**Problems in a spec** go to standard error, each with the line in question. Every command that
reads a spec accepts `--short`, which prints them in fewer lines:

```pact file=bad.polypact error
grammar Bad

start s

rule s = | NUM -> 1 + "a"
```

```console exit=1
$ polypact check bad.polypact
error: unknown token `NUM`
  --> bad.polypact:5:12
  |
5 | rule s = | NUM -> 1 + "a"
  |            ^^^
   = note: declare it with `token NUM`

bad.polypact: 1 error(s), 0 warning(s)
```

```console exit=1
$ polypact check --short bad.polypact
bad.polypact:5:12: error: unknown token `NUM`
  note: declare it with `token NUM`
bad.polypact: 1 error(s), 0 warning(s)
```

## Imports

A spec can [import](spec.md#import) files from its directory and below. Every command that reads a
spec accepts `--import-root <dir>`, which allows the files of another directory instead, such as a
parent directory with shared files.

## `polypact check`

`polypact check <spec>` reports the errors and warnings of a spec, at most 1000 of each. It fails if there are errors,
and with `--werror` also if there are warnings.

```console
$ polypact check sums.polypact
sums.polypact: ok (0 warning(s))
```

## `polypact run`

`polypact run <spec> [<input>]` parses a file, the text after `-e`, or standard input. It prints the
value on standard output, and errors and reports of [checks](expressions.md#checks) on standard error. It
fails if there are errors.

```console
$ polypact run sums.polypact -e '1 + 2; 200;'
<-e>:1:8: warning[S1]: a large number
[(Add (Num 1) (Num 2)) (Num 200)]
$ echo '1;' | polypact run sums.polypact
[(Num 1)]
```

```console exit=1
$ polypact run sums.polypact -e '1 + ; 2;'
<-e>:1:5: error: expected NUM before ";"
[(Num 0) (Num 2)]
```

What to parse, and how:

| Option | |
|---|---|
| `-e <text>` | Parse this text |
| `--start <rule>` | Parse from this start rule. Default: the first |
| `-F <feature>`, `-F <feature>=<value>` | Set a [feature](spec.md#feature). Can be given several times |
| `--lenient <level>` | If the text is of [another dialect](spec.md#input-of-another-dialect) than the features choose, parse it as that, and report at this level, `none`, `warning` or `error`, what the features do not have. Not with `--trace` |
| `--max-errors <n>` | Stop at the n-th syntax error. The default is to [go on](rules.md#recovery) up to 100 errors, like the generated parsers |
| `-W <diagnostic>=<level>` | Report a [diagnostic](expressions.md#checks) at this level: `none`, `warning` or `error`. The diagnostic is given by its name or code. Can be given several times |
| `--werror` | Report warnings as errors, those of checks and those that `--lenient warning` asks for |
| `--locale <name>` | Print the messages in the language of this [`locale`](rules.md#messages-in-other-languages) of the spec |
| `--max-depth <n>` | How deep values may be [nested](api.md#the-limit-of-nesting). Default: 1000 |
| `--glr-limit <n>` | How much work a [GLR parser](rules.md#glr-parsers) may take for [ambiguous input](api.md#the-limit-for-ambiguous-input). Default: 200 |
| `--init <handler>=<expression>` | Start with this state of the handler of an [effect](effects.md#on-the-command-line). Can be given several times |

```console
$ polypact run sums.polypact -F minus -e '3 - 2;'
[(Sub (Num 3) (Num 2))]
```

```console exit=1
$ polypact run sums.polypact -e '1 + ; 2 3;' --max-errors 1
<-e>:1:5: error: expected NUM before ";"
```

```console exit=1
$ polypact run sums.polypact -e '200;' -W large=error
<-e>:1:1: error[S1]: a large number
[(Num 200)]
```

What to print:

| Option | |
|---|---|
| `--json` | The value as JSON |
| `--no-locs` | With `--json`: without the locations of variants |
| `--compact` | On one line |
| `--width <n>` | Lines of at most `n` characters, where possible. Default: 100 |
| `--indent <n>` | Indent by `n` spaces. Default: 2 |
| `--cst` | The concrete syntax tree: which alternatives of which rules were used, with all tokens |
| `--tokens` | The tokens, instead of parsing |
| `--table` | With `--tokens`: one token on a line, as location, kind and text, separated by tabs |
| `--skipped` | With `--tokens`: also, between the tokens, what the [skips with names](spec.md#kept-skips) matched |
| `--trace` | Each step of the parser |
| `--trace-items` | The same, with the items of each state |

The normal output is an **S-expression**. The same function exists in the generated parsers
(`to_sexp` and the like), so you can compare the results of different targets.

| Pact | S-expression |
|---|---|
| `12`, `1.5`, `true`, `"a\n"`, `()` | `12`, `1.5`, `true`, `"a\n"`, `()` |
| `Red` | `Red` |
| `Num(1)` | `(Num 1)` |
| `Bin { op: Add, lhs: a, rhs: b }` | `(Bin :op Add :lhs ... :rhs ...)` |
| `Def { name: "f" }`, a record | `{Def :name "f"}` |
| `[1, 2]` | `[1 2]` |
| `(1, 2)` | `#(1 2)` |
| `None`, `Some(1)` | `None`, `(Some 1)` |
| a `loc` | `@1:1-1:3` |
| a `Map` | `(Map ("a" 1) ("b" 2))`, in the order of the keys |

The locations of variants are left out.

In **JSON**, records are objects, lists and tuples arrays, enumerations strings, and `()` and `None`
are `null`. Other constructors are objects with their name in `ctor`, their fields in `args` or
`fields`, and `loc`:

```console
$ polypact run sums.polypact -e '1 + 2;' --json --no-locs
[{"ctor": "Add", "args": [{"ctor": "Num", "args": [1]}, {"ctor": "Num", "args": [2]}]}]
$ polypact run sums.polypact -e '1;' --json --width 120
[
  {
    "ctor": "Num",
    "args": [1],
    "loc": {"start": {"line": 1, "col": 1, "offset": 0}, "end": {"line": 1, "col": 2, "offset": 1}}
  }
]
```

The **concrete syntax tree** shows how the input was read. `(sum 2 ...)` is the second alternative
of `sum`, with what its symbols matched:

```console
$ polypact run sums.polypact -e '1 + 2;' --cst
(sums 1 [(line 1 (sum 2 (sum 1 (NUM "1")) "+" (NUM "2")) ";")])
```

`--trace` is good for finding out why a grammar does not do what you expect:

```console
$ polypact run sums.polypact -e '1 + 2;' --trace
  state 0
read    NUM "1" at 1:1-1:2
reduce  list_rev(line) ->   => []
  state 2
shift   NUM
  state 8
reduce  sum -> NUM  => (Num 1)
  state 5
read    "+" "+" at 1:3-1:4
shift   "+"
  state 6
read    NUM "2" at 1:5-1:6
shift   NUM
  state 12
reduce  sum -> sum "+" NUM  => (Add (Num 1) (Num 2))
  state 5
read    ";" ";" at 1:6-1:7
shift   ";"
  state 11
reduce  line -> sum ";"  => (Add (Num 1) (Num 2))
  state 9
reduce  list_rev(line) -> list_rev(line) line  => [(Add (Num 1) (Num 2))]
  state 2
read    end of input "" at 1:7-1:7
reduce  list(line) -> list_rev(line)  => [(Add (Num 1) (Num 2))]
  state 7
reduce  sums -> list(line)
accept  [(Add (Num 1) (Num 2))]
```

After an error, the trace shows how the parser goes on:

| | |
|---|---|
| `recover` | It leaves what has the error, and shifts `error` if the grammar has a place for it |
| `repair  inserting ";"` | It makes a [repair](rules.md#repair). The symbols that it makes up follow as `insert`, and the token that did not fit is read once more |
| `repair  inserting ";", to find more errors` | The same where the grammar has no way to go on. There is no value then, and actions that would need what is missing do not run: `reduce` says `(no value)` |
| `skip    error` | It leaves out what the lexer could not read |
| `stop    after 3 errors` | There are as many as `--max-errors` allows |

```console
$ polypact run sums.polypact -e '1 + ;' --trace | tail -n 17
  state 6
read    ";" ";" at 1:5-1:6
error   1:5: expected NUM before ";"
recover
shift   error
  state 4
shift   ";"
  state 10
reduce  line -> error ";"  => (Num 0)
  state 9
reduce  list_rev(line) -> list_rev(line) line  => [(Num 0)]
  state 2
read    end of input "" at 1:6-1:6
reduce  list(line) -> list_rev(line)  => [(Num 0)]
  state 7
reduce  sums -> list(line)
accept  [(Num 0)]
```

### Traces of GLR parsers

A [GLR parser](rules.md#glr-parsers) follows several stacks at once. The trace gives them numbers. This is an
input with two readings, and a grammar that prefers one:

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

```console
$ polypact run casts.polypact -e '(a) - b' --trace
  #1 state 0
read    "(" "(" at 1:1-1:2
shift   "("  #1
  #1 state 1
read    NAME "a" at 1:2-1:3
shift   NAME  #1
  #1 state 4
read    ")" ")" at 1:3-1:4
reduce  #1 unary -> NAME  at 1:2-1:3
  #2 state 10
reduce  #2 expr -> unary  at 1:2-1:3
  #2 state 5
shift   ")"  #1 #2
  #1 state 8
  #2 state 12
read    "-" "-" at 1:5-1:6
reduce  #2 unary -> "(" expr ")"  at 1:1-1:4
  #2 state 10
reduce  #2 expr -> unary  at 1:1-1:4
  #2 state 3
shift   "-"  #1 #2
  #1 state 2
  #2 state 7
read    NAME "b" at 1:7-1:8
shift   NAME  #1 #2
join    #1 #2  state 9
  #1 state 9
read    end of input "" at 1:8-1:8
reduce  #1 unary -> NAME  at 1:7-1:8
  #1 state 11
reduce  #1 unary -> NAME  at 1:7-1:8
  #2 state 13
reduce  #1 unary -> "-" unary  at 1:5-1:8
  #1 state 14
reduce  #2 expr -> expr "-" unary  at 1:1-1:8
  #2 state 3
reduce  #1 unary -> "(" NAME ")" unary  at 1:1-1:8
  #1 state 10
reduce  #1 expr -> unary  at 1:1-1:8
merge   #2 #1  expr at 1:1-1:8
choose  expr at 1:1-1:8
    expr "-" unary
  * unary  (1 preferred)
accept  (Cast "a" (Neg (Name "b")))
```

A stack keeps its number when it goes on. If it can do more than one thing, the others get the lowest numbers that are free.

| | |
|---|---|
| `reduce  #1 expr -> unary  at 1:2-1:3` | Stack 1 makes a reduction. The state that follows says which stack this gives. There is a line for each of the stacks that joined before |
| `shift   "-"  #1 #2` | These stacks take the token. The states after it are those of all stacks that are left |
| `drop    #2` | This stack ends here, as others take the token and it does not |
| `join    #1 #2  state 5` | The stacks came to the same state, and go on as one |
| `merge   #1 #2  expr at 1:1-1:8` | They read the same text as the same symbol, in different ways |
| `choose  expr at 1:1-1:8` | At the end: the ways to read this text, with a `*` at the one that is chosen, and how many `#[prefer]` are in each |
| `tie     expr at 1:1-1:8` | Several are the best, so the input is ambiguous |

- Actions run at the end, so reductions have no values, and `accept` shows that of the whole.
- Reductions before an error are not shown, as the parser takes them back.

## `polypact locale`

`polypact locale <spec> <name>` prints a [`locale`](rules.md#messages-in-other-languages) declaration with the
messages that the spec's locale of this name does not translate, or all if there is none. The translations
are the English texts, to be replaced.

## `polypact lex`

`polypact lex <spec> [<input>]` prints the tokens of a file, of the text after `-e`, or of standard input. It is
short for `polypact run --tokens`, and takes the same options.

```text file=input.txt
1 + 2;
```

```console
$ polypact lex sums.polypact input.txt --table
1:1-1:2	NUM	"1"
1:3-1:4	"+"	"+"
1:5-1:6	NUM	"2"
1:6-1:7	";"	";"
2:1-2:1	end of input	""
```

## `polypact test`

`polypact test <spec>` runs the [tests](spec.md#test) in a spec. It fails if one of them does.

```console
$ polypact test sums.polypact
sums.polypact:37:1: test sums "1 + 2;" ... ok
1 passed; 0 failed
```

## `polypact build`

`polypact build <spec> --target <target>` generates a parser.

```console
$ polypact build sums.polypact --target go -o sums
wrote sums/sums.go (28 states in 2 tables, 10 productions)
```

| Option | |
|---|---|
| `--target <target>`, `-t` | `python`, `go`, `rust`, `c`, `cpp`, `ocaml`, `ts` or `java`. One for each run |
| `-o <file>` | The file to write, such as `src/my_parser.py`. For C and C++, one of the two: the other is beside it. Java takes only a directory |
| `-o <dir>` | The directory for the files, which get [their usual names](#names-of-the-output). Default: the current one |
| `--cython` | Python only: also write [an extension module](python.md#a-faster-parser-with-cython) |
| `--opt <key>=<value>` | An option of the target. OCaml has `int=int` and `int=int64` ([which integers to use](ocaml.md#integers)), Python `style=full` and `style=plain` ([a module for compilers of typed Python](python.md#a-module-for-compilers-of-typed-python)). All have options for [names](#names-of-the-output) |
| `--types <file>` | A table of the types that your code has already, for [OCaml](ocaml.md#types-that-you-have-already), [Python](python.md#types-that-you-have-already), [TypeScript](typescript.md#types-that-you-have-already), [Java](java.md#types-that-you-have-already), [Go](go.md#types-that-you-have-already), [Rust](rust.md#types-that-you-have-already), [C++](cpp.md#types-that-you-have-already) and [C](c.md#types-that-you-have-already) |

The files are named after the grammar: `calc.py`, `calc.go`, `calc.rs`, `calc.h` and `calc.c`,
`calc.hpp` and `calc.cpp`, `calc.ml`, `calc.ts`, `calc/Calc.java`. Files that exist are overwritten, and
directories are created.

`-o` is the name of a file if it ends as those of the target, and else of a directory. With a `/` at the end it is always a
directory.

### Names of the output

`-o my_parser.py` is the same as `--opt module=my_parser`: the module has the name of its file. In C and C++ so do the prefix
and the namespace, unless an option gives another. In Go, the package has the name that `--opt package` gives, whatever the file is called.

The names of modules and packages come from that of the grammar too. These options set them:

| Target | Option | For the grammar `Calc`, without it |
|---|---|---|
| `python`, `rust`, `ocaml`, `ts` | `--opt module=arith` | the module `calc`, with the name of the file |
| `go` | `--opt package=arith` | the package `calc`, and the name of the file |
| `java` | `--opt package=com.example.arith` | the package `calc`. The file is in the directories of the package |
| | `--opt class=Arith` | the class `Calc` |
| `cpp` | `--opt module=arith` | the files `calc.hpp` and `calc.cpp`, and the namespace `calc` |
| | `--opt namespace=acme::arith` | the namespace alone |
| `c` | `--opt module=arith` | the files `calc.h` and `calc.c`, and the prefix `calc` |
| | `--opt prefix=acme_ar` | the prefix alone: `acme_ar_parse_program`, `AcmeArArena`, `ACME_AR_...` instead of `calc_parse_program` and so on |

```console
$ polypact build sums.polypact --target java --opt package=com.example.adder --opt class=Adder -o src
wrote src/com/example/adder/Adder.java (28 states in 2 tables, 10 productions)
```

A name that the target cannot have gets a `_` at the end: a keyword, for C++ also what the C library has (the grammar
`Random` makes the namespace `random_`), and for Python the modules that the parser itself needs (`Token` makes
`token_.py`). As the value of an option, such a name is an error.

## `polypact types`

`polypact types <spec> --target <target> --module <name>` prints a table that says that this module has all types of
the spec. Edit it and give it to `polypact build --types` for [OCaml](ocaml.md#types-that-you-have-already),
[Python](python.md#types-that-you-have-already),
[TypeScript](typescript.md#types-that-you-have-already),
[Java](java.md#types-that-you-have-already),
[Go](go.md#types-that-you-have-already),
[Rust](rust.md#types-that-you-have-already),
[C++](cpp.md#types-that-you-have-already) and
[C](c.md#types-that-you-have-already).

| Option | |
|---|---|
| `--target <target>`, `-t` | The language of the module |
| `--module <name>` | The module, such as `Ast` (OCaml), `syntax.ast` (Python), `./ast.ts` (TypeScript), `com.example.ast` (Java), `example.com/ast` (Go) or `crate::ast` (Rust), and for C++ and C the header, `ast.h` |
| `-o <file>` | Write the table to a file, which must not exist yet: your edits would be lost |
| `--update <file>` | Instead of the others: bring this table up to date with the spec, in place. What the spec no longer has is taken out, and types that those in the table contain are added. Your names and comments stay |

## `polypact fmt`

`polypact fmt <spec>...` formats specs in place, and [tables of types](#polypact-types) too. There is one style, and nothing to configure but the
width.

| Option | |
|---|---|
| `--check` | Change nothing. Print the names of the files that would change, and fail if there are any |
| `--width <n>` | The width of lines. Default: 100 |
| `-` instead of a file | Format standard input to standard output |

```pact file=messy.polypact messy
grammar Messy
token NUM(int)=/[0-9]+/ -> parse_int($text)
token   "+"
start s
rule s=|a=NUM "+" b=NUM-> a+b|n=NUM-> n
```

```console exit=1
$ polypact fmt --check messy.polypact
messy.polypact
```

```console
$ polypact fmt messy.polypact
$ cat messy.polypact
grammar Messy
token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+"
start s
rule s = | a=NUM "+" b=NUM -> a + b | n=NUM -> n
```

## `polypact generate`

`polypact generate <spec>` prints random inputs that the parser accepts, one on a line. Use them as
test data, or to see what your grammar really allows.

```console
$ polypact generate sums.polypact
63538 + 43 + 217934 + 43 ;
1 input(s) of `sums`, using 7 of its 8 productions
```

| Option | |
|---|---|
| `--count <n>` | How many. Default: enough to use every alternative of the grammar |
| `--seed <n>` | Other inputs. The same seed gives the same inputs. Default: 1 |
| `--depth <n>` | How deep rules nest. Default: 5 |
| `--start <rule>`, `-F <feature>` | As for [`polypact run`](#polypact-run) |
| `--json` | Each input as a JSON string |
| `-o <dir>` | Each input in a file of its own |

(The one alternative that is not used here is that with `error`.) The inputs fit the grammar, but an
action may still reject one with `fail`.

## `polypact dump`

`polypact dump <spec>` shows the declarations as polypact understands them, with the types of the
rules:

```console
$ polypact dump sums.polypact
grammar Sums

# types
  Expr (variant)
    | Num(int)
    | Add(Expr, Expr)
    | Sub(Expr, Expr)

# tokens
  NUM(int) (regex)
  "+" (literal)
  ";" (literal)
  "-" (literal)

# rules
  sums: List<Expr>  (1 alternative(s))  [start]
  line: Expr  (2 alternative(s))
  sum: Expr  (3 alternative(s))

# lexer
  5 DFA states, 5 byte classes, 4 patterns  (configurations [0])
  6 DFA states, 6 byte classes, 5 patterns  (configurations [1])
```

## `polypact states`

`polypact states <spec>` prints the states of the LR parser: the items, what the parser does for each
token, and at the end the [pairs of brackets](rules.md#error-messages) that error messages use. You
need it to understand a [conflict](rules.md#conflicts), or the numbers in a trace.

```console
$ polypact states sums.polypact
...
state 5
    line -> sum . ";"
    sum -> sum . "+" NUM
    sum -> sum . "-" NUM
    on "+"          shift 6
    on ";"          shift 12
    on "-"          shift 7
...
```

In state 5 a `sum` has been read. A `"+"` leads to state 6, and so on. An item such as
`line -> sum . ";"` is an alternative with a dot for the place that has been reached.

With features, there is a table for each combination that has a grammar of its own.

## `polypact graph`

`polypact graph <spec>` prints the states as a graph for [Graphviz](https://graphviz.org):
`polypact graph sums.polypact | dot -Tsvg > states.svg`. States with a conflict are red.

| Option | |
|---|---|
| `--lexer` | Draw the lexer instead. The states where [lexical contexts](spec.md#lexical-contexts) start have their names, and `> template` and `<` stand for `#[enter(template)]` and `#[leave]` |
| `--rules` | Draw which rules use which |
| `--state <n>` | Only the states near state `n` |
| `--depth <k>` | With `--state`: up to `k` steps from it. Default: 2 |
| `-F <feature>` | As for [`polypact run`](#polypact-run) |

```console
$ polypact graph sums.polypact --state 0 --depth 1
digraph lr {
  rankdir=LR;
  node [shape=box, fontname="monospace", fontsize=10];
  edge [fontname="monospace", fontsize=10];
  s0 [label="state 0\lsums' -> . sums EOF\lreduce list_rev(line) -> ε on $ error NUM\l", style="bold,filled", fillcolor=lightyellow];
  s1 [label="state 1\lsums' -> sums . EOF\laccept\l"];
  s2 [label="state 2\llist_rev(line) -> list_rev(line) . line\llist(line) -> list_rev(line) .\lreduce list(line) -> list_rev(line) on $\l"];
  s7 [label="state 7\lsums -> list(line) .\lreduce sums -> list(line) on $\l"];
  s0 -> s1 [label="sums", style=dashed];
  s0 -> s7 [label="list(line)", style=dashed];
  s0 -> s2 [label="list_rev(line)", style=dashed];
}
```

## `polypact ir`

`polypact ir <spec>` writes everything that a backend needs to generate a parser: types, actions and
tables. It is for debugging, and for tools and backends of your own. [IR.md](../IR.md) describes it.

| Option | |
|---|---|
| `--json` | JSON instead of an S-expression |
| `--code` | Writes the actions alone, translated into simple steps ([what they mean](../DESIGN.md#51-the-action-ir)), for debugging polypact |
| `-o <file>` | Write to a file |
| `--width <n>`, `--indent <n>`, `--compact` | As for [`polypact run`](#polypact-run) |

```console
$ polypact ir sums.polypact
{Ir
...
```

## `polypact conformance`

`polypact conformance --target <name>` checks that the parsers of a backend of your own behave as
those of the built-in ones. It belongs to a program that adds a backend to polypact:
[IR.md](../IR.md) describes how to write one, and
[`examples/backend-plugin`](../../examples/backend-plugin) is an example.

| Option | |
|---|---|
| `--target <name>` | The backend. `interp` is `polypact run` |
| `--spec <spec>` | Test with this spec only. Can be given several times |
| `--manifest <file>` | Test with the specs in this list. Default: `tests/cross/conformance.manifest` |
| `--jobs <n>` | How many specs to test at the same time |
| `--keep <dir>` | Keep the generated files here |
