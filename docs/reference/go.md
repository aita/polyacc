# Go

`polypact build notes.polypact --target go -o notes` writes one file, `notes/notes.go`, in the package
`notes`. It needs Go 1.21 or later and only the standard library. If `gofmt` is installed, polypact
formats the file with it.
`--opt package=<name>` gives the package another name ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in Go. The [tutorial](../tutorial/go.md)
has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```text file=go.mod
module example

go 1.21
```

```go file=main.go
package main

import (
	"fmt"

	"example/notes"
)

type externs struct{}

func (externs) Unquote(text string) string {
	if text == `""` {
		panic(&notes.ActionError{Message: "empty text"})
	}
	return text[1 : len(text)-1]
}

const input = `note "milk" ! due 12/24 "whole" link "https://example.org" as "shop";
note "rest" line;`

func main() {
	all, err := notes.ParseNotes(input, externs{}, nil)
	if err != nil {
		panic(err)
	}
	for _, n := range all {
		fmt.Println(n.Loc.Start, n.Title, n.Priority)
		if n.Due != nil {
			fmt.Printf("  due %d/%d\n", n.Due.F0, n.Due.F1)
		}
		for _, p := range n.Body {
			switch p := p.(type) {
			case *notes.Text:
				fmt.Println("  text:", p.F0)
			case *notes.Link:
				label := "no label"
				if p.Label != nil {
					label = *p.Label
				}
				fmt.Println("  link:", p.Url, label)
			case *notes.Line:
				fmt.Println("  line")
			}
		}
	}

	_, err = notes.ParseNotes(`note "";`, externs{}, nil)
	fmt.Println(err)
}
```

```console
$ polypact build notes.polypact --target go -o notes
wrote notes/notes.go (28 states, 20 productions)
$ go run main.go
1:1 milk High
  due 12/24
  text: whole
  link: https://example.org shop
2:1 rest Low
  line
1:6: empty text
```

## Functions

For a start rule `notes`. The arguments in brackets are there only if the spec has
[externs](#externs) or [features or diagnostics](api.md#features-and-levels).

| Function | Result |
|---|---|
| `ParseNotes(text[, externs], options)` | The value and an `error`, which is a `*ParseError` |
| `ParseNotesTokens(tokens[, externs], options)` | The same from a `[]Token` |
| `CheckNotes([externs, ]value[, levels])` | A `[]Report`. Only with `#[check]` |
| `StartNotes([externs][, features])` | An `*InputNeeded` |
| `Tokenize(text[, externs][, features][, skipped])` | A `[]Token` |
| `ToSexp(value)` | The [S-expression](cli.md#polypact-run) |

- `SyntaxError` has the fields `Loc`, `Message`, `Expected` and `Found`. `Error()` gives
  `1:5: message`.
- `ParseError` has the fields `Errors` (the syntax errors), `Diagnostics` (the reports) and
  `HasValue`: whether the value was returned beside it. `Error()` gives the first error, and how many
  more there are. `errors.As` finds the first `*SyntaxError` in it.
- The options are a `*ParseOptions`, or `nil` for the defaults. A field that is not set has its
  default. `MaxErrors` is how many errors to find before the parser stops (100), and `MaxDepth`
  how deep values may be [nested](api.md#the-limit-of-nesting) (1000). `Features` and `Levels` are there only if the spec has features or diagnostics, and `GlrLimit` only with `#[glr]`.
  `Reports`, a pointer to a `[]Report`, gets the reports, also if the parse succeeds.
- `Report` has the fields `Level` (`LevelWarning` or `LevelError`), `Diagnostic` (or `nil`),
  `Message` and `Loc`.
- `Features{Gnu: true, Std: StdC17}` has a field for each feature. `Levels` has one for each
  diagnostic, and `Set(nameOrCode, level)`. A field that is not set keeps the level of the check. `Diagnostics` lists
  the diagnostics, and `DiagnosticInfoOf(d)` gives the code and name of one.
- `Token` has the fields `Kind`, `Value`, `Loc` and `Text`. The kinds are `TokEOF`, `TokSTRING` and
  so on. A token of another kind is an error in the input.
- With [handlers](effects.md), `States` has a field for the state of each, `Scopes` for `Scopes`.
  `NewStates([externs])` gives the initial ones of the spec, and an error too if one can raise an error. The
  options have a field `States`, a pointer, for the states at the start, and `StartNotes` takes it as its last
  argument (`nil`: the initial ones). `env.States()` and the field `States` of `Accepted` are those at
  that point.

## Types

| Pact | Go |
|---|---|
| `int`, `float`, `bool`, `string` | `int64`, `float64`, `bool`, `string` |
| `List<T>` | `[]T`. Do not change the elements: lists may share them |
| `Option<T>` | `nil` for `None`. `T` itself if it is a variant or record, otherwise `*T`. `Option<Option<int>>` is `**int64`: `Some(None)` is a pointer to `nil` |
| `(A, B)`, `()` | `Tuple2[A, B]` with the fields `F0` and `F1`, `struct{}` |
| `Map<K, V>` | `*Map[K, V]`, with `Get` (the value, and whether there is one), `Set`, `Remove`, `Len` and `Keys`, which takes a function that says which of two keys is less |
| an enumeration | an integer type with constants, `High`, and `String()` |
| a variant type | an interface, `Part`, and a struct for each constructor. Values are pointers: `*Text`, `*Link`, `*Line` |
| a record | a pointer to a struct, `*Note` |
| `loc` | `Loc{Start, End}`, of two `Pos{Offset, Line, Col}` |

- Fields are capitalized. Those without a name are `F0`, `F1` and so on.
- Every value of a variant type has the method `Location()`. If you make a value yourself, set the
  field `L`.
- A name that is taken, such as a type and a constructor that are both called `Binop`, gets a `_` at
  the end.

## Types that you have already

If your program has a package with types for the tree, the parser can make values of those, and nothing has to be converted.
The spec still says what the tree looks like, as for any target. A table says which types your packages have, and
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

and this package

```text file=go.mod
module example

go 1.21
```

```go file=ast/ast.go
package ast

type Pos struct{ Line, Column, EndLine, EndColumn int }

type Expr interface{ expr() }

type Num struct {
	Pos   Pos
	Value int64
}

type Binary struct {
	Pos         Pos
	Op          Op
	Left, Right Expr
}

func (*Num) expr()    {}
func (*Binary) expr() {}

type Op int

const (
	Plus Op = iota
	Minus
)
```

begin with the table that `polypact types` makes from the spec, which says that the package has all types, with the names of
the parser's own types:

```console
$ polypact types arith.polypact --target go --module example/ast -o arith.types
```

Then give the names of your package with `as`, where they are others, and take out the types that it does not have:

```text file=arith.types
extern go "example/ast"

type loc as Pos
type Expr { loc as Pos } = Num(Value) | Bin as Binary
type Op = Add as Plus | Sub as Minus
```

- `extern go "example/ast"` is the import path of the package that has the types after it, up to the next `extern`. `"."` is
  the package of the parser: for types that you write in a file beside the generated one.
- What has the same name in your package can be left out, as the fields of `Bin` here. The names are those of the
  spec, and `as` gives yours: `Bin { left as Lhs } as Binary`. "The same name" is the one that the parser would use itself:
  `Left` for `left`, and `EndLine` for `end_line`. In another package, all names must start with a capital letter.
- `type loc` is the struct of locations. Its fields are `Line`, `Column`, `EndLine` and `EndColumn`, of type `int`, which count
  from 1. Other names go as in a record: `type loc = { column as Col }`. It is needed if some type has a location.
- `{ loc as Pos }` after the name of a variant type is the field with the location, which all its constructors have.
  Without it, they have none.
- `Num(Value)` names fields that have no names in the spec, in their order.
- A variant type is an interface, and may have any methods or none. Its values are pointers to the structs of the
  constructors, so `*Num` must implement it. A record is a pointer to a struct. An enumeration can have any type that
  has constants, such as a `string`.
- Your structs need every field of the spec, with the same type (see [Types](#types)). If one is missing, `go build` says so
  in the generated file: `unknown field Op in struct literal`. It is no error if your struct has more fields than
  that: they are zero.
- A type that is not in the table is generated as before. A type in the table can only contain others that are in it.

With the table, `arith.ParseExpr` returns an `ast.Expr`:

```go file=main.go
package main

import (
	"fmt"

	"example/arith"
	"example/ast"
)

func evaluate(e ast.Expr) int64 {
	switch e := e.(type) {
	case *ast.Num:
		return e.Value
	case *ast.Binary:
		if e.Op == ast.Plus {
			return evaluate(e.Left) + evaluate(e.Right)
		}
		return evaluate(e.Left) - evaluate(e.Right)
	}
	panic("unreachable")
}

func main() {
	e, err := arith.ParseExpr("1 + 2 - 4", nil)
	if err != nil {
		panic(err)
	}
	fmt.Println(evaluate(e))
	fmt.Println(arith.ToSexp(e))
}
```

```console
$ polypact build arith.polypact --target go --types arith.types -o arith
wrote arith/arith.go (8 states, 5 productions)
$ go run main.go
-1
(Bin :left (Bin :left (Num 1) :op Add :right (Num 2)) :op Sub :right (Num 4))
```

- `ToSexp` shows the values as the names of the spec, and the functions of the spec work on them.
- Your locations have no offsets. Where a function of the spec takes the location of a node, the offsets are 0.
- Not with a table: types with a field `loc: loc` of their own, and locations in lists, options, maps and tuples.
  There is an error that says so.
- Your package cannot import the parser, which imports it.

## Externs

`Externs` is an interface with a method for each `extern`, whose names are capitalized. A method
panics with an `*ActionError` to report an error of the input. The parser catches it.

## Checkpoints

`Checkpoint` is an interface. Its values are `*InputNeeded` (field `Env`), `*Shifting` (`Before`,
`After`), `*AboutToReduce` (`Env`, `Production`), `*HandlingError` (`Env`, `Error`), `*Accepted`
(`Value`, `Errors`) and `*Rejected` (`Error`, `Errors`). The methods of `*Env` are `State`,
`Lookahead`, `Errors`, `ExpectedTokens`, `Acceptable`, `Stack`, `Top`, `Pop`, `Items` (`-1` for the
current state) and `Production`.

```go file=complete.go
package main

import (
	"fmt"

	"example/notes"
)

type externs struct{}

func (externs) Unquote(text string) string { return text[1 : len(text)-1] }

func expected(text string) []string {
	var cp notes.Checkpoint = notes.StartNotes(externs{})
	for _, t := range notes.Tokenize(text, externs{}) {
		in, ok := cp.(*notes.InputNeeded)
		if !ok || t.Kind == notes.TokEOF {
			break
		}
		cp = resume(in.Offer(t))
	}
	if in, ok := cp.(*notes.InputNeeded); ok {
		return in.Env.ExpectedTokens()
	}
	return nil
}

func resume(cp notes.Checkpoint) notes.Checkpoint {
	for {
		switch c := cp.(type) {
		case *notes.Shifting:
			cp = c.Resume()
		case *notes.AboutToReduce:
			cp = c.Resume()
		default:
			return cp
		}
	}
}

func main() {
	fmt.Println(expected(`note "milk" due 12`))
	fmt.Println(expected(`note "milk" link "url"`))
}
```

```console
$ go run complete.go
["/"]
[STRING "link" "as" "line" ";"]
```

## Goroutines

The trees never change, so goroutines can share them, except for maps: reading an older version of a
[`Map`](expressions.md#maps) changes how it is stored. Do not use versions of the same map in several
goroutines at once.
