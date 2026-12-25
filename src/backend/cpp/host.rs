//! The types that a header of the user's has already (`--types`, `crate::backend::host`).
//!
//! A value of a variant type is a pointer to a node in the arena, `const ast::Expr*`: a struct with a `std::variant` of the
//! constructors in one of its fields, or that itself. Records are structs held by value, as the generated ones. The header
//! comes before the parser's and knows nothing of it, so lists, strings and locations are changed to the host's where a
//! value is made, and back where one is read (`ty_host` and `ty_own`).

use super::types::{Cx, Kind};
use super::{cpp_lit, style::CppStyle, Emitter, KEYWORDS};
use crate::backend::host::{Host, Hosts};
use crate::elab::types::{Payload, Ty, TypeKind};
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::grammar::Grammar;
use crate::host::HostTypes;
use crate::ir::code::*;

#[derive(Default)]
pub struct CppHosts {
    pub all: Hosts,
    /// By type: whether the variant is in a field
    inside: Vec<bool>,
    /// By type: its namespace, as `::ast::`
    spaces: Vec<String>,
    loc_space: String,
}

fn space(s: Option<&String>) -> String {
    s.map_or("::".into(), |s| format!("::{}::", s))
}

fn names(table: &HostTypes, c: &Checked) -> Hosts {
    let mut out = Hosts::new(table, c, &CppStyle::new(c));
    // As the parser's own
    if let (Some(l), Some(t)) = (&mut out.loc, &table.loc) {
        l.name = t.name.host.clone().unwrap_or_else(|| "Loc".into());
    }
    out
}

/// The number of a constructor in the spec, whose alternative in the host's variant may have another; and the changes of values
const RUNTIME: &str = r#"
// Values of the types that the program has already (`--types`)
template <class T, class... C>
constexpr int ty_position() {
    int i = 0, r = -1;
    ((void)(std::is_same_v<T, C> ? (r = i) : 0, i++), ...);
    return r;
}
template <class... C>
struct TyCtors {
    template <class... A>
    static int of(const std::variant<A...>& v) {
        static constexpr int n[] = {ty_position<A, C...>()...};
        return n[v.index()];
    }
};
template <class T>
struct TyShape {
    static constexpr bool list = false, option = false;
};
template <class T>
struct TyShape<List<T>> {
    static constexpr bool list = true, option = false;
};
template <class T>
struct TyShape<std::optional<T>> {
    static constexpr bool list = false, option = true;
};
/// The parser's value as a field of type F
template <class F, class T>
F ty_host(const T& v) {
    if constexpr (std::is_same_v<F, T>) {
        return v;
    } else if constexpr (std::is_same_v<T, Loc>) {
        return ty_host_loc(v);
    } else if constexpr (TyShape<T>::list) {
        if constexpr (std::is_constructible_v<F, decltype(v.begin()), size_t>) {
            return F(v.begin(), v.size());
        } else {
            return F(v.begin(), v.end());
        }
    } else if constexpr (TyShape<T>::option) {
        if (!v) return F();
        return F(ty_host<typename F::value_type>(*v));
    } else if constexpr (std::is_same_v<T, std::string_view>) {
        return F(v);
    } else {
        return F{v};
    }
}
/// The host's value as a T of the parser
template <class T, class F>
decltype(auto) ty_own(const F& v) {
    if constexpr (std::is_same_v<F, T>) {
        return (v);
    } else if constexpr (std::is_same_v<T, Loc>) {
        return ty_own_loc(v);
    } else if constexpr (TyShape<T>::list) {
        return v.size() ? T(&*v.begin(), v.size()) : T();
    } else if constexpr (TyShape<T>::option) {
        return v ? T(ty_own<typename T::value_type>(*v)) : T();
    } else {
        static_assert(std::is_arithmetic_v<T> || std::is_same_v<T, std::string_view>, "this field must have the type of the parser's value");
        return T(v);
    }
}
"#;

impl CppHosts {
    pub fn new(c: &Checked) -> CppHosts {
        let Some(table) = &c.output.types else { return CppHosts::default() };
        CppHosts {
            all: names(table, c),
            inside: table.types.iter().map(|t| t.as_ref().is_some_and(|t| t.tag.is_some())).collect(),
            spaces: table.types.iter().map(|t| space(t.as_ref().and_then(|t| t.space.as_ref()))).collect(),
            loc_space: space(table.loc.as_ref().and_then(|t| t.space.as_ref())),
        }
    }

    pub fn get(&self, def: usize) -> Option<&Host> {
        self.all.get(def)
    }

    pub fn has_loc(&self) -> bool {
        self.all.loc.is_some()
    }

    pub fn apply(&self, names: &mut Names) {
        self.all.apply(names, |_, n| n.into(), |_, n| n.into());
        // The structs of constructors are beside the type; an enumerator is in it
        for ((h, s), n) in self.all.types.iter().zip(&self.spaces).zip(&mut names.types).filter(|((h, _), _)| h.is_some()) {
            n.name.insert_str(0, s);
            if !h.as_ref().is_some_and(|h| h.is_enum) {
                n.ctors.iter_mut().for_each(|c| c.name.insert_str(0, s));
            }
        }
    }

    /// The `std::variant` of the constructors of a value
    pub fn variant(&self, def: usize, x: &str) -> String {
        if self.inside[def] { format!("{}->{}", x, self.all.types[def].as_ref().expect("a type of the host").tag) } else { format!("*{}", x) }
    }

    /// The struct of a constructor of a value
    pub fn part(&self, def: usize, ctor: &str, x: &str) -> String {
        if self.inside[def] { format!("std::get_if<{}>(&{})", ctor, self.variant(def, x)) } else { format!("std::get_if<{}>({})", ctor, x) }
    }

    pub fn includes(&self) -> Vec<String> {
        self.all.modules.iter().map(|m| format!("#include \"{}\"", m)).collect()
    }
}

/// The function that makes a value of the host, of a record or with this constructor
pub fn make(x: &Cx, def: usize, ctor: Option<usize>) -> String {
    let name = &x.types().defs[def].name;
    ctor.map_or_else(|| format!("ty_make_{}", name), |k| format!("ty_make_{}_{}", name, k))
}

/// A part of a value of the host as the parser's
pub fn own(x: &Cx, t: TyId, part: String) -> String {
    match x.types().get(t) {
        Type::Named(_) => part,
        _ => format!("ty_own<{}>({})", x.ct(t), part),
    }
}

impl Emitter<'_> {
    fn hosts(&self) -> Vec<usize> {
        (0..self.x.types().defs.len()).filter(|i| self.x.host.get(*i).is_some()).collect()
    }

    /// The functions for S-expressions and copies must be known before the templates that use them: the host's types are in
    /// another namespace
    pub(super) fn host_first(&mut self) {
        let x = self.x;
        let hosts = self.hosts();
        if hosts.is_empty() && !x.host.has_loc() {
            return;
        }
        self.hl("class Arena;");
        for &i in &hosts {
            let v = x.param(x.def(i), "v");
            self.hl(format!("void ty_sexp(std::string& o, {});", v));
            self.hl(format!("{} ty_copy(Arena& a, {});", x.ct(x.def(i)), v));
            if x.kind(i) != Kind::Enum {
                self.hl(format!("bool ty_in(const Arena& a, {});", v));
            }
        }
        self.hl("");
    }

    pub(super) fn host_types(&mut self) {
        let x = self.x;
        if self.hosts().is_empty() && !x.host.has_loc() {
            return;
        }
        if let Some(l) = &x.host.all.loc {
            let (ty, f) = (format!("{}{}", x.host.loc_space, l.name), &l.fields);
            self.hl(format!("inline {} ty_host_loc(const Loc& l) {{", ty));
            self.hl(format!("    {} r{{}};", ty));
            for (f, from) in f.iter().zip(["start.line", "start.col", "end.line", "end.col"]) {
                self.hl(format!("    r.{} = static_cast<decltype(r.{})>(l.{});", f, f, from));
            }
            self.hl("    return r;\n}");
            self.hl("/// The host's locations have no offset: it is 0");
            self.hl(format!("inline Loc ty_own_loc(const {}& l) {{", ty));
            self.hl("    Loc r{};\n    r.start.offset = r.end.offset = 0;");
            for (f, to) in f.iter().zip(["start.line", "start.col", "end.line", "end.col"]) {
                self.hl(format!("    r.{} = static_cast<decltype(r.{})>(l.{});", to, to, f));
            }
            self.hl("    return r;\n}");
            self.hl("[[maybe_unused]] inline bool ty_same_place(const Loc& a, const Loc& b) { return a.start.line == b.start.line && a.start.col == b.start.col; }");
        } else {
            // (`ty_host` and `ty_own` name them)
            self.hl("inline Loc ty_host_loc(const Loc& l) { return l; }\ninline Loc ty_own_loc(const Loc& l) { return l; }");
        }
        self.hl(RUNTIME.trim_start_matches('\n'));
        for i in self.hosts().into_iter().filter(|i| x.kind(*i) == Kind::Record) {
            self.hl(format!("static_assert(std::is_trivially_copyable_v<{}>, \"the records in an arena must be trivially copyable\");", x.name(i)));
        }
        self.hl("");
    }

    /// The functions that make values, and those that `host_first` declares
    pub(super) fn host_impls(&mut self) {
        let x = self.x;
        for i in self.hosts() {
            let (d, h, names) = (&x.types().defs[i], x.host.get(i).expect("a type of the host"), &x.p.names.types[i]);
            let (tn, ty, v) = (x.name(i), x.ct(x.def(i)), x.param(x.def(i), "v"));
            // `x`: the struct to fill
            let fill = |fs: &[Field], fields: &[String]| -> Vec<String> {
                let set = |(k, (f, d)): (usize, (&String, &Field))| match x.types().get(d.ty) {
                    Type::Named(_) => format!("    x.{} = f{};", f, k),
                    _ => format!("    x.{} = ty_host<decltype(x.{})>(f{});", f, f, k),
                };
                fields.iter().zip(fs).enumerate().map(set).collect()
            };
            let params = |fs: &[Field]| fs.iter().enumerate().map(|(k, f)| x.param(f.ty, &format!("f{}", k))).collect::<Vec<_>>();
            let get = |f: &str, d: &Field| own(x, d.ty, format!("{}.{}", if x.kind(i) == Kind::Record { "v" } else { "(*c)" }, f));
            if let TypeDefKind::Record(fs) = &d.kind {
                self.line(format!("[[maybe_unused]] static {} {}({}) {{", tn, make(x, i, None), params(fs).join(", ")));
                self.line(format!("    {} x{{}};", tn));
                fill(fs, &names.record.fields).iter().for_each(|l| self.line(l));
                self.line("    return x;\n}\n");
                self.line(format!("void ty_sexp(std::string& o, {}) {{", v));
                self.line(format!("    o += {};", cpp_lit(&format!("{{{}", d.name))));
                for (f, fd) in names.record.fields.iter().zip(fs) {
                    self.line(format!("    o += {};", cpp_lit(&format!(" :{} ", fd.name.as_deref().expect("a name")))));
                    self.line(format!("    ty_sexp(o, {});", get(f, fd)));
                }
                self.line("    o += '}';\n}\n");
                let copies: Vec<String> = names.record.fields.iter().zip(fs).map(|(f, d)| format!("ty_copy(a, {})", get(f, d))).collect();
                self.line(format!("{} ty_copy(Arena& a, {}) {{ return {}({}); }}\n", ty, v, make(x, i, None), copies.join(", ")));
                let inside: Vec<String> = names.record.fields.iter().zip(fs).map(|(f, d)| format!("ty_in(a, {})", get(f, d))).collect();
                self.line(format!("bool ty_in(const Arena& a, {}) {{ return {}; }}\n", v, inside.join(" && ")));
                continue;
            }
            let ctors: Vec<_> = names.ctors.iter().zip(x.types().ctors(i)).enumerate().collect();
            self.line(format!("void ty_sexp(std::string& o, {}) {{", v));
            if d.is_enum {
                self.line("    switch (v) {");
                for (k, (_, c)) in ctors {
                    self.line(format!("    case {}: o += {}; return;", x.ctor(i, k), cpp_lit(&c.name)));
                }
                self.line("    }\n}\n");
                self.line(format!("{} ty_copy(Arena&, {}) {{ return v; }}\n", ty, v));
                continue;
            }
            let mut copy = vec![];
            for (_, (n, c)) in &ctors {
                self.line(format!("    if (auto* c = {}) {{", x.host.part(i, &n.name, "v")));
                self.line("        (void)c;");
                self.line(format!("        o += {};", cpp_lit(&if c.fields.is_empty() { c.name.clone() } else { format!("({}", c.name) })));
                for (f, fd) in n.fields.iter().zip(&c.fields) {
                    self.line(format!("        o += {};", cpp_lit(&fd.name.as_ref().map_or(" ".into(), |n| format!(" :{} ", n)))));
                    self.line(format!("        ty_sexp(o, {});", get(f, fd)));
                }
                if !c.fields.is_empty() {
                    self.line("        o += ')';");
                }
                self.line("    }");
            }
            self.line("}\n");
            for (k, (n, c)) in &ctors {
                let loc = if h.loc.is_some() { "const Loc& loc" } else { "const Loc&" };
                let ps = [vec!["Arena& a".into(), loc.into()], params(&c.fields)].concat();
                self.line(format!("[[maybe_unused]] static {} {}({}) {{", ty, make(x, i, Some(*k)), ps.join(", ")));
                self.line(format!("    {} x{{}};", n.name));
                fill(&c.fields, &n.fields).iter().for_each(|l| self.line(l));
                if x.host.inside[i] {
                    self.line(format!("    auto* n = a.make<{}>();\n    n->{} = std::move(x);", tn, h.tag));
                    h.loc.iter().for_each(|l| self.line(format!("    n->{} = ty_host_loc(loc);", l)));
                } else {
                    self.line(format!("    auto* n = a.make<{}>(std::move(x));", tn));
                }
                self.line("    return n;\n}\n");
                let loc = h.loc.as_ref().map_or("NO_LOC".into(), |l| format!("ty_own_loc(v->{})", l));
                let args = [vec!["a".into(), loc], n.fields.iter().zip(&c.fields).map(|(f, d)| format!("ty_copy(a, {})", get(f, d))).collect()].concat();
                copy.push(format!("    if (auto* c = {}) {{\n        (void)c;\n        return {}({});\n    }}", x.host.part(i, &n.name, "v"), make(x, i, Some(*k)), args.join(", ")));
            }
            self.line(format!("{} ty_copy(Arena& a, {}) {{\n    if (!v) return v;", ty, v));
            copy.iter().for_each(|l| self.line(l));
            self.line("    return v;\n}\n");
            self.line(format!("bool ty_in(const Arena& a, {}) {{ return !v || a.contains(v); }}\n", v));
            self.line(format!("[[maybe_unused]] static {} ty_at(Arena& a, const Loc& loc, {}) {{", ty, v));
            match &h.loc {
                Some(l) => self.line(format!("    auto* n = a.make<{}>(*v);\n    n->{} = ty_host_loc(loc);\n    return n;\n}}\n", tn, l)),
                None => self.line("    (void)a, (void)loc;\n    return v;\n}\n"),
            }
            let all: Vec<&str> = names.ctors.iter().map(|n| &n.name[..]).collect();
            self.line(format!("[[maybe_unused]] static int ty_ctor({}) {{ return TyCtors<{}>::of({}); }}\n", v, all.join(", "), x.host.variant(i, "v")));
        }
    }
}

/// Lists and maps in what is not changed to the host's
fn unknown(table: &HostTypes, c: &Checked) -> Vec<String> {
    fn bad(t: &Ty, inside: bool) -> Option<&'static str> {
        match t {
            Ty::Map(..) => Some("a map"),
            Ty::List(_) if inside => Some("a list in a list or tuple"),
            Ty::List(x) => bad(x, true),
            Ty::Option(x) => bad(x, inside),
            Ty::Tuple(xs) => xs.iter().find_map(|x| bad(x, true)),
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
            out.push(format!("`{}` has {}, which the types of a table cannot have in C++", d.name, what));
        }
    }
    out
}

/// What this backend cannot do with the table
pub fn problems(c: &Checked, g: &Grammar) -> Vec<String> {
    let Some(table) = &c.output.types else { return vec![] };
    let code = crate::lower::lower(c, g, false);
    let mut out = crate::backend::host::problems(table, c, &code, "C++", "by kind at loc");
    out.extend(crate::backend::host::generated_only(table, c, "C++"));
    out.extend(unknown(table, c));
    let ident = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !KEYWORDS.contains(&s);
    let hosts = names(table, c);
    for m in hosts.modules.iter().filter(|m| m.is_empty() || m.contains(['"', '\n', '\\', '<', '>'])) {
        out.push(format!("`{}` is not the name of a header", m));
    }
    let mut spaces: Vec<&String> = table.types.iter().flatten().chain(&table.loc).filter_map(|t| t.space.as_ref()).collect();
    spaces.dedup();
    for s in spaces.into_iter().filter(|s| !s.split("::").all(ident)) {
        out.push(format!("`{}` cannot be the name of a namespace in C++", s));
    }
    let tags = table.types.iter().flatten().filter_map(|t| t.tag.as_ref()?.host.as_deref()).map(|n| ("field", n));
    for (what, n) in hosts.names().into_iter().map(|(what, n, _)| (what, n)).chain(tags) {
        // (A type can be in a class: `Expr::Num`)
        if !(ident(n) || what != "field" && n.split("::").all(ident)) {
            out.push(format!("`{}` cannot be the name of a {} in C++", n, what));
        }
    }
    out
}
