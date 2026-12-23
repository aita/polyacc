//! After the translation: remove what nobody can observe, and name the variables.

use super::flags::{self, pure};
use crate::ir::code::*;
use std::collections::{HashMap, HashSet};

/// Clean all functions, and set their flags
pub fn clean(code: &mut Code) {
    // Without a call that turns out to be pure, another function may be pure
    loop {
        flags::set(code);
        let flags: Vec<Flags> = code.funs.iter().map(|f| f.flags.clone()).collect();
        let mut changed = false;
        for f in &mut code.funs {
            let before = f.body.clone();
            tidy(f, &flags);
            changed |= f.body != before;
        }
        if !changed {
            break;
        }
    }
    for f in &mut code.funs {
        number(f);
    }
}

/// A list of strings to concatenate, without empty ones and with adjacent literals joined; at
/// least one
pub fn join_strs(xs: Vec<Atom>) -> Vec<Atom> {
    let mut out: Vec<Atom> = Vec::new();
    for x in xs {
        match (out.last_mut(), x) {
            (_, Atom::Lit(Lit::Str(s))) if s.is_empty() => {}
            (Some(Atom::Lit(Lit::Str(a))), Atom::Lit(Lit::Str(b))) => a.push_str(&b),
            (_, x) => out.push(x),
        }
    }
    if out.is_empty() {
        out.push(Atom::Lit(Lit::Str(String::new())));
    }
    out
}

struct Tidy<'a> {
    flags: &'a [Flags],
    /// How often each variable is used in what was seen; the code is walked from its end
    uses: Vec<u32>,
    /// The operands of the concatenations whose value is used once: they become part of its user
    concats: HashMap<VarId, Vec<Atom>>,
}

struct Uses(Vec<u32>);

impl Visit for Uses {
    fn atom(&mut self, a: &Atom) {
        if let Atom::Var(v) = a {
            self.0[v.index()] += 1;
        }
    }
}

struct Concats(HashMap<VarId, Vec<Atom>>);

impl Visit for Concats {
    fn stmt(&mut self, s: &Stmt) {
        if let Stmt::Let { var, op: Op::Concat(xs) } = s {
            self.0.insert(*var, xs.clone());
        }
    }
}

fn tidy(f: &mut Fun, flags: &[Flags]) {
    let mut uses = Uses(vec![0; f.vars.len()]);
    f.body.visit(&mut uses);
    let mut concats = Concats(HashMap::new());
    f.body.visit(&mut concats);
    concats.0.retain(|v, _| uses.0[v.index()] == 1);
    let mut t = Tidy { flags, uses: vec![0; f.vars.len()], concats: concats.0 };
    t.block(&mut f.body);
    f.params.retain(|p| t.used(p.var) || !matches!(p.source, ParamSource::Rhs(_)));
}

impl Tidy<'_> {
    fn used(&self, v: VarId) -> bool {
        self.uses[v.index()] > 0
    }

    fn count<'a>(&mut self, xs: impl IntoIterator<Item = &'a Atom>) {
        for x in xs {
            if let Atom::Var(v) = x {
                self.uses[v.index()] += 1;
            }
        }
    }

    fn block(&mut self, b: &mut Block) {
        self.end(&mut b.end);
        let mut stmts = Vec::with_capacity(b.stmts.len());
        for s in std::mem::take(&mut b.stmts).into_iter().rev() {
            stmts.extend(self.stmt(s));
        }
        stmts.reverse();
        b.stmts = stmts;
    }

    fn stmt(&mut self, s: Stmt) -> Option<Stmt> {
        Some(match s {
            Stmt::Let { var, op } if self.used(var) => {
                let op = match op {
                    Op::Concat(xs) => {
                        let mut parts = Vec::new();
                        self.flatten(xs, &mut parts);
                        Op::Concat(join_strs(parts))
                    }
                    op => op,
                };
                self.count(op.atoms());
                Stmt::Let { var, op }
            }
            Stmt::Let { op, .. } | Stmt::Do(op) => {
                if pure(&op, self.flags) {
                    return None;
                }
                self.count(op.atoms());
                Stmt::Do(op)
            }
            Stmt::Unpack { mut pat, of } => {
                self.pat(&mut pat);
                let mut vars = vec![];
                pat.vars(&mut vars);
                if vars.is_empty() {
                    return None;
                }
                self.count([&of]);
                Stmt::Unpack { pat, of }
            }
            Stmt::Join { mut vars, mut end } => {
                if !vars.iter().any(|v| self.used(*v)) {
                    if flags::pure_end(&end, self.flags) {
                        return None;
                    }
                    vars.clear();
                    no_value(&mut end);
                }
                self.end(&mut end);
                Stmt::Join { vars, end }
            }
            Stmt::Report { level, diagnostic, mut detail } => {
                self.block(&mut detail);
                self.count(&diagnostic);
                Stmt::Report { level, diagnostic, detail }
            }
            Stmt::SetState { handler, value } => {
                self.count([&value]);
                Stmt::SetState { handler, value }
            }
        })
    }

    fn flatten(&self, xs: Vec<Atom>, out: &mut Vec<Atom>) {
        for x in xs {
            match x.var().and_then(|v| self.concats.get(&v)) {
                Some(parts) => self.flatten(parts.clone(), out),
                None => out.push(x),
            }
        }
    }

    fn end(&mut self, e: &mut End) {
        match e {
            End::Yield(xs) => self.count(&*xs),
            End::Again(xs) => self.count(xs.iter().map(|(_, a)| a)),
            End::Fail { message, at } => self.count([&*message, &*at]),
            End::If { cond, then, else_ } => {
                self.block(then);
                self.block(else_);
                self.count([&*cond]);
            }
            End::Match(m) => {
                for a in &mut m.arms {
                    self.block(&mut a.body);
                    a.guard.iter_mut().for_each(|g| self.block(g));
                    a.alts.iter_mut().flatten().for_each(|p| self.pat(p));
                }
                // The values that no arm looks at
                for k in (0..m.on.len()).rev() {
                    if m.arms.iter().all(|a| a.alts.iter().all(|ps| ps[k] == Pat::Any)) {
                        m.on.remove(k);
                        m.arms.iter_mut().flat_map(|a| &mut a.alts).for_each(|ps| drop(ps.remove(k)));
                    }
                }
                for a in &mut m.arms {
                    a.alts.dedup();
                }
                self.count(&m.on);
            }
        }
    }

    /// Remove the variables that are not used, and the tests that always succeed
    fn pat(&self, p: &mut Pat) {
        for q in p.parts_mut() {
            self.pat(q);
        }
        *p = match std::mem::replace(p, Pat::Any) {
            Pat::Bind(v, q) if !self.used(v) => *q,
            Pat::Tuple(ps) if ps.iter().all(|p| *p == Pat::Any) => Pat::Any,
            Pat::Record { fields, .. } if fields.iter().all(|p| *p == Pat::Any) => Pat::Any,
            Pat::List { items, rest: Some(r) } if items.is_empty() => *r,
            p => p,
        };
    }
}

/// Without the values it yields
fn no_value(e: &mut End) {
    if let End::Yield(xs) = e {
        xs.clear();
    }
    e.branches_mut().into_iter().for_each(|b| no_value(&mut b.end));
}

/// Number the variables in the order of their definitions, and make their names unique
fn number(f: &mut Fun) {
    let mut order: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
    defined(&f.body, &mut order);
    let mut to = vec![VarId(u32::MAX); f.vars.len()];
    let mut taken: HashSet<String> = HashSet::new();
    // How many variables have had each name, so that the next one is found at once
    let mut next: HashMap<String, usize> = HashMap::new();
    let mut vars = Vec::with_capacity(order.len());
    for (k, v) in order.into_iter().enumerate() {
        to[v.index()] = VarId(k as u32);
        let mut var = f.vars[v.index()].clone();
        let n = next.entry(var.name.clone()).or_insert(1);
        let mut name = var.name.clone();
        while !taken.insert(name.clone()) {
            *n += 1;
            name = format!("{}_{}", var.name, n);
        }
        var.name = name;
        vars.push(var);
    }
    f.vars = vars;
    f.params.iter_mut().for_each(|p| p.var = to[p.var.index()]);
    rename(&mut f.body, &mut |v| *v = to[v.index()]);
}

/// The variables that a block defines, in order
fn defined(b: &Block, out: &mut Vec<VarId>) {
    fn end(e: &End, out: &mut Vec<VarId>) {
        if let End::Match(m) = e {
            for a in &m.arms {
                // The alternatives bind the same ones
                a.alts[0].iter().for_each(|p| p.vars(out));
                a.guard.iter().for_each(|g| defined(g, out));
                defined(&a.body, out);
            }
        } else {
            e.branches().into_iter().for_each(|b| defined(b, out));
        }
    }
    for s in &b.stmts {
        match s {
            Stmt::Join { end: e, .. } => end(e, out),
            Stmt::Report { detail, .. } => defined(detail, out),
            _ => {}
        }
        out.extend(s.defines());
    }
    end(&b.end, out);
}

/// Call `f` on every variable of the block, at its definition and its uses
pub fn rename(b: &mut Block, f: &mut impl FnMut(&mut VarId)) {
    fn atom(a: &mut Atom, f: &mut impl FnMut(&mut VarId)) {
        if let Atom::Var(v) = a {
            f(v);
        }
    }
    fn pat(p: &mut Pat, f: &mut impl FnMut(&mut VarId)) {
        if let Pat::Bind(v, _) = p {
            f(v);
        }
        p.parts_mut().into_iter().for_each(|p| pat(p, f));
    }
    fn end(e: &mut End, f: &mut impl FnMut(&mut VarId)) {
        match e {
            End::Yield(xs) => xs.iter_mut().for_each(|a| atom(a, f)),
            End::Again(xs) => xs.iter_mut().for_each(|(_, a)| atom(a, f)),
            End::Fail { message, at } => {
                atom(message, f);
                atom(at, f);
            }
            End::If { cond, .. } => atom(cond, f),
            End::Match(m) => {
                m.on.iter_mut().for_each(|a| atom(a, f));
                for a in &mut m.arms {
                    a.alts.iter_mut().flatten().for_each(|p| pat(p, f));
                    a.guard.iter_mut().for_each(|g| rename(g, f));
                }
            }
        }
        e.branches_mut().into_iter().for_each(|b| rename(b, f));
    }
    for s in &mut b.stmts {
        match s {
            Stmt::Let { var, op } => {
                op.atoms_mut().into_iter().for_each(|a| atom(a, f));
                f(var);
            }
            Stmt::Do(op) => op.atoms_mut().into_iter().for_each(|a| atom(a, f)),
            Stmt::Unpack { pat: p, of } => {
                atom(of, f);
                pat(p, f);
            }
            Stmt::Join { vars, end: e } => {
                end(e, f);
                vars.iter_mut().for_each(&mut *f);
            }
            Stmt::Report { diagnostic, detail, .. } => {
                diagnostic.iter_mut().for_each(|a| atom(a, f));
                rename(detail, f);
            }
            Stmt::SetState { value, .. } => atom(value, f),
        }
    }
    end(&mut b.end, f);
}
