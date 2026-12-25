//! Types in OCaml: how they are written, their definitions, S-expressions, and the helpers for the
//! variants that have constructors with a location of their own.

use super::{ml_str, Emitter};
use crate::emit::{NestPolicy, Program};
use crate::ir::code::*;

/// How a declared type is represented
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enum,
    /// A record of the constructor and its location
    Variant,
    Record,
    /// A record that the runtime defines
    SyntaxError,
}

/// What the parts of the backend read
pub struct Cx<'a> {
    pub hosts: super::host::Hosts,
    pub p: &'a Program<'a>,
    /// Pact's `int` is `int64`, else OCaml's `int`
    pub int64: bool,
    pub policy: NestPolicy,
}

impl<'a> Cx<'a> {
    pub fn types(&self) -> &'a Types {
        &self.p.code.types
    }

    pub fn kind(&self, def: usize) -> Kind {
        let d = &self.types().defs[def];
        match &d.kind {
            _ if def == self.p.c.syntax_error_type.0 as usize => Kind::SyntaxError,
            TypeDefKind::Variant(_) if d.is_enum => Kind::Enum,
            TypeDefKind::Variant(_) => Kind::Variant,
            TypeDefKind::Record(_) => Kind::Record,
        }
    }

    /// The name of a declared type
    pub fn name(&self, def: usize) -> &'a str {
        &self.p.names.types[def].name
    }

    pub fn ctor(&self, def: usize, ctor: usize) -> &'a str {
        &self.p.names.types[def].ctors[ctor].name
    }

    /// The OCaml type of a declared type
    pub fn ml_def(&self, def: usize) -> String {
        self.hosts.get(def).map_or_else(|| self.name(def).into(), |h| h.ml.clone())
    }

    /// The type of the diagnostics in reports: `unit` if none are declared
    pub fn diag(&self) -> &'a str {
        self.p.c.diagnostic_type.map_or("unit", |d| self.name(d.0 as usize))
    }

    /// The OCaml type of a value
    pub fn ml(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::Int => if self.int64 { "int64" } else { "int" }.into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Str => "string".into(),
            Type::Loc => "loc".into(),
            Type::Unit => "unit".into(),
            Type::Named(d) => self.ml_def(*d),
            Type::List(x) => format!("{} list", self.ml_atom(*x)),
            Type::Option(x) => format!("{} option", self.ml_atom(*x)),
            Type::Map(k, v) => format!("({}, {}) Pmap.t", self.ml(*k), self.ml(*v)),
            Type::Tuple(ts) => format!("({})", ts.iter().map(|t| self.ml_atom(*t)).collect::<Vec<_>>().join(" * ")),
        }
    }

    /// The same, in parentheses where it needs them as an operand of `*` or of a type constructor
    pub fn ml_atom(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::List(_) | Type::Option(_) => format!("({})", self.ml(t)),
            _ => self.ml(t),
        }
    }

    /// A function `Buffer.t -> t -> unit` that writes the canonical S-expression
    pub fn sexp_fn(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::Int => "ty_sexp_int".into(),
            Type::Float => "ty_sexp_float".into(),
            Type::Bool => "ty_sexp_bool".into(),
            Type::Str => "ty_sexp_str".into(),
            Type::Loc => "ty_sexp_loc".into(),
            Type::Unit => "ty_sexp_unit".into(),
            Type::Named(d) => format!("ty_sx_{}", self.name(*d)),
            Type::List(x) => format!("(ty_sexp_list {})", self.sexp_fn(*x)),
            Type::Option(x) => format!("(ty_sexp_option {})", self.sexp_fn(*x)),
            Type::Map(k, v) => format!("(ty_sexp_map {} {})", self.sexp_fn(*k), self.sexp_fn(*v)),
            Type::Tuple(ts) => {
                let vs: Vec<String> = (0..ts.len()).map(|i| format!("t{}", i)).collect();
                let parts: Vec<String> = ts.iter().zip(&vs).map(|(t, v)| format!("{} b {}", self.sexp_fn(*t), v)).collect();
                format!("(fun b ({}) -> Buffer.add_string b \"#(\"; {}; Buffer.add_char b ')')", vs.join(", "), parts.join("; Buffer.add_char b ' '; "))
            }
        }
    }
}

impl Emitter<'_> {
    pub(super) fn types(&mut self) {
        let x = self.x;
        let mut defs: Vec<String> = Vec::new();
        for (k, d) in x.types().defs.iter().enumerate() {
            if x.hosts.get(k).is_some() {
                continue;
            }
            let names = &x.p.names.types[k];
            match (x.kind(k), &d.kind) {
                (Kind::Enum, _) => {
                    let ctors: Vec<&str> = names.ctors.iter().map(|c| c.name.as_str()).collect();
                    defs.push(format!("(* The enum [{}] *)\n{} = {}", d.name, names.name, ctors.join(" | ")));
                }
                (Kind::Variant, TypeDefKind::Variant(cs)) => {
                    let kind = &names.parts["kind"];
                    defs.push(format!("(* The variant type [{}]: a constructor and its location *)\n{} = {} node", d.name, names.name, kind));
                    let ctor = |(c, n): (&CtorDef, &crate::emit::names::CtorNames)| {
                        let of = if c.fields.is_empty() {
                            String::new()
                        } else if c.labeled {
                            let parts: Vec<String> = c.fields.iter().zip(&n.fields).map(|(f, n)| format!("{} : {}", n, x.ml(f.ty))).collect();
                            format!(" of {{ {} }}", parts.join("; "))
                        } else {
                            let parts: Vec<String> = c.fields.iter().map(|f| match x.types().get(f.ty) {
                                Type::Tuple(_) => format!("({})", x.ml(f.ty)),
                                _ => x.ml_atom(f.ty),
                            }).collect();
                            format!(" of {}", parts.join(" * "))
                        };
                        format!("\n  | {}{}", n.name, of)
                    };
                    defs.push(format!("{} ={}", kind, cs.iter().zip(&names.ctors).map(ctor).collect::<String>()));
                }
                (Kind::Record, TypeDefKind::Record(fs)) => {
                    let parts: Vec<String> = names.record.fields.iter().zip(fs).map(|(f, fd)| format!("  {} : {};", f, x.ml(fd.ty))).collect();
                    defs.push(format!("(* The record type [{}] *)\n{} = {{\n{}\n}}", d.name, names.name, parts.join("\n")));
                }
                _ => {}
            }
        }
        for (i, d) in defs.iter().enumerate() {
            self.line(format!("{} {}", if i == 0 { "type" } else { "and" }, d));
            self.line("");
        }
    }

    /// For the types that have constructors with a field `loc : loc`, which is the location of the value:
    /// `ty_node_of_<type>` makes a value that has it, `ty_loc_of_<type>` reads it, and `ty_at_<type>` sets it
    pub(super) fn own_locs(&mut self) {
        let x = self.x;
        for (k, d) in x.types().defs.iter().enumerate() {
            let (TypeDefKind::Variant(cs), None) = (&d.kind, x.hosts.get(k)) else { continue };
            let own: Vec<&str> = cs.iter().enumerate().filter(|(_, c)| c.own_loc.is_some()).map(|(i, _)| x.ctor(k, i)).collect();
            if own.is_empty() {
                continue;
            }
            let rest = |s: &str| if own.len() == cs.len() { String::new() } else { format!(" | {}", s) };
            let read: Vec<String> = own.iter().map(|c| format!("{} {{ loc; _ }}", c)).collect();
            let set: Vec<String> = own.iter().map(|c| format!("{} r -> {} {{ r with loc = l }}", c, c)).collect();
            let (t, kind) = (x.name(k), &x.p.names.types[k].parts["kind"]);
            self.line(format!("let ty_node_of_{t} (kind : {kind}) : {t} =\n  {{ kind; loc = (match kind with {} -> loc{}) }}", read.join(" | "), rest("_ -> no_loc")));
            self.line(format!("let ty_loc_of_{t} (v : {t}) : loc = match v.kind with {} -> loc{}", read.join(" | "), rest("_ -> v.loc")));
            self.line(format!("let ty_at_{t} (l : loc) (v : {t}) : {t} =\n  {{ loc = l; kind = (match v.kind with {}{}) }}", set.join(" | "), rest("k -> k")));
            self.line("");
        }
    }

    pub(super) fn sexp(&mut self) {
        let x = self.x;
        let mut defs = Vec::new();
        // The expression that writes a constructor or record, whose field j is `at(j)`
        // (`host`: of a type of the host)
        let write = |open: &str, name: &str, close: &str, fields: &[Field], host: bool, at: &dyn Fn(usize) -> String| {
            if fields.is_empty() {
                let text = if open == "(" { name.to_string() } else { format!("{}{}{}", open, name, close) };
                return format!("Buffer.add_string b {}", ml_str(&text));
            }
            let mut out = String::new();
            for (j, f) in fields.iter().enumerate() {
                let label = f.name.as_ref().map_or(String::new(), |n| format!(":{} ", n));
                let before = if j == 0 { format!("{}{} {}", open, name, label) } else { format!(" {}", label) };
                let v = if host && *x.types().get(f.ty) == Type::Loc { format!("(ty_of_host {})", at(j)) } else { at(j) };
                out += &format!("Buffer.add_string b {}; {} b {}; ", ml_str(&before), x.sexp_fn(f.ty), v);
            }
            format!("{}Buffer.add_string b {}", out, ml_str(close))
        };
        for (k, d) in x.types().defs.iter().enumerate() {
            let names = &x.p.names.types[k];
            let host = x.hosts.get(k).is_some();
            let body = match (x.kind(k), &d.kind) {
                (Kind::Enum, TypeDefKind::Variant(cs)) => {
                    let arms: Vec<String> = cs.iter().zip(&names.ctors).map(|(c, n)| format!("{} -> {}", n.name, ml_str(&c.name))).collect();
                    format!("Buffer.add_string b (match v with {})", arms.join(" | "))
                }
                (Kind::Variant, TypeDefKind::Variant(cs)) => {
                    let mut arms = String::new();
                    for (c, n) in cs.iter().zip(&names.ctors) {
                        let vars: Vec<String> = (0..c.fields.len()).map(|j| format!("f{}", j)).collect();
                        let pat = if c.fields.is_empty() {
                            n.name.clone()
                        } else if c.labeled {
                            let binds: Vec<String> = n.fields.iter().zip(&vars).map(|(f, v)| format!("{} = {}", f, v)).collect();
                            format!("{} {{ {} }}", n.name, binds.join("; "))
                        } else {
                            format!("{} ({})", n.name, vars.join(", "))
                        };
                        arms += &format!("\n  | {} -> {}", pat, write("(", &c.name, ")", &c.fields, host, &|j| format!("f{}", j)));
                    }
                    let of = match x.hosts.get(k) {
                        None => "v.kind".to_string(),
                        Some(h) => h.node.as_ref().map_or("v".into(), |(kind, _)| format!("v.{}", kind)),
                    };
                    format!("match {} with{}", of, arms)
                }
                (Kind::Record, TypeDefKind::Record(fs)) => write("{", &d.name, "}", fs, host, &|j| format!("v.{}", names.record.fields[j])),
                _ => continue,
            };
            defs.push((&names.name, x.ml_def(k), body));
        }
        for (i, (name, ty, body)) in defs.iter().enumerate() {
            self.line(format!("{} ty_sx_{} (b : Buffer.t) (v : {}) : unit =\n  {}", if i == 0 { "let rec" } else { "and" }, name, ty, body));
            self.line("");
        }
        if !defs.is_empty() {
            self.line("(** The canonical S-expression of a value (identical in every target language; locations of");
            self.line("    constructors are left out). *)");
        }
        for (name, ty, _) in &defs {
            self.line(format!("let sexp_{} (v : {}) : string = ty_sexp ty_sx_{} v", name, ty, name));
        }
        self.line("");
    }
}
