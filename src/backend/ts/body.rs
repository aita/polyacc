//! Functions and actions in TypeScript, from the lowered code: `emit::flow` decides which statements
//! there are and in which order, `emit::nest` what goes into an expression; this prints them.
//!
//! TypeScript follows what tests say about a variable or a property of one: after `x.tag === "Num"`
//! the rest of the arm can read `x._0`. It also refuses a test that cannot succeed by what it knows,
//! as in a second `match` on `x` there, and a constant that is assigned counts as such knowledge. So
//! this notes what TypeScript knows (`known`, `tested`, `compared`), and writes `(x as Expr)` where
//! that would be in the way.

use super::types::Cx;
use super::{comment, ts_float, ts_str, KEYWORDS, RESERVED};
use crate::emit::matching::{Path, Step, Test};
use crate::emit::{flow, locals, logic, nest, Cond, Conditional, Def, EffectsInExpr, Exit, Move, NestPolicy, Place, Plan, Stm, Value};
use crate::grammar::{GSym, FIRST_TOKEN};
use crate::ir::code::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// Errors are exceptions, so anything can be in an expression, which JavaScript evaluates from left to
/// right
pub const POLICY: NestPolicy = NestPolicy {
    effects: EffectsInExpr::LeftToRight,
    int: IntModel::Wrap64,
    // (So that no text stands for a state before and after it changes)
    statement: |op| matches!(op, Op::State(_)),
    conditional: Conditional::Any,
    native: false,
    switch: |t| !matches!(t, Test::Bool(_) | Test::IsSome(_)),
    open_enums: false,
    max_depth: 16,
};

/// An expression, and how tightly it binds, so that parentheses are only where TypeScript or a reader
/// needs them
#[derive(Clone, Debug)]
struct E {
    s: String,
    p: u8,
    /// A constant or a new value: TypeScript knows more about it than its Pact type says
    narrow: bool,
    /// Of an array that is made here: what is between the brackets
    items: Option<String>,
    /// What is known to equal a constant if this is true, and if it is false
    yes: Vec<String>,
    no: Vec<String>,
}

/// `c ? a : b`, and `x as T`
const CONDITIONAL: u8 = 0;
const OR: u8 = 1;
const AND: u8 = 2;
const BIT_OR: u8 = 3;
const BIT_XOR: u8 = 4;
const BIT_AND: u8 = 5;
const EQUAL: u8 = 6;
const COMPARE: u8 = 7;
const SUM: u8 = 8;
const PRODUCT: u8 = 9;
const UNARY: u8 = 10;
const POSTFIX: u8 = 11;

fn e(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p, narrow: false, items: None, yes: vec![], no: vec![] }
}

fn constant(s: impl Into<String>, p: u8) -> E {
    E { narrow: true, ..e(s, p) }
}

fn array(items: String) -> E {
    E { items: Some(items.clone()), ..constant(format!("[{}]", items), POSTFIX) }
}

fn call_of(f: impl AsRef<str>, args: &[String]) -> E {
    e(format!("{}({})", f.as_ref(), args.join(", ")), POSTFIX)
}

impl E {
    /// As an operand of something that binds as tightly as `p`
    fn at(&self, p: u8) -> String {
        if self.p >= p { self.s.clone() } else { format!("({})", self.s) }
    }

    /// A property, or a method and its arguments
    fn dot(&self, member: &str) -> E {
        e(format!("{}.{}", self.at(POSTFIX), member), POSTFIX)
    }

    fn call(&self, method: &str, args: &[String]) -> E {
        self.dot(&format!("{}({})", method, args.join(", ")))
    }

    /// (`as` binds as `<` does, but a type after it would go on with a `|`)
    fn cast(&self, ty: &str) -> E {
        e(format!("{} as {}", self.at(SUM), ty), CONDITIONAL)
    }

    /// What TypeScript knows this by, if it is a variable or a property of one: `!` makes no difference
    fn key(&self) -> Option<String> {
        let plain = self.s.chars().all(|c| c.is_alphanumeric() || "_$.![]".contains(c));
        (plain && !self.narrow && !self.s.contains("[$")).then(|| self.s.replace('!', ""))
    }
}

/// What a `fn` takes before its parameters
struct Shape {
    externs: bool,
    loc: bool,
    reports: bool,
}

fn shape(f: &Fun) -> Shape {
    Shape { externs: !f.flags.externs.is_empty(), loc: f.flags.uses_loc.holds(POLICY.int), reports: f.flags.reports }
}

/// What a function that code calls is named
fn fn_name(x: &Cx, id: FunId) -> String {
    let f = x.p.code.fun(id);
    match f.kind {
        FunKind::Clause { .. } => format!("$op_{}", f.name),
        FunKind::Init { .. } => format!("$init_{}", f.name),
        _ => format!("$fn_{}", x.p.code.fun_name(id)),
    }
}

/// The call of a function
pub fn call(x: &Cx, f: FunId, externs: &str, args: &[String], loc: &str) -> String {
    let s = shape(x.p.code.fun(f));
    let mut all = vec![];
    all.extend(s.externs.then(|| externs.to_string()));
    all.extend(s.loc.then(|| loc.to_string()));
    all.extend(s.reports.then(|| "$r".to_string()));
    all.extend(args.iter().cloned());
    format!("{}({})", fn_name(x, f), all.join(", "))
}

/// The `fn` declarations of the spec, `$fn_<name>`. They take the externs, the location where their
/// errors are and the collector of the reports before their own parameters, those of them that they
/// need. So do the clauses and initial states of the handlers
pub fn functions(x: &Cx) -> Vec<String> {
    let mut out = vec![];
    for (id, f) in x.p.code.callable() {
        let s = shape(f);
        let mut b = Body::new(x, f);
        b.done = f.params.last().map(|p| p.var).filter(|_| x.pushes(id));
        let mut ps = vec![];
        ps.extend(s.externs.then(|| "$x: Externs".to_string()));
        ps.extend(s.loc.then(|| "$loc: Loc".to_string()));
        ps.extend(s.reports.then(|| "$r: $Reporter".to_string()));
        ps.extend(f.params.iter().map(|p| format!("{}: {}", b.names[p.var.index()], x.ts(f.vars[p.var.index()].ty))));
        let ret = if x.types().is_unit(f.ret) { "void".into() } else { x.ts(f.ret) };
        b.function();
        out.push(format!("function {}({}): {} {{", fn_name(x, id), ps.join(", "), ret));
        out.append(&mut b.out);
        out.extend(["}".into(), String::new()]);
    }
    out
}

/// The function for the value of each production (`$ActionFn`). The lines of those that are not in the
/// runtime are added to `out`. Productions with the same action share one.
pub fn actions(x: &Cx, out: &mut Vec<String>) -> Vec<String> {
    let mut values = vec![String::new(); x.p.code.funs.len()];
    let mut all = vec![];
    for (p, a) in x.p.code.actions.iter().enumerate() {
        // Tokens without a value have null, which is `None`, and `()` is undefined
        let unit = |j: usize| matches!(x.p.g.prods[p].rhs[j], GSym::T(t) if t >= FIRST_TOKEN && !x.p.c.tokens[t - FIRST_TOKEN].has_value);
        all.push(match a {
            ProdAction::Accept | ProdAction::BuilderNil => "$mNone".into(),
            ProdAction::Pick(j) if unit(*j) => "$mUnit".into(),
            ProdAction::Pick(0) => "$mFirst".into(),
            ProdAction::Pick(j) => format!("(v) => v[{}]", j),
            ProdAction::BuilderOne if unit(0) => "() => [undefined, null]".into(),
            ProdAction::BuilderOne => "$mSingle".into(),
            ProdAction::BuilderPush { list, elem } if unit(*elem) => format!("(v) => [undefined, v[{}]]", list),
            ProdAction::BuilderPush { list, elem } => format!("$mCons({}, {})", list, elem),
            ProdAction::Freeze => "$mFreeze".into(),
            ProdAction::Run(f) => {
                let value = &mut values[f.index()];
                if value.is_empty() {
                    let fun = x.p.code.fun(*f);
                    *value = simple(x, fun).unwrap_or_else(|| {
                        let mut b = Body::new(x, fun);
                        b.function();
                        out.push(format!("// {}", comment(&fun.name)));
                        out.push(format!("function $a{}($v: readonly unknown[], $l: readonly Loc[], $loc: Loc, $x: $Cx): {} {{", p, x.ts(fun.ret)));
                        out.append(&mut b.out);
                        out.extend(["}".into(), String::new()]);
                        format!("$a{}", p)
                    });
                }
                value.clone()
            }
        });
    }
    all
}

/// `$guard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx, out: &mut Vec<String>) {
    let mut cases = vec![];
    for (h, t) in x.p.g.terminals.iter().enumerate() {
        let Some((_, k)) = t.guarded else { continue };
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f);
        b.function();
        out.push(format!("// {}", comment(&f.name)));
        out.push(format!("function $g{}($v: unknown, $loc: Loc, $x: $Cx): boolean {{", k));
        out.append(&mut b.out);
        out.extend(["}".into(), String::new()]);
        cases.push(format!("    case {}:", h));
        cases.push(format!("      return $g{}(v, loc, x);", k));
    }
    out.push("function $guard(kind: number, v: unknown, loc: Loc, x: $Cx): boolean {".into());
    if !cases.is_empty() {
        out.push("  switch (kind) {".into());
        out.append(&mut cases);
        out.push("  }".into());
    }
    out.extend(["  return false;".into(), "}".into(), String::new()]);
}

/// The function in the runtime that does the same: for an optional symbol, and the empty list
fn simple(x: &Cx, f: &Fun) -> Option<String> {
    let name = match (&f.body.stmts[..], &f.body.end) {
        ([], End::Yield(xs)) => match xs[..] {
            [] => "$mUnit",
            [Atom::Lit(Lit::None(_))] => "$mNone",
            [Atom::Lit(Lit::Nil(t))] if !x.linked(t) => "$mEmpty",
            _ => return None,
        },
        ([Stmt::Let { var, op: Op::Some(of) }], End::Yield(xs)) if xs[..] == [Atom::Var(*var)] => match of {
            Atom::Lit(Lit::Unit) => "$mUnit",
            Atom::Var(v) if f.params.iter().any(|p| p.var == *v && p.source == ParamSource::Rhs(0)) => {
                if x.wrapped(f.vars[v.index()].ty) { "$mSome" } else { "$mFirst" }
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(name.into())
}

/// The variables that are matched on or compared, and those that they may have their values from
fn looked_at(f: &Fun) -> HashSet<VarId> {
    #[derive(Default)]
    struct Uses {
        at: HashSet<VarId>,
        /// The values that a join may give a variable
        from: Vec<(VarId, Vec<VarId>)>,
    }
    fn yields(e: &End, out: &mut Vec<VarId>) {
        match e {
            End::Yield(xs) => out.extend(xs.iter().filter_map(|a| a.var())),
            e => e.branches().iter().for_each(|b| yields(&b.end, out)),
        }
    }
    impl Visit for Uses {
        fn stmt(&mut self, s: &Stmt) {
            match s {
                Stmt::Let { op: Op::Prim(Prim::Eq(_) | Prim::Ne(_), xs), .. } => self.at.extend(xs.iter().filter_map(|a| a.var())),
                Stmt::Unpack { of, .. } => self.at.extend(of.var()),
                Stmt::Join { vars, end } => {
                    let mut from = vec![];
                    yields(end, &mut from);
                    self.from.extend(vars.first().map(|v| (*v, from)));
                }
                _ => {}
            }
        }

        fn end(&mut self, e: &End) {
            if let End::Match(m) = e {
                self.at.extend(m.on.iter().filter_map(|a| a.var()));
            }
        }
    }
    let mut u = Uses::default();
    f.body.visit(&mut u);
    // (A join comes after those in it that give it values)
    for (v, from) in u.from.iter().rev() {
        if u.at.contains(v) {
            u.at.extend(from);
        }
    }
    u.at
}

/// The variables that are not only matched on and given to a parameter that is only walked
fn copied(f: &Fun) -> HashSet<VarId> {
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

/// What a test that succeeded says
#[derive(PartialEq)]
enum Is {
    Ctor(usize, usize),
    Some,
    /// One of these constants or constructors (`wanted`)
    Among(Vec<String>),
}

/// A part of a value
struct Part {
    e: E,
    /// Its type, if that matters
    ty: Option<TyId>,
    /// How many of the first elements of the list are not in it
    skip: usize,
    /// Of a list that is only walked: the variable that has the number of the elements before those
    start: Option<String>,
}

impl Part {
    /// The number of element `n`
    fn index(&self, n: usize) -> String {
        match (&self.start, self.skip + n) {
            (Some(s), 0) => s.clone(),
            (Some(s), n) => format!("{} + {}", s, n),
            (None, n) => n.to_string(),
        }
    }
}

struct Body<'a> {
    x: &'a Cx<'a>,
    f: &'a Fun,
    /// In a function that makes the array of a comprehension: the parameter with that array
    done: Option<VarId>,
    plan: Plan<'a>,
    /// Of the variables; empty for those that are printed in place
    names: Vec<String>,
    /// The rests of arrays that are only walked: the array, the variable with the start, and how many more
    /// elements are not in it. A rest of any other array is a copy
    rests: HashMap<VarId, (String, String, usize)>,
    /// The variables that need a value of their own, if they are such rests
    copied: HashSet<VarId>,
    /// Lines
    out: Vec<String>,
    indent: usize,
    looked_at: HashSet<VarId>,
    /// The tests that succeeded around this place
    known: RefCell<Vec<(String, Is)>>,
    /// What was tested so far, and by which match: that may test it again
    tested: RefCell<HashMap<String, *const Atom>>,
    /// The tests that failed so far, of what and for which constant: TypeScript refuses them again
    failed: RefCell<HashSet<(String, String)>>,
    /// What is known to equal a constant around this place
    equal: RefCell<Vec<String>>,
    /// What may be known to equal one after an earlier statement, and the comparisons so far
    compared: RefCell<HashSet<String>>,
    comparisons: RefCell<HashSet<(String, String)>>,
    /// In a function in an expression, where TypeScript forgets what it knows
    inside: Cell<bool>,
    /// The variables of the levels of the reports around this place, and the number of all so far
    levels: Vec<String>,
    reports: usize,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun) -> Body<'a> {
        let plan = nest(&x.p.code, f, &POLICY.or_flat());
        // (The names of our own start with `$`)
        let taken = |s: &str| KEYWORDS.contains(&s) || RESERVED.contains(&s);
        let legal = |s: &str| if taken(s) { format!("{}_", s) } else { s.into() };
        let names = locals(f, &plan, &legal, &taken);
        Body {
            x,
            f,
            done: None,
            plan,
            names,
            rests: HashMap::new(),
            copied: copied(f),
            out: vec![],
            indent: 1,
            looked_at: looked_at(f),
            known: Default::default(),
            tested: Default::default(),
            failed: Default::default(),
            equal: Default::default(),
            compared: Default::default(),
            comparisons: Default::default(),
            inside: Cell::new(false),
            levels: vec![],
            reports: 0,
        }
    }

    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push(format!("{}{}", "  ".repeat(self.indent), s.as_ref()));
    }

    /// The whole body, without the braces
    fn function(&mut self) {
        let (f, x) = (self.f, self.x);
        let exit = if !x.types().is_unit(f.ret) || f.loops { Exit::Return } else { Exit::Fall };
        let stms = flow::flow(f, &self.plan, &POLICY, exit, &|_| false);
        let read = flow::reads(&stms, &self.plan);
        for p in &f.params {
            if let (ParamSource::Rhs(j), true) = (p.source, read.contains(&p.var)) {
                let v = if f.kind == FunKind::Guard { "$v".to_string() } else { format!("$v[{}]", j) };
                self.line(format!("const {} = {} as {};", self.names[p.var.index()], v, self.ty(p.var)));
            }
        }
        if f.loops {
            for p in f.params.iter().filter(|p| p.walked && p.assigned && !x.linked(f.vars[p.var.index()].ty)) {
                let name = self.names[p.var.index()].clone();
                let start = format!("$i_{}", name);
                self.line(format!("let {} = 0; // where the rest of {} starts", start, name));
                self.rests.insert(p.var, (name, start, 0));
            }
            self.line("for (;;) {");
            self.inner(&stms);
            self.line("}");
        } else {
            self.stms(&stms);
        }
        if f.kind == FunKind::Action && exit == Exit::Fall && flow::falls(&stms) {
            self.line("return undefined;");
        }
    }

    // ---------------- Statements ----------------

    fn inner(&mut self, stms: &[Stm]) {
        self.indent += 1;
        self.stms(stms);
        self.indent -= 1;
    }

    fn stms(&mut self, stms: &[Stm]) {
        stms.iter().for_each(|s| self.stm(s));
    }

    fn var(&self, v: VarId) -> TyId {
        self.f.vars[v.index()].ty
    }

    fn ty(&self, v: VarId) -> String {
        self.x.ts(self.var(v))
    }

    /// A value that the variable gets. If the variable is matched on, TypeScript must not know more about
    /// it than its type says
    fn given(&self, v: VarId, value: E) -> String {
        let more = value.narrow || value.key().is_some_and(|k| self.seen(&k) || self.known.borrow().iter().any(|(s, _)| *s == k));
        if more && self.looked_at.contains(&v) && self.x.union(self.var(v)) { value.cast(&self.ty(v)).s } else { value.s }
    }

    fn define(&mut self, v: VarId, value: E) {
        self.line(format!("const {}: {} = {};", self.names[v.index()], self.ty(v), self.given(v, value)));
    }

    fn stm(&mut self, s: &Stm) {
        match s {
            Stm::Let(v, op) => self.define(*v, self.op(op, self.var(*v))),
            Stm::Choose(v, x) => self.define(*v, self.value(x, self.var(*v))),
            Stm::Part(v, on, p) => {
                let part = self.place(on, p);
                if let Some(start) = part.start {
                    self.rests.insert(*v, (part.e.s, start, part.skip));
                    if !self.copied.contains(v) {
                        return;
                    }
                }
                let value = self.part(on, p);
                // The whole value: another name for the same variable
                let same = self.names.iter().position(|n| *n == value.s).is_some_and(|k| !self.f.params.iter().any(|p| p.assigned && p.var.index() == k));
                if same && !self.f.vars[v.index()].from_source {
                    self.names[v.index()] = value.s;
                } else {
                    self.define(*v, value);
                }
            }
            Stm::Select(v, on, alts) => {
                let name = self.names[v.index()].clone();
                let (last, tested) = alts.split_last().expect("an alternative");
                if let Part { e, start: Some(_), .. } = self.place(on, &last.1) {
                    // The rest of a list that is only walked: where it starts
                    let starts = |p: &Path| self.place(on, p).index(0);
                    let before = self.known.borrow().len();
                    let some = tested.iter().map(|(tests, p)| format!("{} ? {} : ", self.all(on, tests).at(OR), starts(p)));
                    let start = format!("{}{}", some.collect::<String>(), starts(&last.1));
                    self.known.borrow_mut().truncate(before);
                    self.line(format!("const $i_{}: number = {};", name, start));
                    self.rests.insert(*v, (e.s.clone(), format!("$i_{}", name), 0));
                    if self.copied.contains(v) {
                        self.line(format!("const {}: {} = {}.slice($i_{});", name, self.ty(*v), e.at(POSTFIX), name));
                    }
                    return;
                }
                self.line(format!("let {}: {};", name, self.ty(*v)));
                for (k, (tests, p)) in tested.iter().enumerate() {
                    let before = self.known.borrow().len();
                    self.line(format!("{}if ({}) {{", if k == 0 { "" } else { "} else " }, self.all(on, tests).s));
                    self.line(format!("  {} = {};", name, self.given(*v, self.part(on, p))));
                    self.known.borrow_mut().truncate(before);
                    self.fails(on, tests);
                }
                self.line("} else {");
                self.line(format!("  {} = {};", name, self.given(*v, self.part(on, &last.1))));
                self.line("}");
            }
            Stm::Declare(v) => self.line(format!("let {}: {};", self.names[v.index()], self.ty(*v))),
            Stm::Assign(v, x) => self.line(format!("{} = {};", self.names[v.index()], self.given(*v, self.value(x, self.var(*v))))),
            // (No operation that is a statement needs its type)
            Stm::Do(op) => self.line(format!("{};", self.op(op, self.f.ret).s)),
            Stm::Drop(x) => self.line(format!("void {};", self.value(x, self.f.ret).at(UNARY))),
            Stm::SetState(h, a) => self.line(format!("$x.s.{} = {};", self.x.p.names.state[*h], self.atom(a).s)),
            Stm::Report { level, diagnostic, body } => {
                self.reports += 1;
                let name = if self.reports == 1 { "$level".to_string() } else { format!("$level{}", self.reports) };
                let d = self.diagnostic(diagnostic);
                self.line(format!("const {} = $r.level({}, {});", name, ts_str(level.name()), d));
                self.line(format!("if ({} !== \"none\") {{", name));
                self.levels.push(name);
                self.inner(body);
                self.levels.pop();
                self.line("}");
            }
            Stm::Record { diagnostic, message, at, .. } => {
                let d = self.diagnostic(diagnostic);
                let level = self.levels.last().expect("in a report");
                self.line(format!("$r.add({}, {}, {}, {});", level, d, self.atom(message).s, self.atom(at).s));
            }
            Stm::If(arms, other) => {
                let mut after = vec![];
                for (k, (cond, b)) in arms.iter().enumerate() {
                    let before = (self.known.borrow().len(), self.equal.borrow().len());
                    let mut c = self.cond(cond, false);
                    self.line(format!("{}if ({}) {{", if k == 0 { "" } else { "} else " }, c.s));
                    self.equal.borrow_mut().extend(c.yes.iter().cloned());
                    if let Cond::Not(c) = cond {
                        self.refuted(c);
                    }
                    self.inner(b);
                    self.refuted(cond);
                    self.known.borrow_mut().truncate(before.0);
                    self.equal.borrow_mut().truncate(before.1);
                    self.compared.borrow_mut().extend(c.no);
                    after.append(&mut c.yes);
                }
                if !other.is_empty() {
                    self.line("} else {");
                    self.inner(other);
                    // (Only this arm may go on)
                    self.compared.borrow_mut().extend(after);
                }
                self.line("}");
            }
            Stm::Switch { on, cases, default } => {
                let (v, ty) = (self.atom(on), self.atom_ty(on));
                let v = self.open(std::slice::from_ref(*on), v, ty);
                let v = if v.narrow { v.cast(&self.tested_type(&cases[0].0[0])) } else { v };
                let key = v.key();
                let tag = if let Test::Ctor { ty, .. } = cases[0].0[0] { v.dot(self.x.tag_field(ty)).s } else { v.s };
                self.line(format!("switch ({}) {{", tag));
                self.indent += 1;
                for (tests, b) in cases {
                    let head = |t: &Test| match t {
                        Test::Ctor { ty, ctor } | Test::Enum { ty, ctor } => self.x.tag(*ty, *ctor),
                        Test::Str(s) => ts_str(s),
                        Test::Int(n) => integer(*n).s,
                        t => unreachable!("no switch on {:?}", t),
                    };
                    let heads: Vec<String> = tests.iter().map(head).collect();
                    let (last, others) = heads.split_last().expect("a case");
                    others.iter().for_each(|h| self.line(format!("case {}:", h)));
                    self.line(format!("case {}: {{", last));
                    let before = self.known.borrow().len();
                    if let Some(k) = &key {
                        let is = if let [Test::Ctor { ty, ctor }] = tests[..] { Is::Ctor(ty, ctor) } else { Is::Among(tests.iter().map(wanted).collect()) };
                        self.known.borrow_mut().push((k.clone(), is));
                    }
                    self.case(b);
                    self.known.borrow_mut().truncate(before);
                }
                match default {
                    Some(b) if b.is_empty() => {}
                    Some(b) => {
                        self.line("default: {");
                        self.case(b);
                    }
                    None => {
                        self.line("default:");
                        self.line("  $unreachable();");
                    }
                }
                self.indent -= 1;
                self.line("}");
            }
            Stm::Block(l, b) => {
                self.line(format!("{}: {{", label(*l)));
                self.inner(b);
                self.line("}");
            }
            Stm::Break(l) => self.line(format!("break {};", label(*l))),
            Stm::Return(Some(v)) => self.line(format!("return {};", self.value(v, self.f.ret).s)),
            Stm::Return(None) => self.line(if self.f.kind == FunKind::Action { "return undefined;" } else { "return;" }),
            Stm::Result(_) => unreachable!("only `()` falls"),
            Stm::Again(ms) => {
                for m in ms {
                    // The variable that changes: of a list that is only walked, its start
                    let target = |i: &usize| {
                        let v = self.f.params[*i].var;
                        self.rests.get(&v).map_or_else(|| (self.names[v.index()].clone(), self.ty(v)), |r| (r.1.clone(), "number".into()))
                    };
                    let value = |i: &usize, a: &Atom| if self.rests.contains_key(&self.f.params[*i].var) { self.whole(a).index(0) } else { self.atom(a).s };
                    let hold = |name: &str| format!("$next_{}", name.trim_start_matches('$'));
                    self.line(match m {
                        Move::Set(i, a) => format!("{} = {};", target(i).0, value(i, a)),
                        Move::Hold(i, a) => {
                            let (name, ty) = target(i);
                            format!("const {}: {} = {};", hold(&name), ty, value(i, a))
                        }
                        Move::Take(i) => format!("{} = {};", target(i).0, hold(&target(i).0)),
                    });
                }
                self.line("continue;");
            }
            Stm::Fail { message, at } => self.line(format!("$fail({}, {});", self.atom(message).s, self.atom(at).s)),
            Stm::Unreachable => self.line("$unreachable();"),
        }
    }

    /// Note what the condition says when it does not hold
    fn refuted(&self, c: &Cond) {
        if let Cond::Tests { on, any } = c {
            if let [tests] = &any[..] {
                self.fails(on, tests);
            }
        }
    }

    /// The statements of a case, and its end
    fn case(&mut self, b: &[Stm]) {
        self.inner(b);
        if flow::falls(b) {
            self.line("  break;");
        }
        self.line("}");
    }

    fn diagnostic(&self, d: &Option<&Atom>) -> String {
        d.map_or("null".into(), |d| self.atom(d).s)
    }

    // ---------------- Expressions ----------------

    fn atoms(&self, xs: &[Atom]) -> Vec<String> {
        xs.iter().map(|a| self.atom(a).s).collect()
    }

    fn atom(&self, a: &Atom) -> E {
        match a {
            Atom::Lit(l) => self.literal(l),
            Atom::Here => e("$loc", POSTFIX),
            Atom::RhsLoc(i) => e(format!("$l[{}]!", i), POSTFIX),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => e(&self.names[v.index()], POSTFIX),
            Atom::Var(v) => match self.plan.def(*v).clone() {
                Def::Op(op) => self.op(op, self.var(*v)),
                Def::Join(end) => self.conditional(end),
                Def::Part(on, p) => self.part(on, &p.expect("a part in one place")),
                Def::Param => unreachable!("a parameter has a name"),
            },
        }
    }

    fn literal(&self, l: &Lit) -> E {
        match l {
            Lit::Int(n) => integer(*n),
            Lit::Float(f) => constant(ts_float(*f), if f.is_sign_negative() { UNARY } else { POSTFIX }),
            Lit::Bool(b) => constant(b.to_string(), POSTFIX),
            Lit::Str(s) => constant(ts_str(s), POSTFIX),
            Lit::Unit => constant("undefined", POSTFIX),
            Lit::Enum { ty, ctor } => constant(self.x.tag(*ty, *ctor), POSTFIX),
            Lit::None(_) => constant("null", POSTFIX),
            Lit::Nil(t) if self.x.linked(*t) => constant("$nil", POSTFIX),
            Lit::Nil(_) => array(String::new()),
            Lit::MapEmpty(t) => e(format!("new {}()", self.x.ts(*t)), POSTFIX),
        }
    }

    fn value(&self, v: &Value, ty: TyId) -> E {
        match v {
            Value::Atom(a) => self.atom(a),
            Value::Cond(x) => self.conditional(x),
            Value::Op(op) => self.op(op, ty),
        }
    }

    /// Something that is evaluated only if these equal constants
    fn if_equal<T>(&self, keys: &[String], f: impl FnOnce() -> T) -> T {
        let before = self.equal.borrow().len();
        self.equal.borrow_mut().extend(keys.iter().cloned());
        let r = f();
        self.equal.borrow_mut().truncate(before);
        r
    }

    fn conditional(&self, x: &End) -> E {
        if let Some(l) = logic(x) {
            let left = truth(self.atom(l.left));
            let left = if l.not { not(left) } else { left };
            let right = self.if_equal(if l.or { &left.no } else { &left.yes }, || truth(self.conditional(l.right)));
            return if l.or { either(vec![left, right]) } else { both(vec![left, right]) };
        }
        match x {
            End::Yield(xs) => self.atom(&xs[0]),
            End::If { cond, then, else_ } => {
                let c = truth(self.atom(cond));
                let a = self.if_equal(&c.yes, || self.conditional(&then.end));
                let b = self.if_equal(&c.no, || self.conditional(&else_.end));
                E { narrow: a.narrow || b.narrow, ..e(format!("{} ? {} : {}", c.at(OR), a.at(OR), b.at(OR)), CONDITIONAL) }
            }
            _ => unreachable!("not an expression"),
        }
    }

    /// The elements of an array of this type, inside the brackets of a new one
    fn spread(&self, a: &Atom, ty: TyId) -> Option<String> {
        let v = self.atom(a);
        match v.items {
            Some(items) => (!items.is_empty()).then_some(items),
            None => Some(format!("...{}", self.typed(v, ty).at(OR))),
        }
    }

    /// A function of the runtime for linked lists, with the type of their elements
    fn of_list(&self, f: &str, list: TyId, args: &[String]) -> E {
        call_of(format!("{}<{}>", f, self.x.ts(self.x.elem(list))), args)
    }

    fn op(&self, op: &Op, ty: TyId) -> E {
        let x = self.x;
        let fields = |tag: &str, names: Vec<&String>, xs: Vec<&Atom>| {
            let each = names.into_iter().zip(xs).map(|(n, a)| format!("{}: {}", n, self.atom(a).s));
            let all: Vec<String> = std::iter::once(format!("tag: {}", ts_str(tag))).chain(each).collect();
            constant(format!("{{ {} }}", all.join(", ")), POSTFIX)
        };
        // A part of a value of the host
        let given = |f: &Field, a: &Atom| match x.types().get(f.ty) {
            Type::Loc => format!("$toHost({})", self.atom(a).s),
            _ => x.mutable(f.ty).map_or_else(|| self.atom(a).s, |t| self.atom(a).cast(&t).s),
        };
        match op {
            Op::Ctor { ty, ctor, args, loc } if x.hosts.get(*ty).is_some() => {
                let n = &x.p.names.types[*ty].ctors[*ctor];
                let mut all = vec![format!("{}: {}", x.tag_field(*ty), x.tag(*ty, *ctor))];
                all.extend(n.fields.iter().zip(&x.types().ctors(*ty)[*ctor].fields).zip(args).map(|((n, f), a)| format!("{}: {}", n, given(f, a))));
                if let (Some(n), Some(l)) = (&n.auto_loc, loc) {
                    all.push(format!("{}: $toHost({})", n, self.atom(l).s));
                }
                constant(format!("{{ {} }}", all.join(", ")), POSTFIX)
            }
            Op::Record { ty, fields } if x.hosts.get(*ty).is_some() => {
                let names = x.p.names.types[*ty].record.fields.iter().zip(x.types().fields(*ty));
                let all: Vec<String> = names.zip(fields).map(|((n, f), a)| format!("{}: {}", n, given(f, a))).collect();
                constant(format!("{{ {} }}", all.join(", ")), POSTFIX)
            }
            Op::Prim(p, xs) => self.prim(*p, xs, ty),
            Op::Arith(a, xs, _) => {
                let (sign, p) = match a {
                    Arith::Add => ("+", SUM),
                    Arith::Sub => ("-", SUM),
                    Arith::Mul => ("*", PRODUCT),
                    Arith::Neg => return call_of("$i64", &[format!("-{}", self.atom(&xs[0]).at(POSTFIX))]),
                };
                call_of("$i64", &[format!("{} {} {}", self.atom(&xs[0]).at(p), sign, self.atom(&xs[1]).at(p + 1))])
            }
            Op::Wide(n, _) => integer(*n),
            Op::Checked(c, xs, at) => {
                let f = match c {
                    Checked::Div => "$intDiv",
                    Checked::Rem => "$intRem",
                    Checked::Shl => "$intShl",
                    Checked::Shr => "$intShr",
                    Checked::ParseInt => "$intOfString",
                    Checked::ParseFloat => "$floatOfString",
                    Checked::ParseIntBase => "$intOfBase",
                    Checked::ParseHexFloat => "$hexFloat",
                    Checked::Unescape => "$unescape",
                };
                call_of(f, &[self.atoms(xs), vec![self.atom(at).s]].concat())
            }
            Op::Ctor { ty, ctor, args, loc } => {
                let n = &x.p.names.types[*ty].ctors[*ctor];
                fields(&x.types().ctors(*ty)[*ctor].name, n.fields.iter().chain(&n.auto_loc).collect(), args.iter().chain(loc).collect())
            }
            Op::Record { ty, fields: xs } => fields(&x.types().defs[*ty].name, x.p.names.types[*ty].record.fields.iter().collect(), xs.iter().collect()),
            Op::Field { of, ty, field } => {
                let v = self.atom(of);
                let v = if v.narrow { v.cast(x.name(*ty)) } else { v };
                self.taken(v.dot(&x.p.names.types[*ty].record.fields[*field]), *ty, x.types().fields(*ty)[*field].ty)
            }
            Op::Tuple(xs) => constant(format!("[{}]", self.atoms(xs).join(", ")), POSTFIX),
            Op::List(xs) => {
                let all = array(self.atoms(xs).join(", "));
                if x.linked(ty) { self.of_list("$list", ty, &[all.s]) } else { all }
            }
            Op::Prepend(xs, rest) if x.linked(ty) => {
                // (Printed in the order of evaluation)
                let heads = self.atoms(xs);
                heads.into_iter().rfold(self.atom(rest), |rest, h| self.of_list("$cons", ty, &[h, rest.s]))
            }
            Op::Prepend(xs, rest) if self.is_done(rest) => call_of("$push", &[vec![self.atom(rest).s], self.atoms(xs)].concat()),
            Op::Prepend(xs, rest) => {
                let mut all = self.atoms(xs);
                all.extend(self.spread(rest, ty));
                array(all.join(", "))
            }
            Op::Some(v) => {
                let inner = self.atom(v);
                if x.wrapped(x.elem(ty)) { constant(format!("{{ some: {} }}", inner.s), POSTFIX) } else { E { narrow: true, ..inner } }
            }
            Op::Concat(xs) => e(xs.iter().map(|a| self.atom(a).at(PRODUCT)).collect::<Vec<_>>().join(" + "), SUM),
            Op::Call { fun, args, at } => {
                let v = self.call_fun(*fun, args, at);
                // (Backwards, as the IR has it)
                if x.pushes(*fun) && !args.last().is_some_and(|a| self.is_done(a)) { e(format!("[...{}].reverse()", v.at(OR)), POSTFIX) } else { v }
            }
            Op::Extern { ext, args, at } => self.with_errors_at(at, || {
                self.externs().call(&x.p.names.externs[*ext], &self.atoms(args)).s
            }),
            Op::RangeLoc { lo, hi } => e(format!("$rangeLoc($l, {}, {}, $loc)", lo, hi), POSTFIX),
            Op::State(h) => e(format!("$x.s.{}", x.p.names.state[*h]), POSTFIX),
            Op::Trace(..) => unreachable!("only in the interpreter"),
        }
    }

    /// A field of type `field` of a value of type `ty`: a location that the host has is changed to the parser's
    fn taken(&self, x: E, ty: usize, field: TyId) -> E {
        if self.x.hosts.get(ty).is_some() && *self.x.types().get(field) == Type::Loc { call_of("$ofHost", &[x.s]) } else { x }
    }

    /// Whether this is the array that a comprehension is being put in
    fn is_done(&self, a: &Atom) -> bool {
        a.var().is_some() && a.var() == self.done
    }

    fn call_fun(&self, fun: FunId, args: &[Atom], at: &Atom) -> E {
        let s = shape(self.x.p.code.fun(fun));
        self.with_errors_at(if s.externs { at } else { &Atom::Here }, || {
            let loc = if s.loc { self.atom(at).s } else { String::new() };
            let externs = self.externs().s;
            call(self.x, fun, &externs, &self.atoms(args), &loc)
        })
    }

    /// The array of a comprehension, if this is its elements backwards
    fn comprehension(&self, a: &Atom) -> Option<E> {
        let v = a.var().filter(|v| self.plan.place(*v) != Place::Name)?;
        match self.plan.def(v).clone() {
            Def::Op(Op::Call { fun, args, at }) if self.x.pushes(*fun) && !args.last().is_some_and(|a| self.is_done(a)) => {
                Some(self.call_fun(*fun, args, at))
            }
            _ => None,
        }
    }

    /// The externs, which actions and guards get as an unknown value or in a `$Cx`
    fn externs(&self) -> E {
        match self.f.kind {
            FunKind::Action | FunKind::Guard if self.x.p.c.has_effects() => e("$x.x as Externs", CONDITIONAL),
            FunKind::Action => e("$x as Externs", CONDITIONAL),
            _ => e("$x", POSTFIX),
        }
    }

    /// A call that externs may leave with an error: it is at `Here` unless something else is said.
    /// (Only actions, with rules inlined in them, call something at another location.)
    fn with_errors_at(&self, at: &Atom, call: impl FnOnce() -> String) -> E {
        if *at == Atom::Here {
            return e(call(), POSTFIX);
        }
        let before = self.inside.replace(true);
        let run = format!("() => {}", call());
        self.inside.set(before);
        call_of("$externAt", &[self.atom(at).s, run])
    }

    fn prim(&self, p: Prim, xs: &[Atom], ty: TyId) -> E {
        let x = self.x;
        let a = |i: usize| self.atom(&xs[i]);
        let binary = |sign: &str, p: u8, operands: u8| {
            let (l, r) = (a(0).at(operands), a(1).at(operands));
            e(format!("{} {} {}", l, sign, r), p)
        };
        let fun = |f: &str| call_of(f, &self.atoms(xs));
        // (In a list that is only walked, no operation looks)
        let list = || self.atom_ty(&xs[0]).expect("a list has a type");
        // `[a]`, whose type is not known there
        let typed = |i: usize, t: TyId| {
            let v = a(i);
            if v.narrow { v.cast(&x.ts(t)) } else { v }
        };
        match p {
            Prim::IntAnd => binary("&", BIT_AND, UNARY),
            Prim::IntOr => binary("|", BIT_OR, UNARY),
            Prim::IntXor => binary("^", BIT_XOR, UNARY),
            Prim::IntNot => e(format!("~{}", a(0).at(UNARY)), UNARY),
            Prim::IntLt => binary("<", COMPARE, SUM),
            Prim::IntLe => binary("<=", COMPARE, SUM),
            Prim::IntGt => binary(">", COMPARE, SUM),
            Prim::IntGe => binary(">=", COMPARE, SUM),
            Prim::Eq(s) => self.equal(s, a(0), a(1), false),
            Prim::Ne(s) => self.equal(s, a(0), a(1), true),
            Prim::Not => not(a(0)),
            Prim::IntToStr => a(0).call("toString", &[]),
            Prim::Join if x.linked(list()) => fun("$toArray").call("join", &["\"\"".into()]),
            Prim::Join => a(0).call("join", &["\"\"".into()]),
            Prim::Append if x.linked(ty) => self.of_list("$append", ty, &self.atoms(xs)),
            Prim::Append => {
                let all: Vec<String> = xs.iter().filter_map(|a| self.spread(a, ty)).collect();
                array(all.join(", "))
            }
            Prim::Reverse if x.linked(ty) => self.of_list("$reverse", ty, &self.atoms(xs)),
            Prim::Reverse => self.comprehension(&xs[0]).unwrap_or_else(|| {
                e(format!("[...{}].reverse()", typed(0, ty).at(OR)), POSTFIX)
            }),
            Prim::Len => call_of("BigInt", &[a(0).dot(if x.linked(list()) { "n" } else { "length" }).s]),
            Prim::Chars if x.linked(ty) => self.of_list("$list", ty, &[fun("$chars").s]),
            Prim::Chars => fun("$chars"),
            Prim::StrLen => fun("$strLen"),
            Prim::Slice => fun("$slice"),
            Prim::Replace => fun("$replace"),
            Prim::Trim => fun("$trim"),
            Prim::TrimStart => fun("$trimStart"),
            Prim::TrimEnd => fun("$trimEnd"),
            Prim::ToLower => fun("$toLower"),
            Prim::ToUpper => fun("$toUpper"),
            Prim::StrContains => a(0).call("includes", &[a(1).s]),
            Prim::StartsWith => a(0).call("startsWith", &[a(1).s]),
            Prim::EndsWith => a(0).call("endsWith", &[a(1).s]),
            Prim::Split if x.linked(ty) => self.of_list("$list", ty, &[fun("$split").s]),
            Prim::Split => fun("$split"),
            Prim::JoinWith if x.linked(list()) => call_of("$toArray", &[a(0).s]).call("join", &[a(1).s]),
            Prim::JoinWith => a(0).call("join", &[a(1).s]),
            Prim::IntToFloat => fun("Number"),
            Prim::FloatToStr => fun("$sexpFloat"),
            Prim::CharCode => fun("$charCode"),
            Prim::CharOf => fun("$charOf"),
            Prim::Quote => fun("$quote"),
            Prim::LocOf => match self.atom_ty(&xs[0]).map(|t| x.types().get(t)) {
                Some(Type::Named(d)) => call_of(format!("$loc_{}", d), &self.atoms(xs)),
                t => unreachable!("the location of {:?}", t),
            },
            Prim::WithLoc => match x.types().get(ty) {
                Type::Named(d) => call_of(format!("$at_{}", d), &self.atoms(xs)),
                t => unreachable!("{:?} at a location", t),
            },
            // (A location that was the host's has no offset)
            Prim::SameStart if x.hosts.loc.is_some() => fun("$sameLine"),
            Prim::SameStart => fun("$sameStart"),
            Prim::MapGet => fun(if x.wrapped(x.elem(ty)) { "$mapGetW" } else { "$mapGet" }),
            Prim::MapSet | Prim::MapRemove => {
                let m = a(0);
                m.call(if p == Prim::MapSet { "set" } else { "remove" }, &self.atoms(&xs[1..]))
            }
        }
    }

    /// `no`: whether they differ
    fn equal(&self, s: Scalar, a: E, b: E, no: bool) -> E {
        let ty = match s {
            Scalar::Int => "bigint",
            Scalar::Float => "number",
            Scalar::Bool => "boolean",
            Scalar::Str => "string",
            Scalar::Enum(d) => self.x.name(d),
        };
        let mut out = e("", EQUAL);
        let (mut l, mut r) = (a.clone(), b.clone());
        if let Scalar::Bool = s {
            // (`if (a)` says what `a` is too)
            if a.narrow || a.key().is_some() {
                l = a.cast(ty);
            }
        } else {
            for (x, y, to) in [(&a, &b, &mut l), (&b, &a, &mut r)] {
                let Some(k) = x.key() else { continue };
                let again = y.narrow && !self.comparisons.borrow_mut().insert((k.clone(), y.s.clone()));
                if again || self.seen(&k) {
                    *to = x.cast(ty);
                } else if y.narrow {
                    if no { &mut out.no } else { &mut out.yes }.push(k);
                }
            }
            if a.narrow && b.narrow {
                l = a.cast(ty);
            }
        }
        out.s = format!("{} {} {}", l.at(COMPARE), if no { "!==" } else { "===" }, r.at(COMPARE));
        out
    }

    // ---------------- Patterns ----------------

    fn atom_ty(&self, a: &Atom) -> Option<TyId> {
        match a {
            Atom::Var(v) => Some(self.var(*v)),
            Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) => Some(*t),
            _ => None,
        }
    }

    /// Whether TypeScript may know more about this than its type says
    fn seen(&self, key: &str) -> bool {
        self.tested.borrow().contains_key(key) || self.compared.borrow().contains(key) || self.equal.borrow().iter().any(|k| k == key)
    }

    /// A value that the match on `on` tests, or whose parts it reads
    fn open(&self, on: &[Atom], v: E, ty: Option<TyId>) -> E {
        let Some(k) = v.key() else {
            // (A constant of a type without parts is only tested for constants, and never is one there)
            return if let (true, Some(t)) = (v.narrow, ty) { v.cast(&self.x.ts(t)) } else { v };
        };
        let other = self.tested.borrow().get(&k).is_some_and(|m| *m != on.as_ptr());
        let equal = self.compared.borrow().contains(&k) || self.equal.borrow().contains(&k);
        if let (true, Some(t)) = (other || equal, ty) {
            return v.cast(&self.x.ts(t));
        }
        self.tested.borrow_mut().entry(k).or_insert(on.as_ptr());
        v
    }

    /// A value for which this test may have failed before, or another one that excludes it succeeded (in
    /// one match on the same value twice)
    fn again(&self, v: E, test: &Test, ty: &str) -> E {
        let Some(k) = v.key() else { return v };
        let other = |is: &Is| match (is, test) {
            (Is::Ctor(_, c), Test::Ctor { ctor, .. }) => c != ctor,
            (Is::Among(those), t) => !those.contains(&wanted(t)),
            _ => false,
        };
        let known = self.known.borrow().iter().any(|(s, is)| *s == k && other(is));
        if known || self.failed.borrow().contains(&(k, wanted(test))) { v.cast(ty) } else { v }
    }

    fn knows(&self, v: &E, is: Is) -> bool {
        !self.inside.get() && v.key().is_some_and(|k| self.known.borrow().contains(&(k, is)))
    }

    /// A value matched on. Through the parts that are printed in place, so that a list is not made only to
    /// look at it
    fn whole(&self, a: &Atom) -> Part {
        if let Atom::Var(v) = a {
            if let Some((list, start, skip)) = self.rests.get(v) {
                return Part { e: e(list, POSTFIX), ty: Some(self.var(*v)), skip: *skip, start: Some(start.clone()) };
            }
            if self.plan.place(*v) == Place::InPlace {
                if let Def::Part(on, Some(p)) = self.plan.def(*v) {
                    return self.place(on, p);
                }
            }
        }
        Part { e: self.atom(a), ty: self.atom_ty(a), skip: 0, start: None }
    }

    fn place(&self, on: &[Atom], path: &Path) -> Part {
        let x = self.x;
        let mut at = self.whole(&on[path.on]);
        for step in &path.steps {
            let of = at.ty.expect("the type of a value with parts");
            let to = step.ty(x.types(), of);
            let v = match step {
                Step::Rest(n) => {
                    at.skip += n;
                    at.ty = Some(to);
                    continue;
                }
                Step::Item(i) if x.linked(of) => tail(self.typed(at.e, of), at.skip + i).dot("head"),
                Step::Item(i) => {
                    let item = e(format!("{}[{}]", self.typed(at.e.clone(), of).at(POSTFIX), at.index(*i)), POSTFIX);
                    // `!` would take the null of an option away too
                    if matches!(x.types().get(to), Type::Option(_)) { item.cast(&x.ts(to)) } else { e(format!("{}!", item.s), POSTFIX) }
                }
                Step::Arg { ty, ctor, arg } => {
                    let field = &x.p.names.types[*ty].ctors[*ctor].fields[*arg];
                    let v = if self.knows(&at.e, Is::Ctor(*ty, *ctor)) {
                        at.e.dot(field)
                    } else {
                        let v = self.again(self.open(on, at.e, Some(of)), &Test::Ctor { ty: *ty, ctor: *ctor }, &x.ts(of));
                        let single = x.types().ctors(*ty).len() == 1;
                        if single { v.dot(field) } else { e(format!("({} as {})", v.at(OR), x.ctor(*ty, *ctor)), POSTFIX).dot(field) }
                    };
                    self.taken(v, *ty, to)
                }
                Step::Field { ty, field } => self.taken(self.typed(at.e, of).dot(&x.p.names.types[*ty].record.fields[*field]), *ty, to),
                Step::Part(k) => e(format!("{}[{}]", self.typed(at.e, of).at(POSTFIX), k), POSTFIX),
                // (After a test that fails. TypeScript finds `null` through `!` and `as`)
                Step::Inner if at.e.s == "null" => e("$unreachable()", POSTFIX).cast(&x.ts(to)),
                Step::Inner => {
                    let v = if self.knows(&at.e, Is::Some) { at.e } else { e(format!("{}!", self.again(self.open(on, at.e, Some(of)), &Test::IsSome(true), &x.ts(of)).at(POSTFIX)), POSTFIX) };
                    if x.wrapped(to) { v.dot("some") } else { v }
                }
            };
            at = Part { e: v, ty: Some(to), skip: 0, start: None };
        }
        at
    }

    /// `[a]`, whose type is not known there
    fn typed(&self, v: E, t: TyId) -> E {
        if v.narrow { v.cast(&self.x.ts(t)) } else { v }
    }

    fn part(&self, on: &[Atom], path: &Path) -> E {
        let p = self.place(on, path);
        match (p.skip, p.ty) {
            _ if p.start.is_some() => p.e.call("slice", &[p.index(0)]),
            (0, _) => p.e,
            (n, Some(t)) if self.x.linked(t) => tail(p.e, n),
            (n, _) => p.e.call("slice", &[n.to_string()]),
        }
    }

    /// Whether the test succeeds (`no`: fails). Until the caller forgets it, it is known that it did
    fn test(&self, on: &[Atom], path: &Path, test: &Test, no: bool) -> E {
        let p = self.place(on, path);
        let same = |a: String, b: &str| e(format!("{} {} {}", a, if no { "!==" } else { "===" }, b), EQUAL);
        if let Test::Len { n, more } = test {
            // (That of a linked list counts its rest)
            let linked = p.ty.is_some_and(|t| self.x.linked(t));
            let (mut len, n) = if linked { (tail(p.e.clone(), p.skip).dot("n"), n.to_string()) } else { (p.e.dot("length"), p.index(*n)) };
            let key = len.key().filter(|_| p.start.is_none() && !more);
            if len.key().is_some_and(|k| self.seen(&k)) {
                len = len.cast("number");
            }
            let mut out = match (more, no) {
                (false, _) => same(len.at(COMPARE), &n),
                (true, false) => e(format!("{} >= {}", len.at(SUM), n), COMPARE),
                (true, true) => e(format!("{} < {}", len.at(SUM), n), COMPARE),
            };
            if no { &mut out.no } else { &mut out.yes }.extend(key);
            return out;
        }
        if let Test::Bool(b) = test {
            let v = truth(p.e);
            return if *b != no { v } else { not(v) };
        }
        let ty = if let Test::IsSome(_) = test { p.ty.map_or(String::new(), |t| self.x.ts(t)) } else { self.tested_type(test) };
        let v = self.again(self.open(on, p.e, p.ty), test, &ty);
        let v = if v.narrow { v.cast(&ty) } else { v };
        let learn = |is: Is| {
            if let (Some(k), false) = (v.key(), no) {
                self.known.borrow_mut().push((k, is));
            }
        };
        match test {
            Test::Ctor { ty, ctor } => {
                learn(Is::Ctor(*ty, *ctor));
                same(v.dot(self.x.tag_field(*ty)).s, &self.x.tag(*ty, *ctor))
            }
            Test::Enum { .. } | Test::Int(_) | Test::Str(_) => {
                learn(Is::Among(vec![wanted(test)]));
                let value = match test {
                    Test::Enum { ty, ctor } => self.x.tag(*ty, *ctor),
                    Test::Int(n) => integer(*n).s,
                    Test::Str(s) => ts_str(s),
                    t => unreachable!("{:?}", t),
                };
                same(v.at(COMPARE), &value)
            }
            Test::IsSome(some) => {
                if *some {
                    learn(Is::Some);
                }
                e(format!("{} {} null", v.at(COMPARE), if *some != no { "!==" } else { "===" }), EQUAL)
            }
            Test::Bool(_) | Test::Len { .. } => unreachable!("see above"),
        }
    }

    /// The type of the values that the test is for. (Literals have none here)
    fn tested_type(&self, test: &Test) -> String {
        match test {
            Test::Ctor { ty, .. } | Test::Enum { ty, .. } => self.x.name(*ty).into(),
            Test::Int(_) => "bigint".into(),
            Test::Str(_) => "string".into(),
            t => unreachable!("the type of {:?}", t),
        }
    }

    /// Note that not all of these succeeded, if TypeScript learns from it: if they are about the same
    /// value, as `x !== null && x.tag === "Num"`, it has not the last of these properties
    fn fails(&self, on: &[Atom], tests: &[(Path, Test)]) {
        let Some((_, last)) = tests.last().filter(|_| !tests.iter().any(|(_, t)| matches!(t, Test::Bool(_) | Test::Len { .. }))) else { return };
        let mut keys = tests.iter().map(|(p, _)| self.place(on, p).e.key());
        if let Some(Some(k)) = keys.next() {
            if keys.all(|x| x.as_ref() == Some(&k)) {
                self.failed.borrow_mut().insert((k, wanted(last)));
            }
        }
    }

    /// Whether all the tests succeed; the caller forgets that they did
    fn all(&self, on: &[Atom], tests: &[(Path, Test)]) -> E {
        let before = self.equal.borrow().len();
        let each = tests.iter().map(|(p, t)| {
            let t = self.test(on, p, t, false);
            self.equal.borrow_mut().extend(t.yes.iter().cloned());
            t
        });
        let all = each.collect();
        self.equal.borrow_mut().truncate(before);
        both(all)
    }

    /// `no`: whether it does not hold. The caller forgets what is known if it does
    fn cond(&self, c: &Cond, no: bool) -> E {
        let before = self.known.borrow().len();
        match c {
            Cond::Not(c) => self.cond(c, !no),
            Cond::Tests { on, any } if no && any.len() == 1 && any[0].len() == 1 => self.test(on, &any[0][0].0, &any[0][0].1, true),
            c if no => {
                let c = self.cond(c, false);
                self.known.borrow_mut().truncate(before);
                not(c)
            }
            // (The type does not matter)
            Cond::Is(v) => truth(self.value(v, self.f.ret)),
            Cond::Tests { on, any } if any.len() == 1 => self.all(on, &any[0]),
            Cond::Tests { on, any } => either(
                any.iter()
                    .map(|tests| {
                        let t = self.all(on, tests);
                        self.known.borrow_mut().truncate(before);
                        self.fails(on, tests);
                        t
                    })
                    .collect(),
            ),
            Cond::And(a, b) => {
                let a = self.cond(a, false);
                let b = self.if_equal(&a.yes, || self.cond(b, false));
                both(vec![a, b])
            }
        }
    }
}

fn integer(n: i64) -> E {
    constant(format!("{}n", n), if n < 0 { UNARY } else { POSTFIX })
}

/// The rest of a linked list
fn tail(list: E, n: usize) -> E {
    (0..n).fold(list, |l, _| l.dot("tail"))
}

fn label(k: usize) -> String {
    if k == 0 { "$done".into() } else { format!("$done{}", k + 1) }
}

/// A condition: TypeScript takes what comes after a constant one for code that never runs
fn truth(x: E) -> E {
    if x.narrow { x.cast("boolean") } else { x }
}

/// The constant that a test looks for
fn wanted(t: &Test) -> String {
    match t {
        Test::Ctor { ctor, .. } | Test::Enum { ctor, .. } => ctor.to_string(),
        t => format!("{:?}", t),
    }
}

fn not(x: E) -> E {
    let s = match x.s.strip_prefix('!') {
        Some(s) if x.p == UNARY => e(s, UNARY),
        _ => e(format!("!{}", x.at(UNARY)), UNARY),
    };
    E { yes: x.no, no: x.yes, ..s }
}

fn both(xs: Vec<E>) -> E {
    junction(xs, " && ", AND)
}

fn either(xs: Vec<E>) -> E {
    junction(xs, " || ", OR)
}

fn junction(mut xs: Vec<E>, sign: &str, p: u8) -> E {
    if xs.len() == 1 {
        return xs.remove(0);
    }
    let s = xs.iter().map(|x| x.at(p)).collect::<Vec<_>>().join(sign);
    let mut out = e(s, p);
    // `a && b` says what both say, and `!(a && b)` only what each would
    let all = |f: fn(&E) -> &Vec<String>| xs.iter().flat_map(f).cloned().collect();
    let each = |f: fn(&E) -> &Vec<String>| f(&xs[0]).iter().filter(|k| xs.iter().all(|x| f(x).contains(k))).cloned().collect();
    (out.yes, out.no) = if p == AND { (all(|x| &x.yes), each(|x| &x.no)) } else { (each(|x| &x.yes), all(|x| &x.no)) };
    out
}
