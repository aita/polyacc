//! Functions and actions in Rust, from the lowered code: `emit::nest` decides what goes into an
//! expression, and the matches keep their patterns; this prints them.
//!
//! All values are `Copy` (handles, `&'a [T]`, `&'a str`, ...), so a variable is used without a clone,
//! the rest of a list is a slice of it, and whatever an action makes goes in the arena (`cx_.a`).

use super::types::{Cx, Kind};
use super::{camel_case, rs_float, rs_str, snake_case, KEYWORDS};
use crate::emit::{locals, logic, nest, Conditional, Def, EffectsInExpr, NestPolicy, Place, Plan};
use crate::ir::code::*;

/// Rust evaluates operands from left to right, and `?` leaves an expression with an error
pub const POLICY: NestPolicy = NestPolicy {
    effects: EffectsInExpr::LeftToRight,
    int: IntModel::Wrap64,
    statement: |_| false,
    conditional: Conditional::Any,
    native: true,
    switch: |_| false,
    open_enums: false,
    max_depth: 16,
};

/// Names that the functions use for themselves (and those of `level_`)
const LOCALS: &[&str] = &["v_", "l_", "loc_", "r_", "cx_"];

/// An expression or pattern, and how tightly it binds, so that parentheses are only where they are
/// needed
#[derive(Clone, Debug)]
struct E {
    s: String,
    p: u8,
}

/// `return`, `if`, the literal of a struct (which cannot be before a `{`), and `x as T` (after which
/// `<` starts the arguments of a type)
const OPEN: u8 = 0;
const OR: u8 = 1;
const AND: u8 = 2;
const COMPARE: u8 = 3;
const BITS: u8 = 4;
const UNARY: u8 = 5;
const POSTFIX: u8 = 6;

fn e(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p }
}

impl E {
    /// As an operand of something that binds as tightly as `p`
    fn at(&self, p: u8) -> String {
        if self.p >= p { self.s.clone() } else { format!("({})", self.s) }
    }
}

fn not(x: E) -> E {
    match x.s.strip_prefix('!') {
        Some(s) if x.p == UNARY => e(s, UNARY),
        _ => e(format!("!{}", x.at(UNARY)), UNARY),
    }
}

/// What a `fn` takes besides its parameters
struct Shape {
    loc: bool,
    cx: bool,
    /// The reporter
    reports: bool,
    fails: bool,
}

fn shape(x: &Cx, f: &Fun) -> Shape {
    let in_arena = |t: &TyId| match x.types().get(*t) {
        Type::Str | Type::List(_) | Type::Map(..) => true,
        Type::Named(d) => matches!(x.kind(*d), Kind::Variant | Kind::Record),
        _ => false,
    };
    Shape {
        loc: f.flags.uses_loc.holds(POLICY.int),
        cx: !f.flags.externs.is_empty() || f.flags.allocates.iter().any(in_arena),
        reports: f.flags.reports,
        fails: f.flags.fails.holds(POLICY.int),
    }
}

/// What a function that code calls is named
fn fn_name(x: &Cx, id: FunId) -> String {
    let f = x.p.code.fun(id);
    match f.kind {
        FunKind::Clause { .. } => format!("ty_op_{}", f.name),
        FunKind::Init { .. } => format!("ty_init_{}", snake_case(&f.name)),
        _ => format!("ty_fn_{}", x.p.code.fun_name(id)),
    }
}

/// The call of a `fn`, without the `?` if it can fail. `loc`: the location it is called with
pub fn call(x: &Cx, f: FunId, args: &[String], loc: impl Fn() -> String, cx: &str, reporter: &str) -> String {
    let s = shape(x, x.p.code.fun(f));
    let mut all = vec![];
    all.extend(s.loc.then(loc));
    all.extend(s.cx.then(|| cx.to_string()));
    all.extend(s.reports.then(|| reporter.to_string()));
    all.extend(args.iter().cloned());
    format!("{}({})", fn_name(x, f), all.join(", "))
}

pub fn can_fail(x: &Cx, f: FunId) -> bool {
    shape(x, x.p.code.fun(f)).fails
}

/// The `fn` declarations of the spec, `ty_fn_<name>`, and the clauses and initial states of the handlers
pub fn functions(x: &Cx, out: &mut String) {
    for (id, f) in x.p.code.callable() {
        let s = shape(x, f);
        let mut b = Body::new(x, f);
        let unit = x.types().is_unit(f.ret);
        let to = To::Return { how: if s.fails { How::Ok } else { How::Plain }, word: f.loops };
        let mut lines = b.block(&f.body, to);
        if f.loops {
            lines = braces("loop", lines);
        }
        let mut ps = vec![];
        ps.extend(s.loc.then(|| "loc_: Loc".to_string()));
        ps.extend(s.cx.then(|| "cx_: TyCx<'a>".to_string()));
        ps.extend(s.reports.then(|| "r_: &TyReporter<'_, '_>".to_string()));
        for p in &f.params {
            ps.push(format!("{}{}: {}", if p.assigned { "mut " } else { "" }, b.names[p.var.index()], x.ty(b.ty(p.var))));
        }
        let ret = match (s.fails, x.ty(f.ret)) {
            (true, t) => format!(" -> TyResult<{}>", t),
            (false, _) if unit => String::new(),
            (false, t) => format!(" -> {}", t),
        };
        let sig = format!("({}){}", ps.join(", "), ret);
        let lt = if sig.contains("'a") { "<'a>" } else { "" };
        let mut reads = Reads(vec![0; f.vars.len()]);
        f.body.visit(&mut reads);
        if f.params.iter().any(|p| p.assigned && reads.0[p.var.index()] <= 0) {
            *out += "#[allow(unused_assignments)]\n";
        }
        *out += &format!("fn {}{}{} {{\n{}\n}}\n\n", fn_name(x, id), lt, sig, indent(lines).join("\n"));
    }
}

/// How often each variable is read, but for the values that start the loop again
struct Reads(Vec<i64>);

impl Visit for Reads {
    fn atom(&mut self, a: &Atom) {
        a.var().into_iter().for_each(|v| self.0[v.index()] += 1);
    }

    fn end(&mut self, e: &End) {
        if let End::Again(xs) = e {
            xs.iter().filter_map(|(_, a)| a.var()).for_each(|v| self.0[v.index()] -= 1);
        }
    }
}

/// The functions that compute the values of the productions, by production
pub fn actions(x: &Cx, out: &mut String) -> Vec<String> {
    let mut names = vec![String::new(); x.p.code.funs.len()];
    let mut function = |name: &str, what: &str, lines: Vec<String>| {
        *out += &format!("// {}\nfn {}<'a>(v_: &[StackValue<'a>], l_: &[Loc], loc_: Loc, cx_: TyCx<'a>) -> TyResult<StackValue<'a>> {{\n{}\n}}\n\n", what, name, indent(lines).join("\n"));
    };
    let mut action = |(p, a): (usize, &ProdAction)| match a {
        ProdAction::Accept => "ty_m_unit".into(),
        ProdAction::Pick(j) => format!("ty_m_pick::<{}>", j),
        ProdAction::BuilderNil => "ty_m_nil".into(),
        ProdAction::BuilderOne => "ty_m_single".into(),
        ProdAction::BuilderPush { list, elem } => format!("ty_m_cons::<{}, {}>", list, elem),
        ProdAction::Freeze => {
            // It names the type of the elements
            let name = format!("ty_a{}", p);
            let elem = x.elem(x.p.nonterms[x.p.g.prods[p].lhs]);
            function(&name, &x.p.g.show_prod(p, None), vec![format!("ty_m_freeze::<{}>(v_, cx_)", x.ty(elem))]);
            name
        }
        ProdAction::Run(f) => {
            let name = &mut names[f.index()];
            if name.is_empty() {
                let fun = x.p.code.fun(*f);
                if fun.body.stmts.is_empty() && matches!(&fun.body.end, End::Yield(xs) if xs.is_empty()) {
                    *name = "ty_m_unit".into();
                } else {
                    *name = format!("ty_a{}", p);
                    function(name, &fun.name, action_body(x, fun));
                }
            }
            name.clone()
        }
    };
    let all = x.p.code.actions.iter().enumerate().map(&mut action).collect();
    helpers(x, out);
    all
}

/// `ty_guard`: whether the guard of a hidden terminal holds for a token
pub fn guards(x: &Cx, out: &mut String) {
    let mut arms = vec![];
    for (h, t) in x.p.g.terminals.iter().enumerate() {
        let Some((_, k)) = t.guarded else { continue };
        let f = x.p.code.fun(x.p.code.guards[k]);
        let mut b = Body::new(x, f);
        let mut lines: Vec<String> =
            f.params.iter().map(|p| format!("let {} = ty_get::<{}>(v_);", b.names[p.var.index()], x.ty(b.ty(p.var)))).collect();
        lines.extend(b.block(&f.body, To::Return { how: How::Ok, word: false }));
        *out += &format!("// {}\nfn ty_g{}<'a>(v_: &StackValue<'a>, loc_: Loc, cx_: TyCx<'a>) -> TyResult<bool> {{\n{}\n}}\n\n", f.name, k, indent(lines).join("\n"));
        arms.push(format!("        {} => ty_g{}(v, loc, cx),\n", h, k));
    }
    arms.push("        _ => Ok(false),\n".into());
    *out += &format!("fn ty_guard<'a>(kind: usize, v: &StackValue<'a>, loc: Loc, cx: TyCx<'a>) -> TyResult<bool> {{\n    match kind {{\n{}    }}\n}}\n\n", arms.concat());
}

fn action_body(x: &Cx, f: &Fun) -> Vec<String> {
    let mut b = Body::new(x, f);
    let mut lines = vec![];
    for p in &f.params {
        if let ParamSource::Rhs(j) = p.source {
            lines.push(format!("let {} = ty_get::<{}>(&v_[{}]);", b.names[p.var.index()], x.ty(b.ty(p.var)), j));
        }
    }
    lines.extend(b.block(&f.body, To::Return { how: How::Boxed, word: false }));
    lines
}

/// Functions for the variants that have a constructor with a `loc: loc` field, which is the location
/// of the node: `ty_new_<type>` makes one with that location, and `ty_at_<type>` a copy with another
fn helpers(x: &Cx, out: &mut String) {
    for (d, def) in x.types().defs.iter().enumerate() {
        let (TypeDefKind::Variant(cs), Kind::Variant) = (&def.kind, x.kind(d)) else { continue };
        let own: Vec<String> = cs
            .iter()
            .enumerate()
            .filter_map(|(k, c)| c.own_loc.map(|j| format!("{} {{ {}: l, .. }}", x.ctor(d, k), x.p.names.types[d].ctors[k].fields[j])))
            .collect();
        let (t, kind) = (x.name(d), format!("{}{}", x.inner(d), if x.has_lifetime(d) { "<'a>" } else { "" }));
        let rest = if own.len() < cs.len() { "\n        _ => NO_LOC," } else { "" };
        if let Some(h) = x.host.get(d) {
            let at = format!("ty_at_{}", snake_case(&def.name));
            if out.contains(&format!("{}(", at)) {
                let t = format!("&'a {}", x.host_ty(d, "'a"));
                let new = h.loc.as_ref().map_or("x".into(), |l| format!("a.alloc({} {{ {}: ty_to_host(loc), ..*x }})", x.name(d), l));
                *out += &format!("fn {}<'a>(a: &'a Arena, loc: Loc, x: {}) -> {} {{\n    {}\n}}\n\n", at, t, t, new);
            }
            continue;
        }
        let (new, at) = (format!("ty_new_{}(", snake_case(t)), format!("ty_at_{}(", snake_case(t)));
        if out.contains(&new) {
            *out += &format!("fn {}a: &'a Arena, kind: {}) -> {}<'a> {{\n", new.replace('(', "<'a>("), kind, t);
            *out += &format!("    let loc = match kind {{\n        {} => l,{}\n    }};\n    {}::new(a, kind, loc)\n}}\n\n", own.join(" | "), rest, t);
        }
        if out.contains(&at) {
            *out += &format!("fn {}a: &'a Arena, loc: Loc, x: {}<'a>) -> {}<'a> {{\n    let mut kind = x.kind;\n", at.replace('(', "<'a>("), t, t);
            if !own.is_empty() {
                let rest = if own.len() < cs.len() { "\n        _ => {}" } else { "" };
                *out += &format!("    match &mut kind {{\n        {} => *l = loc,{}\n    }}\n", own.join(" | "), rest);
            }
            *out += &format!("    {}::new(a, kind, loc)\n}}\n\n", t);
        }
    }
}

/// How a function gives its value
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// As it is: it cannot fail
    Plain,
    /// In `Ok`
    Ok,
    /// An action: in `Ok`, as a `StackValue`
    Boxed,
}

/// What the end of a block does with its values
#[derive(Clone, Copy)]
enum To<'a> {
    /// They are the value of the block; none if it has none
    Value,
    /// They are the value of the function. `word`: with `return`, from its loop
    Return { how: How, word: bool },
    /// They are the message and location of a report: the variable of its level, and the diagnostic
    Record(&'a str, Option<&'a Atom>),
}

fn indent(lines: Vec<String>) -> Vec<String> {
    lines.into_iter().map(|l| if l.is_empty() { l } else { format!("    {}", l) }).collect()
}

/// Whether the line leaves the block or function
fn leaves(l: &str) -> bool {
    l == "continue" || l == "return" || l.starts_with("return ")
}

/// `head {`, the lines of a block, and `}`
fn braces(head: &str, mut lines: Vec<String>) -> Vec<String> {
    if let Some(l) = lines.last_mut().filter(|l| leaves(l)) {
        l.push(';');
    }
    let open = if head.is_empty() { "{".into() } else { format!("{} {{", head) };
    if lines.is_empty() {
        return vec![format!("{}}}", open)];
    }
    [vec![open], indent(lines), vec!["}".into()]].concat()
}

/// With text before the first line and after the last one
fn between(before: &str, mut lines: Vec<String>, after: &str) -> Vec<String> {
    lines[0].insert_str(0, before);
    lines.last_mut().expect("a line").push_str(after);
    lines
}

/// `if cond { then } else { other }`
fn branch(cond: E, then: Vec<String>, other: Vec<String>) -> Vec<String> {
    if then.is_empty() && !other.is_empty() {
        return branch(not(cond), other, then);
    }
    if let ([a], [b]) = (&then[..], &other[..]) {
        if !a.ends_with(';') && !b.ends_with(';') && !leaves(a) && !leaves(b) && cond.s.len() + a.len() + b.len() < 80 {
            return vec![format!("if {} {{ {} }} else {{ {} }}", cond.at(OR), a, b)];
        }
    }
    let mut out = braces(&format!("if {}", cond.at(OR)), then);
    if other.is_empty() {
        return out;
    }
    let end = out.pop().expect("a brace");
    // (An `if` that is all of the block ends where its last brace is)
    let chain = other[0].starts_with("if ") && other.iter().skip(1).all(|l| l.starts_with([' ', '}'])) && other.last().is_some_and(|l| l.ends_with('}'));
    let other = if chain { between("else ", other, "") } else { braces("else", other) };
    out.extend(between(&format!("{} ", end), other, ""));
    out
}

struct Body<'a> {
    x: &'a Cx<'a>,
    f: &'a Fun,
    plan: Plan<'a>,
    /// Of the variables; empty for those that are printed in place
    names: Vec<String>,
    /// The number of reports so far, and of lists that got a name for their rest
    reports: usize,
    lists: usize,
}

impl<'a> Body<'a> {
    fn new(x: &'a Cx<'a>, f: &'a Fun) -> Body<'a> {
        let plan = nest(&x.p.code, f, &POLICY.or_flat());
        let legal = |s: &str| {
            let s = snake_case(s);
            if s.starts_with("ty_") || s.starts_with("level_") || s.trim_matches('_').is_empty() { format!("u_{}", s) } else { s }
        };
        let taken = |s: &str| KEYWORDS.contains(&s) || LOCALS.contains(&s);
        let names = locals(f, &plan, &legal, &taken);
        Body { x, f, plan, names, reports: 0, lists: 0 }
    }

    fn ty(&self, v: VarId) -> TyId {
        self.f.vars[v.index()].ty
    }

    // ---------------- Blocks ----------------

    /// The lines of a block. The last one has no `;` if it is the value, or leaves the block
    fn block(&mut self, b: &Block, to: To) -> Vec<String> {
        let mut out = vec![];
        for s in &b.stmts {
            self.stmt(s, &mut out);
        }
        out.extend(self.end(&b.end, to));
        out
    }

    fn stmt(&mut self, s: &Stmt, out: &mut Vec<String>) {
        match s {
            Stmt::Let { var, op } => {
                if self.plan.place(*var) == Place::Name {
                    out.push(format!("let {} = {};", self.names[var.index()], self.op(op, self.ty(*var), false).s));
                }
            }
            Stmt::Do(op) => {
                if self.plan.has_effect(op) {
                    // (The type is not used)
                    out.push(format!("{};", self.op(op, self.f.ret, true).s));
                }
            }
            Stmt::Unpack { pat, of } => {
                let on = std::slice::from_ref(of);
                let kind = self.by_kind(on, &[std::slice::from_ref(pat)]);
                let mut rests = vec![];
                out.push(format!("let {} = {};", self.pat(pat, kind, &mut rests), self.scrutinee(of, kind).s));
                out.extend(rests);
            }
            Stmt::Join { vars, end } => {
                let Some(v) = vars.first() else {
                    out.extend(self.end(end, To::Value));
                    return;
                };
                if self.plan.place(*v) == Place::Name {
                    let head = format!("let {} = ", self.names[v.index()]);
                    let lines = if self.plan.is_expression(*v) { vec![self.conditional(end, false).s] } else { self.end(end, To::Value) };
                    out.extend(between(&head, lines, ";"));
                }
            }
            Stmt::Report { level, diagnostic, detail } => {
                self.reports += 1;
                let name = if self.reports == 1 { "level_".to_string() } else { format!("level_{}", self.reports) };
                let index = diagnostic.as_ref().map_or("None".into(), |d| format!("Some({}.index())", self.atom(d, false).at(POSTFIX)));
                out.push(format!("let {} = r_.level(Level::{}, {});", name, camel_case(level.name()), index));
                let detail = self.block(detail, To::Record(&name, diagnostic.as_ref()));
                out.extend(braces(&format!("if {} != Level::None", name), detail));
            }
            Stmt::SetState { handler, value } => out.push(format!("cx_.s.{}.set({});", self.x.p.names.state[*handler], self.atom(value, true).s)),
        }
    }

    fn end(&mut self, x: &End, to: To) -> Vec<String> {
        match x {
            End::Yield(xs) => match (to, &xs[..]) {
                (To::Value, []) => vec![],
                (To::Value, xs) => vec![self.atom(&xs[0], false).s],
                (To::Return { how, word }, xs) => {
                    let unit = self.x.types().is_unit(self.f.ret);
                    let value = match how {
                        How::Plain if unit => String::new(),
                        How::Plain => self.atom(&xs[0], true).s,
                        How::Ok if unit => "Ok(())".into(),
                        // `f(x)` for `Ok(f(x)?)`
                        How::Ok => match self.fails(&xs[0]) {
                            Some(s) => s,
                            None => format!("Ok({})", self.atom(&xs[0], true).s),
                        },
                        How::Boxed if unit => "Ok(StackValue::unit())".into(),
                        How::Boxed => format!("Ok(StackValue::new(cx_.a, {}))", self.atom(&xs[0], false).s),
                    };
                    match (word, value.is_empty()) {
                        (false, true) => vec![],
                        (true, true) => vec!["return".into()],
                        (false, false) => vec![value],
                        (true, false) => vec![format!("return {}", value)],
                    }
                }
                (To::Record(level, d), xs) => {
                    let d = d.map_or("None".into(), |d| format!("Some({})", self.atom(d, true).s));
                    vec![format!("r_.add({}, {}, {}, {});", level, d, self.atom(&xs[0], true).s, self.atom(&xs[1], true).s)]
                }
            },
            End::Again(xs) => {
                let name = |i: usize| self.names[self.f.params[i].var.index()].clone();
                let mut out = match &xs[..] {
                    [] => vec![],
                    [(i, a)] => vec![format!("{} = {};", name(*i), self.atom(a, true).s)],
                    // All are evaluated before the first is assigned
                    xs => {
                        let (to, from): (Vec<_>, Vec<_>) = xs.iter().map(|(i, a)| (name(*i), self.atom(a, true).s)).unzip();
                        vec![format!("({}) = ({});", to.join(", "), from.join(", "))]
                    }
                };
                out.push("continue".into());
                out
            }
            End::Fail { message, at } => {
                let error = format!("Err(ty_fail({}, {}))", self.atom(message, true).s, self.atom(at, true).s);
                vec![if matches!(to, To::Return { word: false, .. }) { error } else { format!("return {}", error) }]
            }
            End::If { .. } if self.plan.is_logic(x) => {
                let s = self.conditional(x, true).s;
                match to {
                    To::Value => vec![s],
                    To::Return { how, word } => {
                        let s = match how {
                            How::Plain => s,
                            How::Ok => format!("Ok({})", s),
                            How::Boxed => format!("Ok(StackValue::new(cx_.a, {}))", s),
                        };
                        vec![if word { format!("return {}", s) } else { s }]
                    }
                    To::Record(..) => unreachable!("two values"),
                }
            }
            End::If { cond, then, else_ } => {
                let cond = self.atom(cond, true);
                let (then, else_) = (self.block(then, to), self.block(else_, to));
                branch(cond, then, else_)
            }
            End::Match(m) if m.on.is_empty() => {
                // Only guards decide
                let (last, tested) = m.arms.split_last().expect("an arm");
                let tested: Vec<(E, Vec<String>)> = tested
                    .iter()
                    .map(|a| {
                        let guard = self.block(a.guard.as_ref().expect("a guard"), To::Value);
                        (as_condition(guard), self.block(&a.body, to))
                    })
                    .collect();
                let last = self.block(&last.body, to);
                tested.into_iter().rev().fold(last, |other, (guard, body)| branch(guard, body, other))
            }
            End::Match(m) => self.match_(m, to),
        }
    }

    fn match_(&mut self, m: &Match, to: To) -> Vec<String> {
        let alts: Vec<&[Pat]> = m.arms.iter().flat_map(|a| a.alts.iter().map(|ps| &ps[..])).collect();
        let kind = self.by_kind(&m.on, &alts);
        let on: Vec<E> = m.on.iter().map(|a| self.scrutinee(a, kind)).collect();
        let on = if let [x] = &on[..] { x.at(OR) } else { format!("({})", on.into_iter().map(|x| x.s).collect::<Vec<_>>().join(", ")) };
        let mut out = vec![];
        for arm in &m.arms {
            let alts: Vec<(String, Vec<String>)> = arm
                .alts
                .iter()
                .map(|ps| {
                    let mut rests = vec![];
                    let all: Vec<String> = ps.iter().map(|p| self.pat(p, kind, &mut rests)).collect();
                    (if let [p] = &all[..] { p.clone() } else { format!("({})", all.join(", ")) }, rests)
                })
                .collect();
            // Those that need statements for their variables are arms of their own
            let alone = alts.len() > 1 && alts.iter().any(|(_, rests)| !rests.is_empty());
            let groups: Vec<Vec<(String, Vec<String>)>> = if alone { alts.into_iter().map(|a| vec![a]).collect() } else { vec![alts] };
            for group in groups {
                let rests: Vec<String> = group.iter().flat_map(|(_, r)| r).cloned().collect();
                let mut head = vec![String::new()];
                for (p, _) in group {
                    let line = head.last_mut().expect("a line");
                    if line.is_empty() {
                        *line = p;
                    } else if line.len() + p.len() < 100 {
                        *line += &format!(" | {}", p);
                    } else {
                        head.push(format!("| {}", p));
                    }
                }
                if let Some(g) = &arm.guard {
                    let g = [rests.clone(), self.block(g, To::Value)].concat();
                    let last = head.pop().expect("a line");
                    head.extend(between(&format!("{} if ", last), if g.len() == 1 { g } else { braces("", g) }, ""));
                }
                let alone = rests.is_empty() && arm.body.stmts.iter().all(|s| matches!(s, Stmt::Let { var, .. } if self.plan.place(*var) == Place::InPlace));
                let body = [rests, self.block(&arm.body, to)].concat();
                let last = head.pop().expect("a line");
                out.extend(head);
                let nested = alone && matches!(&arm.body.end, End::Match(m) if !m.on.is_empty());
                out.extend(match &body[..] {
                    [l] if !l.ends_with(';') && last.len() + l.len() < 130 => vec![format!("{} => {},", last, l)],
                    _ if nested => between(&format!("{} => ", last), body, ","),
                    _ => braces(&format!("{} =>", last), body),
                });
            }
        }
        braces(&format!("match {}", on), out)
    }

    // ---------------- Expressions ----------------

    fn atoms(&self, xs: &[Atom], known: bool) -> Vec<String> {
        xs.iter().map(|a| self.atom(a, known).s).collect()
    }

    /// `known`: Rust knows which type is expected here
    fn atom(&self, a: &Atom, known: bool) -> E {
        match a {
            Atom::Lit(l) => self.literal(l, known),
            Atom::Here => e("loc_", POSTFIX),
            Atom::RhsLoc(j) => e(format!("l_[{}]", j), POSTFIX),
            Atom::Var(v) if self.plan.place(*v) == Place::Name => e(&self.names[v.index()], POSTFIX),
            Atom::Var(v) => match self.plan.def(*v) {
                Def::Op(op) => self.op(op, self.ty(*v), known),
                Def::Join(end) => self.conditional(end, known),
                Def::Param | Def::Part(..) => unreachable!("it has a name"),
            },
        }
    }

    /// The value as a `TyResult`, if it is an operation that can fail
    fn fails(&self, a: &Atom) -> Option<String> {
        let v = a.var().filter(|v| self.plan.place(*v) == Place::InPlace)?;
        match self.plan.def(v) {
            Def::Op(op @ (Op::Checked(..) | Op::Extern { .. } | Op::Call { .. })) => self.op(op, self.ty(v), true).s.strip_suffix('?').map(String::from),
            _ => None,
        }
    }

    fn literal(&self, l: &Lit, known: bool) -> E {
        match l {
            Lit::Int(i64::MIN) => e("i64::MIN", POSTFIX),
            Lit::Int(n) => e(format!("{}{}", n, if known { "" } else { "_i64" }), if *n < 0 { UNARY } else { POSTFIX }),
            Lit::Float(f) => e(rs_float(*f), if f.is_sign_negative() { UNARY } else { POSTFIX }),
            Lit::Bool(b) => e(b.to_string(), POSTFIX),
            Lit::Str(s) => e(rs_str(s), POSTFIX),
            Lit::Unit => e("()", POSTFIX),
            Lit::Enum { ty, ctor } => e(self.x.ctor(*ty, *ctor), POSTFIX),
            Lit::None(_) if known => e("None", POSTFIX),
            Lit::None(t) => e(format!("None::<{}>", self.x.ty_in(self.x.elem(*t), false)), POSTFIX),
            Lit::Nil(_) if known => e("&[]", UNARY),
            Lit::Nil(t) => e(format!("&[] as {}", self.x.ty_in(*t, false)), OPEN),
            Lit::MapEmpty(_) if known => e("Map::new()", POSTFIX),
            Lit::MapEmpty(t) => {
                let Type::Map(k, v) = self.x.types().get(*t) else { unreachable!() };
                e(format!("Map::<{}, {}>::new()", self.x.ty_in(*k, false), self.x.ty_in(*v, false)), POSTFIX)
            }
        }
    }

    fn conditional(&self, x: &End, known: bool) -> E {
        if let Some(l) = logic(x) {
            let (left, right) = (self.atom(l.left, true), self.conditional(l.right, true));
            let left = if l.not { not(left) } else { left };
            let (sign, p) = if l.or { ("||", OR) } else { ("&&", AND) };
            return e(format!("{} {} {}", left.at(p), sign, right.at(p + 1)), p);
        }
        match x {
            End::Yield(xs) => self.atom(&xs[0], known),
            End::If { cond, then, else_ } => {
                let (c, a, b) = (self.atom(cond, true), self.conditional(&then.end, known), self.conditional(&else_.end, known));
                e(format!("if {} {{ {} }} else {{ {} }}", c.at(OR), a.s, b.s), OPEN)
            }
            _ => unreachable!("not an expression"),
        }
    }

    fn op(&self, op: &Op, ty: TyId, known: bool) -> E {
        let x = self.x;
        let call_ = |f: &str, args: Vec<String>| e(format!("{}({})", f, args.join(", ")), POSTFIX);
        // A function that takes the arena and these
        let new = |f: &str, args: Vec<String>| call_(f, [vec!["cx_.a".to_string()], args].concat());
        let fields = |names: &[String], xs: Vec<String>| {
            let all: Vec<String> = names.iter().zip(xs).map(|(f, v)| if *f == v { v } else { format!("{}: {}", f, v) }).collect();
            all.join(", ")
        };
        // For the host, whose locations are others
        let host_fields = |def: usize, fs: &[Field], xs: &[Atom]| -> Vec<String> {
            let mut all = self.atoms(xs, true);
            for (v, _) in all.iter_mut().zip(fs).filter(|(_, f)| x.host.get(def).is_some() && *x.types().get(f.ty) == Type::Loc) {
                *v = format!("ty_to_host({})", v);
            }
            all
        };
        match op {
            Op::Prim(p, xs) => self.prim(*p, xs),
            Op::Arith(a, xs, _) => {
                let name = match a {
                    Arith::Add => "add",
                    Arith::Sub => "sub",
                    Arith::Mul => "mul",
                    Arith::Neg => "neg",
                };
                call_(&format!("i64::wrapping_{}", name), self.atoms(xs, true))
            }
            Op::Wide(n, _) => self.literal(&Lit::Int(*n), known),
            Op::Checked(c, xs, at) => {
                let f = match c {
                    Checked::Div => "ty_int_div",
                    Checked::Rem => "ty_int_rem",
                    Checked::Shl => "ty_int_shl",
                    Checked::Shr => "ty_int_shr",
                    Checked::ParseInt => "ty_int_of_string",
                    Checked::ParseFloat => "ty_float_of_string",
                    Checked::ParseIntBase => "ty_int_of_base",
                    Checked::ParseHexFloat => "ty_hex_float",
                    Checked::Unescape => "ty_unescape",
                };
                let mut args = self.atoms(xs, true);
                args.push(self.atom(at, true).s);
                let x = format!("{}?", call_(f, args).s);
                e(if *c == Checked::Unescape { format!("cx_.a.alloc_str(&{})", x) } else { x }, POSTFIX)
            }
            Op::Ctor { ty, ctor, args, loc } => {
                let names = &x.p.names.types[*ty].ctors[*ctor];
                let name = x.ctor(*ty, *ctor);
                let def = &x.types().ctors(*ty)[*ctor];
                let args = host_fields(*ty, &def.fields, args);
                let kind = if args.is_empty() {
                    name
                } else if x.host.labeled(*ty, *ctor, def.labeled) {
                    format!("{} {{ {} }}", name, fields(&names.fields, args))
                } else {
                    call_(&name, args).s
                };
                if x.host.get(*ty).is_some() {
                    let loc = format!("ty_to_host({})", self.atom(loc.as_ref().expect("no field `loc: loc`"), true).s);
                    return call_("cx_.a.alloc", vec![x.host_node(*ty, &kind, &loc)]);
                }
                match loc {
                    Some(l) => new(&format!("{}::new", x.name(*ty)), vec![kind, self.atom(l, true).s]),
                    // Its own field has the location
                    None => new(&format!("ty_new_{}", snake_case(x.name(*ty))), vec![kind]),
                }
            }
            Op::Record { ty, fields: xs } => {
                let fields = fields(&x.p.names.types[*ty].record.fields, host_fields(*ty, x.types().fields(*ty), xs));
                match x.kind(*ty) {
                    Kind::SyntaxError => {
                        let source = if x.p.c.locales.is_empty() { "" } else { ", source: \"\"" };
                        e(format!("ErrorValue {{ {}{} }}", fields, source), OPEN)
                    },
                    _ if x.host.get(*ty).is_some() => call_("cx_.a.alloc", vec![format!("{} {{ {} }}", x.name(*ty), fields)]),
                    _ => new(&format!("{}::new", x.name(*ty)), vec![format!("{} {{ {} }}", x.inner(*ty), fields)]),
                }
            }
            Op::Field { of, ty, field } if x.host.get(*ty).is_some() && *x.types().get(x.types().fields(*ty)[*field].ty) == Type::Loc => {
                call_("ty_of_host", vec![format!("{}.{}", self.atom(of, false).at(POSTFIX), x.p.names.types[*ty].record.fields[*field])])
            }
            Op::Field { of, ty, field } => e(format!("{}.{}", self.atom(of, false).at(POSTFIX), x.p.names.types[*ty].record.fields[*field]), POSTFIX),
            Op::Tuple(xs) if xs.len() == 1 => e(format!("({},)", self.atom(&xs[0], known).s), POSTFIX),
            Op::Tuple(xs) => e(format!("({})", self.atoms(xs, known).join(", ")), POSTFIX),
            Op::List(xs) => {
                let f = format!("cx_.a.alloc_slice::<{}>", x.ty_in(x.elem(ty), false));
                call_(&f, vec![format!("&[{}]", self.atoms(xs, true).join(", "))])
            }
            Op::Prepend(xs, rest) => {
                let (last, first) = xs.split_last().expect("an item");
                let f = format!("ty_cons::<{}>", x.ty_in(x.elem(ty), false));
                let end = new(&f, vec![self.atom(last, true).s, self.atom(rest, true).s]);
                first.iter().rev().fold(end, |rest, h| new(&f, vec![self.atom(h, true).s, rest.s]))
            }
            Op::Some(v) => call_("Some", vec![self.atom(v, known).s]),
            Op::Concat(xs) => new("ty_concat", vec![format!("&[{}]", self.atoms(xs, true).join(", "))]),
            Op::Call { fun, args, at } => {
                let s = call(x, *fun, &self.atoms(args, true), || self.atom(at, true).s, "cx_", "r_");
                e(format!("{}{}", s, if can_fail(x, *fun) { "?" } else { "" }), POSTFIX)
            }
            Op::Extern { ext, args, at } => {
                let s = new(&format!("cx_.x.{}", x.p.names.externs[*ext]), self.atoms(args, true));
                e(format!("{}.map_err(|m| ty_err(&m, {}))?", s.s, self.atom(at, true).s), POSTFIX)
            }
            Op::RangeLoc { lo, hi } => e(format!("ty_range_loc(l_, {}, {}, loc_)", lo, hi), POSTFIX),
            Op::State(h) => e(format!("cx_.s.{}.get()", x.p.names.state[*h]), POSTFIX),
            Op::Trace(..) => unreachable!("only in the interpreter"),
        }
    }

    fn prim(&self, p: Prim, xs: &[Atom]) -> E {
        let a = |i: usize| self.atom(&xs[i], false);
        // The other operand has the type of a literal
        let right = || self.atom(&xs[1], !matches!(xs[0], Atom::Lit(_)));
        let bits = |sign: &str| e(format!("{} {} {}", a(0).at(UNARY), sign, right().at(UNARY)), BITS);
        let compare = |sign: &str| e(format!("{} {} {}", a(0).at(BITS), sign, right().at(BITS)), COMPARE);
        let call = |f: &str, args: Vec<String>| e(format!("{}({})", f, args.join(", ")), POSTFIX);
        let new = |f: &str| call(f, [vec!["cx_.a".to_string()], self.atoms(xs, false)].concat());
        let of = |i: usize, f: &str| e(format!("{}.{}", a(i).at(POSTFIX), f), POSTFIX);
        let method = |f: &str| of(0, &format!("{}({})", f, self.atom(&xs[1], true).s));
        // An owned value, copied to the arena
        let made = |f: &str, x: E| call(&format!("cx_.a.{}", f), vec![format!("&{}", x.s)]);
        let def = |i: usize| match &xs[i] {
            Atom::Var(v) => match self.x.types().get(self.ty(*v)) {
                Type::Named(d) => *d,
                t => unreachable!("the location of {:?}", t),
            },
            a => unreachable!("the location of {:?}", a),
        };
        match p {
            Prim::IntAnd => bits("&"),
            Prim::IntOr => bits("|"),
            Prim::IntXor => bits("^"),
            Prim::IntNot => e(format!("!{}", a(0).at(UNARY)), UNARY),
            Prim::IntLt => compare("<"),
            Prim::IntLe => compare("<="),
            Prim::IntGt => compare(">"),
            Prim::IntGe => compare(">="),
            Prim::Eq(_) => compare("=="),
            Prim::Ne(_) => compare("!="),
            Prim::Not => not(a(0)),
            Prim::IntToStr => new("ty_int_str"),
            Prim::Join => new("ty_concat"),
            Prim::Append => new("ty_append"),
            Prim::Reverse => new("ty_rev"),
            Prim::Len => e(format!("{} as i64", of(0, "len()").s), OPEN),
            Prim::Chars => new("ty_chars"),
            Prim::StrLen => call("ty_str_len", self.atoms(xs, true)),
            Prim::Slice => call("ty_slice", self.atoms(xs, true)),
            Prim::StrContains => method("contains"),
            Prim::StartsWith => method("starts_with"),
            Prim::EndsWith => method("ends_with"),
            Prim::Trim => of(0, "trim_matches(TY_SPACE)"),
            Prim::TrimStart => of(0, "trim_start_matches(TY_SPACE)"),
            Prim::TrimEnd => of(0, "trim_end_matches(TY_SPACE)"),
            Prim::ToLower => made("alloc_str", of(0, "to_ascii_lowercase()")),
            Prim::ToUpper => made("alloc_str", of(0, "to_ascii_uppercase()")),
            Prim::Replace => made("alloc_str", call("ty_replace", self.atoms(xs, true))),
            Prim::Split => made("alloc_slice", call("ty_split", self.atoms(xs, true))),
            Prim::JoinWith => made("alloc_str", method("join")),
            Prim::IntToFloat => e(format!("{} as f64", a(0).at(POSTFIX)), OPEN),
            Prim::FloatToStr => made("alloc_str", call("ty_sexp_float", self.atoms(xs, true))),
            Prim::CharCode => call("ty_char_code", self.atoms(xs, true)),
            Prim::CharOf => new("ty_char_of"),
            Prim::Quote => new("ty_quote_in"),
            Prim::LocOf => match self.x.host.get(def(0)) {
                Some(h) => call("ty_of_host", vec![of(0, h.loc.as_ref().expect("checked by `problems`")).s]),
                None => of(0, "loc"),
            },
            // (Those of the host have no offsets)
            Prim::SameStart if self.x.host.has_loc() => call("ty_same_start", self.atoms(xs, true)),
            Prim::SameStart => e(format!("{} == {}", of(0, "start").s, of(1, "start").s), COMPARE),
            Prim::WithLoc if self.x.host.get(def(1)).is_some() => new(&format!("ty_at_{}", snake_case(&self.x.types().defs[def(1)].name))),
            Prim::WithLoc => new(&format!("ty_at_{}", snake_case(self.x.name(def(1))))),
            Prim::MapGet => of(0, &format!("get(&{})", a(1).at(UNARY))),
            Prim::MapSet => of(0, &format!("set(cx_.a, {}, {})", self.atom(&xs[1], true).s, self.atom(&xs[2], true).s)),
            Prim::MapRemove => of(0, &format!("remove(cx_.a, &{})", a(1).at(UNARY))),
        }
    }

    // ---------------- Patterns ----------------

    /// Whether the patterns only look at the constructors of the one value matched on: then the match
    /// is on its `kind`
    fn by_kind(&self, on: &[Atom], alts: &[&[Pat]]) -> bool {
        on.len() == 1 && alts.iter().any(|ps| matches!(ps[0], Pat::Ctor { .. })) && alts.iter().all(|ps| matches!(ps[0], Pat::Ctor { .. } | Pat::Any))
    }

    fn scrutinee(&self, a: &Atom, by_kind: bool) -> E {
        let x = self.atom(a, false);
        let host = a.var().and_then(|v| match self.x.types().get(self.ty(v)) {
            Type::Named(d) => self.x.host.get(*d).map(|h| (h, self.x.host.kind(*d))),
            _ => None,
        });
        match host {
            _ if !by_kind => x,
            // The constructors are those of the value itself
            Some((_, None)) => e(format!("*{}", x.at(UNARY)), UNARY),
            Some((h, Some(_))) => e(format!("{}.{}", x.at(POSTFIX), h.tag), POSTFIX),
            None => e(format!("{}.kind", x.at(POSTFIX)), POSTFIX),
        }
    }

    /// `by_kind`: for the `kind` of the value. `rests`: statements for the variables that the pattern
    /// cannot bind
    fn pat(&mut self, p: &Pat, by_kind: bool, rests: &mut Vec<String>) -> String {
        let x = self.x;
        let ignored = |p: &Pat| matches!(p, Pat::Any);
        match p {
            Pat::Any => "_".into(),
            Pat::Bind(v, p) if ignored(p) => self.names[v.index()].clone(),
            Pat::Bind(v, p) => {
                let p = self.pat(p, false, rests);
                format!("{} @ {}", self.names[v.index()], p)
            }
            Pat::Int(i64::MIN) => "i64::MIN".into(),
            Pat::Int(n) => n.to_string(),
            Pat::Str(s) => rs_str(s),
            Pat::Bool(b) => b.to_string(),
            Pat::Enum { ty, ctor } => x.ctor(*ty, *ctor),
            Pat::Ctor { ty, ctor, args } => {
                let name = x.ctor(*ty, *ctor);
                let def = &x.types().ctors(*ty)[*ctor];
                self.host_locs(*ty, &def.fields, args, rests);
                let kind = if args.is_empty() {
                    name
                } else if x.host.labeled(*ty, *ctor, def.labeled) {
                    format!("{} {}", name, self.fields(&x.p.names.types[*ty].ctors[*ctor].fields, args, rests))
                } else if args.iter().all(ignored) {
                    format!("{}(..)", name)
                } else {
                    format!("{}({})", name, self.pats(args, rests))
                };
                match x.host.get(*ty) {
                    _ if by_kind => kind,
                    Some(h) if x.host.kind(*ty).is_some() => format!("&{} {{ {}: {}, .. }}", x.name(*ty), h.tag, kind),
                    Some(_) => format!("&{}", kind),
                    None => format!("{}(&{} {{ kind: {}, .. }})", x.name(*ty), x.node(*ty), kind),
                }
            }
            Pat::Record { fields, .. } if fields.iter().all(ignored) => "_".into(),
            Pat::Record { ty, fields } => {
                self.host_locs(*ty, x.types().fields(*ty), fields, rests);
                let all = self.fields(&x.p.names.types[*ty].record.fields, fields, rests);
                match x.kind(*ty) {
                    // (With locales it has another field)
                    Kind::SyntaxError if !x.p.c.locales.is_empty() && !all.ends_with(".. }") => format!("ErrorValue {}, .. }}", all.trim_end_matches(" }")),
                    Kind::SyntaxError => format!("ErrorValue {}", all),
                    _ if x.host.get(*ty).is_some() => format!("&{} {}", x.name(*ty), all),
                    _ => format!("{}(&{} {})", x.name(*ty), x.inner(*ty), all),
                }
            }
            Pat::Tuple(ps) if ps.len() == 1 => format!("({},)", self.pats(ps, rests)),
            Pat::Tuple(ps) => format!("({})", self.pats(ps, rests)),
            Pat::List { items, rest: None } => format!("&[{}]", self.pats(items, rests)),
            Pat::List { items, rest: Some(r) } => {
                let items_ = self.pats(items, rests);
                match &**r {
                    Pat::Any => format!("&[{}, ..]", items_),
                    Pat::Bind(v, p) if ignored(p) => format!("&[{}, ref {} @ ..]", items_, self.names[v.index()]),
                    // Rust has no name for a rest that is taken apart
                    Pat::Bind(v, p) => {
                        self.lists += 1;
                        let all = format!("ty_l{}", self.lists);
                        rests.push(format!("let {} = &{}[{}..];", self.names[v.index()], all, items.len()));
                        let p = self.pat(p, false, rests);
                        let inner = p.strip_prefix("&[").expect("a list");
                        format!("{} @ &[{}{}{}", all, items_, if inner == "]" { "" } else { ", " }, inner)
                    }
                    p => unreachable!("the rest of a list is {:?}", p),
                }
            }
            Pat::None => "None".into(),
            Pat::Some(p) => format!("Some({})", self.pat(p, false, rests)),
        }
    }

    /// The variables of a pattern that are locations of the host become the parser's
    fn host_locs(&self, def: usize, fs: &[Field], ps: &[Pat], rests: &mut Vec<String>) {
        if self.x.host.get(def).is_none() {
            return;
        }
        for (_, p) in fs.iter().zip(ps).filter(|(f, _)| *self.x.types().get(f.ty) == Type::Loc) {
            if let Pat::Bind(v, _) = p {
                let n = &self.names[v.index()];
                rests.push(format!("let {} = ty_of_host({});", n, n));
            }
        }
    }

    fn pats(&mut self, ps: &[Pat], rests: &mut Vec<String>) -> String {
        ps.iter().map(|p| self.pat(p, false, rests)).collect::<Vec<_>>().join(", ")
    }

    /// The patterns for some of the fields
    fn fields(&mut self, names: &[String], ps: &[Pat], rests: &mut Vec<String>) -> String {
        let mut all = vec![];
        for (f, p) in names.iter().zip(ps).filter(|(_, p)| !matches!(p, Pat::Any)) {
            let p = self.pat(p, false, rests);
            all.push(if *f == p { p } else { format!("{}: {}", f, p) });
        }
        if all.len() < names.len() {
            all.push("..".into());
        }
        format!("{{ {} }}", all.join(", "))
    }
}

/// The lines of a guard before the `{` of an `if`
fn as_condition(mut lines: Vec<String>) -> E {
    if lines.len() == 1 {
        // (How tightly it binds is not known: negated, it needs the parentheses)
        return e(lines.remove(0), OR);
    }
    e(braces("", lines).join("\n"), OPEN)
}
