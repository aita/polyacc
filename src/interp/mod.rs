//! `polypact run`: parse input with a spec without generating code.
//!
//! The parsing machinery is the Rust backend's runtime itself (`rt`), so lexing, LR parsing,
//! error recovery, repairs, GLR and error messages behave exactly like the generated parsers.
//! Only the actions differ: `machine` runs the lowered actions (`ir::code`) over dynamic values
//! (`Val`). `to_sexp` prints values in the canonical form of
//! the generated parsers' `to_sexp`, so the outputs can be compared with theirs.

mod cst;
pub mod json;
#[cfg(test)]
mod lex_tests;
mod machine;
mod map;
#[cfg(test)]
mod oracle;
#[cfg(test)]
mod oracle_tests;
mod rt;

pub use json::{Json, Layout};

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use crate::elab::types::{Builtin, Payload, TypeId, TypeKind};
use crate::elab::{Checked, Convert, TestExpectInfo};
use crate::grammar::{Grammar, Variants};
use crate::ir::code::{Code, ParamSource, ProdAction};

pub use rt::{ActionError, Checkpoint, Level, Loc, Pos, SyntaxError, Token, Value, NO_LOC};

/// A diagnostic of a `#[check]` function and the level it is reported at
pub type Report = rt::Report<Val>;

/// The runtime's level of a declared one
fn rt_level(l: crate::elab::Level) -> Level {
    match l {
        crate::elab::Level::None => Level::None,
        crate::elab::Level::Warning => Level::Warning,
        crate::elab::Level::Error => Level::Error,
    }
}

/// The elements of a list value: a suffix of a shared array, so that the tail of `[x, ..rest]`
/// costs no copy. The array may have room at its front, which `[x, ..rest]` fills in place when
/// `rest` is the longest list in it.
#[derive(Clone)]
pub struct Items {
    buf: Rc<Buf>,
    off: usize,
}

struct Buf {
    /// The first slot in use. Every `Items` of this buffer starts at it or after it
    first: Cell<usize>,
    slots: Box<[UnsafeCell<Val>]>,
}

impl Items {
    /// The elements after the first k (k at most the length)
    fn skip(&self, k: usize) -> Items {
        assert!(k <= self.len());
        Items { buf: self.buf.clone(), off: self.off + k }
    }

    /// `[x, ..self]`, in amortized constant time when lists grow one element at a time
    fn prepend(&self, x: Val) -> Items {
        if self.off > 0 && self.off == self.buf.first.get() {
            let off = self.off - 1;
            self.buf.first.set(off);
            // SAFETY: the slot was not in use, so no `Items` covers it and no reference to it exists
            let old = unsafe { std::mem::replace(&mut *self.buf.slots[off].get(), x) };
            debug_assert!(matches!(old, Val::Unit));
            return Items { buf: self.buf.clone(), off };
        }
        // Room for as many again, but none for a list that may stay short
        let room = if self.len() < 4 { 0 } else { self.len() };
        let slots = std::iter::repeat_n(Val::Unit, room).chain(std::iter::once(x)).chain(self.iter().cloned());
        Items { buf: Rc::new(Buf { first: Cell::new(room), slots: slots.map(UnsafeCell::new).collect() }), off: room }
    }
}

impl std::ops::Deref for Items {
    type Target = [Val];
    fn deref(&self) -> &[Val] {
        let used = &self.buf.slots[self.off..];
        // SAFETY: `UnsafeCell<Val>` has the layout of `Val`, and a slot in use is never written again
        unsafe { std::slice::from_raw_parts(used.as_ptr().cast::<Val>(), used.len()) }
    }
}

impl std::fmt::Debug for Items {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl From<Vec<Val>> for Items {
    fn from(v: Vec<Val>) -> Items {
        v.into_iter().collect()
    }
}

impl FromIterator<Val> for Items {
    fn from_iter<I: IntoIterator<Item = Val>>(it: I) -> Items {
        Items { buf: Rc::new(Buf { first: Cell::new(0), slots: it.into_iter().map(UnsafeCell::new).collect() }), off: 0 }
    }
}

/// A value computed by an action.
#[derive(Clone, Debug)]
pub enum Val {
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Rc<str>),
    Loc(Loc),
    List(Items),
    Option(Option<Rc<Val>>),
    Tuple(Rc<[Val]>),
    /// A constructor of a variant type, with the location of the action that built it
    Ctor { ty: TypeId, ctor: usize, args: Rc<[Val]>, loc: Loc },
    /// A record, `SyntaxError` included; fields in declaration order
    Record { ty: TypeId, fields: Rc<[Val]> },
    /// A list under construction by `list(...)` and the like: a reversed linked list
    Builder(Option<Rc<(Val, Val)>>),
    /// `Map<K, V>`, with the runtime's persistent map
    Map(map::Map<MapKey, Val>),
}

/// A key of a `Map`: an int, string, bool or enum value. Ordered as the targets order keys (an
/// enum in declaration order).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MapKey {
    Int(i64),
    Str(Rc<str>),
    Bool(bool),
    Enum(TypeId, usize),
}

impl MapKey {
    /// The key that a value is; panics if no `Map` has it as a key
    pub fn of(v: &Val) -> MapKey {
        match v {
            Val::Int(n) => MapKey::Int(*n),
            Val::Str(s) => MapKey::Str(s.clone()),
            Val::Bool(b) => MapKey::Bool(*b),
            Val::Ctor { ty, ctor, .. } => MapKey::Enum(*ty, *ctor),
            _ => unreachable!("not a map key: {:?}", v),
        }
    }

    fn val(&self) -> Val {
        match self {
            MapKey::Int(n) => Val::Int(*n),
            MapKey::Str(s) => Val::Str(s.clone()),
            MapKey::Bool(b) => Val::Bool(*b),
            MapKey::Enum(ty, ctor) => Val::Ctor { ty: *ty, ctor: *ctor, args: Rc::from(Vec::new()), loc: NO_LOC },
        }
    }
}

impl Val {
    fn str(s: &str) -> Val {
        Val::Str(Rc::from(s))
    }

    /// The map with these entries, the last one of a key given twice
    pub fn map(entries: Vec<(MapKey, Val)>) -> Val {
        Val::Map(entries.into_iter().fold(map::Map::new(), |m, (k, v)| m.set(k, v)))
    }

    /// Structural equality, as `==` in actions: locations of constructors are not compared.
    pub fn equals(&self, other: &Val) -> bool {
        self.same(other, true)
    }

    /// The same, without the locations that are values (`loc` fields), as a `test` compares.
    pub fn equals_but_locs(&self, other: &Val) -> bool {
        self.same(other, false)
    }

    fn same(&self, other: &Val, locs: bool) -> bool {
        let all = |a: &[Val], b: &[Val]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y, locs));
        match (self, other) {
            (Val::Unit, Val::Unit) => true,
            (Val::Bool(a), Val::Bool(b)) => a == b,
            (Val::Int(a), Val::Int(b)) => a == b,
            (Val::Float(a), Val::Float(b)) => a == b,
            (Val::Str(a), Val::Str(b)) => a == b,
            (Val::Loc(a), Val::Loc(b)) => !locs || a == b,
            (Val::List(a), Val::List(b)) => all(a, b),
            (Val::Tuple(a), Val::Tuple(b)) => all(a, b),
            (Val::Option(a), Val::Option(b)) => match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => a.same(b, locs),
                _ => false,
            },
            (Val::Ctor { ty: t1, ctor: c1, args: a1, .. }, Val::Ctor { ty: t2, ctor: c2, args: a2, .. }) => t1 == t2 && c1 == c2 && all(a1, a2),
            (Val::Record { ty: t1, fields: f1 }, Val::Record { ty: t2, fields: f2 }) => t1 == t2 && all(f1, f2),
            (Val::Map(a), Val::Map(b)) => {
                let (a, b) = (a.entries(), b.entries());
                a.len() == b.len() && a.iter().zip(&b).all(|((k1, v1), (k2, v2))| k1 == k2 && v1.same(v2, locs))
            }
            _ => false,
        }
    }
}

/// An extern function implemented by the host: the interpreter cannot run the target languages' code.
pub type ExternFn = Box<dyn Fn(&[Val]) -> Result<Val, String>>;

/// The checked spec, shared by the action closures.
struct Model {
    c: Checked,
    g: Grammar,
    /// The lowered actions, and their functions as the machine runs them
    code: Code,
    procs: Vec<machine::Proc>,
    /// The action of each alternative of each rule by itself, for `Interp::eval`
    alternatives: std::cell::OnceCell<Vec<Vec<machine::Proc>>>,
    /// Evaluate the checked actions instead
    #[cfg(test)]
    oracle: Cell<bool>,
    /// Run the code as this policy of `crate::emit::nest` prints it
    #[cfg(test)]
    nested: Cell<Option<&'static crate::emit::NestPolicy>>,
    /// An int has 63 bits, as in OCaml
    #[cfg(test)]
    int63: Cell<bool>,
    externs: RefCell<HashMap<String, ExternFn>>,
    /// `layout::conversions`, by code
    conversions: Vec<Option<Convert>>,
    /// Field names of `SyntaxError`, in declaration order
    error_fields: Vec<String>,
    /// While tracing, the values of `trace(e)`, written between the steps; else they go to stderr
    log: RefCell<Option<Vec<String>>>,
    /// The guards evaluated in the last step of `trace`: hidden terminals, and whether they held
    tried: RefCell<Vec<(usize, bool)>>,
    /// Values carry their concrete syntax trees (`keep_trees`)
    trees: std::cell::Cell<bool>,
    /// The tree of the last parse
    tree: RefCell<Option<Rc<cst::Tree>>>,
    /// The first extern a run called that `polypact run` has no implementation of
    missing_extern: RefCell<Option<String>>,
    /// The level each diagnostic (by constructor of `Diagnostic`) is overridden to (`-W`)
    levels: RefCell<Vec<Option<Level>>>,
    /// Warning-level reports are made errors (`--werror`)
    werror: std::cell::Cell<bool>,
    /// The reports of the check function running
    reports: RefCell<Vec<Report>>,
    /// The current states of the handlers, a `Vec<Val>` in the order of their declarations
    states: Rc<RefCell<Value>>,
}

type Res<T> = Result<T, ActionError>;

impl Model {
    /// The error or report of a message that the spec makes. With locales it is in the form of
    /// `elab::locale`.
    fn failure(&self, message: &str, loc: Loc) -> ActionError {
        if self.c.locales.is_empty() { rt::error(message, loc) } else { rt::error_of(message, loc) }
    }

    /// A value on the runtime's stack: one built here, a token's (`()` or converted here) or `error`'s.
    fn val(&self, v: &Value) -> Val {
        if let Some(x) = v.downcast_ref::<Val>() {
            return x.clone();
        }
        if let Some(n) = v.downcast_ref::<cst::Node>() {
            return n.0.clone();
        }
        if v.downcast_ref::<()>().is_some() {
            return Val::Unit;
        }
        if let Some(e) = v.downcast_ref::<SyntaxError>() {
            return self.error_val(e);
        }
        panic!("polypact run: unexpected value on the stack")
    }

    fn error_val(&self, e: &SyntaxError) -> Val {
        let fields: Vec<Val> = self
            .error_fields
            .iter()
            .map(|f| match f.as_str() {
                "loc" => Val::Loc(e.loc),
                "message" => Val::str(&e.message),
                "expected" => Val::List(e.expected.iter().map(|x| Val::str(x)).collect()),
                "found" => Val::str(&e.found),
                _ => Val::Unit,
            })
            .collect();
        Val::Record { ty: self.c.syntax_error_type, fields: Rc::from(fields) }
    }

    fn production(&self, p: usize, v: &[Value], l: &[Loc], loc: Loc) -> Res<Val> {
        #[cfg(test)]
        if self.oracle.get() {
            return self.oracle_production(p, v, l, loc);
        }
        Ok(match self.code.actions[p] {
            ProdAction::Accept => Val::Unit,
            ProdAction::Pick(j) => self.val(&v[j]),
            ProdAction::BuilderNil => Val::Builder(None),
            ProdAction::BuilderOne => Val::Builder(Some(Rc::new((self.val(&v[0]), Val::Builder(None))))),
            ProdAction::BuilderPush { list, elem } => Val::Builder(Some(Rc::new((self.val(&v[elem]), self.val(&v[list]))))),
            ProdAction::Freeze => {
                let mut items = Vec::new();
                let mut b = self.val(&v[0]);
                while let Val::Builder(Some(node)) = b {
                    items.push(node.0.clone());
                    b = node.1.clone();
                }
                items.reverse();
                Val::List(Items::from(items))
            }
            ProdAction::Run(f) => {
                let proc = &self.procs[f.index()];
                self.run(proc, self.rhs(proc, v), loc, l)?
            }
        })
    }

    /// The arguments of an action or guard, from the values of the right-hand side
    fn rhs<'a>(&'a self, proc: &'a machine::Proc, v: &'a [Value]) -> impl Iterator<Item = Val> + 'a {
        proc.params().iter().map(|p| match p.source {
            ParamSource::Rhs(j) => self.val(&v[j]),
            _ => unreachable!("a parameter of an action is a symbol"),
        })
    }

    /// The guard of hidden terminal `t`, on the token's value and location
    fn guard(&self, t: usize, v: &Value, loc: Loc) -> Res<bool> {
        let (_, k) = self.g.terminals[t].guarded.expect("a hidden terminal");
        #[cfg(test)]
        if self.oracle.get() {
            return self.oracle_guard(k, v, loc);
        }
        let proc = &self.procs[self.code.guards[k].index()];
        Ok(matches!(self.run(proc, self.rhs(proc, std::slice::from_ref(v)), loc, &[])?, Val::Bool(true)))
    }

    /// The value that expression `k` of a token gives its text
    fn token_value(&self, k: usize, text: &str, loc: Loc) -> Res<Val> {
        #[cfg(test)]
        if self.oracle.get() {
            return self.oracle_token(k, text, loc);
        }
        self.run(&self.procs[self.code.tokens[k].index()], [Val::str(text)], loc, &[])
    }

    /// The value of the spec's function `f` (a `#[check]` function) on `v`
    fn check(&self, f: usize, v: &Val) -> Res<Val> {
        #[cfg(test)]
        if self.oracle.get() {
            return self.oracle_check(f, v);
        }
        self.run(&self.procs[f], [v.clone()], NO_LOC, &[])
    }

    /// The initial state of handler `h`
    fn init(&self, h: usize) -> Res<Val> {
        #[cfg(test)]
        if self.oracle.get() {
            return self.oracle_closed(&self.c.handlers[h].init);
        }
        self.run(&self.procs[self.code.handlers[h].init.index()], [], NO_LOC, &[])
    }

    fn alternatives(&self) -> &[Vec<machine::Proc>] {
        self.alternatives.get_or_init(|| {
            let mut code = self.code.clone();
            let ids = crate::lower::add_alternatives(&self.c, &mut code);
            ids.iter().map(|fs| fs.iter().map(|&f| machine::Proc::new(code.fun(f))).collect()).collect()
        })
    }

    /// The level a report has with the overrides; none: it is not kept
    fn report_level(&self, declared: crate::elab::Level, diagnostic: &Option<Val>) -> Level {
        let over = match diagnostic {
            Some(Val::Ctor { ctor, .. }) => self.levels.borrow()[*ctor],
            _ => None,
        };
        match over.unwrap_or(rt_level(declared)) {
            Level::Warning if self.werror.get() => Level::Error,
            l => l,
        }
    }

    /// `trace(e)`: print the value with the location
    fn trace_value(&self, v: &Val, loc: Loc) {
        let mut s = String::new();
        self.sexp(v, &mut s);
        let line = format!("{}: {}", loc, s);
        match self.log.borrow_mut().as_mut() {
            Some(log) => log.push(line),
            None => crate::report!("trace {}", line),
        }
    }

    /// The current state of handler `h`
    fn current(&self, h: usize) -> Val {
        self.states.borrow().downcast_ref::<Vec<Val>>().expect("the states of the handlers")[h].clone()
    }

    fn set_current(&self, h: usize, v: Val) {
        // The parser keeps the old states with the values on its stack
        let mut states = self.states();
        states[h] = v;
        *self.states.borrow_mut() = rt::value(states);
    }

    fn states(&self) -> Vec<Val> {
        self.states.borrow().downcast_ref::<Vec<Val>>().expect("the states of the handlers").clone()
    }

    fn call_extern(&self, i: usize, a: &[Val], loc: Loc) -> Res<Val> {
        let name = &self.c.externs[i].name;
        match self.externs.borrow().get(name) {
            Some(f) => f(a).map_err(|m| rt::error(&m, loc)),
            None => {
                self.missing_extern.borrow_mut().get_or_insert_with(|| name.clone());
                Err(rt::error(&format!("extern `{}` is not available in `polypact run`", name), loc))
            }
        }
    }

    /// A token's value, from its text
    fn convert(&self, kind: usize, text: &str, loc: Loc) -> Option<Res<Value>> {
        let v = match self.conversions.get(kind)?.as_ref()? {
            Convert::Identity => Ok(Val::str(text)),
            Convert::Builtin(Builtin::IntOfString) => rt::int_of_string(text, loc).map(Val::Int),
            Convert::Builtin(Builtin::FloatOfString) => rt::float_of_string(text, loc).map(Val::Float),
            Convert::Builtin(b) => panic!("unexpected conversion {:?}", b),
            Convert::Extern(i) => self.call_extern(*i, &[Val::str(text)], loc),
            Convert::Expr(k) => self.token_value(*k, text, loc),
        };
        Some(v.map(rt::value))
    }

    /// `v` as JSON (`polypact run --json`):
    /// - `()` and `None` are `null`, `Some(x)` is `x` (`{"some": x}` if `x` is itself `null`);
    /// - lists and tuples are arrays; records are objects of their fields;
    /// - a constructor of an enum (a type with no arguments anywhere) is its name as a string;
    ///   other constructors are `{"ctor": "Add", "args": [...], "loc": ...}`, or with named
    ///   fields `{"ctor": "Binop", "fields": {...}, "loc": ...}`;
    /// - a location is `{"start": {"line", "col", "offset"}, "end": {...}}`; without `locs`,
    ///   constructors have no `loc` (`loc` values and fields are kept).
    fn json(&self, v: &Val, locs: bool) -> Json {
        match v {
            Val::Unit | Val::Option(None) => Json::Null,
            Val::Bool(b) => Json::Bool(*b),
            Val::Int(n) => Json::Int(*n),
            Val::Float(f) => Json::Float(*f),
            Val::Str(s) => Json::Str(s.to_string()),
            Val::Loc(l) => json_loc(l),
            Val::List(vs) => Json::Array(vs.iter().map(|x| self.json(x, locs)).collect()),
            Val::Tuple(vs) => Json::Array(vs.iter().map(|x| self.json(x, locs)).collect()),
            Val::Option(Some(x)) => match self.json(x, locs) {
                Json::Null => Json::obj(vec![("some", Json::Null)]),
                j => j,
            },
            Val::Ctor { ty, ctor, args, loc } => {
                let ct = self.c.types.ctor(*ty, *ctor);
                if self.c.types.get(*ty).is_enum() {
                    return Json::Str(ct.name.clone());
                }
                let mut o = vec![("ctor", Json::Str(ct.name.clone()))];
                match &ct.payload {
                    Payload::Record(fs) => {
                        let fields = fs.iter().zip(args.iter()).map(|(f, a)| (f.name.clone(), self.json(a, locs))).collect();
                        o.push(("fields", Json::Object(fields)));
                    }
                    _ if args.is_empty() => {}
                    _ => o.push(("args", Json::Array(args.iter().map(|a| self.json(a, locs)).collect()))),
                }
                if locs {
                    o.push(("loc", json_loc(loc)));
                }
                Json::obj(o)
            }
            Val::Record { ty, fields } => {
                let TypeKind::Record(fs) = &self.c.types.get(*ty).kind else { unreachable!() };
                Json::Object(fs.iter().zip(fields.iter()).map(|(f, x)| (f.name.clone(), self.json(x, locs))).collect())
            }
            // An array of [key, value] pairs, in key order
            Val::Map(m) => Json::Array(m.entries().iter().map(|(k, v)| Json::Array(vec![self.json(&k.val(), locs), self.json(v, locs)])).collect()),
            Val::Builder(_) => {
                let mut items = Vec::new();
                let mut b = v.clone();
                while let Val::Builder(Some(node)) = b {
                    items.push(self.json(&node.0, locs));
                    b = node.1.clone();
                }
                items.reverse();
                Json::Array(items)
            }
        }
    }

    fn sexp(&self, v: &Val, out: &mut String) {
        let seq = |vs: &[Val], out: &mut String| {
            for (i, x) in vs.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                self.sexp(x, out);
            }
        };
        match v {
            Val::Unit => out.push_str("()"),
            Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Val::Int(n) => {
                let _ = write!(out, "{}", n);
            }
            Val::Float(f) => out.push_str(&rt::sexp_float(*f)),
            Val::Str(s) => out.push_str(&rt::sexp_str(s)),
            Val::Loc(l) => {
                let _ = write!(out, "@{}:{}-{}:{}", l.start.line, l.start.col, l.end.line, l.end.col);
            }
            Val::List(vs) => {
                out.push('[');
                seq(vs, out);
                out.push(']');
            }
            Val::Option(None) => out.push_str("None"),
            Val::Option(Some(x)) => {
                out.push_str("(Some ");
                self.sexp(x, out);
                out.push(')');
            }
            Val::Tuple(vs) => {
                out.push_str("#(");
                seq(vs, out);
                out.push(')');
            }
            Val::Ctor { ty, ctor, args, .. } => {
                let ct = self.c.types.ctor(*ty, *ctor);
                if args.is_empty() {
                    out.push_str(&ct.name);
                    return;
                }
                let _ = write!(out, "({}", ct.name);
                for (i, a) in args.iter().enumerate() {
                    out.push(' ');
                    if let Payload::Record(fs) = &ct.payload {
                        let _ = write!(out, ":{} ", fs[i].name);
                    }
                    self.sexp(a, out);
                }
                out.push(')');
            }
            Val::Record { ty, fields } => {
                let d = self.c.types.get(*ty);
                let TypeKind::Record(fs) = &d.kind else { unreachable!() };
                let mut parts: Vec<(&str, &Val)> = fs.iter().map(|f| f.name.as_str()).zip(fields.iter()).collect();
                if *ty == self.c.syntax_error_type {
                    // The runtimes print the fields of `SyntaxError` in this order
                    let order = ["loc", "message", "expected", "found"];
                    parts.sort_by_key(|(n, _)| order.iter().position(|o| o == n).unwrap_or(order.len()));
                }
                let _ = write!(out, "{{{}", d.name);
                for (n, x) in parts {
                    let _ = write!(out, " :{} ", n);
                    self.sexp(x, out);
                }
                out.push('}');
            }
            Val::Map(m) => {
                out.push_str("(Map");
                for (k, x) in m.entries() {
                    out.push_str(" (");
                    self.sexp(&k.val(), out);
                    out.push(' ');
                    self.sexp(&x, out);
                    out.push(')');
                }
                out.push(')');
            }
            Val::Builder(_) => {
                // A list under construction: its items so far
                let mut items = Vec::new();
                let mut b = v.clone();
                while let Val::Builder(Some(node)) = b {
                    items.push(node.0.clone());
                    b = node.1.clone();
                }
                items.reverse();
                self.sexp(&Val::List(Items::from(items)), out);
            }
        }
    }
}

fn json_loc(l: &Loc) -> Json {
    let pos = |p: &Pos| Json::obj(vec![("line", Json::Int(p.line as i64)), ("col", Json::Int(p.col as i64)), ("offset", Json::Int(p.offset as i64))]);
    Json::obj(vec![("start", pos(&l.start)), ("end", pos(&l.end))])
}

/// A piece of a spec's Pact code, for `Interp::eval`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    /// A `fn`; its arguments are the values
    Function(usize),
    /// The action of alternative `alt` of a rule; the values and locations are those of its slots
    Action { rule: usize, alt: usize },
    /// The guard of a hidden terminal (an index into `Checked::guards`); one value, the token's, whose
    /// location is `$loc`
    Guard(usize),
    /// The initial state of a handler
    Initial(usize),
}

/// What evaluating a piece of code came to
pub struct Evaluation {
    pub value: Result<Val, ActionError>,
    /// The reports made, also before an error
    pub reports: Vec<Report>,
    /// The handlers' states after it. Those after an error are not defined: a parser drops them
    pub states: Vec<Val>,
}

/// The result of a parse with error recovery
pub struct Outcome {
    /// Beside errors only if the grammar has `error` rules or `#[repair]`, and they led to one
    pub value: Option<Val>,
    pub errors: Vec<SyntaxError>,
    /// What the start rule's `#[check]` function reports, in the order it reports it
    pub diagnostics: Vec<Report>,
    /// The handlers' states at the end of a parse with a value, in the order of their declarations
    pub states: Vec<Val>,
}

impl Outcome {
    /// Whether there are neither syntax errors nor error-level reports
    pub fn ok(&self) -> bool {
        self.errors.is_empty() && !self.diagnostics.iter().any(|r| r.level == Level::Error)
    }

    /// The value, or the first syntax error or error-level report (an error with its message)
    #[allow(clippy::result_large_err)]
    pub fn into_result(self) -> Result<Val, SyntaxError> {
        if let Some(e) = self.errors.into_iter().next() {
            return Err(e);
        }
        match self.diagnostics.into_iter().find(|r| r.level == Level::Error) {
            Some(r) => Err(SyntaxError { loc: r.loc, message: r.message, expected: vec![], found: String::new(), source: r.source }),
            None => Ok(self.value.expect("no error, so a value")),
        }
    }
}

/// The configuration number of feature settings `name` / `name=value`; unset features take
/// their default (booleans: off).
pub fn config(c: &Checked, settings: &[String]) -> Result<usize, String> {
    let fs = &c.features;
    let mut vals = vec![0; fs.len()];
    for s in settings {
        let (name, value) = s.split_once('=').map(|(a, b)| (a.trim(), Some(b.trim()))).unwrap_or((s.trim(), None));
        let Some(i) = fs.iter().position(|f| f.name == name) else {
            let known: Vec<&str> = fs.iter().map(|f| f.name.as_str()).collect();
            return Err(if known.is_empty() {
                "the spec declares no features".to_string()
            } else {
                format!("unknown feature `{}` (features: {})", name, known.join(", "))
            });
        };
        let f = &fs[i];
        vals[i] = if f.is_bool() {
            match value {
                None | Some("true") | Some("on") => 1,
                Some("false") | Some("off") => 0,
                Some(v) => return Err(format!("`{}` is a boolean feature, not `{}`", name, v)),
            }
        } else {
            let Some(v) = value else { return Err(format!("give feature `{}` a value: {}", name, f.listed().join(" | "))) };
            match f.values.iter().position(|x| x == v) {
                Some(k) => k,
                None => return Err(format!("feature `{}` has no value `{}` (values: {})", name, v, f.listed().join(" | "))),
            }
        };
    }
    let strides = crate::backend::feature_strides(c);
    Ok(vals.iter().zip(&strides).map(|(v, s)| v * s).sum())
}

/// A spec ready to parse input.
pub struct Interp {
    m: Rc<Model>,
    tables: Vec<rt::ParseTables>,
    by_config: Vec<usize>,
    lexers: Vec<rt::LexTables>,
    lex_by_config: Vec<usize>,
    /// Start rules: (name, start state)
    starts: Vec<(String, usize)>,
    /// If other configurations are tried after a syntax error
    dialects: Option<rt::OtherDialects>,
    lenient: Cell<Option<Level>>,
    /// The initial states that replace the declared ones (`set_state`)
    initial: RefCell<HashMap<usize, Val>>,
    glr_limit: Cell<usize>,
    max_depth: Cell<usize>,
}

impl Interp {
    /// Build the interpreter from a checked spec. The tables live as long as the process.
    pub fn new(c: Checked, g: Grammar, v: Variants) -> Interp {
        let error_fields = c.types.record_fields(c.syntax_error_type).unwrap_or(&[]).iter().map(|f| f.name.clone()).collect();
        let starts = g.starts.iter().enumerate().map(|(k, &(rule, _))| (c.rules[rule].name.clone(), v.tables[0].1.start_states[k])).collect();
        let n_diags = c.diagnostic_type.map_or(0, |d| match &c.types.get(d).kind {
            TypeKind::Variant(cs) => cs.len(),
            _ => 0,
        });
        let mut code = crate::lower::lower(&c, &g, true);
        let nesting = crate::ir::nesting::nesting(&g, &mut code);
        let mut conversions = Vec::new();
        for (code, _, x) in crate::backend::layout::conversions(&c) {
            conversions.resize(conversions.len().max(code + 1), None);
            conversions[code] = Some(x);
        }
        let m = Rc::new(Model {
            c,
            g,
            procs: machine::procs(&code),
            alternatives: Default::default(),
            code,
            #[cfg(test)]
            oracle: Cell::new(false),
            #[cfg(test)]
            nested: Cell::new(None),
            #[cfg(test)]
            int63: Cell::new(false),
            externs: RefCell::new(HashMap::new()),
            error_fields,
            log: RefCell::new(None),
            tried: RefCell::new(vec![]),
            conversions,
            trees: std::cell::Cell::new(false),
            tree: RefCell::new(None),
            missing_extern: RefCell::new(None),
            levels: RefCell::new(vec![None; n_diags]),
            werror: std::cell::Cell::new(false),
            reports: RefCell::new(vec![]),
            states: Rc::new(RefCell::new(rt::value(Vec::<Val>::new()))),
        });
        let actions = (0..m.g.prods.len())
            .map(|p| {
                let m = m.clone();
                Box::new(move |v: &[Value], l: &[Loc], loc: Loc| {
                    let x = m.production(p, v, l, loc)?;
                    Ok(if m.trees.get() { rt::value(cst::Node(x, m.tree(p, v, l, loc))) } else { rt::value(x) })
                }) as rt::ActionImpl
            })
            .collect();
        let mg = m.clone();
        let guard = Box::new(move |t: usize, v: &Value, loc: Loc| {
            let r = mg.guard(t, v, loc)?;
            mg.tried.borrow_mut().push((t, r));
            Ok(r)
        }) as rt::GuardImpl;
        let sh = rt::shared(&m.c, &m.g, &v, actions, &nesting, guard, m.states.clone());
        let tables: Vec<rt::ParseTables> = v.tables.iter().enumerate().map(|(i, (_, t))| rt::parse_tables(&m.c, i, t, &sh)).collect();
        let mc = m.clone();
        let convert: &'static rt::ConvertImpl = Box::leak(Box::new(Box::new(move |k: usize, s: &str, l: Loc| mc.convert(k, s, l)) as rt::ConvertImpl));
        let dialects = crate::grammar::dialects::dialects(&m.c, &m.g, &v);
        let (lexers, skips) = if m.c.lexers.is_empty() { (vec![], vec![]) } else { rt::lex_tables(&m.c, dialects.as_ref(), convert) };
        let dialects = dialects.map(|d| rt::dialects(&d, &m.c, &v, &tables, &lexers, skips));
        let lex_by_config = m.c.lexer_by_config.clone();
        Interp { m, tables, by_config: v.by_config, lexers, lex_by_config, starts, dialects, lenient: Cell::new(None), initial: RefCell::new(HashMap::new()), glr_limit: Cell::new(rt::GLR_LIMIT), max_depth: Cell::new(0) }
    }

    /// Evaluate the checked actions as they are, not the lowered ones: the reference for tests
    #[cfg(test)]
    pub fn use_oracle(&self) {
        self.m.oracle.set(true);
    }

    /// How many reductions a GLR parser may make for each token it reads, and for 1000 more
    /// (0: no limit).
    pub fn set_glr_limit(&self, reductions: usize) {
        self.glr_limit.set(reductions);
    }

    /// How deep the values may be nested (0: the default, 1000)
    pub fn set_max_depth(&self, levels: usize) {
        self.max_depth.set(levels);
    }

    /// Do not look, at an error, for a configuration that accepts the text (as a generator does that has no
    /// such tables)
    pub fn forget_dialects(&mut self) {
        self.dialects = None;
    }

    /// Parse text of another configuration as that, and report at this level what is not of the chosen one
    /// (None: these are syntax errors).
    pub fn set_lenient(&self, level: Option<Level>) {
        self.lenient.set(level);
    }

    fn glr_limit(&self) -> Option<usize> {
        self.m.c.glr.then(|| self.glr_limit.get())
    }

    /// Implement the spec's `extern` function `name` (without one, calling it is an action error).
    pub fn set_extern(&self, name: &str, f: ExternFn) {
        self.m.externs.borrow_mut().insert(name.to_string(), f);
    }

    /// Start parses with this state of a handler instead of the declared initial one.
    pub fn set_state(&self, handler: &str, state: Val) -> Result<(), String> {
        let hs = &self.m.c.handlers;
        let Some(h) = hs.iter().position(|h| h.name == handler) else {
            let known: Vec<&str> = hs.iter().map(|h| h.name.as_str()).collect();
            return Err(if known.is_empty() { "the spec declares no handlers".into() } else { format!("unknown handler `{}` (handlers: {})", handler, known.join(", ")) });
        };
        self.initial.borrow_mut().insert(h, state);
        Ok(())
    }

    /// Start parses with the declared initial states again.
    pub fn reset_states(&self) {
        self.initial.borrow_mut().clear();
    }

    /// `set_state` from a command line argument, `Handler=<Pact expression>`
    pub fn init(&self, setting: &str) -> Result<(), String> {
        match setting.split_once('=') {
            Some((h, e)) => self.set_state_expr(h.trim(), e).map_err(|m| format!("--init {}: {}", h.trim(), m)),
            None => Err(format!("--init takes <handler>=<expression>, not `{}`", setting)),
        }
    }

    /// `set_state` with the value of a Pact expression, which may call the spec's functions.
    pub fn set_state_expr(&self, handler: &str, text: &str) -> Result<(), String> {
        let c = &self.m.c;
        let Some(h) = c.handlers.iter().find(|h| h.name == handler) else { return self.set_state(handler, Val::Unit) };
        let e = crate::elab::effects::state_expr(c, h, text)?;
        let mut code = self.m.code.clone();
        let f = crate::lower::add_closed(c, &mut code, handler, &e);
        let v = self.m.run(&machine::Proc::new(code.fun(f)), [], NO_LOC, &[]).map_err(|e| e.message)?;
        self.set_state(handler, v)
    }

    /// The states a parse starts with. An initial value that raises an error fails the parse.
    #[allow(clippy::result_large_err)]
    fn initial_states(&self) -> Result<Vec<Val>, SyntaxError> {
        let state = |h: usize| match self.initial.borrow().get(&h) {
            Some(v) => Ok(v.clone()),
            None => self.m.init(h),
        };
        (0..self.m.c.handlers.len()).map(state).collect::<Res<Vec<Val>>>().map_err(rt::syntax_error)
    }

    /// The type and number of a constructor, to build values (`Val::Ctor`) in externs.
    pub fn ctor(&self, name: &str) -> Option<(TypeId, usize)> {
        self.m.c.types.decls.iter().enumerate().find_map(|(i, d)| match &d.kind {
            TypeKind::Variant(cs) => cs.iter().position(|c| c.name == name).map(|k| (TypeId(i as u32), k)),
            _ => None,
        })
    }

    pub fn checked(&self) -> &Checked {
        &self.m.c
    }

    pub fn grammar(&self) -> &Grammar {
        &self.m.g
    }

    /// The message of an error in the language of a `locale` of the spec (unknown: in English)
    pub fn message_in(&self, e: &SyntaxError, locale: &str) -> String {
        self.translate(&e.source, locale)
    }

    /// `message_in` of a report
    pub fn report_in(&self, r: &Report, locale: &str) -> String {
        self.translate(&r.source, locale)
    }

    /// What is wrong with the input in one line, as the errors of the parsers show it: the first error
    /// and how many there are after it. Empty if nothing is wrong.
    pub fn outcome_in(&self, r: &Outcome, locale: &str) -> String {
        let reports = r.diagnostics.iter().filter(|d| d.level == Level::Error).map(|d| (d.loc, &d.source));
        let mut all = r.errors.iter().map(|e| (e.loc, &e.source)).chain(reports);
        let Some((loc, first)) = all.next() else { return String::new() };
        format!("{}: {}", loc.start, self.translate(&rt::and_more(first, all.count()), locale))
    }

    fn translate(&self, source: &str, locale: &str) -> String {
        let l = self.m.c.locales.iter().find(|l| l.name == locale);
        let table: Vec<(&str, &str)> = l.iter().flat_map(|l| &l.entries).map(|e| (e.key.as_str(), e.text.as_str())).collect();
        rt::translate(source, &table)
    }

    /// The configuration number of feature settings `name` / `name=value`; unset features take
    /// their default (booleans: off).
    pub fn config(&self, settings: &[String]) -> Result<usize, String> {
        config(&self.m.c, settings)
    }

    /// Names of the start rules
    pub fn starts(&self) -> Vec<&str> {
        self.starts.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn start(&self, config: usize, start: &str) -> Result<(rt::ParseTables, usize), String> {
        let Some(&(_, state)) = self.starts.iter().find(|(n, _)| n == start) else {
            return Err(format!("`{}` is not a start rule (start rules: {})", start, self.starts().join(", ")));
        };
        let i = self.by_config.get(config).copied().unwrap_or(0);
        Ok((self.tables[i], state))
    }

    /// Split the input into tokens; the last is the end of input.
    pub fn tokenize<'t>(&self, config: usize, text: &'t str) -> Result<Vec<Token<'t>>, String> {
        Ok(self.tokenize_all(config, text)?.0)
    }

    /// The tokens, and what the skips with names matched.
    pub fn tokenize_all<'t>(&self, config: usize, text: &'t str) -> Result<(Vec<Token<'t>>, rt::SkippedList), String> {
        if self.lexers.is_empty() {
            return Err("the spec has no lexer: its tokens come from an external lexer".into());
        }
        Ok(rt::tokenize(self.lexers[self.lex_by_config.get(config).copied().unwrap_or(0)], text))
    }

    /// The tokens, and between them what the skips with names matched, as tokens without a value.
    pub fn tokenize_with_skipped<'t>(&self, config: usize, text: &'t str) -> Result<Vec<Token<'t>>, String> {
        let (mut out, skipped) = self.tokenize_all(config, text)?;
        out.extend(skipped.iter().map(|s| rt::plain_token(s.kind, &text[s.loc.start.offset..s.loc.end.offset], s.loc)));
        // (The end of the input stays last)
        out.sort_by_key(|t| (t.loc.start.offset, t.kind == 0));
        Ok(out)
    }

    /// The value of a parse, whose tree is kept
    fn result(&self, v: &Value) -> Val {
        *self.m.tree.borrow_mut() = v.downcast_ref::<cst::Node>().map(|n| n.1.clone());
        self.m.val(v)
    }

    /// Build concrete syntax trees too from now on, for `tree_sexp` and `tree_json`.
    pub fn keep_trees(&self) {
        self.m.trees.set(true);
    }

    /// The concrete syntax tree of the last parse, which was of `text`: `(rule n child ...)`, where
    /// n is the number of the alternative, from 1 (see `cst`). None if it had no value.
    pub fn tree_sexp(&self, text: &str) -> Option<String> {
        let mut out = String::new();
        self.m.tree_sexp(self.m.tree.borrow().as_ref()?, text, &mut out);
        Some(out)
    }

    /// `tree_sexp` as JSON
    pub fn tree_json(&self, text: &str, locs: bool) -> Option<Json> {
        Some(self.m.tree_json(self.m.tree.borrow().as_ref()?, text, locs))
    }

    /// A report as the cross tests print it: `error 1:2 (DuplicateCase 3) message`, `-` for no
    /// diagnostic.
    pub fn report_line(&self, r: &Report) -> String {
        let d = r.diagnostic.as_ref().map_or("-".to_string(), |d| self.to_sexp(d));
        format!("{} {} {} {}", r.level, r.loc.start, d, r.message)
    }

    /// The code of a report's diagnostic, if it has one and its declaration gives one.
    pub fn code<'a>(&'a self, r: &Report) -> Option<&'a str> {
        let Some(Val::Ctor { ctor, .. }) = &r.diagnostic else { return None };
        self.m.c.diagnostics.iter().find(|x| x.ctor == *ctor)?.code.as_deref()
    }

    /// Override the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`).
    pub fn set_level(&self, name_or_code: &str, level: Level) -> Result<(), String> {
        let ds = &self.m.c.diagnostics;
        let Some(d) = ds.iter().find(|d| d.code.as_deref() == Some(name_or_code) || d.kebab() == name_or_code) else {
            return Err(if ds.is_empty() {
                "the spec declares no diagnostics".to_string()
            } else {
                format!("unknown diagnostic `{}` (give its name, as in `{}`, or its code)", name_or_code, ds[0].kebab())
            });
        };
        self.m.levels.borrow_mut()[d.ctor] = Some(level);
        Ok(())
    }

    /// Report warnings as errors (`--werror`); levels set with `set_level` are kept.
    pub fn promote_warnings(&self) {
        self.m.werror.set(true);
    }

    /// What the start rule's `#[check]` function reports on its value, in the order it reports
    /// it; an error raised in the function (`fail`) is the last report, an error.
    pub fn check(&self, start: &str, v: &Val) -> Vec<Report> {
        let Some(f) = self.m.c.rules.iter().find(|r| r.name == start).and_then(|r| r.check) else {
            return vec![];
        };
        self.m.reports.borrow_mut().clear();
        let r = self.m.check(f, v);
        let mut out = std::mem::take(&mut *self.m.reports.borrow_mut());
        if let Err(e) = r {
            out.push(rt::report(Level::Error, None, e));
        }
        out
    }

    /// Evaluate a piece of the spec's code by itself, at `$loc` = `loc` and with the handlers in
    /// `states` (one for each). The values must have the types the code expects. What `trace` prints
    /// is dropped. For tests that compare the evaluation of Pact with another (tests/lean.rs).
    pub fn eval(&self, piece: Piece, values: &[Val], locs: &[Loc], loc: Loc, states: Vec<Val>) -> Evaluation {
        let m = &self.m;
        *m.states.borrow_mut() = rt::value(states);
        m.reports.borrow_mut().clear();
        *m.log.borrow_mut() = Some(Vec::new());
        // The parameters are what the code uses, not all symbols
        let symbols = |proc: &machine::Proc| {
            let args: Vec<Val> = proc
                .params()
                .iter()
                .map(|p| match p.source {
                    ParamSource::Rhs(j) => values[j].clone(),
                    _ => unreachable!("a parameter of an action is a symbol"),
                })
                .collect();
            m.run(proc, args, loc, locs)
        };
        let value = match piece {
            Piece::Function(f) => m.run(&m.procs[f], values.iter().cloned(), loc, &[]),
            Piece::Action { rule, alt } => symbols(&m.alternatives()[rule][alt]),
            Piece::Guard(k) => symbols(&m.procs[m.code.guards[k].index()]),
            Piece::Initial(h) => m.run(&m.procs[m.code.handlers[h].init.index()], [], loc, &[]),
        };
        *m.log.borrow_mut() = None;
        Evaluation { value, reports: std::mem::take(&mut *m.reports.borrow_mut()), states: m.states() }
    }

    /// Parse, going on after errors, up to `max_errors` of them (0: the default, 100), as the
    /// generated parsers do.
    pub fn parse(&self, config: usize, start: &str, text: &str, max_errors: usize) -> Result<Outcome, String> {
        let mut r = self.parse_as(config, start, text, max_errors)?;
        let Some(d) = self.dialects else { return Ok(r) };
        let (t, state) = self.start(config, start)?;
        let Ok(states) = self.initial_states() else { return Ok(r) };
        if let Some((other, why)) = rt::dialect(d, t, config, state, text, (self.glr_limit().unwrap_or(0), self.max_depth.get()), &r.errors, rt::value(states)) {
            let Some(level) = self.lenient.get() else {
                r.errors = rt::requires(r.errors, why, max_errors);
                return Ok(r);
            };
            let why = rt::reasons(r.errors, why);
            r = self.parse_as(other, start, text, max_errors)?;
            if level != Level::None {
                r.diagnostics.splice(0..0, why.into_iter().map(|e| rt::lenient(e, level)));
            }
        }
        Ok(r)
    }

    /// `parse` in one configuration
    fn parse_as(&self, config: usize, start: &str, text: &str, max_errors: usize) -> Result<Outcome, String> {
        let (t, state) = self.start(config, start)?;
        let toks = self.tokenize(config, text)?;
        let (v, errors) = match self.initial_states() {
            Ok(s) => rt::run(t, self.glr_limit(), state, toks, max_errors, self.max_depth.get(), rt::value(s)),
            Err(e) => (None, vec![e]),
        };
        let states = if v.is_some() { self.m.states() } else { vec![] };
        let value = v.map(|v| self.result(&v));
        let diagnostics = value.as_ref().map_or(vec![], |v| self.check(start, v));
        Ok(Outcome { value, errors, diagnostics, states })
    }

    /// A value in the canonical S-expression form of the generated parsers' `to_sexp`
    /// (at the top level, an option is shown as its value).
    pub fn to_sexp(&self, v: &Val) -> String {
        let mut out = String::new();
        match v {
            Val::Option(Some(x)) => self.m.sexp(x, &mut out),
            _ => self.m.sexp(v, &mut out),
        }
        out
    }

    /// A value as JSON (see `Model::json`); at the top level, too, `Some(x)` is `x`.
    pub fn to_json(&self, v: &Val, locs: bool) -> Json {
        self.m.json(v, locs)
    }

    pub fn error_sexp(&self, e: &SyntaxError) -> String {
        self.to_sexp(&self.m.error_val(e))
    }

    /// The display name of a terminal
    /// A token as JSON: `{"kind": "NUM", "text": "12", "value": 12, "loc": ...}`, without
    /// `value` for tokens that carry none (an ERROR token's value is its error).
    pub fn token_json(&self, t: &Token, locs: bool) -> Json {
        let mut o = vec![("kind", Json::Str(self.token_name(t.kind).to_string())), ("text", Json::Str(t.text.to_string()))];
        let v = self.m.val(&t.value.0);
        if !matches!(v, Val::Unit) {
            o.push(("value", self.m.json(&v, locs)));
        }
        if locs {
            o.push(("loc", json_loc(&t.loc)));
        }
        Json::obj(o)
    }

    /// The message of an ERROR token (a lexical error)
    pub fn token_error(&self, t: &Token) -> String {
        match t.value.0.downcast_ref::<SyntaxError>() {
            Some(e) => e.message.clone(),
            None => "invalid token".to_string(),
        }
    }

    /// A token as an S-expression: `{Token :kind "NUM" :text "12" :value 12 :loc @1:1-1:3}`,
    /// without `:value` for tokens that carry none (an ERROR token's value is its error) and
    /// without `:loc` if `locs` is false.
    pub fn token_sexp(&self, t: &Token, locs: bool) -> String {
        let mut out = format!("{{Token :kind {} :text {}", rt::sexp_str(self.token_name(t.kind)), rt::sexp_str(t.text));
        let v = self.m.val(&t.value.0);
        if !matches!(v, Val::Unit) {
            out.push_str(" :value ");
            self.m.sexp(&v, &mut out);
        }
        if locs {
            let l = &t.loc;
            let _ = write!(out, " :loc @{}:{}-{}:{}", l.start.line, l.start.col, l.end.line, l.end.col);
        }
        out.push('}');
        out
    }

    pub fn token_name(&self, kind: usize) -> &str {
        match self.m.g.terminals.get(kind) {
            _ if kind == 0 => "end of input",
            Some(t) => t.shown(),
            None => &self.m.c.kept[kind - self.m.g.terminals.len()],
        }
    }

    /// A value on the stack, in S-expression form
    fn stack_sexp(&self, v: &Value) -> String {
        let mut out = String::new();
        self.m.sexp(&self.m.val(v), &mut out);
        out
    }

    /// `trace_errors` with the default of 100 errors
    pub fn trace(&self, config: usize, start: &str, text: &str, items: bool, out: &mut String) -> Result<bool, String> {
        self.trace_errors(config, start, text, items, 0, out)
    }

    /// Parse step by step, writing one line per step: tokens read, shifts, reductions with the value they
    /// compute, errors and how the parser goes on after them, repairs too. The steps are those of `parse`, up to
    /// `max_errors` errors (0: the default). With `items`, the
    /// LR(0) kernel items of each state entered are written too. Returns whether the input was
    /// accepted without errors.
    pub fn trace_errors(&self, config: usize, start: &str, text: &str, items: bool, max_errors: usize, out: &mut String) -> Result<bool, String> {
        *self.m.log.borrow_mut() = Some(Vec::new());
        let r = self.trace_steps(config, start, text, items, max_errors, out);
        *self.m.log.borrow_mut() = None;
        r
    }

    fn trace_steps(&self, config: usize, start: &str, text: &str, items: bool, max_errors: usize, out: &mut String) -> Result<bool, String> {
        if self.m.c.glr {
            return self.trace_glr(config, start, text, items, max_errors, out);
        }
        let (t, state) = self.start(config, start)?;
        let toks = self.tokenize(config, text)?;
        // How many tokens the parser has read, those that it only looked at for a repair too
        let read = std::cell::Cell::new(0);
        let mut tokens = toks.iter().cloned().inspect(|_| read.set(read.get() + 1));
        let mut last = match self.initial_states() {
            Ok(s) => s,
            Err(e) => {
                let _ = writeln!(out, "reject  {}", e);
                return Ok(false);
            }
        };
        let mut cp = rt::start(t, state, rt::value(last.clone())).with_max_depth(self.max_depth.get());
        let mut steps = rt::Steps::new(t, &cp, &mut tokens, max_errors);
        self.m.tried.borrow_mut().clear();
        let show_state = |env: &rt::Env<'_>, out: &mut String| {
            let _ = writeln!(out, "  state {}", env.state());
            if items {
                for it in env.items(None) {
                    let _ = writeln!(out, "    {}", it);
                }
            }
        };
        if let Checkpoint::InputNeeded(env) = &cp {
            show_state(env, out);
        }
        loop {
            // The states that the last step changed. A step may both reduce and, for the state it
            // leads to, evaluate guards: the changes of both are printed before the guards.
            let now = match &cp {
                Checkpoint::InputNeeded(e) | Checkpoint::Shifting { after: e, .. } | Checkpoint::AboutToReduce { env: e, .. } => Some(e.states()),
                Checkpoint::HandlingError(h) => Some(h.env.states()),
                Checkpoint::Accepted { states, .. } => Some(states.clone()),
                Checkpoint::Rejected { .. } => None,
            };
            if let Some(now) = now.map(|s| s.downcast_ref::<Vec<Val>>().expect("the states of the handlers").clone()) {
                for (h, (a, b)) in self.m.c.handlers.iter().zip(last.iter().zip(&now)) {
                    if !a.equals(b) {
                        let _ = writeln!(out, "effect  {} = {}", h.name, self.to_sexp(b));
                    }
                }
                last = now;
            }
            for (k, taken) in self.m.tried.take() {
                let _ = writeln!(out, "guard   {} => {}", self.m.g.terminals[k].name, taken);
            }
            if let Some(n) = steps.full(&cp) {
                if let Checkpoint::HandlingError(rt::HandlingError { error: Some(e), .. }) = &cp {
                    let _ = writeln!(out, "error   {}", e);
                }
                let _ = writeln!(out, "stop    after {} error{}", n, if n == 1 { "" } else { "s" });
                return Ok(false);
            }
            // The next token to offer is that at this place
            let at = read.get() - steps.ahead();
            cp = match &cp {
                Checkpoint::InputNeeded(env) => {
                    if let rt::Next::Insert(name, nonterminal) = steps.next() {
                        let next = steps.step(&cp);
                        let after = match &next {
                            Checkpoint::InputNeeded(e) | Checkpoint::Shifting { before: e, .. } | Checkpoint::AboutToReduce { env: e, .. } => Some(e),
                            Checkpoint::HandlingError(h) => Some(&h.env),
                            _ => None,
                        };
                        // (After an action that failed, a nonterminal may have no place any more)
                        match after {
                            Some(e) if nonterminal && rt::same_stack(env, e) => {}
                            _ => {
                                let _ = writeln!(out, "insert  {}", name);
                                if let Some(e) = after.filter(|_| nonterminal) {
                                    show_state(e, out);
                                }
                            }
                        }
                        cp = next;
                        continue;
                    }
                    let Some(tok) = toks.get(at) else { return Err("the input ended before the parser finished".into()) };
                    let _ = writeln!(out, "read    {} {} at {}", self.token_name(tok.kind), rt::sexp_str(tok.text), tok.loc);
                    // A lexer error token: `offer` records its error, which no `HandlingError` reports
                    if let Some(e) = tok.value.0.downcast_ref::<SyntaxError>() {
                        let _ = writeln!(out, "error   {}", e);
                    }
                    steps.step(&cp)
                }
                Checkpoint::Shifting { after, .. } => {
                    let sym = after.top().map(|e| e.symbol).unwrap_or("");
                    let _ = writeln!(out, "shift   {}", sym);
                    show_state(after, out);
                    steps.step(&cp)
                }
                Checkpoint::AboutToReduce { env, production } => {
                    let item = env.production(*production);
                    let next = steps.step(&cp);
                    // `trace(e)` in the action
                    self.trace_log(out);
                    let after = match &next {
                        Checkpoint::InputNeeded(e) | Checkpoint::Shifting { before: e, .. } | Checkpoint::AboutToReduce { env: e, .. } => Some(e),
                        _ => None,
                    };
                    let rhs = item.rhs.join(" ");
                    match after.and_then(|e| e.top()) {
                        Some(top) if !matches!(next, Checkpoint::HandlingError(_)) => {
                            let value = if rt::void(after.unwrap()) { "(no value)".into() } else { format!("=> {}", self.stack_sexp(&top.value.0)) };
                            let _ = writeln!(out, "reduce  {} -> {}  {}", item.lhs, rhs, value);
                            show_state(after.unwrap(), out);
                        }
                        _ => {
                            let _ = writeln!(out, "reduce  {} -> {}", item.lhs, rhs);
                        }
                    }
                    next
                }
                Checkpoint::HandlingError(h) => {
                    match &h.error {
                        Some(e) => {
                            let _ = writeln!(out, "error   {}", e);
                        }
                        // A lexer error token, reported when it was read
                        None if h.env.lookahead().is_some_and(|t| t.kind == 1) => {}
                        None => {
                            let _ = writeln!(out, "error   (not reported: too close to the previous error)");
                        }
                    }
                    // Recovery first finishes a phrase the state can only reduce (default
                    // reductions), running its action: show what it logs and the errors it raises
                    let known = h.env.errors().len() + usize::from(h.error.is_some());
                    let (went, next) = steps.go_on(h);
                    let after = match &next {
                        Checkpoint::InputNeeded(e) | Checkpoint::Shifting { before: e, .. } | Checkpoint::AboutToReduce { env: e, .. } => Some(e),
                        Checkpoint::HandlingError(h) => Some(&h.env),
                        _ => None,
                    };
                    match went {
                        rt::Went::Repaired(inserted, kept) => {
                            // The token that did not fit is before `at`; it is offered again unless it was deleted
                            let deleted: Vec<&str> = toks[at - 1..read.get() - steps.ahead()].iter().map(|t| self.token_name(t.kind)).collect();
                            let how = match (deleted.is_empty(), inserted.is_empty()) {
                                (true, _) => format!("inserting {}", inserted.join(" ")),
                                (_, true) => format!("deleting {}", deleted.join(" ")),
                                _ => format!("replacing {} with {}", deleted.join(" "), inserted.join(" ")),
                            };
                            let _ = writeln!(out, "repair  {}{}", how, if kept { "" } else { ", to find more errors" });
                        }
                        rt::Went::LeftOut => {
                            let _ = writeln!(out, "skip    {}", h.env.lookahead().map_or("", |t| self.token_name(t.kind)));
                        }
                        rt::Went::Void(p) => {
                            let item = h.env.production(p);
                            let _ = writeln!(out, "reduce  {} -> {}  (no value)", item.lhs, item.rhs.join(" "));
                            if let Some(e) = after {
                                show_state(e, out);
                            }
                        }
                        rt::Went::Recovered => {
                            let _ = writeln!(out, "recover");
                        }
                    }
                    self.trace_log(out);
                    let errors = match &next {
                        Checkpoint::Shifting { after, .. } => after.errors(),
                        Checkpoint::Rejected { errors, .. } => errors.clone(),
                        _ => vec![],
                    };
                    for e in errors.iter().skip(known) {
                        let _ = writeln!(out, "error   {}", e);
                    }
                    next
                }
                Checkpoint::Accepted { errors, .. } if steps.lost() => {
                    let _ = writeln!(out, "reject  {}", errors.first().map_or_else(String::new, |e| e.to_string()));
                    return Ok(false);
                }
                Checkpoint::Accepted { value, errors, .. } => {
                    let v = self.m.val(&value.0);
                    let _ = writeln!(out, "accept  {}", self.to_sexp(&v));
                    return Ok(self.trace_check(start, &v, out) && errors.is_empty());
                }
                Checkpoint::Rejected { error, .. } => {
                    let _ = writeln!(out, "reject  {}", error);
                    return Ok(false);
                }
            };
        }
    }

    /// `#[check(f)]` runs on the value, as in the parse functions. Whether there are no errors
    fn trace_check(&self, start: &str, v: &Val, out: &mut String) -> bool {
        let checked = self.check(start, v);
        self.trace_log(out);
        // The check's reports, as `polypact run` shows them: `error[FN01] 1:9: message`
        for r in &checked {
            let head = format!("{}{}", r.level, self.code(r).map(|c| format!("[{}]", c)).unwrap_or_default());
            let _ = writeln!(out, "{:<7} {}:{}: {}", head, r.loc.start.line, r.loc.start.col, r.message);
        }
        !checked.iter().any(|r| r.level == Level::Error)
    }

    /// What `trace(e)` wrote since the last time
    fn trace_log(&self, out: &mut String) {
        for line in self.m.log.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default() {
            let _ = writeln!(out, "trace   {}", line);
        }
    }

    /// The steps of a GLR parser, which runs the actions at the end
    fn trace_glr(&self, config: usize, start: &str, text: &str, items: bool, max_errors: usize, out: &mut String) -> Result<bool, String> {
        let (t, state) = self.start(config, start)?;
        let toks = self.tokenize(config, text)?;
        let limits = (self.glr_limit.get(), max_errors, self.max_depth.get());
        let (v, errors, shown) = rt::trace_glr(t, state, toks, limits, items, out);
        self.trace_log(out);
        for e in &errors[shown..] {
            let _ = writeln!(out, "error   {}", e);
        }
        let Some(v) = v else {
            let n = errors.len();
            let _ = match n >= if max_errors == 0 { rt::MAX_ERRORS } else { max_errors } {
                true => writeln!(out, "stop    after {} error{}", n, if n == 1 { "" } else { "s" }),
                false => writeln!(out, "reject  {}", errors.first().map_or_else(String::new, |e| e.to_string())),
            };
            return Ok(false);
        };
        let v = self.m.val(&v);
        let _ = writeln!(out, "accept  {}", self.to_sexp(&v));
        Ok(self.trace_check(start, &v, out) && errors.is_empty())
    }
}

impl Interp {
    /// Run the spec's `k`-th `test` declaration: Ok, or a description of the failure.
    pub fn run_test(&self, k: usize) -> Result<(), String> {
        let t = &self.m.c.tests[k];
        let strides = crate::backend::feature_strides(&self.m.c);
        let config = t.config.iter().zip(&strides).map(|(v, s)| v * s).sum();
        let start = &self.m.c.rules[t.rule].name;
        self.m.missing_extern.borrow_mut().take();
        let got = self.parse(config, start, &t.input, 1)?.into_result();
        // An extern without an implementation is not the error a `fails` test expects
        if let Some(x) = self.m.missing_extern.borrow_mut().take() {
            return Err(format!("cannot run: the actions call extern `{}`, which is not available in `polypact test`", x));
        }
        let show = |v: &Val| pretty(&self.to_sexp(v), 100).replace('\n', "\n            ");
        match (&t.expect, got) {
            (TestExpectInfo::Value(_), Ok(v)) => {
                let want = self.m.code.tests[k].expect("the test has a value");
                let want = self.m.run(&self.m.procs[want.index()], [], NO_LOC, &[]).map_err(|e| format!("the expected value raised an error: {}", e.message))?;
                if want.equals_but_locs(&v) {
                    Ok(())
                } else {
                    Err(format!("expected: {}\n     found: {}", show(&want), show(&v)))
                }
            }
            (TestExpectInfo::Value(_), Err(e)) => Err(format!("expected a value, found an error: {}", e)),
            (TestExpectInfo::Fails(m), Err(e)) => match m {
                Some(m) if !e.message.contains(m.as_str()) => Err(format!("expected an error containing {}, found: {}", rt::sexp_str(m), e)),
                _ => Ok(()),
            },
            (TestExpectInfo::Fails(_), Ok(v)) => Err(format!("expected an error, but the input was accepted: {}", show(&v))),
        }
    }
}

/// Run every case of a cross-language test (`tests/cross`) and print what the generated
/// parsers' test drivers print: for each (start, input), the parse and its errors, the parse that
/// stops at the first one ("strict") and the tokens.
pub fn cross_output(it: &Interp, config_of: &dyn Fn(&str) -> (String, usize), cases: &[(String, String)]) -> String {
    let mut out = String::new();
    for (i, (start, text)) in cases.iter().enumerate() {
        let (start, config) = config_of(start);
        cross_case(it, i, &start, config, text, &mut out);
    }
    out
}

/// One case of `cross_output`
pub fn cross_case(it: &Interp, i: usize, start: &str, config: usize, text: &str, out: &mut String) {
    let _ = writeln!(out, "# {}", i);
    let r = it.parse(config, start, text, 0).expect("cross case");
    let clean = r.errors.is_empty();
    if let Some(v) = &r.value {
        let _ = writeln!(out, "accepted\nvalue {}", it.to_sexp(v));
        for (h, s) in it.checked().handlers.iter().zip(&r.states) {
            let _ = writeln!(out, "state {} {}", h.name, it.to_sexp(s));
        }
    } else {
        out.push_str("rejected\n");
    }
    let locales: Vec<&str> = it.checked().locales.iter().map(|l| l.name.as_str()).collect();
    for e in &r.errors {
        let _ = writeln!(out, "error {}", it.error_sexp(e));
        for l in &locales {
            let _ = writeln!(out, "in {} {}", l, it.message_in(e, l));
        }
    }
    for d in &r.diagnostics {
        let _ = writeln!(out, "report {}", it.report_line(d));
        for l in &locales {
            let _ = writeln!(out, "in {} {}", l, it.report_in(d, l));
        }
    }
    let failed = !r.errors.is_empty();
    let r = it.parse(config, start, text, 1).expect("cross case");
    let strict: Vec<String> = locales.iter().map(|l| it.outcome_in(&r, l)).collect();
    // As the languages show an error with several reports
    let shown = |r: Outcome| {
        let more = (r.errors.len() + r.diagnostics.iter().filter(|r| r.level == Level::Error).count()).saturating_sub(1);
        let more = if more == 0 { String::new() } else { format!(" (and {} more error{})", more, if more == 1 { "" } else { "s" }) };
        match r.into_result() {
            Ok(v) => (true, format!("ok {}", it.to_sexp(&v))),
            Err(e) => (false, format!("error {}{}", e, more)),
        }
    };
    let (ok, line) = shown(r);
    let _ = writeln!(out, "strict {}", line);
    if !ok {
        for (l, m) in locales.iter().zip(strict) {
            let _ = writeln!(out, "in {} {}", l, m);
        }
    }
    if failed && it.dialects.is_some() {
        it.set_lenient(Some(Level::Warning));
        let r = it.parse(config, start, text, 0).expect("cross case");
        it.set_lenient(None);
        let notes: Vec<String> = r.diagnostics.iter().map(|d| format!("note {} {} {}\n", d.level, d.loc.start, d.message)).collect();
        if !notes.is_empty() {
            let _ = write!(out, "lenient {}\n{}", shown(r).1, notes.concat());
        }
    }
    let toks: Vec<String> = it.tokenize(config, text).expect("cross case").iter().map(|t| format!("{}:{}", t.kind, t.loc)).collect();
    let _ = writeln!(out, "tokens {}", toks.join(" "));
    if !it.checked().kept.is_empty() {
        let (toks, skipped) = it.tokenize_all(config, text).expect("cross case");
        for s in skipped.iter() {
            let _ = writeln!(out, "skipped {}:{} {}", s.kind, s.loc, rt::sexp_str(&s.text));
        }
        let around: Vec<String> = toks.iter().map(|t| format!("{},{}", skipped.before(t.loc).len(), skipped.after(t.loc).len())).collect();
        let _ = writeln!(out, "around {}", around.join(" "));
        // That the parse gives them too, if it reads the whole input
        let _ = writeln!(out, "kept {}", if clean { skipped.len().to_string() } else { "-".into() });
    }
}

/// An S-expression as printed by `to_sexp`, for `pretty`
enum Sx {
    Atom(String),
    Group { open: String, close: char, items: Vec<Sx> },
}

fn sx_parse(cs: &[char], i: &mut usize) -> Vec<Sx> {
    let mut items = Vec::new();
    while *i < cs.len() {
        let c = cs[*i];
        match c {
            ' ' | '\n' => *i += 1,
            ')' | ']' | '}' => return items,
            '(' | '[' | '{' | '#' if c != '#' || cs.get(*i + 1) == Some(&'(') => {
                let open: String = if c == '#' { "#(".into() } else { c.to_string() };
                *i += open.len();
                let close = match c {
                    '[' => ']',
                    '{' => '}',
                    _ => ')',
                };
                let inner = sx_parse(cs, i);
                *i += 1;
                items.push(Sx::Group { open, close, items: inner });
            }
            '"' => {
                let start = *i;
                *i += 1;
                while *i < cs.len() && cs[*i] != '"' {
                    if cs[*i] == '\\' {
                        *i += 1;
                    }
                    *i += 1;
                }
                *i += 1;
                items.push(Sx::Atom(cs[start..(*i).min(cs.len())].iter().collect()));
            }
            _ => {
                let start = *i;
                while *i < cs.len() && !matches!(cs[*i], ' ' | '\n' | '(' | ')' | '[' | ']' | '{' | '}') {
                    *i += 1;
                }
                items.push(Sx::Atom(cs[start..*i].iter().collect()));
            }
        }
    }
    items
}

fn sx_flat(s: &Sx, out: &mut String) {
    match s {
        Sx::Atom(a) => out.push_str(a),
        Sx::Group { open, close, items } => {
            out.push_str(open);
            for (k, x) in items.iter().enumerate() {
                if k > 0 {
                    out.push(' ');
                }
                sx_flat(x, out);
            }
            out.push(*close);
        }
    }
}

fn sx_layout(s: &Sx, col: usize, lay: &Layout, out: &mut String) {
    let mut flat = String::new();
    sx_flat(s, &mut flat);
    let Sx::Group { open, close, items } = s else {
        out.push_str(&flat);
        return;
    };
    if col + flat.chars().count() <= lay.width || items.is_empty() {
        out.push_str(&flat);
        return;
    }
    out.push_str(open);
    let inner = col + lay.indent;
    if lay.fill && open == "[" && items.iter().all(|x| matches!(x, Sx::Atom(_))) {
        // Atoms as many to a line as fit
        let mut at = col + 1;
        for (k, x) in items.iter().enumerate() {
            let Sx::Atom(a) = x else { unreachable!() };
            let n = a.chars().count();
            if k > 0 {
                if at + 1 + n > lay.width {
                    out.push('\n');
                    out.push_str(&" ".repeat(inner));
                    at = inner;
                } else {
                    out.push(' ');
                    at += 1;
                }
            }
            out.push_str(a);
            at += n;
        }
        out.push(*close);
        return;
    }
    let mut k = 0;
    // A constructor or record name stays on the first line
    if open != "[" {
        if let Some(Sx::Atom(a)) = items.first() {
            if !a.starts_with(':') {
                out.push_str(a);
                k = 1;
            }
        }
    }
    let mut first = k == 0;
    while k < items.len() {
        if first {
            first = false;
        } else {
            out.push('\n');
            out.push_str(&" ".repeat(inner));
        }
        // `:field value` on one line
        if let Sx::Atom(a) = &items[k] {
            if a.starts_with(':') && k + 1 < items.len() {
                out.push_str(a);
                out.push(' ');
                sx_layout(&items[k + 1], inner + a.chars().count() + 1, lay, out);
                k += 2;
                continue;
            }
        }
        sx_layout(&items[k], inner, lay, out);
        k += 1;
    }
    out.push(*close);
}

/// Break an S-expression from `to_sexp` over several lines when it is wider than `width`.
pub fn pretty(sexp: &str, width: usize) -> String {
    pretty_with(sexp, &Layout { width, ..Layout::default() })
}

/// Lay out an S-expression from `to_sexp`: a form, record or list stays on one line if it fits
/// within the width from where it starts; otherwise its items go on their own lines, indented
/// by `l.indent` spaces (a constructor or record name stays on the first line, and `:field value`
/// stays together). With `l.fill`, a list of atoms only (numbers, strings, names) fills its lines
/// instead. Indent 0 puts everything on one line.
pub fn pretty_with(sexp: &str, l: &Layout) -> String {
    let lay = &Layout { width: if l.indent == 0 { usize::MAX } else { l.width }, ..*l };
    let cs: Vec<char> = sexp.chars().collect();
    let mut out = String::new();
    for (k, s) in sx_parse(&cs, &mut 0).iter().enumerate() {
        if k > 0 {
            out.push(' ');
        }
        sx_layout(s, 0, lay, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Items, Val};

    fn ints(l: &Items) -> Vec<i64> {
        l.iter().map(|v| if let Val::Int(n) = v { *n } else { unreachable!() }).collect()
    }

    /// Prepending shares the array, and never changes a list that exists already
    #[test]
    fn prepend() {
        let mut lists = vec![(Items::from(vec![]), vec![])];
        for i in 0..200i64 {
            // Often the newest list, else an older one or a tail
            let k = if i % 5 == 4 { (i as usize * 7) % lists.len() } else { lists.len() - 1 };
            let (l, mut want) = lists[k].clone();
            let (l, d) = if i % 11 == 10 && !l.is_empty() { (l.skip(1), 1) } else { (l, 0) };
            want.drain(..d);
            want.insert(0, i);
            lists.push((l.prepend(Val::Int(i)), want));
        }
        for (l, want) in &lists {
            assert_eq!(&ints(l), want);
        }
        let mut l = Items::from(vec![]);
        let mut copies = 0;
        for i in 0..10_000 {
            let m = l.prepend(Val::Int(i));
            copies += !std::rc::Rc::ptr_eq(&l.buf, &m.buf) as usize;
            l = m;
        }
        assert!(copies < 20, "{} copies", copies);
    }
}
