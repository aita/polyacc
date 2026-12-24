package calc

import (
	"errors"
	"strings"
	"sync"
	"testing"
)

func TestTypedResult(t *testing.T) {
	p, err := ParseProgram("def f(x) = x * 2; f(1 + 2)", nil)
	if err != nil {
		t.Fatal(err)
	}
	if len(p.Defs) != 1 || p.Defs[0].Name != "f" || strings.Join(p.Defs[0].Params, ",") != "x" {
		t.Fatalf("defs: %+v", p.Defs)
	}
	call, ok := p.Main.(*Call)
	if !ok || call.Fn != "f" || len(call.Args) != 1 {
		t.Fatalf("main: %#v", p.Main)
	}
	b := call.Args[0].(*Binop_)
	if b.Op != Add || b.Location().String() != "1:21-1:26" {
		t.Fatalf("arg: %#v %s", b, b.Location())
	}
	if p.Defs[0].Loc.String() != "1:1-1:18" {
		t.Fatalf("def loc %s", p.Defs[0].Loc)
	}
}

func TestErrors(t *testing.T) {
	v, err := ParseProgram("1 + * 2", nil)
	pe, ok := err.(*ParseError)
	if !ok || v != nil || pe.HasValue || len(pe.Errors) != 1 || pe.Errors[0].Found != `"*"` || pe.Error() != "1:5: expected an expression after `+`, found \"*\"" {
		t.Fatalf("err: %v", err)
	}
	var se *SyntaxError
	if !errors.As(err, &se) || se != pe.Errors[0] {
		t.Fatalf("no SyntaxError in %v", err)
	}
	// A parser goes on to find more errors, unless it is told not to
	many := "def f(= 1; 2 + $ )"
	_, all := ParseProgram(many, nil)
	_, one := ParseProgram(many, &ParseOptions{MaxErrors: 1})
	first := one.(*ParseError).Errors
	if len(all.(*ParseError).Errors) != 2 || len(first) != 1 || all.Error() != first[0].Error()+" (and 1 more error)" || one.Error() != first[0].Error() {
		t.Fatalf("all: %v\none: %v", all, one)
	}
	_, all = ParseProgramTokens(Tokenize("$ $ $"), nil)
	if !strings.HasSuffix(all.Error(), " more errors)") {
		t.Fatalf("all: %v", all)
	}
	if v, err := ParseProgram("1 + 2", nil); err != nil || ToSexp(v) != "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}" {
		t.Fatalf("%v, %v", v, err)
	}
	// EOF at the end may be left out, and the tokens do not change
	toks := Tokenize("1 + 2")
	if v, err := ParseProgramTokens(toks[:len(toks)-1], nil); err != nil || ToSexp(v) != "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}" {
		t.Fatalf("%v, %v", v, err)
	}
	if _, err := ParseProgramTokens(nil, nil); err == nil || !strings.HasSuffix(err.Error(), "found end of input") {
		t.Fatalf("no tokens: %v", err)
	}
	toks = Tokenize("1 + * 2")
	_, err2 := ParseProgramTokens(toks[:len(toks)-1], nil)
	if err2 == nil || err2.Error() != err.Error() {
		t.Fatalf("without EOF: %v", err2)
	}
}

// drive runs the checkpoint loop to the end.
func drive(cp Checkpoint, src string) Checkpoint {
	toks := Tokenize(src)
	for {
		switch c := cp.(type) {
		case *InputNeeded:
			cp = c.Offer(toks[0])
			toks = toks[1:]
		case *Shifting:
			cp = c.Resume()
		case *AboutToReduce:
			cp = c.Resume()
		case *HandlingError:
			cp = c.Resume()
		default:
			return cp
		}
	}
}

func TestCheckpointsArePersistent(t *testing.T) {
	// Feed "1" and stop before EOF
	var cp Checkpoint = StartProgram()
	for _, tok := range Tokenize("1") {
		if tok.Kind == TokEOF {
			break
		}
		cp = cp.(*InputNeeded).Offer(tok)
	resume:
		for {
			switch c := cp.(type) {
			case *Shifting:
				cp = c.Resume()
			case *AboutToReduce:
				cp = c.Resume()
			default:
				break resume
			}
		}
	}
	saved := cp.(*InputNeeded)
	r1 := drive(saved, "* 3").(*Accepted)
	r2 := drive(saved, "- 4").(*Accepted)
	if ToSexp(r1.Value) != "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}" {
		t.Fatal(ToSexp(r1.Value))
	}
	if ToSexp(r2.Value) != "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}" {
		t.Fatal(ToSexp(r2.Value))
	}
	r3 := drive(saved, ")").(*Rejected)
	if r3.Error.Found != `")"` {
		t.Fatal(r3.Error)
	}
	env := saved.Env
	if env.ExpectedTokens()[0] != "end of input" || !env.Acceptable(TokPLUS) || env.Acceptable(TokNUM) {
		t.Fatal(env.ExpectedTokens())
	}
	top := env.Top()
	// The action that makes an expr of the number has run: it needs no next token
	if top == nil || top.Symbol != "expr" || ToSexp(top.Value) != "(Num 1)" {
		t.Fatalf("top %+v", top)
	}
	if items := env.Items(-1); len(items) != 5 || items[0].String() != "program -> list(def) expr ." {
		t.Fatalf("items %v", items)
	}
	if env.Pop().Top().Symbol != "list(def)" || StartProgram().Env.Top() != nil {
		t.Fatal(env.Pop().Stack())
	}
}

// The lists that `[x, ..xs]` makes share memory: neither a prepend nor an `append` in user code may
// change another list, in any goroutine.
func TestPrepend(t *testing.T) {
	check := func(xs []int64, first, rest int64) {
		if xs[0] != first {
			t.Errorf("first is %d, not %d", xs[0], first)
		}
		for i, x := range xs[1:] {
			if x != rest-int64(i) {
				t.Errorf("element %d is %d, not %d", i+1, x, rest-int64(i))
				return
			}
		}
	}
	var base []int64
	for i := int64(1); i <= 1000; i++ {
		base = tyCons(i, base)
	}
	var wg sync.WaitGroup
	for g := int64(0); g < 8; g++ {
		g := g
		wg.Add(1)
		go func() {
			defer wg.Done()
			var all [][]int64
			for k := int64(0); k < 200; k++ {
				xs := tyCons(g*1000+k, base[k:])
				if longer := append(xs, -1); len(longer) != len(xs)+1 {
					t.Error("append")
				}
				all = append(all, xs)
			}
			for k, xs := range all {
				check(xs, g*1000+int64(k), 1000-int64(k))
			}
		}()
	}
	wg.Wait()
	check(base, 1000, 999)
	if n := testing.AllocsPerRun(1000, func() { base = tyCons(0, base) }); n > 1 {
		t.Errorf("%v allocations for each element", n)
	}
	// Elements without a size have no address of their own
	units, more := []struct{}{}, []struct{}{}
	for i := 0; i < 50; i++ {
		units = tyCons(struct{}{}, units)
		more = tyCons(struct{}{}, tyCons(struct{}{}, more))
	}
	if len(units) != 50 || len(more) != 100 {
		t.Errorf("%d and %d units", len(units), len(more))
	}
}
