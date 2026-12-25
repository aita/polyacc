// The parser of tests/ocaml/host.polypact with host.types: the output is that of host_test.ml.
package main

import (
	"errors"
	"fmt"

	"hosttest/ast"
	"hosttest/ast/sign"
	"hosttest/host"
)

type externs struct{}

func (externs) Known(name string, e ast.Expr) bool {
	c, ok := e.(*ast.Const)
	if ok {
		_, ok = c.Value.(*ast.NullLit)
	}
	return ok || name == "old"
}

func main() {
	for _, text := range []string{"let x = 1 + 2 - y;\n{ f(1, a = \"s\")(null); }", "let old =\n  0 + f(a = 1);", "1 ! 2; a ! b = 3;", "let x = null; 1 +;"} {
		all, err := host.ParseStmts(text, externs{}, nil)
		var e *host.ParseError
		if errors.As(err, &e) {
			for _, x := range e.Errors {
				fmt.Printf("%s: %s\n", x.Loc.Start, x.Message)
			}
			continue
		}
		for _, s := range all {
			fmt.Println(s)
		}
		fmt.Println(host.ToSexp(all))
	}
	if host.ToSexp(sign.Plus) != "Add" || host.ToSexp(&ast.Name{Id: "a"}) != `(Name "a")` {
		panic("ToSexp")
	}
}
