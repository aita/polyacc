//! The types that a module of the user's has already (`--types`, `crate::host`): what the generated code calls them,
//! and the change of locations from the parser's to theirs and back.
//!
//! The names go into those of the program, with the module in front, so what makes and matches values finds them there.

use super::{field, ident_ok, KEYWORDS};
use crate::backend::snake_case;
use crate::elab::types::{Payload, TypeKind};
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::host::{HostKind, HostType, HostTypes, Name, LOC_PARTS};
use crate::ir::code::Code;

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
                Host { ml: type_name(t), node: t.tag.as_ref().zip(t.loc.as_ref()).map(|(k, l)| (in_module(t, k), in_module(t, l))) }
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
        small.extend(t.tag.iter().chain(&t.loc));
        match &t.kind {
            HostKind::Record(fs) => small.extend(fs),
            HostKind::Variant(cs) => {
                big.extend(cs.iter().map(|c| &c.name));
                small.extend(cs.iter().flat_map(|c| &c.fields));
                for c in cs.iter().filter(|c| !c.positions.is_empty()) {
                    out.push(format!("the fields of `{}` have no names in OCaml: write it without `(..)`", c.name.name));
                }
            }
        }
        let bad = |n: &&Name, first: fn(char) -> bool| n.host.as_ref().is_some_and(|h| !word(h, first));
        for (n, what) in small.iter().filter(|n| bad(n, lower)).map(|n| (n, "types and fields")).chain(big.iter().filter(|n| bad(n, upper)).map(|n| (n, "constructors"))) {
            out.push(format!("`{}` cannot be the name of `{}` in OCaml: not one of {}", n.host.as_ref().unwrap(), n.name, what));
        }
    }
    out.extend(crate::backend::host::problems(table, c, code, "OCaml", "by kind at loc"));
    out.dedup();
    out
}
