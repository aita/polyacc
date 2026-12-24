# polyacc

polyacc is a parser generator. You describe a language in one file, its tokens, its grammar and the
syntax tree to build, and polyacc generates a lexer and a parser for it, in Python, Go, Rust, C,
C++, OCaml, TypeScript or Java. The generated code needs nothing but the standard library of its
language.

> polyacc is in development. There is no release yet, and the spec language may still change.

## What makes it different

- **One spec for eight languages.** All generated parsers build the same tree, and report the same
  errors with the same messages.
- **Actions are checked.** They are written in a small, pure language of polyacc's own,
  [Pact](docs/reference/pact.md), with algebraic data types, pattern matching and functions. A type
  error or a forgotten case is found before any code is generated.
- **No generated code needed to try a grammar.** `polyacc run` parses an input with a spec directly,
  and prints the tree. It can also show every step.
- **Error messages without work.** ``expected ")" before ";"; "(" at 1:7 has no matching ")"`` is
  made from the grammar alone.
- **Recovery and repair.** A parser can go on after an error, and mend a missing `;` on the way, so
  it reports all errors at once and still gives a tree.
- **Checks in the spec.** Undefined names and the like are reported by a function in the spec, in
  every language, as diagnostics whose level the user can change.
- **Dialects.** One spec can describe several versions of a language. The user of the parser chooses
  with [features](docs/reference/spec.md#feature).
- **LR(1) and GLR.** Every LR(1) grammar works, with precedences as in yacc. For ambiguous languages
  there are [GLR parsers](docs/reference/rules.md#glr-parsers).
- **Context without hacks.** [Effects](docs/reference/effects.md) let a grammar depend on what was
  read before, such as C's `typedef` names. (In `polyacc run` for now, not yet in the generated
  parsers.)
<!-- soon: effects in the generated parsers -->

## Installation

You need [Rust](https://rustup.rs) 1.83 or later. polyacc has no dependencies.

```sh install
git clone https://github.com/aita/polyacc
cd polyacc
cargo install --path .
```

This puts the command `polyacc` in Cargo's directory for programs, usually `~/.cargo/bin`.

## An example

This spec, `config.polyacc`, describes a simple configuration language:

```pact file=config.polyacc
grammar Config

type Value =
  | Num(int)
  | Text(string)
  | Items(List<Value>)

type Entry =
  | Set { name: string, value: Value }
  | Bad

token NUM(int)     = /[0-9]+/
token NAME(string) = /[a-z_]+/
token "=" "[" "]" "," ";"
skip /[ \n]+/
skip /#[^\n]*/

start config

rule config = | es=entry* { es }

rule entry =
  | x=NAME "=" v=value ";" { Set { name: x, value: v } }
  | error ";"              { Bad }

rule value =
  | n=NUM                                 { Num(n) }
  | s=NAME                                { Text(s) }
  | "[" vs=separated_list(",", value) "]" { Items(vs) }
```

Try it at once:

```console
$ polyacc run config.polyacc -e 'port = 80; hosts = [alpha, beta];'
[(Set :name "port" :value (Num 80))
  (Set :name "hosts" :value (Items [(Text "alpha") (Text "beta")]))]
```

```console exit=1
$ polyacc run config.polyacc -e 'port = ; hosts = [alpha, beta; debug = 1;'
<-e>:1:8: error: expected a value after `=`, found ";"
<-e>:1:30: error: expected "]" before ";"; "[" at 1:18 has no matching "]"
[Bad Bad (Set :name "debug" :value (Num 1))]
```

Then generate a parser, here for Python,

```console
$ polyacc build config.polyacc --target python
wrote ./config.py (22 states, 15 productions)
```

and use it:

```python file=main.py
import config

result = config.try_parse_config("port = 80; hosts = [alpha, beta]; debug 1;")
for entry in result.value or []:
    match entry:
        case config.Set(name, config.Num(n)):
            print(name, "is the number", n)
        case config.Set(name, value):
            print(name, "is", config.to_sexp(value))
for error in result.errors:
    print("error at", error)
```

```console
$ python3 main.py
port is the number 80
hosts is (Items [(Text "alpha") (Text "beta")])
error at 1:41: expected "=" before NUM
```

The same in Go:

```text file=go.mod
module example

go 1.21
```

```go file=main.go
package main

import (
	"fmt"

	"example/config"
)

func main() {
	result := config.TryParseConfig("port = 80; hosts = [alpha, beta]; debug 1;")
	for _, entry := range result.Value {
		if set, ok := entry.(*config.Set); ok {
			fmt.Println(set.Name, "is", config.ToSexp(set.Value))
		}
	}
	for _, err := range result.Errors {
		fmt.Println("error at", err)
	}
}
```

```console
$ polyacc build config.polyacc --target go -o config
wrote config/config.go (22 states, 15 productions)
$ go run main.go
port is (Num 80)
hosts is (Items [(Text "alpha") (Text "beta")])
error at 1:41: expected "=" before NUM
```

## Documentation

- The [tutorial](docs/tutorial.md) builds a calculator, step by step, with programs in all eight
  languages.
- The [reference](docs/reference/README.md) describes the spec language, the command line, and the
  API of each target.
- [`examples/`](examples) has larger specs, among them [C from C89 to C23](examples/c/c.polyacc) and
  [C++17](examples/cpp17/cpp17.polyacc).
- [`python/polycparser`](python/polycparser/README.md) is a Python package made with polyacc: a
  parser and preprocessor for C.
- For those who work on polyacc: the [design document](docs/DESIGN.md), and the [IR](docs/IR.md) for
  writing backends.

## License

polyacc is under the [MIT license](LICENSE). The code that it generates is yours to use without any
conditions: see [LICENSE-GENERATED.md](LICENSE-GENERATED.md). The first lines of each generated file
say so too. The Unicode tables in the source are under the [Unicode license](LICENSE-UNICODE.txt).
