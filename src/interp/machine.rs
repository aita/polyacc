//! Runs the action IR (`ir::code`) over dynamic values. A call of a Pact function takes registers
//! and an entry on a stack of the machine, not a frame of the host's stack, so only the memory
//! bounds the depth of a recursion.

use super::map;
use super::rt::{self, Loc};
use super::{Items, MapKey, Model, Res, Val};
use crate::ast::BinOp;
use crate::elab::types::TypeId;
use crate::ir::code::*;
use std::rc::Rc;

#[cfg(test)]
#[path = "nested.rs"]
pub mod nested;

/// Variables from this number on are constants
const CONST: u32 = 1 << 31;

/// A function ready to run: its variables are numbers of registers, which variables that are never
/// needed at once share, and its literals are constants
pub struct Proc {
    fun: Fun,
    registers: usize,
    consts: Vec<Val>,
}

pub fn procs(code: &Code) -> Vec<Proc> {
    code.funs.iter().map(Proc::new).collect()
}

impl Proc {
    pub fn new(f: &Fun) -> Proc {
        let mut a = Allocate { to: vec![0; f.vars.len()], next: 0, max: 0, consts: vec![] };
        let mut fun = f.clone();
        for p in &mut fun.params {
            a.define(&mut p.var);
        }
        a.block(&mut fun.body);
        Proc { registers: a.max as usize, consts: a.consts, fun }
    }

    pub fn params(&self) -> &[Param] {
        &self.fun.params
    }
}

struct Allocate {
    to: Vec<u32>,
    /// The first register that is free
    next: u32,
    max: u32,
    consts: Vec<Val>,
}

impl Allocate {
    fn define(&mut self, v: &mut VarId) {
        self.to[v.index()] = self.next;
        v.0 = self.next;
        self.next += 1;
        self.max = self.max.max(self.next);
    }

    fn atom(&mut self, a: &mut Atom) {
        match a {
            Atom::Var(v) => v.0 = self.to[v.index()],
            // Each use makes a new map: the versions that come from one map share its table, so using
            // two of them in turn is slow
            Atom::Lit(Lit::MapEmpty(_)) => {}
            Atom::Lit(l) => {
                self.consts.push(constant(l));
                *a = Atom::Var(VarId(CONST + self.consts.len() as u32 - 1));
            }
            Atom::Here | Atom::RhsLoc(_) => {}
        }
    }

    fn atoms(&mut self, xs: &mut [Atom]) {
        xs.iter_mut().for_each(|a| self.atom(a));
    }

    fn block(&mut self, b: &mut Block) {
        let free = self.next;
        for s in &mut b.stmts {
            match s {
                Stmt::Let { var, op } => {
                    op.atoms_mut().into_iter().for_each(|a| self.atom(a));
                    self.define(var);
                }
                Stmt::Do(op) => op.atoms_mut().into_iter().for_each(|a| self.atom(a)),
                Stmt::Unpack { pat, of } => {
                    self.atom(of);
                    self.pat(pat);
                }
                Stmt::Join { vars, end } => {
                    self.end(end);
                    // The variables of the branches are done with when these get their values
                    vars.iter_mut().for_each(|v| self.define(v));
                }
                Stmt::Report { diagnostic, detail, .. } => {
                    diagnostic.iter_mut().for_each(|a| self.atom(a));
                    self.block(detail);
                }
                Stmt::SetState { value, .. } => self.atom(value),
            }
        }
        self.end(&mut b.end);
        self.next = free;
    }

    fn pat(&mut self, p: &mut Pat) {
        if let Pat::Bind(v, _) = p {
            self.define(v);
        }
        p.parts_mut().into_iter().for_each(|p| self.pat(p));
    }

    fn end(&mut self, e: &mut End) {
        match e {
            End::Yield(xs) => self.atoms(xs),
            End::Again(xs) => xs.iter_mut().for_each(|(_, a)| self.atom(a)),
            End::Fail { message, at } => {
                self.atom(message);
                self.atom(at);
            }
            End::If { cond, then, else_ } => {
                self.atom(cond);
                self.block(then);
                self.block(else_);
            }
            End::Match(m) => {
                self.atoms(&mut m.on);
                for a in &mut m.arms {
                    let free = self.next;
                    let (first, others) = a.alts.split_first_mut().expect("an arm has a pattern");
                    first.iter_mut().for_each(|p| self.pat(p));
                    others.iter_mut().flatten().for_each(|p| self.known(p));
                    a.guard.iter_mut().for_each(|g| self.block(g));
                    self.block(&mut a.body);
                    self.next = free;
                }
            }
        }
    }

    /// A pattern whose variables the first alternative has defined
    fn known(&mut self, p: &mut Pat) {
        if let Pat::Bind(v, _) = p {
            v.0 = self.to[v.index()];
        }
        p.parts_mut().into_iter().for_each(|p| self.known(p));
    }
}

fn constant(l: &Lit) -> Val {
    match l {
        Lit::Int(n) => Val::Int(*n),
        Lit::Float(f) => Val::Float(*f),
        Lit::Bool(b) => Val::Bool(*b),
        Lit::Str(s) => Val::str(s),
        Lit::Unit => Val::Unit,
        Lit::Enum { ty, ctor } => MapKey::Enum(TypeId(*ty as u32), *ctor).val(),
        Lit::None(_) => Val::Option(None),
        Lit::Nil(_) => Val::List(Items::from(vec![])),
        Lit::MapEmpty(_) => unreachable!("no constant"),
    }
}

/// What to do with the value of a block
enum Next<'p> {
    /// Go on after a `Join` with these variables
    Join(&'p [VarId], At<'p>),
    /// Take the arm with this number, or try the next ones
    Guard(&'p Match, usize),
    Report(rt::Level, Option<Val>, At<'p>),
    /// Return from a call, to the frame of the caller; the value goes to this variable
    Return(Option<VarId>, At<'p>, Frame<'p>),
}

/// The rest of a block from a statement on
#[derive(Clone, Copy)]
struct At<'p> {
    block: &'p Block,
    stmt: usize,
}

#[derive(Clone, Copy)]
struct Frame<'p> {
    proc: &'p Proc,
    /// The number of its first register
    base: usize,
    here: Loc,
}

impl<'p> Frame<'p> {
    fn get<'a>(&'a self, a: &Atom, regs: &'a [Val]) -> &'a Val {
        match a {
            Atom::Var(v) if v.0 >= CONST => &self.proc.consts[(v.0 - CONST) as usize],
            Atom::Var(v) => &regs[self.base + v.index()],
            _ => unreachable!("a location or empty map is no register"),
        }
    }
}

/// The locations of the right-hand side of a reduction
type Rhs<'a> = &'a [Loc];

fn loc_of(a: &Atom, f: &Frame, rhs: Rhs, regs: &[Val]) -> Loc {
    match a {
        Atom::Here => f.here,
        Atom::RhsLoc(j) => rhs[*j],
        Atom::Var(_) => match f.get(a, regs) {
            Val::Loc(l) => *l,
            _ => unreachable!(),
        },
        Atom::Lit(_) => unreachable!("literals are constants"),
    }
}

fn val(a: &Atom, f: &Frame, rhs: Rhs, regs: &[Val]) -> Val {
    match a {
        Atom::Var(_) => f.get(a, regs).clone(),
        Atom::Lit(_) => Val::Map(map::Map::new()),
        _ => Val::Loc(loc_of(a, f, rhs, regs)),
    }
}

fn int(v: &Val) -> i64 {
    match v {
        Val::Int(n) => *n,
        _ => unreachable!(),
    }
}

fn str_(v: &Val) -> &Rc<str> {
    match v {
        Val::Str(s) => s,
        _ => unreachable!(),
    }
}

fn list(v: &Val) -> &Items {
    match v {
        Val::List(l) => l,
        _ => unreachable!(),
    }
}

/// Whether the value matches
fn test(p: &Pat, v: &Val) -> bool {
    let all = |ps: &[Pat], vs: &[Val]| ps.iter().zip(vs).all(|(p, v)| test(p, v));
    match (p, v) {
        (Pat::Any, _) => true,
        (Pat::Bind(_, p), _) => test(p, v),
        (Pat::Int(n), Val::Int(m)) => n == m,
        (Pat::Str(s), Val::Str(t)) => **s == **t,
        (Pat::Bool(b), Val::Bool(c)) => b == c,
        (Pat::Enum { ctor, .. }, Val::Ctor { ctor: c, .. }) => ctor == c,
        (Pat::Ctor { ctor, args, .. }, Val::Ctor { ctor: c, args: vs, .. }) => ctor == c && all(args, vs),
        (Pat::Record { fields: ps, .. }, Val::Record { fields: vs, .. }) | (Pat::Tuple(ps), Val::Tuple(vs)) => all(ps, vs),
        (Pat::List { items, rest }, Val::List(vs)) => {
            let long = if rest.is_some() { vs.len() >= items.len() } else { vs.len() == items.len() };
            long && all(items, vs) && rest.as_ref().is_none_or(|r| r.irrefutable() || test(r, &Val::List(vs.skip(items.len()))))
        }
        (Pat::None, Val::Option(o)) => o.is_none(),
        (Pat::Some(p), Val::Option(Some(x))) => test(p, x),
        _ => false,
    }
}

/// Give the variables of a pattern that matches their values
fn bind(p: &Pat, v: &Val, regs: &mut [Val]) {
    let mut all = |ps: &[Pat], vs: &[Val]| ps.iter().zip(vs).for_each(|(p, v)| bind(p, v, regs));
    match (p, v) {
        (Pat::Bind(x, p), _) => {
            regs[x.index()] = v.clone();
            bind(p, v, regs);
        }
        (Pat::Ctor { args: ps, .. }, Val::Ctor { args: vs, .. })
        | (Pat::Record { fields: ps, .. }, Val::Record { fields: vs, .. })
        | (Pat::Tuple(ps), Val::Tuple(vs)) => all(ps, vs),
        (Pat::List { items, rest }, Val::List(vs)) => {
            all(items, vs);
            if let Some(r) = rest.as_ref().filter(|r| ***r != Pat::Any) {
                bind(r, &Val::List(vs.skip(items.len())), regs);
            }
        }
        (Pat::Some(p), Val::Option(Some(x))) => bind(p, x, regs),
        _ => {}
    }
}

/// The first arm from `from` on with a pattern that matches; its variables are set
fn select<'p>(m: &'p Match, from: usize, f: &Frame, rhs: Rhs, regs: &mut [Val]) -> (usize, &'p Arm) {
    for (k, arm) in m.arms.iter().enumerate().skip(from) {
        for ps in &arm.alts {
            let is = |(p, a): (&Pat, &Atom)| p.irrefutable() || test(p, f.get(a, regs));
            if !ps.iter().zip(&m.on).all(is) {
                continue;
            }
            for (p, a) in ps.iter().zip(&m.on).filter(|(p, _)| **p != Pat::Any) {
                let v = val(a, f, rhs, regs);
                bind(p, &v, &mut regs[f.base..]);
            }
            return (k, arm);
        }
    }
    unreachable!("non-exhaustive match after type checking")
}

impl Model {
    /// The value of a function on these arguments, at a location, with the locations of the
    /// right-hand side for an action
    pub(super) fn run<'p>(&'p self, proc: &'p Proc, args: impl IntoIterator<Item = Val>, here: Loc, rhs: Rhs) -> Res<Val> {
        #[cfg(test)]
        if let (Some(policy), Some(k)) = (self.nested.get(), self.procs.iter().position(|p| std::ptr::eq(p, proc))) {
            return nested::run(self, k, policy, args.into_iter().collect(), here, rhs);
        }
        let mut regs: Vec<Val> = Vec::with_capacity(proc.registers);
        regs.extend(args);
        regs.resize(proc.registers, Val::Unit);
        let mut f = Frame { proc, base: 0, here };
        let mut next: Vec<Next<'p>> = Vec::new();
        let mut at = At { block: &proc.fun.body, stmt: 0 };
        loop {
            // The statements, up to one that branches
            let mut end = &at.block.end;
            while let Some(s) = at.block.stmts.get(at.stmt) {
                at.stmt += 1;
                match s {
                    Stmt::Let { op: Op::Call { fun, args, at: l }, .. } | Stmt::Do(Op::Call { fun, args, at: l }) => {
                        let callee = &self.procs[fun.index()];
                        let base = regs.len();
                        for a in args {
                            let v = val(a, &f, rhs, &regs);
                            regs.push(v);
                        }
                        regs.resize(base + callee.registers, Val::Unit);
                        let to = if let Stmt::Let { var, .. } = s { Some(*var) } else { None };
                        let here = loc_of(l, &f, rhs, &regs);
                        next.push(Next::Return(to, at, f));
                        f = Frame { proc: callee, base, here };
                        at = At { block: &callee.fun.body, stmt: 0 };
                        end = &at.block.end;
                    }
                    Stmt::Let { var, op } => regs[f.base + var.index()] = self.op(op, &f, rhs, &regs)?,
                    Stmt::Do(op) => drop(self.op(op, &f, rhs, &regs)?),
                    Stmt::Unpack { pat, of } => {
                        let v = val(of, &f, rhs, &regs);
                        bind(pat, &v, &mut regs[f.base..]);
                    }
                    Stmt::Join { vars, end: e } => {
                        next.push(Next::Join(vars, at));
                        end = e;
                        break;
                    }
                    Stmt::Report { level, diagnostic, detail } => {
                        let diagnostic = diagnostic.as_ref().map(|d| val(d, &f, rhs, &regs));
                        let level = self.report_level(*level, &diagnostic);
                        // The message and the location are evaluated only if the report is kept
                        if level != rt::Level::None {
                            next.push(Next::Report(level, diagnostic, at));
                            at = At { block: detail, stmt: 0 };
                            end = &at.block.end;
                        }
                    }
                    Stmt::SetState { handler, value } => self.set_current(*handler, val(value, &f, rhs, &regs)),
                }
            }
            at = match end {
                End::Fail { message, at } => return Err(self.failure(str_(f.get(message, &regs)), loc_of(at, &f, rhs, &regs))),
                End::If { cond, then, else_ } => {
                    let block = if matches!(f.get(cond, &regs), Val::Bool(true)) { then } else { else_ };
                    At { block, stmt: 0 }
                }
                End::Match(m) => self.take(m, 0, &f, rhs, &mut regs, &mut next),
                End::Again(xs) => {
                    let vs: Vec<Val> = xs.iter().map(|(_, a)| val(a, &f, rhs, &regs)).collect();
                    for ((i, _), v) in xs.iter().zip(vs) {
                        regs[f.base + i] = v;
                    }
                    At { block: &f.proc.fun.body, stmt: 0 }
                }
                // Who waits for the values
                End::Yield(xs) => match next.pop() {
                    None => return Ok(xs.first().map_or(Val::Unit, |x| val(x, &f, rhs, &regs))),
                    Some(Next::Join(vars, back)) => {
                        // One at most: nothing yields more to a join
                        if let (Some(v), Some(x)) = (vars.first(), xs.first()) {
                            regs[f.base + v.index()] = val(x, &f, rhs, &regs);
                        }
                        back
                    }
                    Some(Next::Return(to, back, caller)) => {
                        let v = xs.first().map(|x| val(x, &f, rhs, &regs));
                        regs.truncate(f.base);
                        f = caller;
                        if let (Some(x), Some(v)) = (to, v) {
                            regs[f.base + x.index()] = v;
                        }
                        back
                    }
                    Some(Next::Guard(m, k)) if matches!(f.get(&xs[0], &regs), Val::Bool(true)) => At { block: &m.arms[k].body, stmt: 0 },
                    Some(Next::Guard(m, k)) => self.take(m, k + 1, &f, rhs, &mut regs, &mut next),
                    Some(Next::Report(level, diagnostic, back)) => {
                        let e = self.failure(str_(f.get(&xs[0], &regs)), loc_of(&xs[1], &f, rhs, &regs));
                        self.reports.borrow_mut().push(rt::report(level, diagnostic, e));
                        back
                    }
                },
            };
        }
    }

    /// Go on with the first arm from `from` on that matches, or with its guard
    fn take<'p>(&self, m: &'p Match, from: usize, f: &Frame<'p>, rhs: Rhs, regs: &mut [Val], next: &mut Vec<Next<'p>>) -> At<'p> {
        let (k, arm) = select(m, from, f, rhs, regs);
        match &arm.guard {
            None => At { block: &arm.body, stmt: 0 },
            Some(g) => {
                next.push(Next::Guard(m, k));
                At { block: g, stmt: 0 }
            }
        }
    }

    fn op(&self, op: &Op, f: &Frame, rhs: Rhs, regs: &[Val]) -> Res<Val> {
        let get = |a: &Atom| val(a, f, rhs, regs);
        let loc = |a: &Atom| loc_of(a, f, rhs, regs);
        let many = |xs: &[Atom]| -> Rc<[Val]> { xs.iter().map(get).collect() };
        #[cfg(test)]
        self.fits(op, f, rhs, regs)?;
        Ok(match op {
            Op::Prim(p, xs) => self.prim(*p, xs, f, rhs, regs),
            Op::Arith(a, xs, at) => {
                let x = int(f.get(&xs[0], regs));
                let op = match a {
                    Arith::Add => BinOp::Add,
                    Arith::Sub => BinOp::Sub,
                    Arith::Mul => BinOp::Mul,
                    Arith::Neg => return Ok(Val::Int(x.wrapping_neg())),
                };
                Val::Int(rt::int_op(op, x, int(f.get(&xs[1], regs)), loc(at))?)
            }
            Op::Wide(n, _) => Val::Int(*n),
            Op::Checked(c, xs, at) => {
                let x = f.get(&xs[0], regs);
                let op = match c {
                    Checked::Div => BinOp::Div,
                    Checked::Rem => BinOp::Rem,
                    Checked::Shl => BinOp::Shl,
                    Checked::Shr => BinOp::Shr,
                    Checked::ParseInt => return Ok(Val::Int(rt::int_of_string(str_(x), loc(at))?)),
                    Checked::ParseIntBase => return Ok(Val::Int(rt::int_of_base(str_(x), int(f.get(&xs[1], regs)), loc(at))?)),
                    Checked::ParseHexFloat => return Ok(Val::Float(rt::hex_float(str_(x), loc(at))?)),
                    Checked::Unescape => return Ok(Val::str(&rt::unescape(str_(x), loc(at))?)),
                    Checked::ParseFloat => return Ok(Val::Float(rt::float_of_string(str_(x), loc(at))?)),
                };
                Val::Int(rt::int_op(op, int(x), int(f.get(&xs[1], regs)), loc(at))?)
            }
            Op::Ctor { ty, ctor, args, loc: l } => {
                // Its own `loc` field is its location
                let own = self.code.types.ctors(*ty)[*ctor].own_loc;
                let loc = l.as_ref().or(own.map(|k| &args[k])).map(loc).expect("a constructor has a location");
                Val::Ctor { ty: TypeId(*ty as u32), ctor: *ctor, args: many(args), loc }
            }
            Op::Record { ty, fields } => Val::Record { ty: TypeId(*ty as u32), fields: many(fields) },
            Op::Field { of, field, .. } => match f.get(of, regs) {
                Val::Record { fields, .. } => fields[*field].clone(),
                _ => unreachable!("field of a non-record"),
            },
            Op::Tuple(xs) => Val::Tuple(many(xs)),
            Op::List(xs) => Val::List(xs.iter().map(get).collect()),
            Op::Prepend(xs, rest) => {
                let mut out = list(f.get(rest, regs)).clone();
                for x in xs.iter().rev() {
                    out = out.prepend(get(x));
                }
                Val::List(out)
            }
            Op::Some(x) => Val::Option(Some(Rc::new(get(x)))),
            Op::Concat(xs) => {
                let mut out = String::new();
                xs.iter().for_each(|x| out.push_str(str_(f.get(x, regs))));
                Val::str(&out)
            }
            Op::Extern { ext, args, at } => {
                let args: Vec<Val> = args.iter().map(get).collect();
                self.call_extern(*ext, &args, loc(at))?
            }
            Op::State(h) => self.current(*h),
            Op::RangeLoc { lo, hi } => Val::Loc(rt::range_loc(rhs, *lo, *hi, f.here)),
            Op::Trace(x, at) => {
                self.trace_value(&get(x), loc(at));
                Val::Unit
            }
            Op::Call { .. } => unreachable!("`run` does the calls"),
        })
    }

    /// For tests with 63-bit integers: the error of an operation whose result does not fit
    #[cfg(test)]
    fn fits(&self, op: &Op, f: &Frame, rhs: Rhs, regs: &[Val]) -> Res<()> {
        let (n, at) = match op {
            Op::Arith(a, xs, at) => {
                let x = |i: usize| int(f.get(&xs[i], regs)) as i128;
                let n = match a {
                    Arith::Add => x(0) + x(1),
                    Arith::Sub => x(0) - x(1),
                    Arith::Mul => x(0) * x(1),
                    Arith::Neg => -x(0),
                };
                (n, at)
            }
            Op::Wide(n, at) => (*n as i128, at),
            _ => return Ok(()),
        };
        let fits = i64::try_from(n).is_ok_and(fits63) || !self.int63.get();
        if fits { Ok(()) } else { Err(rt::error("integer overflow", loc_of(at, f, rhs, regs))) }
    }

    fn prim(&self, p: Prim, xs: &[Atom], f: &Frame, rhs: Rhs, regs: &[Val]) -> Val {
        let x = |i: usize| f.get(&xs[i], regs);
        let ints = || (int(x(0)), int(x(1)));
        let bool_ = |v: &Val| matches!(v, Val::Bool(true));
        match p {
            Prim::IntAnd => Val::Int(int(x(0)) & int(x(1))),
            Prim::IntOr => Val::Int(int(x(0)) | int(x(1))),
            Prim::IntXor => Val::Int(int(x(0)) ^ int(x(1))),
            Prim::IntNot => Val::Int(!int(x(0))),
            Prim::IntLt => Val::Bool(ints().0 < ints().1),
            Prim::IntLe => Val::Bool(ints().0 <= ints().1),
            Prim::IntGt => Val::Bool(ints().0 > ints().1),
            Prim::IntGe => Val::Bool(ints().0 >= ints().1),
            Prim::Eq(_) => Val::Bool(x(0).equals(x(1))),
            Prim::Ne(_) => Val::Bool(!x(0).equals(x(1))),
            Prim::Not => Val::Bool(!bool_(x(0))),
            Prim::IntToStr => Val::str(&int(x(0)).to_string()),
            Prim::Join => {
                let mut out = String::new();
                list(x(0)).iter().for_each(|s| out.push_str(str_(s)));
                Val::str(&out)
            }
            Prim::Append => {
                let (a, b) = (list(x(0)), list(x(1)));
                if a.is_empty() {
                    return Val::List(b.clone());
                }
                Val::List(a.iter().chain(b.iter()).cloned().collect())
            }
            Prim::Reverse => Val::List(list(x(0)).iter().rev().cloned().collect()),
            Prim::Len => Val::Int(list(x(0)).len() as i64),
            Prim::Chars => Val::List(str_(x(0)).chars().map(|c| Val::str(c.encode_utf8(&mut [0; 4]))).collect()),
            Prim::StrLen | Prim::StrContains | Prim::StartsWith | Prim::EndsWith | Prim::Slice | Prim::Replace | Prim::Trim => rt::string_prim(p, &(0..xs.len()).map(x).collect::<Vec<_>>()),
            Prim::TrimStart | Prim::TrimEnd | Prim::ToLower | Prim::ToUpper | Prim::Split | Prim::JoinWith | Prim::IntToFloat | Prim::FloatToStr => {
                rt::string_prim(p, &(0..xs.len()).map(x).collect::<Vec<_>>())
            }
            Prim::CharCode => Val::Int(str_(x(0)).chars().next().map_or(-1, |c| c as i64)),
            Prim::CharOf => Val::str(&u32::try_from(int(x(0))).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}').to_string()),
            Prim::Quote => Val::str(&rt::quote(str_(x(0)))),
            Prim::LocOf => match x(0) {
                Val::Ctor { loc, .. } => Val::Loc(*loc),
                _ => unreachable!("loc_of of a non-variant value"),
            },
            Prim::SameStart => Val::Bool(loc_of(&xs[0], f, rhs, regs).start == loc_of(&xs[1], f, rhs, regs).start),
            Prim::WithLoc => {
                let l = loc_of(&xs[0], f, rhs, regs);
                let Val::Ctor { ty, ctor, args, .. } = x(1) else { unreachable!("at of a non-variant value") };
                let mut args = args.clone();
                // A constructor's own `loc` field is its location: replaced too
                if let Some(k) = self.code.types.ctors(ty.0 as usize)[*ctor].own_loc {
                    let mut v = args.to_vec();
                    v[k] = Val::Loc(l);
                    args = Rc::from(v);
                }
                Val::Ctor { ty: *ty, ctor: *ctor, args, loc: l }
            }
            Prim::MapGet | Prim::MapSet | Prim::MapRemove => {
                let Val::Map(m) = &val(&xs[0], f, rhs, regs) else { unreachable!() };
                let k = MapKey::of(x(1));
                match p {
                    Prim::MapGet => Val::Option(m.get(&k).map(Rc::new)),
                    // The value may be a location
                    Prim::MapSet => Val::Map(m.set(k, val(&xs[2], f, rhs, regs))),
                    _ => Val::Map(m.remove(&k)),
                }
            }
        }
    }
}
