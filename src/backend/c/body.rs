//! Functions and actions in C, from the lowered code: `emit::flow` decides which statements there
//! are and in which order, `emit::nest` what goes into an expression; this prints them.

use super::host::access;
use super::expr::*;
use super::types::{Cx, Kind};
use super::{c_float, c_ident, c_int, c_str, comment, decl, ptr, KEYWORDS};
use crate::emit::matching::{Path, Step, Test};
use crate::emit::{flow, locals, logic, nest, Cond, Conditional, Def, EffectsInExpr, Exit, Move, NestPolicy, Place, Plan, Stm, Value};
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::BTreeSet;

/// Operations that can fail are statements (C has no exceptions), and an expression has no effects:
/// C does not say in which order operands are evaluated.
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

/// Names that the functions use for themselves
const LOCALS: &[&str] = &["cx", "v_", "l_", "loc_", "out", "r_"];

/// How a function gives its value
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// An action: a pointer to it, in `*out`
    Boxed,
    /// In `*out`; the function returns whether there was no error
    Out,
    /// The function returns it
    Value,
}

/// What a `fn` takes besides its parameters
struct Shape {
    cx: bool,
    loc: bool,
    fails: bool,
    ret: Option<TyId>,
}

fn shape(x: &Cx, f: &Fun) -> Shape {
    let in_arena = |t: &TyId| match x.types().get(*t) {
        Type::Str | Type::List(_) | Type::Map(..) => true,
        Type::Named(d) => x.kind(*d) != Kind::Enum,
        _ => false,
    };
    let fails = f.flags.fails.holds(POLICY.int);
    Shape {
        cx: fails || f.flags.reports || !f.flags.externs.is_empty() || f.flags.allocates.iter().any(in_arena),
        loc: f.flags.uses_loc.holds(POLICY.int),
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

/// The call of a function. `loc`: a pointer to the location it is called with; `out`: a pointer for its
/// value if it can fail
pub fn call(x: &Cx, f: FunId, args: &[String], loc: impl Fn() -> String, out: &str) -> String {
    let s = shape(x, x.p.code.fun(f));
    let mut all = vec![];
    all.extend(s.cx.then(|| "cx".to_string()));
    all.extend(s.loc.then(loc));
    all.extend(args.iter().cloned());
    all.extend((s.fails && s.ret.is_some()).then(|| out.to_string()));
    format!("{}({})", fn_name(x, f), all.join(", "))
}

pub fn can_fail(x: &Cx, f: FunId) -> bool {
    shape(x, x.p.code.fun(f)).fails
}

/// The `fn` declarations of the spec, `ty_fn_<name>`, and the clauses and initial states of the handlers
pub fn functions(x: &Cx, out: &mut String) {
    let mut defs = String::new();
    for (id, f) in x.p.code.callable() {
        let s = shape(x, f);
        let mut b = Body::new(x, f, if s.fails { How::Out } else { How::Value });
        let mut ps = vec![];
        if s.cx {
            ps.push("TyCtx *cx".to_string());
        }
        if s.loc {
            ps.push(format!("const {}Loc *loc_", x.s.camel));
        }
        ps.extend(f.params.iter().map(|p| decl(&x.ct(f.vars[p.var.index()].ty), &b.names[p.var.index()])));
        let ret = match s.ret {
            _ if s.fails => "bool".into(),
            Some(t) => x.ct(t),
            None => "void".into(),
        };
        if let (true, Some(t)) = (s.fails, s.ret) {
            ps.push(decl(&ptr(&x.ct(t)), "out"));
        }
        if ps.is_empty() {
            ps.push("void".into());
        }
        let head = format!("static TY_UNUSED {}", decl(&ret, &format!("{}({})", fn_name(x, id), ps.join(", "))));
        b.function();
        let mut own = vec![];
        own.extend(s.cx.then_some("cx"));
        own.extend(s.loc.then_some("loc_"));
        own.extend((s.fails && s.ret.is_some()).then_some("out"));
        *out += &format!("{};\n", head);
        defs += &format!("{} {{\n{}{}}}\n\n", head, b.unused(&own), b.out);
    }
    if !defs.is_empty() {
        out.push('\n');
        out.push_str(&defs);
    }
}

/// The functions of actions, by their numbers in the code: none for those that need no function of
/// their own (see `action`)
pub fn actions(x: &Cx, out: &mut String) -> Vec<String> {
    let mut names = vec![String::new(); x.p.code.funs.len()];
    let mut pushes = BTreeSet::new();
    for (p, a) in x.p.code.actions.iter().enumerate() {
        match a {
            ProdAction::Run(f) if names[f.index()].is_empty() => {
                let fun = x.p.code.fun(*f);
                let nothing = fun.body.stmts.is_empty() && matches!(&fun.body.end, End::Yield(xs) if xs.is_empty());
                names[f.index()] = if nothing {
                    "ty_m_null".into()
                } else if some_of(x, fun).is_some() {
                    "NULL".into()
                } else {
                    let name = format!("ty_a{}", p);
                    action_fn(x, fun, &name, out);
                    name
                };
            }
            ProdAction::BuilderPush { list, elem } if pushes.insert((*list, *elem)) => {
                let mut b = signature(x, &format!("ty_m_push_{}_{}", list, elem));
                b += "    (void)l_, (void)loc_;\n";
                b += &format!("    return ty_m_cons_(cx, v_, {}, {}, out);\n}}\n\n", list, elem);
                *out += &b;
            }
            _ => {}
        }
    }
    names
}

/// The symbol whose value (the pointer to it, on the stack) is that of the production, or -1, and the
/// function that computes it
pub fn action(x: &Cx, p: usize, names: &[String]) -> (i64, String) {
    match &x.p.code.actions[p] {
        ProdAction::Accept | ProdAction::BuilderNil => (-1, "ty_m_null".into()),
        ProdAction::Pick(j) => (*j as i64, "NULL".into()),
        ProdAction::BuilderOne => (-1, "ty_m_single".into()),
        ProdAction::BuilderPush { list, elem } => (-1, format!("ty_m_push_{}_{}", list, elem)),
        ProdAction::Freeze => (-1, format!("ty_freeze_{}", x.mangle(x.p.nonterms[x.p.g.prods[p].lhs]))),
        ProdAction::Run(f) => (some_of(x, x.p.code.fun(*f)).map_or(-1, |j| j as i64), names[f.index()].clone()),
    }
}

/// The symbol, if the action gives `Some` of its value and that is the same in C
fn some_of(x: &Cx, f: &Fun) -> Option<usize> {
    let ([Stmt::Let { var, op: Op::Some(Atom::Var(of)) }], End::Yield(xs)) = (&f.body.stmts[..], &f.body.end) else { return None };
    let param = f.params.iter().find(|p| p.var == *of)?;
    match param.source {
        ParamSource::Rhs(j) if xs[..] == [Atom::Var(*var)] && x.nilable(f.vars[of.index()].ty) => Some(j),
        _ => None,
    }
}

/// `ty_guard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx, out: &mut String) {
    let camel = &x.s.camel;
    let mut cases = String::new();
    for (h, t) in x.p.g.terminals.iter().enumerate() {
        let Some((_, k)) = t.guarded else { continue };
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f, How::Out);
        b.function();
        let unused = b.unused(&["cx", "v_", "loc_", "out"]);
        *out += &format!("/* {} */\nstatic bool ty_g{}(TyCtx *cx, void **v_, const {}Loc *loc_, bool *out) {{\n{}{}}}\n\n", comment(&f.name), k, camel, unused, b.out);
        cases += &format!("    case {}: return ty_g{}(cx, v, loc, out);\n", h, k);
    }
    *out += &format!("static bool ty_guard(TyCtx *cx, int kind, void **v, const {}Loc *loc, bool *out) {{\n    (void)cx, (void)v, (void)loc;\n", camel);
    *out += &format!("    switch (kind) {{\n{}    default: *out = false; return true;\n    }}\n}}\n\n", cases);
}

fn signature(x: &Cx, name: &str) -> String {
    let c = &x.s.camel;
    format!("static bool {}(TyCtx *cx, void **v_, const {}Loc *l_, const {}Loc *loc_, void **out) {{\n", name, c, c)
}

fn action_fn(x: &Cx, f: &Fun, name: &str, out: &mut String) {
    let mut b = Body::new(x, f, How::Boxed);
    match (&f.body.stmts[..], &f.body.end) {
        // A constant needs no memory in the arena
        ([], End::Yield(xs)) if matches!(xs[0], Atom::Lit(_)) => {
            let Atom::Lit(l) = &xs[0] else { unreachable!() };
            b.line(format!("static {} = {};", decl(&x.ct(f.ret), "r_"), constant(x, l)));
            b.line("*out = &r_;");
            b.line("return true;");
            b.used.borrow_mut().insert("out");
        }
        _ => b.function(),
    }
    *out += &format!("/* {} */\n{}{}{}}}\n\n", comment(&f.name), signature(x, name), b.unused(&["cx", "v_", "l_", "loc_", "out"]), b.out);
}

/// A literal as the initializer of a static variable
fn constant(x: &Cx, l: &Lit) -> String {
    match l {
        Lit::None(t) if !x.nilable(x.elem(*t)) => "{0}".into(),
        Lit::Nil(_) => "{0}".into(),
        Lit::Str(s) => format!("TY_LIT({})", c_str(s)),
        l => literal(x, l).s,
    }
}

fn string(s: &str) -> String {
    format!("TY_STR({})", c_str(s))
}

fn literal(x: &Cx, l: &Lit) -> E {
    match l {
        Lit::Int(n) => e(c_int(*n), if *n < 0 { UNARY } else { POSTFIX }),
        Lit::Float(f) => e(c_float(*f), if f.is_sign_negative() { UNARY } else { POSTFIX }),
        Lit::Bool(b) => e(b.to_string(), POSTFIX),
        Lit::Str(s) => e(string(s), POSTFIX),
        Lit::Unit => e("0", POSTFIX),
        Lit::Enum { ty, ctor } => e(&x.p.names.types[*ty].ctors[*ctor].name, POSTFIX),
        Lit::None(t) if x.nilable(x.elem(*t)) => e("NULL", POSTFIX),
        Lit::MapEmpty(_) => e("NULL", POSTFIX),
        Lit::None(t) | Lit::Nil(t) => e(format!("({}){{0}}", x.ct(*t)), POSTFIX),
    }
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
    /// Those of `LOCALS`, and the variables, that the code uses
    used: RefCell<BTreeSet<&'static str>>,
    read: std::collections::HashSet<VarId>,
    /// The variables of the levels of the reports around this place, and the number of all so far
    levels: Vec<String>,
    reports: usize,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun, how: How) -> Body<'a> {
        let plan = nest(&x.p.code, f, &POLICY.or_flat());
        let prefix = x.s.lower.to_ascii_lowercase();
        let legal = |s: &str| {
            let s = c_ident(s);
            let low = s.to_ascii_lowercase();
            // The runtime, the interface and this function have those names
            let theirs = ["ty", "level_", "next_"].iter().any(|p| low.starts_with(p)) || low.starts_with(&prefix) || low.starts_with(&prefix[..prefix.len() - 1]);
            if theirs { format!("u_{}", s) } else { s }
        };
        let taken = |s: &str| KEYWORDS.contains(&s) || LOCALS.contains(&s);
        let names = locals(f, &plan, &legal, &taken);
        Body { x, f, how, plan, names, out: String::new(), indent: 1, used: RefCell::default(), read: Default::default(), levels: vec![], reports: 0 }
    }

    fn line(&mut self, s: impl AsRef<str>) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// `s`, which has the name in it
    fn uses(&self, name: &'static str, s: impl Into<String>) -> String {
        self.used.borrow_mut().insert(name);
        s.into()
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
                let t = x.ct(f.vars[p.var.index()].ty);
                let v = self.uses("v_", format!("{} = *({})v_[{}];", decl(&t, &self.names[p.var.index()]), ptr(&t), j));
                self.line(v);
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
                self.line(self.uses("out", "*out = NULL;"));
            }
            if self.how != How::Value {
                self.line("return true;");
            }
        }
    }

    /// The statement that uses what is not used, for compilers that ask for it
    fn unused(&self, own: &[&'static str]) -> String {
        let mut all: Vec<String> = own.iter().filter(|x| !self.used.borrow().contains(*x)).map(|x| x.to_string()).collect();
        let args = self.f.params.iter().filter(|p| p.source == ParamSource::Arg && !self.read.contains(&p.var));
        all.extend(args.map(|p| self.names[p.var.index()].clone()));
        if all.is_empty() {
            return String::new();
        }
        format!("    {};\n", all.iter().map(|x| format!("(void){}", x)).collect::<Vec<_>>().join(", "))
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
        decl(&self.ty(v), &self.names[v.index()])
    }

    fn stm(&mut self, s: &Stm) {
        match s {
            Stm::Let(v, op) => self.let_(*v, op),
            Stm::Choose(v, x) => self.line(format!("{} = {};", self.decl(*v), self.value(x).s)),
            Stm::Part(v, on, p) => {
                let s = self.part(on, p).s;
                // What is in an option of a pointer is that pointer: another name for the same variable
                let same = self.names.iter().position(|n| *n == s).is_some_and(|k| !self.f.params.iter().any(|p| p.assigned && p.var.index() == k));
                if same && !self.f.vars[v.index()].from_source {
                    self.names[v.index()] = s;
                } else {
                    self.line(format!("{} = {};", self.decl(*v), s));
                }
            }
            Stm::Select(v, on, alts) => {
                let (last, tested) = alts.split_last().expect("an alternative");
                let mut s = String::new();
                for (tests, p) in tested {
                    s += &format!("{} ? {} : ", self.tests(on, std::slice::from_ref(tests)).at(OR), self.part(on, p).at(OR));
                }
                self.line(format!("{} = {}{};", self.decl(*v), s, self.part(on, &last.1).at(OR)));
            }
            Stm::Declare(v) => self.line(format!("{};", self.decl(*v))),
            Stm::Assign(v, Value::Op(op)) => {
                let name = self.names[v.index()].clone();
                self.give(op, self.f.vars[v.index()].ty, &name, &format!("&{}", name));
            }
            Stm::Assign(v, x) => self.line(format!("{} = {};", self.names[v.index()], self.value(x).s)),
            Stm::Do(op) => {
                let out = |t: TyId| format!("&({}){{0}}", self.x.ct(t));
                let try_ = match op {
                    Op::Checked(Checked::ParseFloat, ..) => self.try_(op, "&(double){0}"),
                    Op::Checked(..) => self.try_(op, "&(int64_t){0}"),
                    Op::Extern { ext, .. } => self.try_(op, &out(self.x.p.code.externs[*ext].ret)),
                    Op::Call { fun, .. } => self.try_(op, &out(self.x.p.code.fun(*fun).ret)),
                    _ => None,
                };
                match (try_, op) {
                    (Some(c), _) => self.line(format!("if (!{}) return false;", c)),
                    (None, Op::Call { fun, args, at }) if self.x.p.code.fun(*fun).flags.reports => {
                        let c = self.call(*fun, args, at, "");
                        self.line(format!("{};", c));
                    }
                    // It does nothing
                    _ => {}
                }
            }
            // An expression does nothing
            Stm::Drop(_) => {}
            Stm::SetState(h, a) => {
                let s = format!("cx->s.{} = {};", self.x.p.names.state[*h], self.atom(a).s);
                self.line(self.uses("cx", s));
            }
            Stm::Report { level, diagnostic, body } => {
                self.reports += 1;
                let name = if self.reports == 1 { "level_".to_string() } else { format!("level_{}", self.reports) };
                let d = diagnostic.map_or("NULL".into(), |d| self.atom(d).s);
                let (camel, upper) = (&self.x.s.camel, &self.x.s.upper);
                let l = level.name().to_ascii_uppercase();
                self.line(self.uses("cx", format!("{}Level {} = ty_report_level(cx, {}LEVEL_{}, {});", camel, name, upper, l, d)));
                self.line(format!("if ({} != {}LEVEL_NONE) {{", name, upper));
                self.levels.push(name);
                self.inner(body);
                self.levels.pop();
                self.line("}");
            }
            Stm::Record { diagnostic, message, at, .. } => {
                let d = diagnostic.map_or("NULL".into(), |d| self.atom(d).s);
                let level = self.levels.last().expect("in a report");
                let s = format!("ty_report_add(cx, {}, {}, {}, {});", level, d, self.atom(message).s, self.atom(at).s);
                self.line(self.uses("cx", s));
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
            Stm::Switch { on, cases, default } => {
                let x = self.atom(on);
                let head = |t: &Test| match t {
                    Test::Ctor { ty, ctor } | Test::Enum { ty, ctor } => self.x.p.names.types[*ty].ctors[*ctor].name.clone(),
                    Test::Int(n) => c_int(*n),
                    t => unreachable!("no switch on {:?}", t),
                };
                let mut all: Vec<(Vec<String>, &[Stm])> =
                    cases.iter().map(|(ts, b)| (ts.iter().map(|t| format!("case {}:", head(t))).collect(), &b[..])).collect();
                match default {
                    Some(b) => all.push((vec!["default:".into()], b)),
                    // The last case is as good as any for what does not happen
                    None => all.last_mut().expect("a case").0.push("default:".into()),
                }
                let tag = matches!(cases[0].0[0], Test::Ctor { .. });
                let of = |t: &Test| if let Test::Ctor { ty, .. } = t { self.x.host.tag(*ty) } else { "" };
                self.line(if tag { format!("switch ({}->{}) {{", x.at(POSTFIX), of(&cases[0].0[0])) } else { format!("switch ({}) {{", x.s) });
                for (labels, b) in all {
                    // A label cannot stand before a declaration
                    let block = b.iter().any(|s| match s {
                        Stm::Let(..) | Stm::Choose(..) | Stm::Part(..) | Stm::Select(..) | Stm::Declare(_) | Stm::Report { .. } => true,
                        Stm::Result(_) => self.how == How::Boxed,
                        Stm::Again(ms) => ms.iter().any(|m| matches!(m, Move::Hold(..))),
                        _ => false,
                    });
                    let (last, others) = labels.split_last().expect("a label");
                    others.iter().for_each(|l| self.line(l));
                    self.line(if block { format!("{} {{", last) } else { last.clone() });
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
            Stm::Block(l, b) => {
                self.stms(b);
                // (A label needs a statement after it)
                self.line(format!("{}:;", label(*l)));
            }
            Stm::Break(l) => self.line(format!("goto {};", label(*l))),
            Stm::Return(Some(Value::Op(op))) if self.how == How::Out => match self.try_(op, "out") {
                Some(c) => self.line(self.uses("out", format!("return {};", c))),
                None => {
                    self.uses("out", "");
                    self.give(op, self.f.ret, "*out", "out");
                    self.line("return true;");
                }
            },
            Stm::Return(v) => {
                let v = v.as_ref().map(|v| self.value(v).s);
                match (self.how, v) {
                    (How::Value, None) => self.line("return;"),
                    (How::Value, Some(v)) => self.line(format!("return {};", v)),
                    (_, v) => {
                        v.into_iter().for_each(|v| self.line(self.uses("out", format!("*out = {};", v))));
                        self.line("return true;");
                    }
                }
            }
            Stm::Result(Value::Op(op)) => {
                self.uses("out", "");
                if self.how == How::Boxed {
                    self.declare(&decl(&self.x.ct(self.f.ret), "r_"), "&r_", self.f.ret, op);
                    self.line(self.uses("cx", "*out = ty_box(cx->arena, &r_, sizeof r_);"));
                } else {
                    self.give(op, self.f.ret, "*out", "out");
                }
            }
            Stm::Result(v) => {
                let v = self.value(v);
                if self.how == How::Boxed {
                    self.line(format!("{} = {};", decl(&self.x.ct(self.f.ret), "r_"), v.s));
                    self.uses("out", "");
                    self.line(self.uses("cx", "*out = ty_box(cx->arena, &r_, sizeof r_);"));
                } else {
                    self.line(self.uses("out", format!("*out = {};", v.s)));
                }
            }
            Stm::Again(ms) => {
                for m in ms {
                    let name = |i: &usize| &self.names[self.f.params[*i].var.index()];
                    let s = match m {
                        Move::Set(i, a) => format!("{} = {};", name(i), self.atom(a).s),
                        Move::Hold(i, a) => {
                            format!("{} = {};", decl(&self.ty(self.f.params[*i].var), &format!("next_{}", name(i))), self.atom(a).s)
                        }
                        Move::Take(i) => format!("{} = next_{};", name(i), name(i)),
                    };
                    self.line(s);
                }
                self.line("continue;");
            }
            Stm::Fail { message, at } => {
                let s = format!("return ty_fail(cx, {}, {});", self.atom(message).s, self.atom(at).s);
                self.line(self.uses("cx", s));
            }
            Stm::Unreachable => self.line("abort();"),
        }
    }

    fn let_(&mut self, v: VarId, op: &Op) {
        self.declare(&self.decl(v), &format!("&{}", self.names[v.index()]), self.f.vars[v.index()].ty, op);
    }

    /// Declare a variable of type `ty` with the value of an operation
    fn declare(&mut self, d: &str, out: &str, ty: TyId, op: &Op) {
        let Some(c) = self.try_(op, out) else {
            return self.line(format!("{} = {};", d, self.op(op, ty).s));
        };
        // An extern may forget to give it a value, and compilers do not see that others don't
        let zero = match self.x.types().get(ty) {
            _ if d.contains('*') => "NULL",
            Type::Bool => "false",
            Type::Str | Type::Tuple(_) | Type::List(_) | Type::Option(_) | Type::Loc => "{0}",
            _ => "0",
        };
        self.line(format!("{} = {};", d, zero));
        self.line(format!("if (!{}) return false;", c));
    }

    /// Assign the value of an operation. `out`: a pointer to `to`
    fn give(&mut self, op: &Op, ty: TyId, to: &str, out: &str) {
        match self.try_(op, out) {
            Some(c) => self.line(format!("if (!{}) return false;", c)),
            None => self.line(format!("{} = {};", to, self.op(op, ty).s)),
        }
    }

    /// An operation that can fail, as an expression that is false if it does; `out`: where its value goes
    fn try_(&self, op: &Op, out: &str) -> Option<String> {
        Some(match op {
            Op::Checked(c, xs, at) => {
                let mut args = vec![self.uses("cx", "cx")];
                let f = match c {
                    Checked::ParseInt => "ty_int_of_string",
                    Checked::ParseFloat => "ty_float_of_string",
                    Checked::ParseIntBase => "ty_int_of_base",
                    Checked::ParseHexFloat => "ty_hex_float",
                    Checked::Unescape => "ty_unescape",
                    c => {
                        let c = match c {
                            Checked::Div => "'/'",
                            Checked::Rem => "'%'",
                            Checked::Shl => "'<'",
                            _ => "'>'",
                        };
                        args.push(c.into());
                        "ty_int_op"
                    }
                };
                args.extend(self.atoms(xs));
                args.push(self.atom(at).s);
                args.push(out.into());
                format!("{}({})", f, args.join(", "))
            }
            Op::Extern { ext, args, at } => {
                let mut all = vec!["cx->x->ctx".to_string(), "cx->arena".into()];
                all.extend(self.atoms(args));
                all.push(out.into());
                self.uses("cx", format!("ty_ok(cx, cx->x->{}({}), {})", self.x.p.names.externs[*ext], all.join(", "), self.loc_ptr(at)))
            }
            Op::Call { fun, args, at } if can_fail(self.x, *fun) => self.call(*fun, args, at, out),
            _ => return None,
        })
    }

    fn call(&self, f: FunId, args: &[Atom], at: &Atom, out: &str) -> String {
        if shape(self.x, self.x.p.code.fun(f)).cx {
            self.uses("cx", "");
        }
        call(self.x, f, &self.atoms(args), || self.loc_ptr(at), out)
    }

    // ---------------- Expressions ----------------

    fn atoms(&self, xs: &[Atom]) -> Vec<String> {
        xs.iter().map(|a| self.atom(a).s).collect()
    }

    fn atom(&self, a: &Atom) -> E {
        match a {
            Atom::Lit(l) => literal(self.x, l),
            Atom::Here => e(self.uses("loc_", "*loc_"), UNARY),
            Atom::RhsLoc(i) => e(self.uses("l_", format!("l_[{}]", i)), POSTFIX),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => e(&self.names[v.index()], POSTFIX),
            Atom::Var(v) => match self.plan.def(*v).clone() {
                Def::Op(op) => self.op(op, self.f.vars[v.index()].ty),
                Def::Join(end) => self.conditional(end),
                Def::Part(on, p) => self.part(on, &p.expect("a part in one place")),
                Def::Param => unreachable!("a parameter has a name"),
            },
        }
    }

    /// A pointer to a location
    fn loc_ptr(&self, a: &Atom) -> String {
        match a {
            Atom::Here => self.uses("loc_", "loc_"),
            Atom::Var(v) if matches!((self.plan.place(*v), self.plan.def(*v)), (Place::InPlace, Def::Op(_) | Def::Join(_))) => {
                format!("({}Loc[]){{{}}}", self.x.s.camel, self.atom(a).s)
            }
            // What a function returns has no address
            a if self.atom(a).s.ends_with(')') => format!("({}Loc[]){{{}}}", self.x.s.camel, self.atom(a).s),
            a => format!("&{}", self.atom(a).at(UNARY)),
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
        let arena = || self.uses("cx", "cx->arena");
        let fun = |f: String, args: Vec<String>| e(format!("{}({})", f, args.join(", ")), POSTFIX);
        // A function that takes the arena and these
        let new = |f: String, args: Vec<String>| fun(f, std::iter::once(arena()).chain(args).collect());
        // An array of the elements
        let array = |t: TyId, xs: &[Atom]| {
            let t = x.ct(t);
            format!("({}{}[]){{{}}}", t, if t.ends_with('*') { "" } else { " " }, self.atoms(xs).join(", "))
        };
        match op {
            Op::Prim(p, xs) => self.prim(*p, xs, ty),
            Op::Arith(..) => e(format!("(int64_t){}", self.unsigned(op).at(UNARY)), UNARY),
            Op::Wide(n, _) => e(c_int(*n), UNARY),
            Op::Ctor { ty, ctor, args, loc } => {
                let all = loc.iter().map(|l| self.atom(l).s).chain(self.atoms(args)).collect();
                new(x.p.names.types[*ty].ctors[*ctor].parts["new"].clone(), all)
            }
            Op::Record { ty, fields } => new(x.new_fn(*ty), self.atoms(fields)),
            Op::Field { of, ty, field } if x.host.get(*ty).is_some() => fun(access("get", *ty, None, *field), vec![self.atom(of).s]),
            Op::Field { of, ty, field } => e(format!("{}->{}", self.atom(of).at(POSTFIX), x.p.names.types[*ty].record.fields[*field]), POSTFIX),
            Op::Tuple(xs) => e(format!("({}){{{}}}", x.ct(ty), self.atoms(xs).join(", ")), POSTFIX),
            Op::List(xs) => new(format!("ty_list_{}", x.mangle(ty)), vec![xs.len().to_string(), array(x.elem(ty), xs)]),
            Op::Prepend(xs, rest) => match &xs[..] {
                [h] => new(format!("ty_cons_{}", x.mangle(ty)), vec![self.atom(h).s, self.atom(rest).s]),
                xs => new(format!("ty_conses_{}", x.mangle(ty)), vec![xs.len().to_string(), array(x.elem(ty), xs), self.atom(rest).s]),
            },
            Op::Some(v) if x.nilable(x.elem(ty)) => self.atom(v),
            Op::Some(v) => e(format!("({}){{true, {}}}", x.ct(ty), self.atom(v).s), POSTFIX),
            Op::Concat(xs) => new("ty_concat".into(), vec![format!("({}List_str){{{}, {}}}", x.s.camel, xs.len(), array(ty, xs))]),
            Op::Call { fun: f, args, at } => e(self.call(*f, args, at, ""), POSTFIX),
            Op::RangeLoc { lo, hi } => {
                self.uses("l_", "");
                self.uses("loc_", "");
                fun("ty_range_loc".into(), vec!["l_".into(), lo.to_string(), hi.to_string(), "*loc_".into()])
            }
            Op::Checked(..) | Op::Extern { .. } => unreachable!("a statement"),
            Op::State(h) => e(self.uses("cx", format!("cx->s.{}", self.x.p.names.state[*h])), POSTFIX),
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
        let new = |f: String| e(self.uses("cx", format!("{}(cx->arena, {})", f, self.atoms(xs).join(", "))), POSTFIX);
        let map = || x.mangle(self.atom_ty(&xs[0]).expect("a map"));
        match p {
            Prim::IntAnd => binary("&", BITS, UNARY),
            Prim::IntOr => binary("|", BITS, UNARY),
            Prim::IntXor => binary("^", BITS, UNARY),
            Prim::IntNot => e(format!("~{}", a(0).at(UNARY)), UNARY),
            Prim::IntLt => binary("<", LESS, SUM),
            Prim::IntLe => binary("<=", LESS, SUM),
            Prim::IntGt => binary(">", LESS, SUM),
            Prim::IntGe => binary(">=", LESS, SUM),
            Prim::Eq(Scalar::Str) => self.streq(a(0), a(1), true),
            Prim::Ne(Scalar::Str) => self.streq(a(0), a(1), false),
            Prim::Eq(_) => binary("==", EQ, SUM),
            Prim::Ne(_) => binary("!=", EQ, SUM),
            Prim::Not => not(a(0)),
            Prim::IntToStr => new("ty_string_of_int".into()),
            Prim::Join => new("ty_concat".into()),
            Prim::Append => new(format!("ty_append_{}", x.mangle(ty))),
            Prim::Reverse => new(format!("ty_rev_{}", x.mangle(ty))),
            Prim::Len => e(format!("(int64_t){}.len", a(0).at(POSTFIX)), UNARY),
            Prim::Chars => new("ty_chars".into()),
            Prim::StrLen => e(format!("ty_str_len({})", self.atoms(xs).join(", ")), POSTFIX),
            Prim::StrContains => e(format!("ty_contains({})", self.atoms(xs).join(", ")), POSTFIX),
            Prim::StartsWith => e(format!("ty_starts_with({})", self.atoms(xs).join(", ")), POSTFIX),
            Prim::EndsWith => e(format!("ty_ends_with({})", self.atoms(xs).join(", ")), POSTFIX),
            Prim::Slice => new("ty_slice".into()),
            Prim::Replace => new("ty_replace".into()),
            Prim::Trim => new("ty_trim".into()),
            Prim::TrimStart => new("ty_trim_start".into()),
            Prim::TrimEnd => new("ty_trim_end".into()),
            Prim::ToLower => new("ty_to_lower".into()),
            Prim::ToUpper => new("ty_to_upper".into()),
            Prim::Split => new("ty_split".into()),
            Prim::JoinWith => new("ty_join".into()),
            Prim::IntToFloat => e(format!("(double){}", a(0).at(UNARY)), UNARY),
            Prim::FloatToStr => new("ty_float_to_string".into()),
            Prim::CharCode => e(format!("ty_char_code({})", a(0).s), POSTFIX),
            Prim::CharOf => new("ty_char_of".into()),
            Prim::Quote => new("ty_quote".into()),
            Prim::LocOf => match x.types().get(self.atom_ty(&xs[0]).expect("a variant")) {
                Type::Named(d) if x.host.get(*d).is_some() => e(format!("ty_get_loc_{}({})", d, a(0).s), POSTFIX),
                _ => e(format!("{}->loc", a(0).at(POSTFIX)), POSTFIX),
            },
            // The host's locations have only lines and columns
            Prim::SameStart => e(format!("{}({}, {})", if x.host.all.loc.is_some() { "ty_same_place" } else { "ty_same_start" }, a(0).s, a(1).s), POSTFIX),
            Prim::WithLoc => new(format!("ty_at_{}", x.mangle(ty))),
            Prim::MapGet => e(format!("ty_mapget_{}({}, {})", map(), a(0).s, a(1).s), POSTFIX),
            Prim::MapSet => new(format!("ty_mapset_{}", x.mangle(ty))),
            Prim::MapRemove => new(format!("ty_mapremove_{}", x.mangle(ty))),
        }
    }

    fn streq(&self, a: E, b: E, same: bool) -> E {
        e(format!("{}ty_streq({}, {})", if same { "" } else { "!" }, a.s, b.s), if same { POSTFIX } else { UNARY })
    }

    // ---------------- Patterns ----------------

    fn atom_ty(&self, a: &Atom) -> Option<TyId> {
        match a {
            Atom::Var(v) => Some(self.f.vars[v.index()].ty),
            Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) => Some(*t),
            _ => None,
        }
    }

    /// The part of a value, its type if that matters, and how many of the first elements of the list are
    /// not in it
    fn place(&self, on: &[Atom], path: &Path) -> (E, Option<TyId>, usize) {
        let x = self.x;
        // Through the parts that are printed in place, so that lists are not made only to look at them
        let from = match &on[path.on] {
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Part(on, Some(p)) => Some(self.place(on, p)),
                _ => None,
            },
            _ => None,
        };
        let (mut s, mut t, mut skip) = from.unwrap_or_else(|| (self.atom(&on[path.on]), self.atom_ty(&on[path.on]), 0));
        // Code that never runs, but `NULL` has no members
        let none = matches!(&on[path.on], Atom::Lit(Lit::None(o)) if x.nilable(x.elem(*o)));
        for (k, step) in path.steps.iter().enumerate() {
            let here = t.expect("the type of a value with parts");
            t = Some(step.ty(x.types(), here));
            let base = s.at(POSTFIX);
            let part = match step {
                Step::Rest(n) => {
                    skip += n;
                    continue;
                }
                Step::Item(i) => format!("{}.items[{}]", base, skip + i),
                Step::Arg { ty, ctor, arg } if x.host.get(*ty).is_some() => format!("{}({})", access("get", *ty, Some(*ctor), *arg), s.s),
                Step::Field { ty, field } if x.host.get(*ty).is_some() => format!("{}({})", access("get", *ty, None, *field), s.s),
                Step::Arg { ty, ctor, arg } => {
                    let c = &x.p.names.types[*ty].ctors[*ctor];
                    format!("{}->u.{}.{}", base, c.parts["member"], c.fields[*arg])
                }
                Step::Field { ty, field } => format!("{}->{}", base, x.p.names.types[*ty].record.fields[*field]),
                Step::Part(k) => format!("{}.f{}", base, k),
                Step::Inner if k == 0 && none => format!("(({})NULL)", x.ct(t.unwrap())),
                Step::Inner if x.nilable(t.unwrap()) => base,
                Step::Inner => format!("{}.val", base),
            };
            skip = 0;
            s = e(part, POSTFIX);
        }
        (s, t, skip)
    }

    fn part(&self, on: &[Atom], path: &Path) -> E {
        match self.place(on, path) {
            (s, _, 0) => s,
            (s, t, n) => {
                let s = s.at(POSTFIX);
                e(format!("({}){{{}.len - {}, {}.items + {}}}", self.x.ct(t.expect("a list")), s, n, s, n), POSTFIX)
            }
        }
    }

    /// Whether the test succeeds (`not`: fails)
    fn test(&self, on: &[Atom], path: &Path, test: &Test, not: bool) -> E {
        let (x, t, skip) = self.place(on, path);
        let eq = |x: E, y: String| e(format!("{} {} {}", x.at(SUM), if not { "!=" } else { "==" }, y), EQ);
        let is = |x: E, yes: bool| if yes != not { x } else { e(format!("!{}", x.at(UNARY)), UNARY) };
        match test {
            Test::Ctor { ty, ctor } => eq(e(format!("{}->{}", x.at(POSTFIX), self.x.host.tag(*ty)), POSTFIX), self.x.p.names.types[*ty].ctors[*ctor].name.clone()),
            Test::Enum { ty, ctor } => eq(x, self.x.p.names.types[*ty].ctors[*ctor].name.clone()),
            Test::Int(n) => eq(x, c_int(*n)),
            Test::Str(s) => self.streq(x, e(string(s), POSTFIX), !not),
            Test::Bool(b) => is(x, *b),
            Test::IsSome(b) if self.x.nilable(self.x.elem(t.expect("an option"))) => {
                e(format!("{} {} NULL", x.at(SUM), if *b != not { "!=" } else { "==" }), EQ)
            }
            Test::IsSome(b) => is(e(format!("{}.has", x.at(POSTFIX)), POSTFIX), *b),
            Test::Len { n, more: false } => eq(e(format!("{}.len", x.at(POSTFIX)), POSTFIX), (n + skip).to_string()),
            Test::Len { n, more: true } => {
                let len = format!("{}.len", x.at(POSTFIX));
                match (n + skip, not) {
                    (1, false) => e(format!("{} > 0", len), LESS),
                    (1, true) => e(format!("{} == 0", len), EQ),
                    (n, false) => e(format!("{} >= {}", len, n), LESS),
                    (n, true) => e(format!("{} < {}", len, n), LESS),
                }
            }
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
