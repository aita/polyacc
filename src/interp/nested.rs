//! For the tests of `crate::emit`: runs a function as a backend would print it, with the operations
//! where `nest` puts them, the matches as `matching` splits them and the jumps as `moves` orders
//! them. Where a target does not define the order of operands, the last one goes first.

use super::*;
use crate::emit::matching::{self, Case, Path, Step, Test};
use crate::emit::{moves, nest, Def, EffectsInExpr, Move, NestPolicy, Place, Plan};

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
}

enum Flow {
    Yield(Vec<Val>),
    Again,
}

/// The value of function `k`
pub fn run(m: &Model, k: usize, policy: &NestPolicy, args: Vec<Val>, here: Loc, rhs: Rhs) -> Res<Val> {
    let f = &m.code.funs[k];
    let mut r = Run { m, f, plan: nest(&m.code, f, policy), policy, vars: vec![None; f.vars.len()], held: vec![None; f.params.len()], here, rhs };
    for (p, a) in f.params.iter().zip(args) {
        r.vars[p.var.index()] = Some(a);
    }
    loop {
        match r.block(&f.body)? {
            Flow::Yield(xs) => return Ok(xs.into_iter().next().unwrap_or(Val::Unit)),
            // The variables of one round are gone in the next
            Flow::Again => (0..f.vars.len()).filter(|v| !f.params.iter().any(|p| p.var.index() == *v)).for_each(|v| r.vars[v] = None),
        }
    }
}

impl Run<'_> {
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
            Flow::Again => unreachable!("a jump out of an inner block"),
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
                v => match self.end(end)? {
                    Flow::Yield(xs) => {
                        if let Some(v) = v {
                            self.vars[v.index()] = xs.into_iter().next();
                        }
                    }
                    Flow::Again => unreachable!(),
                },
            },
            Stmt::Report { level, diagnostic, detail } => {
                let diagnostic = diagnostic.as_ref().map(|d| self.atom(d, 0)).transpose()?;
                let level = self.m.report_level(*level, &diagnostic);
                if level != rt::Level::None {
                    let xs = self.values(detail)?;
                    let (Val::Str(message), Val::Loc(loc)) = (&xs[0], &xs[1]) else { unreachable!() };
                    self.m.reports.borrow_mut().push(rt::Report { level, diagnostic, message: message.to_string(), loc: *loc });
                }
            }
            Stmt::SetState { handler, value } => self.m.set_current(*handler, self.atom(value, 0)?),
        }
        Ok(())
    }

    /// The variables of patterns that match
    fn bind(&mut self, ps: &[Pat], on: &[Atom]) -> Res<()> {
        if self.policy.native {
            let vals = self.atoms(&on.iter().collect::<Vec<_>>(), 0)?;
            self.bind_native(ps, &vals);
            return Ok(());
        }
        self.bind_case(&matching::case(ps), on)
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

    fn bind_case(&mut self, c: &Case, on: &[Atom]) -> Res<()> {
        for (v, p) in &c.binds {
            if self.plan.place(*v) == Place::Name {
                self.vars[v.index()] = Some(self.part(on, p, 0)?);
            }
        }
        Ok(())
    }

    fn end(&mut self, e: &End) -> Res<Flow> {
        match e {
            End::Yield(xs) => self.atoms(&xs.iter().collect::<Vec<_>>(), 0).map(Flow::Yield),
            End::Again(xs) => {
                for m in moves(self.f, &self.plan, xs) {
                    match m {
                        Move::Set(i, a) => self.vars[self.f.params[i].var.index()] = Some(self.atom(&a, 0)?),
                        Move::Hold(i, a) => self.held[i] = Some(self.atom(&a, 0)?),
                        Move::Take(i) => self.vars[self.f.params[i].var.index()] = self.held[i].take(),
                    }
                }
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

    fn tests(&self, tests: &[(Path, Test)], on: &[Atom]) -> Res<bool> {
        for (p, t) in tests {
            if !answer(t, &self.part(on, p, 0)?) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn match_(&mut self, m: &Match) -> Res<Flow> {
        if self.policy.native {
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
        if let Some(s) = matching::switch(m).filter(|s| s.cases.iter().all(|(t, _)| (self.policy.switch)(t))) {
            let v = self.atom(&m.on[s.on], 0)?;
            let rows = s.cases.iter().find(|(t, _)| answer(t, &v)).map_or(&[][..], |(_, rows)| rows);
            for r in rows.iter().chain(&s.default) {
                if self.tests(&r.case.tests, &m.on)? {
                    self.bind_case(&r.case, &m.on)?;
                    if self.holds(&m.arms[r.arm])? {
                        return self.block(&m.arms[r.arm].body);
                    }
                }
            }
            unreachable!("no row of the switch matches");
        }
        let c = matching::chain(m);
        for (k, (a, cases)) in m.arms.iter().zip(&c.arms).enumerate() {
            for case in cases {
                let sure = k + 1 == m.arms.len() && cases.len() == 1;
                if sure || self.tests(&case.tests, &m.on)? {
                    self.bind_case(case, &m.on)?;
                    if self.holds(a)? {
                        return self.block(&a.body);
                    }
                }
            }
        }
        unreachable!("no arm of the chain matches")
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
pub const POLICIES: [(&str, NestPolicy); 9] = {
    const BASE: NestPolicy =
        NestPolicy { effects: EffectsInExpr::LeftToRight, int: IntModel::Wrap64, statement: |_| false, conditional: true, native: false, switch: |_| false, max_depth: 16 };
    const HEADS: fn(&Test) -> bool = |t| matches!(t, Test::Ctor { .. } | Test::Enum { .. } | Test::Int(_));
    [
        ("Python", BASE),
        ("C", NestPolicy { effects: EffectsInExpr::None, statement: |op| matches!(op, Op::List(_) | Op::Some(_)), switch: HEADS, ..BASE }),
        ("Go", NestPolicy { effects: EffectsInExpr::None, conditional: false, switch: |_| true, ..BASE }),
        ("Java", NestPolicy { switch: |t| !matches!(t, Test::Bool(_) | Test::IsSome(_)), ..BASE }),
        ("OCaml", NestPolicy { effects: EffectsInExpr::One, int: IntModel::Checked63, native: true, ..BASE }),
        ("Rust", NestPolicy { native: true, ..BASE }),
        ("nothing nested", BASE.flat()),
        ("shallow", NestPolicy { effects: EffectsInExpr::One, max_depth: 2, ..BASE }),
        ("checked", NestPolicy { int: IntModel::Checked63, statement: |op| matches!(op, Op::Concat(_)), switch: HEADS, max_depth: 63, ..BASE }),
    ]
};
