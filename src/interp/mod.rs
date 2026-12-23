//! `polyacc run`: parse input with a spec without generating code.
//!
//! The parsing machinery is the Rust backend's runtime itself (`rt`), so lexing, LR parsing,
//! error recovery, repairs, GLR and error messages behave exactly like the generated parsers.
//! Only the actions differ: instead of compiled code, they evaluate the checked actions
//! (`TExpr`) over dynamic values (`Val`). `to_sexp` prints values in the canonical form of
//! the generated parsers' `to_sexp`, so the outputs can be compared with theirs.

mod cst;
pub mod json;
mod map;
mod rt;

pub use json::{Json, Layout};

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use crate::ast::{BinOp, UnOp};
use crate::elab::tail::Tail;
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert, TestExpectInfo};
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants};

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
        let all = |a: &[Val], b: &[Val]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.equals(y));
        match (self, other) {
            (Val::Unit, Val::Unit) => true,
            (Val::Bool(a), Val::Bool(b)) => a == b,
            (Val::Int(a), Val::Int(b)) => a == b,
            (Val::Float(a), Val::Float(b)) => a == b,
            (Val::Str(a), Val::Str(b)) => a == b,
            (Val::Loc(a), Val::Loc(b)) => a == b,
            (Val::List(a), Val::List(b)) => all(a, b),
            (Val::Tuple(a), Val::Tuple(b)) => all(a, b),
            (Val::Option(a), Val::Option(b)) => match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => a.equals(b),
                _ => false,
            },
            (Val::Ctor { ty: t1, ctor: c1, args: a1, .. }, Val::Ctor { ty: t2, ctor: c2, args: a2, .. }) => t1 == t2 && c1 == c2 && all(a1, a2),
            (Val::Record { ty: t1, fields: f1 }, Val::Record { ty: t2, fields: f2 }) => t1 == t2 && all(f1, f2),
            (Val::Map(a), Val::Map(b)) => {
                let (a, b) = (a.entries(), b.entries());
                a.len() == b.len() && a.iter().zip(&b).all(|((k1, v1), (k2, v2))| k1 == k2 && v1.equals(v2))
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
    externs: RefCell<HashMap<String, ExternFn>>,
    /// Field names of `SyntaxError`, in declaration order
    error_fields: Vec<String>,
    /// While tracing, the values of `trace(e)`, written between the steps; else they go to stderr
    log: RefCell<Option<Vec<String>>>,
    /// Values carry their concrete syntax trees (`keep_trees`)
    trees: std::cell::Cell<bool>,
    /// The tree of the last parse
    tree: RefCell<Option<Rc<cst::Tree>>>,
    /// The first extern a run called that `polyacc run` has no implementation of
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

/// What an action sees: its slots, their locations and `$loc`.
struct Cx {
    slots: Vec<Val>,
    locs: Vec<Loc>,
    loc: Loc,
}

type Res<T> = Result<T, ActionError>;

/// What the body of a function with self tail calls comes to (`Model::tail`)
enum Next {
    Return(Val),
    /// Start again with these values of these parameters
    Again(Vec<(usize, Val)>),
}

impl Model {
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
        panic!("polyacc run: unexpected value on the stack")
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
        Ok(match &self.g.prods[p].action {
            ProdAction::Accept => Val::Unit,
            ProdAction::Identity => self.val(&v[0]),
            ProdAction::OptNone => Val::Option(None),
            ProdAction::OptSome => Val::Option(Some(Rc::new(self.val(&v[0])))),
            ProdAction::ListEmpty => Val::List(Items::from(Vec::new())),
            ProdAction::BuilderNil => Val::Builder(None),
            ProdAction::BuilderSingle => Val::Builder(Some(Rc::new((self.val(&v[0]), Val::Builder(None))))),
            ProdAction::BuilderCons { list, elem } => Val::Builder(Some(Rc::new((self.val(&v[*elem]), self.val(&v[*list]))))),
            ProdAction::ListFreeze => {
                let mut items = Vec::new();
                let mut b = self.val(&v[0]);
                while let Val::Builder(Some(node)) = b {
                    items.push(node.0.clone());
                    b = node.1.clone();
                }
                items.reverse();
                Val::List(Items::from(items))
            }
            ProdAction::User(ua) => self.user_action(ua, v, l, loc)?,
        })
    }

    fn user_action(&self, ua: &UserAction, v: &[Value], l: &[Loc], loc: Loc) -> Res<Val> {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut cx = Cx { slots: Vec::new(), locs: Vec::new(), loc };
        for src in &ua.slots {
            match src {
                SlotSrc::Rhs(j) => {
                    cx.slots.push(self.val(&v[*j]));
                    cx.locs.push(l[*j]);
                }
                SlotSrc::Inline(inner) => {
                    let il = rt::range_loc(l, inner.range.0, inner.range.1, loc);
                    cx.slots.push(self.user_action(inner, v, l, il)?);
                    cx.locs.push(il);
                }
            }
        }
        self.eval(&alt.action, &cx, &mut Vec::new())
    }

    fn eval(&self, e: &TExpr, cx: &Cx, env: &mut Vec<(String, Val)>) -> Res<Val> {
        let many = |es: &[TExpr], env: &mut Vec<(String, Val)>| -> Res<Rc<[Val]>> {
            let mut out = Vec::with_capacity(es.len());
            for x in es {
                out.push(self.eval(x, cx, env)?);
            }
            Ok(Rc::from(out))
        };
        Ok(match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(x)) => env.iter().rev().find(|(n, _)| n == x).expect("unbound local after type checking").1.clone(),
            TExprKind::Int(n) => Val::Int(*n),
            TExprKind::Float(f) => Val::Float(*f),
            TExprKind::Str(s) => Val::str(s),
            TExprKind::Bool(b) => Val::Bool(*b),
            TExprKind::Unit => Val::Unit,
            TExprKind::Ctor { ty, ctor, args } => {
                let args = many(args, env)?;
                // A constructor's own `loc: loc` field is its location (as in the generated parsers)
                let own = match &self.c.types.ctor(*ty, *ctor).payload {
                    Payload::Record(fs) => fs.iter().position(|f| f.name == "loc" && f.ty == Ty::Loc),
                    _ => None,
                };
                let loc = match own.map(|j| &args[j]) {
                    Some(Val::Loc(l)) => *l,
                    _ => cx.loc,
                };
                Val::Ctor { ty: *ty, ctor: *ctor, args, loc }
            }
            TExprKind::Record { ty, fields } => Val::Record { ty: *ty, fields: many(fields, env)? },
            TExprKind::Field { expr, field, .. } => match self.eval(expr, cx, env)? {
                Val::Record { fields, .. } => fields[*field].clone(),
                _ => unreachable!("field of a non-record"),
            },
            TExprKind::Tuple(es) => Val::Tuple(many(es, env)?),
            TExprKind::List(es) => Val::List(many(es, env)?.iter().cloned().collect()),
            TExprKind::Cons(h, t) => {
                let h = self.eval(h, cx, env)?;
                let Val::List(t) = self.eval(t, cx, env)? else { unreachable!() };
                Val::List(t.prepend(h))
            }
            TExprKind::Append(a, b) => {
                let Val::List(a) = self.eval(a, cx, env)? else { unreachable!() };
                let Val::List(b) = self.eval(b, cx, env)? else { unreachable!() };
                Val::List(a.iter().chain(b.iter()).cloned().collect())
            }
            TExprKind::None => Val::Option(None),
            TExprKind::Some(x) => Val::Option(Some(Rc::new(self.eval(x, cx, env)?))),
            TExprKind::Call(Callee::Report(level), args) => {
                // The message and the location are evaluated only if the report is kept
                let diagnostic = match self.eval(&args[0], cx, env)? {
                    Val::Option(Some(d)) => Some((*d).clone()),
                    _ => None,
                };
                let over = match &diagnostic {
                    Some(Val::Ctor { ctor, .. }) => self.levels.borrow()[*ctor],
                    _ => None,
                };
                let mut level = over.unwrap_or(rt_level(*level));
                if level == Level::Warning && self.werror.get() {
                    level = Level::Error;
                }
                if level != Level::None {
                    let Val::Str(message) = self.eval(&args[1], cx, env)? else { unreachable!() };
                    let Val::Loc(loc) = self.eval(&args[2], cx, env)? else { unreachable!() };
                    self.reports.borrow_mut().push(Report { level, diagnostic, message: message.to_string(), loc });
                }
                Val::Unit
            }
            TExprKind::Call(callee, args) => {
                let a = many(args, env)?;
                self.call(*callee, &a, cx.loc)?
            }
            TExprKind::Let(p, e1, e2) => {
                let v = self.eval(e1, cx, env)?;
                let depth = env.len();
                let ok = matches(p, &v, env);
                debug_assert!(ok, "refutable `let` after type checking");
                let r = self.eval(e2, cx, env);
                env.truncate(depth);
                r?
            }
            TExprKind::If(c, t, f) => match self.eval(c, cx, env)? {
                Val::Bool(true) => self.eval(t, cx, env)?,
                _ => self.eval(f, cx, env)?,
            },
            TExprKind::Match(scrut, arms) => {
                let v = self.eval(scrut, cx, env)?;
                let depth = env.len();
                for arm in arms {
                    if matches(&arm.pat, &v, env) {
                        let take = match &arm.guard {
                            None => true,
                            Some(g) => match self.eval(g, cx, env) {
                                Ok(Val::Bool(b)) => b,
                                Ok(_) => unreachable!(),
                                Err(e) => {
                                    env.truncate(depth);
                                    return Err(e);
                                }
                            },
                        };
                        if take {
                            let r = self.eval(&arm.body, cx, env);
                            env.truncate(depth);
                            return r;
                        }
                    }
                    env.truncate(depth);
                }
                unreachable!("non-exhaustive match after type checking")
            }
            TExprKind::Binary(op, a, b) => {
                let a = self.eval(a, cx, env)?;
                match op {
                    BinOp::And => match a {
                        Val::Bool(false) => a,
                        _ => self.eval(b, cx, env)?,
                    },
                    BinOp::Or => match a {
                        Val::Bool(true) => a,
                        _ => self.eval(b, cx, env)?,
                    },
                    BinOp::Eq => Val::Bool(a.equals(&self.eval(b, cx, env)?)),
                    BinOp::Ne => Val::Bool(!a.equals(&self.eval(b, cx, env)?)),
                    _ => match (a, self.eval(b, cx, env)?) {
                        (Val::Int(x), Val::Int(y)) => match op {
                            BinOp::Lt => Val::Bool(x < y),
                            BinOp::Le => Val::Bool(x <= y),
                            BinOp::Gt => Val::Bool(x > y),
                            BinOp::Ge => Val::Bool(x >= y),
                            _ => Val::Int(rt::int_op(*op, x, y, cx.loc)?),
                        },
                        _ => unreachable!("integer operator on other values"),
                    },
                }
            }
            TExprKind::Unary(op, a) => match self.eval(a, cx, env)? {
                Val::Int(x) => Val::Int(if *op == UnOp::Neg { x.wrapping_neg() } else { !x }),
                _ => unreachable!(),
            },
            TExprKind::Not(a) => match self.eval(a, cx, env)? {
                Val::Bool(b) => Val::Bool(!b),
                _ => unreachable!(),
            },
            TExprKind::Fail(msg) => {
                let Val::Str(m) = self.eval(msg, cx, env)? else { unreachable!() };
                return Err(rt::error(&m, cx.loc));
            }
            TExprKind::Loc(None) => Val::Loc(cx.loc),
            TExprKind::Loc(Some(i)) => Val::Loc(cx.locs[*i]),
        })
    }

    /// Run the body of a function with self tail calls up to its value or its next call of itself.
    /// The variables bound on the way stay in `env`.
    fn tail(&self, body: &Tail, cx: &Cx, env: &mut Vec<(String, Val)>) -> Res<Next> {
        let mut t = body;
        loop {
            t = match t {
                Tail::Return(e) => return self.eval(e, cx, env).map(Next::Return),
                Tail::Again(args) => {
                    let args = args.iter().map(|(i, a)| Ok((*i, self.eval(a, cx, env)?))).collect::<Res<_>>()?;
                    return Ok(Next::Again(args));
                }
                Tail::Let(p, e1, e2) => {
                    let v = self.eval(e1, cx, env)?;
                    let ok = matches(p, &v, env);
                    debug_assert!(ok, "refutable `let` after type checking");
                    e2
                }
                Tail::If(c, a, b) => match self.eval(c, cx, env)? {
                    Val::Bool(true) => a,
                    _ => b,
                },
                Tail::Match(scrut, arms) => {
                    let v = self.eval(scrut, cx, env)?;
                    let depth = env.len();
                    let mut taken = None;
                    for arm in arms {
                        if matches(&arm.pat, &v, env)
                            && match &arm.guard {
                                None => true,
                                Some(g) => matches!(self.eval(g, cx, env)?, Val::Bool(true)),
                            }
                        {
                            taken = Some(&arm.body);
                            break;
                        }
                        env.truncate(depth);
                    }
                    taken.expect("non-exhaustive match after type checking")
                }
            };
        }
    }

    fn states(&self) -> Vec<Val> {
        self.states.borrow().downcast_ref::<Vec<Val>>().expect("the states of the handlers").clone()
    }

    /// The guard of hidden terminal `t`, on the token's value and location
    fn guard(&self, t: usize, v: &Value, loc: Loc) -> Res<bool> {
        let (_, k) = self.g.terminals[t].guarded.expect("a hidden terminal");
        let cx = Cx { slots: vec![self.val(v)], locs: vec![loc], loc };
        Ok(matches!(self.eval(&self.c.guards[k].expr, &cx, &mut Vec::new())?, Val::Bool(true)))
    }

    fn call(&self, callee: Callee, a: &[Val], loc: Loc) -> Res<Val> {
        let s = |v: &Val| match v {
            Val::Str(s) => s.clone(),
            _ => unreachable!(),
        };
        let list = |v: &Val| match v {
            Val::List(l) => l.clone(),
            _ => unreachable!(),
        };
        Ok(match callee {
            Callee::Op { effect, op } => {
                // Run the clause on the arguments and the current state, and keep the new state
                let h = self.c.effects[effect].handler.expect("handled after checking");
                let handler = &self.c.handlers[h];
                let mut env = vec![(handler.state.clone(), self.states()[h].clone())];
                env.extend(handler.clauses[op].params.iter().cloned().zip(a.iter().cloned()));
                let cx = Cx { slots: vec![], locs: vec![], loc };
                let Val::Tuple(r) = self.eval(&handler.clauses[op].body, &cx, &mut env)? else { unreachable!() };
                let mut states = self.states();
                states[h] = r[1].clone();
                *self.states.borrow_mut() = rt::value(states);
                r[0].clone()
            }
            Callee::Report(_) => unreachable!("reports are evaluated in eval"),
            Callee::Builtin(Builtin::IntOfString) => Val::Int(rt::int_of_string(&s(&a[0]), loc)?),
            Callee::Builtin(Builtin::MapEmpty) => Val::Map(map::Map::new()),
            Callee::Builtin(b @ (Builtin::MapGet | Builtin::MapSet | Builtin::MapRemove)) => {
                let Val::Map(m) = &a[0] else { unreachable!() };
                let k = MapKey::of(&a[1]);
                match b {
                    Builtin::MapGet => Val::Option(m.get(&k).map(Rc::new)),
                    Builtin::MapSet => Val::Map(m.set(k, a[2].clone())),
                    _ => Val::Map(m.remove(&k)),
                }
            }
            Callee::Builtin(Builtin::FloatOfString) => Val::Float(rt::float_of_string(&s(&a[0]), loc)?),
            Callee::Builtin(Builtin::StringOfInt) => match a[0] {
                Val::Int(n) => Val::str(&n.to_string()),
                _ => unreachable!(),
            },
            Callee::Builtin(Builtin::StringConcat) => Val::str(&list(&a[0]).iter().map(s).collect::<Vec<_>>().concat()),
            Callee::Builtin(Builtin::ListRev) => Val::List(list(&a[0]).iter().rev().cloned().collect()),
            Callee::Builtin(Builtin::ListLength) => Val::Int(list(&a[0]).len() as i64),
            Callee::Builtin(Builtin::LocOf) => match &a[0] {
                Val::Ctor { loc, .. } => Val::Loc(*loc),
                _ => unreachable!("loc_of of a non-variant value"),
            },
            Callee::Builtin(Builtin::At) => match (&a[0], &a[1]) {
                (Val::Loc(l), Val::Ctor { ty, ctor, args, .. }) => {
                    // A constructor's own `loc: loc` field is its location: replaced too
                    let mut args = args.clone();
                    if let Payload::Record(fs) = &self.c.types.ctor(*ty, *ctor).payload {
                        if let Some(j) = fs.iter().position(|f| f.name == "loc" && f.ty == Ty::Loc) {
                            let mut v = args.to_vec();
                            v[j] = Val::Loc(*l);
                            args = Rc::from(v);
                        }
                    }
                    Val::Ctor { ty: *ty, ctor: *ctor, args, loc: *l }
                }
                _ => unreachable!("at of a non-variant value"),
            },
            Callee::Builtin(Builtin::Chars) => Val::List(s(&a[0]).chars().map(|c| Val::str(c.encode_utf8(&mut [0; 4]))).collect()),
            Callee::Builtin(Builtin::CharCode) => Val::Int(s(&a[0]).chars().next().map_or(-1, |c| c as i64)),
            Callee::Builtin(Builtin::CharOf) => match a[0] {
                Val::Int(n) => Val::str(&u32::try_from(n).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}').to_string()),
                _ => unreachable!(),
            },
            Callee::Builtin(Builtin::Trace) => {
                let mut s = String::new();
                self.sexp(&a[0], &mut s);
                let line = format!("{}: {}", loc, s);
                match self.log.borrow_mut().as_mut() {
                    Some(log) => log.push(line),
                    None => crate::report!("trace {}", line),
                }
                a[0].clone()
            }
            Callee::Extern(i) => self.call_extern(i, a, loc)?,
            Callee::Fun(f) => {
                // A function sees its parameters only; errors are reported at the caller's `$loc`
                let fun = &self.c.funs[f];
                let mut env: Vec<(String, Val)> = fun.params.iter().map(|(n, _)| n.clone()).zip(a.iter().cloned()).collect();
                let cx = Cx { slots: vec![], locs: vec![], loc };
                let Some(l) = &fun.looped else { return self.eval(&fun.body, &cx, &mut env) };
                loop {
                    match self.tail(&l.body, &cx, &mut env)? {
                        Next::Return(v) => return Ok(v),
                        Next::Again(args) => {
                            env.truncate(fun.params.len());
                            for (i, v) in args {
                                env[i].1 = v;
                            }
                        }
                    }
                }
            }
        })
    }

    fn call_extern(&self, i: usize, a: &[Val], loc: Loc) -> Res<Val> {
        let name = &self.c.externs[i].name;
        match self.externs.borrow().get(name) {
            Some(f) => f(a).map_err(|m| rt::error(&m, loc)),
            None => {
                self.missing_extern.borrow_mut().get_or_insert_with(|| name.clone());
                Err(rt::error(&format!("extern `{}` is not available in `polyacc run`", name), loc))
            }
        }
    }

    /// A token's value, from its text
    fn convert(&self, kind: usize, text: &str, loc: Loc) -> Option<Res<Value>> {
        let tok = self.c.tokens.get(kind.checked_sub(crate::grammar::FIRST_TOKEN)?)?;
        let v = match tok.convert.as_ref()? {
            Convert::Identity => Ok(Val::str(text)),
            Convert::Builtin(Builtin::IntOfString) => rt::int_of_string(text, loc).map(Val::Int),
            Convert::Builtin(Builtin::FloatOfString) => rt::float_of_string(text, loc).map(Val::Float),
            Convert::Builtin(b) => panic!("unexpected conversion {:?}", b),
            Convert::Extern(i) => self.call_extern(*i, &[Val::str(text)], loc),
        };
        Some(v.map(rt::value))
    }

    /// `v` as JSON (`polyacc run --json`):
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

/// Match `v` against `p`, pushing the bindings onto `env`.
fn matches(p: &TPat, v: &Val, env: &mut Vec<(String, Val)>) -> bool {
    match (p, v) {
        (TPat::Wild | TPat::Unit, _) => true,
        (TPat::Var(x), _) => {
            env.push((x.clone(), v.clone()));
            true
        }
        (TPat::As(x, inner), _) => {
            env.push((x.clone(), v.clone()));
            matches(inner, v, env)
        }
        (TPat::Int(n), Val::Int(m)) => n == m,
        (TPat::Str(s), Val::Str(t)) => **s == **t,
        (TPat::Bool(b), Val::Bool(c)) => b == c,
        (TPat::Tuple(ps), Val::Tuple(vs)) => ps.iter().zip(vs.iter()).all(|(p, v)| matches(p, v, env)),
        (TPat::Ctor { ctor, args, .. }, Val::Ctor { ctor: c, args: vs, .. }) => ctor == c && args.iter().zip(vs.iter()).all(|(p, v)| matches(p, v, env)),
        (TPat::Record { fields, .. }, Val::Record { fields: vs, .. }) => fields.iter().zip(vs.iter()).all(|(p, v)| matches(p, v, env)),
        (TPat::Nil, Val::List(vs)) => vs.is_empty(),
        (TPat::Cons(h, t), Val::List(vs)) => {
            !vs.is_empty() && matches(h, &vs[0], env) && matches(t, &Val::List(vs.skip(1)), env)
        }
        (TPat::None, Val::Option(o)) => o.is_none(),
        (TPat::Some(inner), Val::Option(Some(x))) => matches(inner, x, env),
        _ => false,
    }
}


/// A piece of a spec's Pact code, for `Interp::eval`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Code {
    /// A `fn`; its arguments are the values
    Function(usize),
    /// The action of alternative `alt` of a rule; the values and locations are those of its slots
    Action { rule: usize, alt: usize },
    /// The guard of a hidden terminal (an index into `Checked::guards`); one value and location, the token's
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
    pub value: Option<Val>,
    pub errors: Vec<SyntaxError>,
    pub accepted: bool,
    /// What the start rule's `#[check]` function reports, in the order it reports it
    pub diagnostics: Vec<Report>,
    /// The handlers' states at the end of an accepted parse, in the order of their declarations
    pub states: Vec<Val>,
}

/// The configuration number of feature settings `name` / `name=value`; unset features take
/// their first value (booleans: off).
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
            let Some(v) = value else { return Err(format!("give feature `{}` a value: {}", name, f.values.join(" | "))) };
            match f.values.iter().position(|x| x == v) {
                Some(k) => k,
                None => return Err(format!("feature `{}` has no value `{}` (values: {})", name, v, f.values.join(" | "))),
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
    /// With effects or guards
    fx: Option<rt::fx::Fx>,
    /// The initial states that replace the declared ones (`set_state`)
    initial: RefCell<HashMap<usize, Val>>,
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
        let m = Rc::new(Model {
            c,
            g,
            externs: RefCell::new(HashMap::new()),
            error_fields,
            log: RefCell::new(None),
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
        let fx = m.c.has_effects().then(|| {
            let mg = m.clone();
            rt::fx::Fx {
                current: m.states.clone(),
                guard: Box::new(move |t, v, loc| mg.guard(t, v, loc)),
                base: m.g.terminals.iter().map(|t| t.guarded.map(|(base, _)| base)).collect(),
                steps: v.tables.iter().map(|(_, t)| t.steps.clone()).collect(),
            }
        });
        let sh = rt::shared(&m.c, &m.g, &v, actions, fx.as_ref().map(|f| f.current.clone()));
        let tables = v.tables.iter().enumerate().map(|(i, (_, t))| rt::parse_tables(&m.c, i, t, &sh)).collect();
        let mc = m.clone();
        let convert: &'static rt::ConvertImpl = Box::leak(Box::new(Box::new(move |k: usize, s: &str, l: Loc| mc.convert(k, s, l)) as rt::ConvertImpl));
        let lexers = if m.c.lexers.is_empty() { vec![] } else { rt::lex_tables(&m.c, convert) };
        let lex_by_config = m.c.lexer_by_config.clone();
        Interp { m, tables, by_config: v.by_config, lexers, lex_by_config, starts, fx, initial: RefCell::new(HashMap::new()) }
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
        let v = self.m.eval(&e, &Cx { slots: vec![], locs: vec![], loc: NO_LOC }, &mut Vec::new()).map_err(|e| e.message)?;
        self.set_state(handler, v)
    }

    /// The states a parse starts with. An initial value that raises an error fails the parse.
    fn initial_states(&self) -> Result<Vec<Val>, SyntaxError> {
        let cx = Cx { slots: vec![], locs: vec![], loc: NO_LOC };
        let state = |(i, h): (usize, &crate::elab::effects::HandlerInfo)| match self.initial.borrow().get(&i) {
            Some(v) => Ok(v.clone()),
            None => self.m.eval(&h.init, &cx, &mut Vec::new()),
        };
        self.m.c.handlers.iter().enumerate().map(state).collect::<Res<Vec<Val>>>().map_err(|e| SyntaxError { loc: e.loc, message: e.message, expected: vec![], found: String::new() })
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

    /// The configuration number of feature settings `name` / `name=value`; unset features take
    /// their first value (booleans: off).
    pub fn config(&self, settings: &[String]) -> Result<usize, String> {
        config(&self.m.c, settings)
    }

    /// Names of the start rules
    pub fn starts(&self) -> Vec<&str> {
        self.starts.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn start(&self, config: usize, start: &str) -> Result<(rt::ParseTables, usize, usize), String> {
        let Some(&(_, state)) = self.starts.iter().find(|(n, _)| n == start) else {
            return Err(format!("`{}` is not a start rule (start rules: {})", start, self.starts().join(", ")));
        };
        let i = self.by_config.get(config).copied().unwrap_or(0);
        Ok((self.tables[i], state, i))
    }

    /// Split the input into tokens; the last is the end of input.
    pub fn tokenize<'t>(&self, config: usize, text: &'t str) -> Result<Vec<Token<'t>>, String> {
        if self.lexers.is_empty() {
            return Err("the spec has no lexer: its tokens come from an external lexer".into());
        }
        Ok(rt::tokenize(self.lexers[self.lex_by_config.get(config).copied().unwrap_or(0)], text))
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

    /// Parse, stopping at the first error, without the `#[check]` function.
    pub fn parse_unchecked(&self, config: usize, start: &str, text: &str) -> Result<Result<Val, SyntaxError>, String> {
        let (t, state, i) = self.start(config, start)?;
        let toks = self.tokenize(config, text)?;
        if let Some(fx) = &self.fx {
            let m = match self.initial_states() {
                Ok(s) => rt::fx::Machine::new(fx, i, t, state, rt::value(s)),
                Err(e) => return Ok(Err(e)),
            };
            return Ok(rt::fx::run(m, toks).map(|v| self.result(&v)));
        }
        Ok(rt::run(t, self.m.c.glr, state, toks).map(|v| self.result(&v)))
    }

    /// Parse, stopping at the first error or error-level report of the `#[check]` function
    /// (an error with the report's message).
    pub fn parse(&self, config: usize, start: &str, text: &str) -> Result<Result<Val, SyntaxError>, String> {
        let v = match self.parse_unchecked(config, start, text)? {
            Ok(v) => v,
            Err(e) => return Ok(Err(e)),
        };
        Ok(match self.check(start, &v).into_iter().find(|r| r.level == Level::Error) {
            Some(r) => Err(SyntaxError { loc: r.loc, message: r.message, expected: vec![], found: String::new() }),
            None => Ok(v),
        })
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
        let r = self.m.call(Callee::Fun(f), std::slice::from_ref(v), NO_LOC);
        let mut out = std::mem::take(&mut *self.m.reports.borrow_mut());
        if let Err(e) = r {
            out.push(Report { level: Level::Error, diagnostic: None, message: e.message, loc: e.loc });
        }
        out
    }

    /// Evaluate a piece of the spec's code by itself, at `$loc` = `loc` and with the handlers in
    /// `states` (one for each). The values must have the types the code expects. What `trace` prints
    /// is dropped. For tests that compare the evaluation of Pact with another (tests/lean.rs).
    pub fn eval(&self, code: Code, values: &[Val], locs: &[Loc], loc: Loc, states: Vec<Val>) -> Evaluation {
        let m = &self.m;
        *m.states.borrow_mut() = rt::value(states);
        m.reports.borrow_mut().clear();
        *m.log.borrow_mut() = Some(Vec::new());
        let expr = |e: &TExpr| m.eval(e, &Cx { slots: values.to_vec(), locs: locs.to_vec(), loc }, &mut Vec::new());
        let value = match code {
            Code::Function(f) => m.call(Callee::Fun(f), values, loc),
            Code::Action { rule, alt } => expr(&m.c.rules[rule].alts[alt].action),
            Code::Guard(k) => expr(&m.c.guards[k].expr),
            Code::Initial(h) => expr(&m.c.handlers[h].init),
        };
        *m.log.borrow_mut() = None;
        Evaluation { value, reports: std::mem::take(&mut *m.reports.borrow_mut()), states: m.states() }
    }

    /// Parse with error recovery (and repairs, with `#[repair]`).
    pub fn try_parse(&self, config: usize, start: &str, text: &str) -> Result<Outcome, String> {
        let (t, state, i) = self.start(config, start)?;
        let toks = self.tokenize(config, text)?;
        let (v, errors, accepted) = match &self.fx {
            Some(fx) => match self.initial_states() {
                Ok(s) => rt::fx::run_recover(rt::fx::Machine::new(fx, i, t, state, rt::value(s)), toks),
                Err(e) => (None, vec![e], false),
            },
            None => rt::run_recover(t, self.m.c.glr, state, toks),
        };
        let states = if accepted { self.m.states() } else { vec![] };
        let value = v.map(|v| self.result(&v));
        let diagnostics = value.as_ref().map_or(vec![], |v| self.check(start, v));
        Ok(Outcome { value, errors, accepted, diagnostics, states })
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
        if kind == 0 {
            "end of input"
        } else {
            self.m.g.terminals[kind].shown()
        }
    }

    /// A value on the stack, in S-expression form
    fn stack_sexp(&self, v: &Value) -> String {
        let mut out = String::new();
        self.m.sexp(&self.m.val(v), &mut out);
        out
    }

    /// Parse step by step with the checkpoint API, writing one line per step: tokens read,
    /// shifts, reductions with the value they compute, errors and recovery. With `items`, the
    /// LR(0) kernel items of each state entered are written too. Returns whether the input was
    /// accepted without errors. Not available for GLR parsers.
    pub fn trace(&self, config: usize, start: &str, text: &str, items: bool, out: &mut String) -> Result<bool, String> {
        *self.m.log.borrow_mut() = Some(Vec::new());
        let r = self.trace_steps(config, start, text, items, out);
        *self.m.log.borrow_mut() = None;
        r
    }

    fn trace_steps(&self, config: usize, start: &str, text: &str, items: bool, out: &mut String) -> Result<bool, String> {
        if self.m.c.glr {
            return Err("tracing is not available for GLR parsers".into());
        }
        let (t, state, i) = self.start(config, start)?;
        let mut toks = self.tokenize(config, text)?.into_iter();
        let mut last = match self.initial_states() {
            Ok(s) => s,
            Err(e) => {
                let _ = writeln!(out, "reject  {}", e);
                return Ok(false);
            }
        };
        let none = rt::fx::Fx::none(self.tables.len());
        let mut m = rt::fx::Machine::new(self.fx.as_ref().unwrap_or(&none), i, t, state, rt::value(last.clone()));
        let show_state = |env: &rt::Env<'_>, out: &mut String| {
            let _ = writeln!(out, "  state {}", env.state());
            if items {
                for it in env.items(None) {
                    let _ = writeln!(out, "    {}", it);
                }
            }
        };
        if let Checkpoint::InputNeeded(env) = &m.cp {
            show_state(env, out);
        }
        loop {
            // The states that the last step changed. A step may both reduce and, for the state it
            // leads to, evaluate guards: the changes of both are printed before the guards.
            if self.fx.is_some() {
                let now = self.m.states();
                for (h, (a, b)) in self.m.c.handlers.iter().zip(last.iter().zip(&now)) {
                    if !a.equals(b) {
                        let _ = writeln!(out, "effect  {} = {}", h.name, self.to_sexp(b));
                    }
                }
                last = now;
            }
            for (k, taken) in std::mem::take(&mut m.tried) {
                let _ = writeln!(out, "guard   {} => {}", self.m.g.terminals[k].name, taken);
            }
            let cp = m.cp.clone();
            match &cp {
                Checkpoint::InputNeeded(_) => {
                    let Some(tok) = toks.next() else { return Err("the input ended before the parser finished".into()) };
                    let _ = writeln!(out, "read    {} {} at {}", self.token_name(tok.kind), rt::sexp_str(tok.text), tok.loc);
                    // A lexer error token: `offer` records its error, which no `HandlingError` reports
                    if let Some(e) = tok.value.0.downcast_ref::<SyntaxError>() {
                        let _ = writeln!(out, "error   {}", e);
                    }
                    m.offer(tok);
                }
                Checkpoint::Shifting { after, .. } => {
                    let sym = after.top().map(|e| e.symbol).unwrap_or("");
                    let _ = writeln!(out, "shift   {}", sym);
                    show_state(after, out);
                    m.resume();
                }
                Checkpoint::AboutToReduce { env, production } => {
                    let item = env.production(*production);
                    m.resume();
                    let next = &m.cp;
                    // `trace(e)` in the action
                    for line in self.m.log.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default() {
                        let _ = writeln!(out, "trace   {}", line);
                    }
                    let after = match next {
                        Checkpoint::InputNeeded(e) | Checkpoint::Shifting { before: e, .. } | Checkpoint::AboutToReduce { env: e, .. } => Some(e),
                        _ => None,
                    };
                    let rhs = item.rhs.join(" ");
                    match after.and_then(|e| e.top()) {
                        Some(top) if !matches!(next, Checkpoint::HandlingError(_)) => {
                            let _ = writeln!(out, "reduce  {} -> {}  => {}", item.lhs, rhs, self.stack_sexp(&top.value.0));
                            show_state(after.unwrap(), out);
                        }
                        _ => {
                            let _ = writeln!(out, "reduce  {} -> {}", item.lhs, rhs);
                        }
                    }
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
                    let _ = writeln!(out, "recover");
                    // Recovery first finishes a phrase the state can only reduce (default
                    // reductions), running its action: show what it logs and the errors it raises
                    let known = h.env.errors().len() + usize::from(h.error.is_some());
                    m.resume();
                    for line in self.m.log.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default() {
                        let _ = writeln!(out, "trace   {}", line);
                    }
                    let errors = match &m.cp {
                        Checkpoint::Shifting { after, .. } => after.errors(),
                        Checkpoint::Rejected { errors, .. } => errors.clone(),
                        _ => vec![],
                    };
                    for e in errors.iter().skip(known) {
                        let _ = writeln!(out, "error   {}", e);
                    }
                }
                Checkpoint::Accepted { value, errors } => {
                    let v = self.m.val(&value.0);
                    let _ = writeln!(out, "accept  {}", self.to_sexp(&v));
                    // `#[check(f)]` runs on the value, as after `try_parse`
                    let checked = self.check(start, &v);
                    for line in self.m.log.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default() {
                        let _ = writeln!(out, "trace   {}", line);
                    }
                    // The check's reports, as `polyacc run` shows them: `error[FN01] 1:9: message`
                    for r in &checked {
                        let head = format!("{}{}", r.level, self.code(r).map(|c| format!("[{}]", c)).unwrap_or_default());
                        let _ = writeln!(out, "{:<7} {}:{}: {}", head, r.loc.start.line, r.loc.start.col, r.message);
                    }
                    return Ok(errors.is_empty() && !checked.iter().any(|r| r.level == Level::Error));
                }
                Checkpoint::Rejected { error, .. } => {
                    let _ = writeln!(out, "reject  {}", error);
                    return Ok(false);
                }
            }
        }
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
        let got = self.parse(config, start, &t.input)?;
        // An extern without an implementation is not the error a `fails` test expects
        if let Some(x) = self.m.missing_extern.borrow_mut().take() {
            return Err(format!("cannot run: the actions call extern `{}`, which is not available in `polyacc test`", x));
        }
        let show = |v: &Val| pretty(&self.to_sexp(v), 100).replace('\n', "\n            ");
        match (&t.expect, got) {
            (TestExpectInfo::Value(e), Ok(v)) => {
                let cx = Cx { slots: vec![], locs: vec![], loc: NO_LOC };
                let want = self.m.eval(e, &cx, &mut Vec::new()).map_err(|e| format!("the expected value raised an error: {}", e.message))?;
                if want.equals(&v) {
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
/// parsers' test drivers print: for each (start, input), the recovering parse, its errors,
/// the strict parse and the tokens.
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
    let r = it.try_parse(config, start, text).expect("cross case");
    if r.accepted {
        let _ = writeln!(out, "accepted\nvalue {}", it.to_sexp(r.value.as_ref().unwrap()));
        for (h, s) in it.checked().handlers.iter().zip(&r.states) {
            let _ = writeln!(out, "state {} {}", h.name, it.to_sexp(s));
        }
    } else {
        out.push_str("rejected\n");
    }
    for e in &r.errors {
        let _ = writeln!(out, "error {}", it.error_sexp(e));
    }
    for d in &r.diagnostics {
        let _ = writeln!(out, "report {}", it.report_line(d));
    }
    match it.parse(config, start, text).expect("cross case") {
        Ok(v) => {
            let _ = writeln!(out, "strict ok {}", it.to_sexp(&v));
        }
        Err(e) => {
            let _ = writeln!(out, "strict error {}", e);
        }
    }
    let toks: Vec<String> = it.tokenize(config, text).expect("cross case").iter().map(|t| format!("{}:{}", t.kind, t.loc)).collect();
    let _ = writeln!(out, "tokens {}", toks.join(" "));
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
