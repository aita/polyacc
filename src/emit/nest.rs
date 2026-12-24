//! Expressions out of A-normal form: which variables a target needs, and which operations it can
//! print in place of the one use of their value, without a change that anybody sees.
//!
//! An operation without an effect may go anywhere, also into a branch or a guard. One with an effect
//! (it can fail, or calls the host) only goes into a later statement of its block, and only if
//! everything that is evaluated between its place and its use, in the order of the target, has no
//! effect; reading the state of a handler, only if nothing sets it in between.

use super::matching::{self, Path, Test};
use crate::ir::code::*;
use std::collections::HashSet;

/// How many effects one expression may have
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectsInExpr {
    /// An operation with an effect is a statement (C, C++)
    None,
    /// The order of evaluation of operands is not defined (OCaml)
    One,
    /// Operands are evaluated from left to right
    LeftToRight,
}

/// Which branches can be expressions
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conditional {
    No,
    /// `a && b` and `a || b` only (Go)
    Logic,
    /// These, and `c ? a : b`
    Any,
}

/// What a target can print as an expression
#[derive(Clone, Copy, Debug)]
pub struct NestPolicy {
    pub effects: EffectsInExpr,
    pub int: IntModel,
    /// This operation takes statements
    pub statement: fn(&Op) -> bool,
    /// What a `Join` of an `If` can be
    pub conditional: Conditional,
    /// The target matches on patterns, whose variables it binds. Else the parts of a value are read
    /// by their `Path`s, and a value that is read more than once needs a name
    pub native: bool,
    /// The target decides by such tests with a `switch` on the value, if there is one
    /// (`matching::switch`)
    pub switch: fn(&Test) -> bool,
    /// The host can make enum values that are none of the constructors, and the target checks for
    /// them, so the tests of the last arm of a match may be made too (see `flow`)
    pub open_enums: bool,
    /// How deep expressions may nest. CPython 3.13 takes 200 parentheses, and C11 only promises 63
    pub max_depth: u8,
}

impl NestPolicy {
    /// With `POLYPACT_NEST=0` in the environment every operation is a statement: to find out whether
    /// an expression is what is wrong with generated code
    pub fn or_flat(self) -> NestPolicy {
        if std::env::var("POLYPACT_NEST").is_ok_and(|x| x == "0") { self.flat() } else { self }
    }

    pub const fn flat(self) -> NestPolicy {
        NestPolicy { effects: EffectsInExpr::None, conditional: Conditional::No, max_depth: 0, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// It is a variable of the target
    Name,
    /// What defines it is printed where it is used
    InPlace,
}

/// What gives a variable its value
#[derive(Clone, Debug)]
pub enum Def<'f> {
    Param,
    Op(&'f Op),
    /// A `Join`; if `Plan::is_expression`, it can be printed as one
    Join(&'f End),
    /// A part of a value taken apart: of `Match::on` or `Unpack`. None: its alternatives have it at
    /// different places (then it has a name)
    Part(&'f [Atom], Option<Path>),
}

/// What to print where, for one function
pub struct Plan<'f> {
    code: &'f Code,
    int: IntModel,
    places: Vec<Place>,
    defs: Vec<Def<'f>>,
    /// The joins that can be a conditional expression, by their variables
    expressions: Vec<bool>,
    /// The other branches that can be `a && b` or `a || b`
    logic: HashSet<*const End>,
}

/// `if a then b else false` and its like
#[derive(Clone, Copy, Debug)]
pub struct Logic<'f> {
    /// `||`, else `&&`
    pub or: bool,
    /// The left operand is negated
    pub not: bool,
    pub left: &'f Atom,
    pub right: &'f End,
}

/// The branch as `&&` or `||`, if one side of it is `true` or `false`
pub fn logic(e: &End) -> Option<Logic<'_>> {
    let End::If { cond, then, else_ } = e else { return None };
    let constant = |b: &Block| match (&b.stmts[..], &b.end) {
        ([], End::Yield(xs)) => match xs[..] {
            [Atom::Lit(Lit::Bool(x))] => Some(x),
            _ => None,
        },
        _ => None,
    };
    let (or, not, right) = match (constant(then), constant(else_)) {
        (_, Some(false)) => (false, false, &then.end),
        (Some(true), _) => (true, false, &else_.end),
        (Some(false), _) => (false, true, &else_.end),
        (_, Some(true)) => (true, true, &then.end),
        _ => return None,
    };
    Some(Logic { or, not, left: cond, right })
}

/// The operands that a target needs for the operation: a location only where the operation can fail,
/// or if the function called uses it
pub fn operands<'o>(code: &Code, int: IntModel, op: &'o Op) -> Vec<&'o Atom> {
    match op {
        Op::Arith(_, xs, _) if int == IntModel::Wrap64 => xs.iter().collect(),
        Op::Wide(..) if int == IntModel::Wrap64 => vec![],
        Op::Call { fun, args, .. } if !code.fun(*fun).flags.uses_loc.holds(int) => args.iter().collect(),
        _ => op.atoms(),
    }
}

impl<'f> Plan<'f> {
    pub fn types(&self) -> &'f Types {
        &self.code.types
    }

    pub fn place(&self, v: VarId) -> Place {
        self.places[v.index()]
    }

    pub fn def(&self, v: VarId) -> &Def<'f> {
        &self.defs[v.index()]
    }

    /// Whether the `Join` that defines the variable can be printed as a conditional expression: its
    /// blocks have no statements left, and it is not too deep
    pub fn is_expression(&self, v: VarId) -> bool {
        self.expressions[v.index()]
    }

    /// Whether a branch that is no `Join` is better printed as `a && b` or `a || b` (see `logic`)
    pub fn is_logic(&self, e: &End) -> bool {
        self.logic.contains(&(e as *const End))
    }

    /// Whether all statements of the block are printed elsewhere, so that its end is all of it
    pub fn no_statements(&self, b: &Block) -> bool {
        b.stmts.iter().all(|s| match s {
            Stmt::Let { var, .. } => self.place(*var) == Place::InPlace,
            Stmt::Join { vars, .. } => vars.first().is_some_and(|v| self.place(*v) == Place::InPlace),
            Stmt::Unpack { pat, .. } => {
                let mut vars = vec![];
                pat.vars(&mut vars);
                vars.iter().all(|v| self.place(*v) == Place::InPlace)
            }
            Stmt::Do(_) | Stmt::Report { .. } | Stmt::SetState { .. } => false,
        })
    }

    /// Whether the operation can do more than give a value; failing is that too
    pub fn has_effect(&self, op: &Op) -> bool {
        match op {
            Op::Checked(..) | Op::Extern { .. } | Op::Trace(..) => true,
            Op::Arith(..) | Op::Wide(..) => self.int == IntModel::Checked63,
            Op::Call { fun, .. } => {
                let f = &self.code.fun(*fun).flags;
                f.fails.holds(self.int) || f.reports || f.traces || !f.writes.is_empty()
            }
            _ => false,
        }
    }

    /// The variables of the target that the operand reads, those in what is printed in place included
    pub fn reads(&self, a: &Atom) -> Vec<VarId> {
        let mut out = vec![];
        self.add_reads(a, &mut out);
        out
    }

    fn add_reads(&self, a: &Atom, out: &mut Vec<VarId>) {
        let Atom::Var(v) = a else { return };
        if self.place(*v) == Place::Name {
            out.push(*v);
            return;
        }
        match self.def(*v) {
            Def::Param => unreachable!("a parameter has a name"),
            Def::Op(op) => self.op_reads(op, out),
            Def::Join(e) => self.end_reads(e, out),
            Def::Part(on, p) => self.add_reads(&on[p.as_ref().expect("in place").on], out),
        }
    }

    /// Those of an operation
    pub fn op_reads(&self, op: &Op, out: &mut Vec<VarId>) {
        operands(self.code, self.int, op).into_iter().for_each(|a| self.add_reads(a, out));
    }

    /// Those of a conditional expression
    pub fn end_reads(&self, e: &End, out: &mut Vec<VarId>) {
        match e {
            End::Yield(xs) => xs.iter().for_each(|a| self.add_reads(a, out)),
            End::If { cond, then, else_ } => {
                self.add_reads(cond, out);
                self.end_reads(&then.end, out);
                self.end_reads(&else_.end, out);
            }
            _ => unreachable!("not an expression"),
        }
    }
}

/// Decide for a function of the code
pub fn nest<'f>(code: &'f Code, f: &'f Fun, policy: &NestPolicy) -> Plan<'f> {
    let n = f.vars.len();
    let mut facts = Facts { code, uses: vec![0; n], named: vec![false; n], policy: *policy };
    f.body.visit(&mut facts);
    let plan = Plan { code, int: policy.int, places: vec![Place::Name; n], defs: vec![Def::Param; n], expressions: vec![false; n], logic: HashSet::new() };
    let mut nest = Nest { code, policy, facts, plan, status: vec![Status::Named; n], class: vec![Class::Pure; n], depth: vec![0; n], pending: vec![], one: policy.effects != EffectsInExpr::LeftToRight };
    nest.block(&f.body);
    nest.plan
}

/// What it means to evaluate something at another time
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    Pure,
    /// It reads the state of a handler
    State,
    Effect,
}

struct Facts<'f> {
    code: &'f Code,
    uses: Vec<i64>,
    /// They are read more than once where they are used
    named: Vec<bool>,
    policy: NestPolicy,
}

impl Facts<'_> {
    fn name(&mut self, a: &Atom) {
        if let Atom::Var(v) = a {
            self.named[v.index()] = true;
        }
    }
}

impl Visit for Facts<'_> {
    fn atom(&mut self, a: &Atom) {
        if let Atom::Var(v) = a {
            self.uses[v.index()] += 1;
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Unpack { pat, of } if !self.policy.native && matching::case(std::slice::from_ref(pat)).binds.len() > 1 => self.name(of),
            // Its level is looked up, and it is kept
            Stmt::Report { diagnostic: Some(d), .. } => self.name(d),
            // Those that the target does not need are no uses; the walk will count all
            Stmt::Let { op, .. } | Stmt::Do(op) if operands(self.code, self.policy.int, op).len() < op.atoms().len() => {
                op.atoms().last().and_then(|a| a.var()).into_iter().for_each(|v| self.uses[v.index()] -= 1);
            }
            _ => {}
        }
    }

    fn end(&mut self, e: &End) {
        let End::Match(m) = e else { return };
        for (k, a) in m.on.iter().enumerate() {
            if !self.policy.native && matching::reads(m, k, self.policy.open_enums) > 1 && !by_switch(m, k, &self.code.types, &self.policy) {
                self.name(a);
            }
        }
    }
}

/// Whether the target decides by one `switch` on value `k` and reads it nowhere else, so just once
fn by_switch(m: &Match, k: usize, types: &Types, policy: &NestPolicy) -> bool {
    matching::switch(m, policy.switch).is_some_and(|s| s.on == k && s.reads_once() && s.decides(types))
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Named,
    /// It has no effect and one use: it goes there, wherever that is
    Floating,
    /// It has one use, and goes there if that can be; it is in `pending`
    Pending,
    InPlace,
}

struct Nest<'a, 'f> {
    code: &'f Code,
    policy: &'a NestPolicy,
    facts: Facts<'f>,
    plan: Plan<'f>,
    status: Vec<Status>,
    class: Vec<Class>,
    /// At most this deep
    depth: Vec<u32>,
    /// What was evaluated last in this block and still may go into what follows, in order
    pending: Vec<VarId>,
    /// An expression may have one effect only
    one: bool,
}

impl<'f> Nest<'_, 'f> {
    fn class_of(&self, op: &Op) -> Class {
        match op {
            Op::State(_) => Class::State,
            _ if self.plan.has_effect(op) => Class::Effect,
            _ => Class::Pure,
        }
    }

    fn set(&mut self, v: VarId, s: Status) {
        self.status[v.index()] = s;
        self.plan.places[v.index()] = if matches!(s, Status::InPlace | Status::Floating) { Place::InPlace } else { Place::Name };
    }

    /// The effects before the one at `k`, and that one, stay where they are
    fn stay(&mut self, k: usize) {
        for v in self.pending.drain(..=k).collect::<Vec<_>>() {
            self.set(v, Status::Named);
        }
    }

    fn all_stay(&mut self) {
        if let Some(k) = self.pending.len().checked_sub(1) {
            self.stay(k);
        }
    }

    /// Something evaluated now has these operands, in this order: decide which are printed in it.
    /// Returns the strongest class of what is. The effects are matched from the last one on: what is
    /// evaluated last must be what was last before.
    fn operands(&mut self, atoms: &[&Atom]) -> Class {
        let mut class = Class::Pure;
        self.add_operands(atoms, &mut class);
        class
    }

    fn add_operands(&mut self, atoms: &[&Atom], class: &mut Class) {
        for v in atoms.iter().rev().filter_map(|a| a.var()) {
            match self.status[v.index()] {
                Status::Named | Status::InPlace => {}
                Status::Floating => {
                    self.set(v, Status::InPlace);
                    if let Def::Op(op) = *self.plan.def(v) {
                        self.add_operands(&operands(self.code, self.policy.int, op), class);
                    }
                }
                Status::Pending => {
                    let k = self.pending.iter().position(|x| *x == v);
                    let mine = self.class[v.index()];
                    let second = mine == Class::Effect && *class == Class::Effect && self.one;
                    match k {
                        Some(k) if k + 1 == self.pending.len() && !second => {
                            self.pending.pop();
                            self.set(v, Status::InPlace);
                            *class = mine.max(*class);
                        }
                        Some(k) => self.stay(k),
                        // It is from a block around this one
                        None => self.set(v, Status::Named),
                    }
                }
            }
        }
    }

    /// The same for something that is a statement; `effect`: it has one itself
    fn root(&mut self, atoms: &[&Atom], effect: bool) {
        if self.operands(atoms) != Class::Pure || effect {
            self.all_stay();
        }
    }

    /// A block inside: what is pending around it cannot go in there
    fn inner(&mut self, f: impl FnOnce(&mut Self)) {
        let outer = std::mem::take(&mut self.pending);
        f(self);
        self.all_stay();
        self.pending = outer;
        // Neither may anything pass what stays where it is
        if let Some(k) = self.pending.iter().rposition(|v| self.status[v.index()] == Status::Named) {
            self.stay(k);
        }
    }

    fn block(&mut self, b: &'f Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
        self.end(&b.end);
    }

    /// The value of a variable: `class` is what evaluating it does, its operands included
    fn define(&mut self, v: VarId, class: Class, depth: u32) {
        self.class[v.index()] = class;
        self.depth[v.index()] = depth;
        self.set(v, Status::Pending);
        self.pending.push(v);
    }

    /// Whether the variable may be printed in place at all
    fn movable(&self, v: VarId, depth: u32) -> bool {
        self.facts.uses[v.index()] == 1 && !self.facts.named[v.index()] && depth <= self.policy.max_depth as u32
    }

    fn deepest(&self, atoms: &[&Atom]) -> u32 {
        let depth = |v: VarId| if self.status[v.index()] == Status::Named { 0 } else { self.depth[v.index()] };
        1 + atoms.iter().filter_map(|a| a.var()).map(depth).max().unwrap_or(0)
    }

    fn allowed(&self, class: Class) -> bool {
        class != Class::Effect || self.policy.effects != EffectsInExpr::None
    }

    fn stmt(&mut self, s: &'f Stmt) {
        match s {
            Stmt::Let { var, op } => {
                self.plan.defs[var.index()] = Def::Op(op);
                let atoms = operands(self.code, self.policy.int, op);
                if self.facts.uses[var.index()] == 0 && self.class_of(op) == Class::Pure {
                    // The target does not need it, so it is not printed at all
                    return self.set(*var, Status::InPlace);
                }
                let (class, depth) = (self.class_of(op), self.deepest(&atoms));
                let movable = self.movable(*var, depth) && self.allowed(class) && !(self.policy.statement)(op);
                if !movable {
                    self.root(&atoms, class == Class::Effect);
                } else if class == Class::Pure {
                    // What its operands do is decided where it is used
                    self.depth[var.index()] = depth;
                    self.set(*var, Status::Floating);
                } else {
                    let class = self.operands(&atoms).max(class);
                    self.define(*var, class, depth);
                }
            }
            Stmt::Do(op) => self.root(&operands(self.code, self.policy.int, op), true),
            Stmt::Unpack { pat, of } => {
                if self.policy.native {
                    self.root(&[of], false);
                }
                self.parts(std::slice::from_ref(of), &[std::slice::from_ref(pat)]);
                if !self.policy.native {
                    self.taken_apart(of);
                }
            }
            Stmt::Join { vars, end } => {
                if let Some(v) = vars.first() {
                    self.plan.defs[v.index()] = Def::Join(end);
                }
                let (class, depth) = match (&**end, vars.first()) {
                    (End::If { cond, then, else_ }, Some(v)) if self.can_be_expression(end) => {
                        let deep = self.deepest(&[cond]);
                        let mut class = self.operands(&[cond]);
                        for b in [then, else_] {
                            self.inner(|s| s.block(b));
                        }
                        let inside = self.expression(end).map(|(c, d)| (c, d.max(deep) + 1)).filter(|(_, d)| *d <= self.policy.max_depth as u32);
                        self.plan.expressions[v.index()] = inside.is_some();
                        match inside {
                            Some((c, d)) => {
                                class = class.max(c);
                                (class, d)
                            }
                            None => (Class::Effect, 0),
                        }
                    }
                    _ => {
                        self.end(end);
                        (Class::Effect, 0)
                    }
                };
                match vars.first() {
                    Some(v) if self.plan.is_expression(*v) && self.movable(*v, depth) && self.allowed(class) => self.define(*v, class, depth),
                    // The statements in it may have effects, as far as we know
                    _ if class != Class::Pure => self.all_stay(),
                    _ => {}
                }
            }
            Stmt::Report { diagnostic, detail, .. } => {
                self.root(&diagnostic.iter().collect::<Vec<_>>(), true);
                self.inner(|s| s.block(detail));
            }
            Stmt::SetState { value, .. } => self.root(&[value], true),
        }
    }

    /// Whether the target has an expression for such a branch
    fn can_be_expression(&self, e: &End) -> bool {
        match self.policy.conditional {
            Conditional::No => false,
            Conditional::Logic => matches!(e, End::Yield(_)) || logic(e).is_some_and(|l| self.can_be_expression(l.right)),
            Conditional::Any => true,
        }
    }

    /// The class and depth of an `If` that can be an expression
    fn expression(&self, e: &End) -> Option<(Class, u32)> {
        match e {
            End::Yield(xs) => Some((Class::Pure, self.deepest(&xs.iter().collect::<Vec<_>>()))),
            End::If { cond, then, else_ } => {
                let mut out = (Class::Pure, self.deepest(&[cond]));
                for b in [then, else_] {
                    if !self.plan.no_statements(b) {
                        return None;
                    }
                    let (c, d) = self.expression(&b.end)?;
                    let stmts = b.stmts.iter().flat_map(|s| s.defines()).map(|v| self.class[v.index()]).max().unwrap_or(Class::Pure);
                    out = (out.0.max(c).max(stmts), out.1.max(d + 1));
                }
                Some(out)
            }
            _ => None,
        }
    }

    fn end(&mut self, e: &'f End) {
        match e {
            End::Yield(xs) => self.root(&xs.iter().collect::<Vec<_>>(), true),
            End::Again(xs) => {
                // The assignments may be done in another order (`moves`), so one effect at most
                let one = std::mem::replace(&mut self.one, true);
                self.root(&xs.iter().map(|(_, a)| a).collect::<Vec<_>>(), true);
                self.one = one;
            }
            End::Fail { message, at } => self.root(&[message, at], true),
            End::If { cond, then, else_ } => {
                self.root(&[cond], true);
                self.inner(|s| s.block(then));
                self.inner(|s| s.block(else_));
                if self.policy.conditional != Conditional::No
                    && logic(e).is_some_and(|l| self.can_be_expression(l.right))
                    && self.expression(e).is_some_and(|(_, d)| d <= self.policy.max_depth as u32)
                {
                    self.plan.logic.insert(e);
                }
            }
            End::Match(m) => {
                if self.policy.native {
                    self.root(&m.on.iter().collect::<Vec<_>>(), true);
                } else {
                    for (k, a) in m.on.iter().enumerate() {
                        // A `switch` on the only value evaluates it at once, and just then
                        if m.on.len() == 1 && by_switch(m, k, &self.code.types, self.policy) {
                            self.root(&[a], false);
                        } else {
                            self.taken_apart(a);
                        }
                    }
                    self.all_stay();
                }
                for arm in &m.arms {
                    self.parts(&m.on, &arm.alts.iter().map(|ps| &ps[..]).collect::<Vec<_>>());
                    arm.guard.iter().for_each(|g| self.inner(|s| s.block(g)));
                    self.inner(|s| s.block(&arm.body));
                }
            }
        }
    }

    /// A value that is read by paths: when, and whether at all, is not known. So it has a name if it
    /// has an effect
    fn taken_apart(&mut self, a: &Atom) {
        let Atom::Var(v) = a else { return };
        match self.status[v.index()] {
            Status::Pending => match self.pending.iter().position(|x| x == v) {
                Some(k) => self.stay(k),
                None => self.set(*v, Status::Named),
            },
            Status::Floating => {
                self.set(*v, Status::InPlace);
                if let Def::Op(op) = *self.plan.def(*v) {
                    op.atoms().into_iter().for_each(|a| self.taken_apart(a));
                }
            }
            _ => {}
        }
    }

    /// The variables of patterns for the values `on`
    fn parts(&mut self, on: &'f [Atom], alts: &[&'f [Pat]]) {
        let cases: Vec<matching::Case> = alts.iter().map(|ps| matching::case(ps)).collect();
        for (v, path) in &cases[0].binds {
            let same = cases.iter().all(|c| c.binds.iter().any(|(x, p)| x == v && p == path));
            self.plan.defs[v.index()] = Def::Part(on, same.then(|| path.clone()));
            let depth = path.steps.len() as u32 + self.deepest(&[&on[path.on]]);
            if !self.policy.native && same && self.movable(*v, depth) {
                self.depth[v.index()] = depth;
                self.set(*v, Status::Floating);
            }
        }
    }
}
