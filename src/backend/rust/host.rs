//! The types that a module of the user's has already (`--types`, `crate::backend::host`).
//!
//! Its values are in the arena, like the generated ones, but without a handle: `&'a crate::ast::Expr<'a>`, whose
//! constructors are an enum in one of its fields or the type itself. A location is changed to the host's there, and back
//! where one is read.

use super::types::{Cx, Kind};
use super::{rs_str, style::RustStyle, Emitter, KEYWORDS};
use crate::backend::host::{Host, Hosts};
use crate::elab::types::{TypeDecl, TypeKind};
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::grammar::Grammar;
use crate::host::HostKind;
use crate::ir::code::*;

#[derive(Default)]
pub struct RustHosts {
    pub all: Hosts,
    /// By type: the enum of its constructors with the module, if it is not the type itself
    kinds: Vec<Option<String>>,
    /// By type and constructor: the fields that have names only in the host
    named: Vec<Vec<bool>>,
}

impl RustHosts {
    pub fn new(c: &Checked) -> RustHosts {
        let Some(table) = &c.output.types else { return RustHosts::default() };
        let mut out = RustHosts { all: Hosts::new(table, c, &RustStyle), ..RustHosts::default() };
        for ((t, h), d) in table.types.iter().zip(&out.all.types).zip(&c.types.decls) {
            let kind = t.as_ref().zip(h.as_ref()).filter(|(t, _)| t.tag.is_some());
            out.kinds.push(kind.map(|(t, h)| format!("{}::{}", t.module, t.tag_type.clone().unwrap_or_else(|| format!("{}Kind", h.name)))));
            // (In the order of the spec)
            out.named.push(match t.as_ref().map(|t| &t.kind) {
                Some(HostKind::Variant(have)) => ctors(d).map(|n| have.iter().any(|x| x.name.name == *n && !x.positions.is_empty())).collect(),
                _ => vec![],
            });
        }
        out
    }

    pub fn get(&self, def: usize) -> Option<&Host> {
        self.all.get(def)
    }

    pub fn has_loc(&self) -> bool {
        self.all.loc.is_some()
    }

    pub fn apply(&self, names: &mut Names) {
        self.all.apply(names, |m, n| format!("{}::{}", self.all.modules[m], n), |_, n| n.into());
    }

    pub fn kind(&self, def: usize) -> Option<&str> {
        self.kinds.get(def)?.as_deref()
    }

    /// Whether the fields are written with names: `Bin { left, right }`
    pub fn labeled(&self, def: usize, ctor: usize, spec: bool) -> bool {
        spec || self.named.get(def).and_then(|n| n.get(ctor)) == Some(&true)
    }
}

fn ctors(d: &TypeDecl) -> impl Iterator<Item = &String> {
    let cs = if let TypeKind::Variant(cs) = &d.kind { &cs[..] } else { &[] };
    cs.iter().map(|c| &c.name)
}

impl Cx<'_> {
    /// `crate::ast::Expr<'a>`, or without the lifetime if it has no reference
    pub fn host_ty(&self, def: usize, lt: &str) -> String {
        if self.has_lifetime(def) { format!("{}<{}>", self.name(def), lt) } else { self.name(def).into() }
    }

    /// The value of a type of the host in the arena. `kind`: the constructor; `loc`: the host's location
    pub fn host_node(&self, def: usize, kind: &str, loc: &str) -> String {
        let h = self.host.get(def).expect("a type of the host");
        if self.host.kind(def).is_none() {
            return kind.into();
        }
        let loc = h.loc.as_ref().map_or(String::new(), |l| if l == loc { format!(", {}", l) } else { format!(", {}: {}", l, loc) });
        format!("{} {{ {}: {}{} }}", self.name(def), h.tag, kind, loc)
    }
}

impl Emitter<'_> {
    /// What the generated code needs for the host's types: the copies into another arena and locations
    pub(super) fn host_type(&mut self, def: usize) {
        let x = self.x;
        let (name, names, h) = (x.name(def), &x.p.names.types[def], x.host.get(def).expect("a type of the host"));
        let copy = |f: &Field, v: String| if *x.types().get(f.ty) == Type::Loc { v } else { format!("{}.copy_into(a)", v) };
        let lines = match x.kind(def) {
            Kind::Enum => {
                self.line(format!("ty_arena_plain!({});", name));
                self.line("");
                return;
            }
            Kind::Variant => {
                let arms: Vec<String> = names
                    .ctors
                    .iter()
                    .zip(x.types().ctors(def))
                    .enumerate()
                    .map(|(k, (n, c))| {
                        let part = |copied: bool| x.shape(def, k, c, n, |j| if copied { copy(&c.fields[j], format!("f{}", j)) } else { format!("f{}", j) });
                        format!("    {}::{} => {}::{},", x.inner(def), part(false), x.inner(def), part(true))
                    })
                    .collect();
                let on = if x.host.kind(def).is_some() { format!("self.{}", h.tag) } else { "*self".into() };
                let loc = h.loc.as_ref().map_or(String::new(), |l| format!("self.{}", l));
                [vec![format!("let k = match {} {{", on)], arms, vec!["};".into(), format!("a.alloc({})", x.host_node(def, "k", &loc))]].concat()
            }
            _ => {
                let fs: Vec<String> = names.record.fields.iter().zip(x.types().fields(def)).map(|(f, d)| format!("{}: {}", f, copy(d, format!("self.{}", f)))).collect();
                vec![format!("a.alloc({} {{ {} }})", name, fs.join(", "))]
            }
        };
        let (a, b, l, s, st) = (x.host_ty(def, "'a"), x.host_ty(def, "'b"), x.host_ty(def, "'l"), x.host_ty(def, "'s"), x.host_ty(def, "'static"));
        self.line(format!("unsafe impl Family for &'static {} {{", st));
        self.line(format!("    type At<'a> = &'a {};", a));
        self.line(format!("    fn shorten<'s, 'l: 's>(v: &'l {}) -> &'s {} {{\n        v\n    }}\n}}\n", l, s));
        self.line(format!("unsafe impl<'a> ArenaValue<'a> for &'a {} {{", a));
        self.line(format!("    type Static = &'static {};", st));
        self.line(format!("    fn copy_into<'b>(self, a: &'b Arena) -> &'b {} {{", b));
        lines.iter().for_each(|l| self.line(format!("        {}", l)));
        self.line("    }\n}\n");
    }

    pub(super) fn host_locs(&mut self) {
        let Some(l) = &self.x.host.all.loc else { return };
        let (ty, f) = (format!("{}::{}", self.x.host.all.modules[l.module], l.name), &l.fields);
        self.line(format!("fn ty_to_host(l: Loc) -> {} {{", ty));
        self.line(format!("    {} {{ {}: l.start.line as _, {}: l.start.col as _, {}: l.end.line as _, {}: l.end.col as _ }}\n}}\n", ty, f[0], f[1], f[2], f[3]));
        self.line("/// The host's locations have no offset: it is 0");
        self.line(format!("fn ty_of_host(l: {}) -> Loc {{", ty));
        let pos = |a: &str, b: &str| format!("Pos {{ offset: 0, line: l.{} as usize, col: l.{} as usize }}", a, b);
        self.line(format!("    Loc {{ start: {}, end: {} }}\n}}\n", pos(&f[0], &f[1]), pos(&f[2], &f[3])));
        self.line("fn ty_same_start(a: Loc, b: Loc) -> bool {\n    (a.start.line, a.start.col) == (b.start.line, b.start.col)\n}\n");
    }

    pub(super) fn host_sexp(&mut self, def: usize) {
        let x = self.x;
        let (names, h, d) = (&x.p.names.types[def], x.host.get(def).expect("a type of the host"), &x.types().defs[def]);
        let text = |f: &Field, v: String| if *x.types().get(f.ty) == Type::Loc { format!("ty_of_host({})", v) } else { v };
        // An enum is a value, the others are references
        let (r, whole) = if d.is_enum { ("", "*self") } else { ("&", "**self") };
        self.line(format!("impl ToSexp for {}{} {{", r, x.host_ty(def, "'_")));
        self.line("    fn sexp(&self, out: &mut String) {");
        if let TypeDefKind::Record(fs) = &d.kind {
            for (k, (n, f)) in names.record.fields.iter().zip(fs).enumerate() {
                self.line(format!("        out.push_str({});", rs_str(&format!("{}:{} ", if k == 0 { format!("{{{} ", d.name) } else { " ".into() }, f.name.as_ref().expect("a name")))));
                self.line(format!("        {}.sexp(out);", text(f, format!("self.{}", n))));
            }
            self.line(format!("        out.push_str({});", rs_str(&if fs.is_empty() { format!("{{{}}}", d.name) } else { "}".into() })));
        } else {
            self.line(format!("        match {} {{", if x.host.kind(def).is_some() { format!("self.{}", h.tag) } else { whole.into() }));
            for (k, (n, c)) in names.ctors.iter().zip(x.types().ctors(def)).enumerate() {
                self.line(format!("            {}::{} => {{", x.inner(def), x.shape(def, k, c, n, |j| format!("ty_f{}", j))));
                for (j, f) in c.fields.iter().enumerate() {
                    let label = f.name.as_ref().map_or(String::new(), |n| format!(":{} ", n));
                    self.line(format!("                out.push_str({});", rs_str(&if j == 0 { format!("({} {}", c.name, label) } else { format!(" {}", label) })));
                    self.line(format!("                {}.sexp(out);", text(f, format!("ty_f{}", j))));
                }
                self.line(format!("                out.push_str({});", rs_str(if c.fields.is_empty() { &c.name } else { ")" })));
                self.line("            }");
            }
            self.line("        }");
        }
        self.line("    }\n}\n");
    }
}

/// What this backend cannot do with the table
pub fn problems(c: &Checked, g: &Grammar) -> Vec<String> {
    let Some(table) = &c.output.types else { return vec![] };
    let code = crate::lower::lower(c, g, false);
    let mut out = crate::backend::host::problems(table, c, &code, "Rust", "by kind at loc");
    out.extend(crate::backend::host::generated_only(table, c, "Rust"));
    let ident = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s != "_" && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !KEYWORDS.contains(&s);
    let raw = |s: &str| ident(s.strip_prefix("r#").unwrap_or(s));
    // (`crate`, `super` and `self` are keywords)
    let path = |s: &str| {
        !["", "::"].contains(&s) && s.split("::").skip_while(|p| ["crate", "super", "self", ""].contains(p)).all(raw)
    };
    let hosts = RustHosts::new(c);
    for m in hosts.all.modules.iter().filter(|m| !path(m)) {
        out.push(format!("`{}` is not the path of a Rust module", m));
    }
    let kinds = table.types.iter().flatten().filter_map(|t| t.tag_type.as_deref()).map(|n| ("type", n));
    let tags = table.types.iter().flatten().filter_map(|t| t.tag.as_ref()?.host.as_deref()).map(|n| ("field", n));
    for (what, n) in hosts.all.names().into_iter().map(|(what, n, _)| (what, n)).chain(kinds).chain(tags) {
        if !(raw(n) || what == "type" && path(n)) {
            out.push(format!("`{}` cannot be the name of a {} in Rust", n, what));
        }
    }
    out
}
