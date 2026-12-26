//! Functions and actions in Python, and in Cython for the extension module, from the lowered code:
//! `emit::flow` decides which statements there are and in which order, `emit::nest` what goes into an
//! expression; this prints them.
//!
//! Patterns look into values without casts, which are calls. So what they look into is `Any` for a type
//! checker: a variable that is only there for that is declared so, a parameter gets a second name.

use super::cython::Cython;
use super::plain::Plain;
use super::types::Cx;
use super::{py_float, py_str, tuple_body, KEYWORDS};
use crate::emit::matching::{Path, Step, Test};
use crate::emit::{flow, locals, logic, nest, operands, Cond, Conditional, Def, EffectsInExpr, Exit, Move, NestPolicy, Place, Plan, Stm, Value};
use crate::grammar::{GSym, Production};
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// Objects are made by statements (see `Body::make`)
pub const POLICY: NestPolicy = NestPolicy {
    effects: EffectsInExpr::LeftToRight,
    int: IntModel::Wrap64,
    statement: |op| matches!(op, Op::Ctor { .. } | Op::Record { .. }),
    conditional: Conditional::Any,
    native: false,
    switch: |_| false,
    open_enums: false,
    max_depth: 16,
};

/// The same for the extension module, where a function makes an object
pub const CYTHON: NestPolicy = NestPolicy { statement: |_| false, ..POLICY };

/// An expression, how tightly it binds, and whether its static type is `Any`
#[derive(Clone, Debug)]
struct E {
    s: String,
    p: u8,
    any: bool,
}

const TERNARY: u8 = 1;
const OR: u8 = 2;
const AND: u8 = 3;
const NOT: u8 = 4;
const COMPARE: u8 = 5;
const BIT_OR: u8 = 6;
const BIT_XOR: u8 = 7;
const BIT_AND: u8 = 8;
const SUM: u8 = 10;
const PRODUCT: u8 = 11;
const UNARY: u8 = 12;
const POSTFIX: u8 = 13;

fn e(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p, any: false }
}

impl E {
    /// As an operand of something that binds as tightly as `p`
    fn at(&self, p: u8) -> String {
        if self.p >= p { self.s.clone() } else { format!("({})", self.s) }
    }

    fn any(self, any: bool) -> E {
        E { any, ..self }
    }
}

/// What a `fn` takes before its own parameters: the externs, the location where its errors are, and the
/// collector of the reports, those of them that it needs. A `#[check]` function takes all, for the
/// runtime
pub struct Shape {
    pub externs: bool,
    pub loc: bool,
    pub reports: bool,
}

pub fn shape(x: &Cx, f: FunId) -> Shape {
    let check = x.p.code.checks.contains(&Some(f));
    let f = &x.p.code.fun(f).flags;
    Shape { externs: check || !f.externs.is_empty(), loc: check || f.uses_loc.holds(POLICY.int), reports: check || f.reports }
}

/// Whether code calls it: a `fn` of the spec, or a clause or the initial state of a handler
pub fn is_function(f: &Fun) -> bool {
    matches!(f.kind, FunKind::User | FunKind::Clause { .. } | FunKind::Init { .. })
}

/// The functions that others call
pub fn functions(x: &Cx, out: &mut String) {
    for (k, f) in x.p.code.funs.iter().enumerate().filter(|(_, f)| is_function(f)) {
        if x.plain.as_ref().is_some_and(|p| !p.called[k]) {
            continue;
        }
        let s = shape(x, FunId(k as u32));
        let mut b = Body::new(x, f, None);
        b.done = f.params.last().map(|p| p.var).filter(|_| x.pushes(FunId(k as u32)));
        let mut ps = vec![];
        ps.extend(s.externs.then(|| if x.plain.is_some() { "__x: Externs" } else { "__x: _t.Any" }.to_string()));
        ps.extend(s.loc.then(|| "__loc: Loc".to_string()));
        ps.extend(s.reports.then(|| "__r: _Reporter".to_string()));
        ps.extend(f.params.iter().map(|p| format!("{}: {}", b.names[p.var.index()], x.ann(f.vars[p.var.index()].ty))));
        b.function();
        let _ = write!(out, "def {}({}) -> {}:\n{}\n\n", x.fun(FunId(k as u32)), ps.join(", "), x.ann(f.ret), b.out);
    }
}

/// The values of tokens (`_Converter`)
pub fn tokens(x: &Cx, out: &mut String) {
    for id in &x.p.code.tokens {
        let f = x.p.code.fun(*id);
        let mut b = Body::new(x, f, None);
        let text = b.names[f.params[0].var.index()].clone();
        b.function();
        let externs = if x.plain.is_some() { "Externs" } else { "_t.Any" };
        let _ = write!(out, "def _k{}({}: str, __loc: Loc, __x: {}) -> {}:\n    # {}\n{}\n\n", id.0, text, externs, x.ann(f.ret), f.name, b.out);
    }
}

/// The action functions, and for each production the function that the table has. (Productions with the
/// same action share one.)
pub fn actions(x: &Cx, out: &mut String) -> Vec<String> {
    let mut names: HashMap<FunId, String> = HashMap::new();
    let mut all = vec![];
    for (p, a) in x.p.code.actions.iter().enumerate() {
        all.push(match a {
            ProdAction::Accept | ProdAction::BuilderNil => "_m_none".into(),
            ProdAction::Pick(0) => "_m_first".into(),
            ProdAction::Pick(j) => format!("_m_pick({})", j),
            ProdAction::BuilderOne => "_m_single".into(),
            ProdAction::BuilderPush { list, elem } => format!("_m_cons({}, {})", list, elem),
            ProdAction::Freeze => "_m_freeze".into(),
            ProdAction::Run(f) => match (simple(x, x.p.code.fun(*f)), names.get(f)) {
                (Some(Simple::None), _) => "_m_none".into(),
                (Some(Simple::Empty), _) => "_m_empty".into(),
                (Some(Simple::Pick(0)), _) => "_m_first".into(),
                (Some(Simple::Pick(j)), _) => format!("_m_pick({})", j),
                (None, Some(name)) => name.clone(),
                (None, None) => {
                    let name = format!("_a{}", p);
                    let fun = x.p.code.fun(*f);
                    let mut b = Body::new(x, fun, None);
                    b.function();
                    let _ = write!(
                        out,
                        "def {}(__v: list[_t.Any], __l: list[Loc], __loc: Loc, __x: _t.Any) -> {}:\n    # {}\n{}\n\n",
                        name,
                        x.ann(fun.ret),
                        x.p.g.show_prod(p, None),
                        b.out
                    );
                    names.insert(*f, name.clone());
                    name
                }
            },
        });
    }
    all
}

/// `_guard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx, out: &mut String) {
    let types = |x: &Cx| if x.plain.is_some() { ("Value", "_Host") } else { ("_t.Any", "_t.Any") };
    let mut cases = String::new();
    for (h, k) in hidden(x) {
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f, None);
        b.function();
        let (value, host) = types(x);
        let _ = write!(out, "def _g{}(__v: {}, __loc: Loc, __x: {}) -> bool:\n    # {}\n{}\n\n", k, value, host, f.name, b.out);
        let _ = write!(cases, "    if kind == {}:\n        return _g{}(v, loc, x)\n", h, k);
    }
    let _ = write!(out, "def _guard(kind: int, v: {}, loc: Loc, x: _Host) -> bool:\n{}    return False\n\n\n", types(x).0, cases);
}

/// The hidden terminals and their guards
fn hidden<'a>(x: &'a Cx) -> impl Iterator<Item = (usize, usize)> + 'a {
    x.p.g.terminals.iter().enumerate().filter_map(|(h, t)| t.guarded.map(|(_, k)| (h, k)))
}

/// The same in the extension module: `run_guard`
pub fn cython_guards(x: &Cx, cy: &Cython, out: &mut String) {
    let mut cases = String::new();
    for (h, k) in hidden(x) {
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f, Some(cy));
        b.function();
        let _ = write!(out, "\ncdef object guard_{}(ty_act* a):\n    # {}\n{}\n", k, f.name, b.out);
        let _ = write!(cases, "    if kind == {}:\n        return guard_{}(a)\n", h, k);
    }
    let _ = write!(out, "\ncdef bint run_guard(int kind, ty_act* a) except -1:\n{}    return False\n\n", cases);
}

/// How a rule whose value is a list adds to the list that it has read so far: `[x, ..xs]` or `xs ++ ys`, with `xs`
/// of the same rule. In a plain module, where such an expression is a copy, the list on the stack grows
/// instead, as those of `x*` do. No other value has it, since no action gives it away
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Grows {
    /// The list on the stack is backwards
    Front,
    Back,
}

/// Of each nonterminal
fn growing(x: &Cx) -> Vec<Option<Grows>> {
    let g = x.p.g;
    let of = |n: usize| {
        let ways = g.prods_of[n].iter().map(|&p| match x.p.code.actions[p] {
            ProdAction::Run(f) => adds(&x.p.code, f, &g.prods[p]).map(|a| a.0),
            _ => None,
        });
        ways.flatten().next()
    };
    let started: Vec<GSym> = (0..g.prods.len()).filter(|&p| x.p.code.actions[p] == ProdAction::Accept).map(|p| g.prods[p].rhs[0]).collect();
    (0..g.nonterms.len()).map(|n| if started.contains(&GSym::N(n)) { None } else { of(n) }).collect()
}

/// Whether the function only adds to the value of a symbol that is of the rule itself: how, and the parameter
fn adds(code: &Code, f: FunId, p: &Production) -> Option<(Grows, VarId)> {
    struct Uses(VarId, usize);
    impl Visit for Uses {
        fn atom(&mut self, a: &Atom) {
            self.1 += (a.var() == Some(self.0)) as usize;
        }
    }
    let f = code.fun(f);
    let (Some(Stmt::Let { var, op }), End::Yield(xs)) = (f.body.stmts.last(), &f.body.end) else { return None };
    let (how, list) = match op {
        Op::Prepend(_, rest) => (Grows::Front, rest.var()?),
        Op::Prim(Prim::Append, ys) => (Grows::Back, ys[0].var()?),
        _ => return None,
    };
    let own = f.params.iter().any(|x| x.var == list && matches!(x.source, ParamSource::Rhs(j) if p.rhs[j] == GSym::N(p.lhs)));
    let mut uses = Uses(list, 0);
    f.body.visit(&mut uses);
    (own && uses.1 == 1 && matches!(xs[..], [Atom::Var(v)] if v == *var)).then_some((how, list))
}

/// The action functions of a plain module (see `plain`), and which one each production has. They take and
/// return the values in their wrappers
pub fn plain_actions(x: &Cx, pl: &Plain, out: &mut String) -> Vec<String> {
    let mut names: HashMap<(FunId, Vec<usize>, Option<Grows>), String> = HashMap::new();
    let mut done: HashSet<String> = HashSet::new();
    let mut all = vec![];
    let grows = growing(x);
    let host = if x.p.c.has_effects() { "_Host" } else { "Externs" };
    for (p, a) in x.p.code.actions.iter().enumerate() {
        let prod = &x.p.g.prods[p];
        let list = x.p.nonterms[prod.lhs];
        let grown = grows[prod.lhs];
        // The symbols whose lists are backwards
        let backwards: Vec<usize> = (0..prod.rhs.len()).filter(|&j| matches!(prod.rhs[j], GSym::N(n) if grows[n] == Some(Grows::Front))).collect();
        let mut make = |name: String, body: &dyn Fn() -> String| {
            if done.insert(name.clone()) {
                let _ = write!(out, "def {}(__v: list[Value], __l: list[Loc], __loc: Loc, __x: {}) -> Value:\n{}\n\n", name, host, body());
            }
            name
        };
        let elem = |j: usize| match x.types().get(list) {
            Type::List(t) => pl.get(*t, &format!("__v[{}]", j)) + if backwards.contains(&j) { "[::-1]" } else { "" },
            t => unreachable!("{:?} is no list", t),
        };
        let pick = |j: usize| move || format!("    return __v[{}]\n", j);
        let name = match a {
            ProdAction::Accept | ProdAction::Freeze => make("_p_pick_0".into(), &pick(0)),
            ProdAction::Pick(j) if backwards.contains(j) != (grown == Some(Grows::Front)) => {
                make(format!("_p_turn_{}_{}", j, pl.id(list)), &|| format!("    return {}\n", pl.wrap(list, &format!("{}[::-1]", pl.get(list, &format!("__v[{}]", j))))))
            }
            // (A list that grows must be of its own)
            ProdAction::Pick(j) if grown == Some(Grows::Back) => {
                make(format!("_p_copy_{}_{}", j, pl.id(list)), &|| format!("    return {}\n", pl.wrap(list, &format!("{}[:]", pl.get(list, &format!("__v[{}]", j))))))
            }
            ProdAction::Pick(j) => make(format!("_p_pick_{}", j), &pick(*j)),
            ProdAction::BuilderNil => make(format!("_p_empty_{}", pl.id(list)), &|| format!("    return {}\n", pl.wrap(list, "[]"))),
            ProdAction::BuilderOne => make(format!("_p_single_{}{}", pl.id(list), if backwards.contains(&0) { "_turned" } else { "" }), &|| format!("    return {}\n", pl.wrap(list, &format!("[{}]", elem(0))))),
            ProdAction::BuilderPush { list: l, elem: j } => make(format!("_p_push_{}_{}_{}{}", l, j, pl.id(list), if backwards.contains(j) { "_turned" } else { "" }), &|| {
                format!("    {}.append({})\n    return __v[{}]\n", pl.get(list, &format!("__v[{}]", l)), elem(*j), l)
            }),
            ProdAction::Run(f) => match names.get(&(*f, backwards.clone(), grown)) {
                Some(name) => name.clone(),
                None => {
                    let mut b = Body::new(x, x.p.code.fun(*f), None);
                    b.backwards = backwards.clone();
                    b.grows = grown.map(|how| (how, adds(&x.p.code, *f, prod).filter(|a| a.0 == how).map(|a| a.1)));
                    b.function();
                    let name = make(format!("_p_action_{}", p), &|| format!("    # {}\n{}", x.p.g.show_prod(p, None), b.out));
                    names.insert((*f, backwards.clone(), grown), name.clone());
                    name
                }
            },
        };
        all.push(name);
    }
    all
}

/// The functions and actions of the extension module
pub fn cython_function(x: &Cx, cy: &Cython, id: FunId, out: &mut String) {
    let f = x.p.code.fun(id);
    let s = shape(x, id);
    let mut b = Body::new(x, f, Some(cy));
    let params: Vec<String> = f.params.iter().map(|p| b.names[p.var.index()].clone()).collect();
    b.function();
    let own: Vec<String> = [(s.loc, "loc"), (s.reports, "reporter")].into_iter().filter(|x| x.0).map(|x| x.1.to_string()).chain(params).collect();
    let declared: String = own.iter().map(|p| format!(", object {}", p)).collect();
    let _ = write!(out, "\ncdef inline object fn_{}(ty_act* a{}):  # {}\n", id.0, declared, f.name);
    if x.deep[id.index()] {
        let args: Vec<String> = s.externs.then(|| "externs(a)".to_string()).into_iter().chain(own.clone()).collect();
        let _ = write!(out, "    if a.depth >= FN_DEPTH:\n        return deep({}, ({}))\n    a.depth += 1\n", py_str(&x.fun(id)), tuple_body(&args));
    }
    let _ = writeln!(out, "{}", b.out);
}

pub fn cython_action(x: &Cx, cy: &Cython, p: usize, f: &Fun, out: &mut String) {
    let mut b = Body::new(x, f, Some(cy));
    b.function();
    let _ = write!(out, "\ncdef object act_{}(ty_act* a):\n    # {}\n{}\n", p, x.p.g.show_prod(p, None), b.out);
}

/// An action that the runtime has a function for
pub enum Simple {
    None,
    Empty,
    /// The value of this symbol, as it is
    Pick(usize),
}

pub fn simple(x: &Cx, f: &Fun) -> Option<Simple> {
    match (&f.body.stmts[..], &f.body.end) {
        ([], End::Yield(xs)) => match xs[..] {
            [Atom::Lit(Lit::None(_))] => Some(Simple::None),
            [Atom::Lit(Lit::Nil(_))] => Some(Simple::Empty),
            _ => None,
        },
        ([Stmt::Let { op: Op::Some(Atom::Var(of)), .. }], _) if !x.wraps(f.ret) => {
            let p = f.params.iter().find(|p| p.var == *of)?;
            if let ParamSource::Rhs(j) = p.source { Some(Simple::Pick(j)) } else { None }
        }
        _ => None,
    }
}

/// Something computed once for several tests, before the first
#[derive(Clone, Copy, PartialEq, Debug)]
enum Known {
    /// The value itself
    Value,
    /// Its class
    Tag,
    /// Its length
    Len,
}

/// The value that is given a part of
enum To {
    New(VarId),
    Old(VarId),
    Return,
}

/// A read of a variable, or of a part of it (for a test)
struct Read {
    var: VarId,
    steps: Vec<Step>,
    test: Option<Test>,
}

impl Read {
    /// Whether the static type of the variable does not have the part
    fn untyped(&self) -> bool {
        untyped(&self.steps, self.test.as_ref())
    }
}

fn untyped(steps: &[Step], test: Option<&Test>) -> bool {
    steps.iter().any(|s| matches!(s, Step::Arg { .. } | Step::Inner)) || matches!(test, Some(Test::Ctor { .. } | Test::Enum { .. }))
}

struct Body<'a> {
    x: &'a Cx<'a>,
    f: &'a Fun,
    /// For the extension module
    cy: Option<&'a Cython>,
    plan: Plan<'a>,
    /// Of the variables; empty for those that are printed in place
    names: Vec<String>,
    out: String,
    indent: usize,
    /// All names so far
    used: RefCell<HashSet<String>>,
    /// The variables that are `Any`, since patterns look into them; a parameter has another name for that
    any: Vec<bool>,
    views: HashMap<VarId, String>,
    /// What `match`es computed, for the statements that follow
    shared: Vec<(VarId, Vec<Step>, Known, String)>,
    /// The variable of a value that is matched on and is none itself
    subjects: Vec<(*const Atom, String)>,
    /// Statements to print before the one that is being made
    before: RefCell<Vec<String>>,
    /// The variable of the level of the report around this place
    level: String,
    /// In a plain module, the rests of lists that are only walked, as a rest is a copy there: the list, the
    /// variable with the start, and how many more elements are not in it
    rests: HashMap<VarId, (String, String, usize)>,
    /// The variables that need a value of their own, if they are such rests
    copied: HashSet<VarId>,
    /// In a function of a plain module that makes the list of a comprehension: the parameter with that list
    done: Option<VarId>,
    /// In an action of a plain module: the symbols whose lists are backwards on the stack
    backwards: Vec<usize>,
    /// and, if the list that it makes grows there, how, and the parameter that it is added to
    grows: Option<(Grows, Option<VarId>)>,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun, cy: Option<&'a Cython>) -> Body<'a> {
        let plan = nest(&x.p.code, f, &if cy.is_some() || x.plain.is_some() { CYTHON } else { POLICY }.or_flat());
        let legal = |s: &str| {
            if cy.is_some() {
                // No other name of the extension module starts so
                format!("u_{}", s)
            } else if KEYWORDS.contains(&s) {
                format!("{}_", s)
            } else if s.starts_with("_mk_") || s.starts_with("_fn_") || x.plain.is_some() && (s.starts_with("_p_") || s.starts_with("V_") || s.starts_with("Map_") && !s.ends_with('_')) {
                format!("u{}", s)
            } else {
                s.to_string()
            }
        };
        let names = locals(f, &plan, &legal, &|s| x.taken.contains(s));
        let used = names.iter().cloned().collect();
        Body {
            x,
            f,
            cy,
            plan,
            names,
            out: String::new(),
            indent: 1,
            used: RefCell::new(used),
            any: vec![false; f.vars.len()],
            views: HashMap::new(),
            shared: vec![],
            subjects: vec![],
            before: RefCell::default(),
            level: String::new(),
            rests: HashMap::new(),
            copied: if x.plain.is_some() { flow::copied(f) } else { HashSet::new() },
            done: None,
            backwards: vec![],
            grows: None,
        }
    }

    fn line(&mut self, s: impl AsRef<str>) {
        for l in self.before.take() {
            let _ = writeln!(self.out, "{}{}", "    ".repeat(self.indent), l);
        }
        let _ = writeln!(self.out, "{}{}", "    ".repeat(self.indent), s.as_ref());
    }

    /// A new variable, `_s` or the like
    fn fresh(&self, base: &str) -> String {
        let base = &if self.cy.is_some() { format!("u{}", base) } else { base.to_string() };
        let mut used = self.used.borrow_mut();
        let name = (1..).map(|k| if k == 1 { base.to_string() } else { format!("{}_{}", base, k) });
        let name = name.into_iter().find(|n| !used.contains(n) && !self.x.taken.contains(n)).unwrap();
        used.insert(name.clone());
        name
    }

    /// The name of a function of the runtime: `_x` in Python, `x` in the extension
    fn rt(&self, name: &'static str) -> &'static str {
        if self.cy.is_some() { name.trim_start_matches('_') } else { name }
    }

    /// The whole body
    fn function(&mut self) {
        let f = self.f;
        let stms = flow(f, &self.plan, &POLICY, Exit::Return, &|_| false);
        let reads = self.reads(&stms);
        let dynamic = self.dynamic();
        for r in reads.iter().filter(|r| dynamic && r.untyped()) {
            self.any[r.var.index()] = true;
        }
        let mut views = vec![];
        for p in &f.params {
            let v = p.var.index();
            match p.source {
                ParamSource::Rhs(j) => match reads.iter().filter(|r| r.var == p.var).count() {
                    0 => {}
                    1 => {
                        self.names[v] = self.rhs(j, self.ty(p.var));
                        self.any[v] = self.dynamic();
                    }
                    _ => self.line(format!("{} = {}", self.decl(p.var), self.rhs(j, self.ty(p.var)))),
                },
                _ if self.any[v] => {
                    self.any[v] = false;
                    let view = self.fresh("_s");
                    views.push(format!("{}: _t.Any = {}", view, self.names[v]));
                    self.views.insert(p.var, view);
                }
                _ => {}
            }
        }
        if f.loops {
            for p in f.params.iter().filter(|p| self.x.plain.is_some() && p.walked && p.assigned) {
                let name = self.names[p.var.index()].clone();
                let start = self.fresh("_i");
                self.line(format!("{} = 0  # where the rest of {} starts", start, name));
                self.rests.insert(p.var, (name, start, 0));
            }
            self.line("while True:");
            self.indent += 1;
        }
        views.into_iter().for_each(|l| self.line(l));
        self.stms(&stms);
    }

    /// The externs. With effects or guards, actions and guards get a list of them and the states
    fn externs(&self) -> &'static str {
        match self.cy {
            Some(_) => "externs(a)",
            None if self.x.p.c.has_effects() && matches!(self.f.kind, FunKind::Action | FunKind::Guard) => if self.x.plain.is_some() { "__x.externs" } else { "__x[0]" },
            None => "__x",
        }
    }

    /// The value of a symbol of the right-hand side
    fn rhs(&self, j: usize, ty: TyId) -> String {
        if self.f.kind == FunKind::Guard && self.cy.is_none() {
            return self.x.plain.as_ref().map_or("__v".into(), |pl| pl.get(ty, "__v"));
        }
        match &self.x.plain {
            _ if self.cy.is_some() => format!("V(a, {})", j),
            // (The list that this adds to is as it is)
            Some(pl) => {
                let own = matches!(self.grows, Some((_, Some(v))) if self.f.params.iter().any(|p| p.var == v && p.source == ParamSource::Rhs(j)));
                pl.get(ty, &format!("__v[{}]", j)) + if self.backwards.contains(&j) && !own { "[::-1]" } else { "" }
            }
            None => format!("__v[{}]", j),
        }
    }

    /// Whether patterns look into values that are `Any` for a type checker. (In the extension module and
    /// in plain ones each step is checked instead.)
    fn dynamic(&self) -> bool {
        self.cy.is_none() && self.x.plain.is_none()
    }

    // ---------------- What is read ----------------

    /// All that the statements read, in order
    fn reads(&self, stms: &[Stm]) -> Vec<Read> {
        let mut out = vec![];
        self.stms_reads(stms, &mut out);
        out
    }

    fn atom_reads(&self, a: &Atom, out: &mut Vec<Read>) {
        let Atom::Var(v) = a else { return };
        match self.plan.def(*v) {
            _ if self.plan.place(*v) == Place::Name => out.push(Read { var: *v, steps: vec![], test: None }),
            Def::Param => unreachable!("a parameter has a name"),
            Def::Op(op) => self.op_reads(op, out),
            Def::Join(end) => self.end_reads(end, out),
            Def::Part(on, p) => self.part_reads(on, p.as_ref().expect("in place"), None, out),
        }
    }

    fn op_reads(&self, op: &Op, out: &mut Vec<Read>) {
        operands(&self.x.p.code, POLICY.int, op).into_iter().for_each(|a| self.atom_reads(a, out));
    }

    fn end_reads(&self, x: &End, out: &mut Vec<Read>) {
        match x {
            End::Yield(xs) => xs.iter().for_each(|a| self.atom_reads(a, out)),
            End::If { cond, then, else_ } => {
                self.atom_reads(cond, out);
                self.end_reads(&then.end, out);
                self.end_reads(&else_.end, out);
            }
            _ => unreachable!("not an expression"),
        }
    }

    fn part_reads(&self, on: &[Atom], path: &Path, test: Option<&Test>, out: &mut Vec<Read>) {
        match self.resolve(on, path) {
            (Atom::Var(v), steps) if self.plan.place(*v) == Place::Name => out.push(Read { var: *v, steps, test: test.cloned() }),
            (root, _) => self.atom_reads(root, out),
        }
    }

    fn value_reads(&self, v: &Value, out: &mut Vec<Read>) {
        match v {
            Value::Atom(a) => self.atom_reads(a, out),
            Value::Cond(x) => self.end_reads(x, out),
            Value::Op(op) => self.op_reads(op, out),
        }
    }

    fn cond_reads(&self, c: &Cond, out: &mut Vec<Read>) {
        match c {
            Cond::Is(v) => self.value_reads(v, out),
            Cond::Tests { on, any } => any.iter().flatten().for_each(|(p, t)| self.part_reads(on, p, Some(t), out)),
            Cond::And(a, b) => [a, b].into_iter().for_each(|c| self.cond_reads(c, out)),
            Cond::Not(c) => self.cond_reads(c, out),
        }
    }

    fn stms_reads(&self, stms: &[Stm], out: &mut Vec<Read>) {
        for s in stms {
            match s {
                Stm::Let(_, op) | Stm::Do(op) => self.op_reads(op, out),
                Stm::Choose(_, v) | Stm::Assign(_, v) | Stm::Drop(v) | Stm::Return(Some(v)) | Stm::Result(v) => self.value_reads(v, out),
                Stm::Part(_, on, p) => self.part_reads(on, p, None, out),
                Stm::Select(_, on, alts) => {
                    for (tests, p) in alts {
                        tests.iter().for_each(|(p, t)| self.part_reads(on, p, Some(t), out));
                        self.part_reads(on, p, None, out);
                    }
                }
                Stm::SetState(_, a) => self.atom_reads(a, out),
                Stm::Report { diagnostic, body, .. } => {
                    diagnostic.iter().for_each(|a| self.atom_reads(a, out));
                    self.stms_reads(body, out);
                }
                Stm::Record { diagnostic, message, at, .. } => diagnostic.iter().chain([message, at]).for_each(|a| self.atom_reads(a, out)),
                Stm::If(arms, other) => {
                    for (c, b) in arms {
                        self.cond_reads(c, out);
                        self.stms_reads(b, out);
                    }
                    self.stms_reads(other, out);
                }
                Stm::Switch { .. } => unreachable!("Python has none"),
                Stm::Block(_, b) => self.stms_reads(b, out),
                Stm::Again(ms) => ms.iter().for_each(|m| match m {
                    Move::Set(_, a) | Move::Hold(_, a) => self.atom_reads(a, out),
                    Move::Take(_) => {}
                }),
                Stm::Fail { message, at } => [message, at].into_iter().for_each(|a| self.atom_reads(a, out)),
                Stm::Declare(_) | Stm::Return(None) | Stm::Break(_) | Stm::Unreachable => {}
            }
        }
    }

    // ---------------- Statements ----------------

    fn stms(&mut self, stms: &[Stm]) {
        let (shared, subjects) = (self.shared.len(), self.subjects.len());
        for (k, s) in stms.iter().enumerate() {
            if let Stm::If(arms, _) = s {
                self.share(arms, &stms[k..]);
            }
            self.stm(s);
        }
        self.shared.truncate(shared);
        self.subjects.truncate(subjects);
    }

    /// A block of its own
    fn inner(&mut self, stms: &[Stm]) {
        self.indent += 1;
        let start = self.out.len();
        self.stms(stms);
        if self.out.len() == start {
            self.line("pass");
        }
        self.indent -= 1;
    }

    fn ty(&self, v: VarId) -> TyId {
        self.f.vars[v.index()].ty
    }

    /// The variable with its type (which Cython infers)
    fn decl(&self, v: VarId) -> String {
        if self.cy.is_some() {
            return self.names[v.index()].clone();
        }
        let ann = if self.any[v.index()] { "_t.Any".into() } else { self.x.ann(self.ty(v)) };
        format!("{}: {}", self.names[v.index()], ann)
    }

    fn stm(&mut self, s: &Stm) {
        match s {
            Stm::Let(v, op) => self.give(To::New(*v), &Value::Op(op)),
            Stm::Choose(v, x) => self.give(To::New(*v), x),
            Stm::Part(v, on, p) => {
                if let Some(rest) = self.rest(on, p) {
                    let from = start(&rest);
                    self.rest_at(*v, rest.0, from);
                    return;
                }
                self.subject(on, p, None);
                let s = self.part(on, p).s;
                self.line(format!("{} = {}", self.decl(*v), s));
            }
            Stm::Select(v, on, alts) => {
                for (tests, p) in alts {
                    tests.iter().for_each(|(p, t)| self.subject(on, p, Some(t)));
                    self.subject(on, p, None);
                }
                let (last, tested) = alts.split_last().expect("an alternative");
                if let Some(rest) = self.rest(on, &last.1) {
                    let mut s = String::new();
                    for (tests, p) in tested {
                        s += &format!("{} if {} else ", start(&self.rest(on, p).expect("the rest of the same list")), self.tests(on, std::slice::from_ref(tests)).at(OR));
                    }
                    let from = s + &start(&rest);
                    self.rest_at(*v, rest.0, from);
                    return;
                }
                let mut s = String::new();
                for (tests, p) in tested {
                    s += &format!("{} if {} else ", self.part(on, p).at(OR), self.tests(on, std::slice::from_ref(tests)).at(OR));
                }
                s += &self.part(on, &last.1).at(OR);
                self.line(format!("{} = {}", self.decl(*v), s));
            }
            Stm::Declare(_) if self.cy.is_some() => {}
            Stm::Declare(v) => self.line(self.decl(*v)),
            Stm::Assign(v, x) => self.give(To::Old(*v), x),
            Stm::Do(op) => {
                let s = self.op(op, self.f.ret).s;
                self.line(s);
            }
            Stm::Drop(v) => {
                let s = self.value(v).s;
                self.line(s);
            }
            Stm::Report { level, diagnostic, body } => {
                let name = self.fresh("_l");
                let d = diagnostic.map_or("None".into(), |d| self.atom(d).s);
                let ann = if self.cy.is_some() { "" } else { ": Level" };
                self.line(format!("{}{} = {}.level(Level.{}, {})", name, ann, self.reporter(), level.name().to_ascii_uppercase(), d));
                self.line(format!("if {} is not Level.NONE:", name));
                let outer = std::mem::replace(&mut self.level, name);
                self.inner(body);
                self.level = outer;
            }
            Stm::Record { diagnostic, message, at, .. } => {
                let d = diagnostic.map_or("None".into(), |d| self.atom(d).s);
                let s = format!("{}.add({}, {}, {}, {})", self.reporter(), self.level, d, self.atom(message).s, self.atom(at).s);
                self.line(s);
            }
            Stm::If(arms, other) => self.if_(arms, other, true),
            Stm::Block(_, b) => {
                // (Nothing in it starts the function again: it is not in tail position)
                self.line("while True:");
                self.inner(b);
                if flow::falls(b) {
                    self.line("    break");
                }
            }
            Stm::Break(_) => self.line("break"),
            Stm::Return(None) => self.leave("()".into()),
            Stm::Return(Some(v)) => self.give(To::Return, v),
            Stm::Again(ms) => {
                let mut held: Vec<(usize, String)> = vec![];
                for m in ms {
                    // Of a list that is only walked, its start changes
                    let walked = |i: &usize| self.rests.get(&self.f.params[*i].var);
                    let name = |i: &usize| walked(i).map_or_else(|| self.names[self.f.params[*i].var.index()].clone(), |r| r.1.clone());
                    let next = |i: &usize, a: &Atom| if walked(i).is_some() { start(&self.rest(std::slice::from_ref(a), &Path { on: 0, steps: vec![] }).expect("a rest")) } else { self.atom(a).s };
                    if let Move::Set(i, a) = m {
                        if let Some(lines) = self.pushed(a).filter(|_| self.done == Some(self.f.params[*i].var)) {
                            lines.into_iter().for_each(|l| self.line(l));
                            continue;
                        }
                    }
                    let s = match m {
                        Move::Set(i, a) => format!("{} = {}", name(i), next(i, a)),
                        Move::Hold(i, a) => {
                            let ann = if walked(i).is_some() { "int".into() } else { self.x.ann(self.ty(self.f.params[*i].var)) };
                            let value = next(i, a);
                            let next = self.fresh("_next");
                            let ann = if self.cy.is_some() { String::new() } else { format!(": {}", ann) };
                            let s = format!("{}{} = {}", next, ann, value);
                            held.push((*i, next));
                            s
                        }
                        Move::Take(i) => format!("{} = {}", name(i), held.iter().find(|(h, _)| h == i).expect("held").1),
                    };
                    self.line(s);
                }
                self.line("continue");
            }
            Stm::Fail { message, at } => {
                let s = format!("raise {}({}, {})", if self.cy.is_some() { "ActionError_" } else { "_ActionError" }, self.atom(message).s, self.atom(at).s);
                self.line(s);
            }
            Stm::Unreachable => self.line(format!("raise {}()", self.rt("_Unreachable"))),
            Stm::Result(_) | Stm::Switch { .. } => unreachable!("not asked for"),
            Stm::SetState(h, a) => {
                let v = self.atom(a).s;
                self.line(match (self.cy, &self.x.plain) {
                    (Some(_), _) => format!("set_state(a, {}, {})", h, v),
                    (_, Some(_)) => format!("__x.states.{} = {}", self.x.p.names.state[*h], v),
                    _ => format!("__x[{}] = {}", h + 1, v),
                });
            }
        }
    }

    /// The collector of the reports
    fn reporter(&self) -> &'static str {
        if self.cy.is_some() { "reporter" } else { "__r" }
    }

    /// Return the value of a rule whose list grows on the stack
    fn grown(&mut self, how: Grows, onto: Option<VarId>, v: &Value) {
        let op = match v {
            Value::Op(op) => Some(Op::clone(op)),
            Value::Atom(a) => a.var().filter(|v| self.plan.place(*v) == Place::InPlace).and_then(|v| match self.plan.def(v) {
                Def::Op(op) => Some(Op::clone(op)),
                _ => None,
            }),
            Value::Cond(_) => None,
        };
        let (list, xs) = match (&op, onto) {
            (Some(Op::Prepend(xs, list)), Some(l)) if list.var() == Some(l) => (Some(l), Some(xs.clone())),
            (Some(Op::Prim(Prim::Append, xs)), Some(l)) if xs[0].var() == Some(l) => match xs[1].var().filter(|v| self.plan.place(*v) == Place::InPlace).map(|v| self.plan.def(v)) {
                Some(Def::Op(Op::List(ys))) => (Some(l), Some(ys.clone())),
                _ => {
                    let ys = self.typed(&xs[1]).s;
                    self.line(format!("{}.extend({})", self.names[l.index()], ys));
                    (Some(l), None)
                }
            },
            _ => (None, None),
        };
        if let Some(l) = list {
            let list = self.names[l.index()].clone();
            let mut added = vec![];
            let xs = xs.unwrap_or_default();
            for x in &xs {
                let mut value = self.atom(x).s;
                // The last one comes first, but they are computed in the order in which they are written
                if how == Grows::Front && xs.len() > 1 && !matches!(x, Atom::Lit(_)) {
                    let name = self.fresh("_e");
                    self.line(format!("{} = {}", name, value));
                    value = name;
                }
                added.push(value);
            }
            if how == Grows::Front {
                added.reverse();
            }
            added.into_iter().for_each(|x| self.line(format!("{}.append({})", list, x)));
            let wrapper = list.split_once('(').and_then(|(_, v)| v.strip_suffix(')')).map(String::from);
            return match wrapper {
                Some(v) => self.line(format!("return {}", v)),
                None => self.leave(list),
            };
        }
        let short = matches!(&op, Some(Op::List(xs)) if xs.len() < 2) || matches!(v, Value::Atom(Atom::Lit(Lit::Nil(_))));
        let x = match v {
            Value::Op(op) => self.op(op, self.f.ret),
            v => self.value(v),
        };
        self.leave(if short { x.s } else { format!("{}[{}]", x.at(POSTFIX), if how == Grows::Front { "::-1" } else { ":" }) });
    }

    /// Return a value
    fn leave(&mut self, s: String) {
        if self.counts() {
            // (After an exception the whole action is over, and the depth with it)
            self.line(format!("result = {}", s));
            self.line("a.depth -= 1");
            self.line("return result");
        } else {
            match &self.x.plain {
                Some(pl) if self.f.kind == FunKind::Action => self.line(format!("return {}", pl.wrap(self.f.ret, &s))),
                _ => self.line(format!("return {}", s)),
            }
        }
    }

    /// Whether this is a function of the extension that counts how deep it is
    fn counts(&self) -> bool {
        self.cy.is_some() && is_function(self.f) && self.x.deep[self.id().index()]
    }

    fn id(&self) -> FunId {
        FunId(self.x.p.code.funs.iter().position(|g| std::ptr::eq(g, self.f)).expect("a function") as u32)
    }

    fn if_(&mut self, arms: &[(Cond, Vec<Stm>)], other: &[Stm], first: bool) {
        for (k, (c, b)) in arms.iter().enumerate() {
            let first = first && k == 0;
            if !first && self.has_subject(c) {
                // Its value is computed only if none of the conditions before holds
                self.line("else:");
                self.indent += 1;
                self.if_(&arms[k..], other, true);
                self.indent -= 1;
                return;
            }
            self.cond_subjects(c);
            let mut s = self.cond(c, false).s;
            // Cython leaves out code that it sees is never run, and then does not know the variables
            // that only that code sets. (The words may be in a string: that does no harm.)
            if self.cy.is_some() && ["True", "False", "\" == \"", "\" != \""].iter().any(|w| s.contains(w)) {
                s = format!("NO or ({})", s);
            }
            // (What comes before is for all arms: variables, and new maps)
            debug_assert!(first || self.before.borrow().is_empty() || !self.out.is_empty());
            if first {
                self.line(format!("if {}:", s));
            } else {
                self.elif(&s);
            }
            self.inner(b);
        }
        if !other.is_empty() {
            self.line("else:");
            self.inner(other);
        }
    }

    fn elif(&mut self, cond: &str) {
        self.line(format!("elif {}:", cond));
    }

    /// Give a value to a variable or the caller
    fn give(&mut self, to: To, v: &Value) {
        if let (To::Return, Some((how, onto))) = (&to, self.grows) {
            return self.grown(how, onto, v);
        }
        let ty = match to {
            To::New(v) | To::Old(v) => self.ty(v),
            To::Return => self.f.ret,
        };
        if let Value::Op(op @ (Op::Ctor { .. } | Op::Record { .. })) = v {
            if let Some((cls, mk, fields)) = self.make(op) {
                let name = match to {
                    To::New(v) | To::Old(v) => self.names[v.index()].clone(),
                    To::Return => self.fresh("_o"),
                };
                match to {
                    To::New(v) => self.line(format!("{} = _onew({})", self.decl(v), cls)),
                    To::Old(_) => self.line(format!("{} = _onew({})", name, cls)),
                    To::Return => self.line(format!("{}: {} = _onew({})", name, cls, cls)),
                }
                for (i, a) in fields.into_iter().enumerate() {
                    let s = format!("{}_{}({}, {})", mk, i, name, self.atom(a).s);
                    self.line(s);
                }
                if let To::Return = to {
                    self.line(format!("return {}", name));
                }
                return;
            }
        }
        let x = match v {
            Value::Op(op) => self.op(op, ty),
            v => self.value(v),
        };
        match to {
            To::New(v) => self.line(format!("{} = {}", self.decl(v), x.s)),
            To::Old(v) => self.line(format!("{} = {}", self.names[v.index()], x.s)),
            To::Return if x.any && self.dynamic() => {
                // mypy --strict wants a type for what is returned
                let r = self.fresh("_r");
                self.line(format!("{}: {} = {}", r, self.x.ann(ty), x.s));
                self.line(format!("return {}", r));
            }
            To::Return => self.leave(x.s),
        }
    }

    /// How to make a value of a user type, whose slots are set directly (see `Emitter::makers`): its
    /// class, the prefix of the setters, and the fields. None for the runtime's own class
    fn make<'o>(&self, op: &'o Op) -> Option<(String, String, Vec<&'o Atom>)> {
        if !self.dynamic() {
            return None;
        }
        if matches!(op, Op::Ctor { ty, .. } | Op::Record { ty, .. } if self.x.hosts.get(*ty).is_some()) {
            // (Its class may do something of its own)
            return None;
        }
        let types = &self.x.p.names.types;
        let (key, names, cls) = match op {
            Op::Ctor { ty, ctor, .. } => ((*ty, *ctor), &types[*ty].ctors[*ctor], &types[*ty].ctors[*ctor].name),
            Op::Record { ty, .. } if !self.x.is_syntax_error(*ty) => ((*ty, 0), &types[*ty].record, &types[*ty].name),
            _ => return None,
        };
        self.x.made.borrow_mut().insert(key);
        Some((cls.clone(), names.parts["mk"].clone(), op.atoms()))
    }

    // ---------------- Matches ----------------

    /// The value that a path starts at, and the steps from there, through the parts that are printed in
    /// place. A `Rest` is only the last step
    fn resolve<'o>(&'o self, on: &'o [Atom], path: &Path) -> (&'o Atom, Vec<Step>) {
        let mut root = &on[path.on];
        let mut steps = path.steps.clone();
        while let Atom::Var(v) = root {
            if self.plan.place(*v) == Place::Name {
                break;
            }
            match (self.plan.def(*v), steps.first()) {
                (Def::Part(on, Some(p)), _) => {
                    root = &on[p.on];
                    steps = [p.steps.clone(), steps].concat();
                }
                // `(a, b)[0]`
                (Def::Op(Op::Tuple(xs)), Some(Step::Part(k))) if !xs.iter().any(|x| self.effect(x)) => {
                    root = &xs[*k];
                    steps.remove(0);
                }
                _ => break,
            }
        }
        let mut out: Vec<Step> = vec![];
        for s in steps {
            match (out.last(), s) {
                (Some(Step::Rest(n)), Step::Item(k)) => *out.last_mut().unwrap() = Step::Item(n + k),
                (Some(Step::Rest(n)), Step::Rest(k)) => *out.last_mut().unwrap() = Step::Rest(n + k),
                _ => out.push(s),
            }
        }
        (root, out)
    }

    fn named(&self, a: &Atom) -> bool {
        matches!(a, Atom::Var(v) if self.plan.place(*v) == Place::Name)
    }

    /// Whether the test looks into a value that is no variable, and so needs one
    fn needs_subject(&self, on: &[Atom], p: &Path, t: Option<&Test>) -> bool {
        let (root, steps) = self.resolve(on, p);
        // (An enum is compared as it is, unless a type checker sees that it is another one)
        let compared = steps.is_empty() && matches!(t, Some(Test::Enum { .. })) && match root {
            Atom::Var(v) => matches!(self.plan.def(*v), Def::Op(_)),
            _ => true,
        };
        self.dynamic() && !self.named(root) && untyped(&steps, t) && !compared && !self.subjects.iter().any(|(a, _)| std::ptr::eq(*a, root))
    }

    fn has_subject(&self, c: &Cond) -> bool {
        match c {
            Cond::Is(_) => false,
            Cond::Tests { on, any } => any.iter().flatten().any(|(p, t)| self.needs_subject(on, p, Some(t))),
            Cond::And(a, b) => self.has_subject(a) || self.has_subject(b),
            Cond::Not(c) => self.has_subject(c),
        }
    }

    fn cond_subjects(&mut self, c: &Cond) {
        match c {
            Cond::Is(_) => {}
            Cond::Tests { on, any } => any.iter().flatten().for_each(|(p, t)| self.subject(on, p, Some(t))),
            Cond::And(a, b) => {
                self.cond_subjects(a);
                self.cond_subjects(b);
            }
            Cond::Not(c) => self.cond_subjects(c),
        }
    }

    /// Put a value that is looked into in a variable, if it has none
    fn subject(&mut self, on: &[Atom], p: &Path, t: Option<&Test>) {
        if !self.needs_subject(on, p, t) {
            return;
        }
        let root: *const Atom = self.resolve(on, p).0;
        let name = self.fresh("_s");
        let s = self.typed(self.resolve(on, p).0).s;
        self.line(format!("{}: _t.Any = {}", name, s));
        self.subjects.push((root, name));
    }

    fn known(&self, v: VarId, steps: &[Step], what: Known) -> Option<&str> {
        self.shared.iter().find(|(x, s, w, _)| *x == v && s == steps && *w == what).map(|(.., name)| name.as_str())
    }

    /// Compute what several of the statements test or read of the values that these conditions look at
    fn share(&mut self, arms: &[(Cond, Vec<Stm>)], stms: &[Stm]) {
        if !self.dynamic() {
            // There it takes no longer than reading a variable
            return;
        }
        let mut tests = vec![];
        arms.iter().for_each(|(c, _)| self.cond_reads(c, &mut tests));
        let mut reads: Option<Vec<Read>> = None;
        for t in &tests {
            let Some(test) = &t.test else { continue };
            // Tuples and records can be looked into without a test
            let total = t.steps.iter().take_while(|s| matches!(s, Step::Part(_) | Step::Field { .. })).count();
            let (base, more) = t.steps.split_at(total);
            if reads.is_none() {
                reads = Some(self.reads(stms));
            }
            let reads = reads.as_ref().unwrap();
            let count = |steps: &[Step], f: &dyn Fn(&Read) -> bool| reads.iter().filter(|r| r.var == t.var && r.steps.starts_with(steps) && f(r)).count();
            let tags = |steps: &[Step]| count(steps, &|r| r.steps.len() == steps.len() && matches!(r.test, Some(Test::Ctor { .. })));
            let of = |s: Step| [base, &[s]].concat();
            let first = of(Step::Item(0));
            match (more, test) {
                ([], Test::Ctor { .. }) if tags(base) > 1 => {
                    self.compute(t.var, base, Known::Tag, "");
                }
                ([], Test::Len { .. }) | ([Step::Rest(_) | Step::Item(0), ..], _) => {
                    let lens = count(base, &|r| matches!(r.test, Some(Test::Len { .. })) && matches!(r.steps[base.len()..], [] | [Step::Rest(_)]));
                    let heads = count(&first, &|_| true) > 1;
                    let tagged = tags(&first) > 1;
                    if lens > 1 || heads {
                        self.compute(t.var, base, Known::Len, "");
                    }
                    if heads {
                        let nonempty = format!(" if {} else None", self.known(t.var, base, Known::Len).expect("the length"));
                        self.compute(t.var, &first, Known::Value, &nonempty);
                        if tagged {
                            self.compute(t.var, &first, Known::Tag, &nonempty);
                        }
                    }
                }
                ([Step::Inner], Test::Ctor { .. }) if tags(&t.steps) > 1 => {
                    let some = format!(" if {} is not None else None", self.place(t.var, base).at(BIT_OR));
                    self.compute(t.var, &t.steps, Known::Tag, &some);
                }
                _ => {}
            }
        }
    }

    fn compute(&mut self, v: VarId, steps: &[Step], what: Known, cond: &str) {
        if self.known(v, steps, what).is_some() {
            return;
        }
        let x = self.place(v, steps);
        let (base, ty, s) = match what {
            Known::Value => ("_h", "_t.Any", x.s),
            Known::Tag => ("_k", "_t.Any", self.tag(&x, steps.iter().fold(self.ty(v), |t, s| s.ty(self.x.types(), t)))),
            Known::Len => ("_n", "int", format!("len({})", x.s)),
        };
        let name = self.fresh(base);
        self.line(format!("{}: {} = {}{}", name, ty, s, cond));
        self.shared.push((v, steps.to_vec(), what, name));
    }

    /// The class of a value of a variant type, to be compared
    fn tag(&self, x: &E, ty: TyId) -> String {
        match self.x.types().get(ty) {
            Type::Named(d) if self.x.hosts.get(*d).is_some() => format!("type({})", x.s),
            _ => format!("{}._ctor_", x.at(POSTFIX)),
        }
    }

    /// `x`, which is a field of type `field` of a value of type `ty`: a location that the host has is changed to the parser's
    fn hosted(&self, x: String, ty: usize, field: TyId) -> String {
        if self.x.hosts.get(ty).is_some() && *self.x.types().get(field) == Type::Loc { format!("_of_host({})", x) } else { x }
    }

    /// The arguments for a class of the host
    fn host_fields(&self, names: &[String], fields: &[Field], xs: &[Atom]) -> Vec<String> {
        let value = |f: &Field, a: &Atom| if *self.x.types().get(f.ty) == Type::Loc { format!("_to_host({})", self.atom(a).s) } else { self.atom(a).s };
        names.iter().zip(fields.iter().zip(xs)).map(|(n, (f, a))| format!("{}={}", n, value(f, a))).collect()
    }

    /// The lines that put elements on the list of a comprehension, if that is all that happens to it
    fn pushed(&self, a: &Atom) -> Option<Vec<String>> {
        if self.is_done(a) {
            return Some(vec![]);
        }
        match self.plan.def(a.var().filter(|v| self.done.is_some() && self.plan.place(*v) == Place::InPlace)?) {
            Def::Op(Op::Prepend(xs, rest)) if self.is_done(rest) => Some(xs.iter().rev().map(|x| format!("{}.append({})", self.atom(rest).s, self.atom(x).s)).collect()),
            Def::Join(end) => self.pushed_end(end),
            _ => None,
        }
    }

    fn pushed_end(&self, x: &End) -> Option<Vec<String>> {
        match x {
            End::Yield(xs) => self.pushed(&xs[0]),
            End::If { cond, then, else_ } => {
                let (then, else_) = (self.pushed_end(&then.end)?, self.pushed_end(&else_.end)?);
                let inner = |b: Vec<String>| b.into_iter().map(|l| format!("    {}", l));
                let cond = self.atom(cond);
                Some(match (then.is_empty(), else_.is_empty()) {
                    (true, true) => return None,
                    (true, false) => [format!("if {}:", negate(cond).s)].into_iter().chain(inner(else_)).collect(),
                    (false, true) => [format!("if {}:", cond.s)].into_iter().chain(inner(then)).collect(),
                    _ => [format!("if {}:", cond.s)].into_iter().chain(inner(then)).chain(["else:".to_string()]).chain(inner(else_)).collect(),
                })
            }
            _ => None,
        }
    }

    /// Whether this is the list that a comprehension is being put in
    fn is_done(&self, a: &Atom) -> bool {
        a.var().is_some() && a.var() == self.done
    }

    /// Give a variable the rest of a list that is only walked, by its start; the list itself only if it is needed
    fn rest_at(&mut self, v: VarId, list: String, from: String) {
        let name = self.fresh("_i");
        self.line(format!("{} = {}", name, from));
        if self.copied.contains(&v) {
            self.line(format!("{} = {}[{}:]", self.decl(v), list, name));
        }
        self.rests.insert(v, (list, name, 0));
    }

    /// A rest of a list that is only walked, if the path leads to one
    fn rest(&self, on: &[Atom], path: &Path) -> Option<(String, String, usize)> {
        let (root, steps) = self.resolve(on, path);
        let (list, start, skip) = self.rests.get(&root.var()?)?.clone();
        match steps[..] {
            [] => Some((list, start, skip)),
            [Step::Rest(n)] => Some((list, start, skip + n)),
            _ => None,
        }
    }

    /// A part of a variable
    fn place(&self, v: VarId, steps: &[Step]) -> E {
        if let Some((list, at, skip)) = self.rests.get(&v) {
            let from = |n: usize| start(&(String::new(), at.clone(), skip + n));
            let (s, used) = match steps.first() {
                Some(Step::Item(k)) => (format!("{}[{}]", list, from(*k)), 1),
                Some(Step::Rest(n)) => (format!("{}[{}:]", list, from(*n)), 1),
                _ => (format!("{}[{}:]", list, from(0)), 0),
            };
            let ty = steps[..used].iter().fold(self.ty(v), |t, s| s.ty(self.x.types(), t));
            return self.follow(e(s, POSTFIX), Some(ty), &steps[used..]);
        }
        for k in (1..=steps.len()).rev() {
            if let Some(name) = self.known(v, &steps[..k], Known::Value) {
                let ty = steps[..k].iter().fold(self.ty(v), |t, s| s.ty(self.x.types(), t));
                return self.follow(e(name, POSTFIX).any(true), Some(ty), &steps[k..]);
            }
        }
        let root = match self.views.get(&v) {
            Some(view) => e(view, POSTFIX).any(true),
            None => e(&self.names[v.index()], POSTFIX).any(self.any[v.index()]),
        };
        self.follow(root, Some(self.ty(v)), steps)
    }

    fn follow(&self, mut x: E, mut ty: Option<TyId>, steps: &[Step]) -> E {
        for step in steps {
            if let Some(cy) = self.cy {
                // The host can have made a value, of another type than it should: all of this is checked
                let s = match step {
                    Step::Arg { ty, ctor, arg } => format!("(<{}?>{}).f{}", cy.class((*ty, *ctor)), x.at(UNARY), arg),
                    Step::Field { ty, field } => self.field(&x, *ty, *field),
                    Step::Part(k) => format!("item({}, {})", x.s, k),
                    Step::Item(k) => format!("fl_at({}, {})", x.s, k),
                    Step::Rest(0) => x.s,
                    Step::Rest(n) => format!("fl_rest(a, {}, {})", x.s, n),
                    Step::Inner if self.x.wraps(ty.expect("an option has a type")) => format!("{}.value", x.at(POSTFIX)),
                    Step::Inner => x.s,
                };
                x = e(s, POSTFIX);
                ty = ty.map(|t| step.ty(self.x.types(), t));
                continue;
            }
            let base = x.at(POSTFIX);
            let s = match step {
                Step::Arg { ty, ctor, arg } if self.x.hosts.get(*ty).is_some() => {
                    self.hosted(format!("{}.{}", base, self.x.p.names.types[*ty].ctors[*ctor].fields[*arg]), *ty, self.x.types().ctors(*ty)[*ctor].fields[*arg].ty)
                }
                Step::Arg { ty, ctor, arg } => format!("{}.{}", self.x.plain.as_ref().map_or(base, |pl| pl.narrow(self.x, (*ty, *ctor), &x.s)), self.x.p.names.types[*ty].ctors[*ctor].fields[*arg]),
                Step::Field { ty, field } => self.hosted(format!("{}.{}", base, self.x.p.names.types[*ty].record.fields[*field]), *ty, self.x.types().fields(*ty)[*field].ty),
                Step::Part(k) | Step::Item(k) => format!("{}[{}]", base, k),
                Step::Rest(0) => base,
                Step::Rest(1) if self.x.plain.is_none() => format!("_rest({})", x.s),
                Step::Rest(n) => format!("{}[{}:]", base, n),
                Step::Inner if self.x.wraps(ty.expect("an option has a type")) => format!("{}.value", base),
                Step::Inner => self.x.plain.as_ref().map_or(base, |pl| pl.some(ty.expect("an option has a type"), &x.s)),
            };
            x = e(s, POSTFIX).any(x.any && *step != Step::Rest(1));
            ty = ty.map(|t| step.ty(self.x.types(), t));
        }
        x
    }

    /// A field of a record
    fn field(&self, x: &E, ty: usize, field: usize) -> String {
        match self.cy {
            Some(cy) if !self.x.is_syntax_error(ty) => format!("(<{}?>{}).f{}", cy.class((ty, 0)), x.at(UNARY), field),
            _ => format!("{}.{}", x.at(POSTFIX), self.x.p.names.types[ty].record.fields[field]),
        }
    }

    /// Where a path leads to
    fn at_path(&self, on: &[Atom], path: &Path) -> (Option<VarId>, Vec<Step>, E) {
        let (root, steps) = self.resolve(on, path);
        match root {
            Atom::Var(v) if self.named(root) => (Some(*v), steps.clone(), self.place(*v, &steps)),
            _ => (None, steps.clone(), self.follow(self.subject_of(root, &steps), self.atom_ty(root), &steps)),
        }
    }

    /// A value that is no variable, to look into
    fn subject_of(&self, root: &Atom, steps: &[Step]) -> E {
        if let Some((_, name)) = self.subjects.iter().find(|(a, _)| std::ptr::eq(*a, root)) {
            return e(name, POSTFIX).any(true);
        }
        let x = self.typed(root);
        // In an expression, where no statement can come before it
        if self.dynamic() && untyped(steps, None) && !x.any { e(format!("_t.cast(_t.Any, {})", x.s), POSTFIX).any(true) } else { x }
    }

    fn part(&self, on: &[Atom], path: &Path) -> E {
        self.at_path(on, path).2
    }

    fn atom_ty(&self, a: &Atom) -> Option<TyId> {
        match a {
            Atom::Var(v) => Some(self.ty(*v)),
            Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) => Some(*t),
            _ => None,
        }
    }

    /// Whether the test succeeds (`not`: fails)
    fn test(&self, on: &[Atom], path: &Path, test: &Test, not: bool) -> E {
        let (root, steps) = self.resolve(on, path);
        if let Some(l) = self.constant(root).filter(|_| steps.is_empty()) {
            // (A type checker does not take comparisons of different literals)
            let holds = match test {
                Test::Enum { ty, ctor } => Some(l == Lit::Enum { ty: *ty, ctor: *ctor }),
                Test::Int(n) => Some(l == Lit::Int(*n)),
                Test::Str(s) => Some(l == Lit::Str(s.clone())),
                _ => None,
            };
            if let Some(holds) = holds {
                return self.literal(&Lit::Bool(holds != not));
            }
        }
        let mut path = path.clone();
        let mut skip = 0;
        if let (Test::Len { .. }, (_, steps)) = (test, self.resolve(on, &path)) {
            // The length of the list that it is the rest of
            if let Some(Step::Rest(n)) = steps.last() {
                skip = *n;
                path = Path { on: path.on, steps: path.steps };
            }
        }
        let (var, mut steps, mut x) = self.at_path(on, &path);
        if skip > 0 {
            steps.pop();
            let root = self.resolve(on, &path).0;
            x = match var {
                Some(v) => self.place(v, &steps),
                None => self.follow(self.subject_of(root, &steps), self.atom_ty(root), &steps),
            };
        }
        let known = |what: Known| var.and_then(|v| self.known(v, &steps, what));
        let compare = |x: String, sign: &str, y: String| e(format!("{} {} {}", x, sign, y), COMPARE);
        let is = if not { "is not" } else { "is" };
        let eq = if not { "!=" } else { "==" };
        match test {
            Test::Ctor { ty, ctor } if self.cy.is_some() => {
                let is = e(format!("isinstance({}, {})", x.s, self.cy.unwrap().class((*ty, *ctor))), POSTFIX);
                if not { negate(is) } else { is }
            }
            Test::Ctor { ty, ctor } if self.x.plain.is_some() => {
                let is = e(format!("isinstance({}, {})", x.s, self.x.p.names.types[*ty].ctors[*ctor].name), POSTFIX);
                if not { negate(is) } else { is }
            }
            Test::Ctor { ty, ctor } => {
                let tag = known(Known::Tag).map_or_else(|| if self.x.hosts.get(*ty).is_some() { format!("type({})", x.s) } else { format!("{}._ctor_", x.at(POSTFIX)) }, String::from);
                compare(tag, is, self.x.p.names.types[*ty].ctors[*ctor].name.clone())
            }
            Test::Enum { ty, ctor } => compare(x.at(BIT_OR), is, self.literal(&Lit::Enum { ty: *ty, ctor: *ctor }).s),
            Test::Int(n) => compare(x.at(BIT_OR), eq, self.literal(&Lit::Int(*n)).s),
            Test::Str(s) => compare(x.at(BIT_OR), eq, py_str(s)),
            Test::Bool(b) if *b == not => negate(x),
            Test::Bool(_) => x,
            Test::IsSome(b) => compare(x.at(BIT_OR), if *b == not { "is" } else { "is not" }, "None".into()),
            Test::Len { n, more } if var.is_some_and(|v| self.rests.contains_key(&v)) && steps.is_empty() => {
                let (list, at, before) = &self.rests[&var.unwrap()];
                let sign = match (more, not) {
                    (false, _) => eq,
                    (true, false) if before + n + skip == 1 => return compare(format!("len({})", list), ">", at.clone()),
                    (true, false) => ">=",
                    (true, true) => "<",
                };
                compare(format!("len({})", list), sign, start(&(String::new(), at.clone(), before + n + skip)))
            }
            Test::Len { n, more } => {
                let len = known(Known::Len).map_or_else(|| format!("{}({})", if self.cy.is_some() { "fl_len" } else { "len" }, x.s), String::from);
                match (n + skip, more, not) {
                    (n, false, _) => compare(len, eq, n.to_string()),
                    (1, true, false) => compare(len, ">", "0".into()),
                    (1, true, true) => compare(len, "==", "0".into()),
                    (n, true, false) => compare(len, ">=", n.to_string()),
                    (n, true, true) => compare(len, "<", n.to_string()),
                }
            }
        }
    }

    fn tests(&self, on: &[Atom], any: &[Vec<(Path, Test)>]) -> E {
        let all = |tests: &Vec<(Path, Test)>| {
            // The class of a first element, or of what is in an option, is None if there is none
            let implied = |k: usize| {
                let ((p, t), Some((q, Test::Ctor { .. }))) = (&tests[k], tests.get(k + 1)) else { return false };
                let ((root, a), (other, b)) = (self.resolve(on, p), self.resolve(on, q));
                let inside = match t {
                    Test::Len { n: 1, more: true } => Step::Item(0),
                    Test::IsSome(true) => Step::Inner,
                    _ => return false,
                };
                let Atom::Var(v) = root else { return false };
                root == other && b == [a, vec![inside]].concat() && self.named(root) && self.known(*v, &b, Known::Tag).is_some()
            };
            junction((0..tests.len()).filter(|k| !implied(*k)).map(|k| self.test(on, &tests[k].0, &tests[k].1, false)).collect(), " and ", AND)
        };
        junction(any.iter().map(all).collect(), " or ", OR)
    }

    /// `no`: whether it does not hold
    fn cond(&self, c: &Cond, no: bool) -> E {
        match c {
            Cond::Not(c) => self.cond(c, !no),
            Cond::Tests { on, any } if no && any.len() == 1 && any[0].len() == 1 => self.test(on, &any[0][0].0, &any[0][0].1, true),
            c if no => negate(self.cond(c, false)),
            Cond::Is(v) => self.value(v),
            Cond::Tests { on, any } => self.tests(on, any),
            Cond::And(a, b) => junction(vec![self.cond(a, false), self.cond(b, false)], " and ", AND),
        }
    }

    // ---------------- Expressions ----------------

    fn atoms(&self, xs: &[Atom]) -> Vec<String> {
        xs.iter().map(|a| self.atom(a).s).collect()
    }

    fn atom(&self, a: &Atom) -> E {
        self.atom_as(a, false)
    }

    /// The same where a type checker does not know which type is needed, as for the object of a method:
    /// it infers `FrozenList[Num]` from `[Num(1)]`, and that is no `FrozenList[Expr]`
    fn typed(&self, a: &Atom) -> E {
        self.atom_as(a, true)
    }

    fn atom_as(&self, a: &Atom, typed: bool) -> E {
        let typed = typed && self.cy.is_none();
        match a {
            Atom::Lit(Lit::MapEmpty(t)) if typed && self.x.plain.is_none() => {
                let name = self.fresh("_m");
                self.before.borrow_mut().push(format!("{}: {} = Map()", name, self.x.ann(*t)));
                e(name, POSTFIX)
            }
            Atom::Lit(Lit::Nil(t)) if typed && self.x.plain.is_some() => e(format!("{}()", self.x.ann(*t)), POSTFIX),
            Atom::Lit(l) => self.literal(l),
            Atom::Here => e(self.here(), POSTFIX),
            Atom::RhsLoc(j) if self.cy.is_some() => e(format!("SYM_LOC(a, {})", j), POSTFIX),
            Atom::RhsLoc(j) => e(format!("__l[{}]", j), POSTFIX),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => e(&self.names[v.index()], POSTFIX).any(self.any[v.index()]),
            Atom::Var(v) => match self.plan.def(*v).clone() {
                Def::Op(Op::List(xs)) if typed => e(format!("{}({})", self.x.ann(self.ty(*v)), self.tuple(xs)), POSTFIX),
                Def::Op(Op::Some(x)) if typed && self.x.wraps(self.ty(*v)) => {
                    e(format!("Some[{}]({})", self.x.ann(self.x.elem(self.ty(*v))), self.atom(x).s), POSTFIX)
                }
                Def::Op(op) => self.op(op, self.ty(*v)),
                Def::Join(end) => self.conditional(end, typed),
                Def::Part(on, p) => self.part(on, &p.expect("a part in one place")),
                Def::Param => unreachable!("a parameter has a name"),
            },
        }
    }

    fn here(&self) -> &'static str {
        match (self.cy.is_some(), is_function(self.f)) {
            (false, _) => "__loc",
            (true, true) => "loc",
            (true, false) => "LOC(a)",
        }
    }

    /// The operand if it is printed as a literal
    fn constant(&self, a: &Atom) -> Option<Lit> {
        match a {
            Atom::Lit(l) => Some(l.clone()),
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Op(Op::Wide(n, _)) => Some(Lit::Int(*n)),
                _ => None,
            },
            _ => None,
        }
    }

    fn literal(&self, l: &Lit) -> E {
        if let Some(cy) = self.cy {
            match l {
                // (Not a C integer: the arithmetic is on Python's)
                Lit::Int(n) => return e(format!("K({})", cy.constant(n.to_string())), POSTFIX),
                Lit::Enum { .. } => return e(format!("K({})", cy.constant(self.x.host_literal(l).unwrap())), POSTFIX),
                Lit::Nil(_) => return e("fl_new(a, ())", POSTFIX),
                _ => {}
            }
        }
        match l {
            Lit::Int(n) => e(n.to_string(), if *n < 0 { UNARY } else { POSTFIX - 1 }),
            Lit::Float(f) => e(py_float(*f), UNARY),
            Lit::Bool(b) => e(if *b { "True" } else { "False" }, POSTFIX),
            Lit::Str(s) => e(py_str(s), POSTFIX),
            Lit::Unit => e("()", POSTFIX),
            Lit::Enum { ty, ctor } => e(self.x.member(*ty, *ctor), POSTFIX),
            Lit::None(_) => e("None", POSTFIX),
            Lit::Nil(_) => e(if self.x.plain.is_some() { "[]" } else { "_NIL" }, POSTFIX),
            Lit::MapEmpty(t) if self.x.plain.is_some() => e(format!("{}()", self.x.ann(*t)), POSTFIX),
            Lit::MapEmpty(_) => e("Map()", POSTFIX),
        }
    }

    fn value(&self, v: &Value) -> E {
        match v {
            Value::Atom(a) => self.atom(a),
            Value::Cond(x) => self.conditional(x, false),
            Value::Op(op) => self.op(op, self.f.ret),
        }
    }

    fn conditional(&self, x: &End, typed: bool) -> E {
        if let Some(l) = logic(x) {
            let (left, right) = (self.atom(l.left), self.conditional(l.right, typed));
            let left = if l.not { negate(left) } else { left };
            return if l.or { junction(vec![left, right], " or ", OR) } else { junction(vec![left, right], " and ", AND) };
        }
        match x {
            End::Yield(xs) => self.atom_as(&xs[0], typed),
            End::If { cond, then, else_ } => {
                let (c, a, b) = (self.atom(cond), self.conditional(&then.end, typed), self.conditional(&else_.end, typed));
                e(format!("{} if {} else {}", a.at(OR), c.at(OR), b.s), TERNARY).any(a.any || b.any)
            }
            _ => unreachable!("not an expression"),
        }
    }

    fn tuple(&self, xs: &[Atom]) -> String {
        format!("({})", tuple_body(&self.atoms(xs)))
    }

    /// The call of a `fn`
    fn call(&self, f: FunId, args: &[Atom], at: &Atom) -> E {
        let s = shape(self.x, f);
        let mut all = vec![];
        if self.cy.is_some() {
            all.push("a".to_string());
        } else {
            all.extend(s.externs.then(|| if self.has(|s| s.externs) { self.externs().to_string() } else { if self.x.plain.is_some() { "Externs()" } else { "None" }.into() }));
        }
        all.extend(s.loc.then(|| if self.x.p.code.fun(f).flags.uses_loc.holds(POLICY.int) { self.atom(at).s } else { "NO_LOC".into() }));
        all.extend(s.reports.then(|| match (self.has(|s| s.reports), self.cy) {
            (true, _) => self.reporter().to_string(),
            (_, Some(_)) => "None".into(),
            (_, None) => if self.x.plain.is_some() { "_Reporter(None, [])" } else { "_Reporter(None)" }.into(),
        }));
        all.extend(self.atoms(args));
        let externs = !self.x.p.code.fun(f).flags.externs.is_empty();
        if let Some(cy) = self.cy {
            if externs && self.elsewhere(at) {
                cy.located.borrow_mut().insert(f.index());
                all.insert(1, self.atom(at).s);
                return e(format!("located_{}({})", f.index(), all.join(", ")), POSTFIX);
            }
            return e(format!("fn_{}({})", f.index(), all.join(", ")), POSTFIX);
        }
        let name = &self.x.fun(f);
        // Functions recurse as deep as the values they walk: an action calls them with the recursion
        // limit raised
        if self.x.plain.is_none() && !is_function(self.f) && self.x.deep[f.index()] {
            all.insert(0, name.clone());
            return self.host("_deep", all, externs.then_some(at)).any(true);
        }
        let any = externs && self.elsewhere(at);
        self.host(name, all, externs.then_some(at)).any(any)
    }

    /// Whether errors at this location are not where the runtime puts those of externs: at the whole
    /// right-hand side, but not at that of an inlined rule
    fn elsewhere(&self, at: &Atom) -> bool {
        !is_function(self.f) && *at != Atom::Here
    }

    /// A call. `at`: where an error is that an extern raises in it
    fn host(&self, f: &str, mut args: Vec<String>, at: Option<&Atom>) -> E {
        let at = at.filter(|at| self.elsewhere(at));
        if let (Some(at), Some(pl)) = (at, &self.x.plain) {
            args.insert(0, self.atom(at).s);
            let name = match f.strip_prefix(self.externs()).and_then(|f| f.strip_prefix('.')) {
                Some(ext) => {
                    args.insert(1, self.externs().into());
                    format!("x_{}", ext)
                }
                None => f.trim_start_matches('_').to_string(),
            };
            pl.located.borrow_mut().insert(name.clone());
            return e(format!("_p_located_{}({})", name, args.join(", ")), POSTFIX);
        }
        match at {
            Some(at) if self.cy.is_some() => e(format!("located({}, {}, ({}))", self.atom(at).s, f, tuple_body(&args)), POSTFIX),
            Some(at) => {
                args.splice(0..0, [self.atom(at).s, f.to_string()]);
                e(format!("_located({})", args.join(", ")), POSTFIX)
            }
            None => e(format!("{}({})", f, args.join(", ")), POSTFIX),
        }
    }

    /// Whether this function gets one of the things that others need. (If it does not, it only calls
    /// `#[check]` functions with it, which do not use it.)
    fn has(&self, what: fn(&Shape) -> bool) -> bool {
        match self.f.kind {
            _ if is_function(self.f) => what(&shape(self.x, self.id())),
            _ => what(&Shape { externs: true, loc: true, reports: false }),
        }
    }

    /// Whether evaluating the operand does more than give a value
    fn effect(&self, a: &Atom) -> bool {
        fn end(b: &Body, x: &End) -> bool {
            match x {
                End::Yield(xs) => xs.iter().any(|a| b.effect(a)),
                End::If { cond, then, else_ } => b.effect(cond) || end(b, &then.end) || end(b, &else_.end),
                _ => unreachable!("not an expression"),
            }
        }
        let Atom::Var(v) = a else { return false };
        if self.plan.place(*v) == Place::Name {
            return false;
        }
        match self.plan.def(*v) {
            Def::Param => false,
            Def::Op(op) => self.plan.has_effect(op) || operands(&self.x.p.code, POLICY.int, op).into_iter().any(|a| self.effect(a)),
            Def::Join(x) => end(self, x),
            Def::Part(on, p) => self.effect(&on[p.as_ref().expect("in place").on]),
        }
    }

    /// Operands that are written after `next`, but come before it: what to compute first, and the operands
    fn ordered(&self, xs: &[Atom], next: &Atom) -> (Vec<String>, Vec<String>) {
        let mut first = vec![];
        let late = self.effect(next) || xs.len() > 1 && xs.iter().filter(|a| self.effect(a)).count() > 1;
        let xs = xs.iter().map(|a| {
            let s = self.atom(a).s;
            if !late || !self.effect(a) {
                return s;
            }
            let name = self.fresh("_h");
            first.push(format!("{} := {}", name, s));
            name
        });
        let xs = xs.collect();
        (first, xs)
    }

    fn op(&self, op: &Op, ty: TyId) -> E {
        let x = self.x;
        let fun = |f: &'static str, args: Vec<String>| e(format!("{}({})", self.rt(f), args.join(", ")), POSTFIX);
        if let Some(cy) = self.cy {
            match op {
                Op::Ctor { ty, ctor, .. } => return e(cy.node((*ty, *ctor), op.atoms().into_iter().map(|a| self.atom(a).s)), POSTFIX),
                Op::Record { ty, .. } if !x.is_syntax_error(*ty) => return e(cy.node((*ty, 0), op.atoms().into_iter().map(|a| self.atom(a).s)), POSTFIX),
                Op::Field { of, ty, field } => return e(self.field(&self.atom(of), *ty, *field), POSTFIX),
                Op::List(xs) => return e(format!("fl_new(a, {})", self.tuple(xs)), POSTFIX),
                Op::Prepend(xs, rest) => {
                    let list = format!("{}{})", xs.iter().map(|h| format!("fl_prepend(a, {}, ", self.atom(h).s)).collect::<String>(), self.atom(rest).s);
                    return e(list + &")".repeat(xs.len() - 1), POSTFIX);
                }
                Op::RangeLoc { lo, hi } => return e(format!("range_loc(a, {}, {})", lo, hi), POSTFIX),
                _ => {}
            }
        }
        if self.x.plain.is_some() {
            let (types, all) = (&x.p.names.types, |xs: &[Atom]| self.atoms(xs));
            match op {
                Op::Ctor { ty, ctor, .. } => {
                    let xs: Vec<String> = op.atoms().into_iter().map(|a| self.atom(a).s).collect();
                    return e(format!("{}({})", types[*ty].ctors[*ctor].name, xs.join(", ")), POSTFIX);
                }
                Op::Record { ty, fields } => return e(format!("{}({})", types[*ty].name, all(fields).join(", ")), POSTFIX),
                Op::List(xs) => return e(format!("[{}]", all(xs).join(", ")), POSTFIX),
                Op::Prepend(xs, rest) if self.is_done(rest) => {
                    let mut xs = all(xs);
                    xs.reverse();
                    return e(format!("[*{}, {}]", self.atom(rest).at(BIT_OR), xs.join(", ")), POSTFIX);
                }
                Op::Call { fun, args, at } if x.pushes(*fun) && !args.last().is_some_and(|a| self.is_done(a)) => return e(format!("{}[::-1]", self.call(*fun, args, at).s), POSTFIX),
                Op::Prepend(xs, rest) => return e(format!("[{}, *{}]", all(xs).join(", "), self.typed(rest).at(BIT_OR)), POSTFIX),
                _ => {}
            }
        }
        match op {
            Op::Prim(p, xs) => self.prim(*p, xs, ty),
            Op::Arith(..) => fun("_i64", vec![self.arith(op).s]),
            Op::Wide(n, _) => e(n.to_string(), UNARY),
            Op::Checked(c, xs, at) => {
                let f = match c {
                    Checked::Div => "_int_div",
                    Checked::Rem => "_int_rem",
                    Checked::Shl => "_int_shl",
                    Checked::Shr => "_int_shr",
                    Checked::ParseInt => "_int_of_string",
                    Checked::ParseFloat => "_float_of_string",
                    Checked::ParseIntBase => "_int_of_base",
                    Checked::ParseHexFloat => "_hex_float",
                    Checked::Unescape => "_unescape",
                };
                fun(f, [self.atoms(xs), vec![self.atom(at).s]].concat())
            }
            Op::Ctor { ty, ctor, args, loc } if x.hosts.get(*ty).is_some() => {
                let names = &x.p.names.types[*ty].ctors[*ctor];
                let mut all = self.host_fields(&names.fields, &x.types().ctors(*ty)[*ctor].fields, args);
                if let (Some(n), Some(l)) = (&names.auto_loc, loc) {
                    all.push(format!("{}=_to_host({})", n, self.atom(l).s));
                }
                e(format!("{}({})", names.name, all.join(", ")), POSTFIX)
            }
            Op::Record { ty, fields } if x.hosts.get(*ty).is_some() => {
                let names = &x.p.names.types[*ty];
                e(format!("{}({})", names.name, self.host_fields(&names.record.fields, x.types().fields(*ty), fields).join(", ")), POSTFIX)
            }
            Op::Record { ty, fields } if x.is_syntax_error(*ty) => fun("SyntaxErrorInfo", self.atoms(fields)),
            Op::Ctor { .. } | Op::Record { .. } => unreachable!("a statement"),
            Op::Field { of, ty, field } => {
                let of = self.atom(of);
                e(self.hosted(format!("{}.{}", of.at(POSTFIX), x.p.names.types[*ty].record.fields[*field]), *ty, x.types().fields(*ty)[*field].ty), POSTFIX).any(of.any)
            }
            Op::Tuple(xs) => e(self.tuple(xs), POSTFIX),
            Op::List(xs) => e(format!("FrozenList._wrap({})", self.tuple(xs)), POSTFIX),
            Op::Prepend(xs, rest) => {
                // The list is written first
                let (vars, heads) = self.ordered(xs, rest);
                let rest = self.typed(rest);
                let list = heads.iter().rev().fold(rest.at(POSTFIX), |l, h| format!("{}.prepend({})", l, h));
                in_order(vars, e(list, POSTFIX).any(rest.any))
            }
            Op::Some(v) if x.wraps(ty) => fun("Some", vec![self.atom(v).s]),
            Op::Some(v) => self.atom(v),
            Op::Concat(xs) if xs.len() == 2 => {
                let (a, b) = (self.atom(&xs[0]), self.atom(&xs[1]));
                e(format!("{} + {}", a.at(SUM), b.at(PRODUCT)), SUM).any(a.any || b.any)
            }
            Op::Concat(xs) => e(format!("\"\".join({})", self.tuple(xs)), POSTFIX),
            Op::Call { fun, args, at } => self.call(*fun, args, at),
            Op::Extern { ext, args, at } => self.host(&format!("{}.{}", self.externs(), x.p.names.externs[*ext]), self.atoms(args), Some(at)).any(true),
            Op::RangeLoc { lo, hi } => e(format!("_range_loc(__l, {}, {}, __loc)", lo, hi), POSTFIX),
            Op::State(h) if x.plain.is_some() => e(format!("__x.states.{}", x.p.names.state[*h]), POSTFIX),
            Op::State(h) => e(if self.cy.is_some() { format!("state(a, {})", h) } else { format!("__x[{}]", h + 1) }, POSTFIX).any(self.cy.is_none()),
            Op::Trace(..) => unreachable!("only in the interpreter"),
        }
    }

    /// `+`, `-` and `*` on Python's integers: only the whole is brought to 64 bits
    fn arith(&self, op: &Op) -> E {
        let Op::Arith(a, xs, _) = op else { unreachable!() };
        let operand = |a: &Atom| match a {
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Op(op @ Op::Arith(..)) => self.arith(op),
                _ => self.atom(a),
            },
            a => self.atom(a),
        };
        let (sign, p) = match a {
            Arith::Neg => return e(format!("-{}", operand(&xs[0]).at(UNARY)), UNARY),
            Arith::Add => ("+", SUM),
            Arith::Sub => ("-", SUM),
            Arith::Mul => ("*", PRODUCT),
        };
        e(format!("{} {} {}", operand(&xs[0]).at(p), sign, operand(&xs[1]).at(p + 1)), p)
    }

    fn prim(&self, p: Prim, xs: &[Atom], ty: TyId) -> E {
        let a = |i: usize| self.atom(&xs[i]);
        let binary = |sign: &str, p: u8, inner: u8| {
            let (x, y) = (a(0), a(1));
            e(format!("{} {} {}", x.at(inner), sign, y.at(inner)), p).any(x.any || y.any)
        };
        let fun = |f: &'static str| e(format!("{}({})", self.rt(f), a(0).s), POSTFIX);
        let all = |f: &'static str| e(format!("{}({})", self.rt(f), self.atoms(xs).join(", ")), POSTFIX);
        if let Prim::Eq(_) | Prim::Ne(_) = p {
            if let (Some(a), Some(b)) = (self.constant(&xs[0]), self.constant(&xs[1])) {
                return self.literal(&Lit::Bool((a == b) == matches!(p, Prim::Eq(_))));
            }
        }
        // A method of the first operand
        let method = |f: &str| {
            let x = self.typed(&xs[0]);
            e(format!("{}.{}({})", x.at(POSTFIX), f, self.atoms(&xs[1..]).join(", ")), POSTFIX).any(x.any)
        };
        if self.cy.is_some() {
            match p {
                Prim::Append => return e(format!("fl_append(a, {}, {})", a(0).s, a(1).s), POSTFIX),
                Prim::Reverse => return e(format!("fl_reverse(a, {})", a(0).s), POSTFIX),
                Prim::Len => return e(format!("fl_len({})", a(0).s), POSTFIX),
                Prim::Chars => return e(format!("fl_new(a, {})", a(0).s), POSTFIX),
                _ => {}
            }
        }
        if let Some(pl) = &self.x.plain {
            match p {
                Prim::Append => return e(format!("[*{}, *{}]", self.typed(&xs[0]).at(BIT_OR), self.typed(&xs[1]).at(BIT_OR)), POSTFIX),
                Prim::Reverse => {
                    if let Some(Def::Op(Op::Call { fun, args, at })) = xs[0].var().filter(|v| self.plan.place(*v) == Place::InPlace).map(|v| self.plan.def(v)) {
                        if self.x.pushes(*fun) && !args.last().is_some_and(|a| self.is_done(a)) {
                            return self.call(*fun, args, at);
                        }
                    }
                    let x = self.typed(&xs[0]).at(POSTFIX);
                    // (The list of a symbol may be backwards already, and nothing else has it)
                    if let Some(own) = x.strip_suffix("[::-1]").filter(|_| self.f.params.iter().any(|p| xs[0].var() == Some(p.var) && matches!(p.source, ParamSource::Rhs(_)))) {
                        return e(own.to_string(), POSTFIX);
                    }
                    return e(format!("{}[::-1]", x), POSTFIX);
                }
                Prim::Chars => return e(format!("list({})", a(0).s), POSTFIX),
                Prim::Split => return all("_str_split"),
                Prim::WithLoc => {
                    // (The location is evaluated first)
                    pl.with_loc.borrow_mut().insert(ty.index());
                    return e(format!("_p_at_{}({}, {})", pl.id(ty), a(0).s, a(1).s), POSTFIX);
                }
                Prim::LocOf => {
                    let of = self.atom_ty(&xs[0]).expect("a variant");
                    pl.loc_of.borrow_mut().insert(of.index());
                    return e(format!("_p_loc_{}({})", pl.id(of), a(0).s), POSTFIX);
                }
                _ => {}
            }
        }
        match p {
            Prim::IntAnd => binary("&", BIT_AND, BIT_AND + 1),
            Prim::IntOr => binary("|", BIT_OR, BIT_OR + 1),
            Prim::IntXor => binary("^", BIT_XOR, BIT_XOR + 1),
            Prim::IntNot => {
                let x = a(0);
                e(format!("~{}", x.at(UNARY)), UNARY).any(x.any)
            }
            Prim::IntLt => binary("<", COMPARE, BIT_OR),
            Prim::IntLe => binary("<=", COMPARE, BIT_OR),
            Prim::IntGt => binary(">", COMPARE, BIT_OR),
            Prim::IntGe => binary(">=", COMPARE, BIT_OR),
            Prim::Eq(Scalar::Enum(_)) => binary("is", COMPARE, BIT_OR).any(false),
            Prim::Ne(Scalar::Enum(_)) => binary("is not", COMPARE, BIT_OR).any(false),
            Prim::Eq(_) => binary("==", COMPARE, BIT_OR),
            Prim::Ne(_) => binary("!=", COMPARE, BIT_OR),
            Prim::Not => negate(a(0)),
            Prim::IntToStr => fun("str"),
            Prim::Join => fun("\"\".join"),
            Prim::Append => {
                let (x, y) = (self.typed(&xs[0]), self.typed(&xs[1]));
                e(format!("{} + {}", x.at(SUM), y.at(PRODUCT)), SUM).any(x.any || y.any)
            }
            Prim::Reverse => e(format!("FrozenList(reversed({}))", self.typed(&xs[0]).s), POSTFIX),
            Prim::Len => fun("len"),
            Prim::Chars => fun("FrozenList"),
            Prim::StrContains => all("_str_contains"),
            Prim::StartsWith => all("_str_starts"),
            Prim::EndsWith => all("_str_ends"),
            Prim::Slice => all("_str_slice"),
            Prim::Replace => all("_str_replace"),
            Prim::Trim => all("_str_trim"),
            Prim::TrimStart => all("_str_trim_start"),
            Prim::TrimEnd => all("_str_trim_end"),
            Prim::ToLower => all("_str_lower"),
            Prim::ToUpper => all("_str_upper"),
            Prim::JoinWith => all("_str_join"),
            Prim::StrLen => fun("len"),
            Prim::Split => e(format!("{}({})", if self.cy.is_some() { "fl_new" } else { "FrozenList" }, [self.cy.map(|_| "a".to_string()), Some(all("_str_split").s)].into_iter().flatten().collect::<Vec<_>>().join(", ")), POSTFIX),
            Prim::IntToFloat => fun("float"),
            Prim::FloatToStr => fun("repr"),
            Prim::CharCode => fun("_char_code"),
            Prim::CharOf => fun("_char_of"),
            Prim::Quote => fun("_quote"),
            Prim::LocOf => self.loc_of(&xs[0]),
            Prim::SameStart => {
                let (l, m) = (a(0), a(1));
                // (A location that was the host's has no offset)
                let part = if self.x.hosts.loc.is_some() { "start[1:]" } else { "start" };
                e(format!("{}.{} == {}.{}", l.at(POSTFIX), part, m.at(POSTFIX), part), COMPARE).any(l.any || m.any)
            }
            Prim::WithLoc if self.host_of(&xs[1]).is_some() => match &self.host_of(&xs[1]).unwrap().loc {
                Some(l) => {
                    let (vars, loc) = self.ordered(&xs[..1], &xs[1]);
                    in_order(vars, e(format!("_host_at({}, {}, {})", a(1).s, py_str(l), loc[0]), POSTFIX).any(true))
                }
                None => a(1),
            },
            Prim::WithLoc => {
                let (vars, loc) = self.ordered(&xs[..1], &xs[1]);
                in_order(vars, e(format!("{}({}, {})", self.rt("_at"), a(1).s, loc[0]), POSTFIX).any(true))
            }
            Prim::MapGet if self.x.wraps(ty) => e(format!("{}({}, {})", self.rt("_map_some"), self.typed(&xs[0]).s, a(1).s), POSTFIX),
            Prim::MapGet => method("get"),
            Prim::MapSet => method("set"),
            Prim::MapRemove => method("remove"),
        }
    }

    /// The host's type of the value, if it has one
    fn host_of(&self, a: &Atom) -> Option<&crate::backend::host::Host> {
        match self.x.types().get(self.atom_ty(a)?) {
            Type::Named(d) => self.x.hosts.get(*d),
            _ => None,
        }
    }

    /// The automatic field is `loc_` in constructors with a `loc` field of another type
    fn loc_of(&self, a: &Atom) -> E {
        let x = self.atom(a);
        if let Some(l) = self.host_of(a).and_then(|h| h.loc.as_ref()) {
            // (The class of all constructors may not say that they have it)
            return e(format!("_of_host(getattr({}, {}))", x.s, py_str(l)), POSTFIX);
        }
        let Some(Type::Named(def)) = self.atom_ty(a).map(|t| self.x.types().get(t)) else { unreachable!("loc_of of a non-variant") };
        let mut renamed: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
        for (k, c) in self.x.p.names.types[*def].ctors.iter().enumerate() {
            if let Some(l) = c.auto_loc.as_deref().filter(|l| *l != "loc") {
                renamed.entry(l).or_default().push(match self.cy {
                    Some(cy) => cy.class((*def, k)),
                    None => c.name.clone(),
                });
            }
        }
        if renamed.is_empty() {
            return e(format!("{}.loc", x.at(POSTFIX)), POSTFIX).any(x.any);
        }
        // (The base class then declares no `loc`)
        let v = self.fresh("_v");
        let mut s = String::new();
        for (k, (l, cs)) in renamed.iter().enumerate() {
            let x = if k == 0 { format!("{} := {}", v, x.s) } else { v.clone() };
            let x = if k == 0 { format!("({})", x) } else { x };
            s += &format!("{}.{} if isinstance({}, ({},)) else ", v, l, x, cs.join(", "));
        }
        e(format!("{}getattr({}, \"loc\")", s, v), TERNARY).any(true)
    }
}

/// The index at which a rest starts
fn start((_, at, more): &(String, String, usize)) -> String {
    if *more == 0 { at.clone() } else { format!("{} + {}", at, more) }
}

/// `x`, but `first` before it
fn in_order(first: Vec<String>, x: E) -> E {
    if first.is_empty() {
        return x;
    }
    let n = first.len();
    e(format!("({}, {})[{}]", first.join(", "), x.s, n), POSTFIX).any(x.any)
}

fn negate(x: E) -> E {
    match x.s.strip_prefix("not ") {
        Some(s) if x.p == NOT => e(s, NOT),
        _ => e(format!("not {}", x.at(NOT)), NOT),
    }
}

fn junction(mut xs: Vec<E>, sign: &str, p: u8) -> E {
    match xs.len() {
        1 => xs.remove(0),
        _ => e(xs.iter().map(|x| x.at(p)).collect::<Vec<_>>().join(sign), p).any(xs.iter().any(|x| x.any)),
    }
}
