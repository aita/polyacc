//! A function as structured statements, for targets that have those: blocks, `if`, perhaps `switch`,
//! loops, and jumps to the end of a block. This is where matches become tests: which are made in
//! which order, what is done once for several alternatives, and how to go on if a guard fails. A
//! backend only prints what comes out.
//!
//! What `nest` puts into expressions has no statement here. The names of variables are unique in a
//! function, so statements may be in any block in which their variables are used.

use super::matching::{self, case, Clause, Path, Test};
use super::moves::{moves, Move};
use super::nest::{Def, NestPolicy, Place, Plan};
use crate::ir::code::*;
use std::collections::HashSet;

/// A value of a block
#[derive(Clone, Copy, Debug)]
pub enum Value<'f> {
    Atom(&'f Atom),
    /// An `If` that is an expression (`nest::logic` says if it is `&&` or `||`)
    Cond(&'f End),
    /// The value of an operation that may have an effect. Only in `Assign`, `Return` and `Result`
    Op(&'f Op),
}

#[derive(Clone, Debug)]
pub enum Cond<'f> {
    Is(Value<'f>),
    /// All the tests of one of these succeed; the paths start at the values `on`
    Tests { on: &'f [Atom], any: Vec<Vec<(Path, Test)>> },
    And(Box<Cond<'f>>, Box<Cond<'f>>),
    Not(Box<Cond<'f>>),
}

#[derive(Clone, Debug)]
pub enum Stm<'f> {
    /// The value of an operation, for a variable that has a name
    Let(VarId, &'f Op),
    /// That of a `Join` that is an expression
    Choose(VarId, Value<'f>),
    /// A part of a value taken apart
    Part(VarId, &'f [Atom], Path),
    /// The same if it depends on the tests where the part is. The last one needs no tests
    Select(VarId, &'f [Atom], Vec<(Vec<(Path, Test)>, Path)>),
    /// A variable that the statements after this one assign, on every path that goes on
    Declare(VarId),
    Assign(VarId, Value<'f>),
    Do(&'f Op),
    /// Evaluate a value that nobody needs
    Drop(Value<'f>),
    SetState(usize, &'f Atom),
    /// Unless the level of the report is `none`, run `body`, which ends in `Record`
    Report { level: Level, diagnostic: Option<&'f Atom>, body: Vec<Stm<'f>> },
    Record { level: Level, diagnostic: Option<&'f Atom>, message: &'f Atom, at: &'f Atom },
    /// The first of these that holds, else the last block
    If(Vec<(Cond<'f>, Vec<Stm<'f>>)>, Vec<Stm<'f>>),
    /// Decide on the head of a value: a variant, an enum or an integer. Without a `default`, one of
    /// the cases applies. Nothing falls from one case into the next.
    Switch { on: &'f Atom, cases: Vec<(Vec<Test>, Vec<Stm<'f>>)>, default: Option<Vec<Stm<'f>>> },
    /// A block that a `Break` leaves, by its number
    Block(usize, Vec<Stm<'f>>),
    /// Go on after the block, which is the innermost one around this
    Break(usize),
    /// The value of the function, None for `()`; the function ends here
    Return(Option<Value<'f>>),
    /// The same with `Exit::Fall`: nothing runs after it but what the backend puts at the end
    Result(Value<'f>),
    /// Assign parameters, and start the function again
    Again(Vec<Move>),
    Fail { message: &'f Atom, at: &'f Atom },
    /// The value matched on is none of its type
    Unreachable,
}

/// How a function gives its value
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// By `Stm::Return`, in every branch
    Return,
    /// By `Stm::Result`; if it is `()`, by nothing. Every branch that does not fail goes on to the end
    /// of the function. Not for a function that `loops`.
    Fall,
}

/// Whether anything after these statements can run
pub fn falls(stms: &[Stm]) -> bool {
    match stms.last() {
        Some(Stm::Return(_) | Stm::Again(_) | Stm::Fail { .. } | Stm::Unreachable | Stm::Break(_)) => false,
        Some(Stm::If(arms, other)) => falls(other) || arms.iter().any(|(_, b)| falls(b)),
        Some(Stm::Switch { cases, default, .. }) => default.as_ref().is_some_and(|b| falls(b)) || cases.iter().any(|(_, b)| falls(b)),
        _ => true,
    }
}

/// The body of a function. `open`: whether the host can make a value of this enum that is none of
/// its constructors, so that the last arm of a match needs a test
pub fn flow<'f>(f: &'f Fun, plan: &Plan<'f>, policy: &NestPolicy, exit: Exit, open: &dyn Fn(usize) -> bool) -> Vec<Stm<'f>> {
    assert!(exit == Exit::Return || !f.loops);
    let mut out = Flow { f, plan, policy, exit, open, blocks: 0 }.block(&f.body, Dest::Fun);
    loop {
        let mut read = vec![];
        stms_reads(&out, plan, &mut read);
        if !unread(&mut out, &read.iter().copied().collect(), plan) {
            read.sort_unstable();
            once(&mut out, &read);
            return out;
        }
    }
}

/// The variables that the statements read, what is printed in place in them included
pub fn reads(stms: &[Stm], plan: &Plan) -> HashSet<VarId> {
    let mut out = vec![];
    stms_reads(stms, plan, &mut out);
    out.into_iter().collect()
}

fn value_reads(v: &Value, plan: &Plan, out: &mut Vec<VarId>) {
    match v {
        Value::Atom(a) => out.extend(plan.reads(a)),
        Value::Cond(e) => plan.end_reads(e, out),
        Value::Op(op) => plan.op_reads(op, out),
    }
}

fn cond_reads(c: &Cond, plan: &Plan, out: &mut Vec<VarId>) {
    match c {
        Cond::Is(v) => value_reads(v, plan, out),
        Cond::Tests { on, any } => any.iter().flatten().for_each(|(p, _)| out.extend(plan.reads(&on[p.on]))),
        Cond::And(a, b) => [a, b].into_iter().for_each(|c| cond_reads(c, plan, out)),
        Cond::Not(c) => cond_reads(c, plan, out),
    }
}

fn stms_reads(stms: &[Stm], plan: &Plan, out: &mut Vec<VarId>) {
    for s in stms {
        match s {
            Stm::Let(_, op) | Stm::Do(op) => plan.op_reads(op, out),
            Stm::Choose(_, v) | Stm::Assign(_, v) | Stm::Drop(v) | Stm::Return(Some(v)) | Stm::Result(v) => value_reads(v, plan, out),
            Stm::Part(_, on, p) => out.extend(plan.reads(&on[p.on])),
            Stm::Select(_, on, alts) => {
                let paths = alts.iter().flat_map(|(ts, p)| ts.iter().map(|(p, _)| p).chain([p]));
                paths.for_each(|p| out.extend(plan.reads(&on[p.on])));
            }
            Stm::SetState(_, a) => out.extend(plan.reads(a)),
            Stm::Report { diagnostic, body, .. } => {
                diagnostic.iter().for_each(|a| out.extend(plan.reads(a)));
                stms_reads(body, plan, out);
            }
            Stm::Record { diagnostic, message, at, .. } => {
                diagnostic.iter().chain([message, at]).for_each(|a| out.extend(plan.reads(a)));
            }
            Stm::If(arms, other) => {
                for (c, b) in arms {
                    cond_reads(c, plan, out);
                    stms_reads(b, plan, out);
                }
                stms_reads(other, plan, out);
            }
            Stm::Switch { on, cases, default } => {
                out.extend(plan.reads(on));
                cases.iter().map(|(_, b)| b).chain(default).for_each(|b| stms_reads(b, plan, out));
            }
            Stm::Block(_, b) => stms_reads(b, plan, out),
            Stm::Again(ms) => ms.iter().for_each(|m| match m {
                Move::Set(_, a) | Move::Hold(_, a) => out.extend(plan.reads(a)),
                Move::Take(_) => {}
            }),
            Stm::Fail { message, at } => [message, at].into_iter().for_each(|a| out.extend(plan.reads(a))),
            Stm::Declare(_) | Stm::Return(None) | Stm::Break(_) | Stm::Unreachable => {}
        }
    }
}

/// What evaluating the value does, without the value
fn leave<'f>(v: Value<'f>, plan: &Plan<'f>, out: &mut Vec<Stm<'f>>) {
    match v {
        Value::Op(op) if plan.has_effect(op) => out.push(Stm::Do(op)),
        Value::Op(op) => op.atoms().into_iter().for_each(|a| leave(Value::Atom(a), plan, out)),
        Value::Atom(Atom::Var(x)) if plan.place(*x) == Place::InPlace => match plan.def(*x) {
            Def::Param => {}
            Def::Op(op) => leave(Value::Op(op), plan, out),
            Def::Join(e) => leave(Value::Cond(e), plan, out),
            Def::Part(on, p) => leave(Value::Atom(&on[p.as_ref().expect("in place").on]), plan, out),
        },
        Value::Atom(_) => {}
        Value::Cond(e) => {
            let mut effects = vec![];
            end_atoms(e).into_iter().for_each(|a| leave(Value::Atom(a), plan, &mut effects));
            if !effects.is_empty() {
                out.push(Stm::Drop(v));
            }
        }
    }
}

/// The operands in a conditional expression
fn end_atoms(e: &End) -> Vec<&Atom> {
    match e {
        End::Yield(xs) => xs.iter().collect(),
        End::If { cond, then, else_ } => [vec![cond], end_atoms(&then.end), end_atoms(&else_.end)].concat(),
        _ => unreachable!("not an expression"),
    }
}

/// Remove the variables that are not read, but not what their values do. Whether there were any
fn unread<'f>(stms: &mut Vec<Stm<'f>>, read: &HashSet<VarId>, plan: &Plan<'f>) -> bool {
    let mut any = false;
    let old = std::mem::take(stms);
    for mut s in old {
        let gone = match &s {
            Stm::Let(v, _) | Stm::Choose(v, _) | Stm::Part(v, ..) | Stm::Select(v, ..) | Stm::Declare(v) | Stm::Assign(v, _) => !read.contains(v),
            _ => false,
        };
        any |= gone;
        match s {
            Stm::Let(_, op) if gone => leave(Value::Op(op), plan, stms),
            Stm::Choose(_, v) | Stm::Assign(_, v) if gone => leave(v, plan, stms),
            _ if gone => {}
            _ => {
                match &mut s {
                    Stm::Report { body, .. } | Stm::Block(_, body) => any |= unread(body, read, plan),
                    Stm::If(arms, other) => {
                        arms.iter_mut().for_each(|(_, b)| any |= unread(b, read, plan));
                        any |= unread(other, read, plan);
                    }
                    Stm::Switch { cases, default, .. } => cases.iter_mut().map(|(_, b)| b).chain(default).for_each(|b| any |= unread(b, read, plan)),
                    _ => {}
                }
                stms.push(s);
            }
        }
    }
    any
}

/// `t = f(x); y = t` is `y = f(x)`, if nothing else reads `t`. `read`: all reads, sorted
fn once(stms: &mut Vec<Stm>, read: &[VarId]) {
    for s in stms.iter_mut() {
        match s {
            Stm::Report { body, .. } | Stm::Block(_, body) => once(body, read),
            Stm::If(arms, other) => arms.iter_mut().map(|(_, b)| b).chain([other]).for_each(|b| once(b, read)),
            Stm::Switch { cases, default, .. } => cases.iter_mut().map(|(_, b)| b).chain(default).for_each(|b| once(b, read)),
            _ => {}
        }
    }
    let single = |v: &VarId| read.partition_point(|x| x <= v) - read.partition_point(|x| x < v) == 1;
    for k in (1..stms.len()).rev() {
        let Stm::Let(v, op) = stms[k - 1] else { continue };
        if let Stm::Assign(_, x) | Stm::Return(Some(x)) | Stm::Result(x) = &mut stms[k] {
            if matches!(x, Value::Atom(Atom::Var(y)) if *y == v) && single(&v) {
                *x = Value::Op(op);
                stms.remove(k - 1);
            }
        }
    }
}

/// Where the values of a block go
#[derive(Clone, Copy)]
enum Dest<'f> {
    Fun,
    Var(Option<VarId>),
    Record(Level, Option<&'f Atom>),
}

struct Flow<'a, 'f> {
    f: &'f Fun,
    plan: &'a Plan<'f>,
    policy: &'a NestPolicy,
    exit: Exit,
    open: &'a dyn Fn(usize) -> bool,
    blocks: usize,
}

type Code_<'f> = Vec<Stm<'f>>;

impl<'f> Flow<'_, 'f> {
    fn block(&mut self, b: &'f Block, to: Dest<'f>) -> Code_<'f> {
        let mut out = vec![];
        for s in &b.stmts {
            self.stmt(s, &mut out);
        }
        out.extend(self.end(&b.end, to));
        out
    }

    fn stmt(&mut self, s: &'f Stmt, out: &mut Code_<'f>) {
        match s {
            Stmt::Let { var, op } => {
                if self.plan.place(*var) == Place::Name {
                    out.push(Stm::Let(*var, op));
                }
            }
            Stmt::Do(op) => out.push(Stm::Do(op)),
            Stmt::Unpack { pat, of } => {
                let mut c = Clause { arm: 0, tests: vec![], alts: vec![] };
                c.alts.push(case(std::slice::from_ref(pat)));
                out.extend(self.binds(&c, std::slice::from_ref(of)));
            }
            Stmt::Join { vars, end } => match vars.first() {
                Some(v) if self.plan.place(*v) == Place::InPlace => {}
                Some(v) if self.plan.is_expression(*v) => out.push(Stm::Choose(*v, Value::Cond(end))),
                v => {
                    out.extend(v.map(|v| Stm::Declare(*v)));
                    out.extend(self.end(end, Dest::Var(v.copied())));
                }
            },
            Stmt::Report { level, diagnostic, detail } => {
                let diagnostic = diagnostic.as_ref();
                out.push(Stm::Report { level: *level, diagnostic, body: self.block(detail, Dest::Record(*level, diagnostic)) });
            }
            Stmt::SetState { handler, value } => out.push(Stm::SetState(*handler, value)),
        }
    }

    fn end(&mut self, e: &'f End, to: Dest<'f>) -> Code_<'f> {
        match e {
            End::Yield(xs) => match to {
                Dest::Record(level, diagnostic) => vec![Stm::Record { level, diagnostic, message: &xs[0], at: &xs[1] }],
                to => self.give(xs.first().map(Value::Atom), to),
            },
            End::Again(xs) => vec![Stm::Again(moves(self.f, self.plan, xs))],
            End::Fail { message, at } => vec![Stm::Fail { message, at }],
            End::If { .. } if self.plan.is_logic(e) => self.give(Some(Value::Cond(e)), to),
            End::If { cond, then, else_ } => {
                let (a, b) = (self.block(then, to), self.block(else_, to));
                branch(Cond::Is(Value::Atom(cond)), a, b)
            }
            End::Match(m) => match matching::switch(m, self.policy.switch) {
                Some(s) => self.switch(m, &s, to),
                None => self.chain(m, &matching::chain(m).clauses, true, to, &mut None),
            },
        }
    }

    fn give(&self, v: Option<Value<'f>>, to: Dest<'f>) -> Code_<'f> {
        match (to, v) {
            (Dest::Fun, v) if self.exit == Exit::Return => vec![Stm::Return(v)],
            (Dest::Fun, Some(v)) => vec![Stm::Result(v)],
            (Dest::Var(Some(x)), Some(v)) => vec![Stm::Assign(x, v)],
            _ => vec![],
        }
    }

    /// The variables of the clause that have names
    fn binds(&self, c: &Clause, on: &'f [Atom]) -> Code_<'f> {
        let named = c.binds().into_iter().filter(|(v, _)| self.plan.place(*v) == Place::Name);
        named
            .map(|(v, mut paths)| match paths.len() {
                1 => Stm::Part(v, on, paths.remove(0)),
                _ => Stm::Select(v, on, c.alts.iter().map(|a| a.tests.clone()).zip(paths).collect()),
            })
            .collect()
    }

    fn is_open(&self, t: &Test) -> bool {
        matches!(t, Test::Enum { ty, .. } if (self.open)(*ty))
    }

    /// Try the clauses one after the other. `sure`: one of them applies; otherwise the code goes on at
    /// its end if none does, and an arm that is done leaves `block` instead, if there is one (None
    /// inside: it is not needed yet).
    fn chain(&mut self, m: &'f Match, cs: &[Clause], sure: bool, to: Dest<'f>, block: &mut Option<Option<usize>>) -> Code_<'f> {
        let Some((c, rest)) = cs.split_first() else {
            return if sure { vec![Stm::Unreachable] } else { vec![] };
        };
        let arm = &m.arms[c.arm];
        let mut tests = if c.always() { vec![] } else { c.tests.clone() };
        if sure && rest.is_empty() && arm.guard.is_none() {
            // Only what shows that the value is none of its type
            tests.iter_mut().for_each(|t| t.retain(|(_, t)| self.is_open(t)));
            if tests.iter().any(|t| t.is_empty()) {
                tests.clear();
            }
        }
        let tests = (!tests.is_empty()).then_some(Cond::Tests { on: &m.on, any: tests });
        let mut before = self.binds(c, &m.on);
        let mut body = self.block(&arm.body, to);
        let guard = match &arm.guard {
            None => None,
            Some(g) => {
                let End::Yield(xs) = &g.end else {
                    // It never comes to its value
                    before.extend(self.block(g, Dest::Fun));
                    let Some(t) = tests else { return before };
                    return branch(t, before, self.chain(m, rest, sure, to, block));
                };
                g.stmts.iter().for_each(|s| self.stmt(s, &mut before));
                Some(Cond::Is(Value::Atom(&xs[0])))
            }
        };
        if let (Some(b), true) = (block.as_mut(), falls(&body)) {
            body.push(Stm::Break(self.number(b)));
        }
        let cond = match (tests, guard) {
            // What the guard needs is only there after the tests
            (Some(t), Some(g)) if !before.is_empty() => {
                let mut own = None;
                if falls(&body) {
                    body.push(Stm::Break(self.number(&mut own)));
                }
                before.push(Stm::If(vec![(g, body)], vec![]));
                let mut out = vec![Stm::If(vec![(t, before)], vec![])];
                out.extend(self.chain(m, rest, sure, to, block));
                return match own {
                    Some(l) => vec![Stm::Block(l, out)],
                    None => out,
                };
            }
            (Some(t), Some(g)) => Cond::And(Box::new(t), Box::new(g)),
            (Some(t), None) => {
                before.extend(body);
                return branch(t, before, self.chain(m, rest, sure, to, block));
            }
            (None, Some(g)) => g,
            (None, None) => {
                before.extend(body);
                return before;
            }
        };
        before.extend(branch(cond, body, self.chain(m, rest, sure, to, block)));
        before
    }

    /// The number of a block, which is given when it is needed
    fn number(&mut self, block: &mut Option<usize>) -> usize {
        *block.get_or_insert_with(|| {
            self.blocks += 1;
            self.blocks - 1
        })
    }

    fn switch(&mut self, m: &'f Match, s: &matching::Switch, to: Dest<'f>) -> Code_<'f> {
        let on = &m.on[s.on];
        let mut cases = s.cases.clone();
        let mut default = s.default.clone();
        // Whether some clause of the case always applies
        let sure = |cs: &[Clause]| cs.last().is_some_and(|c| c.always() && m.arms[c.arm].guard.is_none());
        let mut goes_on = !default.is_empty() && !cases.iter().all(|(_, cs)| sure(cs));
        let open = cases.iter().any(|(ts, _)| self.is_open(&ts[0]));
        let returns = matches!(to, Dest::Fun) && self.exit == Exit::Return;
        if goes_on && !returns && default.len() == 1 && sure(&default) && matching::small(&m.arms[default[0].arm]) {
            // Better than a jump
            cases.iter_mut().filter(|(_, cs)| !sure(cs)).for_each(|(_, cs)| cs.push(default[0].clone()));
            goes_on = false;
        }
        if !goes_on && !open && s.covers(self.plan.types()) {
            default.clear();
        }
        // The default comes after the `switch`, and the cases that are done jump past it
        let mut block = goes_on.then_some(None);
        let last = default.is_empty();
        let mut arms: Vec<(Vec<Test>, Code_<'f>)> =
            cases.into_iter().map(|(ts, cs)| (ts, self.chain(m, &cs, last || sure(&cs), to, &mut block))).collect();
        let (other, after) = match (default.is_empty(), goes_on) {
            (true, _) => (open.then(|| vec![Stm::Unreachable]), vec![]),
            (false, false) => (Some(self.chain(m, &default, true, to, &mut None)), vec![]),
            (false, true) => (Some(vec![]), self.chain(m, &default, true, to, &mut None)),
        };
        let test = |ts: &[Test]| Cond::Tests { on: &m.on, any: vec![vec![(Path { on: s.on, steps: vec![] }, ts[0].clone())]] };
        let other = if s.covers(self.plan.types()) && !open { None } else { other };
        let mut out = match (&arms[..], other) {
            ([_], None) => arms.remove(0).1,
            ([(ts, _)], Some(other)) if ts.len() == 1 => branch(test(ts), arms.remove(0).1, other),
            ([(ts, _), _], None) if ts.len() == 1 => {
                let first = arms.remove(0).1;
                let ts = &s.cases[0].0;
                branch(test(ts), first, arms.remove(0).1)
            }
            ([_, (ts, _)], None) if ts.len() == 1 => {
                let first = arms.remove(0).1;
                let ts = &s.cases[1].0;
                branch(Cond::Not(Box::new(test(ts))), first, arms.remove(0).1)
            }
            (_, other) => vec![Stm::Switch { on, cases: arms, default: other }],
        };
        out.extend(after);
        match block {
            Some(Some(l)) => vec![Stm::Block(l, out)],
            _ => out,
        }
    }
}

/// The variables that are not only matched on and given to a parameter that is only walked
pub fn copied(f: &Fun) -> HashSet<VarId> {
    struct Uses<'f>(&'f Fun, Vec<isize>);
    impl Uses<'_> {
        fn not(&mut self, a: &Atom) {
            a.var().iter().for_each(|v| self.1[v.index()] -= 1);
        }
    }
    impl Visit for Uses<'_> {
        fn atom(&mut self, a: &Atom) {
            a.var().iter().for_each(|v| self.1[v.index()] += 1);
        }

        fn end(&mut self, e: &End) {
            match e {
                End::Match(m) => m.on.iter().for_each(|a| self.not(a)),
                End::Again(xs) => xs.iter().filter(|(i, _)| self.0.params[*i].walked).for_each(|(_, a)| self.not(a)),
                _ => {}
            }
        }
    }
    let mut u = Uses(f, vec![0; f.vars.len()]);
    f.body.visit(&mut u);
    (0..f.vars.len()).filter(|k| u.1[*k] > 0).map(|k| VarId(k as u32)).collect()
}

/// `if (cond) a else b`, without an `else` where one block does not go on, and without empty blocks
pub fn branch<'f>(cond: Cond<'f>, a: Vec<Stm<'f>>, mut b: Vec<Stm<'f>>) -> Vec<Stm<'f>> {
    if b.is_empty() || (!falls(&a) && !a.is_empty()) {
        let mut out = vec![Stm::If(vec![(cond, a)], vec![])];
        out.append(&mut b);
        return out;
    }
    if a.is_empty() || !falls(&b) {
        let mut out = vec![Stm::If(vec![(Cond::Not(Box::new(cond)), b)], vec![])];
        out.extend(a);
        return out;
    }
    if let [Stm::If(..)] = &b[..] {
        let Some(Stm::If(mut arms, other)) = b.pop() else { unreachable!() };
        arms.insert(0, (cond, a));
        return vec![Stm::If(arms, other)];
    }
    vec![Stm::If(vec![(cond, a)], b)]
}
