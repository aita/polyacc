//! Types written by hand, for host.types.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Literal<'a> {
    NullLit,
    IntLit(i64),
    StrLit { value: &'a str },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Expr<'a> {
    pub span: Span,
    pub desc: Desc<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Desc<'a> {
    Const(&'a Literal<'a>),
    Name(&'a str),
    Binary { lhs: &'a Expr<'a>, op: stmts::Sign, rhs: &'a Expr<'a> },
    Call { func: &'a Expr<'a>, args: &'a [&'a Arg<'a>] },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arg<'a> {
    pub name: Option<&'a str>,
    pub value: &'a Expr<'a>,
    pub place: Span,
}

pub mod stmts {
    use super::{Expr, Span};

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Sign {
        Plus,
        Minus,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Stmt<'a> {
        pub kind: StmtKind<'a>,
        pub loc: Span,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum StmtKind<'a> {
        Let { name: &'a str, value: &'a Expr<'a> },
        Eval(&'a Expr<'a>),
        Block(&'a [&'a Stmt<'a>]),
    }
}
