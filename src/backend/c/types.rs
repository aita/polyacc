//! Types in C: how they are written, their definitions, and the helpers for each: constructors,
//! list and map operations, S-expressions, copies.

use super::host::{access, CHosts};
use super::style::CStyle;
use super::{c_ident, c_str, decl, ptr, snake_case, Emitter};
use crate::emit::Program;
use crate::ir::code::*;
use std::collections::BTreeSet;

/// How a declared type is represented
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enum,
    /// A pointer to a struct with a tag and a union
    Variant,
    /// A pointer to a struct
    Record,
    /// A record that the runtime defines
    SyntaxError,
}

/// What the parts of the backend read
pub struct Cx<'a> {
    pub p: &'a Program<'a>,
    pub s: &'a CStyle,
    /// The lists, options, tuples and maps that are used, in an order where by-value members come first
    pub composites: Vec<TyId>,
    /// By definition: the host can make a value of this enum, which may be none of the constructors
    open: Vec<bool>,
    /// The types that the host has already
    pub host: CHosts,
}

impl<'a> Cx<'a> {
    pub fn new(p: &'a Program<'a>, s: &'a CStyle, host: CHosts) -> Cx<'a> {
        let types = &p.code.types;
        let ids = (0..types.all.len()).map(|k| TyId(k as u32));
        let mut open = vec![false; types.defs.len()];
        for t in ids.clone() {
            if let Type::Named(d) = types.get(t) {
                open[*d] = types.is_enum(t) && p.facts[t.index()].public;
            }
        }
        let mut x = Cx { p, s, composites: vec![], open, host };
        // `map_get` gives an option of the map's value
        let gets: Vec<Type> = ids.clone().filter(|t| p.facts[t.index()].used).filter_map(|t| match types.get(t) {
            Type::Map(_, v) => Some(Type::Option(*v)),
            _ => None,
        }).collect();
        x.composites = ids
            .filter(|t| match types.get(*t) {
                Type::Option(v) if x.nilable(*v) => false,
                // `concat` and `SyntaxError.expected` have it
                Type::List(e) if *types.get(*e) == Type::Str => true,
                t @ Type::Option(_) if gets.contains(t) => true,
                Type::List(_) | Type::Option(_) | Type::Tuple(_) | Type::Map(..) => p.facts[t.index()].used,
                _ => false,
            })
            .collect();
        x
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

    /// The C type of a declared type: the struct, or the enum
    pub fn name(&self, def: usize) -> &'a str {
        &self.p.names.types[def].name
    }

    /// Whether values of this type are pointers (options of them use NULL for None)
    pub fn nilable(&self, t: TyId) -> bool {
        matches!(self.types().get(t), Type::Named(d) if self.kind(*d) != Kind::Enum)
    }

    /// The type of the elements of a list, or of what is in an option
    pub fn elem(&self, t: TyId) -> TyId {
        match self.types().get(t) {
            Type::List(x) | Type::Option(x) => *x,
            t => unreachable!("elements of {:?}", t),
        }
    }

    /// Mangled name of a type, used in composite type names and helper functions
    pub fn mangle(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::Int => "int".into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Str => "str".into(),
            Type::Loc => "loc".into(),
            Type::Unit => "unit".into(),
            Type::Named(d) => c_ident(&snake_case(&self.types().defs[*d].name)),
            Type::List(x) => format!("list_{}", self.mangle(*x)),
            Type::Option(x) => format!("opt_{}", self.mangle(*x)),
            Type::Map(k, v) => format!("map_{}_{}", self.mangle(*k), self.mangle(*v)),
            Type::Tuple(ts) => format!("tup{}_{}", ts.len(), ts.iter().map(|t| self.mangle(*t)).collect::<Vec<_>>().join("_")),
        }
    }

    /// The C type of a value
    pub fn ct(&self, t: TyId) -> String {
        let camel = &self.s.camel;
        match self.types().get(t) {
            Type::Int => "int64_t".into(),
            Type::Float => "double".into(),
            Type::Bool => "bool".into(),
            Type::Str => format!("{}str", self.s.lower),
            Type::Loc => format!("{}Loc", camel),
            Type::Unit => "char".into(),
            Type::Named(d) if self.kind(*d) == Kind::Enum => self.name(*d).into(),
            Type::Named(d) => format!("{} *", self.name(*d)),
            Type::Option(x) if self.nilable(*x) => self.ct(*x),
            Type::List(x) => format!("{}List_{}", camel, self.mangle(*x)),
            Type::Option(x) => format!("{}Opt_{}", camel, self.mangle(*x)),
            Type::Tuple(_) => format!("{}Tup{}", camel, &self.mangle(t)[3..]),
            // Every map has the runtime's type
            Type::Map(..) => format!("{}Map *", camel),
        }
    }

    /// The function that makes a record
    pub fn new_fn(&self, def: usize) -> String {
        match self.kind(def) {
            Kind::SyntaxError => "ty_new_syntax_error".into(),
            _ => self.p.names.types[def].parts["new"].clone(),
        }
    }

    fn sexp_fn(&self, def: usize) -> String {
        match self.kind(def) {
            Kind::SyntaxError => format!("{}sexp_syntax_error", self.s.lower),
            _ => self.p.names.types[def].parts["sexp"].clone(),
        }
    }

    /// Whether values of the type refer to memory, so that a copy for another arena is not the value
    fn copied(&self, t: TyId) -> bool {
        self.p.facts[t.index()].arena
    }

    /// A copy of the value `acc`
    fn cp(&self, t: TyId, acc: &str) -> String {
        match self.types().get(t) {
            _ if !self.copied(t) => acc.to_string(),
            Type::Str => format!("ty_copy_str(a, {})", acc),
            // (A pointer or NULL)
            Type::Option(x) if self.nilable(*x) => self.cp(*x, acc),
            _ => format!("ty_cp_{}(a, {})", self.mangle(t), acc),
        }
    }

    /// The C call that adds the S-expression of `acc` (of type `t`) to the buffer `b`
    pub fn sx(&self, t: TyId, acc: &str) -> String {
        match self.types().get(t) {
            Type::Int => format!("ty_sexp_int(b, {})", acc),
            Type::Float => format!("ty_sexp_float(b, {})", acc),
            Type::Bool => format!("ty_sexp_bool(b, {})", acc),
            Type::Str => format!("ty_sexp_str(b, {})", acc),
            Type::Unit => format!("ty_sexp_unit(b, {})", acc),
            Type::Loc => format!("ty_sexp_loc(b, {})", acc),
            Type::Named(d) if self.kind(*d) == Kind::SyntaxError => format!("ty_sexp_error(b, {})", acc),
            Type::Named(d) => format!("ty_sx_t{}(b, {})", d, acc),
            Type::Option(x) if self.nilable(*x) => format!("ty_sx_opt_{}(b, {})", self.mangle(*x), acc),
            Type::List(_) | Type::Option(_) | Type::Tuple(_) | Type::Map(..) => format!("ty_sx_{}(b, {})", self.mangle(t), acc),
        }
    }
}

/// The name of a constructor function's own parameter (`a`, the arena, or `loc`), unless a field
/// already takes it: then `ty_a` / `ty_loc`, which no field can be (see `c_field`).
fn helper_param(name: &str, fields: &[String]) -> String {
    if fields.iter().any(|f| f == name) { format!("ty_{}", name) } else { name.to_string() }
}

/// The names and types of fields
fn fields<'f>(names: &'f [String], fs: &'f [Field]) -> impl Iterator<Item = (&'f String, TyId)> {
    names.iter().zip(fs.iter().map(|f| f.ty))
}

impl Emitter<'_> {
    /// The definitions of all types, in the header
    pub(super) fn types(&mut self) {
        let x = self.x;
        let (defs, camel) = (&x.types().defs, &x.s.camel);
        // Forward declarations
        for (i, d) in defs.iter().enumerate() {
            if matches!(x.kind(i), Kind::Variant | Kind::Record) && x.host.get(i).is_none() {
                self.hl(format!("typedef struct {} {}; /* {} */", x.name(i), x.name(i), d.name));
            }
        }
        // (The runtime defines maps, and the list of strings)
        let structs: Vec<TyId> = x.composites.iter().copied().filter(|t| !matches!(x.types().get(*t), Type::Map(..)) && x.mangle(*t) != "list_str").collect();
        for t in &structs {
            self.hl(format!("typedef struct {} {};", x.ct(*t), x.ct(*t)));
        }
        self.hl("");
        // Enums
        for (i, d) in defs.iter().enumerate() {
            let (tn, what) = match x.kind(i) {
                _ if x.host.get(i).is_some() => continue,
                Kind::Enum => (x.name(i), format!("The enum `{}`.", d.name)),
                Kind::Variant => (&x.p.names.types[i].parts["tag"][..], format!("Constructors of `{}`.", d.name)),
                _ => continue,
            };
            self.hl(format!("/* {} */", what));
            self.hl("typedef enum {");
            for (n, k) in x.p.names.types[i].ctors.iter().zip(x.types().ctors(i)) {
                self.hl(format!("    {}, /* {} */", n.name, k.name));
            }
            self.hl(format!("}} {};", tn));
            self.hl("");
        }
        // Composite types
        for t in &structs {
            self.hl(format!("struct {} {{", x.ct(*t)));
            match x.types().get(*t) {
                Type::List(e) => {
                    self.hl("    size_t len;");
                    self.hl(format!("    {};", decl(&ptr(&x.ct(*e)), "items")));
                }
                Type::Option(e) => {
                    self.hl("    bool has;");
                    self.hl(format!("    {};", decl(&x.ct(*e), "val")));
                }
                Type::Tuple(ts) => {
                    for (i, t) in ts.iter().enumerate() {
                        self.hl(format!("    {};", decl(&x.ct(*t), &format!("f{}", i))));
                    }
                }
                _ => unreachable!(),
            }
            self.hl("};");
            self.hl("");
        }
        // Variants and records
        for (i, d) in defs.iter().enumerate() {
            let names = &x.p.names.types[i];
            match x.kind(i) {
                // Only the functions that make them
                Kind::Variant if x.host.get(i).is_some() => {
                    for (k, c) in x.types().ctors(i).iter().enumerate() {
                        self.hl(format!("/* Build `{}`. */", c.name));
                        self.hl(format!("{};", ctor_sig(x, i, k)));
                    }
                    self.hl("");
                }
                Kind::Record if x.host.get(i).is_some() => {
                    self.hl(format!("{};", record_sig(x, i)));
                    self.hl("");
                }
                Kind::Variant => {
                    self.hl(format!("/* The variant type `{}`. loc is the source range the node was built from", d.name));
                    self.hl(" * (the constructor's `loc` field if it has one). */");
                    self.hl(format!("struct {} {{", x.name(i)));
                    self.hl(format!("    {} tag;", names.parts["tag"]));
                    self.hl(format!("    {}Loc loc;", camel));
                    self.hl("    union {");
                    for (n, k) in names.ctors.iter().zip(x.types().ctors(i)) {
                        if k.fields.is_empty() {
                            continue;
                        }
                        self.hl("        struct {");
                        for (f, t) in fields(&n.fields, &k.fields) {
                            self.hl(format!("            {};", decl(&x.ct(t), f)));
                        }
                        self.hl(format!("        }} {}; /* {} */", n.parts["member"], k.name));
                    }
                    self.hl("    } u;");
                    self.hl("};");
                    self.hl("");
                    for (k, c) in x.types().ctors(i).iter().enumerate() {
                        self.hl(format!("/* Build `{}`. */", c.name));
                        self.hl(format!("{};", ctor_sig(x, i, k)));
                    }
                    self.hl("");
                }
                Kind::Record => {
                    self.hl(format!("/* The record type `{}` (used as {} *). */", d.name, x.name(i)));
                    self.hl(format!("struct {} {{", x.name(i)));
                    for (f, t) in fields(&names.record.fields, x.types().fields(i)) {
                        self.hl(format!("    {};", decl(&x.ct(t), f)));
                    }
                    self.hl("};");
                    self.hl("");
                    self.hl(format!("{};", record_sig(x, i)));
                    self.hl("");
                }
                _ => {}
            }
        }
        // S-expressions of named types
        self.hl("/* Canonical S-expressions (automatic locations are omitted), allocated in the arena. */");
        for (i, _) in defs.iter().enumerate().filter(|(i, _)| x.kind(*i) != Kind::SyntaxError) {
            self.hl(format!("{};", sexp_sig(x, i)));
        }
        self.hl("");
    }

    pub(super) fn constructors(&mut self) {
        let x = self.x;
        for i in 0..x.types().defs.len() {
            let names = &x.p.names.types[i];
            match x.kind(i) {
                Kind::Variant => {
                    for (k, (n, c)) in names.ctors.iter().zip(x.types().ctors(i)).enumerate() {
                        self.line(format!("{} {{", ctor_sig(x, i, k)));
                        let ps = params(x, i, &n.fields);
                        self.line(format!("    {} *ty_n = ty_alloc({}, sizeof *ty_n);", x.name(i), helper_param("a", &ps)));
                        if x.host.get(i).is_some() {
                            self.host_fill(i, Some(k), &ps, "loc");
                            self.line("    return ty_n;\n}\n");
                            continue;
                        }
                        self.line(format!("    ty_n->tag = {};", n.name));
                        self.line(format!("    ty_n->loc = {};", c.own_loc.map_or_else(|| helper_param("loc", &n.fields), |j| n.fields[j].clone())));
                        for f in &n.fields {
                            self.line(format!("    ty_n->u.{}.{} = {};", n.parts["member"], f, f));
                        }
                        self.line("    return ty_n;");
                        self.line("}");
                        self.line("");
                    }
                }
                Kind::Record => {
                    let fields = &names.record.fields;
                    self.line(format!("{} {{", record_sig(x, i)));
                    let ps = params(x, i, fields);
                    self.line(format!("    {} *ty_n = ty_alloc({}, sizeof *ty_n);", x.name(i), helper_param("a", &ps)));
                    if x.host.get(i).is_some() {
                        self.host_fill(i, None, &ps, "");
                        self.line("    return ty_n;\n}\n");
                        continue;
                    }
                    for f in fields {
                        self.line(format!("    ty_n->{} = {};", f, f));
                    }
                    self.line("    return ty_n;");
                    self.line("}");
                    self.line("");
                }
                _ => {}
            }
        }
        // `at(l, x)`: a copy of the node with the location replaced
        struct At<'f>(&'f Fun, BTreeSet<TyId>);
        impl Visit for At<'_> {
            fn stmt(&mut self, s: &Stmt) {
                if let Stmt::Let { var, op: Op::Prim(Prim::WithLoc, _) } = s {
                    self.1.insert(self.0.vars[var.index()].ty);
                }
            }
        }
        let mut used = BTreeSet::new();
        for f in &x.p.code.funs {
            let mut at = At(f, std::mem::take(&mut used));
            f.body.visit(&mut at);
            used = at.1;
        }
        for t in used {
            let Type::Named(d) = x.types().get(t) else { unreachable!("`at` takes a variant") };
            let (camel, name) = (&x.s.camel, x.name(*d));
            // (What reads it may be left out, if nothing needs its value)
            self.line(format!("static TY_UNUSED {} *ty_at_{}({}Arena *a, {}Loc loc, const {} *v) {{", name, x.mangle(t), camel, camel, name));
            self.line(format!("    {} *r = ty_box(a, v, sizeof *v);", name));
            if let Some(h) = x.host.get(*d) {
                self.line(match &h.loc {
                    Some(l) => format!("    r->{} = ty_host_loc(loc);", l),
                    None => "    (void)loc;".into(),
                });
                self.line("    return r;\n}\n");
                continue;
            }
            self.line("    r->loc = loc;");
            // A constructor's own `loc: loc` field is its location: replaced too
            for (n, c) in x.p.names.types[*d].ctors.iter().zip(x.types().ctors(*d)) {
                if let Some(j) = c.own_loc {
                    self.line(format!("    if (r->tag == {}) r->u.{}.{} = loc;", n.name, n.parts["member"], n.fields[j]));
                }
            }
            self.line("    return r;");
            self.line("}");
            self.line("");
        }
    }

    /// Typed helpers for composite types.
    pub(super) fn helpers(&mut self) {
        let x = self.x;
        let camel = &x.s.camel;
        let arena = format!("{}Arena *a", camel);
        for t in &x.composites {
            let (l, m) = (x.ct(*t), x.mangle(*t));
            match x.types().get(*t) {
                Type::List(elem) => {
                    let e = x.ct(*elem);
                    self.line(format!("static TY_UNUSED {} ty_list_{}({}, size_t n, {}) {{", l, m, arena, decl(&ptr(&e), "xs")));
                    self.line(format!("    {} r = {{n, NULL}};", l));
                    self.line("    if (n) {");
                    self.line("        r.items = ty_alloc_n(a, n, sizeof *r.items);");
                    self.line("        memcpy(r.items, xs, n * sizeof *r.items);");
                    self.line("    }");
                    self.line("    return r;");
                    self.line("}");
                    self.line(format!("static TY_UNUSED {} ty_cons_{}({}, {}, {} t) {{", l, m, arena, decl(&e, "h"), l));
                    self.line(format!("    {} r = {{t.len + 1, ty_prepend(a, t.items, t.len, sizeof *t.items)}};", l));
                    self.line("    r.items[0] = h;");
                    self.line("    return r;");
                    self.line("}");
                    self.line(format!("static TY_UNUSED {} ty_conses_{}({}, size_t n, {}, {} t) {{", l, m, arena, decl(&ptr(&e), "xs"), l));
                    self.line(format!("    while (n) t = ty_cons_{}(a, xs[--n], t);", m));
                    self.line("    return t;");
                    self.line("}");
                    self.line(format!("static TY_UNUSED {} ty_append_{}({}, {} x, {} y) {{", l, m, arena, l, l));
                    self.line("    if (!x.len) return y;");
                    self.line("    if (!y.len) return x;");
                    self.line(format!("    {} r = {{ty_sum(x.len, y.len), NULL}};", l));
                    self.line("    r.items = ty_alloc_n(a, r.len, sizeof *r.items);");
                    self.line("    memcpy(r.items, x.items, x.len * sizeof *r.items);");
                    self.line("    memcpy(r.items + x.len, y.items, y.len * sizeof *r.items);");
                    self.line("    return r;");
                    self.line("}");
                    self.line(format!("static TY_UNUSED {} ty_rev_{}({}, {} x) {{", l, m, arena, l));
                    self.line(format!("    {} r = {{x.len, NULL}};", l));
                    self.line("    if (!x.len) return r;");
                    self.line("    r.items = ty_alloc_n(a, r.len, sizeof *r.items);");
                    self.line("    for (size_t i = 0; i < x.len; i++) r.items[i] = x.items[x.len - 1 - i];");
                    self.line("    return r;");
                    self.line("}");
                    self.line(format!("static TY_UNUSED bool ty_freeze_{}(TyCtx *cx, void **v, const {}Loc *l, const {}Loc *loc, void **out) {{", m, camel, camel));
                    self.line("    (void)l, (void)loc;");
                    self.line("    const TyBuilder *b = v[0];");
                    self.line(format!("    {} r = {{b ? b->len : 0, NULL}};", l));
                    self.line("    if (r.len) {");
                    self.line("        r.items = ty_alloc_n(cx->arena, r.len, sizeof *r.items);");
                    if x.types().is_unit(*elem) {
                        // The pointer to a value of type `()` may be NULL
                        self.line("        for (size_t i = r.len; b; b = b->tail) r.items[--i] = 0;");
                    } else {
                        self.line(format!("        for (size_t i = r.len; b; b = b->tail) r.items[--i] = *({})b->head;", ptr(&e)));
                    }
                    self.line("    }");
                    self.line("    *out = ty_box(cx->arena, &r, sizeof r);");
                    self.line("    return true;");
                    self.line("}");
                }
                Type::Map(k, v) => {
                    // Keys are int64_t (int, bool, enum) or strings; values are boxed
                    let option = if x.nilable(*v) { x.ct(*v) } else { format!("{}Opt_{}", camel, x.mangle(*v)) };
                    let (kt, vt) = (x.ct(*k), x.ct(*v));
                    let string = *x.types().get(*k) == Type::Str;
                    let key = if string { "(TyMapKey){.s = k}" } else { "(TyMapKey){.i = (int64_t)k}" };
                    self.line(format!("static TY_UNUSED {} ty_mapget_{}({}Map *m, {}) {{", option, m, camel, decl(&kt, "k")));
                    self.line(format!("    {} = ty_map_get(m, {});", decl(&ptr(&vt), "p"), key));
                    if x.nilable(*v) {
                        self.line("    return p ? *p : NULL;");
                    } else {
                        self.line(format!("    {} r = {{0}};", option));
                        self.line("    if (p) {");
                        self.line("        r.has = true;");
                        self.line("        r.val = *p;");
                        self.line("    }");
                        self.line("    return r;");
                    }
                    self.line("}");
                    self.line(format!("static TY_UNUSED {}Map *ty_mapset_{}({}, {}Map *m, {}, {}) {{", camel, m, arena, camel, decl(&kt, "k"), decl(&vt, "v")));
                    self.line(format!("    {} = ty_alloc(a, sizeof *b);", decl(&ptr(&vt), "b")));
                    self.line("    *b = v;");
                    self.line(format!("    return ty_map_with(a, m, {}, {}, (void *)b);", string, key));
                    self.line("}");
                    self.line(format!("static TY_UNUSED {}Map *ty_mapremove_{}({}, {}Map *m, {}) {{", camel, m, arena, camel, decl(&kt, "k")));
                    self.line(format!("    return ty_map_with(a, m, {}, {}, NULL);", string, key));
                    self.line("}");
                }
                _ => {}
            }
        }
        self.line("");
    }

    pub(super) fn sexp(&mut self) {
        let x = self.x;
        // Options of pointer types have no type of their own in C, but a function
        let mut all: Vec<TyId> = x.composites.clone();
        all.extend((0..x.types().all.len()).map(|k| TyId(k as u32)).filter(|t| matches!(x.types().get(*t), Type::Option(v) if x.nilable(*v))));
        let head = |t: TyId| format!("static TY_UNUSED void ty_sx_{}(TyBuf *b, {})", x.mangle(t), decl(&x.ct(t), "v"));
        let of_def = |d: usize| format!("static TY_UNUSED void ty_sx_t{}(TyBuf *b, {}{}v)", d, x.name(d), if x.kind(d) == Kind::Enum { " " } else { " *" });
        let defs = || (0..x.types().defs.len()).filter(|d| x.kind(*d) != Kind::SyntaxError);
        for t in &all {
            self.line(format!("{};", head(*t)));
        }
        for d in defs() {
            self.line(format!("{};", of_def(d)));
        }
        for t in &all {
            self.line(format!("{} {{", head(*t)));
            match x.types().get(*t) {
                Type::List(e) => {
                    self.line("    ty_buf_str(b, \"[\");");
                    self.line("    for (size_t i = 0; i < v.len; i++) {");
                    self.line("        if (i) ty_buf_str(b, \" \");");
                    self.line(format!("        {};", x.sx(*e, "v.items[i]")));
                    self.line("    }");
                    self.line("    ty_buf_str(b, \"]\");");
                }
                Type::Option(e) => {
                    let (has, val) = if x.nilable(*e) { ("v", "v") } else { ("v.has", "v.val") };
                    self.line(format!("    ty_buf_str(b, {} ? \"(Some \" : \"None\");", has));
                    self.line(format!("    if (!{}) return;", has));
                    self.line(format!("    {};", x.sx(*e, val)));
                    self.line("    ty_buf_str(b, \")\");");
                }
                Type::Tuple(ts) => {
                    for (i, t) in ts.iter().enumerate() {
                        self.line(format!("    ty_buf_str(b, \"{}\");", if i == 0 { "#(" } else { " " }));
                        self.line(format!("    {};", x.sx(*t, &format!("v.f{}", i))));
                    }
                    self.line("    ty_buf_str(b, \")\");");
                }
                Type::Map(k, e) => {
                    let (kt, et) = (x.ct(*k), x.ct(*e));
                    let of_key = match x.types().get(*k) {
                        Type::Str => "ks[i].s".to_string(),
                        Type::Int => "ks[i].i".to_string(),
                        Type::Bool => "ks[i].i != 0".to_string(),
                        _ => format!("({})ks[i].i", kt),
                    };
                    self.line("    size_t len;");
                    self.line("    TyMapKey *ks = ty_map_keys(b->a, v, &len);");
                    self.line("    ty_buf_str(b, \"(Map\");");
                    self.line("    for (size_t i = 0; i < len; i++) {");
                    self.line(format!("        {} = {};", decl(&kt, "k"), of_key));
                    self.line(format!("        {} = *({})ty_map_get(v, ks[i]);", decl(&et, "x"), ptr(&et)));
                    self.line("        ty_buf_str(b, \" (\");");
                    self.line(format!("        {};", x.sx(*k, "k")));
                    self.line("        ty_buf_str(b, \" \");");
                    self.line(format!("        {};", x.sx(*e, "x")));
                    self.line("        ty_buf_str(b, \")\");");
                    self.line("    }");
                    self.line("    ty_buf_str(b, \")\");");
                }
                _ => unreachable!(),
            }
            self.line("}");
        }
        self.line("");
        for i in defs() {
            let d = &x.types().defs[i];
            self.line(format!("{} {{", of_def(i)));
            // The statements that write the fields; `at`: how to come to them
            let host = x.host.get(i).is_some();
            let write = |open: &str, name: &str, close: &str, names: &[String], fs: &[Field], at: &str, ctor: Option<usize>| {
                let mut out = Vec::new();
                for (j, (n, f)) in names.iter().zip(fs).enumerate() {
                    let label = f.name.as_ref().map_or(String::new(), |n| format!(":{} ", n));
                    let before = if j == 0 { format!("{}{} {}", open, name, label) } else { format!(" {}", label) };
                    out.push(format!("ty_buf_str(b, {});", c_str(&before)));
                    out.push(format!("{};", x.sx(f.ty, &if host { format!("{}(v)", access("get", i, ctor, j)) } else { format!("{}{}", at, n) })));
                }
                let end = match (fs.is_empty(), open) {
                    (true, "(") => name.to_string(),
                    (true, _) => format!("{}{}{}", open, name, close),
                    (false, _) => close.to_string(),
                };
                out.push(format!("ty_buf_str(b, {});", c_str(&end)));
                out
            };
            let names = &x.p.names.types[i];
            match &d.kind {
                TypeDefKind::Variant(cs) if d.is_enum => {
                    self.line("    switch (v) {");
                    for (n, c) in names.ctors.iter().zip(cs) {
                        self.line(format!("    case {}: ty_buf_str(b, {}); return;", n.name, c_str(&c.name)));
                    }
                    if host {
                        self.line("    default: break;");
                    }
                    self.line("    }");
                    self.line("    abort();");
                }
                TypeDefKind::Variant(cs) => {
                    self.line(format!("    switch (v->{}) {{", x.host.tag(i)));
                    for (k, (n, c)) in names.ctors.iter().zip(cs).enumerate() {
                        self.line(format!("    case {}:", n.name));
                        for l in write("(", &c.name, ")", &n.fields, &c.fields, &format!("v->u.{}.", n.parts["member"]), Some(k)) {
                            self.line(format!("        {}", l));
                        }
                        self.line("        return;");
                    }
                    if host {
                        self.line("    default: break;");
                    }
                    self.line("    }");
                    self.line("    abort();");
                }
                TypeDefKind::Record(fs) => {
                    for l in write("{", &d.name, "}", &names.record.fields, fs, "v->", None) {
                        self.line(format!("    {}", l));
                    }
                }
            }
            self.line("}");
            self.line("");
            self.line(format!("{} {{", sexp_sig(x, i)));
            self.line("    TyBuf buf = {a, 0, 0, 0}, *b = &buf;");
            self.line(format!("    ty_sx_t{}(b, v);", i));
            self.line("    return ty_buf_done(b).ptr;");
            self.line("}");
            self.line("");
        }
    }

    /// `ty_copy_diagnostic`, a deep copy of a diagnostic in another arena, with `ty_cp_<type>` for the
    /// types in it.
    pub(super) fn copies(&mut self) {
        let x = self.x;
        let Some(dt) = x.p.c.diagnostic_type else { return };
        if x.p.c.rules.iter().all(|r| r.check.is_none()) {
            return;
        }
        let camel = &x.s.camel;
        let diagnostic = (0..x.types().all.len()).map(|k| TyId(k as u32)).find(|t| *x.types().get(*t) == Type::Named(dt.0 as usize)).expect("a type of the spec");
        // The types that a diagnostic consists of
        let mut tys = vec![diagnostic];
        let mut i = 0;
        while i < tys.len() {
            let parts: Vec<TyId> = match x.types().get(tys[i]) {
                Type::Named(d) if x.kind(*d) == Kind::SyntaxError => vec![],
                Type::Named(d) => x.types().ctors(*d).iter().flat_map(|c| &c.fields).chain(x.types().fields(*d)).map(|f| f.ty).collect(),
                Type::List(e) | Type::Option(e) => vec![*e],
                Type::Tuple(ts) => ts.clone(),
                Type::Map(k, v) => vec![*k, *v],
                _ => vec![],
            };
            for t in parts {
                let t = match x.types().get(t) {
                    Type::Option(e) if x.nilable(*e) => *e,
                    _ => t,
                };
                if *x.types().get(t) != Type::Str && x.copied(t) && !tys.contains(&t) {
                    tys.push(t);
                }
            }
            i += 1;
        }
        let sig = |t: &TyId| {
            let ct = x.ct(*t);
            format!("static {}({}Arena *a, {})", decl(&ct, &format!("ty_cp_{}", x.mangle(*t))), camel, decl(&ct, "v"))
        };
        for t in &tys {
            self.line(format!("{};", sig(t)));
        }
        let strdup = |s: &str| format!("ty_copy_str(a, {})", s);
        for t in &tys {
            self.line(format!("{} {{", sig(t)));
            match x.types().get(*t) {
                Type::Named(d) => {
                    self.line("    if (!v) return NULL;");
                    self.line(format!("    {} *r = ty_box(a, v, sizeof *v);", x.name(*d)));
                    let names = &x.p.names.types[*d];
                    match x.kind(*d) {
                        Kind::SyntaxError => {
                            self.line(format!("    r->message = {};", strdup("v->message")));
                            self.line(format!("    r->found = {};", strdup("v->found")));
                            if !x.p.c.locales.is_empty() {
                                self.line(format!("    r->ty_source = {};", strdup("v->ty_source")));
                            }
                            self.line("    r->expected.items = ty_alloc_n(a, v->expected.len ? v->expected.len : 1, sizeof *r->expected.items);");
                            self.line(format!("    for (size_t i = 0; i < v->expected.len; i++) r->expected.items[i] = {};", strdup("v->expected.items[i]")));
                        }
                        Kind::Record if x.host.get(*d).is_some() => {
                            for (j, f) in x.types().fields(*d).iter().enumerate().filter(|(_, f)| x.copied(f.ty)) {
                                self.line(format!("    {}(r, {});", access("set", *d, None, j), x.cp(f.ty, &format!("{}(v)", access("get", *d, None, j)))));
                            }
                        }
                        Kind::Variant if x.host.get(*d).is_some() => {
                            self.line(format!("    switch (v->{}) {{", x.host.tag(*d)));
                            for (k, (n, c)) in names.ctors.iter().zip(x.types().ctors(*d)).enumerate() {
                                self.line(format!("    case {}:", n.name));
                                for (j, f) in c.fields.iter().enumerate().filter(|(_, f)| x.copied(f.ty)) {
                                    let get = format!("{}(v)", access("get", *d, Some(k), j));
                                    self.line(format!("        {}(r, {});", access("set", *d, Some(k), j), x.cp(f.ty, &get)));
                                }
                                self.line("        break;");
                            }
                            self.line("    default: break;");
                            self.line("    }");
                        }
                        Kind::Record => {
                            for (f, t) in fields(&names.record.fields, x.types().fields(*d)).filter(|(_, t)| x.copied(*t)) {
                                self.line(format!("    r->{} = {};", f, x.cp(t, &format!("v->{}", f))));
                            }
                        }
                        _ => {
                            self.line("    switch (v->tag) {");
                            for (n, c) in names.ctors.iter().zip(x.types().ctors(*d)) {
                                self.line(format!("    case {}:", n.name));
                                for (f, t) in fields(&n.fields, &c.fields).filter(|(_, t)| x.copied(*t)) {
                                    let at = format!("u.{}.{}", n.parts["member"], f);
                                    self.line(format!("        r->{} = {};", at, x.cp(t, &format!("v->{}", at))));
                                }
                                self.line("        break;");
                            }
                            self.line("    }");
                        }
                    }
                    self.line("    return r;");
                }
                Type::List(e) => {
                    self.line(format!("    {} r = {{v.len, NULL}};", x.ct(*t)));
                    self.line("    if (!v.len) return r;");
                    self.line("    r.items = ty_alloc_n(a, v.len, sizeof *r.items);");
                    self.line(format!("    for (size_t i = 0; i < v.len; i++) r.items[i] = {};", x.cp(*e, "v.items[i]")));
                    self.line("    return r;");
                }
                Type::Option(e) => {
                    self.line(format!("    if (v.has) v.val = {};", x.cp(*e, "v.val")));
                    self.line("    return v;");
                }
                Type::Tuple(ts) => {
                    for (i, t) in ts.iter().enumerate().filter(|(_, t)| x.copied(**t)) {
                        self.line(format!("    v.f{} = {};", i, x.cp(*t, &format!("v.f{}", i))));
                    }
                    self.line("    return v;");
                }
                Type::Map(k, e) => {
                    let vt = x.ct(*e);
                    self.line(format!("    {}Map *r = NULL;", camel));
                    self.line("    TyMapTable *d = v ? ty_map_data(v) : NULL;");
                    self.line("    for (size_t i = 0; d && i < d->cap; i++) {");
                    self.line("        if (d->state[i] != 1) continue;");
                    self.line("        TyMapKey k = d->keys[i];");
                    if *x.types().get(*k) == Type::Str {
                        self.line(format!("        k.s = {};", strdup("k.s")));
                    }
                    self.line(format!("        {} = ty_alloc(a, sizeof *b);", decl(&ptr(&vt), "b")));
                    self.line(format!("        *b = {};", x.cp(*e, &format!("*({})d->vals[i]", ptr(&vt)))));
                    self.line("        if (r) ty_map_put(r->root, k, b);");
                    self.line("        else r = ty_map_with(a, NULL, d->str, k, b);");
                    self.line("    }");
                    self.line("    return r;");
                }
                _ => unreachable!(),
            }
            self.line("}");
        }
        let copy = x.cp(diagnostic, &format!("({} *)d", x.name(dt.0 as usize)));
        self.line(format!("static void *ty_copy_diagnostic({}Arena *a, const void *d) {{ return {}; }}", camel, copy));
        self.line("");
    }
}

fn sexp_sig(x: &Cx, def: usize) -> String {
    let star = if x.kind(def) == Kind::Enum { " " } else { " *" };
    format!("const char *{}({}Arena *a, {}{}v)", x.sexp_fn(def), x.s.camel, x.name(def), star)
}

/// The names of the parameters for these fields. (A type of the host's header can have the name of a field)
fn params(x: &Cx, def: usize, fields: &[String]) -> Vec<String> {
    if x.host.get(def).is_some() { fields.iter().map(|f| format!("{}_", f)).collect() } else { fields.to_vec() }
}

fn ctor_sig(x: &Cx, def: usize, k: usize) -> String {
    let (n, c) = (&x.p.names.types[def].ctors[k], &x.types().ctors(def)[k]);
    let names = params(x, def, &n.fields);
    let mut ps = vec![format!("{}Arena *{}", x.s.camel, helper_param("a", &names))];
    if c.own_loc.is_none() {
        ps.push(format!("{}Loc {}", x.s.camel, helper_param("loc", &names)));
    }
    ps.extend(fields(&names, &c.fields).map(|(f, t)| decl(&x.ct(t), f)));
    format!("{} *{}({})", x.name(def), n.parts["new"], ps.join(", "))
}

fn record_sig(x: &Cx, def: usize) -> String {
    let names = &params(x, def, &x.p.names.types[def].record.fields);
    let mut ps = vec![format!("{}Arena *{}", x.s.camel, helper_param("a", names))];
    ps.extend(fields(names, x.types().fields(def)).map(|(f, t)| decl(&x.ct(t), f)));
    format!("{} *{}({})", x.name(def), x.new_fn(def), ps.join(", "))
}
