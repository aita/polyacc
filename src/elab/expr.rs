//! Type checking of action expressions (bidirectional checking against expected types, combined with unification-based inference).

use super::exhaust;
use super::texpr::*;
use super::types::*;
use super::{check_tuple_size, EffectInfo, ExternInfo, FunInfo, Level};
use crate::ast::{Arm, BinOp, Expr, ExprKind, Pat, PatKind, Qual, UnOp};
use crate::diag::{Diagnostic, Diagnostics};
use crate::span::Span;

pub struct ExprChecker<'a> {
    pub types: &'a TypeTable,
    pub externs: &'a [ExternInfo],
    /// Signatures of the spec's `fn` declarations (their bodies may not be checked yet)
    pub funs: &'a [FunInfo],
    pub diags: &'a mut Diagnostics,
    u: &'a mut Unifier,
    deferred: &'a mut Vec<Deferred>,
    scopes: Vec<(String, Ty, VarRef)>,
    slot_names: Vec<(String, usize)>,
    /// Checking the body of a `fn` rather than a rule's action
    in_fun: bool,
    /// Checking the guard of a terminal, which sees only the terminal's value
    pub in_guard: bool,
    pub effects: &'a [EffectInfo],
    /// Set where operations cannot be called: the error and its note
    pub no_ops: Option<(&'static str, &'static str)>,
    /// In the value of a `test`, where fields of type `loc` may be left out
    pub in_test: bool,
    /// Where the `match`es around the expression being checked end
    matches: Vec<u32>,
}

/// A check that needs the final types, run once every action has been checked
/// (rule result types are inferred, so a scrutinee's type may not be known yet).
pub enum Deferred {
    /// Exhaustiveness and redundancy of a `match`
    Match {
        span: Span,
        scrut: Ty,
        pats: Vec<TPat>,
        /// Pattern span of each written arm
        arms: Vec<Span>,
        /// For each expanded arm: (index of the written arm, span of its pattern)
        origin: Vec<(usize, Span)>,
        /// For each expanded arm: whether it has a guard (and so may not match)
        guarded: Vec<bool>,
    },
    /// `==` / `!=` on a comparable type
    Compare { span: Span, ty: Ty, op: BinOp },
    /// The argument of `len`
    Length { span: Span, ty: Ty },
    /// The key type of a `map_*` call
    MapKey { span: Span, ty: Ty },
}

pub fn run_deferred(types: &TypeTable, u: &Unifier, diags: &mut Diagnostics, d: Deferred) {
    match d {
        Deferred::Match { span, scrut, pats, arms, origin, guarded } => {
            let st = u.zonk(&scrut);
            // Patterns of other types than the scrutinee's were reported already
            if st.has_var() || st.is_error() || !pats.iter().all(|p| exhaust::fits(types, &st, p)) {
                return;
            }
            let res = exhaust::analyze(types, &st, &pats, &guarded);
            if let Some(w) = res.missing {
                let mut d = Diagnostic::error(span, "this `match` is not exhaustive").note(format!("for example, `{}` is not matched", w));
                if guarded.iter().any(|&g| g) {
                    d = d.note("arms with an `if` guard are not counted, since their guard may be false");
                }
                diags.push(d);
            }
            for (ai, psp) in arms.iter().enumerate() {
                let mine: Vec<usize> = (0..origin.len()).filter(|&k| origin[k].0 == ai).collect();
                let dead: Vec<usize> = mine.iter().copied().filter(|k| res.redundant.contains(k)).collect();
                if !dead.is_empty() && dead.len() == mine.len() {
                    diags.warning(*psp, "this arm is unreachable");
                } else {
                    for k in dead {
                        if origin[k].1 != *psp {
                            diags.warning(origin[k].1, "this pattern is unreachable");
                        }
                    }
                }
            }
        }
        Deferred::Compare { span, ty, op } => {
            let zt = u.zonk(&ty);
            let ok = match &zt {
                Ty::Int | Ty::Float | Ty::Bool | Ty::String | Ty::Unit | Ty::Error | Ty::Var(_) => true,
                Ty::Named(id) => types.get(*id).is_enum(),
                _ => false,
            };
            if !ok {
                let msg = format!(
                    "`{}` cannot compare values of type `{}`; only int, float, bool, string and enum types can be compared",
                    if op == BinOp::Eq { "==" } else { "!=" },
                    types.show(&zt)
                );
                let d = Diagnostic::error(span, msg);
                diags.push(if zt == Ty::Loc { d.note("`same_start(l, m)` says whether two locations begin at the same place") } else { d });
            }
        }
        Deferred::Length { span, ty } => {
            let zt = u.zonk(&ty);
            if !matches!(zt, Ty::List(_) | Ty::String | Ty::Error | Ty::Var(_)) {
                diags.error(span, format!("`len` takes a list or a string, but this has type `{}`", types.show(&zt)));
            }
        }
        Deferred::MapKey { span, ty } => {
            let zt = u.zonk(&ty);
            if !is_map_key(types, &zt) {
                diags.push(
                    Diagnostic::error(span, format!("`{}` cannot be the key type of a `Map`", types.show(&zt)))
                        .note("keys are int, string, bool or enum values"),
                );
            }
        }
    }
}

/// Replace type variables in a checked action with their solutions. Reports the first
/// expression whose type is still unknown, unless `reported` is already set.
pub fn zonk_expr(u: &Unifier, types: &TypeTable, diags: &mut Diagnostics, e: &mut TExpr, reported: &mut bool) {
    e.ty = u.zonk(&e.ty);
    if e.ty.has_var() && !*reported {
        *reported = true;
        let msg = format!("cannot infer the type of this expression (`{}`)", types.show(&e.ty));
        diags.push(Diagnostic::error(e.span, msg).note("give it a type with `let`, e.g. `let v: List<int> = [] in v`"));
    }
    for k in e.children_mut() {
        zonk_expr(u, types, diags, k, reported);
    }
    let located = match &e.kind {
        TExprKind::Call(Callee::Builtin(Builtin::LocOf), args) => Some(("loc_of", &args[0])),
        TExprKind::Call(Callee::Builtin(Builtin::At), args) => Some(("at", &args[1])),
        _ => None,
    };
    if let Some((f, arg)) = located {
        let t = &arg.ty;
        let ok = match t {
            Ty::Named(id) => matches!(types.get(*id).kind, TypeKind::Variant(_)) && !types.get(*id).is_enum(),
            Ty::Error => true,
            _ => false,
        };
        if !ok && !*reported {
            let d = Diagnostic::error(arg.span, format!("`{}` takes a value of a variant type, not `{}`", f, types.show(t)))
                .note("constructors of variant types remember where they were built; enums, records and other values do not");
            diags.push(d);
        }
    }
}

/// A symbol on the rule's right-hand side: (binding name, type).
pub type Slots = [(Option<String>, Ty)];

impl<'a> ExprChecker<'a> {
    pub fn new(
        types: &'a TypeTable,
        externs: &'a [ExternInfo],
        funs: &'a [FunInfo],
        diags: &'a mut Diagnostics,
        u: &'a mut Unifier,
        deferred: &'a mut Vec<Deferred>,
    ) -> Self {
        ExprChecker { types, externs, funs, diags, u, deferred, scopes: vec![], slot_names: vec![], in_fun: false, in_guard: false, effects: &[], no_ops: None, in_test: false, matches: vec![] }
    }

    /// Check the body of a `fn` against its result type, with its parameters in scope.
    pub fn check_fun(&mut self, body: &Expr, ret: &Ty, params: &[(String, Ty)]) -> TExpr {
        self.scopes.clear();
        self.slot_names.clear();
        self.in_fun = true;
        for (n, ty) in params {
            self.scopes.push((n.clone(), ty.clone(), VarRef::Local(n.clone())));
        }
        self.check(body, ret)
    }

    /// Check a single action. Its types are resolved later, by `zonk_expr`.
    pub fn check_action(&mut self, e: &Expr, expected: &Ty, slots: &Slots) -> TExpr {
        self.scopes.clear();
        self.slot_names.clear();
        for (i, (name, ty)) in slots.iter().enumerate() {
            if let Some(n) = name {
                self.scopes.push((n.clone(), ty.clone(), VarRef::Slot(i)));
                self.slot_names.push((n.clone(), i));
            }
        }
        self.check(e, expected)
    }

    // ---------- Helpers ----------

    fn show(&self, t: &Ty) -> String {
        self.types.show(&self.u.zonk(t))
    }

    /// Unify `found` with `expected`, reporting on failure.
    fn expect(&mut self, span: Span, found: &Ty, expected: &Ty) {
        if self.u.unify(found, expected).is_err() {
            let msg = format!("type mismatch: expected `{}`, found `{}`", self.show(expected), self.show(found));
            self.diags.error(span, msg);
        }
    }

    /// An operand of an integer operator (`+`, `<`, `-e`, ...)
    fn int_operand(&mut self, e: &Expr, op: &str) -> TExpr {
        let t = self.u.fresh();
        let te = self.check(e, &t);
        if self.u.unify(&t, &Ty::Int).is_err() {
            let mut d = Diagnostic::error(e.span, format!("`{}` takes `int` operands, found `{}`", op, self.show(&t)));
            if matches!(op, "<" | "<=" | ">" | ">=") {
                d = d.note("only integers are ordered; other values are compared with `==` and `!=`");
            } else if op == "+" {
                d = d.note("strings and lists are joined with `++`");
            } else if matches!(op, "&" | "|" | "^") && self.u.resolve(&t) == Ty::Bool {
                d = d.note(format!("`{}` binds more loosely than comparisons, as in C: write `(a {} b) == c`", op, op));
            }
            self.diags.push(d);
        }
        te
    }

    fn mk(&self, kind: TExprKind, ty: Ty, span: Span) -> TExpr {
        TExpr { kind, ty, span }
    }

    fn err_expr(&self, span: Span) -> TExpr {
        TExpr { kind: TExprKind::Unit, ty: Ty::Error, span }
    }

    // ---------- Expressions ----------

    pub fn check(&mut self, e: &Expr, exp: &Ty) -> TExpr {
        let span = e.span;
        match &e.kind {
            ExprKind::Var(name) => {
                let found = self.scopes.iter().rev().find(|(n, _, _)| n == name).cloned();
                match found {
                    Some((_, ty, r)) => {
                        self.expect(span, &ty, exp);
                        self.mk(TExprKind::Var(r), ty, span)
                    }
                    None => {
                        let mut d = Diagnostic::error(span, format!("unbound variable `{}`", name));
                        if self.in_guard {
                            d = d.note("a guard sees only the value of its own terminal, if it is named, e.g. `n=IDENT if f(n)`");
                        } else if self.slot_names.is_empty() && !self.in_fun {
                            d = d.note("values of right-hand side symbols must be named, e.g. `x=expr`");
                        }
                        self.diags.push(d);
                        self.err_expr(span)
                    }
                }
            }
            ExprKind::Int(n) => self.lit(TExprKind::Int(*n), Ty::Int, span, exp),
            ExprKind::Float(f) => self.lit(TExprKind::Float(*f), Ty::Float, span, exp),
            ExprKind::Str(s) => self.lit(TExprKind::Str(s.clone()), Ty::String, span, exp),
            ExprKind::Unit => self.lit(TExprKind::Unit, Ty::Unit, span, exp),
            ExprKind::Bool(b) => self.lit(TExprKind::Bool(*b), Ty::Bool, span, exp),
            ExprKind::Ctor(name, args) => self.check_ctor(span, name, args, exp),
            ExprKind::CtorRecord(name, inits) => self.check_ctor_record(span, name, inits, exp),
            ExprKind::Field(inner, label) => {
                let t = self.u.fresh();
                let te = self.check(inner, &t);
                let rt = self.u.resolve(&t);
                let id = match rt {
                    Ty::Named(id) if self.types.record_fields(id).is_some() => Some(id),
                    Ty::Error => None,
                    Ty::Var(_) => {
                        let cands = self.types.records_with_field(&label.node);
                        match cands.len() {
                            1 => {
                                self.u.unify(&t, &Ty::Named(cands[0])).ok();
                                Some(cands[0])
                            }
                            0 => {
                                self.diags.error(label.span, format!("no record type has a field `{}`", label.node));
                                None
                            }
                            _ => {
                                self.diags.error(label.span, format!("ambiguous field `{}`: several record types have it", label.node));
                                None
                            }
                        }
                    }
                    other => {
                        let msg = format!("type `{}` is not a record, so it has no field `{}`", self.show(&other), label.node);
                        self.diags.error(label.span, msg);
                        None
                    }
                };
                let Some(id) = id else { return self.err_expr(span) };
                let fields = self.types.record_fields(id).unwrap();
                match fields.iter().position(|f| f.name == label.node) {
                    Some(i) => {
                        let fty = fields[i].ty.clone();
                        self.expect(span, &fty, exp);
                        self.mk(TExprKind::Field { expr: Box::new(te), ty: id, field: i }, fty, span)
                    }
                    None => {
                        let msg = format!("record type `{}` has no field `{}`", self.types.get(id).name, label.node);
                        self.diags.error(label.span, msg);
                        self.err_expr(span)
                    }
                }
            }
            ExprKind::Tuple(es) => {
                check_tuple_size(es.len(), span, self.diags);
                let tys: Vec<Ty> = match self.u.resolve(exp) {
                    Ty::Tuple(ts) if ts.len() == es.len() => ts,
                    _ => es.iter().map(|_| self.u.fresh()).collect(),
                };
                let tes: Vec<TExpr> = es.iter().zip(&tys).map(|(e, t)| self.check(e, t)).collect();
                let ty = Ty::Tuple(tys);
                self.expect(span, &ty, exp);
                self.mk(TExprKind::Tuple(tes), ty, span)
            }
            ExprKind::List(es) => {
                let a = self.u.fresh();
                let ty = Ty::list(a.clone());
                self.expect(span, &ty, exp);
                let tes = es.iter().map(|e| self.check(e, &a)).collect();
                self.mk(TExprKind::List(tes), ty, span)
            }
            ExprKind::Cons(h, t) => {
                let a = self.u.fresh();
                let ty = Ty::list(a.clone());
                self.expect(span, &ty, exp);
                let th = self.check(h, &a);
                let tt = self.check(t, &ty);
                self.mk(TExprKind::Cons(Box::new(th), Box::new(tt)), ty, span)
            }
            ExprKind::Comp(e, quals) => self.check_comp(span, e, quals, exp),
            ExprKind::Append(l, r) => {
                // `++` concatenates lists or strings; the left operand decides which.
                let t = self.u.fresh();
                if matches!(self.u.resolve(exp), Ty::String | Ty::List(_)) {
                    self.u.unify(&t, exp).ok();
                }
                let tl = self.check(l, &t);
                // If the left operand's type is not known yet, let the right one decide.
                let mut tr_early = None;
                if matches!(self.u.resolve(&t), Ty::Var(_)) {
                    tr_early = Some(self.check(r, &t));
                }
                if self.u.resolve(&t) == Ty::String {
                    let tr = match tr_early {
                        Some(tr) => tr,
                        None => self.check(r, &Ty::String),
                    };
                    self.expect(span, &Ty::String, exp);
                    let mut parts = Vec::new();
                    for x in [tl, tr] {
                        match x.kind {
                            TExprKind::Call(Callee::Builtin(Builtin::StringConcat), mut args) if x.span.lo >= span.lo && is_concat_list(&args) => {
                                let TExprKind::List(items) = args.remove(0).kind else { unreachable!() };
                                parts.extend(items);
                            }
                            _ => parts.push(x),
                        }
                    }
                    let list = self.mk(TExprKind::List(parts), Ty::list(Ty::String), span);
                    return self.mk(TExprKind::Call(Callee::Builtin(Builtin::StringConcat), vec![list]), Ty::String, span);
                }
                let a = self.u.fresh();
                let ty = Ty::list(a);
                if self.u.unify(&t, &ty).is_err() {
                    let msg = format!("`++` joins lists or strings, but this has type `{}`", self.show(&t));
                    self.diags.error(l.span, msg);
                    if tr_early.is_none() {
                        let t = self.u.fresh();
                        self.check(r, &t);
                    }
                    return self.err_expr(span);
                }
                let tr = match tr_early {
                    Some(tr) => tr,
                    None => self.check(r, &ty),
                };
                self.expect(span, &ty, exp);
                self.mk(TExprKind::Append(Box::new(tl), Box::new(tr)), ty, span)
            }
            ExprKind::Call(name, args, kwargs) => match Level::from_name(&name.node) {
                Some(level) if !self.funs.iter().any(|f| f.name == name.node) => self.check_report(span, level, args, kwargs, exp),
                _ => {
                    if let ("parse_int" | "parse_float", [(k, base)]) = (name.node.as_str(), &kwargs[..]) {
                        if k.node == "base" && args.len() == 1 {
                            return self.check_based(span, name.node.as_str(), &args[0], base, exp);
                        }
                    }
                    if let Some((k, _)) = kwargs.first() {
                        self.diags.error(k.span, match name.node.as_str() {
                            "parse_int" | "parse_float" => format!("`{}` takes one keyword argument, `base:`", name.node),
                            _ => format!("`{}` takes no keyword arguments", name.node),
                        });
                    }
                    self.check_call(span, name.node.as_str(), name.span, args, exp)
                }
            },
            // Those of a clause are gone (see `effects::clause_body`)
            ExprKind::Assign(x, _) => {
                self.diags.push(Diagnostic::error(span, format!("`{} := ...` cannot be used here", x.node)).note(
                    "it changes the state of a handler: it is a step of a clause of the handler, as in `| next() -> n := n + 1; n`, also in the branches of `if` and `match`, and has no value",
                ));
                self.err_expr(span)
            }
            ExprKind::Seq(first, rest) => {
                let a = self.check(first, &Ty::Unit);
                let b = self.check(rest, exp);
                let ty = b.ty.clone();
                self.mk(TExprKind::Let(TPat::Wild, Box::new(a), Box::new(b)), ty, span)
            }
            ExprKind::Let(p, ann, e1, e2) => {
                let t = match ann {
                    Some(te) => super::resolve_type(self.types, self.diags, te),
                    None => self.u.fresh(),
                };
                let te1 = self.check(e1, &t);
                let mut binds = Vec::new();
                let tp = self.check_pat(p, &t, &mut binds);
                if !tp.is_irrefutable() {
                    self.diags.error(p.span, "this pattern may not match; use `match` instead of `let`");
                }
                let depth = self.scopes.len();
                for (n, ty, _) in binds {
                    self.scopes.push((n.clone(), ty, VarRef::Local(n)));
                }
                let te2 = self.check(e2, exp);
                self.scopes.truncate(depth);
                let ty = te2.ty.clone();
                self.mk(TExprKind::Let(tp, Box::new(te1), Box::new(te2)), ty, span)
            }
            ExprKind::If(c, t, f) => {
                let tc = self.check(c, &Ty::Bool);
                let tt = self.check(t, exp);
                let tf = self.check(f, exp);
                self.mk(TExprKind::If(Box::new(tc), Box::new(tt), Box::new(tf)), exp.clone(), span)
            }
            ExprKind::Match(scrut, arms) => {
                let t = self.u.fresh();
                let ts = self.check(scrut, &t);
                let mut tarms = Vec::new();
                // For each expanded arm: (index of the written arm, span of its pattern)
                let mut origin: Vec<(usize, Span)> = Vec::new();
                let mut guarded = Vec::new();
                // A `match` in the last arm of another one, without parentheses, ends where the
                // other does, and may have taken arms meant for it
                let takes_arms = self.matches.last() == Some(&span.hi);
                self.matches.push(span.hi);
                for (ai, Arm { pat: p, guard, body }) in arms.iter().enumerate() {
                    let before = self.diags.items.len();
                    let mut binds = Vec::new();
                    let tps = self.check_or(p, &t, &mut binds);
                    if takes_arms && ai > 0 {
                        for mut d in self.diags.items.split_off(before) {
                            if d.message.starts_with("type mismatch") {
                                d = d.note("on one line, this arm belongs to the inner `match`, which takes every arm after it; start the arms on lines of their own, or put the inner `match` in parentheses");
                            }
                            self.diags.push(d);
                        }
                    }
                    let depth = self.scopes.len();
                    for (n, ty, _) in binds {
                        self.scopes.push((n.clone(), ty, VarRef::Local(n)));
                    }
                    let tg = guard.as_ref().map(|g| self.check(g, &Ty::Bool));
                    let tb = self.check(body, exp);
                    self.scopes.truncate(depth);
                    for (tp, sp) in tps {
                        tarms.push(TArm { written: ai, pat: tp, guard: tg.clone(), body: tb.clone() });
                        origin.push((ai, sp));
                        guarded.push(tg.is_some());
                    }
                }
                self.matches.pop();
                let pats: Vec<TPat> = tarms.iter().map(|a| a.pat.clone()).collect();
                let arm_spans = arms.iter().map(|a| a.pat.span).collect();
                self.deferred.push(Deferred::Match { span, scrut: t.clone(), pats, arms: arm_spans, origin, guarded });
                self.mk(TExprKind::Match(Box::new(ts), tarms), exp.clone(), span)
            }
            ExprKind::Binary(op, l, r) => match op {
                BinOp::And | BinOp::Or => {
                    let tl = self.check(l, &Ty::Bool);
                    let tr = self.check(r, &Ty::Bool);
                    self.expect(span, &Ty::Bool, exp);
                    self.mk(TExprKind::Binary(*op, Box::new(tl), Box::new(tr)), Ty::Bool, span)
                }
                BinOp::Eq | BinOp::Ne => {
                    let t = self.u.fresh();
                    let tl = self.check(l, &t);
                    let tr = self.check(r, &t);
                    self.deferred.push(Deferred::Compare { span, ty: t.clone(), op: *op });
                    self.expect(span, &Ty::Bool, exp);
                    self.mk(TExprKind::Binary(*op, Box::new(tl), Box::new(tr)), Ty::Bool, span)
                }
                _ => {
                    let tl = self.int_operand(l, op.spelling());
                    let tr = self.int_operand(r, op.spelling());
                    let ty = if op.is_order() { Ty::Bool } else { Ty::Int };
                    self.expect(span, &ty, exp);
                    self.mk(TExprKind::Binary(*op, Box::new(tl), Box::new(tr)), ty, span)
                }
            },
            ExprKind::Unary(op, inner) => {
                let ti = self.int_operand(inner, if *op == UnOp::Neg { "-" } else { "~" });
                self.expect(span, &Ty::Int, exp);
                self.mk(TExprKind::Unary(*op, Box::new(ti)), Ty::Int, span)
            }
            ExprKind::Not(inner) => {
                let ti = self.check(inner, &Ty::Bool);
                self.expect(span, &Ty::Bool, exp);
                self.mk(TExprKind::Not(Box::new(ti)), Ty::Bool, span)
            }
            ExprKind::Fail(msg, at) => {
                let tm = self.check(msg, &Ty::String);
                let ta = match at {
                    Some(l) => self.check(l, &Ty::Loc),
                    None => self.mk(TExprKind::Loc(None), Ty::Loc, span),
                };
                self.mk(TExprKind::Fail(Box::new(tm), Box::new(ta)), exp.clone(), span)
            }
            ExprKind::Update(base, inits) => self.check_update(span, base, inits, exp),
            ExprKind::Loc(_) if self.in_fun => {
                self.diags.push(
                    Diagnostic::error(span, "`$loc` is only available in rule actions")
                        .note("pass the location to the function as a parameter of type `loc`"),
                );
                self.err_expr(span)
            }
            ExprKind::Loc(None) => self.lit(TExprKind::Loc(None), Ty::Loc, span, exp),
            ExprKind::Loc(Some(x)) => match self.slot_names.iter().find(|(n, _)| *n == x.node) {
                Some(&(_, i)) => self.lit(TExprKind::Loc(Some(i)), Ty::Loc, span, exp),
                None => {
                    self.diags.error(x.span, format!("`{}` is not a right-hand side symbol of this rule", x.node));
                    self.err_expr(span)
                }
            },
        }
    }

    fn lit(&mut self, kind: TExprKind, ty: Ty, span: Span, exp: &Ty) -> TExpr {
        self.expect(span, &ty, exp);
        self.mk(kind, ty, span)
    }

    /// `[e | p <- xs, cond, let q = a]`
    fn check_comp(&mut self, span: Span, e: &Expr, quals: &[Qual], exp: &Ty) -> TExpr {
        let elem = self.u.fresh();
        let ty = Ty::list(elem.clone());
        self.expect(span, &ty, exp);
        let no_ops = self.no_ops;
        self.no_ops = no_ops.or(Some(super::effects::NO_OPS_IN_COMP));
        let depth = self.scopes.len();
        let mut out = Vec::new();
        for q in quals {
            let (p, t, q) = match q {
                Qual::Cond(c) => {
                    let c = self.check(c, &Ty::Bool);
                    out.push(TQual::Cond(c));
                    continue;
                }
                Qual::Gen(p, xs) => {
                    let t = self.u.fresh();
                    let xs = self.check(xs, &Ty::list(t.clone()));
                    (p, t, TQual::Gen(vec![], xs))
                }
                Qual::Let(p, ann, a) => {
                    let t = match ann {
                        Some(te) => super::resolve_type(self.types, self.diags, te),
                        None => self.u.fresh(),
                    };
                    let a = self.check(a, &t);
                    (p, t, TQual::Let(TPat::Wild, a))
                }
            };
            let mut binds = Vec::new();
            match q {
                TQual::Gen(_, xs) => {
                    let pats = self.check_or(p, &t, &mut binds);
                    out.push(TQual::Gen(pats.into_iter().map(|(p, _)| p).collect(), xs));
                }
                TQual::Let(_, a) => {
                    let tp = self.check_pat(p, &t, &mut binds);
                    if !tp.is_irrefutable() {
                        self.diags.error(p.span, "this pattern may not match; use `<-` with a list of one element instead of `let`");
                    }
                    out.push(TQual::Let(tp, a));
                }
                TQual::Cond(_) => unreachable!(),
            }
            for (n, ty, _) in binds {
                self.scopes.push((n.clone(), ty, VarRef::Local(n)));
            }
        }
        let te = self.check(e, &elem);
        self.scopes.truncate(depth);
        self.no_ops = no_ops;
        self.mk(TExprKind::Comp(Box::new(te), out), ty, span)
    }

    /// `C(e1, ..., en)`
    fn check_ctor(&mut self, span: Span, name: &crate::ast::Name, args: &[Expr], exp: &Ty) -> TExpr {
        let n = name.node.as_str();
        let want = |this: &mut Self, k: usize| -> bool {
            if args.len() == k {
                return true;
            }
            this.diags.error(span, format!("constructor `{}` expects {} argument(s), but {} were given", n, k, args.len()));
            for a in args {
                let t = this.u.fresh();
                this.check(a, &t);
            }
            false
        };
        match n {
            "None" => {
                if !want(self, 0) {
                    return self.err_expr(span);
                }
                let a = self.u.fresh();
                return self.lit(TExprKind::None, Ty::option(a), span, exp);
            }
            "Some" => {
                if !want(self, 1) {
                    return self.err_expr(span);
                }
                let a = self.u.fresh();
                let ty = Ty::option(a.clone());
                self.expect(span, &ty, exp);
                let ta = self.check(&args[0], &a);
                return self.mk(TExprKind::Some(Box::new(ta)), ty, span);
            }
            _ => {}
        }
        if let Some(&tid) = self.types.record_ctors.get(n) {
            let fields = self.types.record_fields(tid).unwrap().to_vec();
            if !want(self, fields.len()) {
                return self.err_expr(span);
            }
            let ty = Ty::Named(tid);
            self.expect(span, &ty, exp);
            let tes = args.iter().zip(&fields).map(|(a, f)| self.check(a, &f.ty)).collect();
            return self.mk(TExprKind::Record { ty: tid, fields: tes }, ty, span);
        }
        let Some(&(tid, idx)) = self.types.ctors.get(n) else {
            self.diags.error(name.span, format!("unknown constructor `{}`", n));
            for a in args {
                let t = self.u.fresh();
                self.check(a, &t);
            }
            return self.err_expr(span);
        };
        let ty = Ty::Named(tid);
        self.expect(span, &ty, exp);
        let tys = self.types.ctor(tid, idx).payload.tys();
        if !want(self, tys.len()) {
            return self.err_expr(span);
        }
        let targs = args.iter().zip(&tys).map(|(a, t)| self.check(a, t)).collect();
        self.mk(TExprKind::Ctor { ty: tid, ctor: idx, args: targs }, ty, span)
    }

    /// `C { f: e, ... }`
    fn check_ctor_record(&mut self, span: Span, name: &crate::ast::Name, inits: &[(crate::ast::Name, Expr)], exp: &Ty) -> TExpr {
        let n = name.node.as_str();
        let fail = |this: &mut Self| {
            for (_, e) in inits {
                let t = this.u.fresh();
                this.check(e, &t);
            }
            this.err_expr(span)
        };
        if let Some(&tid) = self.types.record_ctors.get(n) {
            let ty = Ty::Named(tid);
            self.expect(span, &ty, exp);
            let fields = self.types.record_fields(tid).unwrap().to_vec();
            return match self.record_inits(span, &fields, inits, n) {
                Some(fs) => self.mk(TExprKind::Record { ty: tid, fields: fs }, ty, span),
                None => self.err_expr(span),
            };
        }
        let Some(&(tid, idx)) = self.types.ctors.get(n) else {
            if BUILTIN_CTORS.contains(&n) {
                self.diags.error(name.span, format!("constructor `{}` has no named fields", n));
            } else {
                self.diags.error(name.span, format!("unknown constructor `{}`", n));
            }
            return fail(self);
        };
        let ty = Ty::Named(tid);
        self.expect(span, &ty, exp);
        match self.types.ctor(tid, idx).payload.clone() {
            Payload::Record(fs) => match self.record_inits(span, &fs, inits, n) {
                Some(args) => self.mk(TExprKind::Ctor { ty: tid, ctor: idx, args }, ty, span),
                None => self.err_expr(span),
            },
            Payload::None => {
                self.diags.error(span, format!("constructor `{}` has no named fields; write just `{}`", n, n));
                fail(self)
            }
            Payload::Tuple(ts) => {
                let example: Vec<String> = (0..ts.len()).map(|i| ((b'a' + (i % 26) as u8) as char).to_string()).collect();
                self.diags.error(span, format!("constructor `{}` has no named fields; pass its arguments positionally, `{}({})`", n, n, example.join(", ")));
                fail(self)
            }
        }
    }

    /// `{ r with f: e, ... }`: checked as `let tmp = r in T { f: e, g: tmp.g, ... }`, where `tmp`
    /// is a name that none of the new values mentions (so none of them can see it).
    fn check_update(&mut self, span: Span, base: &Expr, inits: &[(crate::ast::Name, Expr)], exp: &Ty) -> TExpr {
        let t = self.u.fresh();
        let tb = self.check(base, &t);
        // The type of the record: from the operand, else from the expected type, else from a field name
        if matches!(self.u.resolve(&t), Ty::Var(_)) {
            if let Ty::Named(id) = self.u.resolve(exp) {
                if self.types.record_fields(id).is_some() {
                    self.u.unify(&t, &Ty::Named(id)).ok();
                }
            }
        }
        if matches!(self.u.resolve(&t), Ty::Var(_)) {
            if let [id] = self.types.records_with_field(&inits[0].0.node)[..] {
                self.u.unify(&t, &Ty::Named(id)).ok();
            }
        }
        let fail = |this: &mut Self| {
            for (_, e) in inits {
                let t = this.u.fresh();
                this.check(e, &t);
            }
            this.err_expr(span)
        };
        let id = match self.u.resolve(&t) {
            Ty::Named(id) if self.types.record_fields(id).is_some() => id,
            Ty::Error => return fail(self),
            Ty::Var(_) => {
                self.diags.push(
                    Diagnostic::error(base.span, "cannot tell which record type this update is for")
                        .note("give the record a type with `let`, e.g. `let r: T = ... in { r with f: e }`"),
                );
                return fail(self);
            }
            other => {
                let msg = format!("`{{ e with ... }}` updates a record, but this has type `{}`", self.show(&other));
                let mut d = Diagnostic::error(base.span, msg);
                if matches!(other, Ty::Named(_)) {
                    d = d.note("only the record types declared as `type T = { ... }` can be updated");
                }
                self.diags.push(d);
                return fail(self);
            }
        };
        let ty = Ty::Named(id);
        self.expect(span, &ty, exp);
        let fields = self.types.record_fields(id).unwrap().to_vec();
        let mut new: Vec<Option<TExpr>> = vec![None; fields.len()];
        let mut ok = true;
        for (label, e) in inits {
            match fields.iter().position(|f| f.name == label.node) {
                Some(i) => {
                    if new[i].is_some() {
                        self.diags.error(label.span, format!("field `{}` is given more than once", label.node));
                        ok = false;
                    }
                    let fty = fields[i].ty.clone();
                    new[i] = Some(self.check(e, &fty));
                }
                None => {
                    self.diags.error(label.span, format!("record type `{}` has no field `{}`", self.types.get(id).name, label.node));
                    let t = self.u.fresh();
                    self.check(e, &t);
                    ok = false;
                }
            }
        }
        if !ok {
            return self.err_expr(span);
        }
        let mut k = 1;
        let tmp = loop {
            let cand = if k == 1 { "upd".to_string() } else { format!("upd{}", k) };
            if !inits.iter().any(|(_, e)| uses_var(e, &cand)) {
                break cand;
            }
            k += 1;
        };
        let vals: Vec<TExpr> = new
            .into_iter()
            .zip(&fields)
            .enumerate()
            .map(|(i, (v, f))| {
                v.unwrap_or_else(|| {
                    let var = self.mk(TExprKind::Var(VarRef::Local(tmp.clone())), ty.clone(), span);
                    self.mk(TExprKind::Field { expr: Box::new(var), ty: id, field: i }, f.ty.clone(), span)
                })
            })
            .collect();
        let rec = self.mk(TExprKind::Record { ty: id, fields: vals }, ty.clone(), span);
        self.mk(TExprKind::Let(TPat::Var(tmp), Box::new(tb), Box::new(rec)), ty, span)
    }

    /// Check `{ l: e, ... }` with fields sorted into declaration order.
    fn record_inits(&mut self, span: Span, fields: &[Field], inits: &[(crate::ast::Name, Expr)], what: &str) -> Option<Vec<TExpr>> {
        let mut out: Vec<Option<TExpr>> = vec![None; fields.len()];
        let mut ok = true;
        for (label, e) in inits {
            match fields.iter().position(|f| f.name == label.node) {
                Some(i) => {
                    if out[i].is_some() {
                        self.diags.error(label.span, format!("field `{}` is given more than once", label.node));
                        ok = false;
                    }
                    let fty = fields[i].ty.clone();
                    out[i] = Some(self.check(e, &fty));
                }
                None => {
                    self.diags.error(label.span, format!("`{}` has no field `{}`", what, label.node));
                    let t = self.u.fresh();
                    self.check(e, &t);
                    ok = false;
                }
            }
        }
        if self.in_test {
            for (f, o) in fields.iter().zip(&mut out).filter(|(f, o)| f.ty == Ty::Loc && o.is_none()) {
                *o = Some(self.mk(TExprKind::Loc(None), f.ty.clone(), span));
            }
        }
        let missing: Vec<&str> = fields.iter().zip(&out).filter(|(_, o)| o.is_none()).map(|(f, _)| f.name.as_str()).collect();
        if !missing.is_empty() {
            self.diags.error(span, format!("missing field(s) for `{}`: {}", what, missing.join(", ")));
            ok = false;
        }
        if ok {
            Some(out.into_iter().map(|o| o.unwrap()).collect())
        } else {
            None
        }
    }

    /// `error(d, msg, loc: l)`, `warning(...)`, `none(...)`: `d` is optional, and so is `loc:`
    /// (by default `$loc`, in a function the location it was called with).
    fn check_report(&mut self, span: Span, level: Level, args: &[Expr], kwargs: &[(crate::ast::Name, Expr)], exp: &Ty) -> TExpr {
        let op = level.name();
        let diag_ty = self.types.by_name.get(super::types::DIAGNOSTIC_TYPE).copied().filter(|&d| self.types.get(d).builtin);
        if !self.in_fun {
            let mut d = Diagnostic::error(span, format!("`{}(...)` reports a diagnostic, which only a `#[check]` function (or a function it calls) may do", op));
            if level == Level::Error && args.len() == 1 && kwargs.is_empty() {
                d = d.note("to stop with an error in an action, write `fail(message)`");
            }
            self.diags.push(d);
        }
        let opt = |d: Option<super::types::TypeId>| Ty::option(d.map_or(Ty::Unit, Ty::Named));
        let (diag, msg) = match args {
            [m] => (self.mk(TExprKind::None, opt(diag_ty), span), self.check(m, &Ty::String)),
            [d, m] => {
                let td = match diag_ty {
                    Some(t) => self.check(d, &Ty::Named(t)),
                    None => {
                        let d0 = Diagnostic::error(d.span, "the spec declares no diagnostics")
                            .note("declare one with `diagnostic(CODE) Name(T, ...)`, or report just a message");
                        self.diags.push(d0);
                        let t = self.u.fresh();
                        self.check(d, &t)
                    }
                };
                let sp = td.span;
                (self.mk(TExprKind::Some(Box::new(td)), opt(diag_ty), sp), self.check(m, &Ty::String))
            }
            _ => {
                let d = Diagnostic::error(span, format!("`{}` takes a message, or a diagnostic and a message, and `loc:`", op))
                    .note(format!("as in `{}(DuplicateCase(v), \"duplicate case value\", loc: loc_of(c))`", op));
                self.diags.push(d);
                return self.err_expr(span);
            }
        };
        let mut loc = None;
        for (k, e) in kwargs {
            if k.node != "loc" {
                self.diags.error(k.span, format!("unknown keyword argument `{}` (`{}` takes `loc:`)", k.node, op));
            } else if loc.is_some() {
                self.diags.error(k.span, "`loc:` is given twice");
            } else {
                loc = Some(self.check(e, &Ty::Loc));
            }
        }
        let loc = loc.unwrap_or_else(|| self.mk(TExprKind::Loc(None), Ty::Loc, span));
        self.expect(span, &Ty::Unit, exp);
        self.mk(TExprKind::Call(Callee::Report(level), vec![diag, msg, loc]), Ty::Unit, span)
    }

    /// `parse_int(s, base: n)`, `parse_float(s, base: 16)`
    fn check_based(&mut self, span: Span, name: &str, s: &Expr, base: &Expr, exp: &Ty) -> TExpr {
        let ts = self.check(s, &Ty::String);
        let tb = self.check(base, &Ty::Int);
        if name == "parse_int" {
            if matches!(tb.kind, TExprKind::Int(n) if !(2..=36).contains(&n)) {
                self.diags.error(base.span, "the base of `parse_int` is from 2 to 36");
            }
            self.expect(span, &Ty::Int, exp);
            return self.mk(TExprKind::Call(Callee::Builtin(Builtin::IntOfBase), vec![ts, tb]), Ty::Int, span);
        }
        let b = match tb.kind {
            TExprKind::Int(10) => Builtin::FloatOfString,
            _ => Builtin::FloatOfHex,
        };
        if !matches!(tb.kind, TExprKind::Int(10 | 16)) {
            self.diags.error(base.span, "the base of `parse_float` is `10` or `16`, written as a number");
        }
        self.expect(span, &Ty::Float, exp);
        self.mk(TExprKind::Call(Callee::Builtin(b), vec![ts]), Ty::Float, span)
    }

    /// The built-in functions that take several numbers or types of arguments
    fn check_overloaded(&mut self, span: Span, name: &str, args: &[Expr], exp: &Ty) -> Option<TExpr> {
        let call = |b: Builtin, args: Vec<TExpr>| TExprKind::Call(Callee::Builtin(b), args);
        Some(match (name, args) {
            ("len", [x]) => {
                let t = self.u.fresh();
                let tx = self.check(x, &t);
                self.deferred.push(Deferred::Length { span: x.span, ty: t });
                self.expect(span, &Ty::Int, exp);
                self.mk(call(Builtin::ListLength, vec![tx]), Ty::Int, span)
            }
            ("contains", [xs, x]) => {
                let t = self.u.fresh();
                let txs = self.check(xs, &t);
                let elem = match self.u.resolve(&t) {
                    Ty::String => Ty::String,
                    _ => {
                        let elem = self.u.fresh();
                        if self.u.unify(&t, &Ty::list(elem.clone())).is_err() {
                            self.diags.error(xs.span, format!("`contains` looks into a list or a string, but this has type `{}`", self.show(&t)));
                        }
                        self.deferred.push(Deferred::Compare { span, ty: elem.clone(), op: BinOp::Eq });
                        elem
                    }
                };
                let tx = self.check(x, &elem);
                self.expect(span, &Ty::Bool, exp);
                self.mk(call(Builtin::Contains, vec![txs, tx]), Ty::Bool, span)
            }
            // Up to the end: `let s = a in slice(s, b, len(s))`
            ("slice", [s, from]) => {
                let (ts, from) = (self.check(s, &Ty::String), self.check(from, &Ty::Int));
                self.expect(span, &Ty::String, exp);
                let var = |this: &Self| this.mk(TExprKind::Var(VarRef::Local("$s".into())), Ty::String, span);
                let len = self.mk(call(Builtin::ListLength, vec![var(self)]), Ty::Int, span);
                let slice = self.mk(call(Builtin::Slice, vec![var(self), from, len]), Ty::String, span);
                self.mk(TExprKind::Let(TPat::Var("$s".into()), Box::new(ts), Box::new(slice)), Ty::String, span)
            }
            ("remove", [s, x]) => {
                let args = vec![self.check(s, &Ty::String), self.check(x, &Ty::String), self.mk(TExprKind::Str(String::new()), Ty::String, span)];
                self.expect(span, &Ty::String, exp);
                self.mk(call(Builtin::Replace, args), Ty::String, span)
            }
            _ => return None,
        })
    }

    fn check_call(&mut self, span: Span, name: &str, name_span: Span, args: &[Expr], exp: &Ty) -> TExpr {
        if let Some(e) = self.check_overloaded(span, name, args, exp) {
            return e;
        }
        let (callee, params, ret) = if let Some(b) = Builtin::from_name(name) {
            let (p, r) = b.signature(self.u);
            if let Some(Ty::Map(k, _)) = p.first().or(Some(&r)) {
                self.deferred.push(Deferred::MapKey { span, ty: (**k).clone() });
            }
            (Callee::Builtin(b), p, r)
        } else if let Some(i) = self.externs.iter().position(|x| x.name == name) {
            let x = &self.externs[i];
            (Callee::Extern(i), x.params.clone(), x.ret.clone())
        } else if let Some(i) = self.funs.iter().position(|f| f.name == name) {
            let f = &self.funs[i];
            (Callee::Fun(i), f.params.iter().map(|(_, t)| t.clone()).collect(), f.ret.clone())
        } else if let Some((effect, op)) = self.effects.iter().enumerate().find_map(|(i, e)| e.ops.iter().position(|o| o.name == name).map(|k| (i, k))) {
            if let Some((msg, note)) = self.no_ops {
                self.diags.push(Diagnostic::error(name_span, msg).label(self.effects[effect].ops[op].span, format!("`{}` is an operation of effect `{}`", name, self.effects[effect].name)).note(note));
            }
            let o = &self.effects[effect].ops[op];
            (Callee::Op { effect, op }, o.params.clone(), o.ret.clone())
        } else {
            let is_var = self.scopes.iter().any(|(n, _, _)| n == name);
            let mut d = Diagnostic::error(name_span, format!("unknown function `{}`", name));
            let op = match name {
                "int_add" => Some("+"),
                "int_sub" => Some("-"),
                "int_mul" => Some("*"),
                "int_div" => Some("/"),
                "int_rem" => Some("%"),
                "int_and" => Some("&"),
                "int_or" => Some("|"),
                "int_xor" => Some("^"),
                "int_shl" => Some("<<"),
                "int_shr" => Some(">>"),
                "int_lt" => Some("<"),
                "int_le" => Some("<="),
                _ => None,
            };
            if is_var {
                d = d.note(format!("`{}` is a variable, not a function; constructors must be capitalized", name));
            } else if let Some(op) = op {
                d = d.note(format!("integers have operators: write `a {} b`", op));
            } else {
                d = d.note("declare it with `fn name(x: T) -> R = ...` or `extern name(T) -> R`");
            }
            self.diags.push(d);
            for a in args {
                let t = self.u.fresh();
                self.check(a, &t);
            }
            return self.err_expr(span);
        };
        if params.len() != args.len() {
            let what = if matches!(callee, Callee::Op { .. }) { "operation" } else { "function" };
            let slice = callee == Callee::Builtin(Builtin::Slice);
            let want = if slice { "2 or 3".to_string() } else { params.len().to_string() };
            let mut d = Diagnostic::error(span, format!("{} `{}` expects {} argument(s), but {} were given", what, name, want, args.len()));
            if matches!(callee, Callee::Builtin(Builtin::IntOfString | Builtin::FloatOfString)) && args.len() == 2 {
                d = d.note(format!("the base of the number is a keyword argument: `{}(s, base: 16)`", name));
            }
            self.diags.push(d);
            return self.err_expr(span);
        }
        let targs = args.iter().zip(&params).map(|(a, p)| self.check(a, p)).collect();
        self.expect(span, &ret, exp);
        self.mk(TExprKind::Call(callee, targs), ret, span)
    }

    // ---------- Patterns ----------

    /// Report if an or-pattern alternative binds different variables (or types) than the first one.
    fn same_binds(&mut self, span: Span, first: &[(String, Ty, Span)], other: &[(String, Ty, Span)]) {
        let mut a: Vec<&str> = first.iter().map(|b| b.0.as_str()).collect();
        let mut b: Vec<&str> = other.iter().map(|b| b.0.as_str()).collect();
        a.sort();
        b.sort();
        if a != b {
            let missing: Vec<&str> = a.iter().filter(|x| !b.contains(x)).chain(b.iter().filter(|x| !a.contains(x))).copied().collect();
            self.diags.push(
                Diagnostic::error(span, "the alternatives of this or-pattern bind different variables")
                    .note(format!("`{}` is not bound in every alternative", missing.join("`, `"))),
            );
            return;
        }
        for (n, t, sp) in other {
            let (_, t0, _) = first.iter().find(|f| &f.0 == n).unwrap();
            if self.u.unify(t, t0).is_err() {
                let msg = format!("`{}` has type `{}` here but `{}` in the first alternative", n, self.show(t), self.show(t0));
                self.diags.error(*sp, msg);
            }
        }
    }

    /// The alternatives of a pattern without `|`, each with its place, and the variables of all
    fn check_or(&mut self, p: &Pat, t: &Ty, binds: &mut Vec<(String, Ty, Span)>) -> Vec<(TPat, Span)> {
        let alts = if count_or(p) > MAX_ALTERNATIVES {
            self.diags.error(p.span, format!("this pattern stands for more than {} patterns without `|`", MAX_ALTERNATIVES));
            vec![Pat { kind: PatKind::Wild, span: p.span }]
        } else {
            expand_or(p)
        };
        let mut out = Vec::new();
        for (k, alt) in alts.iter().enumerate() {
            let mut own = Vec::new();
            let tp = self.check_pat(alt, t, &mut own);
            match k {
                0 => *binds = own,
                _ => self.same_binds(p.span, binds, &own),
            }
            out.push((tp, alt.span));
        }
        out
    }

    fn bind_var(&mut self, x: &str, ty: &Ty, span: Span, binds: &mut Vec<(String, Ty, Span)>) {
        if binds.iter().any(|(n, _, _)| n == x) {
            self.diags.error(span, format!("variable `{}` is bound more than once in this pattern", x));
        } else {
            binds.push((x.to_string(), ty.clone(), span));
        }
    }

    fn check_pat(&mut self, p: &Pat, ty: &Ty, binds: &mut Vec<(String, Ty, Span)>) -> TPat {
        let span = p.span;
        match &p.kind {
            PatKind::Wild => TPat::Wild,
            PatKind::Var(x) => {
                self.bind_var(x, ty, span, binds);
                TPat::Var(x.clone())
            }
            PatKind::As(x, inner) => {
                self.bind_var(&x.node, ty, x.span, binds);
                TPat::As(x.node.clone(), Box::new(self.check_pat(inner, ty, binds)))
            }
            PatKind::Or(_) => {
                self.diags.error(span, "or-patterns are only allowed in `match` arms");
                TPat::Wild
            }
            PatKind::Int(n) => {
                self.expect(span, &Ty::Int, ty);
                TPat::Int(*n)
            }
            PatKind::Str(s) => {
                self.expect(span, &Ty::String, ty);
                TPat::Str(s.clone())
            }
            PatKind::Unit => {
                self.expect(span, &Ty::Unit, ty);
                TPat::Unit
            }
            PatKind::Bool(b) => {
                self.expect(span, &Ty::Bool, ty);
                TPat::Bool(*b)
            }
            PatKind::Tuple(ps) => {
                let tys: Vec<Ty> = ps.iter().map(|_| self.u.fresh()).collect();
                self.expect(span, &Ty::Tuple(tys.clone()), ty);
                TPat::Tuple(ps.iter().zip(&tys).map(|(p, t)| self.check_pat(p, t, binds)).collect())
            }
            PatKind::List(ps) => {
                let a = self.u.fresh();
                self.expect(span, &Ty::list(a.clone()), ty);
                let mut out = TPat::Nil;
                for p in ps.iter().rev() {
                    let h = self.check_pat(p, &a, binds);
                    out = TPat::Cons(Box::new(h), Box::new(out));
                }
                out
            }
            PatKind::Cons(h, t) => {
                let a = self.u.fresh();
                let lt = Ty::list(a.clone());
                self.expect(span, &lt, ty);
                let th = self.check_pat(h, &a, binds);
                let tt = self.check_pat(t, &lt, binds);
                TPat::Cons(Box::new(th), Box::new(tt))
            }
            PatKind::Ctor(name, args) => {
                let n = name.node.as_str();
                let arity_err = |this: &mut Self, k: usize| {
                    let mut d = Diagnostic::error(span, format!("constructor `{}` expects {} argument(s), but the pattern has {}", n, k, args.len()));
                    if k > 0 {
                        d = d.note(format!("write `{}(..)` to ignore all of them", n));
                    }
                    this.diags.push(d);
                };
                match n {
                    "None" | "Some" => {
                        let (k, pty) = match n {
                            "None" => (0, Ty::option(self.u.fresh())),
                            _ => (1, Ty::option(self.u.fresh())),
                        };
                        self.expect(span, &pty, ty);
                        if args.len() != k {
                            arity_err(self, k);
                            return TPat::Wild;
                        }
                        return match n {
                            "None" => TPat::None,
                            _ => {
                                let Ty::Option(a) = pty else { unreachable!() };
                                TPat::Some(Box::new(self.check_pat(&args[0], &a, binds)))
                            }
                        };
                    }
                    _ => {}
                }
                if let Some(&tid) = self.types.record_ctors.get(n) {
                    self.expect(span, &Ty::Named(tid), ty);
                    let fields = self.types.record_fields(tid).unwrap().to_vec();
                    if args.len() != fields.len() {
                        arity_err(self, fields.len());
                        return TPat::Record { ty: tid, fields: vec![TPat::Wild; fields.len()] };
                    }
                    let ps = args.iter().zip(&fields).map(|(p, f)| self.check_pat(p, &f.ty, binds)).collect();
                    return TPat::Record { ty: tid, fields: ps };
                }
                let Some(&(tid, idx)) = self.types.ctors.get(n) else {
                    self.diags.error(name.span, format!("unknown constructor `{}`", n));
                    return TPat::Wild;
                };
                self.expect(span, &Ty::Named(tid), ty);
                let tys = self.types.ctor(tid, idx).payload.tys();
                if args.len() != tys.len() {
                    arity_err(self, tys.len());
                    return TPat::Ctor { ty: tid, ctor: idx, args: vec![TPat::Wild; tys.len()] };
                }
                let ps = args.iter().zip(&tys).map(|(p, t)| self.check_pat(p, t, binds)).collect();
                TPat::Ctor { ty: tid, ctor: idx, args: ps }
            }
            PatKind::CtorRecord(name, fps, rest) => {
                let n = name.node.as_str();
                if let Some(&tid) = self.types.record_ctors.get(n) {
                    self.expect(span, &Ty::Named(tid), ty);
                    let fields = self.types.record_fields(tid).unwrap().to_vec();
                    let ps = self.field_pats(span, &fields, fps, *rest, n, binds);
                    return TPat::Record { ty: tid, fields: ps };
                }
                let builtin = match n {
                    "None" | "Some" => Some(Ty::option(self.u.fresh())),
                    _ => None,
                };
                if let Some(bt) = builtin {
                    self.expect(span, &bt, ty);
                    if !fps.is_empty() {
                        self.diags.error(span, format!("constructor `{}` has no named fields", n));
                    }
                    return match n {
                        "None" => TPat::None,
                        _ => TPat::Some(Box::new(TPat::Wild)),
                    };
                }
                let Some(&(tid, idx)) = self.types.ctors.get(n) else {
                    self.diags.error(name.span, format!("unknown constructor `{}`", n));
                    return TPat::Wild;
                };
                self.expect(span, &Ty::Named(tid), ty);
                let payload = self.types.ctor(tid, idx).payload.clone();
                let args = match &payload {
                    Payload::Record(fs) => self.field_pats(span, fs, fps, *rest, n, binds),
                    _ if fps.is_empty() => vec![TPat::Wild; payload.arity()],
                    _ => {
                        self.diags.error(span, format!("constructor `{}` has no named fields", n));
                        vec![TPat::Wild; payload.arity()]
                    }
                };
                TPat::Ctor { ty: tid, ctor: idx, args }
            }
        }
    }

    fn field_pats(
        &mut self,
        span: Span,
        fields: &[Field],
        fps: &[(crate::ast::Name, Pat)],
        rest: bool,
        what: &str,
        binds: &mut Vec<(String, Ty, Span)>,
    ) -> Vec<TPat> {
        let mut out = vec![TPat::Wild; fields.len()];
        let mut seen = vec![false; fields.len()];
        for (label, p) in fps {
            match fields.iter().position(|f| f.name == label.node) {
                Some(i) => {
                    if seen[i] {
                        self.diags.error(label.span, format!("field `{}` appears more than once", label.node));
                    }
                    seen[i] = true;
                    let fty = fields[i].ty.clone();
                    out[i] = self.check_pat(p, &fty, binds);
                }
                None => self.diags.error(label.span, format!("`{}` has no field `{}`", what, label.node)),
            }
        }
        if !rest {
            let missing: Vec<&str> = fields.iter().zip(&seen).filter(|(_, s)| !**s).map(|(f, _)| f.name.as_str()).collect();
            if !missing.is_empty() {
                self.diags.push(
                    Diagnostic::error(span, format!("pattern does not mention field(s) of `{}`: {}", what, missing.join(", ")))
                        .note("add `..` to ignore the remaining fields"),
                );
            }
        }
        out
    }
}

/// Whether variable `x` is mentioned in the expression (an approximation that ignores shadowing).
/// The expressions directly in `e`
pub fn children(e: &Expr) -> Vec<&Expr> {
    use ExprKind as K;
    match &e.kind {
        K::Var(_) | K::Loc(_) | K::Int(_) | K::Float(_) | K::Str(_) | K::Bool(_) | K::Unit => vec![],
        K::CtorRecord(_, fs) => fs.iter().map(|(_, e)| e).collect(),
        K::Update(r, fs) => std::iter::once(&**r).chain(fs.iter().map(|(_, e)| e)).collect(),
        K::Assign(_, e) | K::Field(e, _) | K::Not(e) | K::Unary(_, e) => vec![e],
        K::Fail(m, l) => std::iter::once(&**m).chain(l.as_deref()).collect(),
        K::Call(_, es, kw) => es.iter().chain(kw.iter().map(|(_, e)| e)).collect(),
        K::Ctor(_, es) | K::Tuple(es) | K::List(es) => es.iter().collect(),
        K::Seq(a, b) | K::Cons(a, b) | K::Append(a, b) | K::Binary(_, a, b) | K::Let(_, _, a, b) => vec![a, b],
        K::If(a, b, c) => vec![a, b, c],
        K::Comp(e, quals) => quals.iter().map(Qual::expr).chain([&**e]).collect(),
        K::Match(s, arms) => std::iter::once(&**s).chain(arms.iter().flat_map(|a| a.guard.iter().chain([&a.body]))).collect(),
    }
}

pub fn uses_var(e: &Expr, x: &str) -> bool {
    match &e.kind {
        ExprKind::Var(v) => v == x,
        ExprKind::Loc(Some(n)) => n.node == x,
        _ => children(e).into_iter().any(|e| uses_var(e, x)),
    }
}

fn is_concat_list(args: &[TExpr]) -> bool {
    matches!(args, [TExpr { kind: TExprKind::List(_), .. }])
}

/// A pattern of more alternatives than this (`(1 | 2, 1 | 2)` has four) is an error
const MAX_ALTERNATIVES: usize = 1000;

/// How many alternatives `expand_or` gives
pub fn count_or(p: &Pat) -> usize {
    let product = |ps: &mut dyn Iterator<Item = &Pat>| ps.map(count_or).fold(1, usize::saturating_mul);
    match &p.kind {
        PatKind::Or(ps) => ps.iter().map(count_or).fold(0, usize::saturating_add),
        PatKind::Ctor(_, ps) | PatKind::Tuple(ps) | PatKind::List(ps) => product(&mut ps.iter()),
        PatKind::CtorRecord(_, fs, _) => product(&mut fs.iter().map(|(_, p)| p)),
        PatKind::Cons(h, t) => count_or(h).saturating_mul(count_or(t)),
        PatKind::As(_, p) => count_or(p),
        _ => 1,
    }
}

/// Expand or-patterns into a list of alternatives without `|` (cartesian product for nested ones).
/// The alternatives of a top-level or-pattern keep their own spans.
pub fn expand_or(p: &Pat) -> Vec<Pat> {
    fn product(parts: Vec<Vec<Pat>>) -> Vec<Vec<Pat>> {
        let mut out: Vec<Vec<Pat>> = vec![vec![]];
        for alts in parts {
            let mut next = Vec::new();
            for prefix in &out {
                for a in &alts {
                    let mut v = prefix.clone();
                    v.push(a.clone());
                    next.push(v);
                }
            }
            out = next;
        }
        out
    }
    let span = p.span;
    let mk = |kind| Pat { kind, span };
    match &p.kind {
        PatKind::Or(ps) => ps.iter().flat_map(expand_or).collect(),
        PatKind::Ctor(n, args) => product(args.iter().map(expand_or).collect()).into_iter().map(|a| mk(PatKind::Ctor(n.clone(), a))).collect(),
        PatKind::CtorRecord(n, fps, rest) => {
            let names: Vec<_> = fps.iter().map(|(f, _)| f.clone()).collect();
            product(fps.iter().map(|(_, p)| expand_or(p)).collect())
                .into_iter()
                .map(|a| mk(PatKind::CtorRecord(n.clone(), names.iter().cloned().zip(a).collect(), *rest)))
                .collect()
        }
        PatKind::Tuple(ps) => product(ps.iter().map(expand_or).collect()).into_iter().map(|a| mk(PatKind::Tuple(a))).collect(),
        PatKind::List(ps) => product(ps.iter().map(expand_or).collect()).into_iter().map(|a| mk(PatKind::List(a))).collect(),
        PatKind::Cons(h, t) => product(vec![expand_or(h), expand_or(t)])
            .into_iter()
            .map(|mut v| {
                let t = v.pop().unwrap();
                let h = v.pop().unwrap();
                mk(PatKind::Cons(Box::new(h), Box::new(t)))
            })
            .collect(),
        PatKind::As(x, inner) => expand_or(inner).into_iter().map(|q| mk(PatKind::As(x.clone(), Box::new(q)))).collect(),
        _ => vec![p.clone()],
    }
}
