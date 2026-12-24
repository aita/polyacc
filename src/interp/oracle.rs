//! The definition of Pact that the tests hold the action IR against: an evaluator of the checked
//! trees (`TExpr`), as directly as the language's description in docs/DESIGN.md §3.5 puts it. It
//! shares the values and the runtime's functions with the interpreter, but nothing of `lower`.
//! With `Interp::use_oracle`, an interpreter runs this instead.

use super::rt::{self, Loc, Value};
use super::{map, Items, MapKey, Model, Res, Val};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::Tail;
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty};
use crate::grammar::{ProdAction, SlotSrc, UserAction};
use crate::ir::code::Prim;
use std::rc::Rc;

/// What an action sees: its slots, their locations and `$loc`.
struct Cx {
    slots: Vec<Val>,
    locs: Vec<Loc>,
    loc: Loc,
}

/// What the body of a function with self tail calls comes to (`Model::tail`)
enum Next {
    Return(Val),
    /// Start again with these values of these parameters
    Again(Vec<(usize, Val)>),
}

impl Model {
    pub(super) fn oracle_production(&self, p: usize, v: &[Value], l: &[Loc], loc: Loc) -> Res<Val> {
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
            TExprKind::Comp(..) => unreachable!("a function after `desugar`"),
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
                let level = self.report_level(*level, &diagnostic);
                if level != rt::Level::None {
                    let Val::Str(message) = self.eval(&args[1], cx, env)? else { unreachable!() };
                    let Val::Loc(loc) = self.eval(&args[2], cx, env)? else { unreachable!() };
                    self.reports.borrow_mut().push(rt::report(level, diagnostic, self.failure(&message, loc)));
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
            TExprKind::Fail(msg, at) => {
                let Val::Str(m) = self.eval(msg, cx, env)? else { unreachable!() };
                let Val::Loc(at) = self.eval(at, cx, env)? else { unreachable!() };
                return Err(self.failure(&m, at));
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

    /// The condition of guard `k`, on the token's value and location
    pub(super) fn oracle_guard(&self, k: usize, v: &Value, loc: Loc) -> Res<bool> {
        let cx = Cx { slots: vec![self.val(v)], locs: vec![loc], loc };
        Ok(matches!(self.eval(&self.c.guards[k].expr, &cx, &mut Vec::new())?, Val::Bool(true)))
    }

    /// The value of a token, from its text
    pub(super) fn oracle_token(&self, k: usize, text: &str, loc: Loc) -> Res<Val> {
        let cx = Cx { slots: vec![Val::str(text)], locs: vec![loc], loc };
        self.eval(&self.c.token_values[k], &cx, &mut Vec::new())
    }

    /// The value of the spec's function `f`
    pub(super) fn oracle_check(&self, f: usize, v: &Val) -> Res<Val> {
        self.call(Callee::Fun(f), std::slice::from_ref(v), rt::NO_LOC)
    }

    /// The value of an expression without free variables
    pub(super) fn oracle_closed(&self, e: &TExpr) -> Res<Val> {
        self.eval(e, &Cx { slots: vec![], locs: vec![], loc: rt::NO_LOC }, &mut Vec::new())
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
            Callee::Builtin(Builtin::IntOfBase) => match a[1] {
                Val::Int(base) => Val::Int(rt::int_of_base(&s(&a[0]), base, loc)?),
                _ => unreachable!(),
            },
            Callee::Builtin(Builtin::FloatOfHex) => Val::Float(rt::hex_float(&s(&a[0]), loc)?),
            Callee::Builtin(Builtin::Unescape) => Val::str(&rt::unescape(&s(&a[0]), loc)?),
            Callee::Builtin(Builtin::ListLength) if matches!(a[0], Val::Str(_)) => rt::string_prim(Prim::StrLen, &[&a[0]]),
            Callee::Builtin(
                b @ (Builtin::Contains
                | Builtin::StartsWith
                | Builtin::EndsWith
                | Builtin::Slice
                | Builtin::Replace
                | Builtin::Trim
                | Builtin::TrimStart
                | Builtin::TrimEnd
                | Builtin::ToLower
                | Builtin::ToUpper
                | Builtin::Split
                | Builtin::Join
                | Builtin::IntToFloat
                | Builtin::StringOfFloat),
            ) => {
                let p = match b {
                    Builtin::Contains => Prim::StrContains,
                    Builtin::StartsWith => Prim::StartsWith,
                    Builtin::EndsWith => Prim::EndsWith,
                    Builtin::Slice => Prim::Slice,
                    Builtin::Replace => Prim::Replace,
                    Builtin::Trim => Prim::Trim,
                    Builtin::TrimStart => Prim::TrimStart,
                    Builtin::TrimEnd => Prim::TrimEnd,
                    Builtin::ToLower => Prim::ToLower,
                    Builtin::ToUpper => Prim::ToUpper,
                    Builtin::Split => Prim::Split,
                    Builtin::Join => Prim::JoinWith,
                    Builtin::IntToFloat => Prim::IntToFloat,
                    _ => Prim::FloatToStr,
                };
                rt::string_prim(p, &a.iter().collect::<Vec<_>>())
            }
            Callee::Builtin(Builtin::First | Builtin::Last | Builtin::Remove) => unreachable!("replaced by then"),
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
            Callee::Builtin(Builtin::SameStart) => match (&a[0], &a[1]) {
                (Val::Loc(l), Val::Loc(m)) => Val::Bool(l.start == m.start),
                _ => unreachable!(),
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
            Callee::Builtin(Builtin::Quote) => Val::str(&rt::quote(&s(&a[0]))),
            Callee::Builtin(Builtin::Trace) => {
                self.trace_value(&a[0], loc);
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
