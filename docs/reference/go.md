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
