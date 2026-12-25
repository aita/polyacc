//! From the checked actions (`TExpr`, trees) to the action IR (`ir::code`, A-normal form): the one
//! place that knows what the constructs of Pact mean in terms of simpler ones. The interpreter
//! and the backends get the result; the tree evaluator of the tests (`interp::oracle`) is an
//! independent definition that random programs compare it with.
//!
//! Lowering does not inline functions, move code or fuse lists. What it leaves out is what nobody
//! can observe: pure operations whose value is not used, copies, branches on constants. `clean`
//! does that after the translation, and names the variables; `flags` computes `Fun::flags`.

mod clean;
mod flags;
#[cfg(test)]
pub mod random;
#[cfg(test)]
pub mod tests;

pub use flags::{flags, pure, walked};

use crate::ast::{BinOp, UnOp};
use crate::elab::texpr::{Callee, TArm, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeKind};
use crate::elab::{Checked, TestExpectInfo};
use crate::grammar::{self, Grammar, SlotSrc, UserAction};
use crate::ir::code::*;
use std::collections::HashMap;

/// The code of a spec. `interpreter`: keep `trace(e)`, and lower the `test` declarations too.
pub fn lower(c: &Checked, g: &Grammar, interpreter: bool) -> Code {
    let mut l = Lower::new(c, interpreter);
    for (k, f) in c.funs.iter().enumerate() {
        let mut b = Body::new(&mut l, Some(k));
        for (x, t) in &f.params {
            let v = b.var(x, t);
            b.param(v, ParamSource::Arg);
            let a = b.atom_of(v);
            b.env.push((x.clone(), a));
        }
        let block = b.block(&f.body, Dest::Fun);
        let fun = b.finish(FunKind::User, f.name.clone(), &f.ret, block);
        l.funs.push(fun);
    }
    for k in 0..c.handlers.len() {
        l.handler(k);
    }
    let mut actions = Vec::new();
    for p in 0..g.prods.len() {
        let a = l.production(g, p);
        actions.push(a);
    }
    let mut guards = Vec::new();
    for x in &c.guards {
        let mut b = Body::new(&mut l, None);
        let v = b.var("_", &c.tokens[x.token].ty);
        b.param(v, ParamSource::Rhs(0));
        b.slots = vec![b.atom_of(v)];
        b.locs = vec![Atom::Here];
        let block = b.block(&x.expr, Dest::Fun);
        let fun = b.finish(FunKind::Guard, g.terminals[x.hidden + grammar::FIRST_TOKEN].name.clone(), &Ty::Bool, block);
        guards.push(l.add(fun));
    }
    let mut tokens = Vec::new();
    for (k, e) in c.token_values.iter().enumerate() {
        let own = Some(crate::elab::Convert::Expr(k));
        let decl = c.lex.iter().find(|d| d.convert == own).map(|d| d.target);
        let Some(crate::elab::LexTarget::Token(token)) = decl else { unreachable!("the token of a value") };
        let token = &c.tokens[token];
        let mut b = Body::new(&mut l, None);
        let v = b.var("text", &Ty::String);
        b.param(v, ParamSource::Arg);
        b.slots = vec![b.atom_of(v)];
        b.locs = vec![Atom::Here];
        let block = b.block(e, Dest::Fun);
        let fun = b.finish(FunKind::Token, token.display(), &token.ty, block);
        tokens.push(l.add(fun));
    }
    let mut tests = Vec::new();
    for t in c.tests.iter().filter(|_| interpreter) {
        tests.push(match &t.expect {
            TestExpectInfo::Value(e) => Some(l.closed(FunKind::Test, c.rules[t.rule].name.clone(), e)),
            TestExpectInfo::Fails(_) => None,
        });
    }
    let checks = g.starts.iter().map(|&(r, _)| c.rules[r].check.map(|f| FunId(f as u32))).collect();
    let Lower { types, funs, externs, handlers, .. } = l;
    let mut code = Code { types, funs, externs, handlers, guards, tokens, actions, checks, tests };
    clean::clean(&mut code);
    share(&mut code);
    // (Tools may look at the code of a spec that polypact rejects, which need not be valid)
    if cfg!(any(debug_assertions, test)) && !c.rejected {
        if let Err(e) = crate::ir::verify::verify(&code) {
            panic!("the lowered code of `{}` is wrong: {}", c.name, e);
        }
    }
    code
}

/// Add the function that computes `e`, an expression without free variables (the initial state of a
/// handler given on the command line), to lowered code
pub fn add_closed(c: &Checked, code: &mut Code, name: &str, e: &TExpr) -> FunId {
    let mut l = Lower::new(c, true);
    l.types = std::mem::take(&mut code.types);
    l.clauses = code.handlers.iter().map(|h| h.clauses.clone()).collect();
    l.funs = std::mem::take(&mut code.funs);
    let f = l.closed(FunKind::Test, name.to_string(), e);
    (code.types, code.funs) = (l.types, l.funs);
    clean::clean(code);
    f
}

/// Add the action of each alternative of each rule by itself, with the actions of inlined rules left
/// out: `ParamSource::Rhs` and `Atom::RhsLoc` are the symbols of the alternative as it is written
pub fn add_alternatives(c: &Checked, code: &mut Code) -> Vec<Vec<FunId>> {
    let mut l = Lower::new(c, true);
    l.types = std::mem::take(&mut code.types);
    l.clauses = code.handlers.iter().map(|h| h.clauses.clone()).collect();
    l.funs = std::mem::take(&mut code.funs);
    let mut ids = Vec::new();
    for (rule, r) in c.rules.iter().enumerate() {
        let alts = r.alts.iter().enumerate().map(|(alt, a)| {
            let n = a.items.len();
            let u = UserAction { rule, alt, slots: (0..n).map(SlotSrc::Rhs).collect(), range: (0, n) };
            let mut b = Body::new(&mut l, None);
            let mut out = Vec::new();
            let end = match b.slots(&u, &mut out) {
                Ok(()) => b.tail(&a.action, &mut out, Dest::Fun),
                Err(end) => end,
            };
            let f = b.finish(FunKind::Action, r.name.clone(), &a.action.ty, Block { stmts: out, end });
            l.add(f)
        });
        ids.push(alts.collect());
    }
    (code.types, code.funs) = (l.types, l.funs);
    clean::clean(code);
    ids
}

/// Let productions that compute the same share one function, which the text of the first names, and
/// those that take the value of one symbol as it is have none.
fn share(code: &mut Code) {
    let mut first: HashMap<String, FunId> = HashMap::new();
    let mut to: Vec<FunId> = Vec::new();
    let mut picks: HashMap<FunId, usize> = HashMap::new();
    let mut funs: Vec<Fun> = Vec::new();
    for f in std::mem::take(&mut code.funs) {
        let id = FunId(funs.len() as u32);
        if f.kind == FunKind::Action {
            if let ([], End::Yield(xs), [q]) = (&f.body.stmts[..], &f.body.end, &f.params[..]) {
                if let ([Atom::Var(_)], ParamSource::Rhs(j)) = (&xs[..], q.source) {
                    picks.insert(FunId(to.len() as u32), j);
                    to.push(id);
                    continue;
                }
            }
            let tys: Vec<TyId> = f.vars.iter().map(|v| v.ty).collect();
            let known = *first.entry(format!("{:?} {:?} {:?} {:?}", f.params, f.ret, tys, f.body)).or_insert(id);
            if known != id {
                to.push(known);
                continue;
            }
        }
        to.push(id);
        funs.push(f);
    }
    code.funs = funs;
    // Only the functions of actions are left out, and no code calls those or what follows them
    for a in &mut code.actions {
        if let ProdAction::Run(f) = a {
            *a = picks.get(f).map_or_else(|| ProdAction::Run(to[f.index()]), |j| ProdAction::Pick(*j));
        }
    }
    for f in code.guards.iter_mut().chain(&mut code.tokens).chain(code.tests.iter_mut().flatten()) {
        *f = to[f.index()];
    }
}

struct Lower<'c> {
    c: &'c Checked,
    interpreter: bool,
    types: Types,
    tys: HashMap<Ty, TyId>,
    funs: Vec<Fun>,
    externs: Vec<Extern>,
    handlers: Vec<Handler>,
    /// By handler and operation
    clauses: Vec<Vec<FunId>>,
}

/// Where the value of an expression in tail position goes
#[derive(Clone, Copy, PartialEq)]
enum Dest {
    /// It is the function's
    Fun,
    /// It is the function's, but a clause gives a pair, of which the function returns this part
    Part(usize),
    /// To a `Join`, a guard or a report: nothing jumps out of there
    Inner,
}

/// Nothing after this point of the code runs: how its block ends
type Reach<T> = Result<T, End>;

impl<'c> Lower<'c> {
    fn new(c: &'c Checked, interpreter: bool) -> Self {
        let mut l = Lower { c, interpreter, types: Types::default(), tys: HashMap::new(), funs: vec![], externs: vec![], handlers: vec![], clauses: vec![] };
        let field = |l: &mut Self, f: &crate::elab::types::Field| Field { name: Some(f.name.clone()), ty: l.ty(&f.ty) };
        for d in &c.types.decls {
            let kind = match &d.kind {
                TypeKind::Variant(cs) => {
                    let ctor = |ct: &crate::elab::types::Ctor| {
                        let (fields, labeled) = match &ct.payload {
                            Payload::None => (vec![], false),
                            Payload::Tuple(ts) => (ts.iter().map(|t| Field { name: None, ty: l.ty(t) }).collect(), false),
                            Payload::Record(fs) => (fs.iter().map(|f| field(&mut l, f)).collect(), true),
                        };
                        CtorDef { name: ct.name.clone(), fields, labeled, own_loc: own_loc(&ct.payload) }
                    };
                    TypeDefKind::Variant(cs.iter().map(ctor).collect())
                }
                TypeKind::Record(fs) => TypeDefKind::Record(fs.iter().map(|f| field(&mut l, f)).collect()),
                TypeKind::Pending => TypeDefKind::Record(vec![]),
            };
            l.types.defs.push(TypeDef { name: d.name.clone(), kind, builtin: d.builtin, is_enum: d.is_enum() });
        }
        for x in &c.externs {
            let x = Extern { name: x.name.clone(), params: x.params.iter().map(|t| l.ty(t)).collect(), ret: l.ty(&x.ret) };
            l.externs.push(x);
        }
        l
    }

    fn ty(&mut self, t: &Ty) -> TyId {
        if let Some(&id) = self.tys.get(t) {
            return id;
        }
        let id = self.types.of(t);
        self.tys.insert(t.clone(), id);
        id
    }

    fn add(&mut self, f: Fun) -> FunId {
        self.funs.push(f);
        FunId(self.funs.len() as u32 - 1)
    }

    /// The function without parameters that computes `e`
    fn closed(&mut self, kind: FunKind, name: String, e: &TExpr) -> FunId {
        let mut b = Body::new(self, None);
        let block = b.block(e, Dest::Fun);
        let f = b.finish(kind, name, &e.ty, block);
        self.add(f)
    }

    fn handler(&mut self, k: usize) {
        let c = self.c;
        let h = &c.handlers[k];
        let init = self.closed(FunKind::Init { handler: k }, h.name.clone(), &h.init);
        let ops = &c.effects[h.effect].ops;
        let mut clauses = Vec::new();
        for (op, (cl, o)) in h.clauses.iter().zip(ops).enumerate() {
            let gives = match (h.keeps_state(op), o.ret == Ty::Unit) {
                (true, _) => Gives::Result,
                (false, true) => Gives::State,
                (false, false) => Gives::Both,
            };
            let mut b = Body::new(self, None);
            if cl.body.uses(&h.state) {
                let v = b.var(&h.state, &h.ty);
                b.param(v, ParamSource::State);
                let a = b.atom_of(v);
                b.env.push((h.state.clone(), a));
            }
            for (x, t) in cl.params.iter().zip(&o.params) {
                let v = b.var(x, t);
                b.param(v, ParamSource::Arg);
                let a = b.atom_of(v);
                b.env.push((x.clone(), a));
            }
            let (dest, ret) = match gives {
                Gives::Result => (Dest::Part(0), o.ret.clone()),
                Gives::State => (Dest::Part(1), h.ty.clone()),
                Gives::Both => (Dest::Fun, Ty::Tuple(vec![o.ret.clone(), h.ty.clone()])),
            };
            let block = b.block(&cl.body, dest);
            let f = b.finish(FunKind::Clause { handler: k, op, gives }, o.name.clone(), &ret, block);
            clauses.push(self.add(f));
        }
        let state = self.ty(&h.ty);
        self.clauses.push(clauses.clone());
        self.handlers.push(Handler { name: h.name.clone(), state_name: h.state.clone(), state, init, clauses });
    }

    fn production(&mut self, g: &Grammar, p: usize) -> ProdAction {
        use grammar::ProdAction as P;
        let c = self.c;
        let prod = &g.prods[p];
        let ret = &g.nonterms[prod.lhs].ty;
        let mut b = Body::new(self, None);
        let block = match &prod.action {
            P::Accept => return ProdAction::Accept,
            P::Identity => return ProdAction::Pick(0),
            P::BuilderNil => return ProdAction::BuilderNil,
            P::BuilderSingle => return ProdAction::BuilderOne,
            P::BuilderCons { list, elem } => return ProdAction::BuilderPush { list: *list, elem: *elem },
            P::ListFreeze => return ProdAction::Freeze,
            P::OptNone => Block { stmts: vec![], end: End::Yield(vec![Atom::Lit(Lit::None(b.l.ty(ret)))]) },
            P::ListEmpty => Block { stmts: vec![], end: End::Yield(vec![Atom::Lit(Lit::Nil(b.l.ty(ret)))]) },
            P::OptSome => {
                let Ty::Option(t) = ret else { unreachable!("option(...) has an option type") };
                let v = b.var("_", t);
                b.param(v, ParamSource::Rhs(0));
                let (mut out, x) = (vec![], b.atom_of(v));
                let x = b.emit(Op::Some(x), ret, &mut out);
                Block { stmts: out, end: End::Yield(vec![x]) }
            }
            P::User(u) => {
                let mut out = Vec::new();
                let end = match b.slots(u, &mut out) {
                    Ok(()) => b.tail(&c.rules[u.rule].alts[u.alt].action, &mut out, Dest::Fun),
                    Err(end) => end,
                };
                Block { stmts: out, end }
            }
        };
        let f = b.finish(FunKind::Action, g.show_prod(p, None), ret, block);
        ProdAction::Run(self.add(f))
    }
}

/// The index of a constructor's own `loc: loc` field
fn own_loc(p: &Payload) -> Option<usize> {
    match p {
        Payload::Record(fs) => fs.iter().position(|f| f.name == "loc" && f.ty == Ty::Loc),
        _ => None,
    }
}

/// The function being built
struct Body<'l, 'c> {
    l: &'l mut Lower<'c>,
    /// The `fn` it is the body of
    this: Option<usize>,
    vars: Vec<Var>,
    params: Vec<Param>,
    /// The variables of the source in scope, innermost last
    env: Vec<(String, Atom)>,
    /// The values and locations of the symbols of the alternative, and its `$loc`
    slots: Vec<Atom>,
    locs: Vec<Atom>,
    here: Atom,
}

impl<'l, 'c> Body<'l, 'c> {
    fn new(l: &'l mut Lower<'c>, this: Option<usize>) -> Self {
        Body { l, this, vars: vec![], params: vec![], env: vec![], slots: vec![], locs: vec![], here: Atom::Here }
    }

    fn finish(self, kind: FunKind, name: String, ret: &Ty, body: Block) -> Fun {
        let ret = self.l.ty(ret);
        Fun { kind, name, params: self.params, ret, vars: self.vars, body, loops: false, flags: Flags::default() }
    }

    // ---------------- Variables ----------------

    /// A new variable. `_` and the like name nothing
    fn var(&mut self, name: &str, ty: &Ty) -> VarId {
        let ty = self.l.ty(ty);
        let from_source = !name.is_empty() && !name.chars().all(|c| c == '_');
        self.vars.push(Var { name: if from_source { name.to_string() } else { "t".into() }, ty, from_source });
        VarId(self.vars.len() as u32 - 1)
    }

    fn param(&mut self, var: VarId, source: ParamSource) {
        self.params.push(Param { var, source, assigned: false, walked: false });
    }

    /// The variable as an operand
    fn atom_of(&self, v: VarId) -> Atom {
        if self.l.types.is_unit(self.vars[v.index()].ty) {
            Atom::Lit(Lit::Unit)
        } else {
            Atom::Var(v)
        }
    }

    /// The source calls the value `x`
    fn name(&mut self, a: &Atom, x: &str) {
        if let Atom::Var(v) = a {
            let v = &mut self.vars[v.index()];
            if !v.from_source {
                (v.name, v.from_source) = (x.to_string(), true);
            }
        }
    }

    /// The value of an operation
    fn emit(&mut self, op: Op, ty: &Ty, out: &mut Vec<Stmt>) -> Atom {
        let var = self.var("", ty);
        let a = self.atom_of(var);
        out.push(if a == Atom::Lit(Lit::Unit) { Stmt::Do(op) } else { Stmt::Let { var, op } });
        a
    }

    // ---------------- Actions ----------------

    /// The values and locations of the symbols of an alternative; the actions of inlined rules are
    /// evaluated here, in order
    fn slots(&mut self, u: &UserAction, out: &mut Vec<Stmt>) -> Reach<()> {
        let c = self.l.c;
        let alt = &c.rules[u.rule].alts[u.alt];
        let (mut slots, mut locs) = (vec![], vec![]);
        for (item, src) in alt.items.iter().zip(&u.slots) {
            let name = item.binder.as_deref().unwrap_or("_");
            match src {
                SlotSrc::Rhs(j) => {
                    let v = self.var(name, &item.ty);
                    self.param(v, ParamSource::Rhs(*j));
                    slots.push(self.atom_of(v));
                    locs.push(Atom::RhsLoc(*j));
                }
                SlotSrc::Inline(inner) => {
                    let loc = match inner.range {
                        (lo, hi) if lo + 1 == hi => Atom::RhsLoc(lo),
                        (lo, hi) => self.emit(Op::RangeLoc { lo, hi }, &Ty::Loc, out),
                    };
                    let outer = std::mem::replace(&mut self.here, loc.clone());
                    self.slots(inner, out)?;
                    let v = self.expr(&c.rules[inner.rule].alts[inner.alt].action, out)?;
                    if name != "_" {
                        self.name(&v, name);
                    }
                    self.here = outer;
                    slots.push(v);
                    locs.push(loc);
                }
            }
        }
        (self.slots, self.locs) = (slots, locs);
        Ok(())
    }

    // ---------------- Expressions ----------------

    /// The code of `e` as a block of its own
    fn block(&mut self, e: &TExpr, d: Dest) -> Block {
        let mut stmts = Vec::new();
        let end = self.tail(e, &mut stmts, d);
        Block { stmts, end }
    }

    /// The code of `e` whose value is that of the block: what comes before its branches is added to
    /// `out`
    fn tail(&mut self, e: &TExpr, out: &mut Vec<Stmt>, d: Dest) -> End {
        self.try_tail(e, out, d).unwrap_or_else(|end| end)
    }

    fn try_tail(&mut self, e: &TExpr, out: &mut Vec<Stmt>, d: Dest) -> Reach<End> {
        Ok(match &e.kind {
            TExprKind::Let(p, a, b) => {
                let mut binds = Vec::new();
                self.bind(p, a, out, &mut binds)?;
                let depth = self.env.len();
                self.env.append(&mut binds);
                let end = self.tail(b, out, d);
                self.env.truncate(depth);
                end
            }
            TExprKind::If(c, a, b) => match self.expr(c, out)? {
                Atom::Lit(Lit::Bool(c)) => self.tail(if c { a } else { b }, out, d),
                cond => End::If { cond, then: Box::new(self.block(a, d)), else_: Box::new(self.block(b, d)) },
            },
            // `a && b` is `if a then b else false`
            TExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let short = *op == BinOp::Or;
                match self.expr(a, out)? {
                    Atom::Lit(Lit::Bool(a)) if a != short => self.tail(b, out, d),
                    a @ Atom::Lit(_) => End::Yield(vec![a]),
                    cond => {
                        let b = Box::new(self.block(b, d));
                        let short_ = Box::new(Block { stmts: vec![], end: End::Yield(vec![Atom::Lit(Lit::Bool(short))]) });
                        let (then, else_) = if short { (short_, b) } else { (b, short_) };
                        End::If { cond, then, else_ }
                    }
                }
            }
            TExprKind::Match(s, arms) => self.match_(s, arms, out, d)?,
            TExprKind::Call(Callee::Fun(f), args) if d == Dest::Fun && self.this == Some(*f) => {
                let args = self.exprs(args, out)?;
                let same = |i: usize, a: &Atom| *a == self.atom_of(self.params[i].var);
                End::Again(args.into_iter().enumerate().filter(|(i, a)| !same(*i, a)).collect())
            }
            TExprKind::Tuple(es) if matches!(d, Dest::Part(_)) => {
                let Dest::Part(k) = d else { unreachable!() };
                let es = self.exprs(es, out)?;
                self.yield_(es[k].clone())
            }
            _ => {
                let mut v = self.expr(e, out)?;
                if let (Dest::Part(k), Ty::Tuple(ts)) = (d, &e.ty) {
                    let part = self.var("", &ts[k]);
                    let mut ps = vec![Pat::Any; ts.len()];
                    ps[k] = Pat::Bind(part, Box::new(Pat::Any));
                    out.push(Stmt::Unpack { pat: Pat::Tuple(ps), of: v });
                    v = self.atom_of(part);
                }
                self.yield_(v)
            }
        })
    }

    fn yield_(&self, v: Atom) -> End {
        End::Yield(if v == Atom::Lit(Lit::Unit) { vec![] } else { vec![v] })
    }

    /// The operands, evaluated in order
    fn exprs(&mut self, es: &[TExpr], out: &mut Vec<Stmt>) -> Reach<Vec<Atom>> {
        es.iter().map(|e| self.expr(e, out)).collect()
    }

    /// The code that computes `e`, added to `out`, and its value
    fn expr(&mut self, e: &TExpr, out: &mut Vec<Stmt>) -> Reach<Atom> {
        let lit = |l: Lit| Ok(Atom::Lit(l));
        // (A literal has no variable, so nothing else may have added its type to the table)
        if matches!(e.ty, Ty::Int | Ty::Float | Ty::Bool | Ty::String) {
            self.l.ty(&e.ty);
        }
        let op = match &e.kind {
            TExprKind::Comp(..) => unreachable!("replaced by `desugar`"),
            TExprKind::Var(VarRef::Slot(i)) => return Ok(self.slots[*i].clone()),
            TExprKind::Var(VarRef::Local(x)) => return Ok(self.env.iter().rev().find(|(y, _)| x == y).expect("unbound local after type checking").1.clone()),
            TExprKind::Int(n) if fits63(*n) => return lit(Lit::Int(*n)),
            TExprKind::Int(n) => Op::Wide(*n, self.here.clone()),
            TExprKind::Float(f) => return lit(Lit::Float(*f)),
            TExprKind::Str(s) => return lit(Lit::Str(s.clone())),
            TExprKind::Bool(b) => return lit(Lit::Bool(*b)),
            TExprKind::Unit => return lit(Lit::Unit),
            TExprKind::Ctor { ty, ctor, args } => return self.ctor(e, (ty.0 as usize, *ctor), args, None, out),
            TExprKind::Record { ty, fields } => Op::Record { ty: ty.0 as usize, fields: self.exprs(fields, out)? },
            TExprKind::Field { expr, ty, field } => Op::Field { of: self.expr(expr, out)?, ty: ty.0 as usize, field: *field },
            TExprKind::Tuple(es) => Op::Tuple(self.exprs(es, out)?),
            TExprKind::List(es) if es.is_empty() => return lit(Lit::Nil(self.l.ty(&e.ty))),
            TExprKind::List(es) => Op::List(self.exprs(es, out)?),
            TExprKind::Cons(h, t) => {
                let mut items = vec![self.expr(h, out)?];
                let mut rest = &**t;
                while let TExprKind::Cons(h, t) = &rest.kind {
                    items.push(self.expr(h, out)?);
                    rest = t;
                }
                match self.expr(rest, out)? {
                    Atom::Lit(Lit::Nil(_)) => Op::List(items),
                    rest => Op::Prepend(items, rest),
                }
            }
            TExprKind::Append(a, b) => Op::Prim(Prim::Append, vec![self.expr(a, out)?, self.expr(b, out)?]),
            TExprKind::None => return lit(Lit::None(self.l.ty(&e.ty))),
            TExprKind::Some(x) => Op::Some(self.expr(x, out)?),
            TExprKind::Call(callee, args) => return self.call(e, *callee, args, out),
            TExprKind::Not(x) => match self.expr(x, out)? {
                Atom::Lit(Lit::Bool(b)) => return lit(Lit::Bool(!b)),
                x => Op::Prim(Prim::Not, vec![x]),
            },
            TExprKind::Unary(op, x) => match (op, self.expr(x, out)?) {
                (UnOp::Neg, Atom::Lit(Lit::Int(n))) if fits63(-n) => return lit(Lit::Int(-n)),
                (UnOp::Neg, x) => Op::Arith(Arith::Neg, vec![x], self.here.clone()),
                (UnOp::BitNot, x) => Op::Prim(Prim::IntNot, vec![x]),
            },
            TExprKind::Binary(op, a, b) if !matches!(op, BinOp::And | BinOp::Or) => {
                let xs = vec![self.expr(a, out)?, self.expr(b, out)?];
                match self.binary(*op, &a.ty, xs) {
                    Ok(op) => op,
                    Err(l) => return lit(l),
                }
            }
            TExprKind::Fail(m, l) => {
                let message = self.expr(m, out)?;
                let at = self.expr(l, out)?;
                return Err(End::Fail { message, at });
            }
            TExprKind::Loc(None) => return Ok(self.here.clone()),
            TExprKind::Loc(Some(i)) => return Ok(self.locs[*i].clone()),
            TExprKind::Let(..) | TExprKind::If(..) | TExprKind::Match(..) | TExprKind::Binary(..) => {
                return match self.tail(e, out, Dest::Inner) {
                    // Without a branch, or without a way to go on after it
                    End::Yield(xs) => Ok(xs.into_iter().next().unwrap_or(Atom::Lit(Lit::Unit))),
                    end if !end.yields() => Err(end),
                    end => {
                        let var = self.var("", &e.ty);
                        let a = self.atom_of(var);
                        out.push(Stmt::Join { vars: a.var().into_iter().collect(), end: Box::new(end) });
                        Ok(a)
                    }
                };
            }
        };
        Ok(self.emit(op, &e.ty, out))
    }

    /// An operator, or its value if that is known: `()` equals `()`
    fn binary(&mut self, op: BinOp, ty: &Ty, xs: Vec<Atom>) -> Result<Op, Lit> {
        let here = self.here.clone();
        let scalar = match ty {
            Ty::Int => Some(Scalar::Int),
            Ty::Float => Some(Scalar::Float),
            Ty::Bool => Some(Scalar::Bool),
            Ty::String => Some(Scalar::Str),
            Ty::Named(id) => Some(Scalar::Enum(id.0 as usize)),
            _ => None,
        };
        Ok(match op {
            BinOp::Eq | BinOp::Ne => {
                let Some(s) = scalar else { return Err(Lit::Bool(op == BinOp::Eq)) };
                Op::Prim(if op == BinOp::Eq { Prim::Eq(s) } else { Prim::Ne(s) }, xs)
            }
            BinOp::Lt => Op::Prim(Prim::IntLt, xs),
            BinOp::Le => Op::Prim(Prim::IntLe, xs),
            BinOp::Gt => Op::Prim(Prim::IntGt, xs),
            BinOp::Ge => Op::Prim(Prim::IntGe, xs),
            BinOp::BitAnd => Op::Prim(Prim::IntAnd, xs),
            BinOp::BitOr => Op::Prim(Prim::IntOr, xs),
            BinOp::BitXor => Op::Prim(Prim::IntXor, xs),
            BinOp::Add => Op::Arith(Arith::Add, xs, here),
            BinOp::Sub => Op::Arith(Arith::Sub, xs, here),
            BinOp::Mul => Op::Arith(Arith::Mul, xs, here),
            BinOp::Div => Op::Checked(Checked_::Div, xs, here),
            BinOp::Rem => Op::Checked(Checked_::Rem, xs, here),
            BinOp::Shl => Op::Checked(Checked_::Shl, xs, here),
            BinOp::Shr => Op::Checked(Checked_::Shr, xs, here),
            BinOp::And | BinOp::Or => unreachable!("lowered to `If`"),
        })
    }

    /// A constructor, with the location `loc` if it is given (`at(loc, C(...))`)
    fn ctor(&mut self, e: &TExpr, (ty, ctor): (usize, usize), args: &[TExpr], loc: Option<Atom>, out: &mut Vec<Stmt>) -> Reach<Atom> {
        if self.l.types.defs[ty].is_enum {
            return Ok(Atom::Lit(Lit::Enum { ty, ctor }));
        }
        let mut args = self.exprs(args, out)?;
        let loc = match (self.l.types.ctors(ty)[ctor].own_loc, loc) {
            (None, loc) => Some(loc.unwrap_or_else(|| self.here.clone())),
            (Some(k), loc) => {
                if let Some(l) = loc {
                    args[k] = l;
                }
                None
            }
        };
        Ok(self.emit(Op::Ctor { ty, ctor, args, loc }, &e.ty, out))
    }

    fn call(&mut self, e: &TExpr, callee: Callee, args: &[TExpr], out: &mut Vec<Stmt>) -> Reach<Atom> {
        let at = self.here.clone();
        let op = match callee {
            Callee::Report(level) => {
                let diagnostic = match &args[0].kind {
                    TExprKind::Some(d) => Some(self.expr(d, out)?),
                    TExprKind::None => None,
                    _ => unreachable!("the diagnostic of a report is written or missing"),
                };
                let mut stmts = Vec::new();
                let end = self.exprs(&args[1..], &mut stmts).map_or_else(|end| end, End::Yield);
                out.push(Stmt::Report { level, diagnostic, detail: Block { stmts, end } });
                return Ok(Atom::Lit(Lit::Unit));
            }
            Callee::Op { effect, op } => {
                let args = self.exprs(args, out)?;
                return Ok(self.perform(effect, op, args, out));
            }
            Callee::Builtin(Builtin::At) => {
                let (l, x) = (&args[0], &args[1]);
                if let TExprKind::Ctor { ty, ctor, args } = &x.kind {
                    let l = self.expr(l, out)?;
                    return self.ctor(x, (ty.0 as usize, *ctor), args, Some(l), out);
                }
                Op::Prim(Prim::WithLoc, self.exprs(args, out)?)
            }
            Callee::Builtin(Builtin::StringConcat) => match &args[0].kind {
                TExprKind::List(es) => return self.concat(es, &e.ty, out),
                _ => Op::Prim(Prim::Join, self.exprs(args, out)?),
            },
            Callee::Builtin(b) => {
                let xs = self.exprs(args, out)?;
                let on_string = args.first().is_some_and(|a| a.ty == Ty::String);
                match b {
                    Builtin::IntOfString => Op::Checked(Checked_::ParseInt, xs, at),
                    Builtin::FloatOfString => Op::Checked(Checked_::ParseFloat, xs, at),
                    Builtin::StringOfInt => Op::Prim(Prim::IntToStr, xs),
                    Builtin::ListRev => Op::Prim(Prim::Reverse, xs),
                    Builtin::ListLength => Op::Prim(if on_string { Prim::StrLen } else { Prim::Len }, xs),
                    Builtin::IntOfBase => Op::Checked(Checked_::ParseIntBase, xs, at),
                    Builtin::FloatOfHex => Op::Checked(Checked_::ParseHexFloat, xs, at),
                    Builtin::Unescape => Op::Checked(Checked_::Unescape, xs, at),
                    Builtin::IntToFloat => Op::Prim(Prim::IntToFloat, xs),
                    Builtin::StringOfFloat => Op::Prim(Prim::FloatToStr, xs),
                    Builtin::Contains => Op::Prim(Prim::StrContains, xs),
                    Builtin::StartsWith => Op::Prim(Prim::StartsWith, xs),
                    Builtin::EndsWith => Op::Prim(Prim::EndsWith, xs),
                    Builtin::Slice => Op::Prim(Prim::Slice, xs),
                    Builtin::Replace => Op::Prim(Prim::Replace, xs),
                    Builtin::Trim => Op::Prim(Prim::Trim, xs),
                    Builtin::TrimStart => Op::Prim(Prim::TrimStart, xs),
                    Builtin::TrimEnd => Op::Prim(Prim::TrimEnd, xs),
                    Builtin::ToLower => Op::Prim(Prim::ToLower, xs),
                    Builtin::ToUpper => Op::Prim(Prim::ToUpper, xs),
                    Builtin::Split => Op::Prim(Prim::Split, xs),
                    Builtin::Join => Op::Prim(Prim::JoinWith, xs),
                    Builtin::First | Builtin::Last | Builtin::Remove => unreachable!("replaced by then"),
                    Builtin::LocOf => Op::Prim(Prim::LocOf, xs),
                    Builtin::SameStart => Op::Prim(Prim::SameStart, xs),
                    Builtin::Chars => Op::Prim(Prim::Chars, xs),
                    Builtin::CharCode => Op::Prim(Prim::CharCode, xs),
                    Builtin::CharOf => Op::Prim(Prim::CharOf, xs),
                    Builtin::Quote => Op::Prim(Prim::Quote, xs),
                    Builtin::MapEmpty => return Ok(Atom::Lit(Lit::MapEmpty(self.l.ty(&e.ty)))),
                    Builtin::MapGet => Op::Prim(Prim::MapGet, xs),
                    Builtin::MapSet => Op::Prim(Prim::MapSet, xs),
                    Builtin::MapRemove => Op::Prim(Prim::MapRemove, xs),
                    Builtin::Trace => {
                        let x = xs.into_iter().next().unwrap();
                        if self.l.interpreter {
                            out.push(Stmt::Do(Op::Trace(x.clone(), at)));
                        }
                        return Ok(x);
                    }
                    Builtin::At | Builtin::StringConcat => unreachable!(),
                }
            }
            Callee::Fun(f) => Op::Call { fun: FunId(f as u32), args: self.exprs(args, out)?, at },
            Callee::Extern(ext) => Op::Extern { ext, args: self.exprs(args, out)?, at },
        };
        Ok(self.emit(op, &e.ty, out))
    }

    /// `concat([a, b, c])` and `a ++ b ++ c`
    fn concat(&mut self, es: &[TExpr], ty: &Ty, out: &mut Vec<Stmt>) -> Reach<Atom> {
        let xs = self.exprs(es, out)?;
        Ok(match <[Atom; 1]>::try_from(clean::join_strs(xs)) {
            Ok([x]) => x,
            Err(xs) => self.emit(Op::Concat(xs), ty, out),
        })
    }

    /// An operation of an effect: run the clause on the current state, and keep the new state
    fn perform(&mut self, effect: usize, op: usize, args: Vec<Atom>, out: &mut Vec<Stmt>) -> Atom {
        let c = self.l.c;
        let h = c.effects[effect].handler.expect("handled after checking");
        let (state, ret) = (&c.handlers[h].ty, &c.effects[effect].ops[op].ret);
        let fun = self.l.clauses[h][op];
        let clause = &self.l.funs[fun.index()];
        let FunKind::Clause { gives, .. } = clause.kind else { unreachable!() };
        let mut all = Vec::new();
        if clause.params.first().is_some_and(|p| p.source == ParamSource::State) {
            all.push(self.emit(Op::State(h), state, out));
        }
        all.extend(args);
        let call = Op::Call { fun, args: all, at: self.here.clone() };
        match gives {
            Gives::Result => self.emit(call, ret, out),
            Gives::State => {
                let value = self.emit(call, state, out);
                out.push(Stmt::SetState { handler: h, value });
                Atom::Lit(Lit::Unit)
            }
            Gives::Both => {
                let of = self.emit(call, &Ty::Tuple(vec![ret.clone(), state.clone()]), out);
                let (r, s) = (self.var("", ret), self.var("", state));
                let bind = |v| Pat::Bind(v, Box::new(Pat::Any));
                out.push(Stmt::Unpack { pat: Pat::Tuple(vec![bind(r), bind(s)]), of });
                out.push(Stmt::SetState { handler: h, value: self.atom_of(s) });
                self.atom_of(r)
            }
        }
    }

    // ---------------- Patterns ----------------

    /// `let p = e`: the code of `e`, and the variables of `p`, added to `binds`
    fn bind(&mut self, p: &TPat, e: &TExpr, out: &mut Vec<Stmt>, binds: &mut Vec<(String, Atom)>) -> Reach<()> {
        // The parts of a tuple that is taken apart at once
        if let (TPat::Tuple(ps), TExprKind::Tuple(es)) = (p, &e.kind) {
            return ps.iter().zip(es).try_for_each(|(p, e)| self.bind(p, e, out, binds));
        }
        let v = self.expr(e, out)?;
        self.unpack(p, v, &e.ty, out, binds);
        Ok(())
    }

    fn unpack(&mut self, p: &TPat, v: Atom, ty: &Ty, out: &mut Vec<Stmt>, binds: &mut Vec<(String, Atom)>) {
        match p {
            TPat::Wild | TPat::Unit => {}
            TPat::Var(x) => {
                self.name(&v, x);
                binds.push((x.clone(), v));
            }
            TPat::As(x, p) => {
                self.name(&v, x);
                binds.push((x.clone(), v.clone()));
                self.unpack(p, v, ty, out, binds);
            }
            _ => {
                let pat = self.pat(p, ty, &mut vec![], binds);
                out.push(Stmt::Unpack { pat, of: v });
            }
        }
    }

    /// The pattern `p` of type `ty`. Its variables are those of `known`, else new; they are added to
    /// `known` and, as operands, to `binds`
    fn pat(&mut self, p: &TPat, ty: &Ty, known: &mut Vec<(String, VarId)>, binds: &mut Vec<(String, Atom)>) -> Pat {
        let c = self.l.c;
        let mut var = |b: &mut Self, x: &String| {
            let v = known.iter().find(|(y, _)| x == y).map(|(_, v)| *v).unwrap_or_else(|| {
                let v = b.var(x, ty);
                known.push((x.clone(), v));
                binds.push((x.clone(), b.atom_of(v)));
                v
            });
            b.atom_of(v).var()
        };
        match p {
            TPat::Wild | TPat::Unit => Pat::Any,
            TPat::Var(x) => var(self, x).map_or(Pat::Any, |v| Pat::Bind(v, Box::new(Pat::Any))),
            TPat::As(x, p) => {
                let v = var(self, x);
                let p = self.pat(p, ty, known, binds);
                v.map_or(p.clone(), |v| Pat::Bind(v, Box::new(p)))
            }
            TPat::Int(n) => Pat::Int(*n),
            TPat::Str(s) => Pat::Str(s.clone()),
            TPat::Bool(b) => Pat::Bool(*b),
            TPat::Tuple(ps) => Pat::Tuple(self.pats(ps, &ty.parts(&c.types), known, binds)),
            TPat::Ctor { ty, ctor, args } => {
                let (def, tys) = (ty.0 as usize, c.types.ctor(*ty, *ctor).payload.tys());
                if c.types.get(*ty).is_enum() {
                    Pat::Enum { ty: def, ctor: *ctor }
                } else {
                    Pat::Ctor { ty: def, ctor: *ctor, args: self.pats(args, &tys, known, binds) }
                }
            }
            TPat::Record { ty: id, fields } => Pat::Record { ty: id.0 as usize, fields: self.pats(fields, &ty.parts(&c.types), known, binds) },
            TPat::Nil | TPat::Cons(..) => {
                let elem = &ty.parts(&c.types)[0];
                let (mut items, mut rest) = (vec![], p);
                while let TPat::Cons(h, t) = rest {
                    items.push(self.pat(h, elem, known, binds));
                    rest = t;
                }
                let rest = if *rest == TPat::Nil { None } else { Some(Box::new(self.pat(rest, ty, known, binds))) };
                Pat::List { items, rest }
            }
            TPat::None => Pat::None,
            TPat::Some(p) => Pat::Some(Box::new(self.pat(p, &ty.parts(&c.types)[0], known, binds))),
        }
    }

    fn pats(&mut self, ps: &[TPat], tys: &[Ty], known: &mut Vec<(String, VarId)>, binds: &mut Vec<(String, Atom)>) -> Vec<Pat> {
        ps.iter().zip(tys).map(|(p, t)| self.pat(p, t, known, binds)).collect()
    }

    fn match_(&mut self, s: &TExpr, arms: &[TArm], out: &mut Vec<Stmt>, d: Dest) -> Reach<End> {
        // The parts of a tuple are matched apart, unless an arm uses the whole
        let used = |a: &TArm, x: &str| a.guard.as_ref().is_some_and(|g| g.uses(x)) || a.body.uses(x);
        fn whole(p: &TPat, used: &dyn Fn(&str) -> bool) -> bool {
            match p {
                TPat::Var(x) => used(x),
                // (`x @ y @ p` has two names)
                TPat::As(x, p) => used(x) || whole(p, used),
                _ => false,
            }
        }
        let whole = |a: &TArm| whole(&a.pat, &|x| used(a, x));
        let (on, tys, apart) = match &s.kind {
            TExprKind::Tuple(es) if !arms.iter().any(whole) => (self.exprs(es, out)?, es.iter().map(|e| e.ty.clone()).collect(), true),
            _ => (vec![self.expr(s, out)?], vec![s.ty.clone()], false),
        };
        fn part(p: &TPat, n: usize) -> Vec<TPat> {
            match p {
                TPat::Tuple(ps) => ps.clone(),
                TPat::As(_, p) => part(p, n),
                _ => vec![TPat::Wild; n],
            }
        }
        let row = |a: &TArm| if apart { part(&a.pat, on.len()) } else { vec![a.pat.clone()] };

        let mut lowered: Vec<Arm> = Vec::new();
        let mut k = 0;
        while k < arms.len() {
            let mut n = 1;
            while k + n < arms.len() && arms[k + n].written == arms[k].written {
                n += 1;
            }
            let mut rows: Vec<Vec<TPat>> = arms[k..k + n].iter().map(row).collect();
            let (guard, body) = (&arms[k].guard, &arms[k].body);
            // Nothing matches after an alternative that always does
            if let Some(i) = rows.iter().position(|r| guard.is_none() && r.iter().all(|p| p.is_irrefutable())) {
                rows.truncate(i + 1);
                // The others are not needed for the variables either
                if rows.iter().flatten().all(|p| p.names().is_empty()) {
                    rows.drain(..i);
                }
            }
            // The guard is evaluated for each alternative that matches, on its variables. If two
            // can match one value, they are arms of their own
            if guard.is_some() && (0..n).any(|i| (0..i).any(|j| !disjoint(&rows[i], &rows[j]))) {
                rows.truncate(1);
                n = 1;
            }
            k += n;
            // A variable for a whole value matched on, in all alternatives, is that value
            let mut binds: Vec<(String, Atom)> = Vec::new();
            for (i, a) in on.iter().enumerate() {
                while let TPat::Var(x) | TPat::As(x, _) = &rows[0][i] {
                    let x = x.clone();
                    if !rows.iter().all(|r| matches!(&r[i], TPat::Var(y) | TPat::As(y, _) if *y == x)) {
                        break;
                    }
                    for r in &mut rows {
                        r[i] = match std::mem::replace(&mut r[i], TPat::Wild) {
                            TPat::As(_, p) => *p,
                            _ => TPat::Wild,
                        };
                    }
                    self.name(a, &x);
                    binds.push((x, a.clone()));
                }
            }
            let last = guard.is_none() && rows.iter().any(|r| r.iter().all(|p| p.is_irrefutable()));
            let depth = self.env.len();
            if last && lowered.is_empty() && rows.len() == 1 {
                // Nothing to test
                for ((p, a), t) in rows[0].iter().zip(&on).zip(&tys) {
                    self.unpack(p, a.clone(), t, out, &mut binds);
                }
                self.env.append(&mut binds);
                let end = self.tail(body, out, d);
                self.env.truncate(depth);
                return Ok(end);
            }
            let mut known = Vec::new();
            let alts = rows.iter().map(|r| self.pats(r, &tys, &mut known, &mut binds)).collect();
            self.env.append(&mut binds);
            // It ends in its value, so that a branch in it is a `Join`
            let guard = guard.as_ref().map(|g| {
                let mut stmts = Vec::new();
                let end = self.expr(g, &mut stmts).map_or_else(|end| end, |v| End::Yield(vec![v]));
                Block { stmts, end }
            });
            let body = self.block(body, d);
            self.env.truncate(depth);
            lowered.push(Arm { alts, guard, body });
            if last {
                break;
            }
        }
        // The match is exhaustive without the arms that have a guard
        while lowered.last().is_some_and(|a| a.guard.is_some()) {
            lowered.pop();
        }
        // One pattern that matches everything
        if let [Arm { alts, guard: None, .. }] = &lowered[..] {
            if alts.len() == 1 {
                let Arm { mut alts, body, .. } = lowered.remove(0);
                out.extend(alts.remove(0).into_iter().zip(on).map(|(pat, of)| Stmt::Unpack { pat, of }));
                out.extend(body.stmts);
                return Ok(body.end);
            }
        }
        Ok(End::Match(Match { on, arms: lowered }))
    }
}

use crate::ir::code::Checked as Checked_;

/// Whether no value matches both rows of patterns (true only if a constructor or literal shows it)
fn disjoint(a: &[TPat], b: &[TPat]) -> bool {
    a.iter().zip(b).any(|(a, b)| match (a, b) {
        (TPat::As(_, a), b) | (b, TPat::As(_, a)) => disjoint(std::slice::from_ref(a), std::slice::from_ref(b)),
        (TPat::Int(x), TPat::Int(y)) => x != y,
        (TPat::Str(x), TPat::Str(y)) => x != y,
        (TPat::Bool(x), TPat::Bool(y)) => x != y,
        (TPat::Tuple(a), TPat::Tuple(b)) | (TPat::Record { fields: a, .. }, TPat::Record { fields: b, .. }) => disjoint(a, b),
        (TPat::Ctor { ctor: x, args: a, .. }, TPat::Ctor { ctor: y, args: b, .. }) => x != y || disjoint(a, b),
        (TPat::Cons(a, r), TPat::Cons(b, s)) => {
            disjoint(std::slice::from_ref(a), std::slice::from_ref(b)) || disjoint(std::slice::from_ref(r), std::slice::from_ref(s))
        }
        (TPat::Some(a), TPat::Some(b)) => disjoint(std::slice::from_ref(a), std::slice::from_ref(b)),
        (TPat::Nil, TPat::Cons(..)) | (TPat::Cons(..), TPat::Nil) | (TPat::None, TPat::Some(_)) | (TPat::Some(_), TPat::None) => true,
        _ => false,
    })
}
