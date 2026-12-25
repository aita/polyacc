//! Types in Java: how they are written, their definitions, and their S-expressions.

use super::{comment, java_str, Emitter};
use crate::emit::Program;
use crate::ir::code::*;
use std::collections::BTreeSet;

/// How a declared type is represented
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enum,
    /// A sealed interface with a record per constructor in it
    Variant,
    Record,
    /// A record that the runtime defines
    SyntaxError,
}

/// What the parts of the backend read
pub struct Cx<'a> {
    pub p: &'a Program<'a>,
    /// The class that everything is in
    pub class: String,
    /// The types that the host has already
    pub hosts: crate::backend::host::Hosts,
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

    pub fn name(&self, def: usize) -> &'a str {
        &self.p.names.types[def].name
    }

    /// The record of a constructor or the constant of an enum (`Expr.Num`)
    pub fn ctor(&self, def: usize, ctor: usize) -> String {
        match self.hosts.get(def) {
            Some(h) => super::host::ctor(&self.hosts, h, ctor),
            None => format!("{}.{}", self.name(def), self.p.names.types[def].ctors[ctor].name),
        }
    }

    /// The host's type of locations
    pub fn host_loc(&self) -> String {
        let l = self.hosts.loc.as_ref().expect("a location in the table");
        format!("{}.{}", self.hosts.modules[l.module], l.name)
    }

    /// The type of diagnostics, which is there without any too
    pub fn diagnostic(&self) -> &'a str {
        self.p.c.diagnostic_type.map_or("Diagnostic", |t| self.name(t.0 as usize))
    }

    /// The type of the elements of a list, or of what is in an option
    pub fn elem(&self, t: TyId) -> TyId {
        match self.types().get(t) {
            Type::List(x) | Type::Option(x) => *x,
            t => unreachable!("elements of {:?}", t),
        }
    }

    /// Whether Java has both a primitive type and a class for it
    pub fn primitive(&self, t: TyId) -> bool {
        matches!(self.types().get(t), Type::Int | Type::Float | Type::Bool)
    }

    /// The Java type of a value; `boxed`: as a type argument. `q` goes before the types of the class,
    /// inside a type whose own members could hide them
    pub fn written(&self, t: TyId, boxed: bool, q: &str) -> String {
        let arg = |t: &TyId| self.written(*t, true, q);
        let pick = |primitive: &str, class: &str| if boxed { class.to_string() } else { primitive.to_string() };
        match self.types().get(t) {
            Type::Int => pick("long", "Long"),
            Type::Float => pick("double", "Double"),
            Type::Bool => pick("boolean", "Boolean"),
            Type::Str => "String".into(),
            Type::Loc => format!("{}Loc", q),
            Type::Unit => format!("{}Unit", q),
            Type::Named(d) if self.hosts.get(*d).is_some() => self.name(*d).into(),
            Type::Named(d) => format!("{}{}", q, self.name(*d)),
            Type::List(x) => format!("List<{}>", arg(x)),
            Type::Option(x) => format!("Optional<{}>", arg(x)),
            Type::Map(k, v) => format!("{}Map<{}, {}>", q, arg(k), arg(v)),
            Type::Tuple(ts) => format!("{}Tuple{}<{}>", q, ts.len(), ts.iter().map(arg).collect::<Vec<_>>().join(", ")),
        }
    }

    pub fn java(&self, t: TyId) -> String {
        self.written(t, false, "")
    }

    /// As a type argument
    pub fn arg(&self, t: TyId) -> String {
        self.written(t, true, "")
    }

    /// The lengths of the tuples of the spec
    fn tuples(&self) -> BTreeSet<usize> {
        let used = self.types().all.iter().zip(&self.p.facts).filter(|(_, f)| f.used);
        used.filter_map(|(t, _)| if let Type::Tuple(ts) = t { Some(ts.len()) } else { None }).collect()
    }

    /// A Java expression for the S-expression of `v`, which has type `t`: a String, or an Object[] of its parts (see
    /// `tySexpText`). `depth` keeps the parameters of lambdas apart.
    fn sexp(&self, t: TyId, v: &str, depth: usize) -> String {
        let lambda = |t: TyId, p: String| format!("({} {}) -> {}", self.arg(t), p, self.sexp(t, &p, depth + 1));
        let e = format!("e{}", depth);
        match self.types().get(t) {
            Type::Int => format!("Long.toString({})", v),
            Type::Float => format!("tySexpFloat({})", v),
            Type::Bool => format!("String.valueOf({})", v),
            Type::Str => format!("tySexpStr({})", v),
            Type::Unit => "\"()\"".into(),
            Type::Loc => format!("tySexpLoc({})", v),
            Type::Named(d) if self.kind(*d) == Kind::SyntaxError => format!("tySexpSyntaxError({})", v),
            Type::Named(d) if self.kind(*d) == Kind::Enum => format!("tySexpT{}({})", d, v),
            Type::Named(d) => format!("tySexpLater(() -> tySexpT{}({}))", d, v),
            Type::List(x) => format!("tySexpList({}, {})", v, lambda(*x, e)),
            Type::Option(x) => format!("tySexpOpt({}, {})", v, lambda(*x, e)),
            Type::Map(k, x) => format!("tySexpMap({}, {}, {})", v, lambda(*k, format!("k{}", depth)), lambda(*x, e)),
            Type::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().enumerate().map(|(i, t)| self.sexp(*t, &format!("{}.f{}()", v, i), depth + 1)).collect();
                format!("tySexpOf(\"#(\", {}, \")\")", parts.join(", \" \", "))
            }
        }
    }
}

impl Emitter<'_> {
    /// A generic record for each length of a tuple
    pub(super) fn tuple_types(&mut self) {
        for n in self.x.tuples() {
            let params: Vec<String> = (0..n).map(|i| format!("A{}", i)).collect();
            let comps: Vec<String> = (0..n).map(|i| format!("A{} f{}", i, i)).collect();
            self.line(format!("/** An immutable {}-tuple. */", n));
            self.line(format!("public record Tuple{}<{}>({}) {{}}", n, params.join(", "), comps.join(", ")));
            self.line("");
        }
    }

    /// equals and hashCode of a constructor's record that ignore its automatic location
    fn record_equality(&mut self, cls: &str, names: &[String], fields: &[Field]) {
        let types = self.x.types();
        let eqs = names.iter().zip(fields).map(|(n, f)| match types.get(f.ty) {
            Type::Int | Type::Bool => format!(" && {} == o.{}", n, n),
            Type::Float => format!(" && Double.compare({}, o.{}) == 0", n, n),
            _ => format!(" && Objects.equals({}, o.{})", n, n),
        });
        let cond: String = eqs.collect();
        self.line("        /** Equality ignores the automatic location. */");
        self.line("        @Override");
        self.line(format!("        public boolean equals(Object other) {{ return other instanceof {} o{}; }}", cls, cond));
        self.line("");
        self.line("        @Override");
        self.line(format!("        public int hashCode() {{ return Objects.hash({}); }}", if names.is_empty() { format!("{:?}", cls) } else { names.join(", ") }));
    }

    pub(super) fn types(&mut self) {
        let x = self.x;
        let q = format!("{}.", x.class);
        self.line("// ---------------- Types ----------------");
        self.line("");
        if x.p.c.diagnostic_type.is_none() {
            self.line("/** The spec declares no diagnostics: no value has this type (Report.diagnostic is always empty). */");
            self.line(format!("public interface {} {{}}", x.diagnostic()));
            self.line("");
        }
        let components = |names: &[String], fields: &[Field]| -> Vec<String> {
            names.iter().zip(fields).map(|(n, f)| format!("{} {}", x.written(f.ty, false, &q), n)).collect()
        };
        for (i, d) in x.types().defs.iter().enumerate() {
            let (name, names) = (x.name(i), &x.p.names.types[i]);
            let is_diag = x.p.c.diagnostic_type.is_some_and(|t| t.0 as usize == i);
            match (x.kind(i), &d.kind) {
                _ if x.hosts.get(i).is_some() => {}
                (Kind::Enum, _) => {
                    self.line(format!("/** The enum `{}`. */", comment(&d.name)));
                    let consts: Vec<&str> = names.ctors.iter().map(|c| c.name.as_str()).collect();
                    self.line(format!("public enum {} {{ {} }}", name, consts.join(", ")));
                    self.line("");
                }
                (Kind::Variant, TypeDefKind::Variant(cs)) => {
                    let ctors: Vec<String> = (0..cs.len()).map(|k| x.ctor(i, k)).collect();
                    self.line(format!("/** The variant type `{}`. Every constructor is a record with the automatic location `loc` last. */", comment(&d.name)));
                    self.line(format!("public sealed interface {} permits {} {{", name, ctors.join(", ")));
                    self.line("    /** The source range the value was built from. */");
                    self.line(format!("    {}Loc loc();", q));
                    self.line("");
                    self.line("    /** This value with another location (Pact's `at`). */");
                    self.line(format!("    {} withLoc({}Loc loc);", name, q));
                    if is_diag {
                        self.line("");
                        self.line("    /** The index of the declaration in DIAGNOSTICS. */");
                        self.line("    int index();");
                    }
                    for (k, (ct, n)) in cs.iter().zip(&names.ctors).enumerate() {
                        let (cn, params) = (&n.name, components(&n.fields, &ct.fields));
                        let auto = n.auto_loc.iter().map(|l| format!("{}Loc {}", q, l));
                        self.line("");
                        self.line(format!("    /** The constructor `{}`. */", comment(&ct.name)));
                        self.line(format!("    record {}({}) implements {} {{", cn, params.iter().cloned().chain(auto).collect::<Vec<_>>().join(", "), name));
                        if n.auto_loc.is_some() {
                            self.line(format!("        /** With the empty location ({}NO_LOC). */", q));
                            let args: Vec<String> = n.fields.iter().cloned().chain([format!("{}NO_LOC", q)]).collect();
                            self.line(format!("        public {}({}) {{ this({}); }}", cn, params.join(", "), args.join(", ")));
                            self.line("");
                        }
                        // The parameter `loc` stands for the location, automatic or the user's `loc` field
                        let with: Vec<&str> = n.fields.iter().chain(&n.auto_loc).map(|f| f.as_str()).collect();
                        self.line("        @Override");
                        self.line(format!("        public {} withLoc({}Loc loc) {{ return new {}({}); }}", name, q, cn, with.join(", ")));
                        if is_diag {
                            self.line("");
                            self.line("        @Override");
                            self.line(format!("        public int index() {{ return {}; }}", k));
                        }
                        if n.auto_loc.is_some() {
                            self.line("");
                            self.record_equality(cn, &n.fields, &ct.fields);
                        }
                        self.line("    }");
                    }
                    self.line("}");
                    self.line("");
                }
                (Kind::Record, TypeDefKind::Record(fs)) => {
                    self.line(format!("/** The record type `{}`. */", comment(&d.name)));
                    self.line(format!("public record {}({}) {{}}", name, components(&names.record.fields, fs).join(", ")));
                    self.line("");
                }
                _ => {}
            }
        }
    }

    pub(super) fn sexp(&mut self) {
        let x = self.x;
        self.line("// ---------------- S-expressions ----------------");
        self.line("");
        let parts = |name: &str, names: &[String], fields: &[Field], host: bool| {
            let each = names.iter().zip(fields).map(|(n, f)| {
                let v = format!("n.{}()", n);
                let v = if host && *x.types().get(f.ty) == Type::Loc { format!("tyOfHost({})", v) } else { v };
                let s = x.sexp(f.ty, &v, 0);
                f.name.as_ref().map_or(s.clone(), |label| format!("tySexpOf({}, {})", java_str(&format!(":{} ", label)), s))
            });
            std::iter::once(java_str(name)).chain(each).collect::<Vec<_>>().join(", ")
        };
        let defs = || x.types().defs.iter().enumerate().filter(|(i, _)| x.kind(*i) != Kind::SyntaxError);
        for (i, d) in defs() {
            let names = &x.p.names.types[i];
            let host = x.hosts.get(i).is_some();
            match &d.kind {
                TypeDefKind::Variant(cs) => {
                    self.line(format!("static Object tySexpT{}({} v) {{", i, names.name));
                    self.line("    return switch (v) {");
                    for (k, (ct, n)) in cs.iter().zip(&names.ctors).enumerate() {
                        self.line(match x.kind(i) {
                            Kind::Enum => format!("        case {} -> {};", n.name, java_str(&ct.name)),
                            _ => format!("        case {} n -> tySexpNode({});", x.ctor(i, k), parts(&ct.name, &n.fields, &ct.fields, host)),
                        });
                    }
                    if host {
                        self.line("        default -> throw new IllegalStateException(\"a value of a class that is not in the table\");");
                    }
                    self.line("    };");
                }
                TypeDefKind::Record(fs) => {
                    self.line(format!("static Object tySexpT{}({} n) {{", i, names.name));
                    self.line(format!("    return tySexpRecord({});", parts(&d.name, &names.record.fields, fs, host)));
                }
            }
            self.line("}");
            self.line("");
        }
        self.line("/** The S-expression of a value of a generated type, or null. */");
        self.line("static Object tySexpUser(Object v) {");
        for (i, _) in defs() {
            self.line(format!("    if (v instanceof {} x) {{", x.name(i)));
            self.line(format!("        return tySexpT{}(x);", i));
            self.line("    }");
        }
        for n in x.tuples() {
            let ps = vec!["?"; n].join(", ");
            let parts: Vec<String> = (0..n).map(|i| format!("tySexpAny(t.f{}(), false)", i)).collect();
            self.line(format!("    if (v instanceof Tuple{}<{}> t) {{", n, ps));
            self.line(format!("        return tySexpOf(\"#(\", {}, \")\");", parts.join(", \" \", ")));
            self.line("    }");
        }
        self.line("    return null;");
        self.line("}");
        self.line("");
    }
}
