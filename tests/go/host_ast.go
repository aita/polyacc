// Package ast has types written by hand, for host.types.
package ast

import "hosttest/ast/sign"

// Span is a location.
type Span struct {
	Line, Col, EndLine, EndCol int
}

// Lit is an *IntLit, *StrLit or *NullLit.
type Lit interface{ lit() }

type (
	IntLit  struct{ Value int64 }
	StrLit  struct{ Value string }
	NullLit struct{}
)

func (*IntLit) lit()  {}
func (*StrLit) lit()  {}
func (*NullLit) lit() {}

// Expr is any type here: it has no methods.
type Expr interface{}

type (
	Const struct {
		At    Span
		Value Lit
	}
	Name struct {
		At Span
		Id string
	}
	Binary struct {
		At   Span
		Op   sign.Sign
		X, Y Expr
	}
	Call struct {
		At   Span
		Func Expr
		Args []*Arg
	}
)

// Arg is an argument of a call.
type Arg struct {
	Name  *string
	Value Expr
	Where Span
}
