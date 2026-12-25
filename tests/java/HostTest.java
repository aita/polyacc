import com.example.Ast.Arg;
import com.example.Ast.Call;
import com.example.Ast.Expr;
import com.example.Ast.Lit;
import com.example.Ast.Span;
import com.example.stmts.Sign;
import com.example.stmts.Stmt;
import host.Host;
import java.util.List;
import java.util.stream.Collectors;

/** The parser of tests/ocaml/host.polypact with host.types: the output is that of host_test.ml. */
public final class HostTest {
    private HostTest() {}

    static String loc(Span s) {
        return s.line() + ":" + s.col() + "-" + s.endLine() + ":" + s.endCol();
    }

    static String lit(Lit l) {
        return switch (l) {
            case Lit.IntLit n -> Long.toString(n.value());
            case Lit.StrLit s -> '"' + s.value() + '"';
            case Lit.NullLit n -> "null";
        };
    }

    static String expr(Expr e) {
        return switch (e) {
            case Expr.Const(Lit value, Span at) -> lit(value) + "@" + loc(at);
            case Expr.Name n -> n.getId() + "@" + loc(n.span());
            case Expr.Binary(Expr a, Sign op, Expr b, Span at) -> "(" + expr(a) + " " + op + " " + expr(b) + ")@" + loc(at);
            case Call(Expr f, List<Arg> args, Span at) -> expr(f) + "(" + args.stream().map(HostTest::arg).collect(Collectors.joining(", ")) + ")@" + loc(at);
            default -> throw new IllegalArgumentException();
        };
    }

    static String arg(Arg a) {
        return a.name().orElse("_") + "=" + expr(a.value()) + " in " + loc(a.where());
    }

    static String stmt(Stmt s) {
        String text = switch (s) {
            case Stmt.Let(String name, Expr value, Span at) -> "let " + name + " = " + expr(value);
            case Stmt.Eval(Expr value, Span at) -> expr(value);
            case Stmt.Block(List<Stmt> body, Span at) -> body.stream().map(HostTest::stmt).collect(Collectors.joining("; ", "{", "}"));
        };
        return text + "@" + loc(s.loc());
    }

    public static void main(String[] args) {
        Host.Externs known = (name, e) -> name.equals("old") || e instanceof Expr.Const c && c.value() instanceof Lit.NullLit;
        List<String> texts = List.of("let x = 1 + 2 - y;\n{ f(1, a = \"s\")(null); }", "let old =\n  0 + f(a = 1);", "1 ! 2; a ! b = 3;", "let x = null; 1 +;");
        for (String text : texts) {
            try {
                List<Stmt> all = Host.parseStmts(text, known);
                all.forEach(s -> System.out.println(stmt(s)));
                System.out.println(Host.toSexp(all));
            } catch (Host.ParseError e) {
                e.errors().forEach(System.out::println);
            }
        }
        if (!Host.toSexp(Sign.PLUS).equals("Add")) {
            throw new AssertionError();
        }
    }
}
