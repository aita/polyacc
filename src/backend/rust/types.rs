//! Types in Rust: how they are written, their definitions, S-expressions and copies.

use super::host::RustHosts;
use super::{rs_str, Emitter};
use crate::emit::names::CtorNames;
use crate::emit::Program;
use crate::grammar::{Grammar, FIRST_TOKEN};
use crate::ir::code::*;

/// How a declared type is represented
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enum,
    /// A handle: a reference to a node, with the constructor and the location
    Variant,
    /// A handle too
    Record,
    /// A record that the runtime defines, held by value
    SyntaxError,
}

/// What the parts of the backend read
pub struct Cx<'a> {
    pub p: &'a Program<'a>,
    /// The type of each token's value
    pub tokens: Vec<TyId>,
    /// The types that the host has already
    pub host: RustHosts,
}

impl<'a> Cx<'a> {
    pub fn new(p: &'a Program<'a>, g: &Grammar, host: RustHosts) -> Cx<'a> {
        let mut types = p.code.types.clone();
        let tokens = g.terminals[FIRST_TOKEN..].iter().map(|t| types.of(&t.ty)).collect();
        assert_eq!(types.all.len(), p.code.types.all.len(), "`facts` has the types of all symbols");
        Cx { p, tokens, host }
    }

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

    pub fn name(&self, def: usize) -> &'a str {
        &self.p.names.types[def].name
    }

    /// `ExprKind` or `DefData`: what a handle refers to. Of the host: the enum with the constructors
    pub fn inner(&self, def: usize) -> &str {
        if self.host.get(def).is_some() {
            return self.host.kind(def).unwrap_or(self.name(def));
        }
        self.p.names.types[def].parts.get(if self.kind(def) == Kind::Variant { "Kind" } else { "Data" }).expect("a handle")
    }

    /// `ExprNode` of a variant
    pub fn node(&self, def: usize) -> &'a str {
        &self.p.names.types[def].parts["Node"]
    }

    /// Whether `inner` refers into the arena, so that it takes the lifetime `'a`
    pub fn has_lifetime(&self, def: usize) -> bool {
        let arena = |f: &Field| self.p.facts[f.ty.index()].arena;
        match &self.types().defs[def].kind {
            TypeDefKind::Variant(cs) => cs.iter().flat_map(|c| &c.fields).any(arena),
            TypeDefKind::Record(fs) => fs.iter().any(arena),
        }
    }

    /// A constructor, of an enum or of what a handle refers to
    pub fn ctor(&self, def: usize, ctor: usize) -> String {
        let of = if self.kind(def) == Kind::Enum { self.name(def) } else { self.inner(def) };
        format!("{}::{}", of, self.p.names.types[def].ctors[ctor].name)
    }

    /// The type, with the lifetime `'a`
    pub fn ty(&self, t: TyId) -> String {
        self.ty_in(t, true)
    }

    /// The type, with the lifetime `'a` or none, for a place where Rust finds it
    pub fn ty_in(&self, t: TyId, a: bool) -> String {
        let (lt, r) = if a { ("'a", "&'a ") } else { ("'_", "&") };
        match self.types().get(t) {
            Type::Int => "i64".into(),
            Type::Float => "f64".into(),
            Type::Bool => "bool".into(),
            Type::Str => format!("{}str", r),
            Type::Loc => "Loc".into(),
            Type::Unit => "()".into(),
            Type::Named(d) if self.kind(*d) == Kind::Enum => self.name(*d).into(),
            Type::Named(d) if self.host.get(*d).is_some() => format!("{}{}", r, self.host_ty(*d, lt)),
            Type::Named(d) => format!("{}<{}>", self.name(*d), lt),
            Type::List(x) => format!("{}[{}]", r, self.ty_in(*x, a)),
            Type::Option(x) => format!("Option<{}>", self.ty_in(*x, a)),
            Type::Map(k, v) => format!("Map<{}, {}, {}>", lt, self.ty_in(*k, a), self.ty_in(*v, a)),
            Type::Tuple(ts) => format!("({},)", ts.iter().map(|t| self.ty_in(*t, a)).collect::<Vec<_>>().join(", ")),
        }
    }

    /// `C`, `C(a, b)` or `C { x: a, y: b }`, with this for each field
    pub fn shape(&self, def: usize, ctor: usize, c: &CtorDef, n: &CtorNames, part: impl Fn(usize) -> String) -> String {
        let parts = (0..c.fields.len()).map(part);
        match self.host.labeled(def, ctor, c.labeled) {
            _ if c.fields.is_empty() => n.name.clone(),
            true => format!("{} {{ {} }}", n.name, n.fields.iter().zip(parts).map(|(f, p)| format!("{}: {}", f, p)).collect::<Vec<_>>().join(", ")),
            false => format!("{}({})", n.name, parts.collect::<Vec<_>>().join(", ")),
        }
    }

    /// The type of the elements of a list, or of what is in an option
    pub fn elem(&self, t: TyId) -> TyId {
        match self.types().get(t) {
            Type::List(x) | Type::Option(x) => *x,
            t => unreachable!("elements of {:?}", t),
        }
    }

    /// The type of the diagnostics, if the spec declares some
    pub fn diagnostic(&self) -> Option<String> {
        self.p.c.diagnostic_type.map(|d| format!("{}<'a>", self.name(d.0 as usize)))
    }
}

impl Emitter<'_> {
    pub(super) fn types(&mut self) {
        let x = self.x;
        self.host_locs();
        for (i, d) in x.types().defs.iter().enumerate() {
            let (name, names) = (x.name(i), &x.p.names.types[i]);
            let ctors = || names.ctors.iter().zip(x.types().ctors(i));
            if x.host.get(i).is_some() {
                self.host_type(i);
                continue;
            }
            match x.kind(i) {
                Kind::Enum => {
                    self.line(format!("/// The enum `{}`.", d.name));
                    // Ord: in the key order of maps (declaration order)
                    self.line("#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]");
                    self.line(format!("pub enum {} {{", name));
                    for (n, _) in ctors() {
                        self.line(format!("    {},", n.name));
                    }
                    self.line("}");
                    self.line("");
                    self.line(format!("ty_arena_plain!({});", name));
                    self.line("");
                }
                Kind::Variant => {
                    let (kind, node) = (x.inner(i), x.node(i));
                    let lt = if x.has_lifetime(i) { "<'a>" } else { "" };
                    let (kind_a, node_a) = (format!("{}{}", kind, lt), format!("{}{}", node, lt));
                    self.line(format!("/// The variant type `{}`: a `Copy` handle to a node.", d.name));
                    self.line("/// Equality ignores locations.");
                    self.line("#[derive(Clone, Copy)]");
                    self.line(format!("pub struct {}<'a>(&'a {});", name, node_a));
                    self.line("");
                    self.line("#[derive(Clone, Copy, Debug)]");
                    self.line(format!("pub struct {} {{", node_a));
                    self.line(format!("    pub kind: {},", kind_a));
                    self.line("    /// Source range the node was built from (not compared, not in `to_sexp`).");
                    self.line("    pub loc: Loc,");
                    self.line("}");
                    self.line("");
                    self.line("#[derive(Clone, Copy, Debug, PartialEq)]");
                    self.line(format!("pub enum {} {{", kind_a));
                    let mut copies = Vec::new();
                    for (k, (n, ct)) in ctors().enumerate() {
                        let shape = |part: &dyn Fn(usize) -> String| x.shape(i, k, ct, n, part);
                        self.line(format!("    {},", shape(& |j| x.ty(ct.fields[j].ty))));
                        // (Bound to `f0`, ...: a field may be called `a`, like the arena)
                        copies.push(format!("{}::{} => {}::{},", kind, shape(&|j| format!("f{}", j)), kind, shape(&|j| format!("f{}.copy_into(a)", j))));
                    }
                    self.line("}");
                    self.line("");
                    self.line(format!("impl<'a> {}<'a> {{", name));
                    self.line(format!("    pub fn new(a: &'a Arena, kind: {}, loc: Loc) -> {}<'a> {{", kind_a, name));
                    self.line(format!("        {}(a.alloc({} {{ kind, loc }}))", name, node));
                    self.line("    }");
                    self.line("}");
                    self.line("");
                    self.family(name, &[format!("let k = match self.0.kind {{ {} }};", copies.join(" ")), format!("{}::new(a, k, self.0.loc)", name)]);
                    self.wrapper_impls(name, &node_a, "kind");
                }
                Kind::Record => {
                    let data = x.inner(i);
                    let data_a = if x.has_lifetime(i) { format!("{}<'a>", data) } else { data.into() };
                    let fns = &names.record.fields;
                    self.line(format!("/// The record type `{}`: a `Copy` handle.", d.name));
                    self.line("#[derive(Clone, Copy)]");
                    self.line(format!("pub struct {}<'a>(&'a {});", name, data_a));
                    self.line("");
                    self.line("#[derive(Clone, Copy, Debug, PartialEq)]");
                    self.line(format!("pub struct {} {{", data_a));
                    for (f, fd) in fns.iter().zip(x.types().fields(i)) {
                        self.line(format!("    pub {}: {},", f, x.ty(fd.ty)));
                    }
                    self.line("}");
                    self.line("");
                    self.line(format!("impl<'a> {}<'a> {{", name));
                    self.line(format!("    pub fn new(a: &'a Arena, data: {}) -> {}<'a> {{", data_a, name));
                    self.line(format!("        {}(a.alloc(data))", name));
                    self.line("    }");
                    self.line("}");
                    self.line("");
                    let os: Vec<String> = fns.iter().map(|f| format!("{}: self.0.{}.copy_into(a)", f, f)).collect();
                    self.family(name, &[format!("{}::new(a, {} {{ {} }})", name, data, os.join(", "))]);
                    self.wrapper_impls(name, &data_a, "");
                }
                Kind::SyntaxError => {}
            }
        }
    }

    /// `Family` and `ArenaValue` for a handle; `copy` makes a deep copy of `self` in the arena `a`.
    fn family(&mut self, name: &str, copy: &[String]) {
        self.line(format!("unsafe impl Family for {}<'static> {{", name));
        self.line(format!("    type At<'a> = {}<'a>;", name));
        self.line(format!("    fn shorten<'s, 'l: 's>(v: {}<'l>) -> {}<'s> {{", name, name));
        self.line("        v");
        self.line("    }");
        self.line("}");
        self.line("");
        self.line(format!("unsafe impl<'a> ArenaValue<'a> for {}<'a> {{", name));
        self.line(format!("    type Static = {}<'static>;", name));
        self.line(format!("    fn copy_into<'b>(self, a: &'b Arena) -> {}<'b> {{", name));
        for l in copy {
            self.line(format!("        {}", l));
        }
        self.line("    }");
        self.line("}");
        self.line("");
    }

    /// Deref, PartialEq and Debug for a handle.
    fn wrapper_impls(&mut self, name: &str, target: &str, eq_field: &str) {
        self.line(format!("impl<'a> std::ops::Deref for {}<'a> {{", name));
        self.line(format!("    type Target = {};", target));
        self.line(format!("    fn deref(&self) -> &{} {{", target));
        self.line("        self.0");
        self.line("    }");
        self.line("}");
        self.line("");
        let acc = if eq_field.is_empty() { "*self.0".to_string() } else { format!("self.0.{}", eq_field) };
        let acc2 = if eq_field.is_empty() { "*other.0".to_string() } else { format!("other.0.{}", eq_field) };
        self.line(format!("impl PartialEq for {}<'_> {{", name));
        self.line("    fn eq(&self, other: &Self) -> bool {");
        self.line(format!("        std::ptr::eq(self.0, other.0) || {} == {}", acc, acc2));
        self.line("    }");
        self.line("}");
        self.line("");
        self.line(format!("impl fmt::Debug for {}<'_> {{", name));
        self.line("    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {");
        self.line("        self.0.fmt(f)");
        self.line("    }");
        self.line("}");
        self.line("");
    }


    pub(super) fn sexp(&mut self) {
        let x = self.x;
        (0..x.types().defs.len()).filter(|i| x.host.get(*i).is_some()).for_each(|i| self.host_sexp(i));
        let mut out = String::new();
        let mut line = |s: String| {
            out.push_str(&s);
            out.push('\n');
        };
        // The statements that write a constructor or record: `at(j)` is field j
        let write = |indent: &str, open: &str, name: &str, close: &str, fields: &[Field], at: &dyn Fn(usize) -> String| -> Vec<String> {
            let mut out = Vec::new();
            for (j, f) in fields.iter().enumerate() {
                let label = f.name.as_ref().map_or(String::new(), |n| format!(":{} ", n));
                let before = if j == 0 { format!("{}{} {}", open, name, label) } else { format!(" {}", label) };
                out.push(format!("{}out.push_str({});", indent, rs_str(&before)));
                out.push(format!("{}{}.sexp(out);", indent, at(j)));
            }
            let end = match (fields.is_empty(), open) {
                (true, "(") => name.to_string(),
                (true, _) => format!("{}{}{}", open, name, close),
                (false, _) => close.to_string(),
            };
            out.push(format!("{}out.push_str({});", indent, rs_str(&end)));
            out
        };
        for (i, d) in x.types().defs.iter().enumerate().filter(|(i, _)| x.host.get(*i).is_none()) {
            let (name, names) = (x.name(i), &x.p.names.types[i]);
            let ctors = || names.ctors.iter().zip(x.types().ctors(i));
            match x.kind(i) {
                Kind::Enum => {
                    line(format!("impl ToSexp for {} {{", name));
                    line("    fn sexp(&self, out: &mut String) {".into());
                    line("        out.push_str(match self {".into());
                    for (n, ct) in ctors() {
                        line(format!("            {}::{} => {},", name, n.name, rs_str(&ct.name)));
                    }
                    line("        })".into());
                    line("    }".into());
                    line("}".into());
                }
                Kind::Variant => {
                    line(format!("impl ToSexp for {}<'_> {{", name));
                    line("    fn sexp(&self, out: &mut String) {".into());
                    line("        match &self.kind {".into());
                    for (k, (n, ct)) in ctors().enumerate() {
                        let pat = x.shape(i, k, ct, n, |j| format!("ty_f{}", j));
                        line(format!("            {}::{} => {{", x.inner(i), pat));
                        write("                ", "(", &ct.name, ")", &ct.fields, &|j| format!("ty_f{}", j)).into_iter().for_each(&mut line);
                        line("            }".into());
                    }
                    line("        }".into());
                    line("    }".into());
                    line("}".into());
                }
                Kind::Record => {
                    line(format!("impl ToSexp for {}<'_> {{", name));
                    line("    fn sexp(&self, out: &mut String) {".into());
                    write("        ", "{", &d.name, "}", x.types().fields(i), &|j| format!("self.{}", names.record.fields[j])).into_iter().for_each(&mut line);
                    line("    }".into());
                    line("}".into());
                }
                Kind::SyntaxError => continue,
            }
            line(String::new());
        }
        self.out.push_str(&out);
    }
}
