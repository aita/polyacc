# The command line

| Command | Does |
|---|---|
| [`polyacc check`](#polyacc-check) | Looks for mistakes in a spec |
| [`polyacc run`](#polyacc-run) | Parses input without generating code |
| [`polyacc lex`](#polyacc-lex) | Splits a file into tokens |
| [`polyacc test`](#polyacc-test) | Runs the tests of a spec |
| [`polyacc build`](#polyacc-build) | Generates a parser |
| [`polyacc fmt`](#polyacc-fmt) | Formats specs |
| [`polyacc generate`](#polyacc-generate) | Makes random valid inputs |
| [`polyacc dump`](#polyacc-dump) | Shows types, tokens and rules |
| [`polyacc states`](#polyacc-states) | Shows the states of the parser |
| [`polyacc graph`](#polyacc-graph) | Draws the states of the parser or lexer |
| [`polyacc ir`](#polyacc-ir) | Writes the data that backends work from |
| [`polyacc conformance`](#polyacc-conformance) | Tests a backend of your own |

`polyacc --help` lists all options. The examples on this page use this spec, `sums.polyacc`:

```pact file=sums.polyacc
grammar Sums

feature minus

type Expr = Num(int) | Add(Expr, Expr) | Sub(Expr, Expr)

diagnostic(S1) Large(int)

token NUM(int) = /[0-9]+/
token "+" ";"
skip /[ \n]+/

#[when(minus)]
token "-"

start sums

#[check(check_sums)]
rule sums = | xs=line* { xs }

rule line = | e=sum ";" { e } | error ";" { Num(0) }

#[name = "a sum"]
rule sum =
  | n=NUM                          { Num(n) }
  | a=sum "+" n=NUM                { Add(a, Num(n)) }
  | #[when(minus)] a=sum "-" n=NUM { Sub(a, Num(n)) }

fn check_sums(xs: List<Expr>) -> () =
  match xs with
  | [n @ Num(x), ..rest] ->
      (if x > 100 then warning(Large(x), "a large number", loc: loc_of(n)) else ());
      check_sums(rest)
  | [_, ..rest] -> check_sums(rest)
  | [] -> ()

test sums "1 + 2;" = [Add(Num(1), Num(2))]
```

**Exit codes**: 0 if all went well, 1 if there is an error in the spec or the input (or a test
failed), 2 if the command itself is wrong or a file cannot be read or written. (`polyacc fmt` also
gives 2 for a spec with syntax errors.)

An option that takes one value is an error if it is given twice. `-F` (once for each feature), `-W`,
`--opt` and `--init` can be repeated; of two `-W` for a diagnostic, the last one counts.

**Problems in a spec** go to standard error, each with the line in question. Every command that
reads a spec accepts `--short`, which prints them in fewer lines:

```pact file=bad.polyacc error
grammar Bad

start s

rule s = | NUM { 1 + "a" }
```

```console exit=1
$ polyacc check bad.polyacc
error: unknown token `NUM`
  --> bad.polyacc:5:12
  |
5 | rule s = | NUM { 1 + "a" }
  |            ^^^
   = note: declare it with `token NUM`

bad.polyacc: 1 error(s), 0 warning(s)
```

```console exit=1
$ polyacc check --short bad.polyacc
bad.polyacc:5:12: error: unknown token `NUM`
  note: declare it with `token NUM`
bad.polyacc: 1 error(s), 0 warning(s)
```

## Imports

A spec can [import](spec.md#import) files from its directory and below. Every command that reads a
spec accepts `--import-root <dir>`, which allows the files of another directory instead, such as a
parent directory with shared files.

## `polyacc check`

`polyacc check <spec>` reports the errors and warnings of a spec. It fails if there are errors.

```console
$ polyacc check sums.polyacc
sums.polyacc: ok (0 warning(s))
```

## `polyacc run`

`polyacc run <spec> [<input>]` parses a file, the text after `-e`, or standard input. It prints the
value on standard output, and errors and reports of [checks](pact.md#checks) on standard error. It
fails if there are errors.

```console
$ polyacc run sums.polyacc -e '1 + 2; 200;'
<-e>:1:8: warning[S1]: a large number
[(Add (Num 1) (Num 2)) (Num 200)]
$ echo '1;' | polyacc run sums.polyacc
[(Num 1)]
```

```console exit=1
$ polyacc run sums.polyacc -e '1 + ; 2;'
<-e>:1:5: error: expected NUM before ";"
[(Num 0) (Num 2)]
```

What to parse, and how:

| Option | |
|---|---|
| `-e <text>` | Parse this text |
| `--start <rule>` | Parse from this start rule. Default: the first |
| `-F <feature>`, `-F <feature>=<value>` | Set a [feature](spec.md#feature). Can be given several times |
| `--strict` | Stop at the first error, like the `parse_...` functions of the generated parsers. The default is to [recover](rules.md#recovery), like `try_parse_...` |
| `-W <diagnostic>=<level>` | Report a [diagnostic](pact.md#checks) at this level: `none`, `warning` or `error`. The diagnostic is given by its name or code. Can be given several times |
| `--werror` | Report warnings as errors |
| `--glr-limit <n>` | How much work a [GLR parser](rules.md#glr-parsers) may take for [ambiguous input](api.md#the-limit-for-ambiguous-input). Default: 200; 0 for no limit |
| `--init <handler>=<expression>` | Start with this state of the handler of an [effect](effects.md#on-the-command-line). Can be given several times |

```console
$ polyacc run sums.polyacc -F minus -e '3 - 2;'
[(Sub (Num 3) (Num 2))]
```

```console exit=1
$ polyacc run sums.polyacc -e '1 + ; 2;' --strict
<-e>:1:5: error: expected NUM before ";"
```

```console exit=1
$ polyacc run sums.polyacc -e '200;' -W large=error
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
$ polyacc run sums.polyacc -e '1 + 2;' --json --no-locs
[{"ctor": "Add", "args": [{"ctor": "Num", "args": [1]}, {"ctor": "Num", "args": [2]}]}]
$ polyacc run sums.polyacc -e '1;' --json --width 120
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
$ polyacc run sums.polyacc -e '1 + 2;' --cst
(sums 1 [(line 1 (sum 2 (sum 1 (NUM "1")) "+" (NUM "2")) ";")])
```

`--trace` is good for finding out why a grammar does not do what you expect:

```console
$ polyacc run sums.polyacc -e '1 + 2;' --trace
  state 0
read    NUM "1" at 1:1-1:2
reduce  list_rev(line) ->   => []
  state 3
shift   NUM
  state 6
read    "+" "+" at 1:3-1:4
reduce  sum -> NUM  => (Num 1)
  state 8
shift   "+"
  state 10
read    NUM "2" at 1:5-1:6
shift   NUM
  state 12
read    ";" ";" at 1:6-1:7
reduce  sum -> sum "+" NUM  => (Add (Num 1) (Num 2))
  state 8
shift   ";"
  state 11
read    end of input "" at 1:7-1:7
reduce  line -> sum ";"  => (Add (Num 1) (Num 2))
  state 7
reduce  list_rev(line) -> list_rev(line) line  => [(Add (Num 1) (Num 2))]
  state 3
reduce  list(line) -> list_rev(line)  => [(Add (Num 1) (Num 2))]
  state 2
reduce  sums -> list(line)
accept  [(Add (Num 1) (Num 2))]
```

It does not make [repairs](rules.md#repair), and GLR parsers cannot be traced.

## `polyacc lex`

`polyacc lex <spec> <input>` prints the tokens of a file. It is the same as `polyacc run --tokens`
and takes the same options, but also reports the errors of the lexer.

```text file=input.txt
1 + 2;
```

```console
$ polyacc lex sums.polyacc input.txt --table
1:1-1:2	NUM	"1"
1:3-1:4	"+"	"+"
1:5-1:6	NUM	"2"
1:6-1:7	";"	";"
2:1-2:1	end of input	""
```

## `polyacc test`

`polyacc test <spec>` runs the [tests](spec.md#test) in a spec. It fails if one of them does.

```console
$ polyacc test sums.polyacc
sums.polyacc:37:1: test sums "1 + 2;" ... ok
1 passed; 0 failed
```

## `polyacc build`

`polyacc build <spec> --target <target>` generates a parser.

```console
$ polyacc build sums.polyacc --target go -o sums
wrote sums/sums.go (28 states in 2 tables, 10 productions)
```

| Option | |
|---|---|
| `--target <target>`, `-t` | `python`, `go`, `rust`, `c`, `cpp`, `ocaml`, `ts` or `java`. One for each run |
| `-o <dir>` | The directory for the files. Default: the current one. It is created if it does not exist |
| `--cython` | Python only: also write [an extension module](python.md#a-faster-parser-with-cython) |
| `--opt <key>=<value>` | An option of the target. OCaml has `int=int` and `int=int64` ([which integers to use](ocaml.md#integers)) |

The files are named after the grammar: `calc.py`, `calc.go`, `calc.rs`, `calc.h` and `calc.c`,
`calc.hpp` and `calc.cpp`, `calc.ml`, `calc.ts`, `calc/Calc.java`. Files that exist are overwritten.

## `polyacc fmt`

`polyacc fmt <spec>...` formats specs in place. There is one style, and nothing to configure but the
width.

| Option | |
|---|---|
| `--check` | Change nothing. Print the names of the files that would change, and fail if there are any |
| `--width <n>` | The width of lines. Default: 100 |
| `-` instead of a file | Format standard input to standard output |

```pact file=messy.polyacc messy
grammar Messy
token NUM(int)=/[0-9]+/ token "+"
start s
rule s=|a=NUM "+" b=NUM{a+b}|n=NUM{n}
```

```console exit=1
$ polyacc fmt --check messy.polyacc
messy.polyacc
```

```console
$ polyacc fmt messy.polyacc
$ cat messy.polyacc
grammar Messy
token NUM(int) = /[0-9]+/
token "+"
start s
rule s = | a=NUM "+" b=NUM { a + b } | n=NUM { n }
```

## `polyacc generate`

`polyacc generate <spec>` prints random inputs that the parser accepts, one on a line. Use them as
test data, or to see what your grammar really allows.

```console
$ polyacc generate sums.polyacc
63538 + 43 + 217934 + 43 ;
1 input(s) of `sums`, using 7 of its 8 productions
```

| Option | |
|---|---|
| `--count <n>` | How many. Default: enough to use every alternative of the grammar |
| `--seed <n>` | Other inputs. The same seed gives the same inputs. Default: 1 |
| `--depth <n>` | How deep rules nest. Default: 5 |
| `--start <rule>`, `-F <feature>` | As for [`polyacc run`](#polyacc-run) |
| `--json` | Each input as a JSON string |
| `-o <dir>` | Each input in a file of its own |

(The one alternative that is not used here is that with `error`.) The inputs fit the grammar, but an
action may still reject one with `fail`.

## `polyacc dump`

`polyacc dump <spec>` shows the declarations as polyacc understands them, with the types of the
rules:

```console
$ polyacc dump sums.polyacc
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

## `polyacc states`

`polyacc states <spec>` prints the states of the LR parser: the items, what the parser does for each
token, and at the end the [pairs of brackets](rules.md#error-messages) that error messages use. You
need it to understand a [conflict](rules.md#conflicts), or the numbers in a trace.

```console
$ polyacc states sums.polyacc
...
state 8
    line -> sum . ";"
    sum -> sum . "+" NUM
    sum -> sum . "-" NUM
    on "+"          shift 10
    on ";"          shift 11
    on "-"          shift 12
...
```

In state 8 a `sum` has been read. A `"+"` leads to state 10, and so on. An item such as
`line -> sum . ";"` is an alternative with a dot for the place that has been reached.

With features, there is a table for each combination that has a grammar of its own.

## `polyacc graph`

`polyacc graph <spec>` prints the states as a graph for [Graphviz](https://graphviz.org):
`polyacc graph sums.polyacc | dot -Tsvg > states.svg`. States with a conflict are red.

| Option | |
|---|---|
| `--lexer` | Draw the lexer instead |
| `--rules` | Draw which rules use which |
| `--state <n>` | Only the states near state `n` |
| `--depth <k>` | With `--state`: up to `k` steps from it. Default: 2 |
| `-F <feature>` | As for [`polyacc run`](#polyacc-run) |

```console
$ polyacc graph sums.polyacc --state 0 --depth 1
digraph lr {
  rankdir=LR;
  node [shape=box, fontname="monospace", fontsize=10];
  edge [fontname="monospace", fontsize=10];
  s0 [label="state 0\lsums' -> . sums EOF\lreduce list_rev(line) -> ε on $ error NUM\l", style="bold,filled", fillcolor=lightyellow];
  s1 [label="state 1\lsums' -> sums . EOF\laccept\l"];
  s2 [label="state 2\lsums -> list(line) .\lreduce sums -> list(line) on $\l"];
  s3 [label="state 3\llist_rev(line) -> list_rev(line) . line\llist(line) -> list_rev(line) .\lreduce list(line) -> list_rev(line) on $\l"];
  s0 -> s1 [label="sums", style=dashed];
  s0 -> s2 [label="list(line)", style=dashed];
  s0 -> s3 [label="list_rev(line)", style=dashed];
}
```

## `polyacc ir`

`polyacc ir <spec>` writes everything that a backend needs to generate a parser: types, actions and
tables. It is for debugging, and for tools and backends of your own. [IR.md](../IR.md) describes it.

| Option | |
|---|---|
| `--json` | JSON instead of an S-expression |
| `--code` | Writes the actions alone, translated into simple steps ([what they mean](../DESIGN.md#51-the-action-ir)), for debugging polyacc |
| `-o <file>` | Write to a file |
| `--width <n>`, `--indent <n>`, `--compact` | As for [`polyacc run`](#polyacc-run) |

```console
$ polyacc ir sums.polyacc
{Ir
...
```

## `polyacc conformance`

`polyacc conformance --target <name>` checks that the parsers of a backend of your own behave as
those of the built-in ones. It belongs to a program that adds a backend to polyacc:
[IR.md](../IR.md) describes how to write one, and
[`examples/backend-plugin`](../../examples/backend-plugin) is an example.

| Option | |
|---|---|
| `--target <name>` | The backend. `interp` is `polyacc run` |
| `--spec <spec>` | Test with this spec only. Can be given several times |
| `--manifest <file>` | Test with the specs in this list. Default: `tests/cross/conformance.manifest` |
| `--jobs <n>` | How many specs to test at the same time |
| `--keep <dir>` | Keep the generated files here |
