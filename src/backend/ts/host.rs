//! The types that a module of the user's has already (`--types`, `crate::backend::host`).
//!
//! Its values are object literals, whose type `tsc` checks. A location is changed to the host's there, and back where
//! one is read.

use super::{style::TsStyle, ts_str, Emitter, KEYWORDS};
use crate::backend::host::Hosts;
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::grammar::Grammar;

pub fn hosts(c: &Checked) -> Hosts {
    c.output.types.as_ref().map(|t| Hosts::new(t, c, &TsStyle)).unwrap_or_default()
}

/// The module in the generated code
fn alias(module: usize) -> String {
    if module == 0 { "$ast".into() } else { format!("$ast{}", module + 1) }
}

/// The names of constructors are types here, taken from the union; the strings are in `Host`
pub fn apply(hosts: &Hosts, names: &mut Names) {
    let ty = |m: usize, n: &str| format!("{}.{}", alias(m), n);
    hosts.apply(names, ty, |h, n| format!("Extract<{}, {{ readonly {}: {} }}>", ty(h.module, &h.name), h.tag, ts_str(n)));
}

impl Emitter<'_> {
    pub(super) fn host_imports(&mut self) {
        let hosts = &self.x.hosts;
        for (k, m) in hosts.modules.iter().enumerate() {
            self.line(format!("import type * as {} from {};", alias(k), ts_str(m)));
        }
        if !hosts.modules.is_empty() {
            self.line("");
        }
    }

    pub(super) fn host_locations(&mut self) {
        let Some(l) = &self.x.hosts.loc else { return };
        let (ty, f) = (format!("{}.{}", alias(l.module), l.name), &l.fields);
        self.line(format!("function $toHost(l: Loc): {} {{", ty));
        self.line(format!("  return {{ {}: l.start.line, {}: l.start.col, {}: l.end.line, {}: l.end.col }};", f[0], f[1], f[2], f[3]));
        self.line("}");
        self.line("");
        self.line("/** The host's locations have no offset: it is 0. */");
        self.line(format!("function $ofHost(l: {}): Loc {{", ty));
        self.line(format!("  return new Loc(new Pos(0, l.{}, l.{}), new Pos(0, l.{}, l.{}));", f[0], f[1], f[2], f[3]));
        self.line("}");
        self.line("");
        self.line("function $sameLine(a: Loc, b: Loc): boolean {");
        self.line("  return a.start.line === b.start.line && a.start.col === b.start.col;");
        self.line("}");
        self.line("");
    }
}

/// What this backend cannot do with the table
pub fn problems(c: &Checked, g: &Grammar) -> Vec<String> {
    let Some(table) = &c.output.types else { return vec![] };
    let code = crate::lower::lower(c, g, false);
    let mut out = crate::backend::host::problems(table, c, &code, "TypeScript", "by kind at loc");
    let ident = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || "_$".contains(c)) && s.chars().all(|c| c.is_ascii_alphanumeric() || "_$".contains(c));
    let hosts = hosts(c);
    let tags = hosts.types.iter().flatten().filter(|h| !h.ctors.is_empty() && !h.is_enum).map(|h| ("field", h.tag.as_str(), h.module));
    // (Constructors are strings. A type can be in a namespace, and `{ __proto__: x }` sets the prototype)
    for (what, n, _) in hosts.names().into_iter().filter(|(what, ..)| *what != "constructor").chain(tags) {
        let ok = if what == "type" { n.split('.').all(|n| ident(n) && !KEYWORDS.contains(&n)) } else { ident(n) && n != "__proto__" };
        if !ok {
            out.push(format!("`{}` cannot be the name of a {} in TypeScript", n, what));
        }
    }
    for h in hosts.types.iter().flatten().filter(|h| !h.is_enum) {
        for (n, fields) in &h.ctors {
            if let Some(f) = fields.iter().chain(&h.loc).find(|f| **f == h.tag) {
                out.push(format!("`{}` has the field `{}` twice: it is also the one with the name of the constructor", n, f));
            }
        }
    }
    out
}
