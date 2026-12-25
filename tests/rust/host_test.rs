//! The parser of tests/ocaml/host.polypact with host.types: the output is that of host_test.ml.

mod host;
mod host_ast;

use host::{Arena, Externs};
use host_ast::stmts::{Sign, Stmt, StmtKind};
use host_ast::{Arg, Desc, Expr, Literal, Span};

fn loc(s: Span) -> String {
    format!("{}:{}-{}:{}", s.line, s.col, s.end_line, s.end_col)
}

fn expr(e: &Expr) -> String {
    let s = match e.desc {
        Desc::Const(Literal::IntLit(n)) => n.to_string(),
        Desc::Const(Literal::StrLit { value }) => format!("{:?}", value),
        Desc::Const(Literal::NullLit) => "null".into(),
        Desc::Name(n) => n.into(),
        Desc::Binary { lhs, op, rhs } => format!("({} {} {})", expr(lhs), if op == Sign::Plus { "+" } else { "-" }, expr(rhs)),
        Desc::Call { func, args } => format!("{}({})", expr(func), args.iter().map(|a| arg(a)).collect::<Vec<_>>().join(", ")),
    };
    format!("{}@{}", s, loc(e.span))
}

fn arg(a: &Arg) -> String {
    format!("{}={} in {}", a.name.unwrap_or("_"), expr(a.value), loc(a.place))
}

fn stmt(s: &Stmt) -> String {
    let t = match s.kind {
        StmtKind::Let { name, value } => format!("let {} = {}", name, expr(value)),
        StmtKind::Eval(e) => expr(e),
        StmtKind::Block(ss) => format!("{{{}}}", ss.iter().map(|s| stmt(s)).collect::<Vec<_>>().join("; ")),
    };
    format!("{}@{}", t, loc(s.loc))
}

struct Known;

impl Externs for Known {
    fn known<'a>(&self, _: &'a Arena, a0: &'a str, a1: &'a Expr<'a>) -> Result<bool, String> {
        Ok(a0 == "old" || matches!(a1.desc, Desc::Const(Literal::NullLit)))
    }
}

fn main() {
    for text in ["let x = 1 + 2 - y;\n{ f(1, a = \"s\")(null); }", "let old =\n  0 + f(a = 1);", "1 ! 2; a ! b = 3;", "let x = null; 1 +;"] {
        // The copy lives longer than the arena of the parser
        let r = {
            let a = Arena::new();
            host::parse_stmts(&a, text, &Known).into_result().map(|v| (host::to_owned(v), host::to_sexp(&v)))
        };
        match r {
            Ok((ss, sexp)) => {
                ss.get().iter().for_each(|s| println!("{}", stmt(s)));
                println!("{}", host::to_sexp(&ss.get()));
                assert_eq!(host::to_sexp(&ss.get()), sexp);
            }
            Err(e) => e.errors.iter().for_each(|e| println!("{}", e)),
        }
    }
    assert_eq!(host::to_sexp(&Sign::Plus), "Add");
}
