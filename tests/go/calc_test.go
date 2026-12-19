package calc

import (
	"strings"
	"testing"
)

func TestTypedResult(t *testing.T) {
	p, err := ParseProgram("def f(x) = x * 2; f(1 + 2)")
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
	_, err := ParseProgram("1 + * 2")
	se, ok := err.(*SyntaxError)
	if !ok || se.Found != `"*"` || se.Error() != `1:5: unexpected "*"; expected NUM, IDENT, "-", "(", "let", "if"` {
		t.Fatalf("err: %v", err)
	}
	r := TryParseProgram("1 + * 2")
	if r.Accepted || r.OK() || len(r.Errors) != 1 || r.Value != nil {
		t.Fatalf("result: %+v", r)
	}
	if ok := TryParseProgram("1 + 2"); !ok.OK() || ToSexp(ok.Value) != "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}" {
		t.Fatalf("ok: %+v", ok)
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
	if top == nil || top.Symbol != "NUM" || top.Value.(int64) != 1 {
		t.Fatalf("top %+v", top)
	}
	if items := env.Items(-1); len(items) != 1 || items[0].String() != "expr -> NUM ." {
		t.Fatalf("items %v", items)
	}
	if env.Pop().Top().Symbol != "list(def)" || StartProgram().Env.Top() != nil {
		t.Fatal(env.Pop().Stack())
	}
}
