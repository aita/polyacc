// Java API tests against the generated calc parser (compiled with javac, run with assertions on).
import calc.Calc;
import calc.Calc.*;

import java.util.Iterator;
import java.util.List;

public class CalcApi {
    static void check(boolean cond, String what) {
        if (!cond) {
            throw new AssertionError(what);
        }
    }

    static void eq(Object got, Object want) {
        if (!got.equals(want)) {
            throw new AssertionError("got " + got + ", want " + want);
        }
    }

    static void typedResult() {
        Program p = Calc.parseProgram("def f(x) = x * 2; f(1 + 2)");
        eq(p.defs().size(), 1);
        eq(p.defs().get(0).name(), "f");
        eq(p.defs().get(0).params(), List.of("x"));
        eq(p.defs().get(0).loc().toString(), "1:1-1:18");
        // Pattern matching on the sealed interface and its records
        if (!(p.main() instanceof Expr.Call(String fn, List<Expr> args, Loc loc))) {
            throw new AssertionError(p.main().toString());
        }
        eq(fn, "f");
        eq(loc.toString(), "1:19-1:27");
        String op = switch (args.get(0)) {
            case Expr.Binop b -> b.op().toString();
            default -> "?";
        };
        eq(op, "ADD");
        eq(args.get(0).loc().toString(), "1:21-1:26");
        // Equality ignores locations; constructors without a location are at NO_LOC
        eq(Calc.parseProgram("1+2").main(), Calc.parseProgram(" 1 + 2").main());
        eq(Calc.parseProgram("1+2").main(), new Expr.Binop(Binop.ADD, new Expr.Num(1), new Expr.Num(2)));
        eq(new Expr.Num(1).loc(), Calc.NO_LOC);
        // Lists are unmodifiable
        try {
            p.defs().add(p.defs().get(0));
            throw new AssertionError("modified a list");
        } catch (UnsupportedOperationException e) {
            // expected
        }
    }

    /** The error of a parse that fails. */
    static ParseError error(java.util.function.Supplier<Program> parse) {
        try {
            parse.get();
        } catch (ParseError e) {
            return e;
        }
        throw new AssertionError("no error");
    }

    static void errors() {
        ParseError e = error(() -> Calc.parseProgram("1 + * 2"));
        check(e.errors().size() == 1 && e.diagnostics().isEmpty() && !e.hasValue() && e.value() == null, "one error");
        eq(e.errors().get(0).found(), "\"*\"");
        eq(e.getMessage(), "1:5: expected an expression after `+`, found \"*\"");
        eq(Calc.toSexp(Calc.parseProgram("1 + 2", new ParseOptions())), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
        // A parser goes on to find more errors, unless it is told not to
        String many = "def f(= 1; 2 + $ )";
        ParseError all = error(() -> Calc.parseProgram(many));
        ParseError one = error(() -> Calc.parseProgram(many, new ParseOptions().maxErrors(1)));
        eq(all.errors().size(), 2);
        eq(one.errors(), all.errors().subList(0, 1));
        eq(one.getMessage(), one.errors().get(0).toString());
        eq(all.getMessage(), one.getMessage() + " (and 1 more error)");
        // EOF at the end may be left out
        List<Token> sum = Calc.tokenize("1 + 2");
        eq(Calc.parseProgramTokens(sum.subList(0, 3)), Calc.parseProgramTokens(sum));
        eq(error(() -> Calc.parseProgramTokens(List.of())).errors().get(0).found(), "end of input");
        List<Token> toks = Calc.tokenize("1 + * 2");
        eq(error(() -> Calc.parseProgramTokens(toks.subList(0, 4))).getMessage(), e.getMessage());
    }

    /** Feeds the tokens of src to cp until the parse ends. */
    static Checkpoint run(Checkpoint cp, String src) {
        Iterator<Token> toks = Calc.tokenize(src).iterator();
        while (true) {
            switch (cp) {
                case InputNeeded in -> cp = in.offer(toks.next());
                case Shifting s -> cp = s.resume();
                case AboutToReduce a -> cp = a.resume();
                case HandlingError h -> cp = h.resume();
                case Accepted a -> {
                    return a;
                }
                case Rejected r -> {
                    return r;
                }
            }
        }
    }

    static void checkpointsArePersistent() {
        Checkpoint cp = Calc.startProgram();
        for (Token tok : Calc.tokenize("1")) {
            if (tok.kind() == Calc.TOK_EOF) {
                break;
            }
            cp = ((InputNeeded) cp).offer(tok);
            while (cp instanceof Shifting || cp instanceof AboutToReduce) {
                cp = cp instanceof Shifting s ? s.resume() : ((AboutToReduce) cp).resume();
            }
        }
        InputNeeded saved = (InputNeeded) cp;
        Accepted a = (Accepted) run(saved, "* 3");
        eq(Calc.toSexp((Program) a.value()), "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}");
        a = (Accepted) run(saved, "- 4");
        eq(Calc.toSexp(a.value()), "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}");
        Rejected rj = (Rejected) run(saved, ")");
        eq(rj.error().found(), "\")\"");
        Env env = saved.env();
        eq(env.expectedTokens().get(0), "end of input");
        check(env.acceptable(Calc.TOK_PLUS) && !env.acceptable(Calc.TOK_NUM), "acceptable");
        StackElement top = env.top().get();
        // The action that makes an expr of the number has run: it needs no next token
        eq(top.symbol(), "expr");
        eq(Calc.toSexp(top.value()), "(Num 1)");
        eq(env.items(-1).size(), 5);
        eq(env.items(-1).get(0).toString(), "program -> list(def) expr .");
        eq(env.pop().get().top().get().symbol(), "list(def)");
        check(Calc.startProgram().env().top().isEmpty(), "empty stack");
    }

    /** {@code [x, ..xs]}: the lists share an array, and threads may share the lists. */
    static void prepend() {
        List<Long> base = List.of();
        for (long i = 0; i < 100_000; i++) {
            base = cons(i, base);
        }
        List<Long> xs = base;
        List<List<Long>> all = java.util.stream.LongStream.range(0, 64).parallel().mapToObj(k -> cons(-k, xs.subList((int) (k / 32), xs.size()))).toList();
        for (int k = 0; k < 64; k++) {
            List<Long> l = all.get(k);
            eq(l.get(0), (long) -k);
            eq(l.subList(1, l.size()), xs.subList(k / 32, xs.size()));
        }
        eq(xs.get(0), 99_999L);
        eq(xs.toArray().length, 100_000);
        eq(xs.hashCode(), new java.util.ArrayList<>(xs).hashCode());
        try {
            xs.set(0, 1L);
            throw new AssertionError("the list can be modified");
        } catch (UnsupportedOperationException e) {
            // as it must be
        }
        try {
            xs.subList(5, 9).get(4);
            throw new AssertionError("an element after the end");
        } catch (IndexOutOfBoundsException e) {
            // as it must be
        }
    }

    @SuppressWarnings("unchecked")
    static List<Long> cons(long x, List<Long> xs) {
        try {
            var m = Calc.class.getDeclaredMethod("tyCons", Object.class, List.class);
            m.setAccessible(true);
            return (List<Long>) m.invoke(null, x, xs);
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
    }

    public static void main(String[] args) {
        prepend();
        typedResult();
        errors();
        checkpointsArePersistent();
        System.out.println("ok");
    }
}
