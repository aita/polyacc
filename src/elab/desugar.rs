//! List comprehensions, and the built-in functions on lists that need the type of the elements
//! (`contains`, `first`, `last`), as functions like those of the spec. It runs when everything is
//! checked, so that the later passes, the backends among them, do not know them.
//!
//! `[e | p <- xs, c, q <- ys]` is `reverse(each_1(xs, ..., []))`, where `...` are the variables that
//! the parts use, and
//!
//! ```text
//! fn each_1(xs, ..., done) =
//!   match xs with
//!   | [] -> done
//!   | [p, ..rest] -> each_1(rest, ..., if c then each_2(ys, ..., done) else done)
//!   | [_, ..rest] -> each_1(rest, ..., done)
//!
//! fn each_2(ys, ..., done) =
//!   match ys with
//!   | [] -> done
//!   | [q, ..rest] -> each_2(rest, ..., [e, ..done])
//! ```
//!
//! The calls are all tail calls, so the functions are loops.

use super::texpr::{Callee, TArm, TExpr, TExprKind, TPat, TQual, VarRef};
use super::types::{Builtin, Ty};
use super::{exhaust, Elab, FunInfo, TestExpectInfo};
use crate::ast::BinOp;
use crate::span::Span;

// Names that no variable of a spec has, until `nameable` changes them
const LIST: &str = "$xs";
const REST: &str = "$rest";
const DONE: &str = "$done";

fn mk(kind: TExprKind, ty: &Ty, span: Span) -> TExpr {
    TExpr { kind, ty: ty.clone(), span }
}

fn local(x: &str, ty: &Ty, span: Span) -> TExpr {
    mk(TExprKind::Var(VarRef::Local(x.to_string())), ty, span)
}

/// `match xs with | [] -> nil | [p, ..rest] -> ...`
fn on_list(ty: &Ty, list: &Ty, nil: TExpr, arms: Vec<(TPat, TExpr)>, span: Span) -> TExpr {
    let some = arms.into_iter().map(|(p, e)| (TPat::Cons(Box::new(p), Box::new(TPat::Var(REST.into()))), e));
    let arms = [(TPat::Nil, nil)].into_iter().chain(some).enumerate();
    let arms = arms.map(|(written, (pat, body))| TArm { written, pat, guard: None, body }).collect();
    mk(TExprKind::Match(Box::new(local(LIST, list, span)), arms), ty, span)
}

/// Something of the surroundings that a comprehension uses
#[derive(PartialEq)]
enum Free {
    Var(VarRef),
    /// `$loc(x)`
    Loc(usize),
}

impl Free {
    /// The name of the parameter for it
    fn name(&self) -> String {
        match self {
            Free::Var(VarRef::Local(x)) => x.clone(),
            Free::Var(VarRef::Slot(i)) => format!("$x{}", i),
            Free::Loc(i) => format!("$loc{}", i),
        }
    }

    fn expr(&self) -> TExprKind {
        match self {
            Free::Var(v) => TExprKind::Var(v.clone()),
            Free::Loc(i) => TExprKind::Loc(Some(*i)),
        }
    }
}

/// Add what `e` uses, but for `bound`, to `out`
fn free(e: &TExpr, bound: &mut Vec<String>, out: &mut Vec<(Free, Ty)>) {
    let depth = bound.len();
    let found = match &e.kind {
        TExprKind::Var(v) if !matches!(v, VarRef::Local(x) if bound.contains(x)) => Free::Var(v.clone()),
        TExprKind::Loc(Some(i)) => Free::Loc(*i),
        TExprKind::Let(p, a, b) => {
            free(a, bound, out);
            p.vars(bound);
            free(b, bound, out);
            return bound.truncate(depth);
        }
        TExprKind::Match(s, arms) => {
            free(s, bound, out);
            for a in arms {
                a.pat.vars(bound);
                a.guard.iter().for_each(|g| free(g, bound, out));
                free(&a.body, bound, out);
                bound.truncate(depth);
            }
            return;
        }
        TExprKind::Comp(..) => unreachable!("the inner ones are replaced first"),
        _ => return e.children().into_iter().for_each(|e| free(e, bound, out)),
    };
    if !out.iter().any(|(f, _)| *f == found) {
        out.push((found, e.ty.clone()));
    }
}

/// Replace the slots by the parameters for them
fn no_slots(e: &mut TExpr) {
    let f = match &e.kind {
        TExprKind::Var(v @ VarRef::Slot(_)) => Free::Var(v.clone()),
        TExprKind::Loc(Some(i)) => Free::Loc(*i),
        _ => return e.children_mut().into_iter().for_each(no_slots),
    };
    e.kind = TExprKind::Var(VarRef::Local(f.name()));
}

/// Every name of a variable in `p`
fn pat_names(p: &mut TPat, f: &mut impl FnMut(&mut String)) {
    match p {
        TPat::Var(x) => f(x),
        TPat::As(x, q) => {
            f(x);
            pat_names(q, f);
        }
        TPat::Tuple(ps) | TPat::Ctor { args: ps, .. } | TPat::Record { fields: ps, .. } => ps.iter_mut().for_each(|p| pat_names(p, f)),
        TPat::Cons(h, t) => {
            pat_names(h, f);
            pat_names(t, f);
        }
        TPat::Some(q) => pat_names(q, f),
        TPat::Wild | TPat::Int(_) | TPat::Str(_) | TPat::Bool(_) | TPat::Unit | TPat::Nil | TPat::None => {}
    }
}

/// Every name of a variable in `e`
fn names(e: &mut TExpr, f: &mut impl FnMut(&mut String)) {
    match &mut e.kind {
        TExprKind::Var(VarRef::Local(x)) => f(x),
        TExprKind::Let(p, ..) => pat_names(p, f),
        TExprKind::Match(_, arms) => arms.iter_mut().for_each(|a| pat_names(&mut a.pat, f)),
        _ => {}
    }
    e.children_mut().into_iter().for_each(|e| names(e, f));
}

/// Give the variables made here, `$x`, names as those of a spec: `x`, or `x_1` and so on if there is
/// another `x`
fn nameable(params: &mut [(String, Ty)], e: &mut TExpr) {
    let mut taken: Vec<String> = params.iter().map(|(x, _)| x.clone()).collect();
    names(e, &mut |x| taken.push(x.clone()));
    let mut new: Vec<(String, String)> = vec![];
    let mut rename = |x: &mut String| {
        let Some(base) = x.strip_prefix('$') else { return };
        if !new.iter().any(|(old, _)| old == x) {
            let free = |n: &String| !taken.contains(n) && !new.iter().any(|(_, m)| m == n);
            let name = std::iter::once(base.to_string()).chain((1..).map(|k| format!("{}_{}", base, k))).find(free).unwrap();
            new.push((x.clone(), name));
        }
        *x = new.iter().find(|(old, _)| old == x).unwrap().1.clone();
    };
    params.iter_mut().for_each(|(x, _)| rename(x));
    names(e, &mut rename);
}

/// What `e` has that `desugar` would replace, if there is any
pub(super) fn sugar(e: &TExpr) -> Option<&'static str> {
    match &e.kind {
        TExprKind::Comp(..) => Some("a list comprehension"),
        TExprKind::Call(Callee::Builtin(Builtin::Contains), args) if args[0].ty != Ty::String => Some("`contains` of a list"),
        TExprKind::Call(Callee::Builtin(Builtin::First), _) => Some("`first`"),
        TExprKind::Call(Callee::Builtin(Builtin::Last), _) => Some("`last`"),
        _ => e.children().into_iter().find_map(sugar),
    }
}

impl Elab<'_> {
    pub(super) fn desugar(&mut self) {
        // The functions come after those of the spec
        for f in 0..self.funs.len() {
            let span = self.funs[f].span;
            let mut body = std::mem::replace(&mut self.funs[f].body, mk(TExprKind::Unit, &Ty::Unit, span));
            self.no_sugar(&mut body);
            self.funs[f].body = body;
        }
        let mut rules = std::mem::take(&mut self.rules);
        let mut guards = std::mem::take(&mut self.guards);
        let mut handlers = std::mem::take(&mut self.handlers);
        let mut values = std::mem::take(&mut self.token_values);
        let mut tests = std::mem::take(&mut self.tests);
        let actions = rules.iter_mut().flat_map(|r| r.alts.iter_mut().map(|a| &mut a.action));
        let clauses = handlers.iter_mut().flat_map(|h| std::iter::once(&mut h.init).chain(h.clauses.iter_mut().map(|c| &mut c.body)));
        let tested = tests.iter_mut().filter_map(|t| match &mut t.expect {
            TestExpectInfo::Value(e) => Some(e),
            _ => None,
        });
        actions
            .chain(guards.iter_mut().map(|g| &mut g.expr))
            .chain(clauses)
            .chain(&mut values)
            .chain(tested)
            .for_each(|e| {
                self.no_sugar(e);
                nameable(&mut [], e);
            });
        self.funs.iter_mut().for_each(|f| nameable(&mut f.params, &mut f.body));
        (self.rules, self.guards, self.handlers) = (rules, guards, handlers);
        (self.token_values, self.tests) = (values, tests);
    }

    fn no_sugar(&mut self, e: &mut TExpr) {
        e.children_mut().into_iter().for_each(|e| self.no_sugar(e));
        let (span, ty) = (e.span, e.ty.clone());
        let list = |args: &[TExpr]| match &args[0].ty {
            Ty::List(t) => Some((**t).clone()),
            _ => None,
        };
        match &mut e.kind {
            TExprKind::Comp(x, quals) => {
                let done = mk(TExprKind::List(vec![]), &ty, span);
                let all = self.quals(quals, x, done, &ty);
                e.kind = TExprKind::Call(Callee::Builtin(Builtin::ListRev), vec![all]);
            }
            TExprKind::Call(Callee::Builtin(b @ (Builtin::Contains | Builtin::First | Builtin::Last)), args) => {
                let Some(elem) = list(args) else { return };
                let f = self.list_function(*b, &elem, span);
                e.kind = TExprKind::Call(Callee::Fun(f), std::mem::take(args));
            }
            _ => {}
        }
    }

    /// A name for a function that no other has
    fn fresh_fun(&self, base: &str) -> String {
        (1..).map(|k| format!("{}_{}", base, k)).find(|n| {
            let ops = self.effects.iter().flat_map(|e| e.ops.iter().map(|o| &o.name));
            !self.funs.iter().map(|f| &f.name).chain(self.externs.iter().map(|x| &x.name)).chain(ops).any(|m| m == n)
        }).unwrap()
    }

    fn add_fun(&mut self, name: String, params: Vec<(String, Ty)>, ret: Ty, body: TExpr) -> usize {
        let span = body.span;
        self.funs.push(FunInfo { name, params, ret, body, reports: false, collects: false, span });
        self.funs.len() - 1
    }

    /// `[e | quals]` backwards, in front of `done`
    fn quals(&mut self, quals: &[TQual], e: &TExpr, done: TExpr, ty: &Ty) -> TExpr {
        let span = e.span;
        let Some((q, rest)) = quals.split_first() else {
            return mk(TExprKind::Cons(Box::new(e.clone()), Box::new(done)), ty, span);
        };
        match q {
            TQual::Cond(c) => {
                let then = self.quals(rest, e, done.clone(), ty);
                mk(TExprKind::If(Box::new(c.clone()), Box::new(then), Box::new(done)), ty, span)
            }
            TQual::Let(p, a) => {
                let body = self.quals(rest, e, done, ty);
                mk(TExprKind::Let(p.clone(), Box::new(a.clone()), Box::new(body)), ty, span)
            }
            TQual::Gen(pats, xs) => {
                let list = xs.ty.clone();
                let Ty::List(elem) = &list else { unreachable!("a generator without a list") };
                let mut body = self.quals(rest, e, local(DONE, ty, span), ty);
                let mut used = vec![];
                let mut bound = vec![DONE.to_string()];
                pats[0].vars(&mut bound);
                free(&body, &mut bound, &mut used);
                no_slots(&mut body);
                let f = self.add_fun(self.fresh_fun("each"), vec![], ty.clone(), body.clone());
                let call = |xs: TExpr, outer: bool, done: TExpr| {
                    let vars = used.iter().map(|(v, t)| if outer { mk(v.expr(), t, span) } else { local(&v.name(), t, span) });
                    mk(TExprKind::Call(Callee::Fun(f), [xs].into_iter().chain(vars).chain([done]).collect()), ty, span)
                };
                let next = |done: TExpr| call(local(REST, &list, span), false, done);
                let mut arms: Vec<(TPat, TExpr)> = pats.iter().map(|p| (p.clone(), next(body.clone()))).collect();
                if exhaust::analyze(&self.types, elem, pats, &vec![false; pats.len()]).missing.is_some() {
                    arms.push((TPat::Wild, next(local(DONE, ty, span))));
                }
                let body = on_list(ty, &list, local(DONE, ty, span), arms, span);
                let vars = used.iter().map(|(v, t)| (v.name(), t.clone()));
                let params = [(LIST.to_string(), list.clone())].into_iter().chain(vars).chain([(DONE.to_string(), ty.clone())]).collect();
                self.funs[f].params = params;
                self.funs[f].body = body;
                self.funs[f].collects = true;
                call(xs.clone(), true, done)
            }
        }
    }

    /// The function for a built-in one on lists of `elem`
    fn list_function(&mut self, b: Builtin, elem: &Ty, span: Span) -> usize {
        let list = Ty::list(elem.clone());
        let base = format!("{}_of", b.name());
        let made = |f: &FunInfo| f.name.starts_with(&base) && f.params.first().is_some_and(|(x, t)| x == LIST && *t == list);
        if let Some(f) = self.funs.iter().position(made) {
            return f;
        }
        let (bool_, option) = (Ty::Bool, Ty::option(elem.clone()));
        let rest = || local(REST, &list, span);
        let x = |ty: &Ty| local("x", ty, span);
        let this = self.funs.len();
        let call = |args: Vec<TExpr>, ty: &Ty| mk(TExprKind::Call(Callee::Fun(this), args), ty, span);
        let mut params = vec![(LIST.to_string(), list.clone())];
        let (ret, body) = match b {
            Builtin::Contains => {
                params.push(("x".into(), elem.clone()));
                let same = mk(TExprKind::Binary(BinOp::Eq, Box::new(local("y", elem, span)), Box::new(x(elem))), &bool_, span);
                let then = mk(TExprKind::Bool(true), &bool_, span);
                let step = mk(TExprKind::If(Box::new(same), Box::new(then), Box::new(call(vec![rest(), x(elem)], &bool_))), &bool_, span);
                let no = mk(TExprKind::Bool(false), &bool_, span);
                (Ty::Bool, on_list(&bool_, &list, no, vec![(TPat::Var("y".into()), step)], span))
            }
            _ => {
                let some = mk(TExprKind::Some(Box::new(x(elem))), &option, span);
                let mut out = on_list(&option, &list, mk(TExprKind::None, &option, span), vec![(TPat::Var("x".into()), some)], span);
                let TExprKind::Match(_, arms) = &mut out.kind else { unreachable!() };
                if b == Builtin::First {
                    arms[1].pat = TPat::Cons(Box::new(TPat::Var("x".into())), Box::new(TPat::Wild));
                } else {
                    arms[1].pat = TPat::Cons(Box::new(TPat::Var("x".into())), Box::new(TPat::Nil));
                    let pat = TPat::Cons(Box::new(TPat::Wild), Box::new(TPat::Var(REST.into())));
                    arms.push(TArm { written: 2, pat, guard: None, body: call(vec![rest()], &option) });
                }
                (option.clone(), out)
            }
        };
        self.add_fun(self.fresh_fun(&base), params, ret, body)
    }
}
