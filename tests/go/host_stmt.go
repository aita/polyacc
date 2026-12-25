package host

import (
	"fmt"
	"strings"

	"hosttest/ast"
)

// Stmt is a type in the package of the parser, for host.types.
type Stmt interface {
	fmt.Stringer
	stmt()
}

type (
	Let struct {
		name  string
		value ast.Expr
		at    ast.Span
	}
	eval struct {
		value ast.Expr
		at    ast.Span
	}
	Block struct {
		body []Stmt
		at   ast.Span
	}
)

func (*Let) stmt()   {}
func (*eval) stmt()  {}
func (*Block) stmt() {}

func span(s ast.Span) string {
	return fmt.Sprintf("%d:%d-%d:%d", s.Line, s.Col, s.EndLine, s.EndCol)
}

func lit(l ast.Lit) string {
	switch l := l.(type) {
	case *ast.IntLit:
		return fmt.Sprint(l.Value)
	case *ast.StrLit:
		return `"` + l.Value + `"`
	}
	return "null"
}

func expr(e ast.Expr) string {
	switch e := e.(type) {
	case *ast.Const:
		return lit(e.Value) + "@" + span(e.At)
	case *ast.Name:
		return e.Id + "@" + span(e.At)
	case *ast.Binary:
		return fmt.Sprintf("(%s %s %s)@%s", expr(e.X), e.Op, expr(e.Y), span(e.At))
	case *ast.Call:
		var args []string
		for _, a := range e.Args {
			name := "_"
			if a.Name != nil {
				name = *a.Name
			}
			args = append(args, fmt.Sprintf("%s=%s in %s", name, expr(a.Value), span(a.Where)))
		}
		return fmt.Sprintf("%s(%s)@%s", expr(e.Func), strings.Join(args, ", "), span(e.At))
	}
	panic("unreachable")
}

func (s *Let) String() string  { return "let " + s.name + " = " + expr(s.value) + "@" + span(s.at) }
func (s *eval) String() string { return expr(s.value) + "@" + span(s.at) }
func (s *Block) String() string {
	var all []string
	for _, x := range s.body {
		all = append(all, x.String())
	}
	return "{" + strings.Join(all, "; ") + "}@" + span(s.at)
}
