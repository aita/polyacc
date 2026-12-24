//! `fn` declarations: their signatures and bodies, and the check that keeps Pact always-terminating:
//! a function may call itself (directly or through other functions) only structurally.

use super::expr::{self, ExprChecker};
use super::texpr::{Callee, TExpr, TExprKind, TPat, TQual, VarRef};
use super::types::{Builtin, Ty, BUILTIN_CTORS};
use super::{Elab, FunInfo};
use crate::ast;
use crate::diag::{Diagnostic, Diagnostics};
use crate::span::Span;

impl<'d> Elab<'d> {
    /// Register the signatures (so that bodies may call functions declared later). Returns each
    /// declaration's index in `funs`, or None if it was rejected.
    pub(super) fn declare_funs(&mut self, decls: &[&ast::FunDecl]) -> Vec<Option<usize>> {
        decls.iter().map(|f| self.declare_fun(f)).collect()
    }

    fn declare_fun(&mut self, f: &ast::FunDecl) -> Option<usize> {
        let n = &f.name.node;
        if n.starts_with(|c: char| c.is_ascii_uppercase()) {
            let is_ctor = self.types.ctors.contains_key(n) || self.types.record_ctors.contains_key(n) || BUILTIN_CTORS.contains(&n.as_str());
            let msg = if is_ctor {
                format!("`{}` is a constructor; function names start with a lowercase letter", n)
            } else {
                format!("function `{}` must start with a lowercase letter (capitalized names are constructors)", n)
            };
            self.diags.error(f.name.span, msg);
            return None;
        }
        if Builtin::from_name(n).is_some() || ["fail", "warning", "none"].contains(&n.as_str()) {
            self.diags.error(f.name.span, format!("`{}` is a built-in function and cannot be redefined", n));
            return None;
        }
        if let Some(x) = self.externs.iter().find(|x| &x.name == n) {
            let d = Diagnostic::error(f.name.span, format!("`{}` is already declared as an extern function", n)).label(x.span, "declared here");
            self.diags.push(d);
            return None;
        }
        if let Some(prev) = self.funs.iter().find(|x| &x.name == n) {
            let d = Diagnostic::error(f.name.span, format!("function `{}` is declared more than once", n)).label(prev.span, "first declared here");
            self.diags.push(d);
            return None;
        }
        if let Some(o) = self.effects.iter().flat_map(|e| &e.ops).find(|o| &o.name == n) {
            let d = Diagnostic::error(f.name.span, format!("`{}` is already declared as an operation", n)).label(o.span, "declared here");
            self.diags.push(d);
            return None;
        }
        let mut params: Vec<(String, Ty)> = Vec::new();
        for (p, t) in &f.params {
            let ty = self.resolve_type(t);
            if params.iter().any(|(q, _)| q == &p.node) {
                self.diags.error(p.span, format!("parameter `{}` is declared more than once", p.node));
            }
            params.push((p.node.clone(), ty));
        }
        let ret = self.resolve_type(&f.ret);
        let body = TExpr { kind: TExprKind::Unit, ty: Ty::Error, span: f.body.span };
        self.funs.push(FunInfo { name: n.clone(), params, ret, body, reports: false, looped: None, span: f.name.span });
        Some(self.funs.len() - 1)
    }

    /// Type-check the bodies, then check that recursion is structural.
    pub(super) fn define_funs(&mut self, decls: &[&ast::FunDecl], ids: &[Option<usize>]) {
        let mut bodies = Vec::new();
        for (f, id) in decls.iter().zip(ids) {
            let Some(id) = *id else { continue };
            let (params, ret) = (self.funs[id].params.clone(), self.funs[id].ret.clone());
            let body = {
                let mut ck = ExprChecker::new(&self.types, &self.externs, &self.funs, self.diags, &mut self.u, &mut self.deferred);
                ck.effects = &self.effects;
                ck.no_ops = Some(super::effects::NO_OPS_IN_FUN);
                ck.check_fun(&f.body, &ret, &params)
            };
            for (p, _) in &f.params {
                if !p.node.starts_with('_') && !expr::uses_var(&f.body, &p.node) {
                    self.diags.warning(p.span, format!("parameter `{}` is never used", p.node));
                }
            }
            bodies.push((id, body));
        }
        for (id, body) in bodies {
            self.funs[id].body = body;
        }
        check_termination(&self.funs, self.diags);
    }
}

// ---------------- Structural recursion ----------------

/// What a local variable is known to be, relative to the parameters of the function it is in.
#[derive(Clone, Copy, PartialEq)]
enum Size {
    /// The value of parameter i (or an alias of it)
    Param(usize),
    /// A strict subterm of parameter i: bound inside a constructor pattern
    Smaller(usize),
}

impl Size {
    fn param(self) -> usize {
        match self {
            Size::Param(i) | Size::Smaller(i) => i,
        }
    }
}

struct Call {
    callee: usize,
    span: Span,
    /// (i, j): argument j is a strict subterm of the caller's parameter i
    smaller: Vec<(usize, usize)>,
}

/// `trace(e)` is `e`.
fn untrace(e: &TExpr) -> &TExpr {
    match &e.kind {
        TExprKind::Call(Callee::Builtin(Builtin::Trace), args) => untrace(&args[0]),
        _ => e,
    }
}

fn size_of(e: &TExpr, env: &[(String, Option<Size>)]) -> Option<Size> {
    match &untrace(e).kind {
        TExprKind::Var(VarRef::Local(x)) => env.iter().rev().find(|(n, _)| n == x).and_then(|(_, s)| *s),
        _ => None,
    }
}

/// Bind the variables of `p`, which matches a value of size `scrut`.
fn bind_pat(p: &TPat, scrut: Option<Size>, under_ctor: bool, env: &mut Vec<(String, Option<Size>)>) {
    let here = scrut.map(|s| if under_ctor { Size::Smaller(s.param()) } else { s });
    let sub = |q: &TPat, env: &mut Vec<(String, Option<Size>)>| bind_pat(q, scrut, true, env);
    match p {
        TPat::Var(x) => env.push((x.clone(), here)),
        TPat::As(x, inner) => {
            env.push((x.clone(), here));
            bind_pat(inner, scrut, under_ctor, env);
        }
        TPat::Tuple(ps) => ps.iter().for_each(|q| sub(q, env)),
        TPat::Ctor { args, .. } => args.iter().for_each(|q| sub(q, env)),
        TPat::Record { fields, .. } => fields.iter().for_each(|q| sub(q, env)),
        TPat::Cons(h, t) => {
            sub(h, env);
            sub(t, env);
        }
        TPat::Some(q) => sub(q, env),
        TPat::Wild | TPat::Int(_) | TPat::Str(_) | TPat::Bool(_) | TPat::Unit | TPat::Nil | TPat::None => {}
    }
}

/// Bind the variables of `p`, which matches the value of `scrut`. A tuple pattern on a tuple
/// expression, as in `match (xs, ys) with | ([x, ..r], _) -> ...`, matches component by component.
fn bind_scrut(p: &TPat, scrut: &TExpr, env: &mut Vec<(String, Option<Size>)>) {
    fn leaves<'p>(p: &'p TPat, scrut: &TExpr, env: &[(String, Option<Size>)], out: &mut Vec<(&'p TPat, Option<Size>)>) {
        match (p, &untrace(scrut).kind) {
            (TPat::Tuple(ps), TExprKind::Tuple(es)) if ps.len() == es.len() => {
                ps.iter().zip(es).for_each(|(q, e)| leaves(q, e, env, out));
            }
            _ => out.push((p, size_of(scrut, env))),
        }
    }
    // Sizes are read before any variable of the pattern is bound
    let mut ls = Vec::new();
    leaves(p, scrut, env, &mut ls);
    for (q, size) in ls {
        bind_pat(q, size, false, env);
    }
}

fn collect_calls(e: &TExpr, env: &mut Vec<(String, Option<Size>)>, out: &mut Vec<Call>) {
    match &e.kind {
        TExprKind::Call(callee, args) => {
            if let Callee::Fun(g) = callee {
                let smaller = args
                    .iter()
                    .enumerate()
                    .filter_map(|(j, a)| match size_of(a, env) {
                        Some(Size::Smaller(i)) => Some((i, j)),
                        _ => None,
                    })
                    .collect();
                out.push(Call { callee: *g, span: e.span, smaller });
            }
            args.iter().for_each(|a| collect_calls(a, env, out));
        }
        TExprKind::Let(p, e1, e2) => {
            collect_calls(e1, env, out);
            let depth = env.len();
            bind_scrut(p, e1, env);
            collect_calls(e2, env, out);
            env.truncate(depth);
        }
        TExprKind::Match(s, arms) => {
            collect_calls(s, env, out);
            for arm in arms {
                let depth = env.len();
                bind_scrut(&arm.pat, s, env);
                if let Some(g) = &arm.guard {
                    collect_calls(g, env, out);
                }
                collect_calls(&arm.body, env, out);
                env.truncate(depth);
            }
        }
        TExprKind::Comp(e, quals) => {
            let depth = env.len();
            for q in quals {
                collect_calls(q.expr(), env, out);
                match q {
                    // An element is a strict part of the list
                    TQual::Gen(ps, xs) => {
                        let size = size_of(xs, env);
                        bind_pat(&ps[0], size, true, env);
                    }
                    TQual::Let(p, a) => bind_scrut(p, a, env),
                    TQual::Cond(_) => {}
                }
            }
            collect_calls(e, env, out);
            env.truncate(depth);
        }
        TExprKind::Ctor { args: es, .. } | TExprKind::Record { fields: es, .. } | TExprKind::Tuple(es) | TExprKind::List(es) => {
            es.iter().for_each(|a| collect_calls(a, env, out))
        }
        TExprKind::Field { expr: a, .. } | TExprKind::Some(a) | TExprKind::Not(a) | TExprKind::Unary(_, a) => collect_calls(a, env, out),
        TExprKind::Cons(a, b) | TExprKind::Append(a, b) | TExprKind::Binary(_, a, b) | TExprKind::Fail(a, b) => {
            collect_calls(a, env, out);
            collect_calls(b, env, out);
        }
        TExprKind::If(a, b, c) => {
            collect_calls(a, env, out);
            collect_calls(b, env, out);
            collect_calls(c, env, out);
        }
        TExprKind::Var(_)
        | TExprKind::Int(_)
        | TExprKind::Float(_)
        | TExprKind::Str(_)
        | TExprKind::Bool(_)
        | TExprKind::Unit
        | TExprKind::None
        | TExprKind::Loc(_) => {}
    }
}

const STRUCTURAL_NOTE: &str = "a recursive call must pass, at a fixed parameter position, a variable bound by a pattern \
                               inside a `match` on that parameter (a strict part of it), e.g. `| [x, ..rest] -> f(rest)`; \
                               this keeps every function terminating";

/// Report recursion (direct or mutual) that is not structural: each function `f` of a cycle of
/// calls must have a parameter `d(f)` such that every call from `f` to a function `g` of the cycle
/// passes, as argument `d(g)`, a strict subterm of `f`'s parameter `d(f)`.
fn check_termination(funs: &[FunInfo], diags: &mut Diagnostics) {
    let n = funs.len();
    let calls: Vec<Vec<Call>> = funs
        .iter()
        .map(|f| {
            let mut env: Vec<(String, Option<Size>)> = f.params.iter().enumerate().map(|(i, (p, _))| (p.clone(), Some(Size::Param(i)))).collect();
            let mut out = Vec::new();
            collect_calls(&f.body, &mut env, &mut out);
            out
        })
        .collect();
    // reach[f][g]: f calls g, directly or not
    let mut reach = vec![vec![false; n]; n];
    for (f, cs) in calls.iter().enumerate() {
        for c in cs {
            reach[f][c.callee] = true;
        }
    }
    for k in 0..n {
        let via = reach[k].clone();
        for row in reach.iter_mut() {
            if row[k] {
                for (r, v) in row.iter_mut().zip(&via) {
                    *r |= *v;
                }
            }
        }
    }
    let mut done = vec![false; n];
    for f in 0..n {
        if done[f] || !reach[f][f] {
            continue;
        }
        // The cycle(s) through f: the functions that f reaches and that reach f
        let scc: Vec<usize> = (0..n).filter(|&g| reach[f][g] && reach[g][f]).collect();
        for &g in &scc {
            done[g] = true;
        }
        // The recursive calls: (caller, call)
        let rec: Vec<(usize, &Call)> = scc.iter().flat_map(|&g| calls[g].iter().filter(|c| scc.contains(&c.callee)).map(move |c| (g, c))).collect();
        if assign(&scc, &rec, funs).is_some() {
            continue;
        }
        let names: Vec<String> = scc.iter().map(|&g| format!("`{}`", funs[g].name)).collect();
        if let Some((_, c)) = rec.iter().find(|(_, c)| c.smaller.is_empty()) {
            let d = Diagnostic::error(c.span, format!("this recursive call to `{}` is not structural", funs[c.callee].name)).note(STRUCTURAL_NOTE);
            diags.push(d);
        } else {
            let what = if scc.len() == 1 { format!("function {}", names[0]) } else { format!("functions {}", names.join(", ")) };
            let mut d = Diagnostic::error(funs[f].span, format!("the recursion of {} is not structural: no parameter gets smaller in every recursive call", what));
            for (_, c) in &rec {
                d = d.label(c.span, "recursive call");
            }
            diags.push(d.note(STRUCTURAL_NOTE));
        }
    }
}

/// Find a decreasing parameter for each function of the cycle, by backtracking: after each choice,
/// the calls between functions that have a parameter must agree. The result is in the order of `scc`.
fn assign(scc: &[usize], rec: &[(usize, &Call)], funs: &[FunInfo]) -> Option<Vec<usize>> {
    // Each function after one that it calls or that calls it, so that a wrong choice shows at once
    let mut order = vec![scc[0]];
    let mut k = 0;
    while k < order.len() {
        for (from, c) in rec {
            for (a, b) in [(*from, c.callee), (c.callee, *from)] {
                if a == order[k] && !order.contains(&b) {
                    order.push(b);
                }
            }
        }
        k += 1;
    }
    // Candidates of each function: parameters that every recursive call from it, and every recursive
    // call to it, can use
    let cands: Vec<Vec<usize>> = order
        .iter()
        .map(|&f| {
            (0..funs[f].params.len())
                .filter(|&i| {
                    rec.iter().all(|(from, c)| *from != f || c.smaller.iter().any(|&(a, _)| a == i))
                        && rec.iter().all(|(_, c)| c.callee != f || c.smaller.iter().any(|&(_, b)| b == i))
                })
                .collect()
        })
        .collect();
    // The calls to check once function k of the order has a parameter: (caller, callee, call), as positions
    let pos = |f: usize| order.iter().position(|&g| g == f).unwrap();
    let mut checks: Vec<Vec<(usize, usize, &Call)>> = vec![Vec::new(); order.len()];
    for (from, c) in rec {
        let (a, b) = (pos(*from), pos(c.callee));
        checks[a.max(b)].push((a, b, *c));
    }
    fn go(cands: &[Vec<usize>], checks: &[Vec<(usize, usize, &Call)>], d: &mut Vec<usize>, budget: &mut usize) -> bool {
        let k = d.len();
        if k == cands.len() {
            return true;
        }
        for &i in &cands[k] {
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            d.push(i);
            if checks[k].iter().all(|&(a, b, c)| c.smaller.contains(&(d[a], d[b]))) && go(cands, checks, d, budget) {
                return true;
            }
            d.pop();
        }
        false
    }
    let mut d = Vec::new();
    let mut budget = 100_000;
    go(&cands, &checks, &mut d, &mut budget).then(|| scc.iter().map(|&f| d[pos(f)]).collect())
}
