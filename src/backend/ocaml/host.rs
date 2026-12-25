//! The types that a module of the user's has already (`--types`, `crate::host`): what the generated code calls them,
//! and the change of locations from the parser's to theirs and back.
//!
//! The names go into those of the program, with the module in front, so what makes and matches values finds them there.

use super::{field, ident_ok, KEYWORDS};
use crate::backend::snake_case;
use crate::elab::types::{Payload, Ty, TypeKind};
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::host::{HostKind, HostType, HostTypes, Name, LOC_PARTS};
use crate::ir::code::{Atom, Code, Op, Prim, Stmt, Type, Visit};

/// A type of the host
#[derive(Clone, Debug)]
pub struct Host {
    /// With its module
    pub ml: String,
    /// The fields with the constructor and the location, if values of a variant type are records of these
    pub node: Option<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Hosts {
    /// By type. None: generated
    pub types: Vec<Option<Host>>,
    /// The type of locations, and its fields
    pub loc: Option<(String, Vec<String>)>,
}

fn type_name(t: &HostType) -> String {
    let usual = |s: &str| {
        let s = ident_ok(&snake_case(s)).to_ascii_lowercase();
        if KEYWORDS.contains(&s.as_str()) { format!("{}_", s) } else { s }
    };
    format!("{}.{}", t.module, t.name.host(usual))
}

fn in_module(t: &HostType, n: &Name) -> String {
    format!("{}.{}", t.module, n.host(field))
}

impl Hosts {
    pub fn new(table: &HostTypes, c: &Checked, names: &mut Names) -> Hosts {
        let mut out = Hosts { types: vec![], loc: None };
        for (k, t) in table.types.iter().enumerate() {
            out.types.push(t.as_ref().map(|t| {
                let names = &mut names.types[k];
                match (&t.kind, &c.types.decls[k].kind) {
                    (HostKind::Record(have), TypeKind::Record(fs)) => {
                        names.record.fields = fs.iter().map(|f| in_module(t, have.iter().find(|n| n.name == f.name).expect("checked"))).collect();
                    }
                    (HostKind::Variant(have), TypeKind::Variant(cs)) => {
                        for (d, n) in cs.iter().zip(&mut names.ctors) {
                            let h = have.iter().find(|h| h.name.name == d.name).expect("checked");
                            n.name = format!("{}.{}", t.module, h.name.host(ident_ok));
                            if let Payload::Record(fs) = &d.payload {
                                // (Those of a record in a constructor have no module)
                                let named = |f: &str| h.fields.iter().find(|x| x.name == f).map_or_else(|| field(f), |x| x.host(field));
                                n.fields = fs.iter().map(|f| named(&f.name)).collect();
                            }
                        }
                    }
                    _ => unreachable!("checked"),
                }
                Host { ml: type_name(t), node: t.node.as_ref().map(|[k, l]| (in_module(t, k), in_module(t, l))) }
            }));
        }
        out.loc = table.loc.as_ref().map(|t| {
            let HostKind::Record(have) = &t.kind else { unreachable!("checked") };
            (type_name(t), LOC_PARTS.iter().map(|p| in_module(t, have.iter().find(|n| n.name == *p).expect("checked"))).collect())
        });
        out
    }

    pub fn get(&self, def: usize) -> Option<&Host> {
        self.types.get(def)?.as_ref()
    }

    /// The functions that change a location to the host's and back. The host's has no offset: it is 0
    pub fn conversions(&self) -> String {
        let Some((ty, f)) = &self.loc else { return String::new() };
        format!(
            "let[@inline] ty_to_host (l : loc) : {ty} =
  {{ {} = l.start.line; {} = l.start.col; {} = l.end_.line; {} = l.end_.col }}
let ty_of_host (l : {ty}) : loc =
  {{ start = {{ offset = 0; line = l.{}; col = l.{} }}; end_ = {{ offset = 0; line = l.{}; col = l.{} }} }}
let ty_same_start (a : loc) (b : loc) : bool = a.start.line = b.start.line && a.start.col = b.start.col

",
            f[0], f[1], f[2], f[3], f[0], f[1], f[2], f[3]
        )
    }
}

/// What this backend cannot do with the table
pub fn problems(table: &HostTypes, c: &Checked, code: &Code) -> Vec<String> {
    let mut out = vec![];
    let word = |s: &str, first: fn(char) -> bool| s.starts_with(first) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'') && !KEYWORDS.contains(&s);
    let lower = |c: char| c.is_ascii_lowercase() || c == '_';
    let upper = |c: char| c.is_ascii_uppercase();
    for t in table.types.iter().flatten().chain(&table.loc) {
        if !t.module.split('.').all(|m| word(m, upper)) {
            out.push(format!("`{}` is not the name of an OCaml module", t.module));
        }
        let (mut small, mut big): (Vec<&Name>, Vec<&Name>) = (vec![&t.name], vec![]);
        small.extend(t.node.iter().flatten());
        match &t.kind {
            HostKind::Record(fs) => small.extend(fs),
            HostKind::Variant(cs) => {
                big.extend(cs.iter().map(|c| &c.name));
                small.extend(cs.iter().flat_map(|c| &c.fields));
            }
        }
        let bad = |n: &&Name, first: fn(char) -> bool| n.host.as_ref().is_some_and(|h| !word(h, first));
        for (n, what) in small.iter().filter(|n| bad(n, lower)).map(|n| (n, "types and fields")).chain(big.iter().filter(|n| bad(n, upper)).map(|n| (n, "constructors"))) {
            out.push(format!("`{}` cannot be the name of `{}` in OCaml: not one of {}", n.host.as_ref().unwrap(), n.name, what));
        }
    }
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
            out.push(format!("`{}` has locations in a list, option, map or tuple, which the types of a table cannot have in OCaml", d.name));
        }
        let TypeKind::Variant(cs) = &d.kind else { continue };
        for x in cs {
            if matches!(&x.payload, Payload::Record(fs) if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc)) {
                out.push(format!("`{}` has a field `loc: loc`, which the types of a table cannot have in OCaml", x.name));
            }
        }
    }
    let mut reads = Reads { table, code, found: vec![], vars: &[] };
    for f in &code.funs {
        reads.vars = &f.vars;
        f.body.visit(&mut reads);
    }
    for k in reads.found {
        out.push(format!("the actions read the location of a `{0}`, which it does not have in the table: write `type {0} {{ kind, loc }} =`", c.types.decls[k].name));
    }
    out.dedup();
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
                if self.table.types[*d].as_ref().is_some_and(|t| t.node.is_none()) && !self.found.contains(d) {
                    self.found.push(*d);
                }
            }
        }
    }
}
