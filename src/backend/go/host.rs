//! The types that a package of the user's has already (`--types`, `crate::backend::host`).
//!
//! They have the same form as those of the parser: an interface with pointers to a struct for each constructor, pointers
//! to structs for records, constants for enumerations. But they lack the methods that the parser gives its own, so
//! functions with a type switch do that. A location is changed to the host's when a value is made, and back where one is
//! read.

use super::{go_str, style::GoStyle, Emitter, KEYWORDS};
use crate::backend::host::Hosts;
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::grammar::Grammar;
use crate::ir::code::*;

pub fn hosts(c: &Checked, g: &Grammar) -> Hosts {
    c.output.types.as_ref().map(|t| Hosts::new(t, c, &GoStyle::new(c, g))).unwrap_or_default()
}

/// The package of the parser itself
const HERE: &str = ".";

/// The name of the import of a package. None: it is that of the parser
fn alias(hosts: &Hosts, module: usize) -> Option<String> {
    (hosts.modules[module] != HERE).then(|| if module == 0 { "tyAst".into() } else { format!("tyAst{}", module + 1) })
}

fn qualified(hosts: &Hosts, module: usize, n: &str) -> String {
    alias(hosts, module).map_or(n.into(), |a| format!("{}.{}", a, n))
}

pub fn apply(hosts: &Hosts, names: &mut Names) {
    hosts.apply(names, |m, n| qualified(hosts, m, n), |h, n| qualified(hosts, h.module, n));
}

impl Emitter<'_> {
    pub(super) fn host_imports(&mut self) {
        let hosts = &self.x.hosts;
        let all: Vec<String> = hosts.modules.iter().enumerate().filter_map(|(k, m)| Some(format!("\t{} {}", alias(hosts, k)?, go_str(m)))).collect();
        if !all.is_empty() {
            self.line("");
            all.iter().for_each(|l| self.line(l));
        }
    }

    pub(super) fn hosted(&mut self) {
        let x = self.x;
        if x.hosts.modules.is_empty() {
            return;
        }
        self.line("// ---------------- Types of the program ----------------");
        self.line("");
        self.line("// tyIsA is whether the value of an interface has this type.");
        self.line("func tyIsA[T any](x any) bool { _, ok := x.(T); return ok }");
        self.line("");
        if let Some(l) = &x.hosts.loc {
            let (ty, f) = (qualified(&x.hosts, l.module, &l.name), &l.fields);
            self.line(format!("func tyToHost(l Loc) {} {{", ty));
            self.line(format!("\treturn {}{{{}: l.Start.Line, {}: l.Start.Col, {}: l.End.Line, {}: l.End.Col}}", ty, f[0], f[1], f[2], f[3]));
            self.line("}");
            self.line("");
            self.line("// tyOfHost is the location without its offsets, which the host does not have, or NoLoc for a zero one.");
            self.line(format!("func tyOfHost(l {}) Loc {{", ty));
            self.line(format!("\tif l.{} == 0 {{", f[0]));
            self.line("\t\treturn NoLoc");
            self.line("\t}");
            self.line(format!("\treturn Loc{{Pos{{0, l.{}, l.{}}}, Pos{{0, l.{}, l.{}}}}}", f[0], f[1], f[2], f[3]));
            self.line("}");
            self.line("");
            self.line("func tySameLine(a, b Loc) bool { return a.Start.Line == b.Start.Line && a.Start.Col == b.Start.Col }");
            self.line("");
        }
        for (i, d) in x.types().defs.iter().enumerate() {
            let (Some(h), TypeDefKind::Variant(cs)) = (x.hosts.get(i), &d.kind) else { continue };
            let ty = x.name(i);
            if h.is_enum {
                self.line(format!("func tyOrderT{}(v {}) int {{", i, ty));
                self.line("\tswitch v {");
                for k in 0..cs.len() {
                    self.line(format!("\tcase {}:", x.ctor(i, k)));
                    self.line(format!("\t\treturn {}", k));
                }
                self.line("\t}");
                self.line(format!("\treturn {}", cs.len()));
                self.line("}");
                self.line("");
                continue;
            }
            let other = "\tpanic(\"a value of a type that is not in the table\")";
            if let Some(l) = &h.loc {
                self.line(format!("func tyLocT{}(v {}) Loc {{", i, ty));
                self.line("\tswitch n := v.(type) {");
                for k in 0..cs.len() {
                    self.line(format!("\tcase *{}:", x.ctor(i, k)));
                    self.line(format!("\t\treturn tyOfHost(n.{})", l));
                }
                self.line("\t}");
                self.line(other);
                self.line("}");
                self.line("");
            }
            self.line(format!("func tyAtT{0}(l Loc, v {1}) {1} {{", i, ty));
            if let Some(l) = &h.loc {
                self.line("\tswitch n := v.(type) {");
                for k in 0..cs.len() {
                    self.line(format!("\tcase *{}:", x.ctor(i, k)));
                    self.line("\t\tm := *n");
                    self.line(format!("\t\tm.{} = tyToHost(l)", l));
                    self.line("\t\treturn &m");
                }
                self.line("\t}");
                self.line(other);
            } else {
                self.line("\treturn v");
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
    let mut out = crate::backend::host::problems(table, c, &code, "Go", "{ loc }");
    let hosts = hosts(c, g);
    for m in &hosts.modules {
        if m.is_empty() || !m.chars().all(|c| c.is_ascii_alphanumeric() || "._~/-".contains(c)) {
            out.push(format!("`{}` is not the import path of a Go package", m));
        }
    }
    let ident = |s: &str| s != "_" && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !KEYWORDS.contains(&s);
    for (what, n, m) in hosts.names() {
        if !ident(n) {
            out.push(format!("`{}` cannot be the name of a {} in Go", n, what));
        } else if hosts.modules[m] != HERE && !n.starts_with(|c: char| c.is_ascii_uppercase()) {
            out.push(format!("the {} `{}` cannot be used in another package: its name must start with a capital letter", what, n));
        }
    }
    // All of these are names of a package
    let mut seen = std::collections::HashSet::new();
    for (what, n, m) in hosts.names().into_iter().filter(|(what, ..)| *what != "field") {
        if !seen.insert((n, m)) {
            out.push(format!("two types or constructors are called `{}` in Go; give this {} its name there with `as`", n, what));
        }
    }
    out
}
