# The tutorial in Go

The programs of the [tutorial](../tutorial.md), step by step, in Go. You need Go 1.21 or later.

Work in the directory where your `calc.polypact` is. To start somewhere in the middle, take the spec
from this directory: [`step5.polypact`](step5.polypact), say, is `calc.polypact` after step 5. The API
is described in the [reference](../reference/go.md).

Make a module:

```text file=go.mod
module example

go 1.21
```

## Step 1

<!-- copy docs/tutorial/step1.polypact calc.polypact -->

The parser is a package, `calc`, in a directory of its own.

```go file=tokens/main.go
package main

import (
	"fmt"

	"example/calc"
)

func main() {
	for _, t := range calc.Tokenize("12 345") {
		fmt.Printf("%s %d %q %v\n", t.Loc, t.Kind, t.Text, t.Value)
	}
}
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (4 states, 2 productions)
$ go run ./tokens
1:1-1:3 2 "12" 12
1:4-1:7 2 "345" 345
1:7-1:7 0 "" <nil>
```

`Kind` is a number. The package has a constant for each: `calc.TokNUM` is 2.

## Step 2

<!-- copy docs/tutorial/step2.polypact calc.polypact -->

```go file=calculate/main.go
package main

import (
	"fmt"
	"log"

	"example/calc"
)

func main() {
	value, err := calc.ParseProgram("1 + 2 * (3 - -4)", nil)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(value)
}
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (20 states, 11 productions)
$ go run ./calculate
15
```

`int` is `int64` in Go.

## Step 3

<!-- copy docs/tutorial/step3.polypact calc.polypact -->

A variant type such as `Expr` is an interface, and each constructor a struct. Values are pointers to
them. Parts without a name are called `F0`, `F1` and so on.

```go file=evaluate/main.go
package main

import (
	"fmt"
	"log"

	"example/calc"
)

func evaluate(e calc.Expr) int64 {
	switch e := e.(type) {
	case *calc.Num:
		return e.F0
	case *calc.Neg:
		return -evaluate(e.F0)
	case *calc.Bin:
		a, b := evaluate(e.Lhs), evaluate(e.Rhs)
		switch e.Op {
		case calc.Add:
			return a + b
		case calc.Sub:
			return a - b
		case calc.Mul:
			return a * b
		case calc.Div:
			return a / b
		}
	}
	panic("unknown expression")
}

func main() {
	tree, err := calc.ParseProgram("1 + 2 * 3", nil)
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(calc.ToSexp(tree))
	fmt.Println(evaluate(tree))
}
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (20 states, 11 productions)
$ go run ./evaluate
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
7
```

## Step 4

The types have not changed, so the program of step 3 works with the new parser as it is.

## Step 5

<!-- copy docs/tutorial/step5.polypact calc.polypact -->

Every constructor has a method `Location`.

```go file=interpret/main.go
package main

import (
	"fmt"
	"log"
	"os"

	"example/calc"
)

func evaluate(e calc.Expr, names map[string]int64) (int64, error) {
	switch e := e.(type) {
	case *calc.Num:
		return e.F0, nil
	case *calc.Var:
		value, ok := names[e.F0]
		if !ok {
			return 0, fmt.Errorf("%s: %s is not defined", e.Location().Start, e.F0)
		}
		return value, nil
	case *calc.Neg:
		a, err := evaluate(e.F0, names)
		return -a, err
	case *calc.Bin:
		a, err := evaluate(e.Lhs, names)
		if err != nil {
			return 0, err
		}
		b, err := evaluate(e.Rhs, names)
		if err != nil {
			return 0, err
		}
		switch e.Op {
		case calc.Add:
			return a + b, nil
		case calc.Sub:
			return a - b, nil
		case calc.Mul:
			return a * b, nil
		case calc.Div:
			if b == 0 {
				return 0, fmt.Errorf("%s: division by zero", e.Location().Start)
			}
			return a / b, nil
		}
	}
	panic("unknown expression")
}

func run(program []calc.Stmt) error {
	names := map[string]int64{}
	for _, s := range program {
		switch s := s.(type) {
		case *calc.Let:
			value, err := evaluate(s.F1, names)
			if err != nil {
				return err
			}
			names[s.F0] = value
		case *calc.Print:
			value, err := evaluate(s.F0, names)
			if err != nil {
				return err
			}
			fmt.Println(value)
		}
	}
	return nil
}

func main() {
	text, err := os.ReadFile(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	program, err := calc.ParseProgram(string(text), nil)
	if err != nil {
		log.Fatal(err)
	}
	if err := run(program); err != nil {
		fmt.Println(err)
	}
}
```

With `area.calc` from the tutorial:

```calc file=area.calc
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
print height / (width - 4);
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (29 states, 15 productions)
$ go run ./interpret area.calc
52
4:7: division by zero
```

## Step 6

<!-- copy docs/tutorial/step6.polypact calc.polypact -->

```go file=errors/main.go
package main

import (
	"errors"
	"fmt"
	"strings"

	"example/calc"
)

func main() {
	_, err := calc.ParseProgram("let x = ;", nil)
	var e *calc.SyntaxError
	if errors.As(err, &e) {
		fmt.Println(e)
		fmt.Println(e.Loc.Start.Line, e.Loc.Start.Col)
		fmt.Println(e.Message)
		fmt.Println("found:", e.Found)
		fmt.Println("expected:", strings.Join(e.Expected, ", "))
	}
}
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (29 states, 15 productions)
$ go run ./errors
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM, NAME, "-", "("
```

## Step 7

<!-- copy docs/tutorial/step7.polypact calc.polypact -->

```go file=recover/main.go
package main

import (
	"errors"
	"fmt"
	"log"
	"os"

	"example/calc"
)

func main() {
	text, err := os.ReadFile(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	program, err := calc.ParseProgram(string(text), nil)
	var failed *calc.ParseError
	if errors.As(err, &failed) {
		for _, e := range failed.Errors {
			fmt.Printf("%s:%s: %s\n", os.Args[1], e.Loc.Start, e.Message)
		}
	}
	if err == nil || failed.HasValue {
		fmt.Println(len(program), "statements")
	}
}
```

With `wrong.calc` from the tutorial:

```calc file=wrong.calc
let a = 2
let b = a * ;
print (a + b;
print b;
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (31 states, 17 productions)
$ go run ./recover wrong.calc
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

## Step 8

<!-- copy docs/tutorial/step8.polypact calc.polypact -->

In a spec with diagnostics, the options have the levels. A level that is not set keeps that of the
check. `Reports` gets the reports, also if the parse succeeds.

```go file=diagnose/main.go
package main

import (
	"fmt"

	"example/calc"
)

const source = "let a = 2; print a + b; print a / 0;"

func main() {
	var reports []calc.Report
	_, err := calc.ParseProgram(source, &calc.ParseOptions{Reports: &reports})
	for _, r := range reports {
		fmt.Printf("%s: %s: %s\n", r.Loc.Start, r.Level, r.Message)
		if d, ok := r.Diagnostic.(*calc.UndefinedName); ok {
			fmt.Println("  the name is", d.F0)
		}
	}
	fmt.Println(err)

	levels := calc.Levels{UndefinedName: calc.LevelWarning, DivisionByZero: calc.LevelNone}
	_, err = calc.ParseProgram(source, &calc.ParseOptions{Levels: levels, Reports: &reports})
	fmt.Println(len(reports), err)
}
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (31 states, 17 productions)
$ go run ./diagnose
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
1:22: `b` is not defined
1 <nil>
```

## Step 9

<!-- copy docs/tutorial/step9.polypact calc.polypact -->

The options have the features too.

```go file=features/main.go
package main

import (
	"fmt"
	"log"

	"example/calc"
)

func main() {
	features := calc.Features{Power: true, Comments: calc.CommentsSlashes}
	program, err := calc.ParseProgram("print 2 ** 10;  // 1024", &calc.ParseOptions{Features: features})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(calc.ToSexp(program))
}
```

```console
$ polypact build calc.polypact --target go -o calc
wrote calc/calc.go (64 states in 2 tables, 18 productions)
$ go run ./features
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```
