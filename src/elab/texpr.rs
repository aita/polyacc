//! Type-checked action expressions. All names are resolved and every node carries a type.
//! The core IR (actions in ANF) is built from this.

use super::types::{Builtin, Ty, TypeId};
use super::Level;
use crate::ast::{BinOp, UnOp};
use crate::span::Span;

#[derive(Clone, Debug)]
pub struct TExpr {
    pub kind: TExprKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VarRef {
    /// Value of the i-th symbol on the rule's right-hand side
    Slot(usize),
    /// Local variable bound by `let` or `case`, or a function's parameter
    Local(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Callee {
    Builtin(Builtin),
    Extern(usize),
    /// A `fn` declared in the spec (index into `Checked::funs`)
    Fun(usize),
    /// An operation of an effect (`Checked::effects[effect].ops[op]`), in actions and guards
    Op { effect: usize, op: usize },
    /// `error(d, msg, loc: l)`, `warning(...)`, `none(...)`: record a report at this default
    /// level. The arguments are always (diagnostic: `Option<Diagnostic>`, message, location).
    Report(Level),
}

#[derive(Clone, Debug)]
pub enum TExprKind {
    Var(VarRef),
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Unit,
    /// Arguments already sorted into declaration order (field declaration order if labeled)
    Ctor { ty: TypeId, ctor: usize, args: Vec<TExpr> },
    /// Fields already sorted into declaration order
    Record { ty: TypeId, fields: Vec<TExpr> },
    Field { expr: Box<TExpr>, ty: TypeId, field: usize },
    Tuple(Vec<TExpr>),
    List(Vec<TExpr>),
    Cons(Box<TExpr>, Box<TExpr>),
    Append(Box<TExpr>, Box<TExpr>),
    /// `[e | quals]`. `desugar` replaces them by functions, once everything is checked
    Comp(Box<TExpr>, Vec<TQual>),
    None,
    Some(Box<TExpr>),
    Call(Callee, Vec<TExpr>),
    Let(TPat, Box<TExpr>, Box<TExpr>),
    If(Box<TExpr>, Box<TExpr>, Box<TExpr>),
    Match(Box<TExpr>, Vec<TArm>),
    Binary(BinOp, Box<TExpr>, Box<TExpr>),
    Not(Box<TExpr>),
    /// `-e`, `~e` on `int`
    Unary(UnOp, Box<TExpr>),
    /// `fail(msg, loc: l)`: stop with an error (a syntax error in an action). Without `loc:` the
    /// location is `$loc`.
    Fail(Box<TExpr>, Box<TExpr>),
    /// `$loc` (None) / `$loc(x)` (Some(slot))
    Loc(Option<usize>),
}

/// A part of a list comprehension after the `|`. Or-patterns are expanded: a generator takes an
/// element if one of its patterns matches.
#[derive(Clone, Debug)]
pub enum TQual {
    Gen(Vec<TPat>, TExpr),
    Cond(TExpr),
    Let(TPat, TExpr),
}

impl TQual {
    pub fn expr(&self) -> &TExpr {
        match self {
            TQual::Gen(_, e) | TQual::Cond(e) | TQual::Let(_, e) => e,
        }
    }

    pub fn expr_mut(&mut self) -> &mut TExpr {
        match self {
            TQual::Gen(_, e) | TQual::Cond(e) | TQual::Let(_, e) => e,
        }
    }

    /// Whether it binds the variable `x`
    pub fn binds(&self, x: &str) -> bool {
        match self {
            TQual::Gen(ps, _) => ps[0].binds(x),
            TQual::Cond(_) => false,
            TQual::Let(p, _) => p.binds(x),
        }
    }
}

/// An arm of a `match`. Or-patterns are already expanded into one arm per alternative.
#[derive(Clone, Debug)]
pub struct TArm {
    /// The number of the arm as written: the alternatives of an or-pattern share it, and their
    /// guards and bodies are copies
    pub written: usize,
    pub pat: TPat,
    /// `| p if guard -> body`: the arm is taken only if the guard is true
    pub guard: Option<TExpr>,
    pub body: TExpr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TPat {
    Wild,
    Var(String),
    Int(i64),
    Str(String),
    Bool(bool),
    Unit,
    Tuple(Vec<TPat>),
    /// Arguments in declaration order. Omitted fields are filled with `Wild`
    Ctor { ty: TypeId, ctor: usize, args: Vec<TPat> },
    Record { ty: TypeId, fields: Vec<TPat> },
    Nil,
    Cons(Box<TPat>, Box<TPat>),
    None,
    Some(Box<TPat>),
    /// `x@p`: binds the whole value to `x` and matches `p`
    As(String, Box<TPat>),
}

impl TPat {
    /// Whether the pattern is irrefutable (usable in `let`).
    pub fn is_irrefutable(&self) -> bool {
        match self {
            TPat::Wild | TPat::Var(_) | TPat::Unit => true,
            TPat::Tuple(ps) => ps.iter().all(|p| p.is_irrefutable()),
            TPat::Record { fields, .. } => fields.iter().all(|p| p.is_irrefutable()),
            TPat::As(_, p) => p.is_irrefutable(),
            _ => false,
        }
    }

    /// Whether it binds the variable `x`
    pub fn binds(&self, x: &str) -> bool {
        self.names().iter().any(|v| v == x)
    }

    /// The variables it binds
    pub fn names(&self) -> Vec<String> {
        let mut vars = Vec::new();
        self.vars(&mut vars);
        vars
    }

    /// The variables it binds, added to `out`
    pub fn vars(&self, out: &mut Vec<String>) {
        match self {
            TPat::Var(x) => out.push(x.clone()),
            TPat::As(x, p) => {
                out.push(x.clone());
                p.vars(out);
            }
            TPat::Tuple(ps) | TPat::Ctor { args: ps, .. } | TPat::Record { fields: ps, .. } => ps.iter().for_each(|p| p.vars(out)),
            TPat::Cons(h, t) => {
                h.vars(out);
                t.vars(out);
            }
            TPat::Some(p) => p.vars(out),
            TPat::Wild | TPat::Int(_) | TPat::Str(_) | TPat::Bool(_) | TPat::Unit | TPat::Nil | TPat::None => {}
        }
    }
}

impl TExpr {
    /// Whether the local variable `x` occurs free in the expression
    pub fn uses(&self, x: &str) -> bool {
        match &self.kind {
            TExprKind::Var(VarRef::Local(y)) => x == y,
            TExprKind::Let(p, a, b) => a.uses(x) || !p.binds(x) && b.uses(x),
            TExprKind::Match(s, arms) => s.uses(x) || arms.iter().any(|a| !a.pat.binds(x) && (a.guard.as_ref().is_some_and(|g| g.uses(x)) || a.body.uses(x))),
            TExprKind::Comp(e, quals) => {
                for q in quals {
                    if q.expr().uses(x) {
                        return true;
                    }
                    if q.binds(x) {
                        return false;
                    }
                }
                e.uses(x)
            }
            _ => self.children().into_iter().any(|e| e.uses(x)),
        }
    }

    /// The direct subexpressions, to change them
    pub fn children_mut(&mut self) -> Vec<&mut TExpr> {
        match &mut self.kind {
            TExprKind::Ctor { args: es, .. } | TExprKind::Record { fields: es, .. } => es.iter_mut().collect(),
            TExprKind::Tuple(es) | TExprKind::List(es) | TExprKind::Call(_, es) => es.iter_mut().collect(),
            TExprKind::Field { expr: a, .. } | TExprKind::Some(a) | TExprKind::Not(a) | TExprKind::Unary(_, a) => vec![a],
            TExprKind::Cons(a, b) | TExprKind::Append(a, b) | TExprKind::Binary(_, a, b) | TExprKind::Let(_, a, b) | TExprKind::Fail(a, b) => vec![a, b],
            TExprKind::If(a, b, c) => vec![a, b, c],
            TExprKind::Match(s, arms) => {
                let mut out: Vec<&mut TExpr> = vec![s];
                for arm in arms {
                    out.extend(arm.guard.as_mut());
                    out.push(&mut arm.body);
                }
                out
            }
            TExprKind::Comp(e, quals) => quals.iter_mut().map(TQual::expr_mut).chain([&mut **e]).collect(),
            _ => vec![],
        }
    }

    /// The same text for expressions that differ only in where they are written
    pub fn text(&self) -> String {
        fn clear(e: &mut TExpr) {
            e.span = Span::default();
            e.children_mut().into_iter().for_each(clear);
        }
        let mut e = self.clone();
        clear(&mut e);
        format!("{:?}", e)
    }

    /// The direct subexpressions
    pub fn children(&self) -> Vec<&TExpr> {
        match &self.kind {
            TExprKind::Ctor { args: es, .. } | TExprKind::Record { fields: es, .. } => es.iter().collect(),
            TExprKind::Tuple(es) | TExprKind::List(es) | TExprKind::Call(_, es) => es.iter().collect(),
            TExprKind::Field { expr: a, .. } | TExprKind::Some(a) | TExprKind::Not(a) | TExprKind::Unary(_, a) => vec![a],
            TExprKind::Cons(a, b) | TExprKind::Append(a, b) | TExprKind::Binary(_, a, b) | TExprKind::Let(_, a, b) | TExprKind::Fail(a, b) => vec![a, b],
            TExprKind::If(a, b, c) => vec![a, b, c],
            TExprKind::Match(s, arms) => {
                let mut out: Vec<&TExpr> = vec![s];
                for arm in arms {
                    out.extend(arm.guard.as_ref());
                    out.push(&arm.body);
                }
                out
            }
            TExprKind::Comp(e, quals) => quals.iter().map(TQual::expr).chain([&**e]).collect(),
            _ => vec![],
        }
    }
}
