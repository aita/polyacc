package com.example;

import com.example.stmts.Sign;
import java.util.List;
import java.util.Optional;

/** Types written by hand, for host.types. */
public final class Ast {
    private Ast() {}

    public record Span(int endLine, int endCol, int line, int col) {}

    public sealed interface Lit {
        record IntLit(long value) implements Lit {}

        record StrLit(String value) implements Lit {}

        record NullLit() implements Lit {}
    }

    public interface Expr {
        record Const(Lit value, Span span) implements Expr {}

        final class Name implements Expr {
            private final String id;
            private final Span span;

            public Name(String id, Span span) {
                this.id = id;
                this.span = span;
            }

            public String getId() {
                return id;
            }

            public Span span() {
                return span;
            }
        }

        record Binary(Expr lhs, Sign op, Expr rhs, Span span) implements Expr {}
    }

    public record Call(Expr func, List<Arg> args, Span span) implements Expr {}

    public record Arg(Expr value, Optional<String> name, Span where) {}
}
