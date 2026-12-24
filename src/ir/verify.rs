//! Checks the invariants of the action IR, those that its documentation (docs/IR.md) promises to
//! backends. It runs on all code that a debug build lowers, and in the tests.

use super::code::*;
use crate::elab::exhaust;
use crate::elab::texpr::TPat;
use crate::elab::types as t;
use crate::elab::types::{Ty, TypeId, TypeTable};
use crate::lower;
use crate::span::Span;
use std::collections::HashSet;

/// The first thing that is wrong, if something is
pub fn verify(c: &Code) -> Result<(), String> {
    for (k, x) in c.types.all.iter().enumerate() {
        let parts = match x {
            Type::List(a) | Type::Option(a) => vec![*a],
            Type::Map(a, b) => vec![*a, *b],
            Type::Tuple(xs) => xs.clone(),
            _ => vec![],
        };
        if parts.iter().any(|p| p.index() >= k) {
            return Err(format!("type {} comes before one of its parts", k));
        }
        if c.types.all[..k].contains(x) {
            return Err(format!("type {} is there twice", c.types.show(TyId(k as u32))));
        }
    }
    let table = table(&c.types);
    let flags = lower::flags(c);
    for (k, f) in c.funs.iter().enumerate() {
        let mut v = Verify { c, f, table: &table, flags: &flags, scope: vec![false; f.vars.len()], defined: vec![false; f.vars.len()], used: vec![false; f.vars.len()], again: false };
        v.fun(k).map_err(|e| format!("{}\nin\n{}", e, super::text::fun(c, FunId(k as u32))))?;
    }
    let kind = |f: &FunId, want: fn(&FunKind) -> bool| c.funs.get(f.index()).is_some_and(|f| want(&f.kind));
    let runs_actions = c.actions.iter().all(|a| !matches!(a, ProdAction::Run(f) if !kind(f, |k| *k == FunKind::Action)));
    let guards = c.guards.iter().all(|f| kind(f, |k| *k == FunKind::Guard));
    let tokens = c.tokens.iter().all(|f| kind(f, |k| *k == FunKind::Token));
    let checks = c.checks.iter().flatten().all(|f| kind(f, |k| *k == FunKind::User));
    if !(runs_actions && guards && tokens && checks) {
        return Err("a production, a guard, a token or a check runs a function of another kind".into());
    }
    for (k, h) in c.handlers.iter().enumerate() {
        let init = c.fun(h.init);
        if init.kind != (FunKind::Init { handler: k }) || init.ret != h.state {
            return Err(format!("the initial state of {} is wrong", h.name));
        }
        for (i, f) in h.clauses.iter().enumerate() {
            let f = c.fun(*f);
            let ok = match f.kind {
                FunKind::Clause { handler, op, gives } if (handler, op) == (k, i) => match gives {
                    Gives::Result => true,
                    Gives::State => f.ret == h.state,
                    Gives::Both => matches!(c.types.get(f.ret), Type::Tuple(ts) if ts.len() == 2 && ts[1] == h.state),
                },
                _ => false,
            };
            if !ok {
                return Err(format!("clause {} of {} is wrong", i, h.name));
            }
        }
    }
    Ok(())
}

/// The declared types as the exhaustiveness check wants them
fn table(types: &Types) -> TypeTable {
    let span = Span::default();
    let mut out = TypeTable::default();
    for d in &types.defs {
        let fields = |fs: &[Field]| -> Vec<t::Field> {
            fs.iter().map(|f| t::Field { name: f.name.clone().unwrap_or_default(), ty: ty(types, f.ty), span }).collect()
        };
        let kind = match &d.kind {
            TypeDefKind::Record(fs) => t::TypeKind::Record(fields(fs)),
            TypeDefKind::Variant(cs) => t::TypeKind::Variant(
                cs.iter()
                    .map(|c| {
                        let payload = match (c.fields.is_empty(), c.labeled) {
                            (true, _) => t::Payload::None,
                            (_, true) => t::Payload::Record(fields(&c.fields)),
                            (_, false) => t::Payload::Tuple(c.fields.iter().map(|f| ty(types, f.ty)).collect()),
                        };
                        t::Ctor { name: c.name.clone(), span, payload }
                    })
                    .collect(),
            ),
        };
        out.add(t::TypeDecl { name: d.name.clone(), span, kind, ctor: d.name.clone(), builtin: d.builtin });
    }
    out
}

fn ty(types: &Types, id: TyId) -> Ty {
    match types.get(id) {
        Type::Int => Ty::Int,
        Type::Float => Ty::Float,
        Type::Bool => Ty::Bool,
        Type::Str => Ty::String,
        Type::Unit => Ty::Unit,
        Type::Loc => Ty::Loc,
        Type::Named(d) => Ty::Named(TypeId(*d as u32)),
        Type::List(x) => Ty::List(Box::new(ty(types, *x))),
        Type::Option(x) => Ty::Option(Box::new(ty(types, *x))),
        Type::Tuple(xs) => Ty::Tuple(xs.iter().map(|x| ty(types, *x)).collect()),
        Type::Map(k, v) => Ty::Map(Box::new(ty(types, *k)), Box::new(ty(types, *v))),
    }
}

/// The pattern for the exhaustiveness check, without its variables
fn tpat(p: &Pat) -> TPat {
    let many = |ps: &[Pat]| ps.iter().map(tpat).collect();
    match p {
        Pat::Any => TPat::Wild,
        Pat::Bind(_, p) => tpat(p),
        Pat::Int(n) => TPat::Int(*n),
        Pat::Str(s) => TPat::Str(s.clone()),
        Pat::Bool(b) => TPat::Bool(*b),
        Pat::Enum { ty, ctor } => TPat::Ctor { ty: TypeId(*ty as u32), ctor: *ctor, args: vec![] },
        Pat::Ctor { ty, ctor, args } => TPat::Ctor { ty: TypeId(*ty as u32), ctor: *ctor, args: many(args) },
        Pat::Record { ty, fields } => TPat::Record { ty: TypeId(*ty as u32), fields: many(fields) },
        Pat::Tuple(ps) => TPat::Tuple(many(ps)),
        Pat::List { items, rest } => {
            let rest = rest.as_ref().map_or(TPat::Nil, |r| tpat(r));
            items.iter().rev().fold(rest, |r, p| TPat::Cons(Box::new(tpat(p)), Box::new(r)))
        }
        Pat::None => TPat::None,
        Pat::Some(p) => TPat::Some(Box::new(tpat(p))),
    }
}

struct Verify<'a> {
    c: &'a Code,
    f: &'a Fun,
    table: &'a TypeTable,
    flags: &'a [Flags],
    /// By variable: whether it can be used here, whether its definition was seen, and a use
    scope: Vec<bool>,
    defined: Vec<bool>,
    used: Vec<bool>,
    again: bool,
}

type Res = Result<(), String>;

fn ensure(ok: bool, what: impl FnOnce() -> String) -> Res {
    if ok { Ok(()) } else { Err(what()) }
}

impl Verify<'_> {
    fn fun(&mut self, k: usize) -> Res {
        let f = self.f;
        let mut names = HashSet::new();
        for v in &f.vars {
            ensure(names.insert(&v.name), || format!("two variables are called {}", v.name))?;
        }
        let mut rhs = HashSet::new();
        for (i, p) in f.params.iter().enumerate() {
            self.define(p.var)?;
            let ok = match (p.source, f.kind) {
                (ParamSource::Arg, FunKind::User | FunKind::Token | FunKind::Clause { .. }) => true,
                (ParamSource::Rhs(j), FunKind::Action) => rhs.insert(j),
                (ParamSource::Rhs(j), FunKind::Guard) => j == 0 && rhs.insert(j),
                (ParamSource::State, FunKind::Clause { handler, .. }) => i == 0 && self.c.handlers[handler].state == self.ty(p.var),
                _ => false,
            };
            ensure(ok, || format!("parameter {} has a wrong source", i))?;
        }
        let ret = self.yields(&[f.ret]);
        self.block(&f.body, &ret, true)?;
        for (i, v) in f.vars.iter().enumerate() {
            ensure(self.defined[i], || format!("{} is never defined", v.name))?;
            let arg = f.params.iter().any(|p| p.var.index() == i && !matches!(p.source, ParamSource::Rhs(_)));
            ensure(self.used[i] || arg, || format!("{} is never used", v.name))?;
        }
        ensure(f.loops == self.again, || "`loops` is wrong".into())?;
        ensure(f.flags == self.flags[k], || format!("the flags are {:?}, not {:?}", self.flags[k], f.flags))?;
        let walked = (0..f.params.len()).all(|i| f.params[i].walked == lower::walked(&self.c.types, f, i));
        ensure(walked, || "`walked` is wrong".into())
    }

    fn ty(&self, v: VarId) -> TyId {
        self.f.vars[v.index()].ty
    }

    fn is(&self, t: TyId, x: Type) -> bool {
        *self.c.types.get(t) == x
    }

    /// The types that a block yields for values of the types `ts`
    fn yields(&self, ts: &[TyId]) -> Vec<Type> {
        ts.iter().map(|t| self.c.types.get(*t).clone()).filter(|t| *t != Type::Unit).collect()
    }

    fn define(&mut self, v: VarId) -> Res {
        ensure(!self.defined[v.index()], || format!("{} is defined twice", self.f.vars[v.index()].name))?;
        self.defined[v.index()] = true;
        self.scope[v.index()] = true;
        Ok(())
    }

    /// The operand, which must have type `want`
    fn atom(&mut self, a: &Atom, want: &Type) -> Res {
        let types = &self.c.types;
        let of = |t: TyId, ok: fn(&Type) -> bool| Some(types.get(t).clone()).filter(ok);
        let ty = match a {
            Atom::Var(v) => {
                ensure(self.scope[v.index()], || format!("{} is not defined here", self.f.vars[v.index()].name))?;
                self.used[v.index()] = true;
                Some(types.get(self.ty(*v)).clone()).filter(|t| *t != Type::Unit)
            }
            Atom::Here => Some(Type::Loc),
            Atom::RhsLoc(_) => (self.f.kind == FunKind::Action).then_some(Type::Loc),
            Atom::Lit(l) => match l {
                Lit::Int(n) => fits63(*n).then_some(Type::Int),
                Lit::Float(_) => Some(Type::Float),
                Lit::Bool(_) => Some(Type::Bool),
                Lit::Str(_) => Some(Type::Str),
                Lit::Unit => Some(Type::Unit),
                Lit::Enum { ty, ctor } => (types.defs[*ty].is_enum && *ctor < types.ctors(*ty).len()).then_some(Type::Named(*ty)),
                Lit::None(t) => of(*t, |t| matches!(t, Type::Option(_))),
                Lit::Nil(t) => of(*t, |t| matches!(t, Type::List(_))),
                Lit::MapEmpty(t) => of(*t, |t| matches!(t, Type::Map(..))),
            },
        };
        ensure(ty.as_ref() == Some(want), || format!("operand {:?} is {:?}, not {:?}", a, ty, want))
    }

    fn atoms(&mut self, xs: &[Atom], tys: &[Type]) -> Res {
        ensure(xs.len() == tys.len(), || format!("{} values instead of {}: {:?}", xs.len(), tys.len(), xs))?;
        xs.iter().zip(tys).try_for_each(|(a, t)| self.atom(a, t))
    }

    fn typed(&mut self, xs: &[Atom], tys: impl IntoIterator<Item = TyId>) -> Res {
        let tys: Vec<Type> = tys.into_iter().map(|t| self.c.types.get(t).clone()).collect();
        self.atoms(xs, &tys)
    }

    /// The code of a block, which must yield values of these types. tail: it is the function's end
    fn block(&mut self, b: &Block, yields: &[Type], tail: bool) -> Res {
        let scope = self.scope.clone();
        for s in &b.stmts {
            self.stmt(s)?;
        }
        self.end(&b.end, yields, tail)?;
        self.scope = scope;
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Res {
        match s {
            Stmt::Let { var, op } => {
                let t = self.ty(*var);
                ensure(!self.c.types.is_unit(t), || "a variable of type ()".into())?;
                self.op(op, Some(t))?;
                self.define(*var)
            }
            Stmt::Do(op) => {
                ensure(!lower::pure(op, self.flags), || format!("nothing needs {:?}", op))?;
                self.op(op, None)
            }
            Stmt::Unpack { pat, of } => {
                let t = self.of(of)?;
                self.atom(of, &self.c.types.get(t).clone())?;
                let mut vars = vec![];
                pat.vars(&mut vars);
                ensure(!vars.is_empty(), || "an unpack without variables".into())?;
                self.pat(pat, t)?;
                self.exhaustive(&[t], [(std::slice::from_ref(pat), false)].into_iter())?;
                vars.into_iter().try_for_each(|v| self.define(v))
            }
            Stmt::Join { vars, end } => {
                ensure(!end.branches().is_empty() && end.yields(), || "a join without branches, or that is never left".into())?;
                let tys: Vec<TyId> = vars.iter().map(|v| self.ty(*v)).collect();
                ensure(tys.iter().all(|t| !self.c.types.is_unit(*t)), || "a variable of type ()".into())?;
                let yields = self.yields(&tys);
                self.end(end, &yields, false)?;
                vars.iter().try_for_each(|v| self.define(*v))
            }
            Stmt::Report { diagnostic, detail, .. } => {
                if let Some(d) = diagnostic {
                    let def = self.c.types.defs.iter().position(|d| d.builtin && d.name == "Diagnostic");
                    self.atom(d, &Type::Named(def.ok_or("no type Diagnostic")?))?;
                }
                self.block(detail, &[Type::Str, Type::Loc], false)
            }
            Stmt::SetState { handler, value } => {
                self.may_use_state()?;
                self.typed(std::slice::from_ref(value), [self.c.handlers[*handler].state])
            }
        }
    }

    fn may_use_state(&self) -> Res {
        ensure(matches!(self.f.kind, FunKind::Action | FunKind::Guard), || "a state outside of an action or guard".into())
    }

    fn end(&mut self, e: &End, yields: &[Type], tail: bool) -> Res {
        match e {
            End::Yield(xs) => self.atoms(xs, yields),
            End::Again(xs) => {
                ensure(tail, || "a jump out of an inner block".into())?;
                self.again = true;
                let mut seen = HashSet::new();
                for (i, a) in xs {
                    let p = self.f.params.get(*i).ok_or("no such parameter")?;
                    ensure(p.source == ParamSource::Arg && p.assigned && seen.insert(*i), || format!("parameter {} cannot be assigned", i))?;
                    ensure(a.var() != Some(p.var), || format!("parameter {} is assigned to itself", i))?;
                    self.typed(std::slice::from_ref(a), [self.ty(p.var)])?;
                }
                Ok(())
            }
            End::Fail { message, at } => {
                self.atom(message, &Type::Str)?;
                self.atom(at, &Type::Loc)
            }
            End::If { cond, then, else_ } => {
                ensure(!matches!(cond, Atom::Lit(_)), || "a branch on a constant".into())?;
                self.atom(cond, &Type::Bool)?;
                self.block(then, yields, tail)?;
                self.block(else_, yields, tail)
            }
            End::Match(m) => self.match_(m, yields, tail),
        }
    }

    fn match_(&mut self, m: &Match, yields: &[Type], tail: bool) -> Res {
        let mut tys = Vec::new();
        for a in &m.on {
            let t = self.of(a)?;
            self.atom(a, &self.c.types.get(t).clone())?;
            tys.push(t);
        }
        ensure(m.arms.last().is_some_and(|a| a.guard.is_none()), || "the last arm has a guard".into())?;
        for (k, arm) in m.arms.iter().enumerate() {
            let all = |ps: &Vec<Pat>| ps.iter().all(|p| p.irrefutable());
            ensure(k + 1 == m.arms.len() || arm.guard.is_some() || !arm.alts.iter().any(all), || format!("nothing gets past arm {}", k))?;
            let mut first: Option<Vec<VarId>> = None;
            for ps in &arm.alts {
                ensure(ps.len() == m.on.len(), || format!("arm {} has a pattern too many or too few", k))?;
                ps.iter().zip(&tys).try_for_each(|(p, t)| self.pat(p, *t))?;
                let mut vars = vec![];
                ps.iter().for_each(|p| p.vars(&mut vars));
                let unsorted = vars.clone();
                vars.sort();
                ensure(vars.windows(2).all(|w| w[0] != w[1]), || "a pattern binds a variable twice".into())?;
                match &first {
                    None => {
                        unsorted.iter().try_for_each(|v| self.define(*v))?;
                        first = Some(vars);
                    }
                    Some(f) => ensure(*f == vars, || format!("the alternatives of arm {} bind different variables", k))?,
                }
            }
            let vars = first.ok_or("an arm without alternatives")?;
            if let Some(g) = &arm.guard {
                self.block(g, &[Type::Bool], false)?;
            }
            self.block(&arm.body, yields, tail)?;
            vars.iter().for_each(|v| self.scope[v.index()] = false);
        }
        self.exhaustive(&tys, m.arms.iter().flat_map(|a| a.alts.iter().map(|ps| (&ps[..], a.guard.is_some()))))
    }

    fn exhaustive<'p>(&self, tys: &[TyId], rows: impl Iterator<Item = (&'p [Pat], bool)>) -> Res {
        let whole = Ty::Tuple(tys.iter().map(|t| ty(&self.c.types, *t)).collect());
        let (pats, guarded): (Vec<TPat>, Vec<bool>) = rows.map(|(ps, g)| (TPat::Tuple(ps.iter().map(tpat).collect()), g)).unzip();
        match exhaust::analyze(self.table, &whole, &pats, &guarded).missing {
            Some(w) => Err(format!("a match misses {}", w)),
            None => Ok(()),
        }
    }

    /// The type of what is taken apart: a variable, or a literal that has a type to look up
    fn of(&self, a: &Atom) -> Result<TyId, String> {
        let t = match a {
            Atom::Var(v) => Some(self.ty(*v)),
            Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) => Some(*t),
            Atom::Lit(l) => {
                let t = match l {
                    Lit::Int(_) => Type::Int,
                    Lit::Float(_) => Type::Float,
                    Lit::Bool(_) => Type::Bool,
                    Lit::Str(_) => Type::Str,
                    Lit::Enum { ty, .. } => Type::Named(*ty),
                    _ => Type::Unit,
                };
                self.c.types.all.iter().position(|x| *x == t).map(|k| TyId(k as u32))
            }
            Atom::Here | Atom::RhsLoc(_) => self.c.types.all.iter().position(|x| *x == Type::Loc).map(|k| TyId(k as u32)),
        };
        t.ok_or_else(|| format!("the type of {:?} is missing", a))
    }

    /// The pattern has type `t`, and its variables the types of their parts
    fn pat(&self, p: &Pat, t: TyId) -> Res {
        let types = &self.c.types;
        let all = |ps: &[Pat], ts: Vec<TyId>| {
            ensure(ps.len() == ts.len(), || format!("{:?} has a wrong number of parts", p))?;
            ps.iter().zip(ts).try_for_each(|(p, t)| self.pat(p, t))
        };
        let tys = |fs: &[Field]| fs.iter().map(|f| f.ty).collect();
        match (p, types.get(t)) {
            (Pat::Any, _) | (Pat::Int(_), Type::Int) | (Pat::Str(_), Type::Str) | (Pat::Bool(_), Type::Bool) | (Pat::None, Type::Option(_)) => Ok(()),
            (Pat::Bind(v, p), x) => {
                ensure(self.ty(*v) == t && *x != Type::Unit, || format!("{} has a wrong type", self.f.vars[v.index()].name))?;
                self.pat(p, t)
            }
            (Pat::Enum { ty, ctor }, Type::Named(d)) if ty == d && types.defs[*d].is_enum && *ctor < types.ctors(*d).len() => Ok(()),
            (Pat::Ctor { ty, ctor, args }, Type::Named(d)) if ty == d && !types.defs[*d].is_enum => {
                all(args, tys(&types.ctors(*d).get(*ctor).ok_or("no such constructor")?.fields))
            }
            (Pat::Record { ty, fields }, Type::Named(d)) if ty == d => all(fields, tys(types.fields(*d))),
            (Pat::Tuple(ps), Type::Tuple(ts)) => all(ps, ts.clone()),
            (Pat::List { items, rest }, Type::List(x)) => {
                ensure(!items.is_empty() || rest.is_none(), || "a list pattern that is its rest".into())?;
                items.iter().try_for_each(|p| self.pat(p, *x))?;
                rest.iter().try_for_each(|p| self.pat(p, t))
            }
            (Pat::Some(p), Type::Option(x)) => self.pat(p, *x),
            (p, t) => Err(format!("{:?} is no pattern of type {:?}", p, t)),
        }
    }

    /// The operation is right, and gives a value of type `ret` (None: it is not used)
    fn op(&mut self, op: &Op, ret: Option<TyId>) -> Res {
        use Type::{Bool, Float, Int, Loc, Str};
        let types = &self.c.types;
        // The parts of the result, or of the first operand, of a structural type
        let gives = |x: Type| ensure(ret.is_none_or(|t| *types.get(t) == x), || format!("{:?} gives {:?}", op, x));
        let ret_ty = ret.map(|t| types.get(t).clone());
        match op {
            Op::Prim(p, xs) => {
                let first = xs.first().map(|a| self.of(a)).transpose()?;
                let first_ty = first.map(|t| types.get(t).clone());
                let find = |x: Type| types.all.iter().position(|y| *y == x).map(|k| TyId(k as u32));
                let map = |t: &Option<Type>| match t {
                    Some(Type::Map(k, v)) => Ok((types.get(*k).clone(), *v)),
                    t => Err(format!("{:?} on {:?}", p, t)),
                };
                let (args, out): (Vec<Type>, Type) = match p {
                    Prim::IntAnd | Prim::IntOr | Prim::IntXor => (vec![Int, Int], Int),
                    Prim::IntNot => (vec![Int], Int),
                    Prim::IntLt | Prim::IntLe | Prim::IntGt | Prim::IntGe => (vec![Int, Int], Bool),
                    Prim::Eq(s) | Prim::Ne(s) => {
                        let t = match s {
                            Scalar::Int => Int,
                            Scalar::Float => Float,
                            Scalar::Bool => Bool,
                            Scalar::Str => Str,
                            Scalar::Enum(d) => Type::Named(*d),
                        };
                        (vec![t.clone(), t], Bool)
                    }
                    Prim::Not => (vec![Bool], Bool),
                    Prim::IntToStr | Prim::CharOf => (vec![Int], Str),
                    Prim::CharCode | Prim::StrLen => (vec![Str], Int),
                    Prim::IntToFloat => (vec![Int], Float),
                    Prim::FloatToStr => (vec![Float], Str),
                    Prim::StrContains | Prim::StartsWith | Prim::EndsWith => (vec![Str, Str], Bool),
                    Prim::Slice => (vec![Str, Int, Int], Str),
                    Prim::Replace => (vec![Str, Str, Str], Str),
                    Prim::Trim | Prim::TrimStart | Prim::TrimEnd | Prim::ToLower | Prim::ToUpper => (vec![Str], Str),
                    Prim::Split => (vec![Str, Str], Type::List(find(Str).ok_or("no type string")?)),
                    Prim::JoinWith => (vec![Type::List(find(Str).ok_or("no type string")?), Str], Str),
                    Prim::Quote => (vec![Str], Str),
                    Prim::Chars => (vec![Str], Type::List(find(Str).ok_or("no type string")?)),
                    Prim::Join => (vec![Type::List(find(Str).ok_or("no type string")?)], Str),
                    Prim::Append | Prim::Reverse | Prim::Len => {
                        let t = first_ty.clone().filter(|t| matches!(t, Type::List(_))).ok_or("a list operation on something else")?;
                        match p {
                            Prim::Append => (vec![t.clone(), t.clone()], t),
                            Prim::Reverse => (vec![t.clone()], t),
                            _ => (vec![t], Int),
                        }
                    }
                    Prim::SameStart => (vec![Loc, Loc], Bool),
                    Prim::LocOf | Prim::WithLoc => {
                        let x = xs.last().map(|a| self.of(a)).transpose()?.ok_or("no operands")?;
                        let x = types.get(x).clone();
                        ensure(matches!(x, Type::Named(d) if !types.defs[d].is_enum), || format!("{:?} has no location", x))?;
                        if *p == Prim::LocOf { (vec![x], Loc) } else { (vec![Loc, x.clone()], x) }
                    }
                    Prim::MapGet => {
                        let (k, v) = map(&first_ty)?;
                        (vec![first_ty.unwrap(), k], Type::Option(v))
                    }
                    Prim::MapSet => {
                        let (k, v) = map(&first_ty)?;
                        let m = first_ty.unwrap();
                        (vec![m.clone(), k, types.get(v).clone()], m)
                    }
                    Prim::MapRemove => {
                        let (k, _) = map(&first_ty)?;
                        let m = first_ty.unwrap();
                        (vec![m.clone(), k], m)
                    }
                };
                self.atoms(xs, &args)?;
                gives(out)
            }
            Op::Arith(a, xs, at) => {
                self.atoms(xs, &vec![Int; if *a == Arith::Neg { 1 } else { 2 }])?;
                self.atom(at, &Loc)?;
                gives(Int)
            }
            Op::Wide(n, at) => {
                ensure(!fits63(*n), || "a wide literal that is not".into())?;
                self.atom(at, &Loc)?;
                gives(Int)
            }
            Op::Checked(c, xs, at) => {
                let (args, out) = match c {
                    Checked::Div | Checked::Rem | Checked::Shl | Checked::Shr => (vec![Int, Int], Int),
                    Checked::ParseInt => (vec![Str], Int),
                    Checked::ParseIntBase => (vec![Str, Int], Int),
                    Checked::ParseFloat | Checked::ParseHexFloat => (vec![Str], Float),
                    Checked::Unescape => (vec![Str], Str),
                };
                self.atoms(xs, &args)?;
                self.atom(at, &Loc)?;
                gives(out)
            }
            Op::Ctor { ty, ctor, args, loc } => {
                let c = types.ctors(*ty).get(*ctor).ok_or("no such constructor")?;
                ensure(!types.defs[*ty].is_enum && loc.is_some() == c.own_loc.is_none(), || format!("{} is made in a wrong way", c.name))?;
                self.typed(args, c.fields.iter().map(|f| f.ty))?;
                loc.iter().try_for_each(|l| self.atom(l, &Loc))?;
                gives(Type::Named(*ty))
            }
            Op::Record { ty, fields } => {
                self.typed(fields, types.fields(*ty).iter().map(|f| f.ty))?;
                gives(Type::Named(*ty))
            }
            Op::Field { of, ty, field } => {
                self.atom(of, &Type::Named(*ty))?;
                gives(types.get(types.fields(*ty).get(*field).ok_or("no such field")?.ty).clone())
            }
            Op::Tuple(xs) => match ret_ty {
                Some(Type::Tuple(ts)) => self.typed(xs, ts),
                t => Err(format!("a tuple gives {:?}", t)),
            },
            Op::List(xs) => match ret_ty {
                Some(Type::List(x)) if !xs.is_empty() => self.typed(xs, vec![x; xs.len()]),
                t => Err(format!("a list of {} gives {:?}", xs.len(), t)),
            },
            Op::Prepend(xs, rest) => match ret_ty {
                Some(Type::List(x)) if !xs.is_empty() => {
                    self.typed(xs, vec![x; xs.len()])?;
                    self.atom(rest, &Type::List(x))
                }
                t => Err(format!("prepending {} gives {:?}", xs.len(), t)),
            },
            Op::Some(x) => match ret_ty {
                Some(Type::Option(t)) => self.typed(std::slice::from_ref(x), [t]),
                t => Err(format!("Some gives {:?}", t)),
            },
            Op::Concat(xs) => {
                ensure(xs.len() >= 2, || "a concatenation of less than two strings".into())?;
                self.atoms(xs, &vec![Str; xs.len()])?;
                gives(Str)
            }
            Op::Call { fun, args, at } => {
                let g = self.c.funs.get(fun.index()).ok_or("no such function")?;
                let ok = match g.kind {
                    FunKind::User => true,
                    FunKind::Clause { .. } => matches!(self.f.kind, FunKind::Action | FunKind::Guard),
                    _ => false,
                };
                ensure(ok, || format!("{} cannot be called here", g.name))?;
                self.typed(args, g.params.iter().map(|p| g.vars[p.var.index()].ty))?;
                self.atom(at, &Loc)?;
                gives(types.get(g.ret).clone())
            }
            Op::Extern { ext, args, at } => {
                let x = self.c.externs.get(*ext).ok_or("no such extern")?;
                self.typed(args, x.params.iter().copied())?;
                self.atom(at, &Loc)?;
                gives(types.get(x.ret).clone())
            }
            Op::State(h) => {
                self.may_use_state()?;
                gives(types.get(self.c.handlers.get(*h).ok_or("no such handler")?.state).clone())
            }
            Op::RangeLoc { lo, hi } => {
                ensure(self.f.kind == FunKind::Action && lo <= hi && *hi != lo + 1, || "a wrong range".into())?;
                gives(Loc)
            }
            Op::Trace(x, at) => {
                let t = self.of(x);
                match t {
                    Ok(t) => self.typed(std::slice::from_ref(x), [t])?,
                    Err(_) => ensure(matches!(x, Atom::Lit(_)), || "a wrong trace".into())?,
                }
                self.atom(at, &Loc)
            }
        }?;
        ensure(ret.is_none_or(|t| !self.is(t, Type::Unit)), || "an operation without a value has a variable".into())
    }
}
