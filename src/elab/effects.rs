//! Effects, handlers and guarded terminals (DESIGN §3.6 and §3.8): their declarations, which
//! effects each action performs, and the hidden terminals that stand for guarded occurrences.

use super::diagnostics::reporting_call;
use super::expr::{self, ExprChecker};
use super::texpr::{Callee, TExpr, TExprKind, VarRef};
use super::types::{Builtin, Ty};
use super::{Elab, Sym, TokenInfo};
use crate::ast::{self, ExprKind, SymbolKind};
use crate::diag::Diagnostic;
use crate::span::Span;
use std::collections::{HashMap, HashSet};

/// `effect E = | op(T, ...) -> R | ...`
#[derive(Debug, Clone)]
pub struct EffectInfo {
    pub name: String,
    pub ops: Vec<OpInfo>,
    /// Index into `Checked::handlers`; None only if the effect is never used
    pub handler: Option<usize>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct OpInfo {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub span: Span,
}

/// `handler H(x: T = e) : E = | op(a, ...) -> x := e; r | ...`
#[derive(Debug, Clone)]
pub struct HandlerInfo {
    pub name: String,
    pub effect: usize,
    /// The state's name (bound as `VarRef::Local` in the clauses), type and initial value
    pub state: String,
    pub ty: Ty,
    pub init: TExpr,
    /// One for each operation of the effect, in the effect's order
    pub clauses: Vec<ClauseInfo>,
    pub span: Span,
}

impl HandlerInfo {
    /// Whether the operation surely leaves the state as it is: its clause returns the state itself,
    /// `(e, state)`, in every branch
    pub fn keeps_state(&self, op: usize) -> bool {
        fn tail(e: &TExpr, state: &str) -> bool {
            match &e.kind {
                TExprKind::Tuple(es) => es.len() == 2 && matches!(&es[1].kind, TExprKind::Var(VarRef::Local(x)) if x == state),
                TExprKind::Let(p, _, b) => !p.binds(state) && tail(b, state),
                TExprKind::If(_, a, b) => tail(a, state) && tail(b, state),
                TExprKind::Match(_, arms) => arms.iter().all(|a| !a.pat.binds(state) && tail(&a.body, state)),
                TExprKind::Fail(..) => true,
                _ => false,
            }
        }
        tail(&self.clauses[op].body, &self.state)
    }
}

/// Whether `x := e` is a step of `e` (elsewhere it is an error)
fn assigns(e: &ast::Expr) -> bool {
    match &e.kind {
        ExprKind::Assign(..) => true,
        ExprKind::Seq(a, b) | ExprKind::If(_, a, b) => assigns(a) || assigns(b),
        ExprKind::Let(_, _, _, b) => assigns(b),
        ExprKind::Match(_, arms) => arms.iter().any(|a| assigns(&a.body)),
        _ => false,
    }
}

/// What is wrong with a clause of a handler with state `state`, before its types are checked.
/// `tuple`: the operation gives a tuple.
fn clause_problem(e: &ast::Expr, state: &str, tuple: bool) -> Option<Diagnostic> {
    fn binder<'p>(p: &'p ast::Pat, x: &str) -> Option<&'p ast::Pat> {
        use ast::PatKind as P;
        match &p.kind {
            P::Var(v) => (v == x).then_some(p),
            P::Ctor(_, ps) | P::Tuple(ps) | P::List(ps) | P::Or(ps) => ps.iter().find_map(|p| binder(p, x)),
            P::CtorRecord(_, fs, _) => fs.iter().find_map(|(_, p)| binder(p, x)),
            P::Cons(a, b) => binder(a, x).or_else(|| binder(b, x)),
            P::As(v, q) => (v.node == x).then_some(p).or_else(|| binder(q, x)),
            _ => None,
        }
    }
    let pats: Vec<&ast::Pat> = match &e.kind {
        ExprKind::Let(p, ..) => vec![p],
        ExprKind::Match(_, arms) => arms.iter().map(|a| &a.pat).collect(),
        _ => vec![],
    };
    if let Some(p) = pats.into_iter().find_map(|p| binder(p, state)) {
        return Some(Diagnostic::error(p.span, format!("`{}` is the handler's state", state)).note("give the variable another name"));
    }
    match &e.kind {
        ExprKind::Assign(x, _) if x.node != state => {
            return Some(
                Diagnostic::error(x.span, format!("`:=` changes the state of the handler, `{}`, and `{}` is not that", state, x.node)).note("name other values with `let x = e in ...`"),
            );
        }
        // How clauses were written once
        ExprKind::Tuple(es) if es.len() == 2 && !tuple => {
            return Some(
                Diagnostic::error(e.span, "a clause gives the result of the operation, not a pair with the new state").note(format!("write `{0} := e; result` to change the state, and only the result to keep it", state)),
            );
        }
        _ => {}
    }
    // The parts whose value is that of the clause, or a step
    let parts: Vec<&ast::Expr> = match &e.kind {
        ExprKind::Seq(a, b) | ExprKind::If(_, a, b) => vec![a, b],
        ExprKind::Let(_, _, _, b) => vec![b],
        ExprKind::Match(_, arms) => arms.iter().map(|a| &a.body).collect(),
        _ => vec![],
    };
    parts.into_iter().find_map(|e| clause_problem(e, state, tuple))
}

/// The body of a clause as an expression without `:=`: the pair of the operation's result and the
/// new state. After `x := e` a new `x` stands for the state.
fn clause_body(e: &ast::Expr, state: &ast::Name, ty: &ast::TypeExpr) -> ast::Expr {
    struct Steps<'a>(&'a ast::Name, &'a ast::TypeExpr);
    impl Steps<'_> {
        fn state(&self, span: Span) -> ast::Expr {
            ast::Expr { kind: ExprKind::Var(self.0.node.clone()), span }
        }

        /// `e` with `tail` applied to the ends of its branches. A step that changes the state
        /// becomes a `let` of the state after it.
        fn walk(&self, e: &ast::Expr, tail: &dyn Fn(&ast::Expr) -> ast::Expr) -> ast::Expr {
            if !assigns(e) {
                return tail(e);
            }
            let next = |e: &ast::Expr| Box::new(self.walk(e, tail));
            let kind = match &e.kind {
                ExprKind::Seq(a, b) if assigns(a) => {
                    let pat = ast::Pat { kind: ast::PatKind::Var(self.0.node.clone()), span: a.span };
                    ExprKind::Let(pat, Some(self.1.clone()), Box::new(self.after(a)), next(b))
                }
                ExprKind::Seq(a, b) => ExprKind::Seq(a.clone(), next(b)),
                ExprKind::If(c, a, b) => ExprKind::If(c.clone(), next(a), next(b)),
                ExprKind::Let(p, t, v, b) => ExprKind::Let(p.clone(), t.clone(), v.clone(), next(b)),
                ExprKind::Match(x, arms) => {
                    ExprKind::Match(x.clone(), arms.iter().map(|a| ast::Arm { pat: a.pat.clone(), guard: a.guard.clone(), body: *next(&a.body) }).collect())
                }
                _ => return tail(e),
            };
            ast::Expr { kind, span: e.span }
        }

        /// The state after step `e`
        fn after(&self, e: &ast::Expr) -> ast::Expr {
            self.walk(e, &|e| match &e.kind {
                ExprKind::Assign(_, v) => (**v).clone(),
                ExprKind::Unit => self.state(e.span),
                _ => ast::Expr { kind: ExprKind::Seq(Box::new(e.clone()), Box::new(self.state(e.span))), span: e.span },
            })
        }
    }
    let s = Steps(state, ty);
    s.walk(e, &|e| {
        let (result, state) = match &e.kind {
            ExprKind::Assign(_, v) => (ast::Expr { kind: ExprKind::Unit, span: e.span }, (**v).clone()),
            _ => (e.clone(), s.state(e.span)),
        };
        ast::Expr { kind: ExprKind::Tuple(vec![result, state]), span: e.span }
    })
}

/// The effects whose state an expression may change (sorted)
pub fn changed(effects: &[EffectInfo], handlers: &[HandlerInfo], e: &TExpr) -> Vec<usize> {
    let mut used = HashMap::new();
    performed(e, &mut used, &mut Vec::new());
    let keeps = |(e, op): &(usize, usize)| effects[*e].handler.is_some_and(|h| handlers[h].keeps_state(*op));
    let mut out: Vec<usize> = used.keys().filter(|k| !keeps(k)).map(|k| k.0).collect();
    out.sort();
    out.dedup();
    out
}

#[derive(Debug, Clone)]
pub struct ClauseInfo {
    /// The arguments' names (`VarRef::Local`); `_` is not used
    pub params: Vec<String>,
    /// The pair of the operation's result and the new state
    pub body: TExpr,
    pub span: Span,
}

/// A distinct guarded occurrence of a token: the same guard on the same token is one of these,
/// wherever it is written. They are in the order of their first occurrences in the spec.
#[derive(Debug, Clone)]
pub struct GuardInfo {
    /// The token the lexer produces
    pub token: usize,
    /// The hidden token that stands for the occurrence in the grammar
    pub hidden: usize,
    /// How syntax errors name it: the `#[name]` of its rule, or `IDENT (type_name)`
    pub display: String,
    /// The guard; the token's value is its slot 0
    pub expr: TExpr,
    /// The effects it performs (indexes into `Checked::effects`, sorted)
    pub effects: Vec<usize>,
    /// The first occurrence
    pub span: Span,
}

/// A guard as written, until types are known
pub(super) struct RawGuard {
    rule: usize,
    alt: usize,
    item: usize,
    token: usize,
    expr: TExpr,
    span: Span,
}

/// Names that calls give another meaning
const RESERVED: [&str; 4] = ["error", "fail", "warning", "none"];

impl<'d> Elab<'d> {
    pub(super) fn declare_effect(&mut self, e: &ast::EffectDecl) {
        if let Some(prev) = self.effects.iter().find(|x| x.name == e.name.node) {
            let d = Diagnostic::error(e.name.span, format!("effect `{}` is declared more than once", e.name.node)).label(prev.span, "first declared here");
            self.diags.push(d);
            return;
        }
        let mut ops: Vec<OpInfo> = Vec::new();
        for o in &e.ops {
            let n = &o.name.node;
            if Builtin::from_name(n).is_some() || RESERVED.contains(&n.as_str()) {
                self.diags.error(o.name.span, format!("`{}` is a built-in function and cannot be redefined", n));
                continue;
            }
            if let Some(x) = self.externs.iter().find(|x| &x.name == n) {
                let d = Diagnostic::error(o.name.span, format!("`{}` is already declared as an extern function", n)).label(x.span, "declared here");
                self.diags.push(d);
                continue;
            }
            if let Some(prev) = self.effects.iter().flat_map(|x| &x.ops).chain(&ops).find(|x| &x.name == n) {
                let d = Diagnostic::error(o.name.span, format!("operation `{}` is declared more than once", n))
                    .label(prev.span, "first declared here")
                    .note("functions, externs and the operations of all effects share one namespace");
                self.diags.push(d);
                continue;
            }
            let params = o.params.iter().map(|t| self.resolve_type(t)).collect();
            let ret = self.resolve_type(&o.ret);
            ops.push(OpInfo { name: n.clone(), params, ret, span: o.name.span });
        }
        self.effects.push(EffectInfo { name: e.name.node.clone(), ops, handler: None, span: e.name.span });
    }

    pub(super) fn declare_handler(&mut self, h: &ast::HandlerDecl) {
        if let Some(prev) = self.handlers.iter().find(|x| x.name == h.name.node) {
            let d = Diagnostic::error(h.name.span, format!("handler `{}` is declared more than once", h.name.node)).label(prev.span, "first declared here");
            self.diags.push(d);
            return;
        }
        let Some(effect) = self.effects.iter().position(|x| x.name == h.effect.node) else {
            let d = Diagnostic::error(h.effect.span, format!("unknown effect `{}`", h.effect.node))
                .note(format!("declare it with `effect {} = | op(T) -> R`", h.effect.node));
            self.diags.push(d);
            return;
        };
        if let Some(k) = self.effects[effect].handler {
            let d = Diagnostic::error(h.name.span, format!("effect `{}` already has a handler", h.effect.node))
                .label(self.handlers[k].span, "declared here")
                .note("every effect has exactly one handler");
            self.diags.push(d);
            return;
        }
        let (state, sty, sinit) = &h.state;
        let ty = self.resolve_type(sty);
        let init = self.pure_expr(sinit, &ty, &[]);
        let ops = self.effects[effect].ops.clone();
        let mut clauses: Vec<Option<ClauseInfo>> = vec![None; ops.len()];
        let mut had_errors = false;
        for c in &h.clauses {
            let n = &c.op.node;
            let Some(k) = ops.iter().position(|o| &o.name == n) else {
                let known: Vec<String> = ops.iter().map(|o| format!("`{}`", o.name)).collect();
                self.diags.push(
                    Diagnostic::error(c.op.span, format!("effect `{}` has no operation `{}`", h.effect.node, n)).note(format!("its operations are {}", known.join(", "))),
                );
                had_errors = true;
                continue;
            };
            if let Some(prev) = &clauses[k] {
                let d = Diagnostic::error(c.op.span, format!("handler `{}` has two clauses for `{}`", h.name.node, n)).label(prev.span, "first here");
                self.diags.push(d);
                continue;
            }
            let op = &ops[k];
            if c.params.len() != op.params.len() {
                let d = Diagnostic::error(c.op.span, format!("operation `{}` takes {} argument(s), but this clause names {}", n, op.params.len(), c.params.len()))
                    .label(op.span, "declared here");
                self.diags.push(d);
                had_errors = true;
                clauses[k] = Some(ClauseInfo { params: vec![], body: init.clone(), span: c.op.span });
                continue;
            }
            let mut params: Vec<(String, Ty)> = vec![(state.node.clone(), ty.clone())];
            for (p, t) in c.params.iter().zip(&op.params) {
                if p.node != "_" {
                    if p.node == state.node {
                        self.diags.push(Diagnostic::error(p.span, format!("`{}` is the handler's state", p.node)).note("give the argument another name"));
                    } else if params.iter().any(|(q, _)| q == &p.node) {
                        self.diags.error(p.span, format!("argument `{}` is named more than once", p.node));
                    } else if !p.node.starts_with('_') && !expr::uses_var(&c.body, &p.node) {
                        self.diags.push(Diagnostic::warning(p.span, format!("argument `{}` is never used", p.node)).note("write `_` for an argument the clause does not need"));
                    }
                }
                params.push((p.node.clone(), t.clone()));
            }
            let pair = Ty::Tuple(vec![op.ret.clone(), ty.clone()]);
            if let Some(d) = clause_problem(&c.body, &state.node, matches!(op.ret, Ty::Tuple(_))) {
                self.diags.push(d);
                clauses[k] = Some(ClauseInfo { params: vec![], body: init.clone(), span: c.op.span });
                had_errors = true;
                continue;
            }
            let body = self.pure_expr(&clause_body(&c.body, state, sty), &pair, &params);
            clauses[k] = Some(ClauseInfo { params: c.params.iter().map(|p| p.node.clone()).collect(), body, span: c.op.span });
        }
        let missing: Vec<String> = ops.iter().zip(&clauses).filter(|(_, c)| c.is_none()).map(|(o, _)| format!("`{}`", o.name)).collect();
        if !missing.is_empty() && !had_errors {
            let d = Diagnostic::error(h.name.span, format!("handler `{}` has no clause for {}", h.name.node, missing.join(", ")))
                .note(format!("effect `{}` declares {}; a handler has a clause for each operation", h.effect.node, if missing.len() == 1 { "it" } else { "them" }));
            self.diags.push(d);
        }
        self.effects[effect].handler = Some(self.handlers.len());
        self.handlers.push(HandlerInfo {
            name: h.name.node.clone(),
            effect,
            state: state.node.clone(),
            ty,
            init,
            clauses: clauses.into_iter().flatten().collect(),
            span: h.name.span,
        });
    }

    /// A clause's body or an initial state: as a function's body, with `params` in scope
    fn pure_expr(&mut self, e: &ast::Expr, ty: &Ty, params: &[(String, Ty)]) -> TExpr {
        let mut ck = ExprChecker::new(&self.types, &self.externs, &self.funs, self.diags, &mut self.u, &mut self.deferred);
        ck.effects = &self.effects;
        ck.no_ops = Some(NO_OPS_IN_HANDLER);
        ck.check_fun(e, ty, params)
    }

    /// Check the guard of item `item` of an alternative
    pub(super) fn declare_guard(&mut self, it: &ast::Item, sym: &Sym, rule: usize, alt: usize, item: usize) {
        let Some(g) = &it.guard else { return };
        let Sym::Token(token) = *sym else {
            let d = match (&it.sym.kind, sym) {
                (_, Sym::Error) => Diagnostic::error(g.span, "`error` cannot have a guard"),
                (SymbolKind::Nonterminal(n), _) => Diagnostic::error(g.span, format!("a guard goes on a terminal, and `{}` is a rule", n))
                    .note("guard the terminal that starts it, in that rule"),
                _ => Diagnostic::error(g.span, "a guard goes on a terminal, not on a list or an option")
                    .note("give the guarded terminal a rule of its own, e.g. `rule type_name = | n=IDENT if is_typedef(n) { n }`"),
            };
            self.diags.push(d);
            return;
        };
        self.first_guard.get_or_insert(g.span);
        let slot = [(it.binder.as_ref().map(|b| b.node.clone()), self.tokens[token].ty.clone())];
        let mut ck = ExprChecker::new(&self.types, &self.externs, &self.funs, self.diags, &mut self.u, &mut self.deferred);
        ck.effects = &self.effects;
        ck.in_guard = true;
        let expr = ck.check_action(g, &Ty::Bool, &slot);
        self.raw_guards.push(RawGuard { rule, alt, item, token, expr, span: it.span });
    }

    pub(super) fn zonk_effects(&mut self, had_errors: bool) {
        let mut raw = std::mem::take(&mut self.raw_guards);
        let mut handlers = std::mem::take(&mut self.handlers);
        let mut values = std::mem::take(&mut self.token_values);
        let exprs = raw.iter_mut().map(|g| &mut g.expr).chain(handlers.iter_mut().flat_map(|h| std::iter::once(&mut h.init).chain(h.clauses.iter_mut().map(|c| &mut c.body)))).chain(&mut values);
        for e in exprs {
            let mut reported = had_errors;
            expr::zonk_expr(&self.u, &self.types, self.diags, e, &mut reported);
        }
        self.raw_guards = raw;
        self.handlers = handlers;
        self.token_values = values;
    }

    /// The expressions outside functions and actions, with what they belong to
    pub(super) fn effect_exprs(&self) -> Vec<(&TExpr, &'static str)> {
        let clauses = self.handlers.iter().flat_map(|h| std::iter::once(&h.init).chain(h.clauses.iter().map(|c| &c.body)));
        self.raw_guards.iter().map(|g| (&g.expr, "a guard cannot report diagnostics"))
            .chain(clauses.map(|e| (e, "a handler cannot report diagnostics")))
            .chain(self.token_values.iter().map(|e| (e, "the value of a token cannot report diagnostics")))
            .collect()
    }

    /// Infer the effects of actions and guards, and check that they are handled and used.
    pub(super) fn infer_effects(&mut self, spec: &ast::Spec) {
        if self.glr.is_some() {
            let note = "a GLR parser follows several readings of the input at once, and runs actions only when one is chosen; remove `#[glr]`";
            let first = spec.decls.iter().find_map(|d| match d {
                ast::Decl::Effect(e) => Some(e.name.span),
                ast::Decl::Handler(h) => Some(h.name.span),
                _ => None,
            });
            if let Some(sp) = first {
                self.diags.push(Diagnostic::error(sp, "a GLR parser cannot have effects").note(note));
            }
            if let Some(sp) = self.first_guard {
                self.diags.push(Diagnostic::error(sp, "a GLR parser cannot have guarded terminals").note(note));
            }
        }
        let mut bad: Vec<Span> = Vec::new();
        // Operation -> its first call
        let mut used: HashMap<(usize, usize), Span> = HashMap::new();
        let mut sets: Vec<Vec<Vec<usize>>> = Vec::new();
        for r in &self.rules {
            sets.push(r.alts.iter().map(|a| performed(&a.action, &mut used, &mut bad)).collect());
        }
        for g in &self.raw_guards {
            performed(&g.expr, &mut used, &mut bad);
        }
        for (r, s) in self.rules.iter_mut().zip(sets) {
            for (a, e) in r.alts.iter_mut().zip(s) {
                a.effects = e;
            }
        }
        bad.sort_by_key(|s| s.lo);
        bad.dedup();
        for sp in bad {
            self.diags.push(Diagnostic::error(sp, "the guard of a `match` arm cannot call operations").note("bind the operation's result with `let` before the `match`"));
        }
        for (i, e) in self.effects.iter().enumerate() {
            let first = used.iter().filter(|((x, _), _)| *x == i).map(|(_, sp)| *sp).min_by_key(|sp| sp.lo);
            match first {
                Some(sp) if e.handler.is_none() => self.diags.push(
                    Diagnostic::error(e.span, format!("effect `{}` has no handler", e.name))
                        .label(sp, "used here")
                        .note(format!("declare one with `handler Name(x: T = initial) : {} = | op(...) -> result`", e.name)),
                ),
                None if self.spec.imported(e.span) => {}
                None => self.diags.warning(e.span, format!("effect `{}` is never used", e.name)),
                _ => {
                    for (k, o) in e.ops.iter().enumerate() {
                        if !used.contains_key(&(i, k)) {
                            self.diags.warning(o.span, format!("operation `{}` is never called", o.name));
                        }
                    }
                }
            }
        }
    }

    /// Replace guarded occurrences with hidden tokens, one for each token and guard.
    pub(super) fn hide_guarded(&mut self) {
        let mut raw = std::mem::take(&mut self.raw_guards);
        raw.sort_by_key(|g| (self.spec.position(g.span.lo), g.rule));
        let mut known: HashMap<(usize, String), usize> = HashMap::new();
        // Names given: (token's name, rule) -> how many
        let mut named: HashMap<String, usize> = HashMap::new();
        let mut idents: HashSet<String> = self.tokens.iter().filter_map(|t| t.name.clone()).collect();
        for g in raw {
            let key = (g.token, g.expr.text());
            let hidden = match known.get(&key) {
                Some(&k) => self.guards[k].hidden,
                None => {
                    let rule = &self.rules[g.rule];
                    // A copy of a parameterized rule is named after it
                    let (short, own) = match rule.name.split_once('(') {
                        _ if rule.anonymous => ("group", None),
                        Some((t, _)) => (t, rule.display.clone().filter(|d| *d != crate::grammar::errors::humanize(t))),
                        None => (rule.name.as_str(), rule.display.clone()),
                    };
                    let base = &self.tokens[g.token];
                    let n = named.entry(format!("{} ({}", base.display(), short)).or_default();
                    *n += 1;
                    let nth = if *n > 1 { format!(" {}", n) } else { String::new() };
                    let name = format!("{} ({}{})", base.display(), short, nth);
                    let ident = format!("{}_{}{}", base.name.as_deref().unwrap_or("GUARDED"), short, nth.replace(' ', "_"));
                    let mut unique = ident.clone();
                    let mut k = 2;
                    while !idents.insert(unique.clone()) {
                        unique = format!("{}_{}", ident, k);
                        k += 1;
                    }
                    let info = TokenInfo {
                        name: Some(unique),
                        literal: base.literal.clone(),
                        ty: base.ty.clone(),
                        has_value: base.has_value,
                        pattern: None,
                        pattern_is_literal: false,
                        convert: None,
                        when: base.when.clone(),
                        guarded: Some((self.guards.len(), name.clone())),
                        span: g.span,
                    };
                    let effects = performed(&g.expr, &mut HashMap::new(), &mut Vec::new());
                    known.insert(key, self.guards.len());
                    self.guards.push(GuardInfo { token: g.token, hidden: self.tokens.len(), display: own.unwrap_or(name), expr: g.expr, effects, span: g.span });
                    self.tokens.push(info);
                    self.tokens.len() - 1
                }
            };
            self.rules[g.rule].alts[g.alt].items[g.item].sym = Sym::Token(hidden);
        }
    }

    /// Guards and handlers cannot report diagnostics (`reports[f]`: function f does).
    pub(super) fn effect_reports(&self, reports: &[bool], bad: &mut Vec<(Span, &'static str)>) {
        for (e, msg) in self.effect_exprs() {
            bad.extend(reporting_call(e, reports, false).map(|sp| (sp, msg)));
        }
    }
}

/// Check a Pact expression given on the command line as the initial state of `h`. The error is a
/// message without a location (the text is one short argument).
pub fn state_expr(c: &super::Checked, h: &HandlerInfo, text: &str) -> Result<TExpr, String> {
    let mut diags = crate::diag::Diagnostics::new();
    let toks = crate::lexer::lex(text, &mut diags);
    let e = crate::parser::parse_expr(toks, &mut diags);
    if let (Some(e), false) = (e, diags.has_errors()) {
        let mut u = super::types::Unifier::default();
        let mut deferred = Vec::new();
        let mut ck = ExprChecker::new(&c.types, &c.externs, &c.funs, &mut diags, &mut u, &mut deferred);
        ck.effects = &c.effects;
        ck.no_ops = Some(NO_OPS_IN_HANDLER);
        let mut t = ck.check_fun(&e, &h.ty, &[]);
        let mut reported = diags.has_errors();
        expr::zonk_expr(&u, &c.types, &mut diags, &mut t, &mut reported);
        for d in deferred {
            expr::run_deferred(&c.types, &u, &mut diags, d);
        }
        if !diags.has_errors() {
            return match super::desugar::sugar(&t) {
                Some(what) => Err(format!("{} needs a function of the spec, which an expression outside of it cannot have", what)),
                None => Ok(t),
            };
        }
    }
    let first = diags.items.iter().find(|d| d.severity == crate::diag::Severity::Error);
    Err(first.map_or("not an expression".to_string(), |d| d.message.clone()))
}

/// The effects whose operations `e` calls (sorted). Adds the calls to `used`, and those in guards
/// of `match` arms, which are not allowed, to `bad`.
fn performed(e: &TExpr, used: &mut HashMap<(usize, usize), Span>, bad: &mut Vec<Span>) -> Vec<usize> {
    fn walk(e: &TExpr, in_guard: bool, used: &mut HashMap<(usize, usize), Span>, bad: &mut Vec<Span>, out: &mut Vec<usize>) {
        if let TExprKind::Call(Callee::Op { effect, op }, _) = &e.kind {
            let at = used.entry((*effect, *op)).or_insert(e.span);
            if e.span.lo < at.lo {
                *at = e.span;
            }
            if in_guard {
                bad.push(e.span);
            }
            if !out.contains(effect) {
                out.push(*effect);
            }
        }
        if let TExprKind::Match(s, arms) = &e.kind {
            walk(s, in_guard, used, bad, out);
            for a in arms {
                if let Some(g) = &a.guard {
                    walk(g, true, used, bad, out);
                }
                walk(&a.body, in_guard, used, bad, out);
            }
            return;
        }
        for k in e.children() {
            walk(k, in_guard, used, bad, out);
        }
    }
    let mut out = Vec::new();
    walk(e, false, used, bad, &mut out);
    out.sort();
    out
}

/// Where operations cannot be called: the error and its note
pub(super) const NO_OPS_IN_TEST: (&str, &str) = ("a test's expected value cannot call operations", "operations are called in rule actions and guards");
pub(super) const NO_OPS_IN_MISSING: (&str, &str) = ("a `#[missing]` value cannot call operations", "a repair computes it without running effects");
pub(super) const NO_OPS_IN_FUN: (&str, &str) =
    ("a function cannot call operations", "the value of a function depends only on its arguments, so that handlers, repairs and tests can call it too; call the operation in the rule's action or guard, and pass its result to the function");
pub(super) const NO_OPS_IN_TOKEN: (&str, &str) =
    ("the value of a token cannot call operations", "the lexer can be ahead of the parser; call the operation in the rule's action or guard");
pub(super) const NO_OPS_IN_COMP: (&str, &str) =
    ("a list comprehension cannot call operations", "bind the result with `let` before the list if it is the same for all elements");
const NO_OPS_IN_HANDLER: (&str, &str) =
    ("a handler cannot call operations", "its clauses compute an operation's result and the new state from the arguments and the state");
