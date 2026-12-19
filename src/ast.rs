//! Spec AST straight out of the parser (names not yet resolved).

use crate::span::{Span, Spanned};

pub type Name = Spanned<String>;

#[derive(Debug, Clone)]
pub struct Spec {
    pub name: Name,
    pub decls: Vec<Decl>,
}

#[derive(Debug, Clone)]
pub enum Decl {
    Data(TypeDef),
    Tokens(Vec<TokenDecl>),
    Skip(Spanned<String>),
    Prec(Assoc, Vec<SymRef>, Span),
    Start(Vec<Name>),
    Extern(ExternDecl),
    Rule(RuleDecl),
}

// ---------- Types ----------

/// `data T = C1 A B | C2 { f :: T }`
#[derive(Debug, Clone)]
pub struct TypeDef {
    pub name: Name,
    pub ctors: Vec<CtorDef>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct CtorDef {
    pub name: Name,
    pub args: CtorArgs,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum CtorArgs {
    None,
    Tuple(Vec<TypeExpr>),
    Record(Vec<FieldDef>),
}

#[derive(Debug, Clone)]
pub struct FieldDef {
    pub name: Name,
    pub ty: TypeExpr,
}

#[derive(Debug, Clone)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TypeExprKind {
    /// `Int`, `Expr`, ...
    Name(String),
    /// `Maybe T` (the head applied to arguments)
    App(Name, Vec<TypeExpr>),
    /// `[T]`
    List(Box<TypeExpr>),
    /// `(A, B)`; `()` is the empty tuple
    Tuple(Vec<TypeExpr>),
}

// ---------- Tokens ----------

#[derive(Debug, Clone)]
pub struct TokenDecl {
    pub name: Option<Name>,
    pub literal: Option<Spanned<String>>,
    pub ty: Option<TypeExpr>,
    /// `= /re/` or `= "lit"`
    pub pattern: Option<Spanned<PatternSrc>>,
    /// `=> f`
    pub convert: Option<Name>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatternSrc {
    Regex(String),
    Literal(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assoc {
    Left,
    Right,
    Nonassoc,
}

/// Reference to a token or precedence name: `NAME` or `"lit"`.
#[derive(Debug, Clone)]
pub enum SymRef {
    Name(Name),
    Literal(Spanned<String>),
}

impl SymRef {
    pub fn span(&self) -> Span {
        match self {
            SymRef::Name(n) => n.span,
            SymRef::Literal(l) => l.span,
        }
    }

    pub fn display(&self) -> String {
        match self {
            SymRef::Name(n) => n.node.clone(),
            SymRef::Literal(l) => format!("{:?}", l.node),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExternDecl {
    pub name: Name,
    pub params: Vec<TypeExpr>,
    pub ret: TypeExpr,
    pub span: Span,
}

// ---------- Rules ----------

#[derive(Debug, Clone)]
pub struct RuleDecl {
    pub name: Name,
    pub inline: bool,
    pub ty: TypeExpr,
    pub alts: Vec<Alt>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Alt {
    pub items: Vec<Item>,
    pub prec: Option<SymRef>,
    pub action: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub binder: Option<Name>,
    pub sym: Symbol,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub kind: SymbolKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum SymbolKind {
    /// Uppercase name (token)
    Terminal(String),
    /// `"+"`
    Literal(String),
    /// Lowercase name (rule)
    Nonterminal(String),
    /// `list(X)` etc.
    Apply(Name, Vec<Symbol>),
    /// yacc-compatible error-recovery symbol `error`
    Error,
}

// ---------- Action expressions ----------

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Var(String),
    Int(i64),
    Float(f64),
    Str(String),
    Unit,
    /// `C e1 e2` (also `True`, `Nothing`, `Just e`)
    Ctor(Name, Vec<Expr>),
    /// `C { f = e, g }`
    CtorRecord(Name, Vec<(Name, Expr)>),
    Field(Box<Expr>, Name),
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    /// `x : xs`
    Cons(Box<Expr>, Box<Expr>),
    /// `a ++ b` (lists or strings)
    Append(Box<Expr>, Box<Expr>),
    Call(Name, Vec<Expr>),
    Let(Pat, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Case(Box<Expr>, Vec<(Pat, Expr)>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    /// `error msg`
    Error(Box<Expr>),
    /// `$loc` / `$loc(x)`
    Loc(Option<Name>),
}

#[derive(Debug, Clone)]
pub struct Pat {
    pub kind: PatKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum PatKind {
    Wild,
    Var(String),
    Int(i64),
    Str(String),
    Unit,
    /// `C p1 p2` (also `True`, `Nothing`, `Just p`)
    Ctor(Name, Vec<Pat>),
    /// `C { f = p, g }`; `C {}` matches any arguments
    CtorRecord(Name, Vec<(Name, Pat)>),
    Tuple(Vec<Pat>),
    List(Vec<Pat>),
    Cons(Box<Pat>, Box<Pat>),
    /// `x@p`
    As(Name, Box<Pat>),
    /// `p1 | p2`
    Or(Vec<Pat>),
}
