//! Three views of a `Match`, for targets with different means:
//!
//! - native pattern matching (OCaml, Rust): the arms as they are, `Match::arms`;
//! - `switch`: a decision on the head of one value, then the tests that are left;
//! - `chain`: tests one arm after the other, for all others.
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

#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    /// The alternatives of each arm. The last arm has no guard, and needs no tests if it has one
    /// alternative
    pub arms: Vec<Vec<Case>>,
    /// The parts of the values that the tests of more than one arm look at, or into, so that naming
    /// them saves work. A path comes after those it goes through. It may only be followed where the
    /// tests of an arm that uses it have come to it.
    pub shared: Vec<Path>,
}

pub fn chain(m: &Match) -> Chain {
    let arms: Vec<Vec<Case>> = m.arms.iter().map(|a| a.alts.iter().map(|ps| case(ps)).collect()).collect();
    let mut seen: Vec<(Path, usize, bool)> = vec![];
    let tested = &arms[..arms.len().saturating_sub(1)];
    for (k, arm) in tested.iter().enumerate() {
        for (path, _) in arm.iter().flat_map(|c| &c.tests).filter(|(p, _)| !p.steps.is_empty()) {
            match seen.iter_mut().find(|(p, ..)| p == path) {
                Some((_, first, twice)) => *twice |= *first != k,
                None => seen.push((path.clone(), k, false)),
            }
        }
    }
    let mut shared: Vec<Path> = seen.into_iter().filter(|(_, _, twice)| *twice).map(|(p, ..)| p).collect();
    shared.sort_by_key(|p| p.steps.len());
    Chain { arms, shared }
}

/// A decision on the head of one value
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    /// The number of the value in `Match::on`
    pub on: usize,
    /// By head, in the order of their first arms. If no row of a head applies, go on with `default`
    pub cases: Vec<(Test, Vec<Row>)>,
    /// The rows that do not look at the head, after all the others
    pub default: Vec<Row>,
}

/// An alternative of an arm, without the test of the head
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub arm: usize,
    pub alt: usize,
    pub case: Case,
}

/// None: no value decides first in every arm, or one that does not look at it comes before others
pub fn switch(m: &Match) -> Option<Switch> {
    let rows = m.arms.iter().enumerate().flat_map(|(arm, a)| a.alts.iter().enumerate().map(move |(alt, ps)| Row { arm, alt, case: case(ps) }));
    let mut out: Option<Switch> = None;
    let mut default: Vec<Row> = vec![];
    for mut row in rows {
        let on = out.as_ref().map(|s| s.on);
        let head = row.case.tests.iter().position(|(p, t)| p.steps.is_empty() && !matches!(t, Test::Len { .. }) && on.is_none_or(|on| on == p.on));
        // Without a test of the head there is none of its parts either
        let Some(k) = head else {
            default.push(row);
            continue;
        };
        if !default.is_empty() {
            return None;
        }
        let (path, test) = row.case.tests.remove(k);
        let s = out.get_or_insert(Switch { on: path.on, cases: vec![], default: vec![] });
        match s.cases.iter_mut().find(|(t, _)| *t == test) {
            Some((_, rows)) => rows.push(row),
            None => s.cases.push((test, vec![row])),
        }
    }
    out.map(|s| Switch { default, ..s })
}

/// How often the tests and variables read value `on` of the match, as a chain
pub fn reads(m: &Match, on: usize) -> usize {
    let last = m.arms.len() - 1;
    let of = |k: usize, c: Case| {
        let tests = if k == last && m.arms[k].alts.len() == 1 { 0 } else { c.tests.iter().filter(|(p, _)| p.on == on).count() };
        tests + c.binds.iter().filter(|(_, p)| p.on == on).count()
    };
    m.arms.iter().enumerate().map(|(k, a)| a.alts.iter().map(|ps| of(k, case(ps))).sum::<usize>()).sum()
}
