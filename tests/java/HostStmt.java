package com.example.stmts;

import com.example.Ast.Expr;
import com.example.Ast.Span;
import java.util.List;

/** A type of the package of host.types. */
public sealed interface Stmt {
    Span loc();

    record Let(String name, Expr value, Span loc) implements Stmt {}

    record Eval(Expr value, Span loc) implements Stmt {}

    record Block(List<Stmt> body, Span loc) implements Stmt {}
}
