//! For the tests of `crate::emit`: runs a function as a backend would print it, with the operations
//! where `nest` puts them, and the statements of `flow` (with native patterns: the code as it is).
//! Where a target does not define the order of operands, the last one goes first.

use super::*;
use crate::emit::flow::{self, Cond, Exit, Stm, Value};
use crate::emit::matching::{Path, Step, Test};
use crate::emit::{moves, nest, Conditional, Def, EffectsInExpr, Move, NestPolicy, Place, Plan};

struct Run<'a> {
    m: &'a Model,
    f: &'a Fun,
    plan: Plan<'a>,
    policy: &'a NestPolicy,
    /// None: the variable has no value yet, or is printed in place
    vars: Vec<Option<Val>>,
    held: Vec<Option<Val>>,
    here: Loc,
    rhs: Rhs<'a>,
    /// The value that `Stm::Result` gives
    result: Option<Val>,
}

enum Flow {
    Yield(Vec<Val>),
    Again,
    /// The end of the statements
    On,
    Break(usize),
}

/// The value of function `k`
pub fn run(m: &Model, k: usize, policy: &NestPolicy, args: Vec<Val>, here: Loc, rhs: Rhs) -> Res<Val> {
    let f = &m.code.funs[k];
    let mut r = Run { m, f, plan: nest(&m.code, f, policy), policy, vars: vec![None; f.vars.len()], held: vec![None; f.params.len()], here, rhs, result: None };
    for (p, a) in f.params.iter().zip(args) {
        r.vars[p.var.index()] = Some(a);
    }
    // Whether a value is given at the end does not change what the function does
    let exit = if f.loops { Exit::Return } else { Exit::Fall };
    let stms = (!policy.native).then(|| [exit, Exit::Return].map(|exit| flow::flow(f, &r.plan, policy, exit, &|ty| policy.open_enums && ty % 2 == 0)));
    loop {
        r.result = None;
        let done = match &stms {
            None => r.block(&f.body)?,
            Some(stms) => r.stms(&stms[here.start.offset % 2])?,
        };
        match done {
            Flow::Yield(xs) => return Ok(xs.into_iter().next().unwrap_or(Val::Unit)),
            // The variables of one round are gone in the next
            Flow::Again => (0..f.vars.len()).filter(|v| !f.params.iter().any(|p| p.var.index() == *v)).for_each(|v| r.vars[v] = None),
            Flow::On => return Ok(r.result.take().unwrap_or(Val::Unit)),
            Flow::Break(_) => unreachable!("a break without its block"),
        }
    }
}

impl<'a> Run<'a> {
    fn atom(&self, a: &Atom, depth: usize) -> Res<Val> {
        Ok(match a {
            Atom::Here => Val::Loc(self.here),
            Atom::RhsLoc(j) => Val::Loc(self.rhs[*j]),
            Atom::Lit(Lit::MapEmpty(_)) => Val::Map(map::Map::new()),
            Atom::Lit(l) => constant(l),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => {
                self.vars[v.index()].clone().unwrap_or_else(|| panic!("{} has no value", self.f.vars[v.index()].name))
            }
            Atom::Var(v) => {
                assert!(depth <= self.policy.max_depth as usize, "an expression is too deep");
                match self.plan.def(*v) {
                    Def::Param => unreachable!(),
                    Def::Op(op) => self.op(op, depth + 1)?,
                    Def::Join(e) => self.conditional(e, depth + 1)?,
                    Def::Part(on, path) => self.part(on, path.as_ref().unwrap(), depth + 1)?,
                }
            }
        })
    }

    /// Operands in the order of the target
    fn atoms(&self, xs: &[&Atom], depth: usize) -> Res<Vec<Val>> {
        if self.policy.effects == EffectsInExpr::LeftToRight {
            return xs.iter().map(|a| self.atom(a, depth)).collect();
        }
        let mut out = xs.iter().rev().map(|a| self.atom(a, depth)).collect::<Res<Vec<_>>>()?;
        out.reverse();
        Ok(out)
    }

    fn op(&self, op: &Op, depth: usize) -> Res<Val> {
        let vals = self.atoms(&op.atoms(), depth)?;
        if let Op::Call { fun, .. } = op {
            let mut args = vals;
            let Some(Val::Loc(at)) = args.pop() else { unreachable!() };
            return run(self.m, fun.index(), self.policy, args, at, &[]);
        }
        let mut op = op.clone();
        op.atoms_mut().into_iter().enumerate().for_each(|(k, a)| *a = Atom::Var(VarId(k as u32)));
        self.m.op(&op, &Frame { proc: &self.m.procs[0], base: 0, here: self.here }, self.rhs, &vals)
    }

    fn conditional(&self, e: &End, depth: usize) -> Res<Val> {
        match e {
            End::Yield(xs) => self.atom(&xs[0], depth),
            End::If { cond, then, else_ } => {
                let b = if matches!(self.atom(cond, depth)?, Val::Bool(true)) { then } else { else_ };
                assert!(self.plan.no_statements(b));
                self.conditional(&b.end, depth + 1)
            }
            _ => unreachable!("no expression"),
        }
    }

    fn part(&self, on: &[Atom], p: &Path, depth: usize) -> Res<Val> {
        let mut v = self.atom(&on[p.on], depth)?;
        for s in &p.steps {
            v = match (s, &v) {
                (Step::Arg { ctor, arg, .. }, Val::Ctor { ctor: c, args, .. }) => {
                    assert_eq!(ctor, c, "an argument of another constructor");
                    args[*arg].clone()
                }
                (Step::Field { field, .. }, Val::Record { fields, .. }) => fields[*field].clone(),
                (Step::Part(k), Val::Tuple(xs)) => xs[*k].clone(),
                (Step::Item(k), Val::List(xs)) => xs[*k].clone(),
                (Step::Rest(k), Val::List(xs)) => Val::List(xs.skip(*k)),
                (Step::Inner, Val::Option(Some(x))) => (**x).clone(),
                (s, v) => panic!("no {:?} in {:?}", s, v),
            };
        }
        Ok(v)
    }

    fn block(&mut self, b: &Block) -> Res<Flow> {
        for s in &b.stmts {
            self.stmt(s)?;
        }
        self.end(&b.end)
    }

    fn values(&mut self, b: &Block) -> Res<Vec<Val>> {
        match self.block(b)? {
            Flow::Yield(xs) => Ok(xs),
            _ => unreachable!("a jump out of an inner block"),
        }
    }

    fn stmt(&mut self, s: &Stmt) -> Res<()> {
        match s {
            Stmt::Let { var, op } => {
                if self.plan.place(*var) == Place::Name {
                    self.vars[var.index()] = Some(self.op(op, 0)?);
                }
            }
            Stmt::Do(op) => drop(self.op(op, 0)?),
            Stmt::Unpack { pat, of } => self.bind(std::slice::from_ref(pat), std::slice::from_ref(of))?,
            Stmt::Join { vars, end } => match vars.first() {
                Some(v) if self.plan.place(*v) == Place::InPlace => {}
                Some(v) if self.plan.is_expression(*v) => self.vars[v.index()] = Some(self.conditional(end, 0)?),
                v => {
                    let Flow::Yield(xs) = self.end(end)? else { unreachable!() };
                    if let Some(v) = v {
                        self.vars[v.index()] = xs.into_iter().next();
                    }
                }
            },
            Stmt::Report { level, diagnostic, detail } => {
                let level = self.level(*level, diagnostic.as_ref())?;
                if level != rt::Level::None {
                    let xs = self.values(detail)?;
                    self.record(level, diagnostic.as_ref(), &xs)?;
                }
            }
            Stmt::SetState { handler, value } => self.m.set_current(*handler, self.atom(value, 0)?),
        }
        Ok(())
    }

    fn level(&self, level: Level, diagnostic: Option<&Atom>) -> Res<rt::Level> {
        let diagnostic = diagnostic.map(|d| self.atom(d, 0)).transpose()?;
        Ok(self.m.report_level(level, &diagnostic))
    }

    fn record(&self, level: rt::Level, diagnostic: Option<&Atom>, xs: &[Val]) -> Res<()> {
        let diagnostic = diagnostic.map(|d| self.atom(d, 0)).transpose()?;
        let (Val::Str(message), Val::Loc(loc)) = (&xs[0], &xs[1]) else { unreachable!() };
        self.m.reports.borrow_mut().push(rt::Report { level, diagnostic, message: message.to_string(), loc: *loc });
        Ok(())
    }

    /// The variables of patterns that match
    fn bind(&mut self, ps: &[Pat], on: &[Atom]) -> Res<()> {
        let vals = self.atoms(&on.iter().collect::<Vec<_>>(), 0)?;
        self.bind_native(ps, &vals);
        Ok(())
    }

    fn bind_native(&mut self, ps: &[Pat], vals: &[Val]) {
        let mut regs = vec![Val::Unit; self.vars.len()];
        let mut vars = vec![];
        for (p, v) in ps.iter().zip(vals) {
            bind(p, v, &mut regs);
            p.vars(&mut vars);
        }
        vars.into_iter().for_each(|v| self.vars[v.index()] = Some(regs[v.index()].clone()));
    }

    fn end(&mut self, e: &End) -> Res<Flow> {
        match e {
            End::Yield(xs) => self.atoms(&xs.iter().collect::<Vec<_>>(), 0).map(Flow::Yield),
            End::Again(xs) => {
                self.moves(&moves(self.f, &self.plan, xs))?;
                Ok(Flow::Again)
            }
            End::Fail { message, at } => {
                let xs = self.atoms(&[message, at], 0)?;
                let (Val::Str(s), Val::Loc(l)) = (&xs[0], &xs[1]) else { unreachable!() };
                Err(rt::error(s, *l))
            }
            End::If { cond, then, else_ } => {
                let b = if matches!(self.atom(cond, 0)?, Val::Bool(true)) { then } else { else_ };
                self.block(b)
            }
            End::Match(m) => self.match_(m),
        }
    }

    fn holds(&mut self, a: &Arm) -> Res<bool> {
        let Some(g) = &a.guard else { return Ok(true) };
        Ok(matches!(self.values(g)?[0], Val::Bool(true)))
    }

    fn moves(&mut self, ms: &[Move]) -> Res<()> {
        for m in ms {
            match m {
                Move::Set(i, a) => self.vars[self.f.params[*i].var.index()] = Some(self.atom(a, 0)?),
                Move::Hold(i, a) => self.held[*i] = Some(self.atom(a, 0)?),
                Move::Take(i) => self.vars[self.f.params[*i].var.index()] = self.held[*i].take(),
            }
        }
        Ok(())
    }

    fn match_(&mut self, m: &Match) -> Res<Flow> {
        let vals = self.atoms(&m.on.iter().collect::<Vec<_>>(), 0)?;
        for a in &m.arms {
            if let Some(ps) = a.alts.iter().find(|ps| ps.iter().zip(&vals).all(|(p, v)| test(p, v))) {
                self.bind_native(ps, &vals);
                if self.holds(a)? {
                    return self.block(&a.body);
                }
            }
        }
        unreachable!("no arm matches");
    }

    // ---------------- The statements of `flow` ----------------

    fn value(&self, v: &Value) -> Res<Val> {
        match v {
            Value::Atom(a) => self.atom(a, 0),
            Value::Cond(e) => self.conditional(e, 0),
            Value::Op(op) => self.op(op, 0),
        }
    }

    fn tests(&self, tests: &[(Path, Test)], on: &[Atom]) -> Res<bool> {
        for (p, t) in tests {
            if !answer(t, &self.part(on, p, 0)?) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn cond(&self, c: &Cond) -> Res<bool> {
        Ok(match c {
            Cond::Is(v) => matches!(self.value(v)?, Val::Bool(true)),
            Cond::Tests { on, any } => {
                for tests in any {
                    if self.tests(tests, on)? {
                        return Ok(true);
                    }
                }
                false
            }
            Cond::And(a, b) => self.cond(a)? && self.cond(b)?,
            Cond::Not(c) => !self.cond(c)?,
        })
    }

    fn set(&mut self, v: VarId, x: Val) {
        assert_eq!(self.plan.place(v), Place::Name);
        self.vars[v.index()] = Some(x);
    }

    fn stms(&mut self, ss: &[Stm<'a>]) -> Res<Flow> {
        for (k, s) in ss.iter().enumerate() {
            let flow = self.stm(s)?;
            assert!(!matches!(flow, Flow::On) || flow::falls(&ss[..=k]), "{:?} goes on", s);
            if !matches!(flow, Flow::On) {
                return Ok(flow);
            }
        }
        Ok(Flow::On)
    }

    fn stm(&mut self, s: &Stm<'a>) -> Res<Flow> {
        match s {
            Stm::Let(v, op) => {
                let x = self.op(op, 0)?;
                self.set(*v, x);
            }
            Stm::Choose(v, x) | Stm::Assign(v, x) => {
                let x = self.value(x)?;
                self.set(*v, x);
            }
            Stm::Part(v, on, p) => {
                let x = self.part(on, p, 0)?;
                self.set(*v, x);
            }
            Stm::Select(v, on, alts) => {
                let (last, tested) = alts.split_last().unwrap();
                let mut path = &last.1;
                for (tests, p) in tested {
                    if self.tests(tests, on)? {
                        path = p;
                        break;
                    }
                }
                let x = self.part(on, path, 0)?;
                self.set(*v, x);
            }
            Stm::Declare(v) => self.vars[v.index()] = None,
            Stm::Do(op) => drop(self.op(op, 0)?),
            Stm::Drop(v) => drop(self.value(v)?),
            Stm::SetState(h, a) => self.m.set_current(*h, self.atom(a, 0)?),
            Stm::Report { level, diagnostic, body } => {
                if self.level(*level, *diagnostic)? != rt::Level::None {
                    return self.stms(body);
                }
            }
            Stm::Record { level, diagnostic, message, at } => {
                let xs = self.atoms(&[message, at], 0)?;
                self.record(self.level(*level, *diagnostic)?, *diagnostic, &xs)?;
            }
            Stm::If(arms, other) => {
                for (c, b) in arms {
                    if self.cond(c)? {
                        return self.stms(b);
                    }
                }
                return self.stms(other);
            }
            Stm::Switch { on, cases, default } => {
                let v = self.atom(on, 0)?;
                let b = cases.iter().find(|(ts, _)| ts.iter().any(|t| answer(t, &v))).map(|(_, b)| b).or(default.as_ref());
                return self.stms(b.expect("a switch covers all values"));
            }
            Stm::Block(l, b) => {
                return Ok(match self.stms(b)? {
                    Flow::Break(k) => {
                        assert_eq!(*l, k, "a break out of two blocks");
                        Flow::On
                    }
                    flow => flow,
                });
            }
            Stm::Break(l) => return Ok(Flow::Break(*l)),
            Stm::Return(v) => return Ok(Flow::Yield(v.iter().map(|v| self.value(v)).collect::<Res<_>>()?)),
            Stm::Result(v) => {
                assert!(self.result.is_none(), "two results");
                self.result = Some(self.value(v)?);
            }
            Stm::Again(ms) => {
                self.moves(ms)?;
                return Ok(Flow::Again);
            }
            Stm::Fail { message, at } => {
                let xs = self.atoms(&[message, at], 0)?;
                let (Val::Str(s), Val::Loc(l)) = (&xs[0], &xs[1]) else { unreachable!() };
                return Err(rt::error(s, *l));
            }
            Stm::Unreachable => unreachable!("no arm matches"),
        }
        Ok(Flow::On)
    }
}

fn answer(t: &Test, v: &Val) -> bool {
    match (t, v) {
        (Test::Ctor { ctor, .. } | Test::Enum { ctor, .. }, Val::Ctor { ctor: c, .. }) => ctor == c,
        (Test::Int(n), Val::Int(m)) => n == m,
        (Test::Str(s), Val::Str(t)) => **s == **t,
        (Test::Bool(b), Val::Bool(c)) => b == c,
        (Test::IsSome(b), Val::Option(o)) => *b == o.is_some(),
        (Test::Len { n, more }, Val::List(xs)) => if *more { xs.len() >= *n } else { xs.len() == *n },
        (t, v) => panic!("{:?} of {:?}", t, v),
    }
}

/// Policies like those of the backends, and others that are harder
pub const POLICIES: [(&str, NestPolicy); 13] = {
    const BASE: NestPolicy =
        NestPolicy { effects: EffectsInExpr::LeftToRight, int: IntModel::Wrap64, statement: |_| false, conditional: Conditional::Any, native: false, switch: |_| false, open_enums: false, max_depth: 16 };
    const HEADS: fn(&Test) -> bool = |t| !matches!(t, Test::Str(_));
    [
        ("Python", crate::backend::python::POLICY),
        ("Python with Cython", crate::backend::python::CYTHON),
        ("C", crate::backend::c::POLICY),
        ("C++", crate::backend::cpp::POLICY),
        ("Go", crate::backend::go::POLICY),
        ("Java", crate::backend::java::POLICY),
        ("OCaml", crate::backend::ocaml::policy(false)),
        ("OCaml, int64", crate::backend::ocaml::policy(true)),
        ("Rust", crate::backend::rust::POLICY),
        ("TypeScript", crate::backend::ts::POLICY),
        ("nothing nested", BASE.flat()),
        ("shallow", NestPolicy { effects: EffectsInExpr::One, max_depth: 2, ..BASE }),
        ("checked", NestPolicy { int: IntModel::Checked63, statement: |op| matches!(op, Op::Concat(_) | Op::List(_) | Op::Some(_)), switch: HEADS, max_depth: 63, ..BASE }),
    ]
};
