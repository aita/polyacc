//! The types that a package of the user's has already (`--types`, `crate::backend::host`).
//!
//! Their values are made with constructors, whose arguments are in the order of the table with the location last, and
//! read with methods, as those of records are. A location is changed to the host's when a value is made, and back where
//! one is read.

use super::{style::JavaStyle, types::Cx, Emitter, KEYWORDS};
use crate::backend::host::{Host, Hosts};
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::grammar::Grammar;
use crate::ir::code::*;

pub fn hosts(c: &Checked) -> Hosts {
    c.output.types.as_ref().map(|t| Hosts::new(t, c, &JavaStyle::new(c))).unwrap_or_default()
}

/// The names have the package or class before them. (An import could be in the way of another name)
pub fn apply(hosts: &Hosts, names: &mut Names) {
    hosts.apply(names, |m, n| format!("{}.{}", hosts.modules[m], n), |_, n| n.into());
}

/// The class of a constructor or the constant of an enum: in the type, or beside it (`.Num`)
pub fn ctor(hosts: &Hosts, h: &Host, k: usize) -> String {
    let (module, n) = (&hosts.modules[h.module], &h.ctors[k].0);
    if n.starts_with('.') { format!("{}{}", module, n) } else { format!("{}.{}.{}", module, h.name, n) }
}

/// What makes a value: a constructor, or, if its parameters are not in the order of the spec, a method that calls it.
/// (The arguments must be evaluated in the order of the spec)
pub fn maker(x: &Cx, ty: usize, ctor: Option<usize>) -> String {
    let h = x.hosts.get(ty).expect("a type of the host");
    if h.order[ctor.unwrap_or(0)].is_sorted() {
        format!("new {}", ctor.map_or(x.name(ty).into(), |k| x.ctor(ty, k)))
    } else {
        format!("tyNewT{}_{}", ty, ctor.unwrap_or(0))
    }
}

impl Emitter<'_> {
    pub(super) fn hosted(&mut self) {
        let x = self.x;
        if x.hosts.modules.is_empty() {
            return;
        }
        self.line("// ---------------- Types of the program ----------------");
        self.line("");
        if let Some(l) = &x.hosts.loc {
            let ty = format!("{}.{}", x.hosts.modules[l.module], l.name);
            let parts = ["l.start().line()", "l.start().col()", "l.end().line()", "l.end().col()"];
            self.line(format!("static {} tyToHost(Loc l) {{", ty));
            self.line(format!("    return new {}({});", ty, l.order.iter().map(|k| parts[*k]).collect::<Vec<_>>().join(", ")));
            self.line("}");
            self.line("");
            let f = &l.fields;
            self.line("/** The host's locations have no offset: it is 0. */");
            self.line(format!("static Loc tyOfHost({} l) {{", ty));
            self.line(format!("    return new Loc(new Pos(0, l.{}(), l.{}()), new Pos(0, l.{}(), l.{}()));", f[0], f[1], f[2], f[3]));
            self.line("}");
            self.line("");
            self.line("static boolean tySameLine(Loc a, Loc b) {");
            self.line("    return a.start().line() == b.start().line() && a.start().col() == b.start().col();");
            self.line("}");
            self.line("");
        }
        for (i, d) in x.types().defs.iter().enumerate() {
            let Some(h) = x.hosts.get(i).filter(|h| !h.is_enum) else { continue };
            let made: Vec<(Option<usize>, &[Field])> = match &d.kind {
                TypeDefKind::Variant(cs) => cs.iter().enumerate().map(|(k, c)| (Some(k), &c.fields[..])).collect(),
                TypeDefKind::Record(fs) => vec![(None, &fs[..])],
            };
            for (k, fields) in &made {
                let order = &h.order[k.unwrap_or(0)];
                if order.is_sorted() {
                    continue;
                }
                let class = k.map_or(x.name(i).to_string(), |k| x.ctor(i, k));
                let ty = |f: &Field| if *x.types().get(f.ty) == Type::Loc { x.host_loc() } else { x.java(f.ty) };
                let mut params: Vec<String> = fields.iter().enumerate().map(|(j, f)| format!("{} a{}", ty(f), j)).collect();
                let mut args: Vec<String> = order.iter().map(|j| format!("a{}", j)).collect();
                if h.loc.is_some() {
                    params.push(format!("{} l", x.host_loc()));
                    args.push("l".into());
                }
                self.line(format!("static {} {}({}) {{", class, maker(x, i, *k), params.join(", ")));
                self.line(format!("    return new {}({});", class, args.join(", ")));
                self.line("}");
                self.line("");
            }
            let TypeDefKind::Variant(cs) = &d.kind else { continue };
            // (The type need not be sealed, nor have a method for the location itself)
            let other = "        default -> throw new IllegalStateException(\"a value of a class that is not in the table\");";
            if let Some(l) = &h.loc {
                self.line(format!("static Loc tyLocT{}({} v) {{", i, x.name(i)));
                self.line("    return switch (v) {");
                for k in 0..cs.len() {
                    self.line(format!("        case {} n -> tyOfHost(n.{}());", x.ctor(i, k), l));
                }
                self.line(other);
                self.line("    };");
                self.line("}");
                self.line("");
            }
            self.line(format!("static {0} tyAtT{1}(Loc l, {0} v) {{", x.name(i), i));
            if h.loc.is_some() {
                self.line("    return switch (v) {");
                for (k, (_, fields)) in h.ctors.iter().enumerate() {
                    let args: Vec<String> = fields.iter().map(|f| format!("n.{}()", f)).chain(["tyToHost(l)".into()]).collect();
                    self.line(format!("        case {} n -> {}({});", x.ctor(i, k), maker(x, i, Some(k)), args.join(", ")));
                }
                self.line(other);
                self.line("    };");
            } else {
                self.line("    return v;");
            }
            self.line("}");
            self.line("");
        }
    }
}

/// What this backend cannot do with the table
pub fn problems(c: &Checked, g: &Grammar) -> Vec<String> {
    let Some(table) = &c.output.types else { return vec![] };
    let code = crate::lower::lower(c, g, false);
    let mut out = crate::backend::host::problems(table, c, &code, "Java", "{ loc }");
    // (The last ones are keywords only in some places)
    let words = &KEYWORDS[..KEYWORDS.iter().position(|k| *k == "var").expect("a keyword")];
    let ident = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || "_$".contains(c)) && s.chars().all(|c| c.is_ascii_alphanumeric() || "_$".contains(c)) && s != "_" && !words.contains(&s);
    let types = |s: &str| s.split('.').all(|n| ident(n) && !["var", "yield", "record", "sealed", "permits"].contains(&n));
    let hosts = hosts(c);
    for m in &hosts.modules {
        if !m.split('.').all(ident) {
            out.push(format!("`{}` is not the name of a Java package or class", m));
        }
    }
    for h in hosts.types.iter().flatten().filter(|h| !h.is_enum) {
        for (n, _) in h.ctors.iter().filter(|(n, _)| Some(&n[..]) == h.name.rsplit('.').next()) {
            out.push(format!("a class `{0}` cannot be in another `{0}` in Java: write `as \".{0}\"` if it is beside it", n));
        }
    }
    for (what, n, _) in hosts.names() {
        let ok = match what {
            "type" => types(n),
            "constructor" => types(n.strip_prefix('.').unwrap_or(n)),
            _ => ident(n),
        };
        if !ok {
            out.push(format!("`{}` cannot be the name of a {} in Java", n, what));
        }
    }
    out
}
