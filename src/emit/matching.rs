//! Three views of a `Match`, for targets with different means:
//!
//! - native pattern matching (OCaml, Rust): the arms as they are, `Match::arms`;
//! - `switch`: a decision on the head of one value, then the tests that are left;
//! - `chain`: tests one arm after the other, for all others.
//!
//! `flow` puts the last two together with the bodies of the arms.
//!
//! The parts of the values that patterns look at are `Path`s from the values matched on.

use crate::ir::code::*;

/// The way to a part of a value matched on
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Path {
    /// The number of the value in `Match::on` (0 for an `Unpack`)
    pub on: usize,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// An argument of a value known to have this constructor
    Arg { ty: usize, ctor: usize, arg: usize },
    /// A field of a record
    Field { ty: usize, field: usize },
    /// A part of a tuple
    Part(usize),
    /// An element of a list known to be long enough
    Item(usize),
    /// The list without the first elements
    Rest(usize),
    /// What is in a `Some`
    Inner,
}

/// A question about one value, whose parts are not looked at
#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    Ctor { ty: usize, ctor: usize },
    Enum { ty: usize, ctor: usize },
    Int(i64),
    Str(String),
    Bool(bool),
    /// An option
    IsSome(bool),
    /// A list has just this length, or at least
    Len { n: usize, more: bool },
}

/// An alternative of an arm: if the tests succeed, in this order, the variables have these values.
/// The path of a test is only valid if the tests before it succeed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Case {
    pub tests: Vec<(Path, Test)>,
    pub binds: Vec<(VarId, Path)>,
}

/// The case of a pattern for each value matched on
pub fn case(pats: &[Pat]) -> Case {
    let mut out = Case::default();
    for (on, p) in pats.iter().enumerate() {
        walk(p, Path { on, steps: vec![] }, &mut out);
    }
    out
}

fn walk(p: &Pat, at: Path, out: &mut Case) {
    let step = |s: Step| {
        let mut steps = at.steps.clone();
        steps.push(s);
        Path { on: at.on, steps }
    };
    match p {
        Pat::Any => {}
        Pat::Bind(v, p) => {
            out.binds.push((*v, at.clone()));
            walk(p, at, out);
        }
        Pat::Int(n) => out.tests.push((at, Test::Int(*n))),
        Pat::Str(s) => out.tests.push((at, Test::Str(s.clone()))),
        Pat::Bool(b) => out.tests.push((at, Test::Bool(*b))),
        Pat::Enum { ty, ctor } => out.tests.push((at, Test::Enum { ty: *ty, ctor: *ctor })),
        Pat::Ctor { ty, ctor, args } => {
            out.tests.push((at.clone(), Test::Ctor { ty: *ty, ctor: *ctor }));
            for (arg, p) in args.iter().enumerate() {
                walk(p, step(Step::Arg { ty: *ty, ctor: *ctor, arg }), out);
            }
        }
        Pat::Record { ty, fields } => fields.iter().enumerate().for_each(|(field, p)| walk(p, step(Step::Field { ty: *ty, field }), out)),
        Pat::Tuple(ps) => ps.iter().enumerate().for_each(|(k, p)| walk(p, step(Step::Part(k)), out)),
        Pat::List { items, rest } => {
            let n = items.len();
            if n > 0 || rest.is_none() {
                out.tests.push((at.clone(), Test::Len { n, more: rest.is_some() }));
            }
            items.iter().enumerate().for_each(|(k, p)| walk(p, step(Step::Item(k)), out));
            if let Some(r) = rest {
                walk(r, step(Step::Rest(n)), out);
            }
        }
        Pat::None => out.tests.push((at, Test::IsSome(false))),
        Pat::Some(p) => {
            out.tests.push((at.clone(), Test::IsSome(true)));
            walk(p, step(Step::Inner), out);
        }
    }
}

/// An arm, or some of its alternatives, as something to test for
#[derive(Clone, Debug, PartialEq)]
pub struct Clause {
    pub arm: usize,
    /// It applies if all the tests of one of these succeed (always, if one has none). The tests that
    /// are known to succeed where the clause stands are left out
    pub tests: Vec<Vec<(Path, Test)>>,
    /// The alternatives, with all their tests. The variables have the values that the first one that
    /// applies gives them
    pub alts: Vec<Case>,
}

impl Clause {
    fn new(arm: usize) -> Clause {
        Clause { arm, tests: vec![], alts: vec![] }
    }

    fn add(&mut self, tests: Vec<(Path, Test)>, alt: Case) {
        if !self.tests.contains(&tests) {
            self.tests.push(tests);
        }
        self.alts.push(alt);
    }

    /// Whether it applies without a test
    pub fn always(&self) -> bool {
        self.tests.iter().any(|t| t.is_empty())
    }

    /// The variables it binds and where their values are, by alternative; one path if all agree
    pub fn binds(&self) -> Vec<(VarId, Vec<Path>)> {
        let of = |v: VarId| self.alts.iter().map(move |c| c.binds.iter().find(|(x, _)| *x == v).expect("bound by each alternative").1.clone());
        let one = |mut ps: Vec<Path>| {
            if ps.iter().all(|p| *p == ps[0]) {
                ps.truncate(1);
            }
            ps
        };
        self.alts[0].binds.iter().map(|(v, _)| (*v, one(of(*v).collect()))).collect()
    }

    /// How often the tests and variables read value `on`. `tested`: whether the tests are made
    fn reads(&self, on: usize, tested: bool) -> usize {
        let of = |tests: &[(Path, Test)]| tests.iter().filter(|(p, _)| p.on == on).count();
        let binds = self.binds();
        // The tests are made again to find where a variable is
        let select = binds.iter().any(|(_, ps)| ps.len() > 1);
        let tests = if tested { self.tests.iter().map(|t| of(t)).sum() } else { 0 };
        let again = if select { self.alts.iter().map(|c| of(&c.tests)).sum() } else { 0 };
        tests + again + binds.iter().flat_map(|(_, ps)| ps).filter(|p| p.on == on).count()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    /// The arms, in order. The last one has no guard, and needs no tests
    pub clauses: Vec<Clause>,
    /// The parts of the values that the tests of more than one arm look at, or into, so that naming
    /// them saves work. A path comes after those it goes through. It may only be followed where the
    /// tests of an arm that uses it have come to it.
    pub shared: Vec<Path>,
}

pub fn chain(m: &Match) -> Chain {
    let clause = |(arm, a): (usize, &Arm)| {
        let mut out = Clause::new(arm);
        for ps in &a.alts {
            let c = case(ps);
            out.add(c.tests.clone(), c);
        }
        out
    };
    let clauses: Vec<Clause> = m.arms.iter().enumerate().map(clause).collect();
    let mut seen: Vec<(Path, usize, bool)> = vec![];
    for c in &clauses[..clauses.len().saturating_sub(1)] {
        for (path, _) in c.tests.iter().flatten().filter(|(p, _)| !p.steps.is_empty()) {
            match seen.iter_mut().find(|(p, ..)| p == path) {
                Some((_, first, twice)) => *twice |= *first != c.arm,
                None => seen.push((path.clone(), c.arm, false)),
            }
        }
    }
    let mut shared: Vec<Path> = seen.into_iter().filter(|(_, _, twice)| *twice).map(|(p, ..)| p).collect();
    shared.sort_by_key(|p| p.steps.len());
    Chain { clauses, shared }
}

/// A decision on the head of one value
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    /// The number of the value in `Match::on`
    pub on: usize,
    /// In the order of their first arms. The heads of a case have the same clauses. If none of them
    /// applies, go on with `default`
    pub cases: Vec<(Vec<Test>, Vec<Clause>)>,
    /// The clauses that do not look at the head, after all the others
    pub default: Vec<Clause>,
}

/// None: no value decides first in every arm, or one that does not look at it comes before others,
/// or the target does not decide by such tests (`allowed`), or there is only one to test for, or an arm would have to be printed
/// twice that is not small.
pub fn switch(m: &Match, allowed: fn(&Test) -> bool) -> Option<Switch> {
    let mut on: Option<usize> = None;
    let mut heads: Vec<(Test, Vec<Clause>)> = vec![];
    let mut default: Vec<Clause> = vec![];
    let alts = m.arms.iter().enumerate().flat_map(|(arm, a)| a.alts.iter().map(move |ps| (arm, case(ps))));
    for (arm, alt) in alts {
        let head = |(p, t): &(Path, Test)| p.steps.is_empty() && !matches!(t, Test::Len { .. }) && on.is_none_or(|on| on == p.on);
        let mut tests = alt.tests.clone();
        // Without a test of the head there is none of its parts either
        let clauses = match alt.tests.iter().position(head) {
            None => &mut default,
            Some(_) if !default.is_empty() => return None,
            Some(k) => {
                let (path, test) = tests.remove(k);
                if !allowed(&test) {
                    return None;
                }
                on = Some(path.on);
                let i = heads.iter().position(|(t, _)| *t == test).unwrap_or_else(|| {
                    heads.push((test, vec![]));
                    heads.len() - 1
                });
                &mut heads[i].1
            }
        };
        if clauses.last().is_none_or(|c| c.arm != arm) {
            clauses.push(Clause::new(arm));
        }
        clauses.last_mut().unwrap().add(tests, alt);
    }
    let mut cases: Vec<(Vec<Test>, Vec<Clause>)> = vec![];
    for (head, clauses) in heads {
        let same = |have: &[Clause]| have.len() == clauses.len() && have.iter().zip(&clauses).all(|(a, b)| a.arm == b.arm && a.tests == b.tests);
        match cases.iter_mut().find(|(_, have)| same(have)) {
            Some((heads, have)) => {
                heads.push(head);
                have.iter_mut().zip(clauses).for_each(|(a, b)| a.alts.extend(b.alts));
            }
            None => cases.push((vec![head], clauses)),
        }
    }
    let sure = |cs: &[Clause]| cs.last().is_some_and(|c| c.always() && m.arms[c.arm].guard.is_none());
    if cases.len() == 1 && !default.is_empty() && !sure(&cases[0].1) {
        // A test like the others, no decision
        return None;
    }
    let printed = |arm: usize| cases.iter().flat_map(|(_, cs)| cs).chain(&default).filter(|c| c.arm == arm).count();
    if (0..m.arms.len()).any(|k| printed(k) > 1 && !small(&m.arms[k])) {
        return None;
    }
    on.map(|on| Switch { on, cases, default })
}

/// Whether nothing is lost if an arm is printed more than once
pub fn small(a: &Arm) -> bool {
    a.guard.is_none() && a.body.stmts.is_empty() && matches!(a.body.end, End::Yield(_) | End::Again(_) | End::Fail { .. })
}

/// How often a chain of tests reads value `on` of the match. `last`: whether the last arm is tested
pub fn reads(m: &Match, on: usize, last: bool) -> usize {
    let cs = chain(m).clauses;
    cs.iter().enumerate().map(|(k, c)| c.reads(on, last || k + 1 < cs.len())).sum()
}

impl Switch {
    /// Whether every value has one of the heads
    pub fn covers(&self, types: &Types) -> bool {
        let n = self.cases.iter().map(|(ts, _)| ts.len()).sum::<usize>();
        match self.cases[0].0[0] {
            Test::Bool(_) | Test::IsSome(_) => n == 2,
            Test::Ctor { ty, .. } | Test::Enum { ty, .. } => n == types.ctors(ty).len(),
            Test::Int(_) | Test::Str(_) | Test::Len { .. } => false,
        }
    }

    /// Whether the head makes a difference; else the value is not read to decide
    pub fn decides(&self, types: &Types) -> bool {
        self.cases.len() > 1 || !self.covers(types)
    }

    /// Whether nothing but the decision reads the value it is made on
    pub fn reads_once(&self) -> bool {
        self.cases.iter().flat_map(|(_, cs)| cs).chain(&self.default).all(|c| c.reads(self.on, true) == 0)
    }
}

impl Path {
    /// The type of what is there, in a value matched on of type `on`
    pub fn ty(&self, types: &Types, on: TyId) -> TyId {
        self.steps.iter().fold(on, |t, s| s.ty(types, t))
    }
}

impl Step {
    /// The type of this part of a value of type `of`
    pub fn ty(&self, types: &Types, of: TyId) -> TyId {
        match (self, types.get(of)) {
            (Step::Arg { ty, ctor, arg }, _) => types.ctors(*ty)[*ctor].fields[*arg].ty,
            (Step::Field { ty, field }, _) => types.fields(*ty)[*field].ty,
            (Step::Part(k), Type::Tuple(ts)) => ts[*k],
            (Step::Item(_), Type::List(t)) | (Step::Inner, Type::Option(t)) => *t,
            (Step::Rest(_), _) => of,
            (s, t) => unreachable!("no {:?} in {:?}", s, t),
        }
    }
}
