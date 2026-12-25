//! Types in C++: how they are written, their definitions, S-expressions and copies.

use super::host::CppHosts;
use super::{cpp_lit, ident, namespace, runtime_names, Emitter, KEYWORDS};
use crate::elab::types::{Ty, TypeId, TypeKind};
use crate::elab::Checked;
use crate::emit::Program;
use crate::grammar::{Grammar, FIRST_TOKEN};
use crate::ir::code::*;
use std::collections::HashSet;

/// Records directly held by value in a type (through options and tuples).
fn by_value_records(c: &Checked, t: &Ty, out: &mut Vec<TypeId>) {
    match t {
        Ty::Named(id) if matches!(c.types.decls[id.0 as usize].kind, TypeKind::Record(_)) && *id != c.syntax_error_type => out.push(*id),
        Ty::Option(x) => by_value_records(c, x, out),
        Ty::Tuple(ts) => ts.iter().for_each(|t| by_value_records(c, t, out)),
        _ => {}
    }
}

/// The records in an order where each comes after those it holds by value, or the name of a record
/// in a cycle.
pub fn record_order(c: &Checked) -> Result<Vec<TypeId>, String> {
    let n = c.types.decls.len();
    // 0: not visited, 1: in progress, 2: done
    let mut state = vec![0u8; n];
    let mut out = Vec::new();
    fn visit(c: &Checked, id: TypeId, state: &mut [u8], out: &mut Vec<TypeId>) -> Result<(), String> {
        let i = id.0 as usize;
        match state[i] {
            2 => return Ok(()),
            1 => return Err(c.types.decls[i].name.clone()),
            _ => {}
        }
        state[i] = 1;
        let mut deps = Vec::new();
        if let TypeKind::Record(fs) = &c.types.decls[i].kind {
            for f in fs {
                by_value_records(c, &f.ty, &mut deps);
            }
        }
        for d in deps {
            visit(c, d, state, out)?;
        }
        state[i] = 2;
        out.push(id);
        Ok(())
    }
    for (i, d) in c.types.decls.iter().enumerate() {
        let id = TypeId(i as u32);
        if matches!(d.kind, TypeKind::Record(_)) && id != c.syntax_error_type {
            visit(c, id, &mut state, &mut out)?;
        }
    }
    Ok(out)
}


/// How a declared type is represented
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enum,
    /// A handle: a pointer to a node
    Variant,
    /// A struct, held by value
    Record,
    /// A record that the runtime defines
    SyntaxError,
}

/// What the parts of the backend read
pub struct Cx<'a> {
    pub p: &'a Program<'a>,
    /// The namespace
    pub ns: String,
    /// The type of each token's value
    pub tokens: Vec<TyId>,
    /// Names of the module that a variable must not hide: they are used unqualified
    module: HashSet<String>,
    /// By definition: the host can make a value of this enum, which may be none of the constructors
    open: Vec<bool>,
    /// The types that the host has already
    pub host: CppHosts,
}

impl<'a> Cx<'a> {
    pub fn new(p: &'a Program<'a>, g: &Grammar, host: CppHosts) -> Cx<'a> {
        let mut types = p.code.types.clone();
        let tokens = g.terminals[FIRST_TOKEN..].iter().map(|t| types.of(&t.ty)).collect();
        assert_eq!(types.all.len(), p.code.types.all.len(), "`facts` has the types of all symbols");
        let mut open = vec![false; types.defs.len()];
        for (k, t) in types.all.iter().enumerate() {
            if let Type::Named(d) = t {
                open[*d] = types.is_enum(TyId(k as u32)) && p.facts[k].public;
            }
        }
        let n = &p.names;
        let mut module = runtime_names(p.c);
        module.extend(n.types.iter().map(|t| &t.name).chain(&n.terminals).chain(n.feature.iter().map(|f| &f.ty)).chain([&n.features, &n.levels]).cloned());
        Cx { p, ns: namespace(p.c), tokens, module, open, host }
    }

    pub fn types(&self) -> &'a Types {
        &self.p.code.types
    }

    pub fn is_open(&self, def: usize) -> bool {
        self.open[def]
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

    /// The class, struct or enum of a declared type
    pub fn name(&self, def: usize) -> &'a str {
        &self.p.names.types[def].name
    }

    /// An enumerator, or the struct of a constructor
    pub fn ctor(&self, def: usize, ctor: usize) -> String {
        if self.host.get(def).is_some_and(|h| !h.is_enum) {
            return self.p.names.types[def].ctors[ctor].name.clone();
        }
        format!("{}::{}", self.name(def), self.p.names.types[def].ctors[ctor].name)
    }

    /// The type of the elements of a list, or of what is in an option
    pub fn elem(&self, t: TyId) -> TyId {
        match self.types().get(t) {
            Type::List(x) | Type::Option(x) => *x,
            t => unreachable!("elements of {:?}", t),
        }
    }

    /// The C++ type of a value; with `q`, names of the namespace are qualified (for class scopes,
    /// where a constructor's struct may hide them)
    fn ct_q(&self, t: TyId, q: bool) -> String {
        let p = if q { format!("::{}::", self.ns) } else { String::new() };
        match self.types().get(t) {
            Type::Int => "int64_t".into(),
            Type::Float => "double".into(),
            Type::Bool => "bool".into(),
            Type::Str => "std::string_view".into(),
            Type::Loc => format!("{}Loc", p),
            Type::Unit => format!("{}Unit", p),
            Type::Named(d) if self.host.get(*d).is_some() => {
                if self.kind(*d) == Kind::Variant { format!("const {}*", self.name(*d)) } else { self.name(*d).into() }
            }
            Type::Named(d) => format!("{}{}", p, self.name(*d)),
            Type::List(x) => format!("{}List<{}>", p, self.ct_q(*x, q)),
            Type::Option(x) => format!("std::optional<{}>", self.ct_q(*x, q)),
            Type::Map(k, v) => format!("{}Map<{}, {}>", p, self.ct_q(*k, q), self.ct_q(*v, q)),
            Type::Tuple(ts) => format!("std::tuple<{}>", ts.iter().map(|t| self.ct_q(*t, q)).collect::<Vec<_>>().join(", ")),
        }
    }

    pub fn ct(&self, t: TyId) -> String {
        self.ct_q(t, false)
    }

    /// Whether values of the type are passed by value, rather than by const reference
    pub fn scalar(&self, t: TyId) -> bool {
        self.p.facts[t.index()].scalar || matches!(self.types().get(t), Type::Named(d) if self.host.get(*d).is_some() && self.kind(*d) == Kind::Variant)
    }

    pub fn param(&self, t: TyId, name: &str) -> String {
        if self.scalar(t) { format!("{} {}", self.ct(t), name) } else { format!("const {}& {}", self.ct(t), name) }
    }

    /// The type of the diagnostics of the reports (`Unit` without `diagnostic` declarations)
    pub fn diagnostic(&self) -> &'a str {
        self.p.c.diagnostic_type.map_or("Unit", |t| self.name(t.0 as usize))
    }

    /// The type of a definition
    pub fn def(&self, def: usize) -> TyId {
        TyId(self.types().all.iter().position(|t| *t == Type::Named(def)).expect("`facts` has all definitions") as u32)
    }

    /// Whether a variable of an action cannot have this name
    pub fn is_taken(&self, s: &str) -> bool {
        KEYWORDS.contains(&s) || self.ns.split("::").any(|n| n == s) || s.starts_with(|c: char| c.is_ascii_uppercase()) && self.module.contains(s)
    }

    /// The name in the spec as a legal one, which is none of the runtime's
    pub fn legal(&self, s: &str) -> String {
        let s = ident(s);
        // (`level_` and `next_`: variables of the functions)
        if s.to_ascii_lowercase().starts_with("ty") || s.contains("__") || ["_", "level_", "next_"].iter().any(|p| s.starts_with(p)) {
            format!("u_{}", s.trim_start_matches('_'))
        } else {
            s
        }
    }

    /// `{}` after the declaration of a scalar member
    fn zero(&self, t: TyId) -> &'static str {
        if self.scalar(t) { "{}" } else { "" }
    }
}

impl Emitter<'_> {
    pub(super) fn types(&mut self) {
        let x = self.x;
        let (defs, ns) = (&x.types().defs, &x.ns);
        let ctors = |i: usize| x.p.names.types[i].ctors.iter().zip(x.types().ctors(i));
        let mine = |i: &usize| x.host.get(*i).is_none();
        self.host_types();
        // Forward declarations and enums
        for (i, d) in defs.iter().enumerate().filter(|(i, _)| mine(i)) {
            match x.kind(i) {
                Kind::Variant => self.hl(format!("class {};", x.name(i))),
                Kind::Record => self.hl(format!("struct {};", x.name(i))),
                Kind::Enum => {
                    self.hl(format!("/// The enum `{}`.", d.name));
                    self.hl(format!("enum class {} {{ {} }};", x.name(i), ctors(i).map(|(n, _)| &n.name[..]).collect::<Vec<_>>().join(", ")));
                }
                Kind::SyntaxError => {}
            }
        }
        self.hl("");
        // Variant handles
        for (i, d) in defs.iter().enumerate().filter(|(i, _)| mine(i) && x.kind(*i) == Kind::Variant) {
            let tn = x.name(i);
            self.hl(format!("/// The variant type `{}`: a pointer to an immutable node in an arena, holding one of the", d.name));
            self.hl("/// constructors' structs (`kind()`) and the source range it was built from (`loc()`; the");
            self.hl("/// constructor's `loc` field if it has one). Test it with `is<C>()`, `get_if<C>()`, `as<C>()` or");
            self.hl("/// `std::visit(f, v.kind())`. Copies are free; a default-constructed value is empty (a placeholder).");
            self.hl(format!("class {} {{", tn));
            self.hl("public:");
            for (n, c) in ctors(i) {
                self.hl(format!("    struct {}; // {}", n.name, c.name));
            }
            self.hl(format!("    using Kind = std::variant<{}>;", ctors(i).map(|(n, _)| &n.name[..]).collect::<Vec<_>>().join(", ")));
            self.hl("");
            self.hl(format!("    {}() = default;", tn));
            for (n, c) in ctors(i) {
                if c.own_loc.is_some() {
                    self.hl(format!("    /// `{}` (located at its `loc` field).", c.name));
                    self.hl(format!("    {}(::{}::Arena& a, {} c);", tn, ns, n.name));
                } else {
                    self.hl(format!("    {}(::{}::Arena& a, {} c, ::{}::Loc loc = ::{}::NO_LOC);", tn, ns, n.name, ns, ns));
                }
            }
            self.hl("");
            self.hl("    /// The constructor's struct.");
            self.hl("    const Kind& kind() const;");
            self.hl("    /// The constructor's index, in declaration order.");
            self.hl("    size_t index() const;");
            self.hl(format!("    ::{}::Loc loc() const;", ns));
            self.hl("    /// A copy (in a) with the location replaced.");
            self.hl(format!("    {} with_loc(::{}::Arena& a, ::{}::Loc loc) const;", tn, ns, ns));
            self.hl("    template <class C>");
            self.hl("    bool is() const;");
            self.hl("    template <class C>");
            self.hl("    const C* get_if() const;");
            self.hl("    /// The constructor's struct (only if `is<C>()`).");
            self.hl("    template <class C>");
            self.hl("    const C& as() const;");
            self.hl("    /// Whether it holds a node.");
            self.hl("    explicit operator bool() const { return node_ != nullptr; }");
            self.hl("    /// Internal: see `ty_in`.");
            self.hl("    bool ty_in_arena(const Arena& a) const { return !node_ || a.contains(node_); }");
            self.hl("");
            self.hl("private:");
            self.hl("    struct TyNode;");
            self.hl("    const TyNode* node_ = nullptr;");
            self.hl("};");
            self.hl("");
        }
        // Records
        for i in record_order(self.c).unwrap_or_default().iter().map(|id| id.0 as usize).filter(mine) {
            self.hl(format!("/// The record type `{}`.", defs[i].name));
            self.hl(format!("struct {} {{", x.name(i)));
            for (f, fd) in x.p.names.types[i].record.fields.iter().zip(x.types().fields(i)) {
                self.hl(format!("    {} {}{};", x.ct_q(fd.ty, true), f, x.zero(fd.ty)));
            }
            self.hl("};");
            self.hl("");
        }
        // Constructors' structs and nodes
        for i in (0..defs.len()).filter(|i| mine(i) && x.kind(*i) == Kind::Variant) {
            let tn = x.name(i);
            for (n, c) in ctors(i) {
                if c.fields.is_empty() {
                    self.hl(format!("struct {}::{} {{}};", tn, n.name));
                    continue;
                }
                self.hl(format!("struct {}::{} {{", tn, n.name));
                for (f, fd) in n.fields.iter().zip(&c.fields) {
                    self.hl(format!("    {} {}{};", x.ct_q(fd.ty, true), f, x.zero(fd.ty)));
                }
                self.hl("};");
            }
            self.hl(format!("struct {}::TyNode {{", tn));
            self.hl("    Kind kind;");
            self.hl(format!("    ::{}::Loc loc;", ns));
            self.hl("};");
            for (n, c) in ctors(i) {
                let cn = &n.name;
                match c.own_loc {
                    Some(j) => {
                        let f = &n.fields[j];
                        self.hl(format!("inline {}::{}(::{}::Arena& a, {} c) {{", tn, tn, ns, cn));
                        self.hl(format!("    ::{}::Loc l = c.{};", ns, f));
                        self.hl("    node_ = a.make<TyNode>(Kind(c), l);");
                        self.hl("}");
                    }
                    None => {
                        self.hl(format!("inline {}::{}(::{}::Arena& a, {} c, ::{}::Loc loc) : node_(a.make<TyNode>(Kind(c), loc)) {{}}", tn, tn, ns, cn, ns));
                    }
                }
            }
            self.hl(format!("inline const {}::Kind& {}::kind() const {{ return node_->kind; }}", tn, tn));
            self.hl(format!("inline size_t {}::index() const {{ return node_->kind.index(); }}", tn));
            self.hl(format!("inline ::{}::Loc {}::loc() const {{ return node_->loc; }}", ns, tn));
            self.hl("template <class C>");
            self.hl(format!("bool {}::is() const {{ return std::holds_alternative<C>(node_->kind); }}", tn));
            self.hl("template <class C>");
            self.hl(format!("const C* {}::get_if() const {{ return std::get_if<C>(&node_->kind); }}", tn));
            self.hl("template <class C>");
            self.hl(format!("const C& {}::as() const {{ return *std::get_if<C>(&node_->kind); }}", tn));
            self.hl(format!("inline {} {}::with_loc(::{}::Arena& a, ::{}::Loc loc) const {{", tn, tn, ns, ns));
            self.hl(format!("    {} r;", tn));
            // A constructor's own `loc: loc` field is its location: replaced too
            let own: Vec<(&str, &str)> = ctors(i).filter_map(|(n, c)| c.own_loc.map(|j| (&n.name[..], &n.fields[j][..]))).collect();
            if own.is_empty() {
                self.hl("    r.node_ = a.make<TyNode>(node_->kind, loc);");
            } else {
                self.hl("    Kind ty_k = node_->kind;");
                for (n, f) in own {
                    self.hl(format!("    if (auto* ty_c = std::get_if<{}>(&ty_k)) ty_c->{} = loc;", n, f));
                }
                self.hl("    r.node_ = a.make<TyNode>(ty_k, loc);");
            }
            self.hl("    return r;");
            self.hl("}");
            self.hl("");
        }
        // S-expressions of named types
        self.hl("// Canonical S-expressions of the spec's types (see `to_sexp`), copies and `ty_in`.");
        let mut records_in = Vec::new();
        for i in (0..defs.len()).filter(|i| mine(i) && x.kind(*i) != Kind::SyntaxError) {
            let v = x.param(x.def(i), "v");
            self.hl(format!("void ty_sexp(std::string& o, {});", v));
            self.hl(format!("{} ty_copy(Arena& a, {});", x.name(i), v));
            // (The template for enums serves the types without a payload)
            match x.kind(i) {
                Kind::Variant => self.hl(format!("inline bool ty_in(const Arena& a, {}) {{ return v.ty_in_arena(a); }}", v)),
                Kind::Record => {
                    let parts: Vec<String> = x.p.names.types[i].record.fields.iter().map(|f| format!("ty_in(a, v.{})", f)).collect();
                    let (all, unused) = if parts.is_empty() { ("true".to_string(), "(void)a, (void)v; ") } else { (parts.join(" && "), "") };
                    records_in.push(format!("inline bool ty_in(const Arena& a, {}) {{ {}return {}; }}", v, unused, all));
                    self.hl(format!("bool ty_in(const Arena& a, {});", v));
                }
                _ => {}
            }
        }
        records_in.iter().for_each(|l| self.hl(l));
        self.hl("");
    }

    // ---------------- S-expressions ----------------

    pub(super) fn sexp(&mut self) {
        let x = self.x;
        let ctors = |i: usize| x.p.names.types[i].ctors.iter().zip(x.types().ctors(i)).enumerate();
        for (i, d) in x.types().defs.iter().enumerate().filter(|(i, _)| x.host.get(*i).is_none() && x.kind(*i) != Kind::SyntaxError) {
            let (tn, param, names) = (x.name(i), x.param(x.def(i), "v"), &x.p.names.types[i]);
            self.line(format!("void ty_sexp(std::string& o, {}) {{", param));
            match &d.kind {
                TypeDefKind::Variant(_) if d.is_enum => {
                    self.line("    switch (v) {");
                    for (_, (n, c)) in ctors(i) {
                        self.line(format!("    case {}::{}: o += {}; return;", tn, n.name, cpp_lit(&c.name)));
                    }
                    self.line("    }");
                }
                TypeDefKind::Variant(_) => {
                    self.line("    switch (v.index()) {");
                    for (k, (n, ct)) in ctors(i) {
                        if ct.fields.is_empty() {
                            self.line(format!("    case {}: o += {}; return;", k, cpp_lit(&ct.name)));
                            continue;
                        }
                        self.line(format!("    case {}: {{", k));
                        self.line(format!("        const auto& c = std::get<{}>(v.kind());", k));
                        self.line(format!("        o += {};", cpp_lit(&format!("({}", ct.name))));
                        for (f, fd) in n.fields.iter().zip(&ct.fields) {
                            let label = fd.name.as_ref().map_or(" ".into(), |n| format!(" :{} ", n));
                            self.line(format!("        o += {};", cpp_lit(&label)));
                            self.line(format!("        ty_sexp(o, c.{});", f));
                        }
                        self.line("        o += ')';");
                        self.line("        return;");
                        self.line("    }");
                    }
                    self.line("    }");
                }
                TypeDefKind::Record(fs) => {
                    self.line(format!("    o += {};", cpp_lit(&format!("{{{}", d.name))));
                    for (f, fd) in names.record.fields.iter().zip(fs) {
                        self.line(format!("    o += {};", cpp_lit(&format!(" :{} ", fd.name.as_deref().expect("a name")))));
                        self.line(format!("    ty_sexp(o, v.{});", f));
                    }
                    self.line("    o += '}';");
                }
            }
            self.line("}");
            self.line("");
            // The deep copy into another arena (to_owned)
            self.line(format!("{} ty_copy(Arena& a, {}) {{", tn, param));
            match &d.kind {
                TypeDefKind::Variant(_) if d.is_enum => self.line("    (void)a;\n    return v;"),
                TypeDefKind::Variant(_) => {
                    self.line("    if (!v) return v;");
                    self.line("    switch (v.index()) {");
                    for (k, (n, ct)) in ctors(i) {
                        let parts: Vec<String> = n.fields.iter().map(|f| format!("ty_copy(a, c.{})", f)).collect();
                        self.line(format!("    case {}: {{", k));
                        if !ct.fields.is_empty() {
                            self.line(format!("        const auto& c = std::get<{}>(v.kind());", k));
                        }
                        if ct.own_loc.is_some() {
                            self.line(format!("        return {}(a, {}::{}{{{}}});", tn, tn, n.name, parts.join(", ")));
                        } else {
                            self.line(format!("        return {}(a, {}::{}{{{}}}, v.loc());", tn, tn, n.name, parts.join(", ")));
                        }
                        self.line("    }");
                    }
                    self.line("    }");
                    self.line("    return v;");
                }
                TypeDefKind::Record(_) => {
                    let parts: Vec<String> = names.record.fields.iter().map(|f| format!("ty_copy(a, v.{})", f)).collect();
                    if parts.is_empty() {
                        self.line("    (void)a;");
                    }
                    self.line(format!("    return {}{{{}}};", tn, parts.join(", ")));
                }
            }
            self.line("}");
            self.line("");
        }
    }
}
