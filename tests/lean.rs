//! The model of Pact in Lean (`proofs/`) against polypact. The theorems there are about the model; that
//! the model does what polypact does is tested here, on the specs of the repository and on random ones:
//!
//! - what the checks say: types, structural recursion, missing values and unreachable arms of each `match`
//! - what functions, actions, guards and initial states come to on random values: the value with its
//!   locations and the bits of its floats, or the error and where; the reports in their order; the states
//!
//! - which arms the or-patterns of each `match` are expanded into
//!
//! polypact's side is the interpreter (`Interp::eval`), and the checks of elaboration.
//! `POLYPACT_SEEDS=20` runs more random programs (seeds 1 to 20).

mod common;
#[path = "lean/random.rs"]
mod random;

use common::{have, seeds, Run};
use polypact::ast::{self, ExprKind, Pat, PatKind, Spec};
use polypact::diag::Severity;
use polypact::elab::texpr::{Callee, TExpr, TExprKind, VarRef};
use polypact::elab::types::{Payload, Ty, TypeKind, TypeTable};
use polypact::elab::{exhaust, Checked};
use polypact::grammar::{Grammar, Variants};
use polypact::interp::{Interp, Json, Layout, Level, Loc, MapKey, Piece, Pos, Val};
use random::{Rng, TEXTS};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::OnceLock;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// Build `proofs/`, which checks the proofs, and return the program that runs the model.
fn model() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(ROOT).join("proofs");
        let r = Command::new("lake").arg("build").current_dir(&dir).run();
        let text = format!("{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        assert!(r.status.success(), "lake build failed:\n{}", text);
        // (a proof with `sorry` is a warning)
        assert!(!text.contains("warning:") && !text.contains("sorry"), "{}", text);
        // Lake prints what `Pact/Axioms.lean` says also when nothing changed
        let asked = std::fs::read_to_string(dir.join("Pact/Axioms.lean")).unwrap().lines().filter(|l| l.starts_with("#print axioms ")).count();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let answers: Vec<&str> = text.split("depends on axioms: [").skip(1).map(|t| t.split(']').next().unwrap()).collect();
        assert_eq!(answers.len() + text.matches("does not depend on any axioms").count(), asked, "{}", text);
        for axiom in answers.iter().flat_map(|a| a.split(", ")) {
            assert!(["propext", "Classical.choice", "Quot.sound"].contains(&axiom), "a theorem uses the axiom {}", axiom);
        }
        dir.join(".lake/build/bin/pact")
    })
}

// ---------------- Values ----------------

/// A value as text, the same as `valText` in `proofs/Link/Text.lean`
fn text(types: &TypeTable, v: &Val) -> String {
    let many = |tag: String, vs: &[Val]| vs.iter().fold(tag, |out, v| out + "," + &text(types, v)) + "]";
    match v {
        Val::Unit => "null".into(),
        Val::Bool(b) => b.to_string(),
        Val::Int(n) => n.to_string(),
        Val::Float(f) => format!("[\"f\",{}]", f.to_bits()),
        Val::Str(s) => Json::Str(s.to_string()).compact(),
        Val::Loc(l) => loc_text(l),
        Val::List(vs) => many("[\"l\"".into(), vs),
        Val::Option(None) => "[\"o\"]".into(),
        Val::Option(Some(x)) => many("[\"o\"".into(), std::slice::from_ref(x)),
        Val::Tuple(vs) => many("[\"t\"".into(), vs),
        Val::Ctor { ty, ctor, args, loc } => {
            let loc = if types.get(*ty).is_enum() { "null".into() } else { loc_text(loc) };
            many(format!("[\"c\",{},{},{}", ty.0, ctor, loc), args)
        }
        Val::Record { ty, fields } => many(format!("[\"r\",{}", ty.0), fields),
        Val::Map(m) => m.entries().iter().fold("[\"m\"".to_string(), |out, (k, v)| out + "," + &key_text(k) + "," + &text(types, v)) + "]",
        Val::Builder(_) => unreachable!("only on the parser's stack"),
    }
}

fn key_text(k: &MapKey) -> String {
    match k {
        MapKey::Int(n) => n.to_string(),
        MapKey::Str(s) => Json::Str(s.to_string()).compact(),
        MapKey::Bool(b) => b.to_string(),
        MapKey::Enum(t, c) => format!("[\"c\",{},{},null]", t.0, c),
    }
}

fn loc_text(l: &Loc) -> String {
    let (a, b) = (l.start, l.end);
    format!("[\"@\",{},{},{},{},{},{}]", a.line, a.col, a.offset, b.line, b.col, b.offset)
}

/// Random values of the types of a spec
struct Values<'a> {
    types: &'a TypeTable,
    /// How deep the smallest value of each declared type is
    height: Vec<usize>,
}

impl Values<'_> {
    fn new(types: &TypeTable) -> Values<'_> {
        let mut v = Values { types, height: vec![usize::MAX; types.decls.len()] };
        for _ in 0..=types.decls.len() {
            for i in 0..types.decls.len() {
                v.height[i] = (0..v.ctors(i).len()).map(|k| v.ctor_height(i, k)).min().unwrap_or(usize::MAX);
            }
        }
        v
    }

    /// The types of the arguments of each constructor. A record has one
    fn ctors(&self, i: usize) -> Vec<Vec<Ty>> {
        match &self.types.decls[i].kind {
            TypeKind::Variant(cs) => cs.iter().map(|c| c.payload.tys()).collect(),
            TypeKind::Record(fs) => vec![Payload::Record(fs.clone()).tys()],
            TypeKind::Pending => unreachable!(),
        }
    }

    fn ctor_height(&self, i: usize, k: usize) -> usize {
        self.ctors(i)[k].iter().map(|t| self.ty_height(t)).max().unwrap_or(0).saturating_add(1)
    }

    fn ty_height(&self, t: &Ty) -> usize {
        match t {
            Ty::Named(id) => self.height[id.0 as usize],
            Ty::Tuple(ts) => ts.iter().map(|t| self.ty_height(t)).max().unwrap_or(0),
            _ => 0,
        }
    }

    fn loc(rng: &mut Rng) -> Loc {
        let mut pos = || Pos { offset: rng.below(100), line: 1 + rng.below(9), col: 1 + rng.below(20) };
        Loc { start: pos(), end: pos() }
    }

    fn random(&self, t: &Ty, depth: usize, rng: &mut Rng) -> Val {
        let d = depth.saturating_sub(1);
        match t {
            Ty::Int => Val::Int(match rng.below(6) {
                0 => *rng.pick(&[i64::MAX, i64::MIN, -1, 63, 64, 233]),
                1 => (rng.0 ^ rng.0 << 32) as i64,
                _ => rng.below(5) as i64,
            }),
            Ty::Float => Val::Float(match rng.below(4) {
                0 => *rng.pick(&[0.0, -0.0, 0.1, f64::MAX, f64::MIN_POSITIVE, 5e-324, f64::INFINITY]),
                1 => f64::from_bits(rng.0 & 0x7FEF_FFFF_FFFF_FFFF),
                _ => rng.below(5) as f64 / 2.0,
            }),
            Ty::Bool => Val::Bool(rng.once(2)),
            Ty::String => Val::Str(Rc::from(*rng.pick(TEXTS))),
            Ty::Loc => Val::Loc(Self::loc(rng)),
            Ty::Unit | Ty::Var(_) => Val::Unit,
            Ty::List(t) => {
                let n = if depth == 0 { 0 } else { rng.below(4) };
                Val::List((0..n).map(|_| self.random(t, d, rng)).collect())
            }
            Ty::Option(t) => Val::Option((depth > 0 && !rng.once(3)).then(|| Rc::new(self.random(t, d, rng)))),
            Ty::Tuple(ts) => Val::Tuple(ts.iter().map(|t| self.random(t, d, rng)).collect()),
            Ty::Map(k, v) => {
                let n = if depth == 0 { 0 } else { rng.below(4) };
                Val::map((0..n).map(|_| (MapKey::of(&self.random(k, d, rng)), self.random(v, d, rng))).collect())
            }
            Ty::Named(id) => {
                let i = id.0 as usize;
                let ctors = self.ctors(i);
                let ks: Vec<usize> = (0..ctors.len()).filter(|&k| self.ctor_height(i, k) <= depth.max(self.height[i])).collect();
                let ctor = *rng.pick(&ks);
                let args: Rc<[Val]> = ctors[ctor].iter().map(|t| self.random(t, d, rng)).collect();
                if let TypeKind::Record(_) = self.types.decls[i].kind {
                    return Val::Record { ty: *id, fields: args };
                }
                // A field `loc: loc` is the constructor's location
                let own = match &self.types.ctor(*id, ctor).payload {
                    Payload::Record(fs) => fs.iter().position(|f| f.name == "loc" && f.ty == Ty::Loc),
                    _ => None,
                };
                let loc = match own.map(|j| &args[j]) {
                    Some(Val::Loc(l)) => *l,
                    _ => Self::loc(rng),
                };
                Val::Ctor { ty: *id, ctor, args, loc }
            }
            Ty::Error => unreachable!(),
        }
    }
}

// ---------------- Checks ----------------

/// The code of a spec by name, in the order of `proofs/Link/Read.lean`
fn code(c: &Checked) -> Vec<(String, &TExpr)> {
    let mut out: Vec<(String, &TExpr)> = c.funs.iter().map(|f| (f.name.clone(), &f.body)).collect();
    for h in &c.handlers {
        out.extend(h.clauses.iter().zip(&c.effects[h.effect].ops).map(|(cl, o)| (format!("{}.{}", h.name, o.name), &cl.body)));
    }
    for r in &c.rules {
        out.extend(r.alts.iter().enumerate().map(|(k, a)| (format!("{}/{}", r.name, k), &a.action)));
    }
    out.extend(c.guards.iter().enumerate().map(|(k, g)| (format!("guard {}", k), &g.expr)));
    out.extend(c.handlers.iter().map(|h| (format!("{} init", h.name), &h.init)));
    out
}

/// What the checks of a program say, as `checks` in `proofs/Main.lean`
struct Checks {
    lines: Vec<String>,
    structural: bool,
    /// The numbers of `match`es with a missing value (once each, though the alternatives of an
    /// or-pattern are arms with the same body), and with unreachable arms
    missing: usize,
    unreachable: usize,
}

fn checks(c: &Checked, errors: &[String]) -> Checks {
    let (mut matches, mut missing, mut unreachable) = (0, vec![], 0);
    let (mut bad, mut sites): (Vec<String>, Vec<String>) = (vec![], vec![]);
    for (name, e) in code(c) {
        let mut todo = vec![e];
        while let Some(e) = todo.pop() {
            let site = match &e.kind {
                TExprKind::Let(p, a, _) => Some((&a.ty, vec![p.clone()], vec![false])),
                TExprKind::Match(s, arms) => Some((&s.ty, arms.iter().map(|a| a.pat.clone()).collect(), arms.iter().map(|a| a.guard.is_some()).collect())),
                _ => None,
            };
            if let Some((ty, pats, guarded)) = site {
                matches += 1;
                let a = exhaust::analyze(&c.types, ty, &pats, &guarded);
                if a.missing.is_some() || !a.redundant.is_empty() {
                    if a.missing.is_some() && !missing.contains(&e.span) {
                        missing.push(e.span);
                    }
                    unreachable += !a.redundant.is_empty() as usize;
                    sites.push(format!("match in {}: missing {}, unreachable {:?}", name, a.missing.as_deref().unwrap_or("nothing"), a.redundant));
                }
                if a.missing.is_some() && bad.last() != Some(&name) {
                    bad.push(name.clone());
                }
            }
            let mut children = e.children();
            children.reverse();
            todo.extend(children);
        }
    }
    let structural = !errors.iter().any(|m| m.contains("structural"));
    let mut lines: Vec<String> = bad.iter().map(|n| format!("ill-typed: {}", n)).collect();
    lines.push((if structural { "structural" } else { "not structural" }).into());
    lines.push(format!("{} matches", matches));
    lines.extend(sites);
    Checks { lines, structural, missing: missing.len(), unreachable }
}

/// The functions that an expression calls
fn calls(e: &TExpr) -> Vec<usize> {
    let mut out: Vec<usize> = e.children().into_iter().flat_map(calls).collect();
    if let TExprKind::Call(Callee::Fun(f), _) = &e.kind {
        out.push(*f);
    }
    out
}

/// A pattern as it is written, in the form of the IR's patterns, with `{"k":"Or","alts":[...]}` for
/// alternatives. What polypact makes of the names and of fields that are left out is taken as given
fn written(types: &TypeTable, p: &Pat) -> String {
    let many = |ps: &[Pat]| format!("[{}]", ps.iter().map(|p| written(types, p)).collect::<Vec<_>>().join(","));
    let node = |name: &str, args: String| match (types.record_ctors.get(name), types.ctors.get(name)) {
        (Some(t), _) => format!("{{\"k\":\"Record\",\"type\":{},\"fields\":{}}}", t.0, args),
        (_, Some((t, k))) => format!("{{\"k\":\"Ctor\",\"type\":{},\"ctor\":{},\"args\":{}}}", t.0, k, args),
        _ => panic!("{}", name),
    };
    match &p.kind {
        PatKind::Wild => "\"Wild\"".into(),
        PatKind::Var(x) => format!("{{\"k\":\"Var\",\"name\":\"{}\"}}", x),
        PatKind::Int(n) => format!("{{\"k\":\"Int\",\"value\":{}}}", n),
        PatKind::Str(s) => format!("{{\"k\":\"Str\",\"value\":{}}}", Json::Str(s.clone()).compact()),
        PatKind::Bool(b) => format!("{{\"k\":\"Bool\",\"value\":{}}}", b),
        PatKind::Unit => "\"Unit\"".into(),
        PatKind::Or(ps) => format!("{{\"k\":\"Or\",\"alts\":{}}}", many(ps)),
        PatKind::As(x, p) => format!("{{\"k\":\"As\",\"name\":\"{}\",\"pat\":{}}}", x.node, written(types, p)),
        PatKind::Tuple(ps) => format!("{{\"k\":\"Tuple\",\"items\":{}}}", many(ps)),
        PatKind::Cons(h, t) => format!("{{\"k\":\"Cons\",\"head\":{},\"tail\":{}}}", written(types, h), written(types, t)),
        PatKind::List(ps) => ps.iter().rev().fold("\"Nil\"".into(), |t, h| format!("{{\"k\":\"Cons\",\"head\":{},\"tail\":{}}}", written(types, h), t)),
        PatKind::Ctor(c, ps) => match (c.node.as_str(), &ps[..]) {
            ("None", _) => "\"None\"".into(),
            ("Some", [p]) => format!("{{\"k\":\"Some\",\"value\":{}}}", written(types, p)),
            _ => node(&c.node, many(ps)),
        },
        PatKind::CtorRecord(c, ps, _) => {
            let name = c.node.as_str();
            let tys = match (types.record_ctors.get(name), types.ctors.get(name)) {
                (Some(t), _) => types.record_fields(*t).unwrap().iter().map(|f| f.name.clone()).collect::<Vec<_>>(),
                (_, Some(&(t, k))) => match &types.ctor(t, k).payload {
                    Payload::Record(fs) => fs.iter().map(|f| f.name.clone()).collect(),
                    p => p.tys().iter().map(|_| String::new()).collect(),
                },
                _ => panic!("{}", name),
            };
            let field = |f: &String| ps.iter().find(|p| p.0.node == *f).map_or("\"Wild\"".into(), |p| written(types, &p.1));
            node(name, format!("[{}]", tys.iter().map(field).collect::<Vec<_>>().join(",")))
        }
    }
}

/// For each `match` in the functions of a spec, its patterns as written and those of its arms
fn expansions(spec: &Spec, c: &Checked, out: &mut Vec<String>) {
    let mut matches = HashMap::new();
    let mut todo: Vec<&ast::Expr> = spec.decls.iter().filter_map(|d| if let ast::Decl::Fun(f) = d { Some(&f.body) } else { None }).collect();
    while let Some(e) = todo.pop() {
        if let ExprKind::Match(_, arms) = &e.kind {
            matches.insert(e.span, arms);
        }
        todo.extend(polypact::elab::expr::children(e));
    }
    let mut todo: Vec<&TExpr> = c.funs.iter().map(|f| &f.body).collect();
    while let Some(e) = todo.pop() {
        if let TExprKind::Match(_, arms) = &e.kind {
            // (once, though the alternatives of an outer arm share it)
            if let Some(source) = matches.remove(&e.span) {
                let source: Vec<String> = source.iter().map(|a| written(&c.types, &a.pat)).collect();
                let arms: Vec<String> = arms.iter().map(|a| polypact::ir::tree::pat(&polypact::ir::pat(&a.pat)).to_json().compact()).collect();
                out.push(format!("{{\"written\":[{}],\"arms\":[{}]}}", source.join(","), arms.join(",")));
            }
        }
        todo.extend(e.children());
    }
    assert!(matches.is_empty());
}

// ---------------- Requests ----------------

/// The types of the slots of an action or guard, of those that it uses
fn slot_types(e: &TExpr, out: &mut Vec<Ty>) {
    let mut set = |i: usize, t: Option<&Ty>| {
        if out.len() <= i {
            out.resize(i + 1, Ty::Unit);
        }
        if let Some(t) = t {
            out[i] = t.clone();
        }
    };
    match &e.kind {
        TExprKind::Var(VarRef::Slot(i)) => set(*i, Some(&e.ty)),
        TExprKind::Loc(Some(i)) => set(*i, None),
        _ => {}
    }
    e.children().into_iter().for_each(|x| slot_types(x, out));
}

/// The IR without the tables, which the model does not read
fn ir(c: &Checked, g: &Grammar, v: &Variants) -> String {
    let mut ir = polypact::ir::build(c, g, v);
    ir.tables.clear();
    ir.lexers.clear();
    polypact::ir::tree::to_tree(&ir).json(&Layout { indent: 0, ..Layout::default() })
}

/// Random calls of every piece of code of a spec: the requests and what the interpreter answers.
/// The levels, and what the extern functions do, are the same for all.
fn runs(it: &Interp, times: usize, rng: &mut Rng) -> (Vec<String>, Vec<String>) {
    let c = it.checked();
    let values = Values::new(&c.types);
    let mut levels = vec![];
    for d in &c.diagnostics {
        let l = *rng.pick(&[None, None, Some(Level::None), Some(Level::Warning), Some(Level::Error)]);
        if let Some(l) = l {
            it.set_level(&d.kebab(), l).unwrap();
        }
        levels.push(l.map_or("null".to_string(), |l| format!("\"{}\"", l)));
    }
    let werror = rng.once(3);
    if werror {
        it.promote_warnings();
    }
    let mut externs = vec![];
    for x in &c.externs {
        // One of these outcomes, by the text of the arguments
        let outcomes: Vec<Result<Val, String>> =
            (0..4).map(|k| if k == 3 { Err(rng.pick(TEXTS).to_string()) } else { Ok(values.random(&x.ret, 2, rng)) }).collect();
        let show = |o: &Result<Val, String>| match o {
            Ok(v) => format!("[{}]", text(&c.types, v)),
            Err(m) => Json::Str(m.clone()).compact(),
        };
        externs.push(format!("[{}]", outcomes.iter().map(show).collect::<Vec<_>>().join(",")));
        let types = Rc::new(polypact::elab::types::TypeTable { decls: c.types.decls.clone(), ..Default::default() });
        it.set_extern(&x.name, Box::new(move |args| {
            let sum: usize = args.iter().flat_map(|a| text(&types, a).into_bytes()).map(usize::from).sum();
            outcomes[sum % outcomes.len()].clone()
        }));
    }
    let mut what: Vec<(Piece, String, Vec<Ty>)> = vec![];
    for (i, f) in c.funs.iter().enumerate() {
        what.push((Piece::Function(i), format!("{{\"k\":\"Function\",\"id\":{}}}", i), f.params.iter().map(|p| p.1.clone()).collect()));
    }
    let slots = |e: &TExpr| {
        let mut ts = vec![];
        slot_types(e, &mut ts);
        ts
    };
    for (rule, r) in c.rules.iter().enumerate() {
        for (alt, a) in r.alts.iter().enumerate() {
            what.push((Piece::Action { rule, alt }, format!("{{\"k\":\"Action\",\"rule\":{},\"alt\":{}}}", rule, alt), slots(&a.action)));
        }
    }
    for (i, g) in c.guards.iter().enumerate() {
        what.push((Piece::Guard(i), format!("{{\"k\":\"Guard\",\"id\":{}}}", i), slots(&g.expr)));
    }
    for i in 0..c.handlers.len() {
        what.push((Piece::Initial(i), format!("{{\"k\":\"Initial\",\"id\":{}}}", i), vec![]));
    }
    let (mut asked, mut answers) = (vec![], vec![]);
    for (code, name, tys) in &what {
        for k in 0..if tys.is_empty() { 1 } else { times } {
            let args: Vec<Val> = tys.iter().map(|t| values.random(t, 1 + k % 4, rng)).collect();
            let here = Values::loc(rng);
            // (`$loc` in a guard is the token's location)
            let guard = matches!(code, Piece::Guard(_));
            let locs: Vec<Loc> = tys.iter().map(|_| if guard { here } else { Values::loc(rng) }).collect();
            let states: Vec<Val> = c.handlers.iter().map(|h| values.random(&h.ty, 2, rng)).collect();
            let show = |vs: &[Val]| vs.iter().map(|v| text(&c.types, v)).collect::<Vec<_>>().join(",");
            asked.push(format!(
                "{{\"code\":{},\"args\":[{}],\"locs\":[{}],\"here\":{},\"states\":[{}],\"levels\":[{}],\"werror\":{},\"externs\":[{}]}}",
                name,
                show(&args),
                locs.iter().map(loc_text).collect::<Vec<_>>().join(","),
                loc_text(&here),
                show(&states),
                levels.join(","),
                werror,
                externs.join(","),
            ));
            let r = it.eval(*code, &args, &locs, here, states);
            let quote = |s: &str| Json::Str(s.to_string()).compact();
            let mut out = match &r.value {
                Ok(v) => format!("ok {} states {}", text(&c.types, v), show(&r.states)),
                Err(e) => format!("error {} {}", loc_text(&e.loc), quote(&e.message)),
            };
            for r in &r.reports {
                let d = r.diagnostic.clone().map(Rc::new);
                out += &format!(" report {} {} {} {}", r.level, text(&c.types, &Val::Option(d)), quote(&r.message), loc_text(&r.loc));
            }
            answers.push(out);
        }
    }
    (asked, answers)
}

/// The model's answers to requests, each a line of JSON
fn ask(requests: &[String]) -> Vec<Vec<String>> {
    let mut p = Command::new(model()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = p.stdin.take().unwrap();
    std::thread::scope(|s| {
        s.spawn(move || requests.iter().for_each(|r| writeln!(input, "{}", r).unwrap()));
        let mut lines = BufReader::new(p.stdout.take().unwrap()).lines().map(|l| l.unwrap());
        let out = requests.iter().map(|_| lines.by_ref().take_while(|l| !l.is_empty()).collect()).collect();
        assert!(p.wait().unwrap().success());
        out
    })
}

/// A comparison to make: the spec's name and text, the request, and polypact's answers
struct Case {
    name: String,
    src: String,
    request: String,
    asked: Vec<String>,
    want: Vec<String>,
}

type Built = (Checked, Grammar, Variants);

/// Compare; the errors show the first difference of each case.
fn compare(cases: Vec<Case>) {
    let requests: Vec<String> = cases.iter().map(|c| c.request.clone()).collect();
    let mut failures = vec![];
    for (c, got) in cases.iter().zip(ask(&requests)) {
        if c.want == got {
            continue;
        }
        let i = (0..).find(|&i| c.want.get(i) != got.get(i)).unwrap();
        let none = "(nothing)".to_string();
        let run = (i + c.asked.len()).checked_sub(c.want.len()).map_or("the checks", |k| &c.asked[k]);
        failures.push(format!("{}\n{}\nrequest: {}\npolypact: {}\n  model: {}", c.name, c.src, run, c.want.get(i).unwrap_or(&none), got.get(i).unwrap_or(&none)));
    }
    assert!(failures.is_empty(), "{} of {} specs differ:\n\n{}", failures.len(), cases.len(), failures.iter().take(3).cloned().collect::<Vec<_>>().join("\n\n"));
}

/// The case of a spec, with `times` random calls of each piece of its code unless it has errors
fn case(name: &str, src: &str, (c, g, v): Built, errors: &[String], times: usize, rng: &mut Rng) -> (Case, Checks) {
    let ir = ir(&c, &g, &v);
    let k = checks(&c, errors);
    let mut want = k.lines.clone();
    let mut asked = vec![];
    if errors.is_empty() {
        let (requests, answers) = runs(&Interp::new(c, g, v), times, rng);
        asked = requests;
        want.extend(answers);
    }
    let request = format!("{{\"ir\":{},\"runs\":[{}]}}", ir, asked.join(","));
    (Case { name: name.into(), src: src.into(), request, asked, want }, k)
}

fn on_big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(512 << 20).spawn(f).unwrap().join().unwrap_or_else(|e| std::panic::resume_unwind(e));
}

/// A spec without its locales, if it has no errors. (The model has messages in one language)
fn without_locales(name: &str, src: &str) -> Option<Built> {
    let mut diags = polypact::diag::Diagnostics::new();
    let (_, spec) = polypact::imports::load(name, src, &polypact::imports::Disk::new(name, None), &mut diags);
    let mut spec = spec?;
    spec.decls.retain(|d| !matches!(d, polypact::ast::Decl::Locale(_)));
    let c = polypact::elab::elaborate(&spec, &mut diags);
    if diags.has_errors() {
        return None;
    }
    let g = polypact::grammar::build(&c);
    let v = polypact::grammar::variants(&c, &g).ok()?;
    Some((c, g, v))
}

// ---------------- Tests ----------------

/// Every spec of the repository that polypact accepts
#[test]
fn specs() {
    if !have("lean") {
        return;
    }
    let paths = common::specs(&["examples/calc", "examples/c", "examples/cpp17", "tests/cross", "tests/python", "tests/ui", "tests/ocaml", "tests/c", "tests/ts", "tests/fmt", "tests/run", "docs/tutorial", "docs/reference"]);
    // (the two large ones take seconds each)
    std::thread::scope(|s| {
        for part in 0..2 {
            let paths: Vec<PathBuf> = paths.iter().skip(part).step_by(2).cloned().collect();
            std::thread::Builder::new()
                .stack_size(512 << 20)
                .spawn_scoped(s, move || {
                    let mut cases = vec![];
                    for p in &paths {
                        let name = p.strip_prefix(ROOT).unwrap().display().to_string();
                        let src = std::fs::read_to_string(p).unwrap();
                        let Some((c, g, v)) = without_locales(&name, &src) else { continue };
                        cases.push(case(&name, "", (c, g, v), &[], 12, &mut Rng(1)).0);
                    }
                    assert!(cases.len() >= 20, "{}", cases.len());
                    compare(cases);
                })
                .unwrap();
        }
    });
}

/// Random programs, those that polypact rejects for a missing arm or their recursion included
#[test]
fn random_programs() {
    if !have("lean") {
        return;
    }
    on_big_stack(|| {
        let mut n = [0; 9];
        for seed in seeds() {
            let mut rng = Rng(seed);
            let (mut cases, mut arms) = (vec![], vec![]);
            for i in 0..300 {
                let src = random::spec(&mut rng);
                let mut diags = polypact::diag::Diagnostics::new();
                let file = polypact::span::SourceFile::new("t", &src);
                let spec = polypact::parser::parse(polypact::lexer::lex(&file.src, &mut diags), &mut diags);
                let spec = spec.filter(|_| !diags.has_errors());
                let c = spec.as_ref().map(|s| polypact::elab::elaborate(s, &mut diags));
                let errors: Vec<String> = diags.items.iter().filter(|d| d.severity == Severity::Error).map(|d| d.message.clone()).collect();
                let other = errors.iter().find(|m| *m != "this `match` is not exhaustive" && !m.contains("not structural"));
                assert!(other.is_none(), "{}: {}\n{}", i, other.unwrap(), src);
                let c = c.unwrap();
                expansions(&spec.unwrap(), &c, &mut arms);
                // (some function calls itself, or one after it, which has to call it or another before)
                let recursive = c.funs.iter().enumerate().any(|(i, f)| calls(&f.body).iter().any(|&g| g >= i));
                let g = polypact::grammar::build(&c);
                let v = polypact::grammar::variants(&c, &g).unwrap_or_else(|_| panic!("{}", src));
                let warned = diags.items.iter().any(|d| d.message.ends_with("is unreachable"));
                let (case, k) = case(&format!("seed {}, program {}", seed, i), &src, (c, g, v), &errors, 10, &mut rng);
                // The checks of elaboration, which decide, found the same as this test
                assert_eq!(errors.iter().filter(|m| m.contains("exhaustive")).count(), k.missing, "{}", src);
                assert!(warned == (k.unreachable > 0) || !errors.is_empty(), "{}", src);
                for (m, yes) in [errors.is_empty(), !k.structural, k.missing > 0, k.unreachable > 0].iter().enumerate() {
                    n[m] += *yes as usize;
                }
                n[7] += (errors.is_empty() && recursive) as usize;
                n[4] += case.want.iter().filter(|l| l.starts_with("ok ")).count();
                n[5] += case.want.iter().filter(|l| l.starts_with("error ")).count();
                n[6] += case.want.iter().filter(|l| l.contains(" report ")).count();
                cases.push(case);
            }
            compare(cases);
            for (m, answer) in arms.iter().zip(&ask(&[format!("{{\"expand\":[{}]}}", arms.join(","))])[0]) {
                assert!(answer.ends_with(" arms"), "{}\n{}", m, answer);
            }
            n[8] += arms.iter().filter(|m| m.contains("\"Or\"")).count();
        }
        println!("programs: {} accepted ({} of them with recursion), {} not structural, {} with a missing arm, {} with an unreachable one; runs: {} values, {} errors, {} with reports; {} matches with or-patterns", n[0], n[7], n[1], n[2], n[3], n[4], n[5], n[6], n[8]);
        assert!(n[0] > 100 && n[1] > 20 && n[2] > 20 && n[3] > 100 && n[4] > 5000 && n[5] > 2000 && n[6] > 200 && n[7] > 50 && n[8] > 500, "{:?}", n);
    });
}

/// Numbers in decimal and in base 16 near the middle between two floats, near the ends of the range and at random
#[test]
fn floats() {
    if !have("lean") {
        return;
    }
    let src = "grammar T\ntoken X\nstart s\nfn f(s: string) -> float = parse_float(s)\nfn g(s: string) -> float = parse_float(s, base: 16)\nfn h(s: string) -> string = float_to_string(parse_float(s))\nfn k(s: string) -> string = float_to_string(parse_float(s, base: 16))\nrule s = | X -> f(\"1\")\n";
    let out = polypact::check("t", src);
    let (c, (g, v)) = (out.checked.unwrap(), out.grammar.unwrap());
    let ir = ir(&c, &g, &v);
    let it = Interp::new(c, g, v);
    let rng = &mut Rng(5);
    let mut texts = vec![];
    for i in 0..4000 {
        let bits = (rng.below(1 << 30) as u128) << 30 | rng.below(1 << 30) as u128;
        // An odd number of 54 bits is in the middle between two floats, also times a power of two
        let odd = (bits | 1 << 53 | 1) & ((1 << 54) - 1);
        let k = rng.below(31) as u32;
        let near = ["", "0000000000000000000000000001", ".0", "0"][i % 4];
        // In base 16: next to the middle too, also of the small ones that have fewer bits
        let shift = rng.below(4) as i32;
        let hex = format!("{:x}{}p{}", odd << shift, ["", ".0", ".00000000000000000000001", ".8"][rng.below(4)], if i % 3 == 0 { -1080 - rng.below(55) as i32 } else { rng.below(2100) as i32 - 1080 });
        texts.push((if i % 4 == 0 { 3 } else { 1 }, hex));
        texts.push((if i % 3 == 0 { 2 } else { 0 }, match i % 8 {
            0..=2 => format!("{}{}", odd << k, if i % 4 == 0 { "" } else { ".00000000000000000000000001" }),
            3..=5 => format!("{}{}e-{}", odd * 5u128.pow(k), near, k as usize + if near.starts_with('.') { 0 } else { near.len() }),
            6 => format!("{}.{}e{}", rng.below(10), bits, 300 + rng.below(12)),
            _ => format!("{}.{}e-{}", rng.below(10), bits, 300 + rng.below(30)),
        }));
    }
    let none = loc_text(&polypact::interp::NO_LOC);
    let asked: Vec<String> = texts
        .iter()
        .map(|(f, t)| format!("{{\"code\":{{\"k\":\"Function\",\"id\":{}}},\"args\":[\"{}\"],\"locs\":[],\"here\":{},\"states\":[],\"levels\":[],\"werror\":false,\"externs\":[]}}", f, t, none))
        .collect();
    let value = |(f, t): &(usize, String)| match it.eval(Piece::Function(*f), &[Val::Str(Rc::from(t.as_str()))], &[], polypact::interp::NO_LOC, vec![]).value {
        Ok(Val::Float(f)) => format!("ok [\"f\",{}] states ", f.to_bits()),
        Ok(Val::Str(s)) => format!("ok \"{}\" states ", s),
        _ => panic!("{}", t),
    };
    let want: Vec<String> = ["structural", "0 matches"].map(String::from).into_iter().chain(texts.iter().map(value)).collect();
    compare(vec![Case { name: "floats".into(), src: String::new(), request: format!("{{\"ir\":{},\"runs\":[{}]}}", ir, asked.join(",")), asked, want }]);
}

/// `pact <file>` on the output of `polypact ir --json`
#[test]
fn command_line() {
    if !have("lean") {
        return;
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lean");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("calc.json");
    let r = Command::new(env!("CARGO_BIN_EXE_polypact")).args(["ir", "--json", "examples/calc/calc.polypact", "-o"]).arg(&file).current_dir(ROOT).run();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(model()).arg(&file).run();
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(r.status.success() && out.starts_with("structural\n"), "{}{}", out, String::from_utf8_lossy(&r.stderr));
}
