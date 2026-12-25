//! Functions and actions in C++, from the lowered code: `emit::flow` decides which statements there
//! are and in which order, `emit::nest` what goes into an expression; this prints them.

use super::host;
use super::types::{Cx, Kind};
use super::{comment, cpp_lit};
use crate::backend::c::expr::*;
use crate::backend::c::{c_float, c_int};
use crate::emit::matching::{Path, Step, Test};
use crate::emit::{flow, locals, logic, nest, Cond, Conditional, Def, EffectsInExpr, Exit, Move, NestPolicy, Place, Plan, Stm, Value};
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};

/// As in C: operations that can fail are statements (there are no exceptions), and an expression has
/// no effects, since C++ does not say in which order operands are evaluated
pub const POLICY: NestPolicy = NestPolicy {
    effects: EffectsInExpr::None,
    int: IntModel::Wrap64,
    statement: |_| false,
    conditional: Conditional::Any,
    native: false,
    switch: |t| !matches!(t, Test::Str(_)),
    open_enums: true,
    max_depth: 16,
};

/// Names that the functions use for themselves (and those of `level_` and `next_`)
const LOCALS: &[&str] = &["cx", "v_", "l_", "loc_", "out", "r_", "x_"];

/// How a function gives its value
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// An action: as a `StackValue`, in `out`
    Boxed,
    /// In `out`; the function returns whether there was no error
    Out,
    /// The function returns it
    Value,
}

/// What a `fn` takes besides its parameters
struct Shape {
    cx: bool,
    loc: bool,
    /// The reporter
    reports: bool,
    fails: bool,
    ret: Option<TyId>,
}

fn shape(x: &Cx, f: &Fun) -> Shape {
    let in_arena = |t: &TyId| match x.types().get(*t) {
        Type::Str | Type::List(_) | Type::Map(..) => true,
        Type::Named(d) => x.kind(*d) == Kind::Variant,
        _ => false,
    };
    let fails = f.flags.fails.holds(POLICY.int);
    Shape {
        cx: fails || !f.flags.externs.is_empty() || f.flags.allocates.iter().any(in_arena),
        loc: f.flags.uses_loc.holds(POLICY.int),
        reports: f.flags.reports,
        fails,
        ret: (!x.types().is_unit(f.ret)).then_some(f.ret),
    }
}

/// What a function that code calls is named
fn fn_name(x: &Cx, id: FunId) -> String {
    let f = x.p.code.fun(id);
    match f.kind {
        FunKind::Clause { .. } => format!("ty_op_{}", f.name),
        FunKind::Init { .. } => format!("ty_init_{}", f.name),
        _ => format!("ty_fn_{}", x.p.code.fun_name(id)),
    }
}

/// The call of a function. `loc`: the location it is called with; `out`: the variable for its value if it
/// can fail
pub fn call(x: &Cx, f: FunId, args: &[String], loc: impl Fn() -> String, reporter: &str, out: Option<&str>) -> String {
    let s = shape(x, x.p.code.fun(f));
    let mut all = vec![];
    all.extend(s.cx.then(|| "cx".to_string()));
    all.extend(s.loc.then(loc));
    all.extend(s.reports.then(|| reporter.to_string()));
    all.extend(args.iter().cloned());
    all.extend((s.fails && s.ret.is_some()).then(|| out.expect("a place for the value").to_string()));
    format!("{}({})", fn_name(x, f), all.join(", "))
}

pub fn can_fail(x: &Cx, f: FunId) -> bool {
    shape(x, x.p.code.fun(f)).fails
}

/// Whether values of the type may be large, so that a variable for a part of a value refers to it.
/// (Handles, lists and maps are pointers, with a length at most.)
fn large(x: &Cx, t: TyId) -> bool {
    match x.types().get(t) {
        Type::Option(_) | Type::Tuple(_) => true,
        Type::Named(d) => matches!(x.kind(*d), Kind::Record | Kind::SyntaxError),
        _ => false,
    }
}

/// The `fn` declarations of the spec, `ty_fn_<name>`, and the clauses and initial states of the handlers
pub fn functions(x: &Cx, out: &mut String) {
    let mut defs = String::new();
    for (id, f) in x.p.code.callable() {
        let s = shape(x, f);
        let mut b = Body::new(x, f, if s.fails { How::Out } else { How::Value });
        b.function();
        let mut ps = vec![];
        ps.extend(s.cx.then(|| b.param("TyCtx&", "cx")));
        ps.extend(s.loc.then(|| b.param("Loc", "loc_")));
        ps.extend(s.reports.then(|| b.param(&format!("TyReporter<{}>&", x.diagnostic()), "r_")));
        for p in &f.params {
            let (t, name) = (f.vars[p.var.index()].ty, &b.names[p.var.index()]);
            // (One that the loop assigns is a copy)
            let ty = if large(x, t) && !p.assigned { format!("const {}&", x.ct(t)) } else { x.ct(t) };
            ps.push(match b.read.contains(&p.var) {
                true => format!("{} {}", ty, name),
                false if p.assigned => format!("[[maybe_unused]] {} {}", ty, name),
                false => format!("{} /*{}*/", ty, name),
            });
        }
        ps.extend(s.ret.filter(|_| s.fails).map(|t| b.param(&format!("{}&", x.ct(t)), "out")));
        let ret = match s.ret {
            _ if s.fails => "bool".into(),
            Some(t) => x.ct(t),
            None => "void".into(),
        };
        let head = format!("[[maybe_unused]] static {} {}({})", ret, fn_name(x, id), ps.join(", "));
        *out += &format!("{};\n", head);
        defs += &format!("{} {{\n{}}}\n\n", head, b.out);
    }
    if !defs.is_empty() {
        out.push('\n');
        out.push_str(&defs);
    }
}

/// The functions that compute the values of the productions, by production
pub fn actions(x: &Cx, out: &mut String) -> Vec<String> {
    let mut names = vec![String::new(); x.p.code.funs.len()];
    let mut action = |(p, a): (usize, &ProdAction)| match a {
        ProdAction::Accept => "ty_m_unit".into(),
        ProdAction::Pick(j) => format!("ty_m_pick<{}>", j),
        ProdAction::BuilderNil => "ty_m_nil".into(),
        ProdAction::BuilderOne => "ty_m_single".into(),
        ProdAction::BuilderPush { list, elem } => format!("ty_m_cons<{}, {}>", list, elem),
        ProdAction::Freeze => format!("ty_m_freeze<{}>", x.ct(x.elem(x.p.nonterms[x.p.g.prods[p].lhs]))),
        ProdAction::Run(f) => {
            let name = &mut names[f.index()];
            if name.is_empty() {
                let fun = x.p.code.fun(*f);
                let nothing = fun.body.stmts.is_empty() && matches!(&fun.body.end, End::Yield(xs) if xs.is_empty());
                *name = if nothing { "ty_m_unit".into() } else { format!("ty_a{}", p) };
                if !nothing {
                    action_fn(x, fun, name, out);
                }
            }
            name.clone()
        }
    };
    x.p.code.actions.iter().enumerate().map(&mut action).collect()
}

/// `ty_guard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx, out: &mut String) {
    let mut cases = String::new();
    for (h, t) in x.p.g.terminals.iter().enumerate() {
        let Some((_, k)) = t.guarded else { continue };
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f, How::Out);
        b.function();
        let ps = [("TyCtx&", "cx"), ("const StackValue*", "v_"), ("Loc", "loc_"), ("bool&", "out")].map(|(t, n)| b.param(t, n));
        *out += &format!("// {}\nstatic bool ty_g{}({}) {{\n{}}}\n\n", comment(&f.name), k, ps.join(", "), b.out);
        cases += &format!("    case {}: return ty_g{}(cx, v, loc, out);\n", h, k);
    }
    *out += "static bool ty_guard(TyCtx& cx, int kind, const StackValue* v, Loc loc, bool& out) {\n    (void)cx, (void)v, (void)loc;\n";
    *out += &format!("    switch (kind) {{\n{}    }}\n    out = false;\n    return true;\n}}\n\n", cases);
}

fn action_fn(x: &Cx, f: &Fun, name: &str, out: &mut String) {
    let mut b = Body::new(x, f, How::Boxed);
    b.function();
    let ps = [("TyCtx&", "cx"), ("StackValue*", "v_"), ("const Loc*", "l_"), ("Loc", "loc_"), ("StackValue&", "out")].map(|(t, n)| b.param(t, n));
    *out += &format!("// {}\nstatic bool {}({}) {{\n{}}}\n\n", comment(&f.name), name, ps.join(", "), b.out);
}

/// A string with static storage
fn string(s: &str) -> E {
    let s = if s.is_empty() { "std::string_view()".into() } else { format!("std::string_view({}, {})", cpp_lit(s), s.len()) };
    e(s, POSTFIX)
}

fn literal(x: &Cx, l: &Lit) -> E {
    match l {
        Lit::Int(n) => e(c_int(*n), if *n < 0 { UNARY } else { POSTFIX }),
        Lit::Float(f) => e(c_float(*f), if f.is_sign_negative() { UNARY } else { POSTFIX }),
        Lit::Bool(b) => e(b.to_string(), POSTFIX),
        Lit::Str(s) => string(s),
        Lit::Unit => e("Unit{}", POSTFIX),
        Lit::Enum { ty, ctor } => e(x.ctor(*ty, *ctor), POSTFIX),
        Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t) => e(format!("{}()", x.ct(*t)), POSTFIX),
    }
}

/// A member of the value: `x.f`, and `x->f` instead of `(*x).f`
fn member(x: &E, f: &str) -> E {
    let s = match x.s.strip_prefix('*') {
        // (The value of an option of an option: `(*x)->f`)
        Some(s) if x.p == UNARY => format!("{}->{}", if s.starts_with('*') { format!("({})", s) } else { s.to_string() }, f),
        _ => format!("{}.{}", x.at(POSTFIX), f),
    };
    e(s, POSTFIX)
}

fn fun(f: impl std::fmt::Display, args: Vec<String>) -> E {
    e(format!("{}({})", f, args.join(", ")), POSTFIX)
}

struct Body<'a> {
    x: &'a Cx<'a>,
    f: &'a Fun,
    how: How,
    plan: Plan<'a>,
    /// Of the variables; empty for those that are printed in place
    names: Vec<String>,
    out: String,
    indent: usize,
    /// Those of `LOCALS` that the code uses
    used: RefCell<BTreeSet<&'static str>>,
    read: HashSet<VarId>,
    /// The variables of the levels of the reports around this place, and the number of all so far
    levels: Vec<String>,
    reports: usize,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun, how: How) -> Body<'a> {
        let plan = nest(&x.p.code, f, &POLICY.or_flat());
        let taken = |s: &str| x.is_taken(s) || LOCALS.contains(&s);
        let names = locals(f, &plan, &|s| x.legal(s), &taken);
        Body { x, f, how, plan, names, out: String::new(), indent: 1, used: RefCell::default(), read: HashSet::new(), levels: vec![], reports: 0 }
    }

    fn line(&mut self, s: impl AsRef<str>) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// One of `LOCALS`
    fn own(&self, name: &'static str) -> String {
        self.used.borrow_mut().insert(name);
        name.into()
    }

    /// The parameter for one of `LOCALS`, without its name if the code does not use it
    fn param(&self, ty: &str, name: &str) -> String {
        if self.used.borrow().contains(name) { format!("{} {}", ty, name) } else { ty.into() }
    }

    fn arena(&self) -> String {
        format!("*{}.a", self.own("cx"))
    }

    /// The whole body, without the braces
    fn function(&mut self) {
        let (f, x) = (self.f, self.x);
        let exit = if self.how == How::Value && !x.types().is_unit(f.ret) || f.loops { Exit::Return } else { Exit::Fall };
        let open = |def: usize| x.is_open(def);
        let stms = flow::flow(f, &self.plan, &POLICY, exit, &open);
        self.read = flow::reads(&stms, &self.plan);
        for p in &f.params {
            if let (ParamSource::Rhs(j), true) = (p.source, self.read.contains(&p.var)) {
                let value = format!("ty_get<{}>({}[{}])", self.ty(p.var), self.own("v_"), j);
                self.part_decl(p.var, &value, true);
            }
        }
        if f.loops {
            self.line("for (;;) {");
            self.inner(&stms);
            self.line("}");
        } else {
            self.stms(&stms);
        }
        if exit == Exit::Fall && flow::falls(&stms) {
            if self.how == How::Boxed && x.types().is_unit(f.ret) {
                self.line(format!("{}.emplace<Unit>();", self.own("out")));
            }
            if self.how != How::Value {
                self.line("return true;");
            }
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

    fn ty(&self, v: VarId) -> String {
        self.x.ct(self.f.vars[v.index()].ty)
    }

    fn decl(&self, v: VarId) -> String {
        format!("{} {}", self.ty(v), self.names[v.index()])
    }

    /// Declare the variable for a part of a value. `lasts`: the part is there as long as the variable
    fn part_decl(&mut self, v: VarId, value: &str, lasts: bool) {
        if lasts && large(self.x, self.f.vars[v.index()].ty) {
            self.line(format!("const {}& {} = {};", self.ty(v), self.names[v.index()], value));
        } else {
            self.line(format!("{} = {};", self.decl(v), value));
        }
    }

    /// Whether the value, or with `inside` what it points to, stays the same as long as variables of
    /// this block can refer to it. (Such a reference to a part of a parameter that the loop assigns
    /// would see the new value.)
    fn lasts(&self, a: &Atom, inside: bool) -> bool {
        let Atom::Var(v) = a else { return false };
        if self.plan.place(*v) == Place::Name {
            return inside || !self.f.params.iter().any(|p| p.assigned && p.var == *v);
        }
        match self.plan.def(*v) {
            Def::Part(on, Some(p)) => self.path_lasts(on, p, inside),
            Def::Op(Op::Field { of, .. }) => self.lasts(of, inside),
            _ => false,
        }
    }

    fn path_lasts(&self, on: &[Atom], p: &Path, inside: bool) -> bool {
        self.lasts(&on[p.on], inside || p.steps.iter().any(|s| matches!(s, Step::Arg { .. } | Step::Item(_))))
    }

    fn stm(&mut self, s: &Stm) {
        match s {
            Stm::Let(v, op) => self.let_(*v, op),
            Stm::Choose(v, x) => self.line(format!("{} = {};", self.decl(*v), self.value(x).s)),
            Stm::Part(v, on, p) => {
                let s = self.part(on, p).s;
                // Another name for the same variable
                let same = self.names.iter().position(|n| *n == s).is_some_and(|k| !self.f.params.iter().any(|p| p.assigned && p.var.index() == k));
                if same && !self.f.vars[v.index()].from_source {
                    self.names[v.index()] = s;
                } else {
                    self.part_decl(*v, &s, self.path_lasts(on, p, false));
                }
            }
            Stm::Select(v, on, alts) => {
                let (last, tested) = alts.split_last().expect("an alternative");
                let mut s = String::new();
                for (tests, p) in tested {
                    s += &format!("{} ? {} : ", self.tests(on, std::slice::from_ref(tests)).at(OR), self.part(on, p).at(OR));
                }
                s += &self.part(on, &last.1).at(OR);
                self.part_decl(*v, &s, alts.iter().all(|(_, p)| self.path_lasts(on, p, false)));
            }
            Stm::Declare(v) => self.line(format!("{};", self.decl(*v))),
            Stm::Assign(v, Value::Op(op)) => {
                let name = self.names[v.index()].clone();
                self.give(op, self.f.vars[v.index()].ty, &name);
            }
            Stm::Assign(v, x) => self.line(format!("{} = {};", self.names[v.index()], self.value(x).s)),
            Stm::Do(op) => self.do_(op),
            // An expression does nothing
            Stm::Drop(_) => {}
            Stm::SetState(h, a) => self.line(format!("{}.s.{} = {};", self.own("cx"), self.x.p.names.state[*h], self.atom(a).s)),
            Stm::Report { level, diagnostic, body } => {
                self.reports += 1;
                let name = if self.reports == 1 { "level_".to_string() } else { format!("level_{}", self.reports) };
                let d = self.diagnostic(*diagnostic);
                let level = super::camel_case(level.name());
                self.line(format!("Level {} = {}.level(Level::{}, {});", name, self.own("r_"), level, d));
                self.line(format!("if ({} != Level::None) {{", name));
                self.levels.push(name);
                self.inner(body);
                self.levels.pop();
                self.line("}");
            }
            Stm::Record { diagnostic, message, at, .. } => {
                let d = self.diagnostic(*diagnostic);
                let level = self.levels.last().expect("in a report");
                self.line(format!("{}.add({}, {}, {}, {});", self.own("r_"), level, d, self.atom(message).s, self.atom(at).s));
            }
            Stm::If(arms, other) => {
                for (k, (c, b)) in arms.iter().enumerate() {
                    self.line(format!("{}if ({}) {{", if k == 0 { "" } else { "} else " }, self.cond(c, false).s));
                    self.inner(b);
                }
                if !other.is_empty() {
                    self.line("} else {");
                    self.inner(other);
                }
                self.line("}");
            }
            Stm::Switch { on, cases, default } => self.switch(on, cases, default.as_deref()),
            Stm::Block(l, b) => {
                // (No jump may pass the start of a variable in the same scope, and a label needs a
                // statement after it)
                self.line("{");
                self.inner(b);
                self.line("}");
                self.line(format!("{}:;", label(*l)));
            }
            Stm::Break(l) => self.line(format!("goto {};", label(*l))),
            Stm::Return(Some(Value::Op(op))) if self.how == How::Out => match self.try_(op, Some(&self.own("out"))) {
                Some(c) => self.line(format!("return {};", c)),
                None => {
                    self.give(op, self.f.ret, "out");
                    self.line("return true;");
                }
            },
            Stm::Return(v) => {
                let v = v.as_ref().map(|v| self.value(v).s);
                match (self.how, v) {
                    (How::Value, None) => self.line("return;"),
                    (How::Value, Some(v)) => self.line(format!("return {};", v)),
                    (_, v) => {
                        v.into_iter().for_each(|v| self.line(format!("{} = {};", self.own("out"), v)));
                        self.line("return true;");
                    }
                }
            }
            Stm::Result(v) if self.how == How::Boxed => {
                let ty = self.x.ct(self.f.ret);
                let v = match v {
                    Value::Op(op) if self.fails(op) => {
                        self.line(format!("{} x_{{}};", ty));
                        self.give(op, self.f.ret, "x_");
                        "x_".into()
                    }
                    v => self.value(v).s,
                };
                self.line(format!("ty_put<{}>({}, {}, {});", ty, self.arena(), self.own("out"), v));
            }
            Stm::Result(Value::Op(op)) => {
                let out = self.own("out");
                self.give(op, self.f.ret, &out);
            }
            Stm::Result(v) => self.line(format!("{} = {};", self.own("out"), self.value(v).s)),
            Stm::Again(ms) => {
                for m in ms {
                    let name = |i: &usize| &self.names[self.f.params[*i].var.index()];
                    let s = match m {
                        Move::Set(i, a) => format!("{} = {};", name(i), self.atom(a).s),
                        Move::Hold(i, a) => format!("{} next_{} = {};", self.ty(self.f.params[*i].var), name(i), self.atom(a).s),
                        Move::Take(i) => format!("{} = next_{};", name(i), name(i)),
                    };
                    self.line(s);
                }
                self.line("continue;");
            }
            Stm::Fail { message, at } => {
                self.line(format!("return ty_fail({}, {}, {});", self.own("cx"), self.atom(message).s, self.atom(at).s));
            }
            Stm::Unreachable => self.line("std::abort();"),
        }
    }

    fn switch(&mut self, on: &Atom, cases: &[(Vec<Test>, Vec<Stm>)], default: Option<&[Stm]>) {
        let x = self.atom(on);
        let head = |t: &Test| match t {
            // The number of the alternative in the `std::variant`
            Test::Ctor { ty, ctor } => (format!("case {}:", ctor), format!(" // {}", self.x.ctor(*ty, *ctor))),
            Test::Enum { ty, ctor } => (format!("case {}:", self.x.ctor(*ty, *ctor)), String::new()),
            Test::Int(n) => (format!("case {}:", c_int(*n)), String::new()),
            t => unreachable!("no switch on {:?}", t),
        };
        let other = || ("default:".to_string(), String::new());
        let mut all: Vec<(Vec<_>, &[Stm])> = cases.iter().map(|(ts, b)| (ts.iter().map(head).collect(), &b[..])).collect();
        match default {
            Some(b) => all.push((vec![other()], b)),
            // The last case is as good as any for what does not happen
            None => all.last_mut().expect("a case").0.push(other()),
        }
        let x = match cases[0].0[0] {
            Test::Ctor { ty, .. } if self.x.host.get(ty).is_some() => fun("ty_ctor", vec![x.s]),
            Test::Ctor { .. } => member(&x, "index()"),
            _ => x,
        };
        self.line(format!("switch ({}) {{", x.s));
        for (labels, b) in all {
            // No jump to a later case may pass a declaration
            let block = b.iter().any(|s| match s {
                Stm::Let(..) | Stm::Choose(..) | Stm::Part(..) | Stm::Select(..) | Stm::Declare(_) | Stm::Report { .. } => true,
                Stm::Result(Value::Op(op)) => self.how == How::Boxed && self.fails(op),
                Stm::Again(ms) => ms.iter().any(|m| matches!(m, Move::Hold(..))),
                _ => false,
            });
            let ((last, note), others) = labels.split_last().expect("a label");
            others.iter().for_each(|(l, note)| self.line(format!("{}{}", l, note)));
            self.line(format!("{}{}{}", last, if block { " {" } else { "" }, note));
            self.inner(b);
            if flow::falls(b) {
                self.line("    break;");
            }
            if block {
                self.line("}");
            }
        }
        self.line("}");
    }

    /// The operand of a report
    fn diagnostic(&self, d: Option<&Atom>) -> String {
        d.map_or("std::nullopt".into(), |d| self.atom(d).s)
    }

    /// An operation whose value is not used
    fn do_(&mut self, op: &Op) {
        let ret = match op {
            Op::Checked(Checked::ParseFloat, ..) => "double".into(),
            Op::Checked(..) => "int64_t".into(),
            Op::Extern { ext, .. } => self.x.ct(self.x.p.code.externs[*ext].ret),
            Op::Call { fun, .. } if self.fails(op) => match self.x.p.code.fun(*fun).ret {
                t if self.x.types().is_unit(t) => String::new(),
                t => self.x.ct(t),
            },
            Op::Call { fun, args, at } if self.x.p.code.fun(*fun).flags.reports => {
                let c = self.call(*fun, args, at, None);
                return self.line(format!("{};", c));
            }
            // It does nothing
            _ => return,
        };
        let c = self.try_(op, Some("x_")).expect("it can fail");
        self.line(if ret.is_empty() { format!("if (!{}) return false;", c) } else { format!("if ({} x_{{}}; !{}) return false;", ret, c) });
    }

    /// Declare a variable with the value of an operation
    fn let_(&mut self, v: VarId, op: &Op) {
        let ty = self.f.vars[v.index()].ty;
        if self.fails(op) {
            self.line(format!("{}{{}};", self.decl(v)));
            let name = self.names[v.index()].clone();
            self.give(op, ty, &name);
        } else {
            let lasts = matches!(op, Op::Field { of, .. } if self.lasts(of, false));
            self.part_decl(v, &self.op(op, ty).s, lasts);
        }
    }

    /// Assign the value of an operation
    fn give(&mut self, op: &Op, ty: TyId, to: &str) {
        match self.try_(op, Some(to)) {
            Some(c) => self.line(format!("if (!{}) return false;", c)),
            None => self.line(format!("{} = {};", to, self.op(op, ty).s)),
        }
    }

    fn fails(&self, op: &Op) -> bool {
        match op {
            Op::Checked(..) | Op::Extern { .. } => true,
            Op::Call { fun, .. } => can_fail(self.x, *fun),
            _ => false,
        }
    }

    /// An operation that can fail, as an expression that is false if it does; `out`: the variable for
    /// its value
    fn try_(&self, op: &Op, out: Option<&str>) -> Option<String> {
        if !self.fails(op) {
            return None;
        }
        let to = || out.expect("a place for the value").to_string();
        Some(match op {
            Op::Checked(c, xs, at) => {
                let (f, sign) = match c {
                    Checked::ParseInt => ("ty_int_of_string", None),
                    Checked::ParseFloat => ("ty_float_of_string", None),
                    Checked::ParseIntBase => ("ty_int_of_base", None),
                    Checked::ParseHexFloat => ("ty_hex_float", None),
                    Checked::Unescape => ("ty_unescape", None),
                    Checked::Div => ("ty_int_op", Some("'/'")),
                    Checked::Rem => ("ty_int_op", Some("'%'")),
                    Checked::Shl => ("ty_int_op", Some("'<'")),
                    Checked::Shr => ("ty_int_op", Some("'>'")),
                };
                let mut args = vec![self.own("cx")];
                args.extend(sign.map(String::from));
                args.extend(self.atoms(xs));
                args.extend([self.atom(at).s, to()]);
                format!("{}({})", f, args.join(", "))
            }
            Op::Extern { ext, args, at } => {
                let all = [vec![self.arena()], self.atoms(args)].concat().join(", ");
                format!("ty_ok(cx, cx.x->{}({}), {}, {})", self.x.p.names.externs[*ext], all, self.atom(at).s, to())
            }
            Op::Call { fun, args, at } => self.call(*fun, args, at, out),
            _ => unreachable!("it cannot fail"),
        })
    }

    fn call(&self, f: FunId, args: &[Atom], at: &Atom, out: Option<&str>) -> String {
        let s = shape(self.x, self.x.p.code.fun(f));
        if s.cx {
            self.own("cx");
        }
        if s.reports {
            self.own("r_");
        }
        call(self.x, f, &self.atoms(args), || self.atom(at).s, "r_", out)
    }

    // ---------------- Expressions ----------------

    fn atoms(&self, xs: &[Atom]) -> Vec<String> {
        xs.iter().map(|a| self.atom(a).s).collect()
    }

    fn atom(&self, a: &Atom) -> E {
        match a {
            Atom::Lit(l) => literal(self.x, l),
            Atom::Here => e(self.own("loc_"), POSTFIX),
            Atom::RhsLoc(i) => e(format!("{}[{}]", self.own("l_"), i), POSTFIX),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => e(&self.names[v.index()], POSTFIX),
            Atom::Var(v) => match self.plan.def(*v).clone() {
                Def::Op(op) => self.op(op, self.f.vars[v.index()].ty),
                Def::Join(end) => self.conditional(end),
                Def::Part(on, p) => self.part(on, &p.expect("a part in one place")),
                Def::Param => unreachable!("a parameter has a name"),
            },
        }
    }

    fn value(&self, v: &Value) -> E {
        match v {
            Value::Atom(a) => self.atom(a),
            Value::Cond(x) => self.conditional(x),
            Value::Op(op) => self.op(op, self.f.ret),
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
                let (c, a, b) = (self.atom(cond), self.conditional(&then.end), self.conditional(&else_.end));
                e(format!("{} ? {} : {}", c.at(OR), a.at(OR), b.s), OR - 1)
            }
            _ => unreachable!("not an expression"),
        }
    }

    /// An operation that cannot fail
    fn op(&self, op: &Op, ty: TyId) -> E {
        let x = self.x;
        let braces = |xs: &[Atom]| format!("{{{}}}", self.atoms(xs).join(", "));
        match op {
            Op::Prim(p, xs) => self.prim(*p, xs, ty),
            Op::Arith(..) => e(format!("(int64_t){}", self.unsigned(op).at(UNARY)), UNARY),
            Op::Wide(n, _) => e(c_int(*n), UNARY),
            Op::Ctor { ty, ctor, args, loc } if x.host.get(*ty).is_some() => {
                let loc = self.atom(loc.as_ref().expect("no field `loc: loc`")).s;
                fun(host::make(x, *ty, Some(*ctor)), [vec![self.arena(), loc], self.atoms(args)].concat())
            }
            Op::Record { ty, fields } if x.host.get(*ty).is_some() => fun(host::make(x, *ty, None), self.atoms(fields)),
            Op::Ctor { ty, ctor, args, loc } => {
                let mut all = vec![self.arena(), format!("{}{}", x.ctor(*ty, *ctor), braces(args))];
                all.extend(loc.iter().map(|l| self.atom(l).s));
                fun(x.name(*ty), all)
            }
            Op::Record { ty, fields } => e(format!("{}{}", x.name(*ty), braces(fields)), POSTFIX),
            Op::Field { of, ty: d, field } if x.host.get(*d).is_some() => {
                e(host::own(x, ty, member(&self.atom(of), &x.p.names.types[*d].record.fields[*field]).s), POSTFIX)
            }
            Op::Field { of, ty, field } => member(&self.atom(of), &x.p.names.types[*ty].record.fields[*field]),
            Op::Tuple(xs) => fun(x.ct(ty), self.atoms(xs)),
            Op::List(xs) => fun(format!("{}::of", x.ct(ty)), vec![self.arena(), braces(xs)]),
            Op::Prepend(xs, rest) => {
                let cons = format!("ty_cons<{}>", x.ct(x.elem(ty)));
                xs.iter().rev().fold(self.atom(rest), |rest, h| fun(&cons, vec![self.arena(), self.atom(h).s, rest.s]))
            }
            Op::Some(v) => fun(x.ct(ty), vec!["std::in_place".into(), self.atom(v).s]),
            Op::Concat(xs) => fun("ty_concat", vec![self.arena(), braces(xs)]),
            Op::Call { fun: f, args, at } => e(self.call(*f, args, at, None), POSTFIX),
            Op::RangeLoc { lo, hi } => fun("ty_range_loc", vec![self.own("l_"), lo.to_string(), hi.to_string(), self.own("loc_")]),
            Op::Checked(..) | Op::Extern { .. } => unreachable!("a statement"),
            Op::State(h) => e(format!("{}.s.{}", self.own("cx"), self.x.p.names.state[*h]), POSTFIX),
            Op::Trace(..) => unreachable!("only in the interpreter"),
        }
    }

    /// `+`, `-` and `*` wrap: they are done with unsigned numbers. This is such a number
    fn unsigned(&self, op: &Op) -> E {
        let Op::Arith(a, xs, _) = op else { unreachable!() };
        let operand = |a: &Atom, right: bool| match a {
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Op(op @ Op::Arith(..)) => self.unsigned(op),
                _ => e(format!("(uint64_t){}", self.atom(a).at(UNARY)), UNARY),
            },
            // It is converted as the left one is
            Atom::Lit(Lit::Int(n)) if right && *n >= 0 => e(c_int(*n), POSTFIX),
            a => e(format!("(uint64_t){}", self.atom(a).at(UNARY)), UNARY),
        };
        let (sign, p) = match a {
            Arith::Neg => return e(format!("0 - {}", operand(&xs[0], false).at(PRODUCT)), SUM),
            Arith::Add => ("+", SUM),
            Arith::Sub => ("-", SUM),
            Arith::Mul => ("*", PRODUCT),
        };
        e(format!("{} {} {}", operand(&xs[0], false).at(p), sign, operand(&xs[1], true).at(p + 1)), p)
    }

    fn prim(&self, p: Prim, xs: &[Atom], ty: TyId) -> E {
        let x = self.x;
        let a = |i: usize| self.atom(&xs[i]);
        let binary = |sign: &str, p: u8, inner: u8| e(format!("{} {} {}", a(0).at(inner), sign, a(1).at(inner)), p);
        // A function that takes the arena and these
        let new = |f: String| fun(f, [vec![self.arena()], self.atoms(xs)].concat());
        // A member function of operand `k`, with `args`
        let method = |k: usize, f: &str, args: Vec<String>| member(&a(k), &fun(f, args).s);
        match p {
            Prim::IntAnd => binary("&", BITS, UNARY),
            Prim::IntOr => binary("|", BITS, UNARY),
            Prim::IntXor => binary("^", BITS, UNARY),
            Prim::IntNot => e(format!("~{}", a(0).at(UNARY)), UNARY),
            Prim::IntLt => binary("<", LESS, SUM),
            Prim::IntLe => binary("<=", LESS, SUM),
            Prim::IntGt => binary(">", LESS, SUM),
            Prim::IntGe => binary(">=", LESS, SUM),
            Prim::Eq(_) => binary("==", EQ, SUM),
            Prim::Ne(_) => binary("!=", EQ, SUM),
            Prim::Not => not(a(0)),
            Prim::IntToStr => new("ty_string_of_int".into()),
            Prim::Join => new("ty_concat".into()),
            Prim::Append => new(format!("ty_append<{}>", x.ct(x.elem(ty)))),
            Prim::Reverse => new(format!("ty_rev<{}>", x.ct(x.elem(ty)))),
            Prim::Len => e(format!("(int64_t){}", method(0, "size", vec![]).s), UNARY),
            Prim::Chars => new("ty_chars".into()),
            Prim::StrLen => fun("ty_str_len", self.atoms(xs)),
            Prim::StrContains => fun("ty_contains", self.atoms(xs)),
            Prim::StartsWith => fun("ty_starts_with", self.atoms(xs)),
            Prim::EndsWith => fun("ty_ends_with", self.atoms(xs)),
            Prim::Slice => fun("ty_slice", self.atoms(xs)),
            Prim::Replace => new("ty_replace".into()),
            Prim::Trim => fun("ty_trim", self.atoms(xs)),
            Prim::TrimStart => fun("ty_trim_start", self.atoms(xs)),
            Prim::TrimEnd => fun("ty_trim_end", self.atoms(xs)),
            Prim::ToLower => new("ty_to_lower".into()),
            Prim::ToUpper => new("ty_to_upper".into()),
            Prim::Split => new("ty_split".into()),
            Prim::JoinWith => new("ty_join".into()),
            Prim::IntToFloat => fun("static_cast<double>", self.atoms(xs)),
            Prim::FloatToStr => new("ty_float_to_string".into()),
            Prim::CharCode => fun("ty_char_code", self.atoms(xs)),
            Prim::CharOf => new("ty_char_of".into()),
            Prim::Quote => new("ty_quote_in".into()),
            Prim::LocOf if self.host_of(&xs[0]).is_some() => {
                let l = self.host_of(&xs[0]).and_then(|d| x.host.get(d)?.loc.as_ref()).expect("checked by `problems`");
                fun("ty_own_loc", vec![format!("{}->{}", a(0).at(POSTFIX), l)])
            }
            Prim::WithLoc if self.host_of(&xs[1]).is_some() => new("ty_at".into()),
            // (Those of the host have no offsets)
            Prim::SameStart if x.host.has_loc() => fun("ty_same_place", self.atoms(xs)),
            Prim::LocOf => method(0, "loc", vec![]),
            Prim::SameStart => fun("ty_same_start", self.atoms(xs)),
            Prim::WithLoc => method(1, "with_loc", vec![self.arena(), a(0).s]),
            Prim::MapGet => method(0, "get", self.atoms(&xs[1..])),
            Prim::MapSet => method(0, "set", [vec![self.arena()], self.atoms(&xs[1..])].concat()),
            Prim::MapRemove => method(0, "remove", [vec![self.arena()], self.atoms(&xs[1..])].concat()),
        }
    }

    /// The host's type of a value
    fn host_of(&self, a: &Atom) -> Option<usize> {
        match self.x.types().get(self.f.vars[a.var()?.index()].ty) {
            Type::Named(d) => self.x.host.get(*d).map(|_| *d),
            _ => None,
        }
    }

    // ---------------- Patterns ----------------

    /// The part of a value, and how many of the first elements of the list are not in it
    fn place(&self, on: &[Atom], path: &Path) -> (E, usize) {
        // Through the parts that are printed in place, so that lists are not made only to look at them
        let from = match &on[path.on] {
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Part(on, Some(p)) => Some(self.place(on, p)),
                _ => None,
            },
            _ => None,
        };
        let (mut s, mut skip) = from.unwrap_or_else(|| (self.atom(&on[path.on]), 0));
        for step in &path.steps {
            s = match step {
                Step::Rest(n) => {
                    skip += n;
                    continue;
                }
                Step::Item(i) => e(format!("{}[{}]", s.at(POSTFIX), skip + i), POSTFIX),
                Step::Arg { ty, ctor, arg } if self.x.host.get(*ty).is_some() => {
                    let c = self.x.host.part(*ty, &self.x.ctor(*ty, *ctor), &s.at(POSTFIX));
                    let part = format!("{}->{}", c, self.x.p.names.types[*ty].ctors[*ctor].fields[*arg]);
                    e(host::own(self.x, self.x.types().ctors(*ty)[*ctor].fields[*arg].ty, part), POSTFIX)
                }
                Step::Field { ty, field } if self.x.host.get(*ty).is_some() => {
                    e(host::own(self.x, self.x.types().fields(*ty)[*field].ty, member(&s, &self.x.p.names.types[*ty].record.fields[*field]).s), POSTFIX)
                }
                Step::Arg { ty, ctor, arg } => {
                    member(&s, &format!("as<{}>().{}", self.x.ctor(*ty, *ctor), self.x.p.names.types[*ty].ctors[*ctor].fields[*arg]))
                }
                Step::Field { ty, field } => member(&s, &self.x.p.names.types[*ty].record.fields[*field]),
                Step::Part(k) => e(format!("std::get<{}>({})", k, s.s), POSTFIX),
                Step::Inner => e(format!("*{}", s.at(UNARY)), UNARY),
            };
            skip = 0;
        }
        (s, skip)
    }

    fn part(&self, on: &[Atom], path: &Path) -> E {
        match self.place(on, path) {
            (s, 0) => s,
            (s, 1) => member(&s, "tail()"),
            (s, n) => member(&s, &format!("tail({})", n)),
        }
    }

    /// Whether the test succeeds (`no`: fails)
    fn test(&self, on: &[Atom], path: &Path, test: &Test, no: bool) -> E {
        let (x, skip) = self.place(on, path);
        let eq = |x: E, y: &str| e(format!("{} {} {}", x.at(SUM), if no { "!=" } else { "==" }, y), EQ);
        let is = |x: E, yes: bool| if yes != no { x } else { not(x) };
        match test {
            Test::Ctor { ty, ctor } if self.x.host.get(*ty).is_some() => {
                is(fun(format!("std::holds_alternative<{}>", self.x.ctor(*ty, *ctor)), vec![self.x.host.variant(*ty, &x.at(POSTFIX))]), true)
            }
            Test::Ctor { ty, ctor } => is(member(&x, &format!("is<{}>()", self.x.ctor(*ty, *ctor))), true),
            Test::Enum { ty, ctor } => eq(x, &self.x.ctor(*ty, *ctor)),
            Test::Int(n) => eq(x, &c_int(*n)),
            Test::Str(s) => eq(x, &string(s).s),
            Test::Bool(b) => is(x, *b),
            Test::IsSome(b) => is(member(&x, "has_value()"), *b),
            Test::Len { n, more } => match (n + skip, more) {
                (0, false) => is(member(&x, "empty()"), true),
                (1, true) => is(member(&x, "empty()"), false),
                (n, false) => eq(member(&x, "size()"), &n.to_string()),
                (n, true) => e(format!("{} {} {}", member(&x, "size()").s, if no { "<" } else { ">=" }, n), LESS),
            },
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
            Cond::Is(v) => self.value(v),
            Cond::Tests { on, any } => self.tests(on, any),
            Cond::And(a, b) => both(vec![self.cond(a, false), self.cond(b, false)]),
        }
    }
}
