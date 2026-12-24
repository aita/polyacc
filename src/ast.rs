//! Spec AST straight out of the parser (names not yet resolved).

use crate::span::{Span, Spanned};

pub type Name = Spanned<String>;

#[derive(Debug, Clone)]
pub struct Spec {
    /// Empty for a file without `grammar` (a part, see `parser::parse_part`)
    pub name: Name,
    pub decls: Vec<Decl>,
    /// With imports, the offsets in the order of the declarations (else empty)
    pub order: Vec<Span>,
}

impl Spec {
    /// Where an offset comes in the spec as if the imported files were written in it
    pub fn position(&self, at: u32) -> (usize, u32) {
        (self.order.iter().position(|s| (s.lo..s.hi).contains(&at)).unwrap_or(self.order.len()), at)
    }

    /// The `token` and `skip` declarations, in order, with the context they are in
    pub fn lexical(&self) -> impl Iterator<Item = (Option<&InsideDecl>, &Decl)> {
        self.decls.iter().flat_map(|d| match d {
            Decl::Inside(x) => x.decls.iter().map(|d| (Some(x), d)).collect(),
            Decl::Tokens(_) | Decl::Skip(_) => vec![(None, d)],
            _ => vec![],
        })
    }

    /// Whether something is from an imported file
    pub fn imported(&self, sp: Span) -> bool {
        self.order.last().is_some_and(|main| sp.lo >= main.hi)
    }
}

#[derive(Debug, Clone)]
pub enum Decl {
    /// `import "file.polypact"`; replaced by the file's declarations before elaboration
    Import(Spanned<String>),
    Data(TypeDef),
    Tokens(Vec<TokenDecl>),
    Skip(SkipDecl),
    /// `inside template =` and its tokens and skips
    Inside(InsideDecl),
    /// `precedence =` or `precedence name =` and its levels, loosest first
    Prec(Option<Name>, Vec<PrecLevel>, Span),
    Start(Vec<Name>),
    Extern(ExternDecl),
    /// `fn name(x: T, ...) -> R = body`
    Fun(FunDecl),
    /// `diagnostic(CODE) Name(T, ...)`
    Diagnostic(DiagnosticDecl),
    /// `effect E = | op(T, ...) -> R | ...`
    Effect(EffectDecl),
    /// `handler H(x: T = e) : E = | op(a, ...) -> x := e; r | ...`
    Handler(HandlerDecl),
    Rule(RuleDecl),
    Feature(FeatureDecl),
    /// `#[glr]`: generate a GLR parser
    Glr(Span),
    /// `#[expect(N)]`: the grammar has exactly N conflicts
    Expect(i64, Span),
    /// `#[repair]`: repair syntax errors by inserting and deleting tokens (§7.3)
    Repair(Span),
    /// `#[missing = expr]`: the value of a symbol inserted by a repair
    Missing(Symbol, Expr, Span),
    /// `test rule "input" = expr` / `test rule "input" fails`
    Test(TestDecl),
    /// `locale ja = | "message" -> "translation" | ...`
    Locale(LocaleDecl),
}

/// `locale ja = | "expected {0}, found {1}" -> "..." | ...`: messages in another language, by their
/// English texts
#[derive(Debug, Clone)]
pub struct LocaleDecl {
    /// `ja`, or a string (`"pt-BR"`)
    pub name: Name,
    pub entries: Vec<LocaleEntry>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LocaleEntry {
    pub key: Spanned<String>,
    pub text: Spanned<String>,
}

/// `#[features(gnu, std = c11)] test expr "1 + 2" = Add(Num(1), Num(2))`: parsing the input from
/// the start rule must give that value (or fail, with `fails`). `polypact test` runs them.
#[derive(Debug, Clone)]
pub struct TestDecl {
    /// `#[features(...)]`: feature settings (`gnu`, `std = c11`)
    pub features: Vec<(Name, Option<Name>)>,
    pub rule: Name,
    pub input: Spanned<String>,
    pub expect: TestExpect,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TestExpect {
    /// `= expr`: the value of the parse
    Value(Expr),
    /// `fails` / `fails "text"`: the parse stops at an error (whose message contains the text)
    Fails(Option<Spanned<String>>),
}

// ---------- Types ----------

/// `type T = | C1(A, B) | C2 { f: T }`, or `type alias T = { f: A }` (`record`; then `ctors`
/// holds a single constructor named `T` with the fields).
#[derive(Debug, Clone)]
pub struct TypeDef {
    pub name: Name,
    pub ctors: Vec<CtorDef>,
    pub record: bool,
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
    /// `int`, `Expr`, ...
    Name(String),
    /// `List<T>`, `Option<T>` (the head applied to arguments)
    App(Name, Vec<TypeExpr>),
    /// `(A, B)`; `()` is the empty tuple
    Tuple(Vec<TypeExpr>),
}

// ---------- Tokens ----------

#[derive(Debug, Clone)]
pub struct TokenDecl {
    /// Attributes before the `token` declaration (`#[when(...)]`), shared by its tokens
    pub annotations: Vec<Annotation>,
    pub name: Option<Name>,
    pub literal: Option<Spanned<String>>,
    pub ty: Option<TypeExpr>,
    /// `= /re/`, or the literal
    pub pattern: Option<Spanned<PatternSrc>>,
    /// `| "<:" | /re/` after a literal: other spellings
    pub others: Vec<Spanned<PatternSrc>>,
    /// `{ hex($text) }`: the value, with `$text` as a variable
    pub convert: Option<Expr>,
    pub span: Span,
}

/// `skip /re/`, thrown away, or `skip NAME = /re/`, kept
#[derive(Debug, Clone)]
pub struct SkipDecl {
    pub annotations: Vec<Annotation>,
    pub name: Option<Name>,
    pub re: Spanned<String>,
    pub span: Span,
}

/// `#[name = "a template"] inside template =`: the tokens and skips of a lexical context
#[derive(Debug, Clone)]
pub struct InsideDecl {
    pub annotations: Vec<Annotation>,
    pub name: Name,
    /// `Tokens` and `Skip` only
    pub decls: Vec<Decl>,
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

/// `left "+" "-"`
#[derive(Debug, Clone)]
pub struct PrecLevel {
    pub assoc: Assoc,
    pub syms: Vec<SymRef>,
    pub span: Span,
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

/// `fn name(x: T, y: U) -> R = body`: a pure function written in Pact
#[derive(Debug, Clone)]
pub struct FunDecl {
    pub name: Name,
    pub params: Vec<(Name, TypeExpr)>,
    pub ret: TypeExpr,
    pub body: Expr,
    pub span: Span,
}

/// `diagnostic(PC0101) DuplicateCase(int)`: a constructor of the built-in variant type
/// `Diagnostic`, with an optional code. Check functions report such values (`error(d, msg)`).
#[derive(Debug, Clone)]
pub struct DiagnosticDecl {
    /// `(PC0101)`, optional
    pub code: Option<Spanned<String>>,
    pub ctor: CtorDef,
    pub span: Span,
}

// ---------- Effects ----------

/// `effect Scope = | declare(string, bool) -> () | ...`: operations that actions and guards
/// may call
#[derive(Debug, Clone)]
pub struct EffectDecl {
    pub name: Name,
    pub ops: Vec<OpDecl>,
    pub span: Span,
}

/// `declare(string, bool) -> ()`
#[derive(Debug, Clone)]
pub struct OpDecl {
    pub name: Name,
    pub params: Vec<TypeExpr>,
    pub ret: TypeExpr,
    pub span: Span,
}

/// `handler Scopes(scopes: T = e) : Scope = | declare(n, t) -> scopes := e; r | ...`: the meaning of
/// an effect's operations, as functions from their arguments and the state to a pair of their
/// result, and may change the state with `x := e`
#[derive(Debug, Clone)]
pub struct HandlerDecl {
    pub name: Name,
    pub effect: Name,
    /// The state's name, type and initial value
    pub state: (Name, TypeExpr, Expr),
    pub clauses: Vec<ClauseDecl>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ClauseDecl {
    pub op: Name,
    /// `_` is an argument the clause does not use
    pub params: Vec<Name>,
    pub body: Expr,
    pub span: Span,
}

// ---------- Rules ----------

#[derive(Debug, Clone)]
pub struct RuleDecl {
    pub annotations: Vec<Annotation>,
    pub name: Name,
    /// Parameters of a parameterized rule, `rule pair(X, Y) = ...`
    pub params: Vec<Name>,
    pub inline: bool,
    /// A group `( ... )` of an alternative, or a standard rule: messages show what is in it
    pub anonymous: bool,
    pub alts: Vec<Alt>,
    pub span: Span,
}

/// Attribute before a rule or an alternative: `#[name = "an expression"]`, `#[when(gnu)]`
#[derive(Debug, Clone)]
pub struct Annotation {
    pub name: Name,
    /// The string after `=`, or the name in parentheses, as in `#[enter(template)]`
    pub args: Vec<Spanned<String>>,
    /// The condition in parentheses, as in `#[when(...)]`
    pub cond: Option<Cond>,
    pub span: Span,
}

/// `feature gnu` (a boolean feature) or `feature std = | c11 | c17` (an enumerated feature, ordered as written)
#[derive(Debug, Clone)]
pub struct FeatureDecl {
    pub name: Name,
    /// Empty for a boolean feature
    pub values: Vec<Name>,
    /// `#[default(c17)]`; without it, the first value is the default
    pub default: Option<Name>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CondOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CondOp {
    pub fn as_str(self) -> &'static str {
        match self {
            CondOp::Eq => "==",
            CondOp::Ne => "!=",
            CondOp::Lt => "<",
            CondOp::Le => "<=",
            CondOp::Gt => ">",
            CondOp::Ge => ">=",
        }
    }
}

/// Condition in `#[when(...)]`
#[derive(Debug, Clone)]
pub enum Cond {
    /// A boolean feature
    Feature(Name),
    /// `std >= c17`
    Compare(Name, CondOp, Name),
    /// `a && b && ...`
    All(Vec<Cond>),
    /// `a || b || ...`
    Any(Vec<Cond>),
    Not(Box<Cond>),
}

#[derive(Debug, Clone)]
pub struct Alt {
    pub annotations: Vec<Annotation>,
    pub items: Vec<Item>,
    pub prec: Option<SymRef>,
    pub action: Expr,
    /// The action is left out: it is the value of the only symbol, or of the only one that has a
    /// value (`"(" expr ")"`). `params` fills `action` in.
    pub implied: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub binder: Option<Name>,
    pub sym: Symbol,
    /// `IDENT if guard`: the rule takes the terminal only if this holds
    pub guard: Option<Expr>,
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
    /// `list(X)` etc. `x*` is `Apply("list", [x])`, with the span of the name at the `*`.
    Apply(Name, Vec<Symbol>),
    /// `( ... | ... )`: alternatives inside an alternative; a rule of its own after `params`
    Group(Vec<Alt>),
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
    // On `int` (§3.5): 64-bit two's complement, wrapping
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Lt,
    Le,
    Gt,
    Ge,
}

impl BinOp {
    pub fn spelling(self) -> &'static str {
        use BinOp::*;
        match self {
            Eq => "==",
            Ne => "!=",
            And => "&&",
            Or => "||",
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            Rem => "%",
            BitAnd => "&",
            BitOr => "|",
            BitXor => "^",
            Shl => "<<",
            Shr => ">>",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
        }
    }

    /// `<`, `<=`, `>`, `>=` (on `int`)
    pub fn is_order(self) -> bool {
        matches!(self, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
    }
}

/// Prefix operators on `int` (`!` on `bool` is `ExprKind::Not`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    /// `-e` (wrapping)
    Neg,
    /// `~e`
    BitNot,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Var(String),
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Unit,
    /// `C`, `C(e1, e2)` (also `None`, `Some(e)`)
    Ctor(Name, Vec<Expr>),
    /// `C { f: e, g }`
    CtorRecord(Name, Vec<(Name, Expr)>),
    Field(Box<Expr>, Name),
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    /// `[x, ..xs]`
    Cons(Box<Expr>, Box<Expr>),
    /// `[e | p <- xs, cond, let q = a]`
    Comp(Box<Expr>, Vec<Qual>),
    /// `a ++ b` (lists or strings)
    Append(Box<Expr>, Box<Expr>),
    /// `f(e, ..., k: e, ...)`; keyword arguments come after the positional ones (only the report
    /// operations and some built-in functions take any: `error(d, msg, loc: l)`)
    Call(Name, Vec<Expr>, Vec<(Name, Expr)>),
    /// `{ let p: T = e; body }`
    Let(Pat, Option<TypeExpr>, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Match(Box<Expr>, Vec<Arm>),
    /// `{ r with f: e, ... }`: a copy of record `r` with some fields replaced
    Update(Box<Expr>, Vec<(Name, Expr)>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    /// `-e`, `~e`
    Unary(UnOp, Box<Expr>),
    /// `fail(msg)`, `fail(msg, loc: l)`
    Fail(Box<Expr>, Option<Box<Expr>>),
    /// `e1; e2`
    Seq(Box<Expr>, Box<Expr>),
    /// `x := e`, a step of a handler's clause: the new state
    Assign(Name, Box<Expr>),
    /// `$loc` / `$loc(x)`
    Loc(Option<Name>),
}

/// A part of a list comprehension after the `|`
#[derive(Debug, Clone)]
pub enum Qual {
    /// `p <- xs`: for each element that `p` matches
    Gen(Pat, Expr),
    /// Only if this is true
    Cond(Expr),
    /// `let p: T = e`
    Let(Pat, Option<TypeExpr>, Expr),
}

impl Qual {
    pub fn expr(&self) -> &Expr {
        match self {
            Qual::Gen(_, e) | Qual::Cond(e) | Qual::Let(_, _, e) => e,
        }
    }
}

/// `| p if guard -> body`
#[derive(Debug, Clone)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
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
    Bool(bool),
    Unit,
    /// `C`, `C(p1, p2)` (also `None`, `Some(p)`)
    Ctor(Name, Vec<Pat>),
    /// `C { f: p, g, .. }` (the flag is `..`); `C(..)` is `C { .. }`
    CtorRecord(Name, Vec<(Name, Pat)>, bool),
    Tuple(Vec<Pat>),
    List(Vec<Pat>),
    /// `[p, ..rest]`
    Cons(Box<Pat>, Box<Pat>),
    /// `x @ p`
    As(Name, Box<Pat>),
    /// `p1 | p2`
    Or(Vec<Pat>),
}
