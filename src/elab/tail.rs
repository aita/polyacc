//! Self tail calls of `fn` declarations. Pact has no loops, so a walk over a list is a function that
//! calls itself on the rest of the list, and mostly that call is the last thing it does. The targets
//! and the interpreter compile such functions to loops, so that the stack does not grow with the
//! list. Which calls are self tail calls is decided here, once: a function that has some gets its
//! body in the form of [`Loop`], which every backend turns into statements; any other call,
//! wherever it is, stays a call.
//!
//! The tail positions are the body, the branches of an `if` in tail position, the bodies of the arms
//! of a `match`, `e` in `let p = e1 in e` and `e1; e`, and the right operand of `&&` and `||`
//! (`a && b` is `if a then b else false`). An argument of a constructor, a function or a built-in is
//! not one, `trace` and `at` included: something is still done with the value.
//!
//! The location of the rule being reduced and the collector of the reports are the same in every
//! call of a function by itself, so a loop only assigns the parameters.

use super::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use super::FunInfo;
use crate::ast::BinOp;

/// The body of a function with self tail calls
#[derive(Clone, Debug)]
pub struct Loop {
    pub body: Tail,
    /// For each parameter, whether some self tail call changes it
    pub assigned: Vec<bool>,
    /// For each parameter, whether it is a list that the function only walks: the body matches on it
    /// and passes its rest on, and has no other use of it. A target where the rest of a list is
    /// a copy keeps such a list and counts instead.
    pub walked: Vec<bool>,
}

/// An expression in tail position. Each path through it ends in a `Return` or an `Again`.
#[derive(Clone, Debug)]
pub enum Tail {
    /// The value of the function (without self tail calls)
    Return(TExpr),
    /// A self tail call: evaluate the arguments, all of them, in this order, then assign them to
    /// these parameters and start again. A parameter passed on as it is is not listed.
    Again(Vec<(usize, TExpr)>),
    Let(TPat, TExpr, Box<Tail>),
    If(TExpr, Box<Tail>, Box<Tail>),
    Match(TExpr, Vec<TailArm>),
}

#[derive(Clone, Debug)]
pub struct TailArm {
    pub pat: TPat,
    pub guard: Option<TExpr>,
    pub body: Tail,
}

/// An arm of any `match`, for the code that the backends share between those in tail position and
/// the others
#[derive(Clone, Copy)]
pub struct Arm<'t> {
    pub pat: &'t TPat,
    pub guard: Option<&'t TExpr>,
    pub body: Body<'t>,
}

/// What is done with the value of an arm or a branch
#[derive(Clone, Copy)]
pub enum Body<'t> {
    /// Assign it to this variable, and go on after the `match`
    Assign(&'t str, &'t TExpr),
    /// Leave the function or start it again
    Tail(&'t Tail),
}

impl Tail {
    /// Whether the variable `x` occurs free in it, other than as the next value of a parameter that
    /// is only walked
    pub fn uses(&self, x: &str, walked: &[bool]) -> bool {
        match self {
            Tail::Return(e) => e.uses(x),
            Tail::Again(args) => args.iter().any(|(i, e)| !walked[*i] && e.uses(x)),
            Tail::Let(p, e, t) => e.uses(x) || !p.binds(x) && t.uses(x, walked),
            Tail::If(c, a, b) => c.uses(x) || a.uses(x, walked) || b.uses(x, walked),
            Tail::Match(s, arms) => {
                s.uses(x) || arms.iter().any(|a| !a.pat.binds(x) && (a.guard.as_ref().is_some_and(|g| g.uses(x)) || a.body.uses(x, walked)))
            }
        }
    }
}

impl Body<'_> {
    pub fn is_tail(&self) -> bool {
        matches!(self, Body::Tail(_))
    }
}

/// The arms of a `match` whose value goes to the variable `r`
pub fn assign_arms<'t>(arms: &'t [super::texpr::TArm], r: &'t str) -> Vec<Arm<'t>> {
    arms.iter().map(|a| Arm { pat: &a.pat, guard: a.guard.as_ref(), body: Body::Assign(r, &a.body) }).collect()
}

/// The arms of a `match` in tail position
pub fn tail_arms(arms: &[TailArm]) -> Vec<Arm<'_>> {
    arms.iter().map(|a| Arm { pat: &a.pat, guard: a.guard.as_ref(), body: Body::Tail(&a.body) }).collect()
}

/// The body of function number `f` as a loop, if it has self tail calls
pub fn analyze(f: usize, fun: &FunInfo) -> Option<Loop> {
    if !has_tail_call(f, &fun.body) {
        return None;
    }
    let mut cx = Cx { f, params: &fun.params.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), assigned: vec![false; fun.params.len()], bound: vec![] };
    let body = cx.tail(&fun.body);
    let walked = (0..fun.params.len()).map(|i| cx.assigned[i] && walks(&body, i, &fun.params[i].0, &mut vec![])).collect();
    Some(Loop { body, assigned: cx.assigned, walked })
}

/// Whether the body `t` only walks the parameter `x`, the `i`-th one. rests: the variables bound on
/// the way, and which of them are a rest of `x`
fn walks(t: &Tail, i: usize, x: &str, rests: &mut Vec<(String, bool)>) -> bool {
    let free = |e: &TExpr, rests: &[(String, bool)]| rests.iter().any(|(y, _)| y == x) || !e.uses(x);
    let depth = rests.len();
    let bind = |p: &TPat, rests: &mut Vec<(String, bool)>| {
        let mut vars = Vec::new();
        p.vars(&mut vars);
        rests.extend(vars.into_iter().map(|v| (v, false)));
    };
    let ok = match t {
        Tail::Return(e) => free(e, rests),
        Tail::Again(args) => args.iter().all(|(j, e)| match &e.kind {
            _ if *j != i => free(e, rests),
            TExprKind::Var(VarRef::Local(y)) => rests.iter().rev().find(|(z, _)| z == y).is_some_and(|(_, rest)| *rest),
            _ => false,
        }),
        Tail::Let(p, e, t) => {
            let ok = free(e, rests);
            bind(p, rests);
            ok && walks(t, i, x, rests)
        }
        Tail::If(c, a, b) => free(c, rests) && walks(a, i, x, rests) && walks(b, i, x, rests),
        Tail::Match(s, arms) => {
            let on_x = matches!(&s.kind, TExprKind::Var(VarRef::Local(y)) if y == x) && !rests.iter().any(|(y, _)| y == x);
            (on_x || free(s, rests))
                && arms.iter().all(|a| {
                    let depth = rests.len();
                    bind(&a.pat, rests);
                    let mut whole = false;
                    if on_x {
                        // The rest that the pattern binds, if any
                        let mut p = &a.pat;
                        while let TPat::Cons(_, t) = p {
                            p = t;
                        }
                        match p {
                            TPat::Var(y) if !std::ptr::eq(p, &a.pat) => rests.push((y.clone(), true)),
                            TPat::Nil | TPat::Wild => {}
                            _ => whole = true,
                        }
                    }
                    let ok = !whole && a.guard.as_ref().is_none_or(|g| free(g, rests)) && walks(&a.body, i, x, rests);
                    rests.truncate(depth);
                    ok
                })
        }
    };
    rests.truncate(depth);
    ok
}

fn has_tail_call(f: usize, e: &TExpr) -> bool {
    match &e.kind {
        TExprKind::Call(Callee::Fun(g), _) => *g == f,
        TExprKind::Let(_, _, e) | TExprKind::Binary(BinOp::And | BinOp::Or, _, e) => has_tail_call(f, e),
        TExprKind::If(_, a, b) => has_tail_call(f, a) || has_tail_call(f, b),
        TExprKind::Match(_, arms) => arms.iter().any(|a| has_tail_call(f, &a.body)),
        _ => false,
    }
}

struct Cx<'p> {
    f: usize,
    params: &'p [&'p str],
    assigned: Vec<bool>,
    /// The variables bound here by patterns, which may hide parameters
    bound: Vec<String>,
}

impl Cx<'_> {
    fn tail(&mut self, e: &TExpr) -> Tail {
        if !has_tail_call(self.f, e) {
            return Tail::Return(e.clone());
        }
        match &e.kind {
            TExprKind::Call(_, args) => {
                let mut changed = Vec::new();
                for (i, a) in args.iter().enumerate().take(self.params.len()) {
                    let same = matches!(&a.kind, TExprKind::Var(VarRef::Local(x)) if x == self.params[i] && !self.bound.contains(x));
                    if !same {
                        self.assigned[i] = true;
                        changed.push((i, a.clone()));
                    }
                }
                Tail::Again(changed)
            }
            TExprKind::Let(p, e1, e2) => {
                let body = self.under(p, e2);
                Tail::Let(p.clone(), (**e1).clone(), Box::new(body))
            }
            TExprKind::If(c, a, b) => Tail::If((**c).clone(), Box::new(self.tail(a)), Box::new(self.tail(b))),
            TExprKind::Match(s, arms) => {
                let arms = arms.iter().map(|a| TailArm { pat: a.pat.clone(), guard: a.guard.clone(), body: self.under(&a.pat, &a.body) }).collect();
                Tail::Match((**s).clone(), arms)
            }
            TExprKind::Binary(op, a, b) => {
                let short = Box::new(Tail::Return(TExpr { kind: TExprKind::Bool(*op == BinOp::Or), ..e.clone() }));
                let b = Box::new(self.tail(b));
                let (t, f) = if *op == BinOp::And { (b, short) } else { (short, b) };
                Tail::If((**a).clone(), t, f)
            }
            _ => unreachable!("no other expression has a tail call"),
        }
    }

    /// `e` under the variables of `p`
    fn under(&mut self, p: &TPat, e: &TExpr) -> Tail {
        let depth = self.bound.len();
        p.vars(&mut self.bound);
        let t = self.tail(e);
        self.bound.truncate(depth);
        t
    }
}
