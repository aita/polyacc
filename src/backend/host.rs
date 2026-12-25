//! What the backends share for the types that the host's code has already (`--types`, `crate::host`): their names in the
//! target, and what no target can do with them.

use crate::elab::types::{Payload, Ty, TypeKind};
use crate::elab::Checked;
use crate::emit::names::{Kind, Names, Style, What};
use crate::host::{HostKind, HostTypes, Name, LOC_PARTS};
use crate::ir::code::{Atom, Code, Op, Prim, Stmt, TyId, Type, TypeDefKind, Visit};

/// A type of the host. The names have no module
#[derive(Clone, Debug)]
pub struct Host {
    /// Of `Hosts::modules`
    pub module: usize,
    pub name: String,
    pub is_enum: bool,
    /// The field that says which constructor it is (TypeScript)
    pub tag: String,
    /// The field with the location, if there is one
    pub loc: Option<String>,
    /// The constructors: names and fields
    pub ctors: Vec<(String, Vec<String>)>,
    /// The fields of a record
    pub fields: Vec<String>,
    /// The fields in the order of the table: by constructor (one for a record), for those that must know it (Java)
    pub order: Vec<Vec<usize>>,
}

/// The type of locations
#[derive(Clone, Debug)]
pub struct HostLoc {
    pub module: usize,
    pub name: String,
    /// Those of `LOC_PARTS`
    pub fields: Vec<String>,
    /// The parts in the order of the table
    pub order: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Hosts {
    pub modules: Vec<String>,
    /// By type. None: generated
    pub types: Vec<Option<Host>>,
    pub loc: Option<HostLoc>,
}

/// The positions of the names in a list of the table, which may leave them out
fn order<'a>(have: &[Name], want: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let want: Vec<&str> = want.collect();
    if have.is_empty() { (0..want.len()).collect() } else { have.iter().map(|n| want.iter().position(|w| *w == n.name).expect("checked")).collect() }
}

impl Hosts {
    /// The names are those of the table, and else those that `style` gives if nothing is in the way
    pub fn new(table: &HostTypes, c: &Checked, style: &dyn Style) -> Hosts {
        let mut out = Hosts::default();
        let named = |w: What| style.name(w).expect("types and constructors have names").1;
        let field = |n: &str| style.field(n, false, false);
        for t in table.types.iter().flatten().chain(&table.loc) {
            if !out.modules.contains(&t.module) {
                out.modules.push(t.module.clone());
            }
        }
        let module = |m: &str| out.modules.iter().position(|x| x == m).expect("all are there");
        out.types = table
            .types
            .iter()
            .zip(&c.types.decls)
            .map(|(t, d)| {
                let t = t.as_ref()?;
                let kind = match &d.kind {
                    TypeKind::Record(_) => Kind::Record,
                    _ if d.is_enum() => Kind::Enum,
                    _ => Kind::Variant,
                };
                let ty = t.name.host(|n| named(What::Type(n)));
                let mut h = Host {
                    module: module(&t.module),
                    tag: t.tag.as_ref().map_or_else(|| "kind".into(), |n| n.host(|n| n.into())),
                    loc: t.loc.as_ref().map(|n| n.host(field)),
                    ctors: vec![],
                    fields: vec![],
                    order: vec![],
                    name: ty,
                    is_enum: kind == Kind::Enum,
                };
                match (&t.kind, &d.kind) {
                    (HostKind::Record(have), TypeKind::Record(fs)) => {
                        h.fields = fs.iter().map(|f| have.iter().find(|n| n.name == f.name).expect("checked").host(field)).collect();
                        h.order = vec![order(have, fs.iter().map(|f| f.name.as_str()))];
                    }
                    (HostKind::Variant(have), TypeKind::Variant(cs)) => {
                        for d in cs {
                            let x = have.iter().find(|x| x.name.name == d.name).expect("checked");
                            let name = x.name.host(|n| named(What::Ctor { ty: &h.name, spec_ty: &t.name.name, name: n, kind }));
                            let (fields, order) = match &d.payload {
                                Payload::Record(fs) => (
                                    fs.iter().map(|f| x.fields.iter().find(|n| n.name == f.name).map_or_else(|| field(&f.name), |n| n.host(field))).collect(),
                                    order(&x.fields, fs.iter().map(|f| f.name.as_str())),
                                ),
                                p => {
                                    let n = p.tys().len();
                                    ((0..n).map(|k| x.positions.get(k).map_or_else(|| style.position(k), |n| n.name.clone())).collect(), (0..n).collect())
                                }
                            };
                            h.ctors.push((name, fields));
                            h.order.push(order);
                        }
                    }
                    _ => unreachable!("checked"),
                }
                Some(h)
            })
            .collect();
        out.loc = table.loc.as_ref().map(|t| {
            let HostKind::Record(have) = &t.kind else { unreachable!("checked") };
            HostLoc {
                module: module(&t.module),
                name: t.name.host(|_| named(What::Type("loc"))),
                fields: LOC_PARTS.iter().map(|p| have.iter().find(|n| n.name == *p).expect("checked").host(field)).collect(),
                order: order(have, LOC_PARTS.iter().copied()),
            }
        });
        out
    }

    pub fn get(&self, def: usize) -> Option<&Host> {
        self.types.get(def)?.as_ref()
    }

    /// Put the names into those of the program. `ty` and `ctor` make the target's from the number of the module and the name
    pub fn apply(&self, names: &mut Names, ty: impl Fn(usize, &str) -> String, ctor: impl Fn(&Host, &str) -> String) {
        for (h, n) in self.types.iter().zip(&mut names.types) {
            let Some(h) = h else { continue };
            n.name = ty(h.module, &h.name);
            n.record.fields = h.fields.clone();
            for ((name, fields), n) in h.ctors.iter().zip(&mut n.ctors) {
                n.name = ctor(h, name);
                n.fields = fields.clone();
                n.auto_loc = h.loc.clone();
            }
        }
    }

    /// The parts of the host's values are seen outside the parser, although no rule may give them to its user
    pub fn publish(&self, p: &mut crate::emit::Program) {
        let types = &p.code.types;
        let mut todo: Vec<TyId> = vec![];
        for (d, _) in types.defs.iter().zip(&self.types).filter(|(_, h)| h.is_some()) {
            match &d.kind {
                TypeDefKind::Variant(cs) => todo.extend(cs.iter().flat_map(|c| &c.fields).map(|f| f.ty)),
                TypeDefKind::Record(fs) => todo.extend(fs.iter().map(|f| f.ty)),
            }
        }
        while let Some(t) = todo.pop() {
            p.facts[t.index()].public = true;
            match types.get(t) {
                Type::List(x) | Type::Option(x) => todo.push(*x),
                Type::Map(k, v) => todo.extend([*k, *v]),
                Type::Tuple(xs) => todo.extend(xs),
                _ => {}
            }
        }
    }

    /// All names of the table's types, with what they are and the number of the module, to be checked
    pub fn names(&self) -> Vec<(&'static str, &str, usize)> {
        let mut out = vec![];
        for h in self.types.iter().flatten() {
            out.push(("type", h.name.as_str(), h.module));
            for (n, fs) in &h.ctors {
                out.push(("constructor", n, h.module));
                out.extend(fs.iter().map(|f| ("field", f.as_str(), h.module)));
            }
            out.extend(h.fields.iter().chain(&h.loc).map(|f| ("field", f.as_str(), h.module)));
        }
        if let Some(l) = &self.loc {
            out.push(("type", &l.name, l.module));
            out.extend(l.fields.iter().map(|f| ("field", f.as_str(), l.module)));
        }
        out
    }
}

/// What no target can do with the table. `lang`: its name. `loc`: how a table says that the values of a type have a location
pub fn problems(table: &HostTypes, c: &Checked, code: &Code, lang: &str, loc: &str) -> Vec<String> {
    let mut out = vec![];
    for (t, d) in table.types.iter().zip(&c.types.decls) {
        if t.is_none() {
            continue;
        }
        let parts: Vec<Ty> = match &d.kind {
            TypeKind::Variant(cs) => cs.iter().flat_map(|c| c.payload.tys()).collect(),
            TypeKind::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
            TypeKind::Pending => vec![],
        };
        // (They would need a copy of the list or the like)
        if parts.iter().any(|t| *t != Ty::Loc && has_loc(t)) {
            out.push(format!("`{}` has locations in a list, option, map or tuple, which the types of a table cannot have in {}", d.name, lang));
        }
        let TypeKind::Variant(cs) = &d.kind else { continue };
        for x in cs {
            if matches!(&x.payload, Payload::Record(fs) if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc)) {
                out.push(format!("`{}` has a field `loc: loc`, which the types of a table cannot have in {}", x.name, lang));
            }
        }
    }
    let mut reads = Reads { table, code, found: vec![], vars: &[] };
    for f in &code.funs {
        reads.vars = &f.vars;
        f.body.visit(&mut reads);
    }
    for k in reads.found {
        out.push(format!("the actions read the location of a `{0}`, which it does not have in the table: write `type {0} {1} =`", c.types.decls[k].name, loc));
    }
    out
}

/// What the targets whose trees are in an arena cannot have in a table: two types that are one in the host, and that of
/// the diagnostics
pub fn generated_only(table: &HostTypes, c: &Checked, lang: &str) -> Vec<String> {
    let mut out = vec![];
    for (k, (t, d)) in table.types.iter().zip(&c.types.decls).enumerate() {
        let Some(t) = t else { continue };
        if c.diagnostic_type.is_some_and(|x| x.0 as usize == k) {
            out.push(format!("`{}` is the type of the diagnostics, which is always generated in {}: take it out of the table", d.name, lang));
        }
        let host = |t: &crate::host::HostType| (t.module.clone(), t.space.clone(), t.name.host.clone().unwrap_or_else(|| t.name.name.clone()));
        for (u, e) in table.types.iter().zip(&c.types.decls).take(k).filter_map(|(u, e)| Some((u.as_ref()?, e))) {
            if host(t) == host(u) {
                out.push(format!("`{}` and `{}` are the same type in the table, which they cannot be in {}", e.name, d.name, lang));
            }
        }
    }
    out
}

fn has_loc(t: &Ty) -> bool {
    match t {
        Ty::Loc => true,
        Ty::List(x) | Ty::Option(x) => has_loc(x),
        Ty::Map(k, v) => has_loc(k) || has_loc(v),
        Ty::Tuple(xs) => xs.iter().any(has_loc),
        _ => false,
    }
}

/// The types whose location the code reads, although the host's values have none
struct Reads<'a> {
    table: &'a HostTypes,
    code: &'a Code,
    found: Vec<usize>,
    vars: &'a [crate::ir::code::Var],
}

impl Visit for Reads<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if let Some(Op::Prim(Prim::LocOf, xs)) = s.op() {
            if let Some(Type::Named(d)) = xs.first().and_then(Atom::var).map(|v| self.code.types.get(self.vars[v.index()].ty)) {
                if self.table.types[*d].as_ref().is_some_and(|t| t.loc.is_none()) && !self.found.contains(d) {
                    self.found.push(*d);
                }
            }
        }
    }
}
