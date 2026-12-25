//! The types that a header of the user's has already (`--types`, `crate::backend::host`).
//!
//! As the generated ones, values of variant types and records are pointers to structs in the arena. The header comes before
//! the parser's declarations and knows nothing of them, so lists, strings, options and tuples of the host are structs of its
//! own with the same members, and a string can be a `char *`. The code reads and writes the fields only with the functions
//! `ty_get_..` and `ty_set_..`, which change the values.

use super::style::CStyle;
use super::types::Cx;
use super::{decl, snake_case, Emitter, KEYWORDS};
use crate::backend::host::{Host, Hosts};
use crate::elab::types::{Payload, Ty, TypeKind};
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::grammar::Grammar;
use crate::host::HostTypes;
use crate::ir::code::*;

#[derive(Default)]
pub struct CHosts {
    pub all: Hosts,
    /// By type: how to come from a node to a member of the union, `u.`
    unions: Vec<String>,
    /// The members of the constructors
    members: Vec<Vec<String>>,
}

/// Between the values of the parser and those of the program's types
const RUNTIME: &str = r#"/* Fields of the program's types (`--types`): a string is a struct with `ptr` and `len`, or a `char *` */
#define TY_IS_CHARS(e) _Generic((e), char *: 1, const char *: 1, default: 0)
#define TY_CHARS(e) _Generic((e), char *: (e), const char *: (e), default: (const char *)NULL)
#define TY_CHARS_AT(e) _Generic((e), char *: &(e), const char *: &(e), default: &(const char *){0})
/* (Something of type T if it is a `char *`, so that all branches are valid) */
#define TY_STRUCT(T, e) _Generic((e), char *: (T){0}, const char *: (T){0}, default: (e))
#define TY_OWN_STR(e) (TY_IS_CHARS(e) ? ty_of_chars(TY_CHARS(e)) : (tyP_str){TY_STRUCT(tyP_str, e).ptr, TY_STRUCT(tyP_str, e).len})
#define TY_SET_STR(e, v) \
    do { \
        if (TY_IS_CHARS(e)) { \
            *TY_CHARS_AT(e) = (void *)((v).ptr ? (v).ptr : ""); \
        } else { \
            TY_STRUCT(tyP_str, e).ptr = (void *)(v).ptr; \
            TY_STRUCT(tyP_str, e).len = (v).len; \
        } \
    } while (0)

/* A member of the elements of a list, which are not copied, is where the parser has it */
#if defined(__GNUC__) || defined(__clang__)
#define TY_SAME_PLACE(a, b, member) \
    _Static_assert(offsetof(__typeof__(a), member) == offsetof(__typeof__(b), member), "the elements of this list must have their members in the order of the parser's")
#else
#define TY_SAME_PLACE(a, b, member) _Static_assert(1, "")
#endif

static tyP_str ty_of_chars(const char *s) {
    tyP_str r = {s, s ? strlen(s) : 0};
    return r;
}
"#;

fn names(table: &HostTypes, c: &Checked) -> Hosts {
    // The usual names start with the prefix of the header, not with the parser's
    let of = |p: &str| {
        let lower = if p.is_empty() { String::new() } else { format!("{}_", snake_case(p)) };
        Hosts::new(table, c, &CStyle { camel: p.into(), upper: lower.to_ascii_uppercase(), lower, runtime: vec![] })
    };
    let mut out = of("");
    let prefixes: std::collections::BTreeSet<&String> = table.types.iter().flatten().chain(&table.loc).filter_map(|t| t.space.as_ref()).collect();
    for p in prefixes {
        let these = of(p);
        for ((o, h), t) in out.types.iter_mut().zip(these.types).zip(&table.types) {
            if t.as_ref().is_some_and(|t| t.space.as_ref() == Some(p)) {
                *o = h;
            }
        }
        if table.loc.as_ref().is_some_and(|t| t.space.as_ref() == Some(p)) {
            out.loc = these.loc;
        }
    }
    out
}

impl CHosts {
    pub fn new(c: &Checked) -> CHosts {
        let Some(table) = &c.output.types else { return CHosts::default() };
        let mut all = names(table, c);
        let unions = table.types.iter().map(|t| t.as_ref().and_then(|t| t.union.as_ref()).map_or(String::new(), |u| u.host(|n| n.into()) + ".")).collect();
        // `EXPR_BIN.bin`, or else the usual member
        let members = all.types.iter_mut().zip(&c.types.decls).map(|(h, d)| {
            let (Some(h), TypeKind::Variant(cs)) = (h, &d.kind) else { return vec![] };
            h.ctors.iter_mut().zip(cs).map(|((n, _), c)| match n.split_once('.') {
                Some((name, m)) => {
                    let m = m.to_string();
                    *n = name.into();
                    m
                }
                None => super::c_field(&snake_case(&super::c_ident(&c.name))),
            }).collect()
        }).collect();
        CHosts { all, unions, members }
    }

    pub fn get(&self, def: usize) -> Option<&Host> {
        self.all.get(def)
    }

    fn any(&self) -> bool {
        self.all.loc.is_some() || self.all.types.iter().any(|t| t.is_some())
    }

    pub fn apply(&self, names: &mut Names) {
        self.all.apply(names, |_, n| n.into(), |_, n| n.into());
    }

    pub fn includes(&self) -> Vec<String> {
        self.all.modules.iter().map(|m| format!("#include \"{}\"", m)).collect()
    }

    /// The member with the constant of the constructor
    pub fn tag(&self, def: usize) -> &str {
        self.get(def).map_or("tag", |h| &h.tag)
    }
}

/// The function that reads (`get`) or writes (`set`) a field of a type of the host
pub fn access(what: &str, def: usize, ctor: Option<usize>, field: usize) -> String {
    match ctor {
        Some(k) => format!("ty_{}_{}_{}_{}", what, def, k, field),
        None => format!("ty_{}_{}_{}", what, def, field),
    }
}

/// The field `at` of a type of the host as a value of the parser, of type `t`
fn own(x: &Cx, t: TyId, at: &str) -> String {
    let ct = x.ct(t);
    match x.types().get(t) {
        Type::Loc => format!("ty_own_loc({})", at),
        Type::Str => format!("TY_OWN_STR({})", at),
        Type::Option(e) if !x.nilable(*e) => {
            let own = |at: &str| format!("({}){{{}.has, {}}}", ct, at, own(x, *e, &format!("{}.val", at)));
            if *x.types().get(*e) != Type::Str {
                return own(at);
            }
            let chars = format!("TY_CHARS({})", at);
            format!("TY_IS_CHARS({}) ? ({}){{{} != NULL, ty_of_chars({})}} : {}", at, ct, chars, chars, own(&format!("TY_STRUCT({}, {})", ct, at)))
        }
        Type::Tuple(ts) => format!("({}){{{}}}", ct, ts.iter().enumerate().map(|(i, t)| own(x, *t, &format!("{}.f{}", at, i))).collect::<Vec<_>>().join(", ")),
        Type::List(_) => format!("({}){{{}.len, (void *){}.items}}", ct, at, at),
        _ if ct.ends_with('*') => format!("({}){}", ct, at),
        _ => at.into(),
    }
}

/// The statements that write the value `v` of the parser to the field `at`
fn set(x: &Cx, t: TyId, at: &str, v: &str, out: &mut Vec<String>) {
    match x.types().get(t) {
        Type::Loc => out.push(format!("{} = ty_host_loc({});", at, v)),
        Type::Str => out.push(format!("TY_SET_STR({}, {});", at, v)),
        Type::Option(e) if !x.nilable(*e) => {
            let (mut at, string) = (at.to_string(), *x.types().get(*e) == Type::Str);
            if string {
                out.push(format!("if (TY_IS_CHARS({})) {{", at));
                out.push(format!("    *TY_CHARS_AT({}) = (void *)({}.has ? {}.val.ptr ? {}.val.ptr : \"\" : NULL);", at, v, v, v));
                out.push("} else {".into());
                at = format!("TY_STRUCT({}, {})", x.ct(t), at);
            }
            out.push(format!("{}{}.has = {}.has;", if string { "    " } else { "" }, at, v));
            set(x, *e, &format!("{}.val", at), &format!("{}.val", v), out);
            if string {
                let last = out.last_mut().expect("the value");
                last.insert_str(0, "    ");
                out.push("}".into());
            }
        }
        Type::Tuple(ts) => ts.iter().enumerate().for_each(|(i, t)| set(x, *t, &format!("{}.f{}", at, i), &format!("{}.f{}", v, i), out)),
        Type::List(e) => {
            // The elements are not copied, so theirs must look the same
            let (a, b) = (format!("{}.items[0]", at), format!("{}.items[0]", v));
            out.push(format!("_Static_assert(sizeof {} == sizeof {}, \"the elements of this list must have the type of the parser's\");", a, b));
            let mut members = vec![];
            same(x, *e, (&a, &b), "", out, &mut members);
            out.extend(members.iter().map(|m| format!("TY_SAME_PLACE({}, {}, {});", a, b, m)));
            out.push(format!("{}.items = (void *){}.items;", at, v));
            out.push(format!("{}.len = {}.len;", at, v));
        }
        Type::Int | Type::Float => {
            out.push(format!("_Static_assert(sizeof {} >= 8, \"this field must have 64 bits\");", at));
            out.push(format!("{} = {};", at, v));
        }
        _ => out.push(format!("{} = {};", at, v)),
    }
}

/// What must hold for the part `at` of two elements, `a` and `b`, that are not copied. `members`: those that must be in the
/// same place
fn same(x: &Cx, t: TyId, (a, b): (&str, &str), at: &str, out: &mut Vec<String>, members: &mut Vec<String>) {
    let member = |m: &str| if at.is_empty() { m.to_string() } else { format!("{}.{}", at, m) };
    match x.types().get(t) {
        Type::Str => members.extend([member("ptr"), member("len")]),
        Type::Option(e) if !x.nilable(*e) => {
            members.extend([member("has"), member("val")]);
            same(x, *e, (a, b), &member("val"), out, members);
        }
        Type::Tuple(ts) => {
            for (i, t) in ts.iter().enumerate() {
                let f = member(&format!("f{}", i));
                members.push(f.clone());
                same(x, *t, (a, b), &f, out, members);
            }
        }
        _ => {
            let of = |x: &str| if at.is_empty() { x.to_string() } else { format!("{}.{}", x, at) };
            // A warning if they, or what they point to, have different types
            let sign = if x.ct(t).ends_with('*') { "" } else { "&" };
            out.push(format!("(void)sizeof({}{} == {}{});", sign, of(a), sign, of(b)));
        }
    }
}

impl Emitter<'_> {
    fn hosts(&self) -> Vec<usize> {
        (0..self.x.types().defs.len()).filter(|i| self.x.host.get(*i).is_some()).collect()
    }

    /// The functions that read, write and make the values
    pub(super) fn host_types(&mut self) {
        let x = self.x;
        if !x.host.any() {
            return;
        }
        let camel = &x.s.camel;
        if let Some(l) = &x.host.all.loc {
            let parts = ["start.line", "start.col", "end.line", "end.col"];
            self.line(format!("static TY_UNUSED {} ty_host_loc({}Loc l) {{", l.name, camel));
            self.line(format!("    {} r = {{0}};", l.name));
            l.fields.iter().zip(parts).for_each(|(f, p)| self.line(format!("    r.{} = l.{};", f, p)));
            self.line("    return r;\n}\n");
            self.line("/* The program's locations have no offset: it is 0 */");
            self.line(format!("static TY_UNUSED {}Loc ty_own_loc({} l) {{", camel, l.name));
            self.line(format!("    {}Loc r = {{0}};", camel));
            l.fields.iter().zip(parts).for_each(|(f, p)| self.line(format!("    r.{} = l.{};", p, f)));
            self.line("    return r;\n}\n");
            self.line(format!("static TY_UNUSED bool ty_same_place({}Loc a, {}Loc b) {{", camel, camel));
            self.line("    return a.start.line == b.start.line && a.start.col == b.start.col;\n}\n");
        }
        let runtime = super::subst(RUNTIME, x.s).replace("static ", "static TY_UNUSED ");
        self.line(runtime);
        for i in self.hosts() {
            let (h, names, tn) = (x.host.get(i).expect("a type of the host"), &x.p.names.types[i], x.name(i));
            let mut fields = vec![];
            match &x.types().defs[i].kind {
                _ if h.is_enum => continue,
                TypeDefKind::Record(fs) => fields.extend(names.record.fields.iter().zip(fs).enumerate().map(|(j, (f, d))| (None, j, f.clone(), d.ty))),
                TypeDefKind::Variant(cs) => {
                    for (k, (n, c)) in names.ctors.iter().zip(cs).enumerate() {
                        let at = |f: &str| format!("{}{}.{}", x.host.unions[i], x.host.members[i][k], f);
                        fields.extend(n.fields.iter().zip(&c.fields).enumerate().map(|(j, (f, d))| (Some(k), j, at(f), d.ty)));
                    }
                }
            }
            self.line(format!("_Static_assert(_Alignof({}) <= 8, \"the arena has no memory for types with a larger alignment\");", tn));
            for (k, j, at, t) in fields {
                let ct = x.ct(t);
                self.line(format!("static TY_UNUSED {} {{", decl(&ct, &format!("{}(const {} *x)", access("get", i, k, j), tn))));
                self.line(format!("    return {};\n}}", own(x, t, &format!("x->{}", at))));
                self.line(format!("static TY_UNUSED void {}({} *x, {}) {{", access("set", i, k, j), tn, decl(&ct, "v")));
                let mut lines = vec![];
                set(x, t, &format!("x->{}", at), "v", &mut lines);
                lines.iter().for_each(|l| self.line(format!("    {}", l)));
                self.line("}");
            }
            if let Some(l) = &h.loc {
                self.line(format!("static TY_UNUSED {}Loc ty_get_loc_{}(const {} *x) {{\n    return ty_own_loc(x->{});\n}}", camel, i, tn, l));
            }
            self.line("");
        }
    }

    /// The body of the function that makes a value: the statements between its allocation and the return
    pub(super) fn host_fill(&mut self, def: usize, ctor: Option<usize>, params: &[String], loc: &str) {
        let h = self.x.host.get(def).expect("a type of the host");
        // (It may have members that the spec does not know)
        self.line("    memset(ty_n, 0, sizeof *ty_n);");
        if let Some(k) = ctor {
            self.line(format!("    ty_n->{} = {};", h.tag, h.ctors[k].0));
            match &h.loc {
                Some(l) => self.line(format!("    ty_n->{} = ty_host_loc({});", l, loc)),
                None => self.line(format!("    (void){};", loc)),
            }
        }
        for (j, p) in params.iter().enumerate() {
            self.line(format!("    {}(ty_n, {});", access("set", def, ctor, j), p));
        }
    }
}

/// Maps, and lists of lists, which are not changed to the host's
fn unknown(table: &HostTypes, c: &Checked) -> Vec<String> {
    fn bad(t: &Ty, inside: bool) -> Option<&'static str> {
        match t {
            Ty::Map(..) => Some("a map"),
            Ty::List(_) if inside => Some("a list in a list"),
            Ty::List(x) => bad(x, true),
            Ty::Option(x) => bad(x, inside),
            Ty::Tuple(xs) => xs.iter().find_map(|x| bad(x, inside)),
            _ => None,
        }
    }
    let mut out = vec![];
    for (_, d) in table.types.iter().zip(&c.types.decls).filter(|(t, _)| t.is_some()) {
        let parts: Vec<Ty> = match &d.kind {
            TypeKind::Variant(cs) => cs.iter().flat_map(|c| match &c.payload {
                Payload::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
                p => p.tys(),
            }).collect(),
            TypeKind::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
            TypeKind::Pending => vec![],
        };
        if let Some(what) = parts.iter().find_map(|t| bad(t, false)) {
            out.push(format!("`{}` has {}, which the types of a table cannot have in C", d.name, what));
        }
    }
    out
}

/// What this backend cannot do with the table
pub fn problems(c: &Checked, g: &Grammar) -> Vec<String> {
    let Some(table) = &c.output.types else { return vec![] };
    let code = crate::lower::lower(c, g, false);
    let mut out = crate::backend::host::problems(table, c, &code, "C", "{ kind, u, loc }");
    out.extend(crate::backend::host::generated_only(table, c, "C"));
    out.extend(unknown(table, c));
    let ident = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !KEYWORDS.contains(&s);
    let hosts = CHosts::new(c);
    for m in hosts.all.modules.iter().filter(|m| m.is_empty() || m.contains(['"', '\n', '\\', '<', '>'])) {
        out.push(format!("`{}` is not the name of a header", m));
    }
    let mut prefixes: Vec<&String> = table.types.iter().flatten().chain(&table.loc).filter_map(|t| t.space.as_ref()).collect();
    prefixes.dedup();
    out.extend(prefixes.into_iter().filter(|p| !ident(p)).map(|p| format!("`{}` cannot be the prefix of names in C", p)));
    let unions = hosts.unions.iter().map(|u| ("field", u.trim_end_matches('.'))).filter(|(_, u)| !u.is_empty());
    let members = hosts.members.iter().flatten().map(|m| ("field", m.as_str()));
    let tags = hosts.all.types.iter().flatten().filter(|h| !h.is_enum && !h.ctors.is_empty()).map(|h| ("field", h.tag.as_str()));
    for (what, n) in hosts.all.names().into_iter().map(|(what, n, _)| (what, n)).chain(unions).chain(members).chain(tags) {
        // (A type without a `typedef`: `struct Expr`)
        let name = if what == "type" { n.strip_prefix("struct ").or(n.strip_prefix("enum ")).unwrap_or(n) } else { n };
        if !ident(name) {
            out.push(format!("`{}` cannot be the name of a {} in C", n, what));
        }
    }
    out
}
