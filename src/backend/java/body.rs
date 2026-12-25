//! Functions and actions in Java, from the lowered code: `emit::flow` decides which statements there
//! are and in which order, `emit::nest` what goes into an expression; this prints them.

use super::host::maker;
use super::types::Cx;
use super::{comment, java_float, java_str, KEYWORDS, RESERVED};
use crate::emit::matching::{Path, Step, Test};
use crate::emit::{flow, locals, logic, nest, Cond, Conditional, Def, EffectsInExpr, Exit, Move, NestPolicy, Place, Plan, Stm, Value};
use crate::grammar::{GSym, FIRST_TOKEN};
use crate::ir::code::*;
use std::cell::Cell;

/// Errors are exceptions, so anything can be in an expression, which Java evaluates from left to
/// right. Its `switch` has no `long`, and one on the class of a value is slower than `instanceof`,
/// above all the first time (measured with Java 21).
pub const POLICY: NestPolicy = NestPolicy {
    effects: EffectsInExpr::LeftToRight,
    int: IntModel::Wrap64,
    statement: |_| false,
    conditional: Conditional::Any,
    native: false,
    switch: |t| matches!(t, Test::Enum { .. } | Test::Str(_)),
    open_enums: false,
    max_depth: 16,
};

/// An expression, and how tightly it binds, so that parentheses are only where Java or a reader needs
/// them
#[derive(Clone, Debug)]
struct E {
    s: String,
    p: u8,
    /// It is a `Long`, `Double` or `Boolean`, not a `long`, ...: `==` of two would compare the objects
    boxed: bool,
    /// Its type is the record of a constructor, not the interface
    ctor: bool,
}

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
/// Casts too
const UNARY: u8 = 10;
const POSTFIX: u8 = 11;

const UNREACHABLE: &str = "throw new IllegalStateException(\"unreachable\");";

fn e(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p, boxed: false, ctor: false }
}

fn call_of(f: impl AsRef<str>, args: &[String]) -> E {
    e(format!("{}({})", f.as_ref(), args.join(", ")), POSTFIX)
}

impl E {
    /// As an operand of something that binds as tightly as `p`
    fn at(&self, p: u8) -> String {
        if self.p >= p { self.s.clone() } else { format!("({})", self.s) }
    }

    fn call(&self, method: &str, args: &[String]) -> E {
        e(format!("{}.{}({})", self.at(POSTFIX), method, args.join(", ")), POSTFIX)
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
        FunKind::Clause { .. } => format!("tyOp_{}", f.name),
        FunKind::Init { .. } => format!("tyInit_{}", f.name),
        _ => format!("tyFn_{}", x.p.code.fun_name(id)),
    }
}

/// The call of a function
pub fn call(x: &Cx, f: FunId, externs: &str, args: &[String], loc: &str) -> String {
    let s = shape(x.p.code.fun(f));
    let mut all = vec![];
    all.extend(s.externs.then(|| externs.to_string()));
    all.extend(s.loc.then(|| loc.to_string()));
    all.extend(s.reports.then(|| "r_".to_string()));
    all.extend(args.iter().cloned());
    format!("{}({})", fn_name(x, f), all.join(", "))
}

/// The `fn` declarations of the spec, `tyFn_<name>`. They take the externs, the location where their
/// errors are and the collector of the reports before their own parameters, those of them that they
/// need. So do the clauses and initial states of the handlers
pub fn functions(x: &Cx) -> Vec<String> {
    let mut out = vec![];
    for (id, f) in x.p.code.callable() {
        let s = shape(f);
        let mut b = Body::new(x, f);
        let mut ps = vec![];
        ps.extend(s.externs.then(|| "Externs x_".to_string()));
        ps.extend(s.loc.then(|| "Loc loc_".to_string()));
        ps.extend(s.reports.then(|| "TyReporter r_".to_string()));
        ps.extend(f.params.iter().map(|p| format!("{} {}", x.java(f.vars[p.var.index()].ty), b.names[p.var.index()])));
        let ret = if x.types().is_unit(f.ret) { "void".into() } else { x.java(f.ret) };
        b.function();
        out.push(format!("static {} {}({}) {{", ret, fn_name(x, id), ps.join(", ")));
        out.append(&mut b.out);
        out.extend(["}".into(), String::new()]);
    }
    out
}

/// The Java expression for the value of each production, from the values `v_[b_]`, `v_[b_ + 1]`, ...
/// at the locations `l_[b_]`, ... The lines of the methods for it are added to `out`. Productions
/// with the same action share one.
pub fn actions(x: &Cx, out: &mut Vec<String>) -> Vec<String> {
    let (host, given) = host_param(x);
    let mut values = vec![String::new(); x.p.code.funs.len()];
    let mut all = vec![];
    for (p, a) in x.p.code.actions.iter().enumerate() {
        // A token without a value has null
        let value = |j: usize| match x.p.g.prods[p].rhs[j] {
            GSym::T(t) if t >= FIRST_TOKEN && !x.p.c.tokens[t - FIRST_TOKEN].has_value => "Unit.UNIT".into(),
            _ => symbol(j),
        };
        all.push(match a {
            ProdAction::Accept | ProdAction::BuilderNil => "null".into(),
            ProdAction::Pick(j) => value(*j),
            ProdAction::BuilderOne => format!("new TyBuilder({}, null)", value(0)),
            ProdAction::BuilderPush { list, elem } => format!("new TyBuilder({}, (TyBuilder) {})", value(*elem), symbol(*list)),
            ProdAction::Freeze => format!("tyMFreeze({})", symbol(0)),
            ProdAction::Run(f) => {
                let value = &mut values[f.index()];
                if value.is_empty() {
                    let fun = x.p.code.fun(*f);
                    *value = simple(x, fun).unwrap_or_else(|| {
                        let mut b = Body::new(x, fun);
                        b.function();
                        out.push(format!("// {}", comment(&fun.name)));
                        out.push(format!("private static Object tyA{}(Object[] v_, Loc[] l_, int b_, Loc loc_, {}) {{", p, host));
                        out.append(&mut b.out);
                        out.extend(["}".into(), String::new()]);
                        format!("tyA{}(v_, l_, b_, loc_, {})", p, given)
                    });
                }
                value.clone()
            }
        });
    }
    all
}

/// What actions get besides the values, as a parameter and its name: the externs, or, with effects or
/// guards, the `TyHost`, which has the states of the handlers too
pub fn host_param(x: &Cx) -> (&'static str, &'static str) {
    if x.p.c.has_effects() { ("TyHost h_", "h_") } else { ("Externs x_", "x_") }
}

/// `tyGuard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx) -> Vec<String> {
    let (mut out, mut cases) = (vec![], vec![]);
    for (h, t) in x.p.g.terminals.iter().enumerate() {
        let Some((_, k)) = t.guarded else { continue };
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f);
        b.function();
        out.push(format!("// {}", comment(&f.name)));
        out.push(format!("private static boolean tyG{}(Object v_, Loc loc_, TyHost h_) {{", k));
        out.append(&mut b.out);
        out.extend(["}".into(), String::new()]);
        cases.push(format!("        case {} -> tyG{}(v, loc, h);", h, k));
    }
    out.push("static boolean tyGuard(int kind, Object v, Loc loc, TyHost h) {".into());
    out.push("    return switch (kind) {".into());
    out.append(&mut cases);
    out.extend(["        default -> false;".into(), "    };".into(), "}".into(), String::new()]);
    out
}

/// The value of symbol `j` of the right-hand side
fn symbol(j: usize) -> String {
    format!("v_[{}]", index(j))
}

fn index(j: usize) -> String {
    if j == 0 { "b_".into() } else { format!("b_ + {}", j) }
}

/// The value of an action that needs no method: that of an optional symbol, and the empty list
fn simple(x: &Cx, f: &Fun) -> Option<String> {
    match (&f.body.stmts[..], &f.body.end) {
        ([], End::Yield(xs)) => match xs[..] {
            [] => Some("Unit.UNIT".into()),
            [Atom::Lit(Lit::None(_))] => Some("Optional.empty()".into()),
            [Atom::Lit(Lit::Nil(_))] => Some("List.of()".into()),
            _ => None,
        },
        ([Stmt::Let { var, op: Op::Some(Atom::Var(of)) }], End::Yield(xs)) if xs[..] == [Atom::Var(*var)] => {
            let param = f.params.iter().find(|p| p.var == *of && !x.types().is_unit(f.vars[of.index()].ty))?;
            match param.source {
                ParamSource::Rhs(j) => Some(format!("Optional.of({})", symbol(j))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `x instanceof Ctor n_` around some code
struct Alias {
    /// The text of `x`
    of: String,
    ty: usize,
    ctor: usize,
    name: String,
    used: Cell<bool>,
}

/// One of the conditions that must all hold
enum Part<'c> {
    Test(&'c [Atom], &'c Path, &'c Test),
    Cond(&'c Cond<'c>),
}

fn parts<'c>(c: &'c Cond<'c>, out: &mut Vec<Part<'c>>) {
    match c {
        Cond::And(a, b) => {
            parts(a, out);
            parts(b, out);
        }
        Cond::Tests { on, any } if any.len() == 1 => out.extend(any[0].iter().map(|(p, t)| Part::Test(on, p, t))),
        c => out.push(Part::Cond(c)),
    }
}

struct Body<'a> {
    x: &'a Cx<'a>,
    f: &'a Fun,
    plan: Plan<'a>,
    /// Of the variables; empty for those that are printed in place
    names: Vec<String>,
    /// Lines
    out: Vec<String>,
    indent: usize,
    aliases: Vec<Alias>,
    /// The variables of the levels of the reports around this place, and the number of all so far
    levels: Vec<String>,
    reports: usize,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun) -> Body<'a> {
        let plan = nest(&x.p.code, f, &POLICY.or_flat());
        let legal = |s: &str| {
            // (The names of our own end in `_`: `loc_`, `n_`)
            let ours = ["ty", "Ty", "TOK_", "Tuple"].iter().any(|p| s.starts_with(p)) || s.ends_with('_');
            if ours { format!("u_{}", s.trim_end_matches('_')) } else { s.into() }
        };
        let taken = |s: &str| {
            s == "java" || x.hosts.modules.iter().any(|m| m.split('.').next() == Some(s)) || s == x.class || s == x.diagnostic() || KEYWORDS.contains(&s) || RESERVED.contains(&s) || x.p.names.types.iter().any(|t| t.name == s) || s == x.p.names.states
        };
        let names = locals(f, &plan, &legal, &taken);
        Body { x, f, plan, names, out: vec![], indent: 1, aliases: vec![], levels: vec![], reports: 0 }
    }

    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push(format!("{}{}", "    ".repeat(self.indent), s.as_ref()));
    }

    /// The whole body, without the braces
    fn function(&mut self) {
        let (f, x) = (self.f, self.x);
        let exit = if !x.types().is_unit(f.ret) || f.loops { Exit::Return } else { Exit::Fall };
        let stms = flow::flow(f, &self.plan, &POLICY, exit, &|_| false);
        let read = flow::reads(&stms, &self.plan);
        if x.p.c.has_effects() && matches!(f.kind, FunKind::Action | FunKind::Guard) && !f.flags.externs.is_empty() {
            self.line("Externs x_ = h_.x;");
        }
        for p in &f.params {
            if let (ParamSource::Rhs(j), true) = (p.source, read.contains(&p.var)) {
                let ty = self.ty(p.var);
                self.line(format!("{} {} = ({}) {};", ty, self.names[p.var.index()], ty, if f.kind == FunKind::Guard { "v_".into() } else { symbol(j) }));
            }
        }
        if f.loops {
            self.line("while (true) {");
            self.inner(&stms);
            self.line("}");
        } else {
            self.stms(&stms);
        }
        if f.kind == FunKind::Action && exit == Exit::Fall && flow::falls(&stms) {
            self.line("return Unit.UNIT;");
        }
    }

    // ---------------- Statements ----------------

    fn inner(&mut self, stms: &[Stm]) {
        self.indent += 1;
        self.stms(stms);
        self.indent -= 1;
    }

    /// The lines of a block, which are not printed yet
    fn later(&mut self, stms: &[Stm]) -> Vec<String> {
        let before = std::mem::take(&mut self.out);
        self.inner(stms);
        std::mem::replace(&mut self.out, before)
    }

    fn stms(&mut self, stms: &[Stm]) {
        stms.iter().for_each(|s| self.stm(s));
    }

    fn var(&self, v: VarId) -> TyId {
        self.f.vars[v.index()].ty
    }

    fn ty(&self, v: VarId) -> String {
        self.x.java(self.var(v))
    }

    fn define(&mut self, v: VarId, value: E) {
        self.line(format!("{} {} = {};", self.ty(v), self.names[v.index()], value.s));
    }

    fn stm(&mut self, s: &Stm) {
        match s {
            Stm::Let(v, op) => self.define(*v, self.op(op, self.var(*v))),
            Stm::Choose(v, x) => self.define(*v, self.value(x, self.var(*v))),
            Stm::Part(v, on, p) => {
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
                self.line(format!("{} {};", self.ty(*v), name));
                let (last, tested) = alts.split_last().expect("an alternative");
                for (k, (tests, p)) in tested.iter().enumerate() {
                    self.line(format!("{}if ({}) {{", if k == 0 { "" } else { "} else " }, self.tests(on, std::slice::from_ref(tests)).s));
                    self.line(format!("    {} = {};", name, self.part(on, p).s));
                }
                self.line("} else {");
                self.line(format!("    {} = {};", name, self.part(on, &last.1).s));
                self.line("}");
            }
            Stm::Declare(v) => self.line(format!("{} {};", self.ty(*v), self.names[v.index()])),
            Stm::Assign(v, x) => self.line(format!("{} = {};", self.names[v.index()], self.value(x, self.var(*v)).s)),
            // (No operation that is a statement needs its type)
            Stm::Do(op) => self.line(format!("{};", self.op(op, self.f.ret).s)),
            // An expression alone is no statement
            Stm::Drop(x) => self.line(format!("Objects.nonNull({});", self.value(x, self.f.ret).s)),
            Stm::SetState(h, a) => self.line(format!("h_.s_{} = {};", self.x.p.names.state[*h], self.atom(a).s)),
            Stm::Report { level, diagnostic, body } => {
                self.reports += 1;
                let name = if self.reports == 1 { "level_".to_string() } else { format!("level{}_", self.reports) };
                let d = self.diagnostic(diagnostic);
                self.line(format!("Level {} = r_.level(Level.{}, {});", name, level.name().to_ascii_uppercase(), d));
                self.line(format!("if ({} != Level.NONE) {{", name));
                self.levels.push(name);
                self.inner(body);
                self.levels.pop();
                self.line("}");
            }
            Stm::Record { diagnostic, message, at, .. } => {
                let d = self.diagnostic(diagnostic);
                let level = self.levels.last().expect("in a report");
                self.line(format!("r_.add({}, {}, {}, {});", level, d, self.atom(message).s, self.atom(at).s));
            }
            Stm::If(arms, other) => {
                for (k, (c, b)) in arms.iter().enumerate() {
                    let (cond, mut body) = self.arm(c, b);
                    self.line(format!("{}if ({}) {{", if k == 0 { "" } else { "} else " }, cond));
                    self.out.append(&mut body);
                }
                if !other.is_empty() {
                    self.line("} else {");
                    self.inner(other);
                }
                self.line("}");
            }
            Stm::Switch { on, cases, default } => {
                self.line(format!("switch ({}) {{", self.atom(on).s));
                self.indent += 1;
                for (tests, b) in cases {
                    let head = |t: &Test| match t {
                        Test::Enum { ty, ctor } => self.x.p.names.types[*ty].ctors[*ctor].name.clone(),
                        Test::Str(s) => java_str(s),
                        t => unreachable!("no switch on {:?}", t),
                    };
                    let heads: Vec<String> = tests.iter().map(head).collect();
                    self.line(format!("case {} -> {{", heads.join(", ")));
                    self.inner(b);
                    self.line("}");
                }
                match default {
                    Some(b) if b.is_empty() => {}
                    Some(b) => {
                        self.line("default -> {");
                        self.inner(b);
                        self.line("}");
                    }
                    None => self.line(format!("default -> {}", UNREACHABLE)),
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
            Stm::Return(None) => self.line(if self.f.kind == FunKind::Action { "return Unit.UNIT;" } else { "return;" }),
            Stm::Result(_) => unreachable!("only `()` falls"),
            Stm::Again(ms) => {
                for m in ms {
                    let var = |i: &usize| self.f.params[*i].var;
                    let name = |i: &usize| self.names[var(i).index()].clone();
                    self.line(match m {
                        Move::Set(i, a) => format!("{} = {};", name(i), self.atom(a).s),
                        Move::Hold(i, a) => format!("{} next_{}_ = {};", self.ty(var(i)), name(i), self.atom(a).s),
                        Move::Take(i) => format!("{} = next_{}_;", name(i), name(i)),
                    });
                }
                self.line("continue;");
            }
            Stm::Fail { message, at } => self.line(format!("throw new TyActionFailure({}, {});", self.atom(message).s, self.atom(at).s)),
            Stm::Unreachable => self.line(UNREACHABLE),
        }
    }

    fn diagnostic(&self, d: &Option<&Atom>) -> String {
        d.map_or("null".into(), |d| self.atom(d).s)
    }

    /// The condition, and the lines of the block. The nodes that it tests have names in both
    fn arm(&mut self, c: &Cond, b: &[Stm]) -> (String, Vec<String>) {
        let mut all = vec![];
        parts(c, &mut all);
        let before = self.aliases.len();
        // With the number of the alias whose name is still to come
        let mut tests: Vec<(E, Option<usize>)> = vec![];
        for p in &all {
            match p {
                Part::Test(on, path, Test::Ctor { ty, ctor }) => {
                    let of = self.place(on, path).0;
                    tests.push((e(format!("{} instanceof {}", of.at(COMPARE), self.x.ctor(*ty, *ctor)), COMPARE), Some(self.aliases.len())));
                    let name = if self.aliases.is_empty() { "n_".into() } else { format!("n{}_", self.aliases.len() + 1) };
                    self.aliases.push(Alias { of: of.s, ty: *ty, ctor: *ctor, name, used: Cell::new(false) });
                }
                Part::Test(on, path, t) => tests.push((self.test(on, path, t, false), None)),
                Part::Cond(c) => tests.push((self.cond(c, false), None)),
            }
        }
        let body = self.later(b);
        for (t, alias) in &mut tests {
            if let Some(a) = alias.map(|k| &self.aliases[k]).filter(|a| a.used.get()) {
                t.s = format!("{} {}", t.s, a.name);
            }
        }
        self.aliases.truncate(before);
        (both(tests.into_iter().map(|t| t.0).collect()).s, body)
    }

    // ---------------- Expressions ----------------

    fn atoms(&self, xs: &[Atom]) -> Vec<String> {
        xs.iter().map(|a| self.atom(a).s).collect()
    }

    fn atom(&self, a: &Atom) -> E {
        match a {
            Atom::Lit(l) => self.literal(l),
            Atom::Here => e("loc_", POSTFIX),
            Atom::RhsLoc(i) => e(format!("l_[{}]", index(*i)), POSTFIX),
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
        let x = self.x;
        match l {
            Lit::Int(n) => integer(*n),
            Lit::Float(f) => e(java_float(*f), POSTFIX),
            Lit::Bool(b) => e(b.to_string(), POSTFIX),
            Lit::Str(s) => e(java_str(s), POSTFIX),
            Lit::Unit => e("Unit.UNIT", POSTFIX),
            Lit::Enum { ty, ctor } => e(x.ctor(*ty, *ctor), POSTFIX),
            Lit::None(t) => e(format!("Optional.<{}>empty()", x.arg(x.elem(*t))), POSTFIX),
            Lit::Nil(t) => e(format!("List.<{}>of()", x.arg(x.elem(*t))), POSTFIX),
            Lit::MapEmpty(t) => {
                let Type::Map(k, v) = x.types().get(*t) else { unreachable!("a map") };
                e(format!("Map.<{}, {}>empty()", x.arg(*k), x.arg(*v)), POSTFIX)
            }
        }
    }

    fn value(&self, v: &Value, ty: TyId) -> E {
        match v {
            Value::Atom(a) => self.atom(a),
            Value::Cond(x) => self.conditional(x),
            Value::Op(op) => self.op(op, ty),
        }
    }

    fn conditional(&self, x: &End) -> E {
        if let Some(l) = logic(x) {
            let (left, right) = (self.atom(l.left), self.conditional(l.right));
            let left = if l.not { not(left) } else { left };
            return if l.or { either(vec![left, right]) } else { both(vec![left, right]) };
        }
        match x {
            End::Yield(xs) => self.atom(&xs[0]),
            End::If { cond, then, else_ } => {
                let (a, b) = (self.conditional(&then.end), self.conditional(&else_.end));
                let s = format!("{} ? {} : {}", self.atom(cond).at(OR), a.at(OR), b.at(CONDITIONAL));
                E { boxed: a.boxed && b.boxed, ctor: a.ctor || b.ctor, ..e(s, CONDITIONAL) }
            }
            _ => unreachable!("not an expression"),
        }
    }

    /// A static method of the class with the type of its elements, or of its value
    fn generic(&self, f: &str, t: TyId, args: &[String]) -> E {
        call_of(format!("{}.<{}>{}", self.x.class, self.x.arg(t), f), args)
    }

    fn op(&self, op: &Op, ty: TyId) -> E {
        let x = self.x;
        // The parts of a value of the host
        let given = |fields: &[Field], xs: &[Atom]| -> Vec<String> {
            fields.iter().zip(xs).map(|(f, a)| if *x.types().get(f.ty) == Type::Loc { format!("tyToHost({})", self.atom(a).s) } else { self.atom(a).s }).collect()
        };
        match op {
            Op::Ctor { ty, ctor, args, loc } if x.hosts.get(*ty).is_some() => {
                let mut all = given(&x.types().ctors(*ty)[*ctor].fields, args);
                if let (Some(l), true) = (loc, x.hosts.get(*ty).is_some_and(|h| h.loc.is_some())) {
                    all.push(format!("tyToHost({})", self.atom(l).s));
                }
                E { ctor: true, ..call_of(maker(x, *ty, Some(*ctor)), &all) }
            }
            Op::Record { ty, fields } if x.hosts.get(*ty).is_some() => call_of(maker(x, *ty, None), &given(x.types().fields(*ty), fields)),
            Op::Prim(p, xs) => self.prim(*p, xs, ty),
            Op::Arith(a, xs, _) => {
                let (sign, p) = match a {
                    Arith::Add => ("+", SUM),
                    Arith::Sub => ("-", SUM),
                    Arith::Mul => ("*", PRODUCT),
                    Arith::Neg => return e(format!("-{}", self.atom(&xs[0]).at(POSTFIX)), UNARY),
                };
                e(format!("{} {} {}", self.atom(&xs[0]).at(p), sign, self.atom(&xs[1]).at(p + 1)), p)
            }
            Op::Wide(n, _) => integer(*n),
            Op::Checked(c, xs, at) => {
                let f = match c {
                    Checked::Div => "tyIntDiv",
                    Checked::Rem => "tyIntRem",
                    Checked::Shl => "tyIntShl",
                    Checked::Shr => "tyIntShr",
                    Checked::ParseInt => "tyIntOfString",
                    Checked::ParseFloat => "tyFloatOfString",
                    Checked::ParseIntBase => "tyIntOfBase",
                    Checked::ParseHexFloat => "tyHexFloat",
                    Checked::Unescape => "tyUnescape",
                };
                call_of(f, &[self.atoms(xs), vec![self.atom(at).s]].concat())
            }
            Op::Ctor { ty, ctor, args, loc } => {
                let all: Vec<String> = args.iter().chain(loc).map(|a| self.atom(a).s).collect();
                E { ctor: true, ..call_of(format!("new {}", x.ctor(*ty, *ctor)), &all) }
            }
            Op::Record { ty, fields } => call_of(format!("new {}", x.name(*ty)), &self.atoms(fields)),
            Op::Field { of, ty, field } => self.taken(self.atom(of).call(&x.p.names.types[*ty].record.fields[*field], &[]), *ty, x.types().fields(*ty)[*field].ty),
            Op::Tuple(xs) => call_of(format!("new {}", x.java(ty)), &self.atoms(xs)),
            Op::List(xs) => call_of(format!("List.<{}>of", x.arg(x.elem(ty))), &self.atoms(xs)),
            Op::Prepend(xs, rest) => xs.iter().rfold(self.atom(rest), |rest, h| self.generic("tyCons", x.elem(ty), &[self.atom(h).s, rest.s])),
            Op::Some(v) => call_of(format!("Optional.<{}>of", x.arg(x.elem(ty))), &[self.atom(v).s]),
            Op::Concat(xs) => e(xs.iter().map(|a| self.atom(a).at(PRODUCT)).collect::<Vec<_>>().join(" + "), SUM),
            Op::Call { fun, args, at } => {
                let f = x.p.code.fun(*fun);
                let s = shape(f);
                let loc = if s.loc { self.atom(at).s } else { String::new() };
                let c = call(x, *fun, "x_", &self.atoms(args), &loc);
                self.with_errors_at(c, f.ret, x.types().is_unit(f.ret), if s.externs { at } else { &Atom::Here })
            }
            Op::Extern { ext, args, at } => {
                let c = call_of(format!("x_.{}", x.p.names.externs[*ext]), &self.atoms(args)).s;
                self.with_errors_at(c, x.p.code.externs[*ext].ret, false, at)
            }
            Op::RangeLoc { lo, hi } => e(format!("tyRangeLoc(l_, b_, {}, {}, loc_)", lo, hi), POSTFIX),
            Op::State(h) => e(format!("h_.s_{}", x.p.names.state[*h]), POSTFIX),
            Op::Trace(..) => unreachable!("only in the interpreter"),
        }
    }

    /// A field of type `field` of a value of type `ty`: a location that the host has is changed to the parser's
    fn taken(&self, x: E, ty: usize, field: TyId) -> E {
        if self.x.hosts.get(ty).is_some() && *self.x.types().get(field) == Type::Loc { call_of("tyOfHost", &[x.s]) } else { x }
    }

    /// The number of the type of a value, if it is the host's
    fn hosted(&self, t: Option<TyId>) -> Option<usize> {
        match self.x.types().get(t?) {
            Type::Named(d) if self.x.hosts.get(*d).is_some() => Some(*d),
            _ => None,
        }
    }

    /// A call that externs may leave with an error: it is at `Here` unless something else is said.
    /// (Only actions, with rules inlined in them, call something at another location, and their
    /// variables do not change, as those in a lambda must not.) `void`: the call has no value in Java
    fn with_errors_at(&self, call: String, ret: TyId, void: bool, at: &Atom) -> E {
        if *at == Atom::Here {
            return e(call, POSTFIX);
        }
        let run = if void { format!("() -> {{ {}; return Unit.UNIT; }}", call) } else { format!("() -> {}", call) };
        E { boxed: self.x.primitive(ret), ..call_of("tyExternAt", &[self.atom(at).s, run]) }
    }

    /// Whether evaluating the operand does nothing else
    fn pure(&self, a: &Atom) -> bool {
        match a {
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Op(op) => !self.plan.has_effect(op) && op.atoms().into_iter().all(|a| self.pure(a)),
                _ => false,
            },
            _ => true,
        }
    }

    fn prim(&self, p: Prim, xs: &[Atom], ty: TyId) -> E {
        let x = self.x;
        let a = |i: usize| self.atom(&xs[i]);
        let binary = |sign: &str, p: u8, operands: u8| e(format!("{} {} {}", a(0).at(operands), sign, a(1).at(operands)), p);
        let fun = |f: &str| call_of(f, &self.atoms(xs));
        let method = |f: &str| a(0).call(f, &self.atoms(&xs[1..]));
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
            Prim::IntToStr => fun("Long.toString"),
            Prim::Join => fun("tyConcat"),
            Prim::Append => self.generic("tyAppend", x.elem(ty), &self.atoms(xs)),
            Prim::Reverse => self.generic("tyRev", x.elem(ty), &self.atoms(xs)),
            Prim::Len => e(format!("(long) {}", a(0).call("size", &[]).s), UNARY),
            Prim::Chars => fun("tyChars"),
            Prim::StrLen => fun("tyStrLen"),
            Prim::Slice => fun("tySlice"),
            Prim::Replace => fun("tyReplace"),
            Prim::Trim => fun("tyTrim"),
            Prim::TrimStart => fun("tyTrimStart"),
            Prim::TrimEnd => fun("tyTrimEnd"),
            Prim::ToLower => fun("tyToLower"),
            Prim::ToUpper => fun("tyToUpper"),
            Prim::Split => fun("tySplit"),
            Prim::StrContains => method("contains"),
            Prim::StartsWith => method("startsWith"),
            Prim::EndsWith => method("endsWith"),
            Prim::JoinWith => call_of("String.join", &[a(1).s, a(0).s]),
            Prim::IntToFloat => e(format!("(double) {}", a(0).at(UNARY)), UNARY),
            Prim::FloatToStr => fun("tySexpFloat"),
            Prim::CharCode => fun("tyCharCode"),
            Prim::CharOf => fun("tyCharOf"),
            Prim::Quote => fun("tyQuote"),
            Prim::LocOf => match self.hosted(self.atom_ty(&xs[0])) {
                Some(d) => fun(&format!("tyLocT{}", d)),
                None => method("loc"),
            },
            // (A location that was the host's has no offset)
            Prim::SameStart if x.hosts.loc.is_some() => fun("tySameLine"),
            Prim::SameStart => {
                let start = |i: usize| a(i).call("start", &[]);
                start(0).call("equals", &[start(1).s])
            }
            Prim::WithLoc if self.hosted(Some(ty)).is_some() => fun(&format!("tyAtT{}", self.hosted(Some(ty)).unwrap())),
            Prim::WithLoc if self.pure(&xs[0]) => a(1).call("withLoc", &[a(0).s]),
            // The location is evaluated first
            Prim::WithLoc => self.generic("tyWithLoc", ty, &[a(0).s, a(1).s, format!("{}::withLoc", x.java(ty))]),
            Prim::MapGet => method("get"),
            Prim::MapSet => method("set"),
            Prim::MapRemove => method("remove"),
        }
    }

    /// `no`: whether they differ
    fn equal(&self, s: Scalar, a: E, b: E, no: bool) -> E {
        let f = match s {
            Scalar::Str => {
                let same = a.call("equals", &[b.s]);
                return if no { not(same) } else { same };
            }
            Scalar::Int if a.boxed && b.boxed => "tyEqInt",
            Scalar::Float if a.boxed && b.boxed => "tyEqFloat",
            Scalar::Bool if a.boxed && b.boxed => "tyEqBool",
            _ => return e(format!("{} {} {}", a.at(COMPARE), if no { "!=" } else { "==" }, b.at(COMPARE)), EQUAL),
        };
        let same = call_of(f, &[a.s, b.s]);
        if no { not(same) } else { same }
    }

    // ---------------- Patterns ----------------

    fn atom_ty(&self, a: &Atom) -> Option<TyId> {
        match a {
            Atom::Var(v) => Some(self.var(*v)),
            Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) => Some(*t),
            _ => None,
        }
    }

    /// A value whose parts are read, or that is tested
    fn whole(&self, a: &Atom) -> E {
        match (self.atom(a), self.atom_ty(a)) {
            // Java knows that it is no other constructor, and refuses to ask
            (v, Some(t)) if v.ctor => e(format!("({}) {}", self.x.java(t), v.at(POSTFIX)), UNARY),
            (v, _) => v,
        }
    }

    /// The part of a value, its type if that matters, and how many of the first elements of the list are
    /// not in it
    fn place(&self, on: &[Atom], path: &Path) -> (E, Option<TyId>, usize) {
        let x = self.x;
        // Through the parts that are printed in place, so that a list is not made only to look at it
        let from = match &on[path.on] {
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Part(on, Some(p)) => Some(self.place(on, p)),
                _ => None,
            },
            _ => None,
        };
        let (mut s, mut t, mut skip) = from.unwrap_or_else(|| (self.whole(&on[path.on]), self.atom_ty(&on[path.on]), 0));
        for step in &path.steps {
            let to = step.ty(x.types(), t.expect("the type of a value with parts"));
            t = Some(to);
            let generic = |s: E| E { boxed: x.primitive(to), ..s };
            s = match step {
                Step::Rest(n) => {
                    skip += n;
                    continue;
                }
                Step::Item(i) => generic(s.call("get", &[(skip + i).to_string()])),
                Step::Arg { ty, ctor, arg } => {
                    let field = &x.p.names.types[*ty].ctors[*ctor].fields[*arg];
                    let v = match self.aliases.iter().rev().find(|a| a.of == s.s && (a.ty, a.ctor) == (*ty, *ctor)) {
                        Some(a) => {
                            a.used.set(true);
                            e(format!("{}.{}()", a.name, field), POSTFIX)
                        }
                        None => e(format!("({}) {}", x.ctor(*ty, *ctor), s.at(POSTFIX)), UNARY).call(field, &[]),
                    };
                    self.taken(v, *ty, to)
                }
                Step::Field { ty, field } => self.taken(s.call(&x.p.names.types[*ty].record.fields[*field], &[]), *ty, to),
                Step::Part(k) => generic(s.call(&format!("f{}", k), &[])),
                Step::Inner => generic(s.call("get", &[])),
            };
            skip = 0;
        }
        (s, t, skip)
    }

    fn part(&self, on: &[Atom], path: &Path) -> E {
        match self.place(on, path) {
            (s, _, 0) => s,
            (s, _, n) => call_of("tyDrop", &[s.s, n.to_string()]),
        }
    }

    /// Whether the test succeeds (`no`: fails)
    fn test(&self, on: &[Atom], path: &Path, test: &Test, no: bool) -> E {
        let (v, _, skip) = self.place(on, path);
        let is = |yes: E| if no { not(yes) } else { yes };
        let size = |sign: &str, other: &str, n: usize| e(format!("{} {} {}", v.call("size", &[]).s, if no { other } else { sign }, n), COMPARE);
        let empty = || v.call("isEmpty", &[]);
        match test {
            Test::Ctor { ty, ctor } => is(e(format!("{} instanceof {}", v.at(COMPARE), self.x.ctor(*ty, *ctor)), COMPARE)),
            Test::Enum { ty, ctor } => self.equal(Scalar::Enum(*ty), v, e(self.x.ctor(*ty, *ctor), POSTFIX), no),
            Test::Int(n) => self.equal(Scalar::Int, v, integer(*n), no),
            Test::Str(s) => self.equal(Scalar::Str, v, e(java_str(s), POSTFIX), no),
            Test::Bool(b) => if *b != no { v } else { not(v) },
            Test::IsSome(some) => if *some != no { v.call("isPresent", &[]) } else { empty() },
            Test::Len { n, more: false } if n + skip == 0 => is(empty()),
            Test::Len { n, more: false } => size("==", "!=", n + skip),
            Test::Len { n, more: true } if n + skip == 1 => if no { empty() } else { not(empty()) },
            Test::Len { n, more: true } => size(">=", "<", n + skip),
        }
    }

    fn tests(&self, on: &[Atom], any: &[Vec<(Path, Test)>]) -> E {
        either(any.iter().map(|all| both(all.iter().map(|(p, t)| self.test(on, p, t, false)).collect())).collect())
    }

    /// `no`: whether it does not hold
    fn cond(&self, c: &Cond, no: bool) -> E {
        match c {
            Cond::Not(c) => self.cond(c, !no),
            Cond::Tests { on, any } if no && any.len() == 1 && any[0].len() == 1 => self.test(on, &any[0][0].0, &any[0][0].1, true),
            c if no => not(self.cond(c, false)),
            // (The type does not matter)
            Cond::Is(v) => self.value(v, self.f.ret),
            Cond::Tests { on, any } => self.tests(on, any),
            Cond::And(a, b) => both(vec![self.cond(a, false), self.cond(b, false)]),
        }
    }
}

fn integer(n: i64) -> E {
    e(format!("{}L", n), if n < 0 { UNARY } else { POSTFIX })
}

fn label(k: usize) -> String {
    if k == 0 { "done".into() } else { format!("done_{}", k + 1) }
}

fn not(x: E) -> E {
    match x.s.strip_prefix('!') {
        Some(s) if x.p == UNARY => e(s, UNARY),
        _ => e(format!("!{}", x.at(UNARY)), UNARY),
    }
}

fn both(xs: Vec<E>) -> E {
    junction(xs, " && ", AND)
}

fn either(xs: Vec<E>) -> E {
    junction(xs, " || ", OR)
}

fn junction(mut xs: Vec<E>, sign: &str, p: u8) -> E {
    match xs.len() {
        1 => xs.remove(0),
        _ => e(xs.iter().map(|x| x.at(p)).collect::<Vec<_>>().join(sign), p),
    }
}
