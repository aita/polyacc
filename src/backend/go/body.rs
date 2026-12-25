//! Functions and actions in Go, from the lowered code: `emit::flow` decides which statements there
//! are and in which order, `emit::nest` what goes into an expression; this prints them.

use super::types::Cx;
use super::{camel_case, go_float, go_str, KEYWORDS, RESERVED};
use crate::emit::matching::{Path, Step, Test};
use crate::emit::{flow, locals, logic, nest, Cond, Conditional, Def, EffectsInExpr, Exit, Move, NestPolicy, Place, Plan, Stm, Value};
use crate::ir::code::*;
use std::cell::Cell;

/// Errors are panics, so anything can be in an expression, but Go has no `c ? a : b`. It evaluates
/// calls from left to right.
pub const POLICY: NestPolicy = NestPolicy {
    effects: EffectsInExpr::LeftToRight,
    int: IntModel::Wrap64,
    statement: |_| false,
    conditional: Conditional::Logic,
    native: false,
    switch: |_| true,
    open_enums: true,
    max_depth: 16,
};

/// An expression, and how tightly it binds, so that parentheses are only where Go or a reader needs
/// them
#[derive(Clone, Debug)]
struct E {
    s: String,
    p: u8,
    /// Go gives it the type that it has in the spec. Not so for the constants of integers, `nil`, and a
    /// pointer to the struct of a constructor
    typed: bool,
}

/// `T{..}` and `&T{..}`: before the `{` of a statement they need parentheses
const COMPOSITE: u8 = 0;
const OR: u8 = 1;
const AND: u8 = 2;
const COMPARE: u8 = 3;
const SUM: u8 = 4;
const PRODUCT: u8 = 5;
const UNARY: u8 = 6;
const POSTFIX: u8 = 7;

fn e(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p, typed: true }
}

fn untyped(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p, typed: false }
}

fn call_of(f: impl AsRef<str>, args: &[String]) -> E {
    e(format!("{}({})", f.as_ref(), args.join(", ")), POSTFIX)
}

impl E {
    /// As an operand of something that binds as tightly as `p`
    fn at(&self, p: u8) -> String {
        if self.p >= p { self.s.clone() } else { format!("({})", self.s) }
    }

    /// The same as a value of the Go type `t`
    fn of(self, t: &str) -> E {
        match self.typed {
            true => self,
            false => call_of(if t.starts_with('*') { format!("({})", t) } else { t.into() }, &[self.s]),
        }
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
pub fn functions(x: &Cx, out: &mut String) {
    for (id, f) in x.p.code.callable() {
        let s = shape(f);
        let mut b = Body::new(x, f);
        let mut ps = vec![];
        ps.extend(s.externs.then(|| "x_ Externs".to_string()));
        ps.extend(s.loc.then(|| "loc_ Loc".to_string()));
        ps.extend(s.reports.then(|| "r_ *tyReporter".to_string()));
        ps.extend(f.params.iter().map(|p| format!("{} {}", b.names[p.var.index()], x.go(f.vars[p.var.index()].ty))));
        let ret = if x.types().is_unit(f.ret) { String::new() } else { format!("{} ", x.go(f.ret)) };
        b.function();
        *out += &format!("func {}({}) {}{{\n{}}}\n\n", fn_name(x, id), ps.join(", "), ret, b.out);
    }
}

/// The Go expression for the function of each production, whose code is added to `out` if the runtime
/// has none for it. Productions with the same action share it.
pub fn actions(x: &Cx, out: &mut String) -> Vec<String> {
    let pick = |j: usize| if j == 0 { "tyMFirst".to_string() } else { format!("tyMPick({})", j) };
    let mut names = vec![String::new(); x.p.code.funs.len()];
    let mut all = vec![];
    for (p, a) in x.p.code.actions.iter().enumerate() {
        all.push(match a {
            ProdAction::Accept | ProdAction::BuilderNil => "tyMNone".into(),
            ProdAction::Pick(j) => pick(*j),
            ProdAction::BuilderOne => "tyMSingle".into(),
            ProdAction::BuilderPush { list, elem } => format!("tyMCons({}, {})", list, elem),
            ProdAction::Freeze => format!("tyMFreeze[{}]", x.go(x.elem(x.p.nonterms[x.p.g.prods[p].lhs]))),
            ProdAction::Run(f) => {
                let name = &mut names[f.index()];
                if name.is_empty() {
                    let fun = x.p.code.fun(*f);
                    *name = match (&fun.body.stmts[..], &fun.body.end, some_of(x, fun)) {
                        ([], End::Yield(xs), _) if matches!(xs[..], [] | [Atom::Lit(Lit::None(_))]) => "tyMNone".into(),
                        (_, _, Some(j)) => pick(j),
                        _ => {
                            let mut b = Body::new(x, fun);
                            b.function();
                            *out += &format!("// {}\nfunc tyA{}(v_ []any, l_ []Loc, loc_ Loc, x_ tyCx) any {{\n{}}}\n\n", fun.name, p, b.out);
                            format!("tyA{}", p)
                        }
                    };
                }
                name.clone()
            }
        });
    }
    all
}

/// `tyGuard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx, out: &mut String) {
    let mut cases = String::new();
    for (h, t) in x.p.g.terminals.iter().enumerate() {
        let Some((_, k)) = t.guarded else { continue };
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f);
        b.function();
        *out += &format!("// {}\nfunc tyG{}(v_ any, loc_ Loc, x_ tyCx) bool {{\n{}}}\n\n", f.name, k, b.out);
        cases += &format!("\tcase {}:\n\t\treturn tyG{}(v, loc, x)\n", h, k);
    }
    *out += &format!("func tyGuard(kind int, v any, loc Loc, x tyCx) bool {{\n\tswitch kind {{\n{}\t}}\n\treturn false\n}}\n\n", cases);
}

/// The symbol, if the action gives `Some` of its value and that is the same in Go
fn some_of(x: &Cx, f: &Fun) -> Option<usize> {
    let ([Stmt::Let { var, op: Op::Some(Atom::Var(of)) }], End::Yield(xs)) = (&f.body.stmts[..], &f.body.end) else { return None };
    let param = f.params.iter().find(|p| p.var == *of)?;
    match param.source {
        ParamSource::Rhs(j) if xs[..] == [Atom::Var(*var)] && x.nilable(f.vars[of.index()].ty) => Some(j),
        _ => None,
    }
}

/// `n_ := x.(*Ctor)` around some code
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
    out: String,
    indent: usize,
    aliases: Vec<Alias>,
    /// The variables of the levels of the reports around this place, and the number of all so far
    levels: Vec<String>,
    reports: usize,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun) -> Body<'a> {
        let plan = nest(&x.p.code, f, &POLICY.or_flat());
        let legal = |s: &str| if ["ty", "Tok", "Tuple"].iter().any(|p| s.starts_with(p)) { format!("u_{}", s) } else { s.into() };
        let types = || x.p.names.types.iter().flat_map(|t| std::iter::once(&t.name).chain(t.ctors.iter().map(|c| &c.name)));
        // (The names of our own end in `_`: `n_`, `level_`)
        let own = |s: &str| s == "ok" || s.ends_with('_');
        let taken = |s: &str| KEYWORDS.contains(&s) || RESERVED.contains(&s) || own(s) || types().any(|t| t == s);
        let names = locals(f, &plan, &legal, &taken);
        Body { x, f, plan, names, out: String::new(), indent: 1, aliases: vec![], levels: vec![], reports: 0 }
    }

    fn line(&mut self, s: impl AsRef<str>) {
        for _ in 0..self.indent {
            self.out.push('\t');
        }
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// The whole body, without the braces
    fn function(&mut self) {
        let (f, x) = (self.f, self.x);
        let unit = x.types().is_unit(f.ret);
        let exit = if !unit || f.loops { Exit::Return } else { Exit::Fall };
        let stms = flow::flow(f, &self.plan, &POLICY, exit, &|def| x.is_open(def));
        let read = flow::reads(&stms, &self.plan);
        for p in &f.params {
            if let (ParamSource::Rhs(j), true) = (p.source, read.contains(&p.var)) {
                let v = if f.kind == FunKind::Guard { "v_".to_string() } else { format!("v_[{}]", j) };
                self.line(format!("{} := tyAs[{}]({})", self.names[p.var.index()], self.ty(p.var), v));
            }
        }
        if f.loops {
            self.line("for {");
            self.inner(&stms);
            self.line("}");
        } else {
            self.stms(&stms);
        }
        if f.kind == FunKind::Action && exit == Exit::Fall && flow::falls(&stms) {
            self.line("return nil");
        }
    }

    // ---------------- Statements ----------------

    fn inner(&mut self, stms: &[Stm]) {
        self.indent += 1;
        self.stms(stms);
        self.indent -= 1;
    }

    /// The lines of a block, which are not printed yet
    fn later(&mut self, stms: &[Stm]) -> String {
        let before = std::mem::take(&mut self.out);
        self.inner(stms);
        std::mem::replace(&mut self.out, before)
    }

    /// Those of a case of a `switch`
    fn case(&mut self, stms: &[Stm]) -> String {
        let mut out = self.later(stms);
        if let Some(Stm::Block(..)) = stms.last() {
            // (A label needs a statement after it)
            out += &format!("{}break\n", "\t".repeat(self.indent + 1));
        }
        out
    }

    fn stms(&mut self, stms: &[Stm]) {
        stms.iter().for_each(|s| self.stm(s));
    }

    fn ty(&self, v: VarId) -> String {
        self.x.go(self.f.vars[v.index()].ty)
    }

    /// Declare a variable
    fn declare(&mut self, name: &str, ty: &str, value: E) {
        self.line(if value.typed { format!("{} := {}", name, value.s) } else { format!("var {} {} = {}", name, ty, value.s) });
    }

    fn define(&mut self, v: VarId, value: E) {
        let (name, ty) = (self.names[v.index()].clone(), self.ty(v));
        self.declare(&name, &ty, value);
    }

    fn stm(&mut self, s: &Stm) {
        match s {
            Stm::Let(v, op) => self.define(*v, self.op(op, self.f.vars[v.index()].ty)),
            Stm::Choose(v, x) => self.define(*v, self.value(x, self.f.vars[v.index()].ty)),
            Stm::Part(v, on, p) => {
                let value = self.part(on, p);
                // What is in an option of a pointer is that pointer: another name for the same variable
                let same = self.names.iter().position(|n| *n == value.s).is_some_and(|k| !self.f.params.iter().any(|p| p.assigned && p.var.index() == k));
                if same && !self.f.vars[v.index()].from_source {
                    self.names[v.index()] = value.s;
                } else {
                    self.define(*v, value);
                }
            }
            Stm::Select(v, on, alts) => {
                let name = self.names[v.index()].clone();
                self.line(format!("var {} {}", name, self.ty(*v)));
                let (last, tested) = alts.split_last().expect("an alternative");
                for (k, (tests, p)) in tested.iter().enumerate() {
                    self.line(format!("{}if {} {{", if k == 0 { "" } else { "} else " }, self.tests(on, std::slice::from_ref(tests)).s));
                    self.line(format!("\t{} = {}", name, self.part(on, p).s));
                }
                self.line("} else {");
                self.line(format!("\t{} = {}", name, self.part(on, &last.1).s));
                self.line("}");
            }
            Stm::Declare(v) => self.line(format!("var {} {}", self.names[v.index()], self.ty(*v))),
            Stm::Assign(v, x) => self.line(format!("{} = {}", self.names[v.index()], self.value(x, self.f.vars[v.index()].ty).s)),
            Stm::Do(op) => {
                let ty = match op {
                    Op::Call { fun, .. } => self.x.p.code.fun(*fun).ret,
                    Op::Extern { ext, .. } => self.x.p.code.externs[*ext].ret,
                    // (No other operation that is a statement needs its type)
                    _ => self.f.ret,
                };
                let is_call = matches!(op, Op::Call { .. } | Op::Extern { .. } | Op::Checked(..));
                self.line(format!("{}{}", if is_call { "" } else { "_ = " }, self.op(op, ty).s));
            }
            Stm::Drop(x) => self.line(format!("_ = {}", self.value(x, self.f.ret).s)),
            Stm::SetState(h, a) => self.line(format!("x_.s.{} = {}", self.x.p.names.state[*h], self.atom(a).s)),
            Stm::Report { level, diagnostic, body } => {
                self.reports += 1;
                let name = if self.reports == 1 { "level_".to_string() } else { format!("level{}_", self.reports) };
                let d = diagnostic.map_or("nil".into(), |d| self.atom(d).s);
                self.line(format!("{} := r_.level(Level{}, {})", name, camel_case(level.name()), d));
                self.line(format!("if {} != LevelNone {{", name));
                self.levels.push(name);
                self.inner(body);
                self.levels.pop();
                self.line("}");
            }
            Stm::Record { diagnostic, message, at, .. } => {
                let d = diagnostic.map_or("nil".into(), |d| self.atom(d).s);
                let level = self.levels.last().expect("in a report");
                self.line(format!("r_.add({}, {}, {}, {})", level, d, self.atom(message).s, self.atom(at).s));
            }
            Stm::If(arms, other) => {
                for (k, (c, b)) in arms.iter().enumerate() {
                    let (head, body) = self.arm(c, b);
                    self.line(format!("{}if {} {{", if k == 0 { "" } else { "} else " }, head));
                    self.out += &body;
                }
                if !other.is_empty() {
                    self.line("} else {");
                    self.inner(other);
                }
                self.line("}");
            }
            Stm::Switch { on, cases, default } => self.switch(on, cases, default.as_deref()),
            Stm::Block(l, b) => {
                // (A `goto` cannot pass declarations in the block of its label)
                self.line("{");
                self.inner(b);
                self.line("}");
                self.line(format!("{}:", label(*l)));
            }
            Stm::Break(l) => self.line(format!("goto {}", label(*l))),
            Stm::Return(v) => {
                let action = self.f.kind == FunKind::Action;
                let v = v.as_ref().map(|v| self.value(v, self.f.ret));
                match v {
                    // The result of an action is an `any`, in which a constant would be an `int`
                    Some(v) if action && *self.x.types().get(self.f.ret) == Type::Int => self.line(format!("return {}", v.of("int64").s)),
                    Some(v) => self.line(format!("return {}", v.s)),
                    None => self.line(if action { "return nil" } else { "return" }),
                }
            }
            Stm::Result(_) => unreachable!("only `()` falls"),
            Stm::Again(ms) => {
                for m in ms {
                    let var = |i: &usize| self.f.params[*i].var;
                    let name = |i: &usize| self.names[var(i).index()].clone();
                    match m {
                        Move::Set(i, a) => self.line(format!("{} = {}", name(i), self.atom(a).s)),
                        Move::Hold(i, a) => {
                            let (name, ty) = (format!("next_{}_", name(i)), self.ty(var(i)));
                            self.declare(&name, &ty, self.atom(a));
                        }
                        Move::Take(i) => self.line(format!("{} = next_{}_", name(i), name(i))),
                    }
                }
                self.line("continue");
            }
            Stm::Fail { message, at } => self.line(format!("panic(&tyActionError{{{}, {}}})", self.atom(message).s, self.atom(at).s)),
            Stm::Unreachable => self.line("panic(\"unreachable\")"),
        }
    }

    /// A name for a value as a pointer to its struct, while `of` is printed
    fn alias(&mut self, of: String, ty: usize, ctor: usize) {
        self.aliases.push(Alias { of, ty, ctor, name: self.alias_name(), used: Cell::new(false) });
    }

    fn alias_name(&self) -> String {
        if self.aliases.is_empty() { "n_".into() } else { format!("n{}_", self.aliases.len() + 1) }
    }

    /// What is after `if`, and the lines of the block
    fn arm(&mut self, c: &Cond, b: &[Stm]) -> (String, String) {
        let mut all = vec![];
        parts(c, &mut all);
        let text = |p: &Part| match p {
            Part::Test(on, path, _) => self.place(on, path).0,
            Part::Cond(_) => unreachable!("not a test"),
        };
        // That it is not `nil` needs no test of its own
        let k = match &all[..] {
            [a @ Part::Test(_, _, Test::IsSome(true)), b @ Part::Test(_, _, Test::Ctor { .. }), ..] if text(a).s == text(b).s => 1,
            _ => 0,
        };
        let Part::Test(on, path, Test::Ctor { ty, ctor }) = all[k] else {
            return (self.cond(c, false).s, self.later(b));
        };
        let of = self.place(on, path).0;
        let head = format!("ok := {}.(*{}); ", of.at(POSTFIX), self.x.ctor(*ty, *ctor));
        self.alias(of.s, *ty, *ctor);
        let rest = all[k + 1..].iter().map(|p| match p {
            Part::Test(on, path, t) => self.test(on, path, t, false),
            Part::Cond(c) => self.cond(c, false),
        });
        let cond = both(std::iter::once(e("ok", POSTFIX)).chain(rest).collect()).s;
        let body = self.later(b);
        let a = self.aliases.pop().expect("its alias");
        (format!("{}, {}{}", if a.used.get() { &a.name } else { "_" }, head, cond), body)
    }

    fn switch(&mut self, on: &Atom, cases: &[(Vec<Test>, Vec<Stm>)], default: Option<&[Stm]>) {
        let x = self.x;
        let value = self.whole(on);
        let head = |t: &Test| match t {
            Test::Ctor { ty, ctor } => format!("*{}", x.ctor(*ty, *ctor)),
            Test::Enum { ty, ctor } => x.ctor(*ty, *ctor).into(),
            Test::Int(n) => n.to_string(),
            Test::Str(s) => go_str(s),
            t => unreachable!("no switch on {:?}", t),
        };
        let by_type = matches!(cases[0].0[0], Test::Ctor { .. });
        let name = self.alias_name();
        let mut used = false;
        let mut lines = vec![];
        for (ts, b) in cases {
            let body = match ts[..] {
                [Test::Ctor { ty, ctor }] => {
                    self.alias(value.s.clone(), ty, ctor);
                    let body = self.case(b);
                    used |= self.aliases.pop().expect("its alias").used.get();
                    body
                }
                _ => self.case(b),
            };
            lines.push((ts.iter().map(head).collect::<Vec<_>>().join(", "), body));
        }
        self.line(match (by_type, used) {
            (true, true) => format!("switch {} := {}.(type) {{", name, value.at(POSTFIX)),
            (true, false) => format!("switch {}.(type) {{", value.at(POSTFIX)),
            (false, _) => format!("switch {} {{", value.at(OR)),
        });
        for (heads, body) in lines {
            self.line(format!("case {}:", heads));
            self.out += &body;
        }
        match default {
            Some([]) => {}
            Some(b) => {
                let body = self.case(b);
                self.line("default:");
                self.out += &body;
            }
            None => {
                self.line("default:");
                self.line("\tpanic(\"unreachable\")");
            }
        }
        self.line("}");
    }

    // ---------------- Expressions ----------------

    fn atoms(&self, xs: &[Atom]) -> Vec<String> {
        xs.iter().map(|a| self.atom(a).s).collect()
    }

    fn atom(&self, a: &Atom) -> E {
        match a {
            Atom::Lit(l) => self.literal(l),
            Atom::Here => e("loc_", POSTFIX),
            Atom::RhsLoc(i) => e(format!("l_[{}]", i), POSTFIX),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => e(&self.names[v.index()], POSTFIX),
            Atom::Var(v) => match self.plan.def(*v).clone() {
                Def::Op(op) => self.op(op, self.f.vars[v.index()].ty),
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
            // (The constant `-0.0` is 0)
            Lit::Float(f) if *f == 0.0 && f.is_sign_negative() => e("math.Copysign(0, -1)", POSTFIX),
            Lit::Float(f) => e(go_float(*f), if f.is_sign_negative() { UNARY } else { POSTFIX }),
            Lit::Bool(b) => e(b.to_string(), POSTFIX),
            Lit::Str(s) => e(go_str(s), POSTFIX),
            Lit::Unit => e("struct{}{}", COMPOSITE),
            Lit::Enum { ty, ctor } => e(x.ctor(*ty, *ctor), POSTFIX),
            Lit::None(_) => untyped("nil", POSTFIX),
            Lit::Nil(t) => e(format!("{}{{}}", x.go(*t)), COMPOSITE),
            Lit::MapEmpty(t) => {
                let Type::Map(k, v) = x.types().get(*t) else { unreachable!("a map") };
                e(format!("tyMapEmpty[{}, {}]()", x.go(*k), x.go(*v)), POSTFIX)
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
            _ => unreachable!("not an expression"),
        }
    }

    fn op(&self, op: &Op, ty: TyId) -> E {
        let x = self.x;
        // (`host`: a location is changed to the host's)
        let fields = |names: &[String], xs: &[Atom], fs: &[Field], host: bool| -> Vec<String> {
            let value = |x: &Atom, f: &Field| if host && *self.x.types().get(f.ty) == Type::Loc { format!("tyToHost({})", self.atom(x).s) } else { self.atom(x).s };
            names.iter().zip(xs.iter().zip(fs)).map(|(n, (x, f))| format!("{}: {}", n, value(x, f))).collect()
        };
        match op {
            Op::Prim(p, xs) => self.prim(*p, xs, ty),
            Op::Arith(a, xs, _) => {
                let zero = untyped("0", POSTFIX);
                let (l, r) = if let [l, r] = &xs[..] { (self.atom(l), self.atom(r)) } else { (zero, self.atom(&xs[0])) };
                let (f, sign, p) = match a {
                    Arith::Add => ("tyIntAdd", "+", SUM),
                    Arith::Sub => ("tyIntSub", "-", SUM),
                    Arith::Mul => ("tyIntMul", "*", PRODUCT),
                    Arith::Neg => ("tyIntSub", "-", SUM),
                };
                match a {
                    // Go computes with constants itself, and what does not fit is an error
                    _ if !l.typed && !r.typed => call_of(f, &[l.s, r.s]),
                    Arith::Neg => e(format!("-{}", r.at(POSTFIX)), UNARY),
                    _ => e(format!("{} {} {}", l.at(p), sign, r.at(p + 1)), p),
                }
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
                let c = &x.p.names.types[*ty].ctors[*ctor];
                let host = x.hosts.get(*ty).is_some();
                let mut all = fields(&c.fields, args, &x.types().ctors(*ty)[*ctor].fields, host);
                all.extend(c.auto_loc.iter().zip(loc).map(|(n, l)| if host { format!("{}: tyToHost({})", n, self.atom(l).s) } else { format!("{}: {}", n, self.atom(l).s) }));
                untyped(format!("&{}{{{}}}", c.name, all.join(", ")), COMPOSITE)
            }
            Op::Record { ty, fields: xs } => {
                let all = fields(&x.p.names.types[*ty].record.fields, xs, x.types().fields(*ty), x.hosts.get(*ty).is_some());
                e(format!("&{}{{{}}}", x.name(*ty), all.join(", ")), COMPOSITE)
            }
            Op::Field { of, ty, field } => {
                let v = e(format!("{}.{}", self.atom(of).at(POSTFIX), x.p.names.types[*ty].record.fields[*field]), POSTFIX);
                self.taken(v, *ty, x.types().fields(*ty)[*field].ty)
            }
            Op::Tuple(xs) | Op::List(xs) => e(format!("{}{{{}}}", x.go(ty), self.atoms(xs).join(", ")), COMPOSITE),
            Op::Prepend(xs, rest) => {
                let f = format!("tyCons[{}]", x.go(x.elem(ty)));
                xs.iter().rfold(self.atom(rest), |rest, h| call_of(&f, &[self.atom(h).s, rest.s]))
            }
            Op::Some(v) if x.nilable(x.elem(ty)) => self.atom(v),
            Op::Some(v) => call_of(format!("tyPtr[{}]", x.go(x.elem(ty))), &[self.atom(v).s]),
            Op::Concat(xs) => e(xs.iter().map(|a| self.atom(a).at(PRODUCT)).collect::<Vec<_>>().join(" + "), SUM),
            Op::Call { fun, args, at } => {
                let loc = if shape(x.p.code.fun(*fun)).loc { self.atom(at).s } else { String::new() };
                let f = x.p.code.fun(*fun);
                let c = e(call(x, *fun, "x_", &self.atoms(args), &loc), POSTFIX);
                self.with_errors_at(c, f.ret, x.types().is_unit(f.ret), if f.flags.externs.is_empty() { &Atom::Here } else { at })
            }
            Op::Extern { ext, args, at } => {
                let c = call_of(format!("x_.{}", x.p.names.externs[*ext]), &self.atoms(args));
                self.with_errors_at(c, x.p.code.externs[*ext].ret, false, at)
            }
            Op::RangeLoc { lo, hi } => e(format!("tyRangeLoc(l_, {}, {}, loc_)", lo, hi), POSTFIX),
            Op::State(h) => e(format!("x_.s.{}", x.p.names.state[*h]), POSTFIX),
            Op::Trace(..) => unreachable!("only in the interpreter"),
        }
    }

    /// A call that externs may leave with an error: it is at `Here` unless something else is said (only
    /// actions, with rules inlined in them, call something at another location). `void`: the call has
    /// no value in Go
    fn with_errors_at(&self, call: E, ret: TyId, void: bool, at: &Atom) -> E {
        if *at == Atom::Here {
            return call;
        }
        let t = self.x.go(ret);
        let run = if void { format!("func() {} {{ {}; return struct{{}}{{}} }}", t, call.s) } else { format!("func() {} {{ return {} }}", t, call.s) };
        call_of("tyExternAt", &[self.atom(at).s, run])
    }

    fn prim(&self, p: Prim, xs: &[Atom], ty: TyId) -> E {
        let x = self.x;
        let a = |i: usize| self.atom(&xs[i]);
        let compare = |sign: &str| e(format!("{} {} {}", a(0).at(SUM), sign, a(1).at(SUM)), COMPARE);
        let bits = |sign: &str, p: u8| {
            let (l, r) = (a(0), a(1));
            E { typed: l.typed || r.typed, ..e(format!("{} {} {}", l.at(UNARY), sign, r.at(UNARY)), p) }
        };
        let fun = |f: &str| call_of(f, &self.atoms(xs));
        let of_list = |f: &str| call_of(format!("{}[{}]", f, x.go(x.elem(ty))), &self.atoms(xs));
        let method = |f: &str| e(format!("{}.{}({})", a(0).at(POSTFIX), f, self.atoms(&xs[1..]).join(", ")), POSTFIX);
        match p {
            Prim::IntAnd => bits("&", PRODUCT),
            Prim::IntOr => bits("|", SUM),
            Prim::IntXor => bits("^", SUM),
            Prim::IntNot => E { typed: a(0).typed, ..e(format!("^{}", a(0).at(UNARY)), UNARY) },
            Prim::IntLt => compare("<"),
            Prim::IntLe => compare("<="),
            Prim::IntGt => compare(">"),
            Prim::IntGe => compare(">="),
            Prim::Eq(_) => compare("=="),
            Prim::Ne(_) => compare("!="),
            Prim::Not => not(a(0)),
            Prim::IntToStr => fun("tyStringOfInt"),
            Prim::Join => fun("tyConcat"),
            Prim::Append => of_list("tyAppend"),
            Prim::Reverse => of_list("tyRev"),
            Prim::Len => call_of("int64", &[fun("len").s]),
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
            Prim::StrContains => fun("strings.Contains"),
            Prim::StartsWith => fun("strings.HasPrefix"),
            Prim::EndsWith => fun("strings.HasSuffix"),
            Prim::JoinWith => fun("strings.Join"),
            Prim::IntToFloat => fun("float64"),
            Prim::FloatToStr => fun("tySexpFloat"),
            Prim::CharCode => fun("tyCharCode"),
            Prim::CharOf => fun("tyCharOf"),
            Prim::Quote => fun("tyQuote"),
            Prim::LocOf => match self.atom_ty(&xs[0]).and_then(|t| x.hosted(t)) {
                Some((d, _)) => fun(&format!("tyLocT{}", d)),
                None => method("Location"),
            },
            // (A location that was the host's has no offset)
            Prim::SameStart if x.hosts.loc.is_some() => fun("tySameLine"),
            Prim::SameStart => e(format!("{}.Start == {}.Start", a(0).at(POSTFIX), a(1).at(POSTFIX)), COMPARE),
            // The location is evaluated first
            Prim::WithLoc if x.hosted(ty).is_some() => fun(&format!("tyAtT{}", x.hosted(ty).unwrap().0)),
            Prim::WithLoc => call_of(format!("tyWithLoc[{}]", x.go(ty)), &self.atoms(xs)),
            Prim::MapGet => fun(if x.nilable(x.elem(ty)) { "tyMapGetN" } else { "tyMapGetP" }),
            Prim::MapSet => method("Set"),
            Prim::MapRemove => method("Remove"),
        }
    }

    /// A field of type `field` of a value of type `ty`: a location that the host has is changed to the parser's
    fn taken(&self, x: E, ty: usize, field: TyId) -> E {
        if self.x.hosts.get(ty).is_some() && *self.x.types().get(field) == Type::Loc { call_of("tyOfHost", &[x.s]) } else { x }
    }

    // ---------------- Patterns ----------------

    fn atom_ty(&self, a: &Atom) -> Option<TyId> {
        match a {
            Atom::Var(v) => Some(self.f.vars[v.index()].ty),
            Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) => Some(*t),
            _ => None,
        }
    }

    /// A value whose parts are read, or that is tested
    fn whole(&self, a: &Atom) -> E {
        let ty = self.atom_ty(a).map_or("int64".into(), |t| self.x.go(t));
        self.atom(a).of(&ty)
    }

    /// The part of a value, its type if that matters, and how many of the first elements of the list are
    /// not in it
    fn place(&self, on: &[Atom], path: &Path) -> (E, Option<TyId>, usize) {
        let x = self.x;
        // Through the parts that are printed in place, so that a slice is not made only to look at it
        let from = match &on[path.on] {
            Atom::Var(v) if self.plan.place(*v) == Place::InPlace => match self.plan.def(*v) {
                Def::Part(on, Some(p)) => Some(self.place(on, p)),
                _ => None,
            },
            _ => None,
        };
        let (mut s, mut t, mut skip) = from.unwrap_or_else(|| (self.whole(&on[path.on]), self.atom_ty(&on[path.on]), 0));
        for step in &path.steps {
            let here = t.expect("the type of a value with parts");
            t = Some(step.ty(x.types(), here));
            s = match step {
                Step::Rest(n) => {
                    skip += n;
                    continue;
                }
                Step::Item(i) => e(format!("{}[{}]", s.at(POSTFIX), skip + i), POSTFIX),
                Step::Arg { ty, ctor, arg } => {
                    let c = &x.p.names.types[*ty].ctors[*ctor];
                    let node = match self.aliases.iter().rev().find(|a| a.of == s.s && (a.ty, a.ctor) == (*ty, *ctor)) {
                        Some(a) => {
                            a.used.set(true);
                            a.name.clone()
                        }
                        None => format!("{}.(*{})", s.at(POSTFIX), c.name),
                    };
                    self.taken(e(format!("{}.{}", node, c.fields[*arg]), POSTFIX), *ty, t.expect("its type"))
                }
                Step::Field { ty, field } => self.taken(e(format!("{}.{}", s.at(POSTFIX), x.p.names.types[*ty].record.fields[*field]), POSTFIX), *ty, t.expect("its type")),
                Step::Part(k) => {
                    // (A pointer to a struct has its fields too)
                    let of = if s.p == UNARY { s.s.trim_start_matches('*').to_string() } else { s.at(POSTFIX) };
                    e(format!("{}.F{}", of, k), POSTFIX)
                }
                Step::Inner if x.nilable(t.expect("its type")) => s,
                Step::Inner => e(format!("*{}", s.at(UNARY)), UNARY),
            };
            skip = 0;
        }
        (s, t, skip)
    }

    fn part(&self, on: &[Atom], path: &Path) -> E {
        match self.place(on, path) {
            (s, _, 0) => s,
            (s, _, n) => e(format!("{}[{}:]", s.at(POSTFIX), n), POSTFIX),
        }
    }

    /// Whether the test succeeds (`no`: fails)
    fn test(&self, on: &[Atom], path: &Path, test: &Test, no: bool) -> E {
        let (x, _, skip) = self.place(on, path);
        let compare = |x: E, yes: &str, no_: &str, y: String| e(format!("{} {} {}", x.at(SUM), if no { no_ } else { yes }, y), COMPARE);
        let eq = |x: E, y: String| compare(x, "==", "!=", y);
        let len = |x: E| call_of("len", &[x.s]);
        match test {
            Test::Ctor { ty, ctor } if self.x.hosts.get(*ty).is_some() => {
                let is = call_of(format!("tyIsA[*{}]", self.x.ctor(*ty, *ctor)), &[x.s]);
                if no { not(is) } else { is }
            }
            Test::Ctor { ctor, .. } => eq(e(format!("{}.tyTag()", x.at(POSTFIX)), POSTFIX), ctor.to_string()),
            Test::Enum { ty, ctor } => eq(x, self.x.ctor(*ty, *ctor).into()),
            Test::Int(n) => eq(x, n.to_string()),
            Test::Str(s) => eq(x, go_str(s)),
            Test::Bool(b) => if *b != no { x } else { not(x) },
            Test::IsSome(true) => compare(x, "!=", "==", "nil".into()),
            Test::IsSome(false) => eq(x, "nil".into()),
            Test::Len { n, more: false } => eq(len(x), (n + skip).to_string()),
            Test::Len { n, more: true } => match n + skip {
                1 => compare(len(x), ">", "==", "0".into()),
                n => compare(len(x), ">=", "<", n.to_string()),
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
            // (The type does not matter)
            Cond::Is(v) => self.value(v, self.f.ret),
            Cond::Tests { on, any } => self.tests(on, any),
            Cond::And(a, b) => both(vec![self.cond(a, false), self.cond(b, false)]),
        }
    }
}

fn integer(n: i64) -> E {
    untyped(n.to_string(), if n < 0 { UNARY } else { POSTFIX })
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
