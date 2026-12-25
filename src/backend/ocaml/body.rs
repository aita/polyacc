//! Functions and actions in OCaml, from the lowered code: `emit::nest` decides what goes into an
//! expression, and the matches keep their patterns; this prints them.
//!
//! OCaml says nothing about the order in which operands are evaluated (it is from right to left), so
//! an expression has one effect at most, and everything else that has one gets a `let`.
//!
//! Several record types can have a field of the same name, `loc` for one. OCaml finds out which is
//! meant if it knows the type that is expected, or that of the record. Here `known` says that it
//! does; where it does not, the type is written.

use super::host::Host;
use super::types::{Cx, Kind};
use super::{comment, ml_float, ml_int, ml_str, KEYWORDS};
use crate::emit::{locals, logic, nest, Conditional, Def, EffectsInExpr, NestPolicy, Place, Plan};
use crate::elab::Level;
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::HashSet;

/// `int64`: Pact's `int` is `int64`, else OCaml's `int`, whose operations can fail
pub const fn policy(int64: bool) -> NestPolicy {
    NestPolicy {
        effects: EffectsInExpr::One,
        int: if int64 { IntModel::Wrap64 } else { IntModel::Checked63 },
        statement: |_| false,
        conditional: Conditional::Any,
        native: true,
        switch: |_| false,
        open_enums: false,
        max_depth: 16,
    }
}

/// Names that the functions use for themselves, or from the standard library and the runtime
const LOCALS: &[&str] = &["s_", "v_", "l_", "loc_", "x_", "r_", "not", "ignore", "raise", "lnot", "string_of_int"];

/// An expression or pattern, and how tightly it binds, so that parentheses are only where they are
/// needed
#[derive(Clone, Debug)]
struct E {
    s: String,
    p: u8,
}

/// `let`, `match`, `try`: as far to the right as possible
const LET: u8 = 0;
const SEQ: u8 = 1;
const IF: u8 = 2;
const OR: u8 = 3;
const AND: u8 = 4;
const COMPARE: u8 = 5;
const CAT: u8 = 6;
const CONS: u8 = 7;
const PRODUCT: u8 = 8;
const APPLY: u8 = 9;
const ATOM: u8 = 10;

fn e(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p }
}

impl E {
    /// As an operand of something that binds as tightly as `p`
    fn at(&self, p: u8) -> String {
        if self.p >= p { self.s.clone() } else { format!("({})", self.s) }
    }
}

/// The code of a block: an expression of one or more lines
struct Lines {
    all: Vec<String>,
    p: u8,
    /// It ends with the arms of a `match`, which would take those that follow
    open: bool,
}

impl Lines {
    fn one(x: E) -> Lines {
        Lines { all: vec![x.s], p: x.p, open: false }
    }

    fn is_unit(&self) -> bool {
        self.all.len() == 1 && self.all[0] == "()"
    }

    /// In parentheses, or between `begin` and `end`
    fn closed(self) -> Lines {
        let all = match self.all.len() {
            1 => vec![format!("({})", self.all[0])],
            _ => [vec!["begin".to_string()], indent(self.all), vec!["end".into()]].concat(),
        };
        Lines { all, p: ATOM, open: false }
    }

    /// With text before the first line and after the last one
    fn between(mut self, before: &str, after: &str) -> Vec<String> {
        self.all[0].insert_str(0, before);
        self.all.last_mut().expect("a line").push_str(after);
        self.all
    }
}

fn indent(lines: Vec<String>) -> Vec<String> {
    lines.into_iter().map(|l| format!("  {}", l)).collect()
}

/// `head` and what follows it, on one line if that is short
fn after(head: String, x: Lines, tail: &str) -> Vec<String> {
    if x.all.len() == 1 && head.len() + x.all[0].len() < 110 {
        return x.between(&format!("{} ", head), tail);
    }
    [vec![head], indent(x.between("", tail))].concat()
}

/// The parameters of a `fn` besides its own
struct Shape {
    loc: bool,
    externs: bool,
    reports: bool,
}

fn shape(x: &Cx, f: &Fun) -> Shape {
    Shape { loc: f.flags.uses_loc.holds(x.policy.int), externs: !f.flags.externs.is_empty(), reports: f.flags.reports }
}

/// What a function that code calls is named
fn fn_name(x: &Cx, id: FunId) -> String {
    let f = x.p.code.fun(id);
    match f.kind {
        FunKind::Clause { .. } => format!("ty_op_{}", f.name),
        FunKind::Init { handler } => format!("ty_init_{}", x.p.names.state[handler]),
        _ => format!("ty_fn_{}", x.p.code.fun_name(id)),
    }
}

/// Whether code calls the function by its name: it is a `fn`, the value of a token, a clause or an initial
/// state of a handler
fn is_called(f: &Fun) -> bool {
    f.is_function() || matches!(f.kind, FunKind::Clause { .. } | FunKind::Init { .. })
}

/// The call of a function
pub fn call(x: &Cx, f: FunId, args: &[String], loc: impl Fn() -> String, externs: &str) -> String {
    let s = shape(x, x.p.code.fun(f));
    let mut all = vec![];
    all.extend(s.loc.then(loc));
    all.extend(s.externs.then(|| externs.to_string()));
    all.extend(s.reports.then(|| "r_".to_string()));
    all.extend(args.iter().cloned());
    if all.is_empty() {
        all.push("()".into());
    }
    format!("{} {}", fn_name(x, f), all.join(" "))
}

/// The functions of each function that calls others in a circle, and before them those that they call
fn groups(x: &Cx) -> Vec<Vec<usize>> {
    let funs = &x.p.code.funs;
    let calls: Vec<Vec<usize>> = funs.iter().map(|f| {
        let mut c = Calls(vec![]);
        f.body.visit(&mut c);
        c.0
    }).collect();
    let mut callers = vec![vec![]; funs.len()];
    calls.iter().enumerate().for_each(|(f, gs)| gs.iter().for_each(|g| callers[*g].push(f)));
    // Each function after those it calls, but for circles
    fn visit(next: &[Vec<usize>], from: usize, seen: &mut [bool], out: &mut Vec<usize>) {
        if std::mem::replace(&mut seen[from], true) {
            return;
        }
        let mut todo = vec![(from, 0)];
        while let Some((f, k)) = todo.last_mut() {
            match next[*f].get(*k) {
                Some(&g) => {
                    *k += 1;
                    if !std::mem::replace(&mut seen[g], true) {
                        todo.push((g, 0));
                    }
                }
                None => {
                    out.push(*f);
                    todo.pop();
                }
            }
        }
    }
    let (mut seen, mut order) = (vec![false; funs.len()], vec![]);
    (0..funs.len()).filter(|f| is_called(&funs[*f])).for_each(|f| visit(&calls, f, &mut seen, &mut order));
    let mut seen: Vec<bool> = funs.iter().map(|f| !is_called(f)).collect();
    let mut out = vec![];
    for f in order.into_iter().rev() {
        let mut group = vec![];
        visit(&callers, f, &mut seen, &mut group);
        if !group.is_empty() {
            group.sort_unstable();
            out.push(group);
        }
    }
    out.reverse();
    out
}

struct Calls(Vec<usize>);

impl Visit for Calls {
    fn stmt(&mut self, s: &Stmt) {
        if let Some(Op::Call { fun, .. }) = s.op() {
            self.0.push(fun.index());
        }
    }
}

/// The `fn` declarations of the spec, `ty_fn_<name>`. They take the location where their errors are,
/// the externs and the collector of the reports before their own parameters, those of them that they
/// need. So do the clauses and initial states of the handlers
pub fn functions(x: &Cx, out: &mut String) {
    for group in groups(x) {
        for (k, &id) in group.iter().enumerate() {
            let f = &x.p.code.funs[id];
            let s = shape(x, f);
            let mut b = Body::new(x, f, group.iter().copied().filter(|g| *g != id).collect());
            let mut ps = vec![];
            ps.extend(s.loc.then(|| "(loc_ : loc)".to_string()));
            ps.extend(s.externs.then(|| "(x_ : externs)".to_string()));
            ps.extend(s.reports.then(|| format!("(r_ : {} ty_reporter)", x.diag())));
            ps.extend(f.params.iter().map(|p| format!("({} : {})", b.names[p.var.index()], x.ml(f.vars[p.var.index()].ty))));
            if ps.is_empty() {
                ps.push("()".into());
            }
            let mut calls = Calls(vec![]);
            f.body.visit(&mut calls);
            let word = match k {
                0 if f.loops || group.len() > 1 || calls.0.contains(&id) => "let rec",
                0 => "let",
                _ => "and",
            };
            *out += &format!("{} {} {} : {} =\n", word, fn_name(x, FunId(id as u32)), ps.join(" "), x.ml(f.ret));
            let lines = b.block(&f.body, To::Value).all;
            indent(lines).into_iter().for_each(|l| *out += &format!("{}\n", l));
            *out += "\n";
        }
    }
}

/// The function of an action, by its name in the generated code, which it adds to `out` if the runtime
/// has none for it. `n`: the length of the right-hand side
pub fn action(x: &Cx, name: &str, f: &Fun, n: usize, out: &mut String) -> String {
    match (&f.body.stmts[..], &f.body.end) {
        ([], End::Yield(xs)) => match xs[..] {
            [] | [Atom::Lit(Lit::Unit)] => return "ty_m_unit".into(),
            [Atom::Lit(Lit::None(_))] => return "ty_m_none".into(),
            [Atom::Lit(Lit::Nil(_))] => return "ty_m_empty".into(),
            _ => {}
        },
        ([Stmt::Let { op: Op::Some(of), .. }], _) if n == 1 && f.params.first().is_some_and(|p| p.source == ParamSource::Rhs(0) && of.var() == Some(p.var)) => {
            return "ty_m_some".into();
        }
        _ => {}
    }
    let mut b = Body::new(x, f, vec![]);
    b.symbols = n;
    let mut lines = vec![];
    for p in &f.params {
        if let ParamSource::Rhs(j) = p.source {
            lines.push(format!("let {} : {} = Obj.obj {} in", b.names[p.var.index()], x.ml(f.vars[p.var.index()].ty), b.symbol(j, "v")));
        }
    }
    let value = b.block(&f.body, To::Value);
    lines.extend(value.between("Obj.repr (", &format!(" : {})", x.ml(f.ret))));
    *out += &format!("(* {} *)\nlet {} : ty_action = fun v_ l_ s_ loc_ x_ ->\n{}\n\n", comment(&f.name), name, indent(lines).join("\n"));
    name.into()
}

/// `ty_guard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx, out: &mut String) {
    let mut arms = String::new();
    for (h, t) in x.p.g.terminals.iter().enumerate() {
        let Some((_, k)) = t.guarded else { continue };
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f, vec![]);
        let mut lines: Vec<String> =
            f.params.iter().map(|p| format!("let {} : {} = Obj.obj v_ in", b.names[p.var.index()], x.ml(f.vars[p.var.index()].ty))).collect();
        lines.extend(b.block(&f.body, To::Value).all);
        *out += &format!("(* {} *)\nlet ty_g{} (v_ : Obj.t) (loc_ : loc) (x_ : ty_cx) : bool =\n{}\n\n", comment(&f.name), k, indent(lines).join("\n"));
        arms += &format!("  | {} -> ty_g{} v loc x\n", h, k);
    }
    *out += &format!("let ty_guard (kind : int) (v : Obj.t) (loc : loc) (x : ty_cx) : bool =\n  match kind with\n{}  | _ -> false\n\n", arms);
}

/// What the end of a block does with its values
#[derive(Clone, Copy)]
enum To<'a> {
    /// They are the value of the expression
    Value,
    /// They are the message and location of a report: the variable of its level, and the diagnostic
    Record(&'a str, Option<&'a Atom>),
}

struct Body<'a> {
    x: &'a Cx<'a>,
    f: &'a Fun,
    plan: Plan<'a>,
    /// Of the variables; empty for those that are printed in place
    names: Vec<String>,
    /// Functions that may come after this one, so that the types of their parameters are not known yet
    others: Vec<usize>,
    /// The length of the right-hand side, for an action
    symbols: usize,
    /// The number of reports so far
    reports: usize,
    /// Variables of patterns that are locations of the host's type
    host_locs: RefCell<HashSet<VarId>>,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun, others: Vec<usize>) -> Body<'a> {
        let plan = nest(&x.p.code, f, &x.policy);
        let legal = |s: &str| {
            let s = super::ident_ok(&super::snake_case(s)).to_ascii_lowercase();
            if ["ty_", "_", "level_"].iter().any(|p| s.starts_with(p)) { format!("u{}", s) } else { s }
        };
        let taken = |s: &str| KEYWORDS.contains(&s) || LOCALS.contains(&s);
        let names = locals(f, &plan, &legal, &taken);
        Body { x, f, plan, names, others, symbols: 0, reports: 0, host_locs: Default::default() }
    }

    /// The externs: `x_` is them, but in actions and guards of a spec with effects they are in it
    fn externs(&self) -> &'static str {
        if self.x.p.c.has_effects() && !is_called(self.f) { "x_.cx_externs" } else { "x_" }
    }

    /// The value (`v`) or the location (`l`) of a symbol of the right-hand side: those of the last one are
    /// arguments, the others are on the stack
    fn symbol(&self, j: usize, what: &str) -> String {
        match self.symbols - 1 - j {
            0 => format!("{}_", what),
            n => format!("s_{}.ty_{}", ".ty_b".repeat(n - 1), what),
        }
    }

    fn ty(&self, v: VarId) -> TyId {
        self.f.vars[v.index()].ty
    }

    fn is_scalar(&self, t: TyId) -> bool {
        self.x.p.facts[t.index()].scalar
    }

    // ---------------- Blocks ----------------

    fn block(&mut self, b: &Block, to: To) -> Lines {
        let mut out: Vec<String> = vec![];
        // Whether the last line is a statement with a `;` at its end
        let mut unit = false;
        let mut p = None;
        for s in &b.stmts {
            let (new, q) = self.stmt(s);
            if let Some(l) = new.last() {
                unit = l.ends_with(';');
                p = Some(if p.is_none() { q } else { q.min(SEQ) });
            }
            out.extend(new);
        }
        let end = self.end(&b.end, to);
        let Some(mut p) = p else { return end };
        if unit && end.is_unit() {
            out.last_mut().expect("a statement").pop();
        } else {
            out.extend(end.all);
            p = p.min(SEQ).min(end.p);
        }
        Lines { all: out, p, open: end.open }
    }

    /// The lines before what follows the statement, which end with `in` or `;`, and how tightly it binds
    fn stmt(&mut self, s: &Stmt) -> (Vec<String>, u8) {
        let lines = match s {
            Stmt::Let { var, op } => {
                if self.plan.place(*var) == Place::InPlace {
                    return (vec![], LET);
                }
                let t = self.ty(*var);
                let name = &self.names[var.index()];
                if self.is_scalar(t) || self.infers(op) {
                    vec![format!("let {} = {} in", name, self.op(op, true).s)]
                } else {
                    vec![format!("let {} : {} = {} in", name, self.x.ml(t), self.op(op, true).s)]
                }
            }
            Stmt::Do(op) => {
                if !self.plan.has_effect(op) {
                    return (vec![], LET);
                }
                let unit = match op {
                    Op::Call { fun, .. } => self.x.types().is_unit(self.x.p.code.fun(*fun).ret),
                    Op::Extern { ext, .. } => self.x.types().is_unit(self.x.p.code.externs[*ext].ret),
                    _ => false,
                };
                let s = self.op(op, false);
                return (vec![if unit { format!("{};", s.s) } else { format!("ignore {};", s.at(ATOM)) }], APPLY);
            }
            Stmt::Unpack { pat, of } => {
                let on = std::slice::from_ref(of);
                let inside = self.by_kind(on, &[std::slice::from_ref(pat)]);
                let of_ = self.scrutinee(of, inside[0]).s;
                // OCaml reads the pattern before the value
                match self.atom_ty(of) {
                    Some(t) if has_record(pat) && !inside[0] => vec![format!("let ({} : {}) = {} in", self.pat(pat, false).at(CONS), self.x.ml(t), of_)],
                    _ => vec![format!("let {} = {} in", self.pat(pat, inside[0]).at(APPLY), of_)],
                }
            }
            Stmt::Join { vars, end } => {
                let Some(v) = vars.first() else {
                    let x = self.end(end, To::Value);
                    let x = if x.p < IF { x.closed() } else { x };
                    return (x.between("", ";"), IF);
                };
                if self.plan.place(*v) == Place::InPlace {
                    return (vec![], LET);
                }
                let t = self.ty(*v);
                let name = match self.is_scalar(t) {
                    true => format!("let {} =", self.names[v.index()]),
                    false => format!("let {} : {} =", self.names[v.index()], self.x.ml(t)),
                };
                let x = if self.plan.is_expression(*v) { Lines::one(self.conditional(end, true)) } else { self.end(end, To::Value) };
                match x.all.len() {
                    1 => after(name, x, " in"),
                    _ => [vec![name], indent(x.all), vec!["in".into()]].concat(),
                }
            }
            Stmt::Report { level, diagnostic, detail } => {
                let l = format!("Level.{}", super::camel_case(level.name()));
                if diagnostic.is_none() && *level != Level::None {
                    // Only a diagnostic can be set to another level
                    let detail = self.block(detail, To::Record(&l, None));
                    let detail = if detail.p < IF { detail.closed() } else { detail };
                    return (detail.between("", ";"), IF);
                }
                self.reports += 1;
                let name = if self.reports == 1 { "level_".to_string() } else { format!("level_{}", self.reports) };
                let d = self.optional(diagnostic.as_ref());
                let detail = self.block(detail, To::Record(&name, diagnostic.as_ref()));
                let head = format!("let {} = ty_report_level r_ {} {} in", name, l, d);
                let test = format!("if {} <> Level.None then ", name);
                let detail = if detail.p <= IF { detail.closed() } else { detail };
                [vec![head], detail.between(&test, ";")].concat()
            }
            Stmt::SetState { handler, value } => {
                let states = &self.x.p.names.state;
                let with = if states.len() > 1 { "x_.cx_states with " } else { "" };
                return (vec![format!("x_.cx_states <- {{ {}{} = {} }};", with, states[*handler], self.atom(value, true).at(OR))], IF);
            }
        };
        (lines, LET)
    }

    /// The diagnostic of a report
    fn optional(&self, d: Option<&Atom>) -> String {
        d.map_or("None".into(), |d| format!("(Some {})", self.atom(d, false).at(ATOM)))
    }

    fn end(&mut self, x: &End, to: To) -> Lines {
        match x {
            End::Yield(xs) => Lines::one(match (to, &xs[..]) {
                (To::Value, []) => e("()", ATOM),
                (To::Value, xs) => self.atom(&xs[0], true),
                (To::Record(level, d), xs) => {
                    let d = self.optional(d);
                    e(format!("ty_report_add r_ {} {} {} {}", level, d, self.atom(&xs[0], true).at(ATOM), self.atom(&xs[1], true).at(ATOM)), APPLY)
                }
            }),
            End::Again(xs) => {
                let new = |i: usize| match xs.iter().find(|(j, _)| *j == i) {
                    Some((_, a)) => self.atom(a, true).at(ATOM),
                    None => self.names[self.f.params[i].var.index()].clone(),
                };
                let args: Vec<String> = (0..self.f.params.len()).map(new).collect();
                let this = self.x.p.code.funs.iter().position(|f| std::ptr::eq(f, self.f)).expect("a function of the code");
                Lines::one(e(call(self.x, FunId(this as u32), &args, || "loc_".into(), "x_"), APPLY))
            }
            End::Fail { message, at } => {
                Lines::one(e(format!("raise (Ty_error ({}, {}))", self.atom(message, true).at(OR), self.atom(at, true).at(OR)), APPLY))
            }
            End::If { .. } if self.plan.is_logic(x) => Lines::one(self.conditional(x, true)),
            End::If { cond, then, else_ } => {
                let cond = Lines::one(self.atom(cond, true));
                let (then, else_) = (self.block(then, to), self.block(else_, to));
                branch(cond, then, else_)
            }
            End::Match(m) if m.on.is_empty() => {
                // Only guards decide
                let (last, tested) = m.arms.split_last().expect("an arm");
                let tested: Vec<(Lines, Lines)> =
                    tested.iter().map(|a| (self.block(a.guard.as_ref().expect("a guard"), To::Value), self.block(&a.body, to))).collect();
                let last = self.block(&last.body, to);
                tested.into_iter().rev().fold(last, |other, (guard, body)| branch(guard, body, other))
            }
            End::Match(m) => self.match_(m, to),
        }
    }

    fn match_(&mut self, m: &Match, to: To) -> Lines {
        // No `int` is a literal beyond its 63 bits
        let fits = |ps: &&Vec<Pat>| self.x.int64 || !ps.iter().any(is_wide);
        let arms: Vec<(&Arm, Vec<&Vec<Pat>>)> = m.arms.iter().map(|a| (a, a.alts.iter().filter(fits).collect())).filter(|(_, alts): &(_, Vec<_>)| !alts.is_empty()).collect();
        let alts: Vec<&[Pat]> = arms.iter().flat_map(|(_, alts)| alts.iter().map(|ps| &ps[..])).collect();
        let inside = self.by_kind(&m.on, &alts);
        let on: Vec<String> = m.on.iter().zip(&inside).map(|(a, k)| self.scrutinee(a, *k)).map(|x| if m.on.len() == 1 { x.s } else { x.at(OR) }).collect();
        let mut out = vec![format!("match {} with", on.join(", "))];
        let n = arms.len();
        for (k, (arm, alts)) in arms.into_iter().enumerate() {
            let alts: Vec<String> = alts
                .iter()
                .map(|ps| ps.iter().zip(&inside).map(|(p, k)| self.pat(p, *k)).map(|x| if m.on.len() == 1 && x.p == LET && alts.len() == 1 { x.s } else { x.at(CONS) }).collect::<Vec<_>>().join(", "))
                .collect();
            let mut head: Vec<String> = vec![String::new()];
            for a in alts {
                let line = head.last_mut().expect("a line");
                if line.is_empty() || line.len() + a.len() < 100 {
                    *line += &format!("{}| {}", if line.is_empty() { "" } else { " " }, a);
                } else {
                    head.push(format!("| {}", a));
                }
            }
            if let Some(g) = &arm.guard {
                let g = self.block(g, To::Value);
                let g = if g.open { g.closed() } else { g };
                if g.all.len() == 1 {
                    head.last_mut().expect("a line").push_str(&format!(" when {}", g.all[0]));
                } else {
                    head.push("  when".into());
                    head.extend(indent(indent(g.all)));
                }
            }
            let body = self.block(&arm.body, to);
            let body = if body.open && k + 1 < n { body.closed() } else { body };
            let last = head.pop().expect("a line");
            out.extend(head);
            out.extend(after(format!("{} ->", last), body, ""));
        }
        Lines { all: out, p: LET, open: true }
    }

    // ---------------- Expressions ----------------

    /// Whether OCaml finds the type of the value without an annotation: it is only made of parts of
    /// values that it knows
    fn infers(&self, op: &Op) -> bool {
        match op {
            Op::Ctor { .. } | Op::Record { .. } => false,
            Op::Call { .. } | Op::Extern { .. } | Op::Field { .. } => true,
            op => op.atoms().into_iter().all(|a| self.infers_atom(a)),
        }
    }

    fn infers_atom(&self, a: &Atom) -> bool {
        match a {
            Atom::Lit(Lit::None(_) | Lit::Nil(_) | Lit::MapEmpty(_)) => false,
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace && !self.is_scalar(self.ty(*v)) => match self.plan.def(*v) {
                Def::Op(op) => self.infers(op),
                _ => false,
            },
            _ => true,
        }
    }

    fn atom_ty(&self, a: &Atom) -> Option<TyId> {
        match a {
            Atom::Var(v) => Some(self.ty(*v)),
            Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) => Some(*t),
            _ => None,
        }
    }

    /// A value whose parts are read, so OCaml must know its type
    fn typed(&self, a: &Atom) -> E {
        match self.atom_ty(a) {
            Some(t) if !self.infers_atom(a) => e(format!("({} : {})", self.atom(a, true).s, self.x.ml(t)), ATOM),
            _ => self.atom(a, false),
        }
    }

    fn atoms(&self, xs: &[Atom], known: bool, p: u8) -> Vec<String> {
        xs.iter().map(|a| self.atom(a, known).at(p)).collect()
    }

    /// `known`: OCaml knows which type is expected here
    fn atom(&self, a: &Atom, known: bool) -> E {
        match a {
            Atom::Lit(l) => self.literal(l),
            Atom::Here => e("loc_", ATOM),
            Atom::RhsLoc(j) => e(self.symbol(*j, "l"), ATOM),
            Atom::Var(v) if self.host_locs.borrow().contains(v) => e(format!("ty_of_host {}", self.names[v.index()]), APPLY),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => e(&self.names[v.index()], ATOM),
            Atom::Var(v) => match self.plan.def(*v) {
                Def::Op(op) => self.op_of(op, known, self.ty(*v)),
                Def::Join(end) => self.conditional(end, known),
                Def::Param | Def::Part(..) => unreachable!("it has a name"),
            },
        }
    }

    /// A location as the host has it. One that comes from there stays as it is
    fn host_loc(&self, a: &Atom) -> E {
        if let Atom::Var(v) = a {
            if self.host_locs.borrow().contains(v) {
                return e(&self.names[v.index()], ATOM);
            }
            if self.plan.place(*v) == Place::InPlace {
                if let Def::Op(op) = self.plan.def(*v) {
                    if let Some(x) = self.host_loc_op(op) {
                        return x;
                    }
                }
            }
        }
        e(format!("ty_to_host {}", self.atom(a, true).at(ATOM)), APPLY)
    }

    /// The location that the operation reads from a value of the host's, as it is there
    fn host_loc_op(&self, op: &Op) -> Option<E> {
        let (of, field) = match op {
            Op::Prim(Prim::LocOf, xs) => {
                let Type::Named(d) = self.x.types().get(self.atom_ty(&xs[0])?) else { return None };
                (&xs[0], &self.x.hosts.get(*d)?.node.as_ref()?.1)
            }
            Op::Field { of, ty, field } if self.x.hosts.get(*ty).is_some() && *self.x.types().get(self.x.types().fields(*ty)[*field].ty) == Type::Loc => {
                (of, &self.x.p.names.types[*ty].record.fields[*field])
            }
            _ => return None,
        };
        Some(e(format!("{}.{}", self.typed(of).at(ATOM), field), ATOM))
    }

    /// The values of the fields of a constructor or record of type `ty`
    fn field_values(&self, ty: usize, fs: &[Field], xs: &[Atom], p: u8) -> Vec<String> {
        let host = self.x.hosts.get(ty).is_some();
        let value = |(f, a): (&Field, &Atom)| if host && *self.x.types().get(f.ty) == Type::Loc { self.host_loc(a) } else { self.atom(a, true) };
        fs.iter().zip(xs).map(|x| value(x).at(p)).collect()
    }

    fn literal(&self, l: &Lit) -> E {
        match l {
            Lit::Int(n) => e(ml_int(*n, self.x.int64), ATOM),
            Lit::Float(f) => e(ml_float(*f), ATOM),
            Lit::Bool(b) => e(b.to_string(), ATOM),
            Lit::Str(s) => e(ml_str(s), ATOM),
            Lit::Unit => e("()", ATOM),
            Lit::Enum { ty, ctor } => e(self.x.ctor(*ty, *ctor), ATOM),
            Lit::None(_) => e("None", ATOM),
            Lit::Nil(_) => e("[]", ATOM),
            Lit::MapEmpty(_) => e("Pmap.empty", ATOM),
        }
    }

    fn conditional(&self, x: &End, known: bool) -> E {
        if let Some(l) = logic(x) {
            let (left, right) = (self.atom(l.left, true), self.conditional(l.right, true));
            let left = if l.not { not(left) } else { left };
            let (sign, p) = if l.or { ("||", OR) } else { ("&&", AND) };
            return e(format!("{} {} {}", left.at(p + 1), sign, right.at(p)), p);
        }
        match x {
            End::Yield(xs) => self.atom(&xs[0], known),
            End::If { cond, then, else_ } => {
                let (c, a, b) = (self.atom(cond, true), self.conditional(&then.end, known), self.conditional(&else_.end, known));
                e(format!("if {} then {} else {}", c.at(OR), a.at(OR), b.at(IF)), IF)
            }
            _ => unreachable!("not an expression"),
        }
    }

    fn op_of(&self, op: &Op, known: bool, ty: TyId) -> E {
        match op {
            Op::Ctor { .. } | Op::Record { .. } if !known => e(format!("({} : {})", self.op(op, true).s, self.x.ml(ty)), ATOM),
            op => self.op(op, known),
        }
    }

    fn op(&self, op: &Op, known: bool) -> E {
        let x = self.x;
        // A function applied to these
        let apply = |f: &str, xs: &[Atom], known: bool| e(format!("{} {}", f, self.atoms(xs, known, ATOM).join(" ")), APPLY);
        let fields = |names: &[String], xs: Vec<String>| {
            let all: Vec<String> = names.iter().zip(xs).map(|(f, v)| if *f == v { v } else { format!("{} = {}", f, v) }).collect();
            all.join("; ")
        };
        if let Some(l) = self.host_loc_op(op) {
            return e(format!("ty_of_host {}", l.at(ATOM)), APPLY);
        }
        match op {
            Op::Prim(p, xs) => self.prim(*p, xs),
            Op::Arith(a, xs, at) => {
                let name = match a {
                    Arith::Add => "add",
                    Arith::Sub => "sub",
                    Arith::Mul => "mul",
                    Arith::Neg => "neg",
                };
                match x.int64 {
                    true => apply(&format!("Int64.{}", name), xs, true),
                    false => e(format!("{} {}", apply(&format!("ty_int_{}", name), xs, true).s, self.atom(at, true).at(ATOM)), APPLY),
                }
            }
            Op::Wide(n, _) if x.int64 => e(ml_int(*n, true), ATOM),
            Op::Wide(_, at) => e(format!("ty_overflow {}", self.atom(at, true).at(ATOM)), APPLY),
            Op::Checked(c, xs, at) => {
                let f = match c {
                    Checked::Div => "ty_int_div",
                    Checked::Rem => "ty_int_rem",
                    Checked::Shl => "ty_int_shl",
                    Checked::Shr => "ty_int_shr",
                    Checked::ParseInt => "ty_int_of_string",
                    Checked::ParseFloat => "ty_float_of_string",
                    Checked::ParseIntBase => "ty_int_of_base",
                    Checked::ParseHexFloat => "ty_hex_float",
                    Checked::Unescape => "ty_unescape",
                };
                e(format!("{} {}", apply(f, xs, true).s, self.atom(at, true).at(ATOM)), APPLY)
            }
            Op::Ctor { ty, ctor, args, loc } => {
                let names = &x.p.names.types[*ty].ctors[*ctor];
                let def = &x.types().ctors(*ty)[*ctor];
                let kind = match &args[..] {
                    [] => names.name.clone(),
                    args if def.labeled => format!("{} {{ {} }}", names.name, fields(&names.fields, self.field_values(*ty, &def.fields, args, OR))),
                    [_] => format!("{} {}", names.name, self.field_values(*ty, &def.fields, args, ATOM)[0]),
                    args => format!("{} ({})", names.name, self.field_values(*ty, &def.fields, args, OR).join(", ")),
                };
                if let Some(h) = x.hosts.get(*ty) {
                    return match &h.node {
                        Some((k, l)) => e(format!("{{ {} = {}; {} = {} }}", k, kind, l, self.host_loc(loc.as_ref().expect("a location")).at(OR)), ATOM),
                        None => e(kind, if args.is_empty() { ATOM } else { APPLY }),
                    };
                }
                match loc {
                    Some(l) => e(format!("{{ kind = {}; loc = {} }}", kind, self.atom(l, true).at(OR)), ATOM),
                    // Its own field has the location
                    None => e(format!("ty_node_of_{} ({})", x.name(*ty), kind), APPLY),
                }
            }
            Op::Record { ty, fields: xs } => {
                let source = if x.kind(*ty) == Kind::SyntaxError && !x.p.c.locales.is_empty() { "; source = \"\"" } else { "" };
                e(format!("{{ {}{} }}", fields(&x.p.names.types[*ty].record.fields, self.field_values(*ty, x.types().fields(*ty), xs, OR)), source), ATOM)
            }
            Op::Field { of, ty, field } => e(format!("{}.{}", self.typed(of).at(ATOM), x.p.names.types[*ty].record.fields[*field]), ATOM),
            Op::Tuple(xs) => e(format!("({})", self.atoms(xs, known, OR).join(", ")), ATOM),
            Op::List(xs) => e(format!("[{}]", self.atoms(xs, known, OR).join("; ")), ATOM),
            Op::Prepend(xs, rest) => {
                let all: Vec<String> = self.atoms(xs, known, CONS + 1).into_iter().chain([self.atom(rest, known).at(CONS)]).collect();
                e(all.join(" :: "), CONS)
            }
            Op::Some(v) => e(format!("Some {}", self.atom(v, known).at(ATOM)), APPLY),
            Op::Concat(xs) => match &xs[..] {
                [a, b] => e(format!("{} ^ {}", self.atom(a, true).at(CAT + 1), self.atom(b, true).at(CAT)), CAT),
                xs => e(format!("String.concat \"\" [{}]", self.atoms(xs, true, OR).join("; ")), APPLY),
            },
            Op::Call { fun, args, at } => {
                let args = self.atoms(args, !self.others.contains(&fun.index()), ATOM);
                e(call(x, *fun, &args, || self.atom(at, true).at(ATOM), self.externs()), APPLY)
            }
            Op::Extern { ext, args, at } => {
                let args = if args.is_empty() { vec!["()".into()] } else { self.atoms(args, true, ATOM) };
                e(format!("ty_x_{} {} {} {}", x.p.names.externs[*ext], self.externs(), self.atom(at, true).at(ATOM), args.join(" ")), APPLY)
            }
            Op::RangeLoc { lo, hi } if lo + 1 == *hi => e(self.symbol(*lo, "l"), ATOM),
            Op::RangeLoc { lo, hi } if lo < hi => e(format!("ty_covered [ {} ]", (*lo..*hi).map(|i| self.symbol(i, "l")).collect::<Vec<_>>().join("; ")), APPLY),
            Op::RangeLoc { lo: 0, .. } => e("ty_empty_loc loc_.start", APPLY),
            Op::RangeLoc { lo, .. } => e(format!("ty_empty_loc {}.end_", self.symbol(lo - 1, "l")), APPLY),
            Op::State(h) => e(format!("x_.cx_states.{}", x.p.names.state[*h]), ATOM),
            Op::Trace(..) => unreachable!("only in the interpreter"),
        }
    }

    fn prim(&self, p: Prim, xs: &[Atom]) -> E {
        let int64 = self.x.int64;
        let a = |i: usize| self.atom(&xs[i], false);
        let binary = |sign: &str, p: u8| e(format!("{} {} {}", a(0).at(p), sign, a(1).at(p + 1)), p);
        let compare = |sign: &str| e(format!("{} {} {}", a(0).at(COMPARE + 1), sign, a(1).at(COMPARE + 1)), COMPARE);
        // These atoms in this order
        let apply = |f: &str, order: &[usize]| e(format!("{} {}", f, order.iter().map(|i| a(*i).at(ATOM)).collect::<Vec<_>>().join(" ")), APPLY);
        let bits = |sign: &str, name: &str| if int64 { apply(name, &[0, 1]) } else { binary(sign, PRODUCT) };
        // Its own field may have the location
        let own = |k: usize| match self.atom_ty(&xs[k]).map(|t| self.x.types().get(t)) {
            Some(Type::Named(d)) => self.x.types().ctors(*d).iter().any(|c| c.own_loc.is_some()).then(|| self.x.name(*d)),
            t => unreachable!("the location of {:?}", t),
        };
        match p {
            Prim::IntAnd => bits("land", "Int64.logand"),
            Prim::IntOr => bits("lor", "Int64.logor"),
            Prim::IntXor => bits("lxor", "Int64.logxor"),
            Prim::IntNot => apply(if int64 { "Int64.lognot" } else { "lnot" }, &[0]),
            Prim::IntLt => compare("<"),
            Prim::IntLe => compare("<="),
            Prim::IntGt => compare(">"),
            Prim::IntGe => compare(">="),
            Prim::Eq(_) => compare("="),
            Prim::Ne(_) => compare("<>"),
            Prim::Not => not(a(0)),
            Prim::IntToStr => apply(if int64 { "Int64.to_string" } else { "string_of_int" }, &[0]),
            Prim::Join => apply("String.concat \"\"", &[0]),
            Prim::Append => apply("ty_append", &[0, 1]),
            Prim::Reverse => apply("List.rev", &[0]),
            Prim::Len if int64 => e(format!("Int64.of_int (List.length {})", a(0).at(ATOM)), APPLY),
            Prim::Len => apply("List.length", &[0]),
            Prim::Chars => apply("ty_chars", &[0]),
            Prim::StrContains => apply("ty_contains", &[0, 1]),
            Prim::StartsWith => apply("ty_starts_with", &[0, 1]),
            Prim::EndsWith => apply("ty_ends_with", &[0, 1]),
            Prim::Replace => apply("ty_replace", &[0, 1, 2]),
            Prim::Trim => apply("ty_trim", &[0]),
            Prim::TrimStart => apply("ty_trim_start", &[0]),
            Prim::TrimEnd => apply("ty_trim_end", &[0]),
            Prim::Split => apply("ty_split", &[0, 1]),
            Prim::ToLower => apply("String.lowercase_ascii", &[0]),
            Prim::ToUpper => apply("String.uppercase_ascii", &[0]),
            Prim::StrLen => apply("ty_str_len", &[0]),
            Prim::Slice => apply("ty_slice", &[0, 1, 2]),
            Prim::JoinWith => apply("ty_join", &[0, 1]),
            Prim::IntToFloat => apply(if int64 { "Int64.to_float" } else { "float_of_int" }, &[0]),
            Prim::FloatToStr => apply("ty_float_repr", &[0]),
            Prim::CharCode => apply("ty_char_code", &[0]),
            Prim::CharOf => apply("ty_char_of", &[0]),
            Prim::Quote => apply("ty_quote", &[0]),
            Prim::LocOf => match own(0) {
                Some(t) => e(format!("ty_loc_of_{} {}", t, self.typed(&xs[0]).at(ATOM)), APPLY),
                None => e(format!("{}.loc", self.typed(&xs[0]).at(ATOM)), ATOM),
            },
            Prim::WithLoc if self.host_of(&xs[1]).is_some() => match &self.host_of(&xs[1]).unwrap().node {
                Some((_, l)) => e(format!("{{ {} with {} = {} }}", self.typed(&xs[1]).at(ATOM), l, self.host_loc(&xs[0]).at(OR)), ATOM),
                None => a(1),
            },
            Prim::WithLoc => match own(1) {
                Some(t) => e(format!("ty_at_{} {} {}", t, a(0).at(ATOM), self.typed(&xs[1]).at(ATOM)), APPLY),
                None => e(format!("{{ {} with loc = {} }}", self.typed(&xs[1]).at(ATOM), a(0).at(OR)), ATOM),
            },
            // (A location that was the host's has no offset)
            Prim::SameStart if self.x.hosts.loc.is_some() => apply("ty_same_start", &[0, 1]),
            Prim::SameStart => e(format!("({} : loc).start = ({} : loc).start", a(0).at(OR), a(1).at(OR)), COMPARE),
            Prim::MapGet => apply("Pmap.find_opt", &[1, 0]),
            Prim::MapSet => apply("Pmap.add", &[1, 2, 0]),
            Prim::MapRemove => apply("Pmap.remove", &[1, 0]),
        }
    }

    // ---------------- Patterns ----------------

    /// For each value matched on, whether the patterns only look at the constructors of a variant: then
    /// the match is on its `kind`
    fn by_kind(&self, on: &[Atom], alts: &[&[Pat]]) -> Vec<bool> {
        (0..on.len())
            .map(|k| alts.iter().any(|ps| matches!(ps[k], Pat::Ctor { .. })) && alts.iter().all(|ps| matches!(ps[k], Pat::Ctor { .. } | Pat::Any)))
            .collect()
    }

    /// The host's type of the value, if it has one
    fn host_of(&self, a: &Atom) -> Option<&Host> {
        match self.x.types().get(self.atom_ty(a)?) {
            Type::Named(d) => self.x.hosts.get(*d),
            _ => None,
        }
    }

    fn scrutinee(&self, a: &Atom, by_kind: bool) -> E {
        let x = self.typed(a);
        let kind = self.host_of(a).map_or(Some("kind"), |h| h.node.as_ref().map(|(k, _)| k.as_str()));
        match kind {
            Some(k) if by_kind => e(format!("{}.{}", x.at(ATOM), k), ATOM),
            _ => x,
        }
    }

    /// `by_kind`: for the `kind` of the value
    fn pat(&self, p: &Pat, by_kind: bool) -> E {
        let x = self.x;
        let ignored = |p: &Pat| matches!(p, Pat::Any);
        // The patterns for some of the fields
        let fields = |names: &[String], ps: &[Pat]| {
            let used = names.iter().zip(ps).filter(|(_, p)| !ignored(p)).map(|(f, p)| (f, self.pat(p, false)));
            let all: Vec<String> = used.map(|(f, p)| if *f == p.s { p.s } else { format!("{} = {}", f, p.at(SEQ)) }).collect();
            format!("{{ {}{} }}", all.join("; "), if all.len() < names.len() { "; _" } else { "" })
        };
        match p {
            Pat::Any => e("_", ATOM),
            Pat::Bind(v, p) if ignored(p) => e(&self.names[v.index()], ATOM),
            Pat::Bind(v, p) => e(format!("{} as {}", self.pat(p, false).at(CONS), self.names[v.index()]), LET),
            Pat::Int(n) => e(ml_int(*n, x.int64), ATOM),
            Pat::Str(s) => e(ml_str(s), ATOM),
            Pat::Bool(b) => e(b.to_string(), ATOM),
            Pat::Enum { ty, ctor } => e(x.ctor(*ty, *ctor), ATOM),
            Pat::Ctor { ty, ctor, args } => {
                let names = &x.p.names.types[*ty].ctors[*ctor];
                self.bind_host_locs(*ty, &x.types().ctors(*ty)[*ctor].fields, args);
                let kind = match &args[..] {
                    [] => e(&names.name, ATOM),
                    args if args.iter().all(ignored) => e(format!("{} _", names.name), APPLY),
                    args if x.types().ctors(*ty)[*ctor].labeled => e(format!("{} {}", names.name, fields(&names.fields, args)), APPLY),
                    [a] => e(format!("{} {}", names.name, self.pat(a, false).at(ATOM)), APPLY),
                    args => e(format!("{} ({})", names.name, self.pats(args, ", ", CONS)), APPLY),
                };
                match x.hosts.get(*ty) {
                    _ if by_kind => kind,
                    None => e(format!("{{ kind = {}; _ }}", kind.s), ATOM),
                    Some(Host { node: Some((k, _)), .. }) => e(format!("{{ {} = {}; _ }}", k, kind.s), ATOM),
                    Some(_) => kind,
                }
            }
            Pat::Record { fields: ps, .. } if ps.iter().all(ignored) => e("_", ATOM),
            Pat::Record { ty, fields: ps } => {
                self.bind_host_locs(*ty, x.types().fields(*ty), ps);
                e(fields(&x.p.names.types[*ty].record.fields, ps), ATOM)
            }
            Pat::Tuple(ps) => e(format!("({})", self.pats(ps, ", ", CONS)), ATOM),
            Pat::List { items, rest: None } => e(format!("[{}]", self.pats(items, "; ", CONS)), ATOM),
            Pat::List { items, rest: Some(r) } if items.is_empty() => self.pat(r, false),
            Pat::List { items, rest: Some(r) } => e(format!("{} :: {}", self.pats(items, " :: ", CONS + 1), self.pat(r, false).at(CONS)), CONS),
            Pat::None => e("None", ATOM),
            Pat::Some(p) => e(format!("Some {}", self.pat(p, false).at(ATOM)), APPLY),
        }
    }

    /// Note the variables for locations in a value of the host's
    fn bind_host_locs(&self, ty: usize, fs: &[Field], ps: &[Pat]) {
        if self.x.hosts.get(ty).is_none() {
            return;
        }
        for (_, p) in fs.iter().zip(ps).filter(|(f, _)| *self.x.types().get(f.ty) == Type::Loc) {
            if let Pat::Bind(v, _) = p {
                self.host_locs.borrow_mut().insert(*v);
            }
        }
    }

    fn pats(&self, ps: &[Pat], sign: &str, p: u8) -> String {
        ps.iter().map(|x| self.pat(x, false).at(p)).collect::<Vec<_>>().join(sign)
    }
}

/// `if cond then a else b`
fn branch(cond: Lines, then: Lines, else_: Lines) -> Lines {
    let cond = if cond.p < OR { cond.closed() } else { cond };
    let (cond, then, else_) = match cond.all.len() {
        1 if then.is_unit() && !else_.is_unit() => (Lines::one(not(e(cond.all[0].clone(), cond.p))), else_, then),
        _ => (cond, then, else_),
    };
    let mut then = if then.p <= IF { then.closed() } else { then };
    let mut all = cond.between("if ", &format!(" then {}", then.all[0]));
    all.extend(then.all.drain(1..));
    if !else_.is_unit() {
        let else_ = if else_.p < IF { else_.closed() } else { else_ };
        if all.len() == 1 && else_.all.len() == 1 && all[0].len() + else_.all[0].len() < 100 {
            all[0] += &format!(" else {}", else_.all[0]);
        } else {
            all.extend(else_.between("else ", ""));
        }
    }
    Lines { all, p: IF, open: false }
}

fn not(x: E) -> E {
    match x.s.strip_prefix("not ") {
        Some(s) if x.p == APPLY => e(s, ATOM),
        _ => e(format!("not {}", x.at(ATOM)), APPLY),
    }
}

/// Whether the pattern has a record, whose fields can have the names of those of another
fn has_record(p: &Pat) -> bool {
    matches!(p, Pat::Record { .. }) || p.parts().into_iter().any(has_record)
}

/// Whether the pattern has an integer beyond 63 bits
fn is_wide(p: &Pat) -> bool {
    matches!(p, Pat::Int(n) if !fits63(*n)) || p.parts().into_iter().any(is_wide)
}
