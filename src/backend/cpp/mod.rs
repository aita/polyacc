//! C++ backend: generates a header (`<name>.hpp`) and a source file (`<name>.cpp`) in C++17, using the
//! standard library only.
//!
//! Everything is in `namespace <name>`, the runtime included (each parser carries its own copy, so
//! several parsers can be linked into one program). The parse functions take an `Arena&` from the
//! caller and everything they make lives in it: variant types are handle classes holding a pointer
//! to an immutable node (a `std::variant` of one struct per constructor, `Expr::Binop`, and the
//! node's location), lists are `List<T>` (a slice of an array in the arena), strings
//! `std::string_view`s of it; nothing is reference-counted. `to_owned` copies a value into an
//! `Owned<T>` with an arena of its own. Types with only nullary constructors are `enum class`es,
//! records plain structs (held by value), options `std::optional`, tuples `std::tuple` and `int`
//! is `int64_t`. The parse functions return `Result<T, SyntaxError>` instead of throwing; the
//! `parse_*_or_throw` variants throw `ParseError`.
//!
//! Actions are generated like the C backend's: expressions whose evaluation needs statements (calls,
//! matches, errors) are lifted into statements, so every call is made in the order the other
//! languages make it, and an error returns `false` from the action with the message in the context.

use super::layout::CTables;
use super::{camel_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::{assign_arms, tail_arms, Arm, Body, Tail};
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert};
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

pub mod style;

const RUNTIME_HPP: &str = include_str!("runtime.hpp");
const RUNTIME_API_HPP: &str = include_str!("runtime_api.hpp");
const RUNTIME_CPP: &str = include_str!("runtime.cpp");
/// With `#[glr]`: members of `Arena`
const ARENA_GLR: &str = "    /// How much work a parse into this arena may take if the input is ambiguous: this many
    /// reductions for each token read, and for 1000 more (0: no limit; default 200). An input that
    /// takes more is an error.
    void set_glr_limit(size_t reductions) { glr_limit_ = reductions; }
    size_t glr_limit() const { return glr_limit_; }
";

/// C++ keywords, standard macros and names the generated code uses unqualified, which generated
/// identifiers must avoid.
const KEYWORDS: &[&str] = &[
    "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand", "bitor", "bool", "break", "case", "catch", "char", "char8_t",
    "char16_t", "char32_t", "class", "compl", "concept", "const", "consteval", "constexpr", "constinit", "const_cast", "continue",
    "co_await", "co_return", "co_yield", "decltype", "default", "delete", "do", "double", "dynamic_cast", "else", "enum",
    "explicit", "export", "extern", "false", "float", "for", "friend", "goto", "if", "inline", "int", "long", "mutable",
    "namespace", "new", "noexcept", "not", "not_eq", "nullptr", "operator", "or", "or_eq", "private", "protected", "public",
    "register", "reinterpret_cast", "requires", "return", "short", "signed", "sizeof", "static", "static_assert", "static_cast",
    "struct", "switch", "template", "this", "thread_local", "throw", "true", "try", "typedef", "typeid", "typename", "union",
    "unsigned", "using", "virtual", "void", "volatile", "wchar_t", "while", "xor", "xor_eq", "final", "override", "import",
    "module", "std", "NULL", "EOF", "errno", "assert", "offsetof", "stdin", "stdout", "stderr", "INFINITY", "NAN", "int64_t",
    "uint64_t", "int32_t", "uint32_t", "uint16_t", "uint8_t", "size_t", "INT64_C", "INT64_MAX", "INT64_MIN", "SIZE_MAX",
    "LONG_MIN", "main", "linux", "unix", "major", "minor", "makedev", "isnan", "isinf", "POLYACC_NS",
];

/// Names used by the generated action functions.
const LOCALS: &[&str] = &["cx", "v_", "l_", "loc_", "out", "r_", "x_"];

/// Constructs that cannot be represented in C++: records that contain themselves by value
/// (through options or tuples; through lists and variants is fine).
pub fn unsupported(c: &Checked, _g: &Grammar) -> Vec<String> {
    let effects = super::effects_unsupported(c, "C++");
    if !effects.is_empty() {
        return effects;
    }
    match record_order(c) {
        Ok(_) => vec![],
        Err(cycle) => vec![format!(
            "the C++ backend holds records by value, so record `{}` cannot contain itself through options or tuples (wrap it in a variant or a list)",
            cycle
        )],
    }
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> Vec<OutputFile> {
    let names = Names::new(c, g);
    let mut e = Emitter { c, g, v, n: &names, tables: CTables::new(c, g, v), h: String::new(), out: String::new() };
    e.emit_all();
    let base = file_base(&c.name);
    vec![OutputFile { path: format!("{}.hpp", base), contents: e.h }, OutputFile { path: format!("{}.cpp", base), contents: e.out }]
}

pub fn file_base(grammar: &str) -> String {
    crate::backend::c::file_base(grammar)
}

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
fn record_order(c: &Checked) -> Result<Vec<TypeId>, String> {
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

/// Identifiers that occur in the runtime.
fn runtime_names() -> HashSet<String> {
    let mut out = HashSet::new();
    for src in [RUNTIME_HPP, RUNTIME_API_HPP, RUNTIME_CPP] {
        let mut cur = String::new();
        // Without comments and strings
        let code: String = src
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .map(|l| l.split('"').step_by(2).collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join("\n");
        for ch in code.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                cur.push(ch);
            } else {
                if !cur.is_empty() && !cur.starts_with(|c: char| c.is_ascii_digit()) {
                    out.insert(cur.clone());
                }
                cur.clear();
            }
        }
    }
    out
}

// ---------------- Names ----------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Enum,
    Variant,
    Record,
    SyntaxError,
    Pending,
}

struct Names {
    /// The namespace
    ns: String,
    /// TypeId -> C++ type name (unqualified)
    ty: Vec<String>,
    kinds: Vec<Kind>,
    /// (TypeId, constructor) -> nested struct (variants) or enumerator (enums)
    ctor: HashMap<(TypeId, usize), String>,
    /// Token kind constants
    term: Vec<String>,
    /// extern -> method of `Externs`
    externs: Vec<String>,
    /// For each feature: its field, and for an enumerated one its enum type and enumerators
    feature_field: Vec<String>,
    feature_enum: Vec<(String, Vec<String>)>,
    /// From `crate::emit`: the names of externs, features, levels and start rules
    public: crate::emit::Names,
    taken: HashSet<String>,
}

fn ident(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{}", s)
    } else {
        s
    }
}

/// A field or method name: the spec's name, with `_` appended to C++ keywords and reserved names.
fn field(name: &str) -> String {
    let f = ident(name);
    if KEYWORDS.contains(&f.as_str()) || f.starts_with("ty_") || f.contains("__") {
        format!("{}_", f)
    } else {
        f
    }
}

/// The methods of `Features` that set one: no field can have such a name
fn feature_setters(c: &Checked) -> HashSet<String> {
    c.features.iter().map(|f| format!("with_{}", field(&f.name))).collect()
}

impl Names {
    fn new(c: &Checked, g: &Grammar) -> Names {
        let mut taken = runtime_names();
        taken.extend(KEYWORDS.iter().map(|s| s.to_string()));
        for s in ["Value", "Externs", "Features", "Levels", "DIAGNOSTICS", "diagnostic_index", "diagnostic_info", "tokenize", "Kind", "TyNode"] {
            taken.insert(s.to_string());
        }
        let mut ns = ident(&file_base(&c.name));
        if KEYWORDS.contains(&ns.as_str()) || ns.starts_with("ty_") {
            ns.push('_');
        }
        let mut n = Names {
            ns,
            ty: vec![],
            kinds: vec![],
            ctor: HashMap::new(),
            term: vec![],
            externs: vec![],
            feature_field: vec![],
            feature_enum: vec![],
            public: Default::default(),
            taken,
        };
        for t in terminal_idents(g, c) {
            let name = n.claim(format!("TOK_{}", t));
            n.term.push(name);
        }
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type {
                n.kinds.push(Kind::SyntaxError);
                n.ty.push("ErrorValue".into());
                continue;
            }
            let kind = match &d.kind {
                TypeKind::Variant(_) if d.is_enum() => Kind::Enum,
                TypeKind::Variant(_) => Kind::Variant,
                TypeKind::Record(_) => Kind::Record,
                TypeKind::Pending => Kind::Pending,
            };
            n.kinds.push(kind);
            let tn = n.claim(ident(&d.name));
            if let TypeKind::Variant(cs) = &d.kind {
                // Constructors are scoped in their type: they only avoid its other members
                let mut local: HashSet<String> = KEYWORDS.iter().map(|s| s.to_string()).collect();
                for s in [tn.as_str(), "Kind", "TyNode", "Arena", "kind", "loc", "is", "as", "get_if", "index", "with_loc", "node_"] {
                    local.insert(s.to_string());
                }
                for (k, ct) in cs.iter().enumerate() {
                    let mut name = ident(&ct.name);
                    while local.contains(&name) {
                        name.push('_');
                    }
                    local.insert(name.clone());
                    n.ctor.insert((id, k), name);
                }
            }
            n.ty.push(tn);
        }
        let mut seen: HashSet<String> = ["Externs"].iter().map(|s| s.to_string()).collect();
        for x in &c.externs {
            let mut f = field(&x.name);
            while !seen.insert(f.clone()) {
                f.push('_');
            }
            n.externs.push(f);
        }
        let mut seen = feature_setters(c);
        for f in &c.features {
            let mut fl = field(&f.name);
            while !seen.insert(fl.clone()) {
                fl.push('_');
            }
            n.feature_field.push(fl);
            if f.is_bool() {
                n.feature_enum.push((String::new(), vec![]));
                continue;
            }
            let t = n.claim(camel_case(&ident(&f.name)));
            let mut local: HashSet<String> = KEYWORDS.iter().map(|s| s.to_string()).collect();
            let vs = f
                .values
                .iter()
                .map(|v| {
                    let mut name = camel_case(&ident(v));
                    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
                        name = format!("V{}", name);
                    }
                    while local.contains(&name) {
                        name.push('_');
                    }
                    local.insert(name.clone());
                    name
                })
                .collect();
            n.feature_enum.push((t, vs));
        }
        n.public = crate::emit::names(c, g, &style::CppStyle::new(c));
        n
    }

    fn claim(&mut self, base: String) -> String {
        let mut cand = base;
        while self.taken.contains(&cand) {
            cand.push('_');
        }
        self.taken.insert(cand.clone());
        cand
    }

    fn kind(&self, id: TypeId) -> Kind {
        self.kinds[id.0 as usize]
    }

    fn ctor_fields(c: &Checked, ty: TypeId, k: usize) -> Vec<String> {
        match &c.types.ctor(ty, k).payload {
            Payload::None => vec![],
            Payload::Tuple(ts) => (0..ts.len()).map(|i| format!("f{}", i)).collect(),
            Payload::Record(fs) => crate::emit::field_names(fs, true, |f, _, _| field(f)),
        }
    }

    /// Index of a constructor's user `loc: loc` field, if any (it becomes the node's location).
    fn ctor_user_loc(c: &Checked, ty: TypeId, k: usize) -> Option<usize> {
        if let Payload::Record(fs) = &c.types.ctor(ty, k).payload {
            return fs.iter().position(|f| f.name == "loc" && f.ty == Ty::Loc);
        }
        None
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        crate::emit::field_names(c.types.record_fields(ty).unwrap(), false, |f, _, _| field(f))
    }

    /// The C++ type of a value; with `q`, names of the namespace are qualified (for class scopes,
    /// where a constructor's struct may hide them).
    fn ct_q(&self, t: &Ty, q: bool) -> String {
        let p = if q { format!("::{}::", self.ns) } else { String::new() };
        match t {
            Ty::Int => "int64_t".into(),
            Ty::Float => "double".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "std::string_view".into(),
            Ty::Loc => format!("{}Loc", p),
            Ty::Unit | Ty::Var(_) | Ty::Error => format!("{}Unit", p),
            Ty::Named(id) => format!("{}{}", p, self.ty[id.0 as usize]),
            Ty::List(x) => format!("{}List<{}>", p, self.ct_q(x, q)),
            Ty::Option(x) => format!("std::optional<{}>", self.ct_q(x, q)),
            Ty::Map(k, v) => format!("{}Map<{}, {}>", p, self.ct_q(k, q), self.ct_q(v, q)),
            Ty::Tuple(ts) => format!("std::tuple<{}>", ts.iter().map(|t| self.ct_q(t, q)).collect::<Vec<_>>().join(", ")),
        }
    }

    fn ct(&self, t: &Ty) -> String {
        self.ct_q(t, false)
    }

    /// Whether values of the type are passed by value (rather than by const reference).
    fn scalar(&self, t: &Ty) -> bool {
        match t {
            Ty::Int | Ty::Float | Ty::Bool | Ty::String | Ty::Loc | Ty::Unit | Ty::Var(_) | Ty::Error => true,
            Ty::Named(id) => self.kind(*id) == Kind::Enum,
            _ => false,
        }
    }

    /// A parameter of type t.
    fn param(&self, t: &Ty, name: &str) -> String {
        if self.scalar(t) {
            format!("{} {}", self.ct(t), name)
        } else {
            format!("const {}& {}", self.ct(t), name)
        }
    }

    /// The type of the diagnostics of the reports (`Unit` without `diagnostic` declarations).
    fn diag(&self, c: &Checked) -> String {
        match c.diagnostic_type {
            Some(dt) => self.ty[dt.0 as usize].clone(),
            None => "Unit".into(),
        }
    }
}

/// A C++ string literal (as `std::string` if it holds a NUL byte).
fn cpp_lit(s: &str) -> String {
    crate::backend::c::c_str(s)
}

/// An expression of type `std::string_view` (a literal: static storage, no arena needed).
fn cpp_string(s: &str) -> String {
    if s.is_empty() {
        "std::string_view()".into()
    } else {
        format!("std::string_view({}, {})", cpp_lit(s), s.len())
    }
}

/// Text safe inside a C++ comment.
fn comment(s: &str) -> String {
    s.replace("*/", "* /").replace('\n', " ").replace('\\', "\\ ")
}

fn cpp_float(f: f64) -> String {
    if f.is_nan() {
        return "std::numeric_limits<double>::quiet_NaN()".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "std::numeric_limits<double>::infinity()".into() } else { "(-std::numeric_limits<double>::infinity())".into() };
    }
    let s = format!("{:?}", f);
    let s = if s.contains('.') || s.contains('e') { s } else { format!("{}.0", s) };
    if f < 0.0 || s.starts_with('-') {
        format!("({})", s)
    } else {
        s
    }
}

fn cpp_int(n: i64) -> String {
    if n == i64::MIN {
        "INT64_MIN".into()
    } else if n < 0 {
        format!("(-INT64_C({}))", -n)
    } else {
        format!("INT64_C({})", n)
    }
}

fn is_simple(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn paren(s: &str) -> String {
    if is_simple(s) {
        s.to_string()
    } else {
        format!("({})", s)
    }
}

/// An `if` condition without redundant outer parentheses.
fn if_cond(s: &str) -> String {
    if s.starts_with('(') && s.ends_with(')') {
        let inner = &s[1..s.len() - 1];
        let mut depth = 0i32;
        for ch in inner.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return s.to_string();
                    }
                }
                _ => {}
            }
        }
        if depth == 0 && !inner.contains('"') {
            return inner.to_string();
        }
    }
    s.to_string()
}

// ---------------- Whole output ----------------

struct Emitter<'a> {
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    n: &'a Names,
    tables: CTables,
    /// header
    h: String,
    /// source
    out: String,
}

impl<'a> Emitter<'a> {
    fn hl(&mut self, s: impl AsRef<str>) {
        self.h.push_str(s.as_ref());
        self.h.push('\n');
    }

    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    fn ct(&self, t: &Ty) -> String {
        self.n.ct(t)
    }

    fn has_ext(&self) -> bool {
        !self.c.externs.is_empty()
    }

    fn emit_all(&mut self) {
        let c = self.c;
        let n = self.n;
        let guard = format!("POLYACC_{}_HPP_INCLUDED", n.ns.to_ascii_uppercase());
        self.hl(crate::emit::line_header(&c.name, "// "));
        self.hl(format!("#ifndef {}", guard));
        self.hl(format!("#define {}", guard));
        self.hl("");
        for inc in ["algorithm", "atomic", "cassert", "cstddef", "cstdint", "cstdlib", "cstring", "initializer_list", "new", "type_traits", "memory", "optional", "ostream", "stdexcept", "string", "string_view", "tuple", "unordered_map", "utility", "variant", "vector"] {
            self.hl(format!("#include <{}>", inc));
        }
        self.hl("");
        self.hl(format!("namespace {} {{", n.ns));
        self.hl("");
        self.h.push_str(&RUNTIME_HPP.replace("POLYACC_NS", &n.ns).replace("    // @GLR@\n", if self.c.glr { ARENA_GLR } else { "" }));
        self.hl("");
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.value_type();
        self.h.push_str(RUNTIME_API_HPP);
        self.hl("");

        self.line(crate::emit::line_header(&c.name, "// "));
        self.line(format!("#include \"{}.hpp\"", file_base(&c.name)));
        self.line("");
        for inc in ["algorithm", "chrono", "climits", "cmath", "cstdio", "cstdlib", "cstring", "deque", "limits", "random"] {
            self.line(format!("#include <{}>", inc));
        }
        self.line("");
        self.line(format!("namespace {} {{", n.ns));
        self.line("");
        self.line("// Number types of the tables");
        for l in self.tables.types() {
            self.line(l);
        }
        self.line("");
        // Internal helpers may be unused by a given grammar
        for l in RUNTIME_CPP.lines() {
            if l.starts_with("static ") && l.contains('(') {
                self.line(format!("[[maybe_unused]] {}", l));
            } else {
                self.line(l);
            }
        }
        self.line("");
        self.type_impls();
        self.actions_and_tables();
        self.lexer();
        self.sexp();
        self.api();
        self.line(format!("}} // namespace {}", n.ns));

        self.hl(format!("}} // namespace {}", n.ns));
        self.hl("");
        self.hl(format!("#endif // {}", guard));
    }

    fn token_kinds(&mut self) {
        self.hl("// Token kinds (Token::kind).");
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = comment(&self.g.terminals[i].name);
            self.hl(format!("inline constexpr int {} = {}; // {}", name, i, disp));
        }
        self.hl("");
    }

    fn types(&mut self) {
        let c = self.c;
        let n = self.n;
        let ns = n.ns.clone();
        // Forward declarations and enums
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            match n.kinds[i] {
                Kind::Variant => self.hl(format!("class {};", n.ty[i])),
                Kind::Record => self.hl(format!("struct {};", n.ty[i])),
                Kind::Enum => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let ks: Vec<String> = (0..cs.len()).map(|k| n.ctor[&(id, k)].clone()).collect();
                    self.hl(format!("/// The enum `{}`.", d.name));
                    self.hl(format!("enum class {} {{ {} }};", n.ty[i], ks.join(", ")));
                }
                _ => {}
            }
        }
        self.hl("");
        // Variant handles
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let (TypeKind::Variant(cs), Kind::Variant) = (&d.kind, n.kinds[i]) else { continue };
            let tn = n.ty[i].clone();
            let ctors: Vec<String> = (0..cs.len()).map(|k| n.ctor[&(id, k)].clone()).collect();
            self.hl(format!("/// The variant type `{}`: a pointer to an immutable node in an arena, holding one of the", d.name));
            self.hl("/// constructors' structs (`kind()`) and the source range it was built from (`loc()`; the");
            self.hl("/// constructor's `loc` field if it has one). Test it with `is<C>()`, `get_if<C>()`, `as<C>()` or");
            self.hl("/// `std::visit(f, v.kind())`. Copies are free; a default-constructed value is empty (a placeholder).");
            self.hl(format!("class {} {{", tn));
            self.hl("public:");
            for (k, ct) in cs.iter().enumerate() {
                self.hl(format!("    struct {}; // {}", ctors[k], ct.name));
            }
            self.hl(format!("    using Kind = std::variant<{}>;", ctors.join(", ")));
            self.hl("");
            self.hl(format!("    {}() = default;", tn));
            for (k, ct) in cs.iter().enumerate() {
                if Names::ctor_user_loc(c, id, k).is_some() {
                    self.hl(format!("    /// `{}` (located at its `loc` field).", ct.name));
                    self.hl(format!("    {}(::{}::Arena& a, {} c);", tn, ns, ctors[k]));
                } else {
                    self.hl(format!("    {}(::{}::Arena& a, {} c, ::{}::Loc loc = ::{}::NO_LOC);", tn, ns, ctors[k], ns, ns));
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
        let order = record_order(c).unwrap_or_default();
        for id in order {
            let i = id.0 as usize;
            let d = &c.types.decls[i];
            let TypeKind::Record(fs) = &d.kind else { continue };
            self.hl(format!("/// The record type `{}`.", d.name));
            self.hl(format!("struct {} {{", n.ty[i]));
            for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                self.hl(format!("    {} {}{};", n.ct_q(&fd.ty, true), f, if n.scalar(&fd.ty) { "{}" } else { "" }));
            }
            self.hl("};");
            self.hl("");
        }
        // Constructors' structs and nodes
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let (TypeKind::Variant(cs), Kind::Variant) = (&d.kind, n.kinds[i]) else { continue };
            let tn = n.ty[i].clone();
            for (k, ct) in cs.iter().enumerate() {
                let fields = Names::ctor_fields(c, id, k);
                let tys = ct.payload.tys();
                if fields.is_empty() {
                    self.hl(format!("struct {}::{} {{}};", tn, n.ctor[&(id, k)]));
                    continue;
                }
                self.hl(format!("struct {}::{} {{", tn, n.ctor[&(id, k)]));
                for (f, t) in fields.iter().zip(&tys) {
                    self.hl(format!("    {} {}{};", n.ct_q(t, true), f, if n.scalar(t) { "{}" } else { "" }));
                }
                self.hl("};");
            }
            self.hl(format!("struct {}::TyNode {{", tn));
            self.hl("    Kind kind;");
            self.hl(format!("    ::{}::Loc loc;", ns));
            self.hl("};");
            for (k, _) in cs.iter().enumerate() {
                let cn = &n.ctor[&(id, k)];
                match Names::ctor_user_loc(c, id, k) {
                    Some(j) => {
                        let f = &Names::ctor_fields(c, id, k)[j];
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
            let own: Vec<(usize, usize)> = (0..cs.len()).filter_map(|k| Names::ctor_user_loc(c, id, k).map(|j| (k, j))).collect();
            if own.is_empty() {
                self.hl("    r.node_ = a.make<TyNode>(node_->kind, loc);");
            } else {
                self.hl("    Kind ty_k = node_->kind;");
                for (k, j) in own {
                    let f = &Names::ctor_fields(c, id, k)[j];
                    self.hl(format!("    if (auto* ty_c = std::get_if<{}>(&ty_k)) ty_c->{} = loc;", n.ctor[&(id, k)], f));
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
        for (i, d) in c.types.decls.iter().enumerate() {
            if matches!(d.kind, TypeKind::Pending) || TypeId(i as u32) == c.syntax_error_type {
                continue;
            }
            let t = Ty::Named(TypeId(i as u32));
            self.hl(format!("void ty_sexp(std::string& o, {});", n.param(&t, "v")));
            self.hl(format!("{} ty_copy(Arena& a, {});", n.ct(&t), n.param(&t, "v")));
            // (The template for enums serves the types without a payload)
            match n.kinds[i] {
                Kind::Variant => self.hl(format!("inline bool ty_in(const Arena& a, {}) {{ return v.ty_in_arena(a); }}", n.param(&t, "v"))),
                Kind::Record => {
                    let parts: Vec<String> = Names::record_fields(c, TypeId(i as u32)).iter().map(|f| format!("ty_in(a, v.{})", f)).collect();
                    let (all, unused) = if parts.is_empty() { ("true".to_string(), "(void)a, (void)v; ") } else { (parts.join(" && "), "") };
                    records_in.push(format!("inline bool ty_in(const Arena& a, {}) {{ {}return {}; }}", n.param(&t, "v"), unused, all));
                    self.hl(format!("bool ty_in(const Arena& a, {});", n.param(&t, "v")));
                }
                _ => {}
            }
        }
        records_in.iter().for_each(|l| self.hl(l));
        self.hl("");
    }

    /// The table of the spec's `diagnostic` declarations, the functions that look a diagnostic up
    /// in it, and `Levels`, the levels the parse functions report diagnostics at instead of those
    /// the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let n = self.n;
        let Some(dt) = c.diagnostic_type else { return };
        let dn = n.ty[dt.0 as usize].clone();
        self.hl("/// The spec's `diagnostic` declarations, in order: code (\"\" if none) and name.");
        self.hl(format!("inline constexpr DiagnosticInfo DIAGNOSTICS[{}] = {{", c.diagnostics.len()));
        for d in &c.diagnostics {
            self.hl(format!("    {{{}, {}}},", cpp_lit(d.code.as_deref().unwrap_or("")), cpp_lit(&d.kebab())));
        }
        self.hl("};");
        self.hl("");
        self.hl("/// A diagnostic's index in `DIAGNOSTICS`.");
        self.hl(format!("inline size_t diagnostic_index(const {}& d) {{", dn));
        self.hl("    switch (d.index()) {");
        for (i, d) in c.diagnostics.iter().enumerate() {
            self.hl(format!("    case {}: return {};", d.ctor, i));
        }
        self.hl("    }");
        self.hl("    return 0;");
        self.hl("}");
        self.hl("");
        self.hl("/// A diagnostic's declaration: its code and name.");
        self.hl(format!("inline const DiagnosticInfo& diagnostic_info(const {}& d) {{ return DIAGNOSTICS[diagnostic_index(d)]; }}", dn));
        self.hl("");
        self.hl("/// The level each diagnostic is reported at; nothing (the default) keeps the level the check");
        self.hl("/// function reports it at, and `Level::None` drops it.");
        self.hl("struct Levels {");
        let fields = self.n.public.level_fields.clone();
        for f in &fields {
            self.hl(format!("    std::optional<Level> {};", f));
        }
        self.hl("");
        self.hl("    /// The level of the diagnostic with this index in `DIAGNOSTICS`, if it is set.");
        self.hl("    std::optional<Level> get(size_t index) const {");
        self.hl("        switch (index) {");
        for (i, f) in fields.iter().enumerate() {
            self.hl(format!("        case {}: return {};", i, f));
        }
        self.hl("        }");
        self.hl("        return std::nullopt;");
        self.hl("    }");
        self.hl("");
        self.hl("    /// Set the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`);");
        self.hl("    /// false if there is none.");
        self.hl("    bool set(std::string_view name_or_code, Level level) {");
        for (d, f) in c.diagnostics.iter().zip(&fields) {
            let mut conds = vec![format!("name_or_code == {}", cpp_lit(&d.kebab()))];
            conds.extend(d.code.iter().map(|x| format!("name_or_code == {}", cpp_lit(x))));
            self.hl(format!("        if ({}) {{", conds.join(" || ")));
            self.hl(format!("            {} = level;", f));
            self.hl("            return true;");
            self.hl("        }");
        }
        self.hl("        return false;");
        self.hl("    }");
        self.hl("};");
        self.hl("");
    }

    fn features(&mut self) {
        let c = self.c;
        let n = self.n;
        if c.features.is_empty() {
            return;
        }
        for (f, (t, vs)) in c.features.iter().zip(&n.feature_enum) {
            if f.is_bool() {
                continue;
            }
            self.hl(format!("/// Values of feature `{}`, in order.", f.name));
            self.hl(format!("enum class {} {{ {} }};", t, vs.join(", ")));
            self.hl("");
        }
        self.hl("/// Which grammar the parser accepts: the spec's `feature` declarations. `Features()` is the");
        self.hl("/// defaults; `Features().with_x(...)` sets one.");
        self.hl("struct Features {");
        for (k, (f, (t, vs))) in c.features.iter().zip(&n.feature_enum).enumerate() {
            let fl = &n.feature_field[k];
            if f.is_bool() {
                self.hl(format!("    bool {} = false;", fl));
            } else {
                self.hl(format!("    {} {} = {}::{};", t, fl, t, vs[0]));
            }
        }
        self.hl("");
        for (k, (f, (t, _))) in c.features.iter().zip(&n.feature_enum).enumerate() {
            let fl = &n.feature_field[k];
            let (ty, def) = if f.is_bool() { ("bool".to_string(), " = true") } else { (t.clone(), "") };
            self.hl(format!("    Features with_{}({} v{}) const {{", fl, ty, def));
            self.hl("        Features f = *this;");
            self.hl(format!("        f.{} = v;", fl));
            self.hl("        return f;");
            self.hl("    }");
        }
        // Setting a feature by its spec name and value name, as `polyacc run --feature` does
        self.hl("    /// Set a feature by name (`set(\"std\", \"c11\")`, `set(\"gnu\", \"true\")`); false if the name or value is unknown.");
        self.hl("    bool set(std::string_view name, std::string_view value) {");
        for (k, (f, (t, vs))) in c.features.iter().zip(&n.feature_enum).enumerate() {
            let fl = &n.feature_field[k];
            self.hl(format!("        if (name == {}) {{", cpp_lit(&f.name)));
            if f.is_bool() {
                self.hl("            if (value != \"true\" && value != \"false\") return false;");
                self.hl(format!("            {} = value == \"true\";", fl));
                self.hl("            return true;");
            } else {
                for (v, cv) in f.values.iter().zip(vs) {
                    self.hl(format!("            if (value == {}) {{", cpp_lit(v)));
                    self.hl(format!("                {} = {}::{};", fl, t, cv));
                    self.hl("                return true;");
                    self.hl("            }");
                }
                self.hl("            return false;");
            }
            self.hl("        }");
        }
        if c.features.is_empty() {
            self.hl("        (void)name;");
            self.hl("        (void)value;");
        }
        self.hl("        return false;");
        self.hl("    }");
        self.hl("};");
        self.hl("");
    }

    fn externs(&mut self) {
        let c = self.c;
        let n = self.n;
        if c.externs.is_empty() {
            self.hl("/// The grammar declares no extern functions.");
            self.hl("class Externs {");
            self.hl("public:");
            self.hl("    virtual ~Externs() = default;");
            self.hl("};");
            self.hl("");
            return;
        }
        self.hl("/// The extern functions declared in the grammar. Returning `err(message)` reports an error at");
        self.hl("/// the rule being reduced (or, for a token's conversion, at the token). `a` is the arena of the");
        self.hl("/// parse: values returned must live in it (`a.str(s)`, `Expr(a, ...)`) or have static storage.");
        self.hl("class Externs {");
        self.hl("public:");
        self.hl("    virtual ~Externs() = default;");
        for (x, f) in c.externs.iter().zip(&n.externs) {
            let mut ps: Vec<String> = vec!["Arena& a".into()];
            ps.extend(x.params.iter().enumerate().map(|(i, t)| n.param(t, &format!("a{}", i))));
            self.hl(format!("    virtual Result<{}, std::string> {}({}) const = 0;", self.ct(&x.ret), f, ps.join(", ")));
        }
        self.hl("};");
        self.hl("");
    }

    /// The types a semantic value can have
    fn value_types(&self) -> Vec<String> {
        let mut out: Vec<String> = vec!["Unit".into(), "ErrorValue".into(), "TyBuilderPtr".into()];
        let mut seen: HashSet<String> = out.iter().cloned().collect();
        let mut add = |s: String| {
            if seen.insert(s.clone()) {
                out.push(s);
            }
        };
        for t in &self.g.terminals {
            add(self.ct(&t.ty));
        }
        for nt in &self.g.nonterms {
            if matches!(nt.kind, crate::grammar::NontermKind::Builder { .. }) {
                continue;
            }
            add(self.ct(&nt.ty));
        }
        out
    }

    fn value_type(&mut self) {
        let ts = self.value_types();
        self.hl("/// A semantic value: of a token, or of a symbol on the parser's stack. Inspect it with `value_as<T>`");
        self.hl("/// (large values are held by pointer, in the arena).");
        let ts: Vec<String> = ts.iter().map(|t| format!("TyStored<{}>", t)).collect();
        self.hl(format!("using Value = std::variant<{}>;", ts.join(", ")));
        self.hl("");
    }

    /// The definitions of the types' functions (in the source file, after the runtime)
    fn type_impls(&mut self) {
        let c = self.c;
        let n = self.n;
        let Some(dt) = c.diagnostic_type else { return };
        let _ = dt;
        self.line(format!("static std::optional<Level> ty_level_of(const void* levels, const {}& d) {{", n.diag(c)));
        self.line("    return static_cast<const Levels*>(levels)->get(diagnostic_index(d));");
        self.line("}");
        self.line("");
    }

    /// The spec's `fn` declarations (`ty_fn_<name>`). Like actions, they return false after an
    /// error (in cx, at `loc_`, the location of the rule being reduced) and store their result in
    /// `out`. A function that reports takes the collector of the reports.
    fn funs(&mut self) {
        let mut defs = Vec::new();
        for fd in &self.c.funs {
            let mut f = FnGen::new(self.c, self.n);
            let mut params = Vec::new();
            let mut voids = vec!["(void)cx;".to_string(), "(void)loc_;".to_string()];
            if fd.reports {
                voids.push("(void)r_;".into());
            }
            for (i, (p, t)) in fd.params.iter().enumerate() {
                let v = f.fresh(p);
                // (A parameter that the loop assigns is a copy)
                let assigned = fd.looped.as_ref().is_some_and(|l| l.assigned[i]);
                params.push(format!(", {}", if assigned { format!("{} {}", self.ct(t), v) } else { self.n.param(t, &v) }));
                voids.push(format!("(void){};", v));
                f.params.push(v.clone());
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "loc_".into() };
            match &fd.looped {
                Some(l) => {
                    f.emit("for (;;) {");
                    f.indent += 1;
                    f.tail(&l.body, &cx);
                    f.indent -= 1;
                    f.emit("}");
                }
                None => {
                    let r = f.expr(&fd.body, &cx);
                    f.emit(format!("out = {};", if is_simple(&r) { format!("std::move({})", r) } else { r }));
                    f.emit("return true;");
                }
            }
            let rt = self.ct(&fd.ret);
            let rp = if fd.reports { format!(", TyReporter<{}>& r_", self.n.diag(self.c)) } else { String::new() };
            let head = format!("static bool ty_fn_{}(TyCtx& cx, Loc loc_{}{}, {}& out)", fd.name, rp, params.concat(), rt);
            self.line(format!("[[maybe_unused]] {};", head));
            defs.push((head, voids, f.lines));
        }
        if !defs.is_empty() {
            self.line("");
        }
        for (head, voids, lines) in defs {
            self.line(format!("{} {{", head));
            self.line(format!("    {}", voids.join(" ")));
            for l in &lines {
                self.line(l);
            }
            self.line("}");
            self.line("");
        }
    }

    fn actions_and_tables(&mut self) {
        self.funs();
        let mut fns = Vec::new();
        for p in 0..self.g.prods.len() {
            fns.push(self.production_fn(p));
        }
        let g = self.g;
        // Shared by every configuration
        self.line("static const TyProd ty_prods[] = {");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            self.line(format!("    {{{}, {}, {}}}, // {}", pr.lhs, pr.rhs.len(), f, comment(&g.show_prod(p, None))));
        }
        self.line("};");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { cpp_lit("end of input") } else { cpp_lit(&g.terminals[i].name) }).collect();
        self.table("char* const", "ty_term_names", &names);
        let prefer: Vec<String> = g.prods.iter().map(|p| p.prefer.to_string()).collect();
        self.table("bool", "ty_prefer", &prefer);
        let ntn: Vec<String> = crate::backend::nonterm_names(self.c, g).iter().map(|x| cpp_lit(x)).collect();
        self.table("char* const", "ty_nt_names", &ntn);
        let lhs: Vec<String> = g.prods.iter().map(|pr| cpp_lit(&g.nonterms[pr.lhs].name)).collect();
        self.table("char* const", "ty_prod_lhs", &lhs);
        let mut flat = Vec::new();
        let mut starts = Vec::new();
        for pr in &g.prods {
            starts.push(format!("ty_rhs_flat + {}", flat.len()));
            flat.extend(pr.rhs.iter().map(|&x| cpp_lit(g.sym_name(x))));
            flat.push("nullptr".to_string());
        }
        self.table("char* const", "ty_rhs_flat", &flat);
        self.table("char* const* const", "ty_prod_rhs", &starts);
        for (elem, name, items) in self.tables.shared_arrays(&cpp_lit) {
            self.table(&elem, &name, &items);
        }
        let multi = !self.c.features.is_empty();
        for (i, (rg, t)) in self.v.tables.iter().enumerate() {
            let suffix = if multi { format!("_{}", i) } else { String::new() };
            self.parse_tables(i, &suffix, rg, t);
        }
        if multi {
            let all: Vec<String> = (0..self.v.tables.len()).map(|i| format!("&ty_tables_{}", i)).collect();
            self.table("TyParseTables* const", "ty_tables_all", &all);
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.table("uint8_t", "ty_by_config", &by);
            let c = self.c;
            let strides = crate::backend::feature_strides(c);
            self.line("[[maybe_unused]] static size_t ty_config(const Features& f) {");
            self.line("    size_t i = 0;");
            for (k, (f, s)) in c.features.iter().zip(&strides).enumerate() {
                let fld = &self.n.feature_field[k];
                if f.is_bool() {
                    self.line(format!("    if (f.{}) i += {};", fld, s));
                } else {
                    self.line(format!("    if ((unsigned)f.{} >= {}) {{", fld, f.values.len()));
                    self.line(format!("        std::fprintf(stderr, \"Features: invalid value of feature `{}`\\n\");", f.name));
                    self.line("        std::abort();");
                    self.line("    }");
                    self.line(format!("    i += (size_t)f.{} * {};", fld, s));
                }
            }
            self.line("    return i;");
            self.line("}");
            self.line("[[maybe_unused]] static const TyParseTables* ty_tables_for(const Features& f) {");
            self.line("    return ty_tables_all[ty_by_config[ty_config(f)]];");
            self.line("}");
        }
        self.line("");
    }

    /// The table of one configuration: `ty_tables{suffix}`
    fn parse_tables(&mut self, i: usize, suffix: &str, g: &Grammar, t: &Tables) {
        let nm = |base: &str| format!("{}{}", base, suffix);
        let states = self.tables.state_arrays(i, suffix);
        for (elem, name, items) in &states {
            self.table(elem, name, items);
        }
        let extra = crate::backend::glr_extra(self.c, t);
        let mut triples = Vec::new();
        for ((s, k), codes) in &extra {
            for c in codes {
                triples.push(format!("{}, {}, {}", s, k, c));
            }
        }
        let n_extra = triples.len();
        self.table("int32_t", &nm("ty_extra"), &triples);
        let (rterms, rnts) = crate::backend::repair_tables(self.c, g);
        let n_rterms = rterms.len();
        let n_rnts = rnts.len();
        let rterms: Vec<String> = rterms.iter().map(|x| x.to_string()).collect();
        let rnts: Vec<String> = rnts.iter().map(|(n, p)| format!("{}, {}", n, p)).collect();
        self.table("int32_t", &nm("ty_repair_terms"), &rterms);
        self.table("int32_t", &nm("ty_repair_nts"), &rnts);
        self.line(format!("[[maybe_unused]] static const TyParseTables {} = {{", nm("ty_tables")));
        for f in [
            "ty_act_cells".into(),
            "ty_goto_cells".into(),
            states[0].1.clone(),
            states[1].1.clone(),
            self.tables.parse.configs[i].reducing.to_string(),
            states[2].1.clone(),
            "ty_prods".into(),
            g.terminals.len().to_string(),
            "ty_term_names".into(),
            states[3].1.clone(),
            "ty_kernel_off".into(),
            "ty_kernel_items".into(),
            "ty_prod_lhs".into(),
            "ty_prod_rhs".into(),
            states[4].1.clone(),
            "ty_errors".into(),
            "ty_cats".into(),
            "ty_cat_names".into(),
            nm("ty_extra"),
            n_extra.to_string(),
            "ty_prefer".into(),
            "ty_nt_names".into(),
            nm("ty_repair_terms"),
            n_rterms.to_string(),
            nm("ty_repair_nts"),
            n_rnts.to_string(),
        ] {
            self.line(format!("    {},", f));
        }
        self.line("};");
    }

    fn table(&mut self, elem: &str, name: &str, items: &[String]) {
        let items: Vec<String> = if items.is_empty() { vec!["0".into()] } else { items.to_vec() };
        self.line(format!("[[maybe_unused]] static const {} {}[] = {{", elem, name));
        let mut cur = String::from("   ");
        for it in &items {
            if cur.len() + it.len() > 110 {
                self.line(cur.trim_end());
                cur = String::from("   ");
            }
            cur.push(' ');
            cur.push_str(it);
            cur.push(',');
        }
        self.line(cur.trim_end());
        self.line("};");
    }

    /// Emit the action function for a production and return its name.
    fn production_fn(&mut self, p: usize) -> String {
        let pr = &self.g.prods[p];
        let lhs_ty = &self.g.nonterms[pr.lhs].ty;
        let elem = |t: &Ty| match t {
            Ty::List(x) | Ty::Option(x) => self.ct(x),
            _ => unreachable!("macro nonterminal of unexpected type"),
        };
        match &pr.action {
            ProdAction::Accept => "ty_m_unit".into(),
            ProdAction::BuilderNil => "ty_m_nil".into(),
            ProdAction::OptNone => format!("ty_m_none<{}>", elem(lhs_ty)),
            ProdAction::Identity => "ty_m_first".into(),
            ProdAction::OptSome => format!("ty_m_some<{}>", elem(lhs_ty)),
            ProdAction::ListEmpty => format!("ty_m_empty<{}>", elem(lhs_ty)),
            ProdAction::ListFreeze => format!("ty_m_freeze<{}>", elem(lhs_ty)),
            ProdAction::BuilderSingle => "ty_m_single".into(),
            ProdAction::BuilderCons { list, elem } => format!("ty_m_cons<{}, {}>", list, elem),
            ProdAction::User(ua) => {
                let name = format!("ty_a{}", p);
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "loc_".into());
                let rt = self.ct(lhs_ty);
                let _ = writeln!(self.out, "// {}", comment(&self.g.show_prod(p, None)));
                let _ = writeln!(self.out, "static bool {}(TyCtx& cx, Value* v_, const Loc* l_, Loc loc_, Value& out) {{", name);
                self.line("    (void)cx, (void)v_, (void)l_, (void)loc_;");
                for l in &f.lines {
                    self.out.push_str(l);
                    self.out.push('\n');
                }
                let _ = writeln!(self.out, "    ty_put<{}>(*cx.a, out, {});", rt, r);
                self.line("    return true;");
                self.line("}");
                self.line("");
                name
            }
        }
    }

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        self.convert_fn();
        for (elem, name, items) in self.tables.lex_arrays() {
            self.table(&elem, &name, &items);
        }
        if !c.tokens_vary {
            self.lexer_tables("", 0);
            self.line("");
            return;
        }
        // One start state per distinct set of tokens, chosen by the features like the parse tables
        for i in 0..c.lexers.len() {
            self.lexer_tables(&format!("_{}", i), i);
        }
        let all: Vec<String> = (0..c.lexers.len()).map(|i| format!("&ty_lexer_{}", i)).collect();
        self.table("TyLexTables* const", "ty_lexers_all", &all);
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.table("uint8_t", "ty_lex_by_config", &by);
        self.line("static const TyLexTables* ty_lexer_for(const Features& f) {");
        self.line("    return ty_lexers_all[ty_lex_by_config[ty_config(f)]];");
        self.line("}");
        self.line("");
    }

    /// `ty_lexer{suffix}`: lexer `i`
    fn lexer_tables(&mut self, suffix: &str, i: usize) {
        let l = self.tables.lex.as_ref().unwrap();
        let s = format!("static const TyLexTables ty_lexer{} = {{ty_byte_class, {}, ty_trans, ty_accept, {}, ty_convert}};", suffix, l.num_classes, l.starts[i]);
        self.line(s);
    }

    fn convert_fn(&mut self) {
        let n = self.n;
        self.line("static bool ty_convert(TyCtx& cx, int kind, std::string_view s, Loc loc, Value& out) {");
        self.line("    (void)cx, (void)s, (void)loc;");
        self.line("    switch (kind) {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let Some(conv) = &tok.convert else { continue };
            self.line(format!("    case {}: {{ // {}", k + FIRST_TOKEN, comment(&tok.display())));
            match conv {
                Convert::Identity => self.line("        out.emplace<std::string_view>(s);"),
                Convert::Builtin(Builtin::IntOfString) => {
                    self.line("        int64_t r = 0;");
                    self.line("        if (!ty_int_of_string(cx, s, loc, r)) return false;");
                    self.line("        out.emplace<int64_t>(r);");
                }
                Convert::Builtin(Builtin::FloatOfString) => {
                    self.line("        double r = 0;");
                    self.line("        if (!ty_float_of_string(cx, s, loc, r)) return false;");
                    self.line("        out.emplace<double>(r);");
                }
                Convert::Builtin(b) => panic!("unexpected conversion {:?}", b),
                Convert::Expr(_) => unreachable!("rejected"),
                Convert::Extern(i) => {
                    let x = &self.c.externs[*i];
                    self.line(format!("        auto r = cx.x->{}(*cx.a, s);", n.externs[*i]));
                    self.line("        if (!r) return ty_fail(cx, r.error(), loc);");
                    self.line(format!("        ty_put<{}>(*cx.a, out, *r);", self.ct(&x.ret)));
                }
            }
            self.line("        return true;");
            self.line("    }");
        }
        self.line("    default:");
        self.line("        out.emplace<Unit>();");
        self.line("        return true;");
        self.line("    }");
        self.line("}");
    }

    // ---------------- S-expressions ----------------

    fn sexp(&mut self) {
        let c = self.c;
        let n = self.n;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type || matches!(d.kind, TypeKind::Pending) {
                continue;
            }
            let ty = Ty::Named(id);
            self.line(format!("void ty_sexp(std::string& o, {}) {{", n.param(&ty, "v")));
            match &d.kind {
                TypeKind::Variant(cs) if d.is_enum() => {
                    self.line("    switch (v) {");
                    for (k, ct) in cs.iter().enumerate() {
                        self.line(format!("    case {}::{}: o += {}; return;", n.ty[i], n.ctor[&(id, k)], cpp_lit(&ct.name)));
                    }
                    self.line("    }");
                }
                TypeKind::Variant(cs) => {
                    self.line("    switch (v.index()) {");
                    for (k, ct) in cs.iter().enumerate() {
                        let fields = Names::ctor_fields(c, id, k);
                        if fields.is_empty() {
                            self.line(format!("    case {}: o += {}; return;", k, cpp_lit(&ct.name)));
                            continue;
                        }
                        self.line(format!("    case {}: {{", k));
                        self.line(format!("        const auto& c = std::get<{}>(v.kind());", k));
                        self.line(format!("        o += {};", cpp_lit(&format!("({}", ct.name))));
                        for (j, f) in fields.iter().enumerate() {
                            let label = match &ct.payload {
                                Payload::Record(fs) => format!(" :{} ", fs[j].name),
                                _ => " ".into(),
                            };
                            self.line(format!("        o += {};", cpp_lit(&label)));
                            self.line(format!("        ty_sexp(o, c.{});", f));
                        }
                        self.line("        o += ')';");
                        self.line("        return;");
                        self.line("    }");
                    }
                    self.line("    }");
                }
                TypeKind::Record(fs) => {
                    self.line(format!("    o += {};", cpp_lit(&format!("{{{}", d.name))));
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        self.line(format!("    o += {};", cpp_lit(&format!(" :{} ", fd.name))));
                        self.line(format!("    ty_sexp(o, v.{});", f));
                    }
                    self.line("    o += '}';");
                }
                TypeKind::Pending => {}
            }
            self.line("}");
            self.line("");
            // The deep copy into another arena (to_owned)
            let tn = &n.ty[i];
            self.line(format!("{} ty_copy(Arena& a, {}) {{", tn, n.param(&ty, "v")));
            match &d.kind {
                TypeKind::Variant(_) if d.is_enum() => self.line("    (void)a;\n    return v;"),
                TypeKind::Variant(cs) => {
                    self.line("    if (!v) return v;");
                    self.line("    switch (v.index()) {");
                    for (k, _) in cs.iter().enumerate() {
                        let cn = &n.ctor[&(id, k)];
                        let fields = Names::ctor_fields(c, id, k);
                        let parts: Vec<String> = fields.iter().map(|f| format!("ty_copy(a, c.{})", f)).collect();
                        self.line(format!("    case {}: {{", k));
                        if !fields.is_empty() {
                            self.line(format!("        const auto& c = std::get<{}>(v.kind());", k));
                        }
                        if Names::ctor_user_loc(c, id, k).is_some() {
                            self.line(format!("        return {}(a, {}::{}{{{}}});", tn, tn, cn, parts.join(", ")));
                        } else {
                            self.line(format!("        return {}(a, {}::{}{{{}}}, v.loc());", tn, tn, cn, parts.join(", ")));
                        }
                        self.line("    }");
                    }
                    self.line("    }");
                    self.line("    return v;");
                }
                TypeKind::Record(_) => {
                    let parts: Vec<String> = Names::record_fields(c, id).iter().map(|f| format!("ty_copy(a, v.{})", f)).collect();
                    if parts.is_empty() {
                        self.line("    (void)a;");
                    }
                    self.line(format!("    return {}{{{}}};", tn, parts.join(", ")));
                }
                TypeKind::Pending => {}
            }
            self.line("}");
            self.line("");
        }
    }

    // ---------------- API ----------------

    /// The statements running the check function `f` on `v` into `rs` (a vector of reports).
    fn run_check(&self, f: usize, v: &str, ext_arg: &str, levels: bool) -> Vec<String> {
        let c = self.c;
        let d = self.n.diag(c);
        // What the function makes goes in a scratch arena
        let mut out = vec!["TyScratch scratch(arena);".to_string(), format!("TyReporter<{}> rep{{arena}};", d)];
        if levels {
            out.push("rep.level_of = ty_level_of;".into());
            out.push("rep.levels = &levels;".into());
        }
        out.push(format!("TyCtx cx{{&scratch.arena(), {}, {{}}, NO_LOC}};", ext_arg));
        out.push("Unit u;".into());
        let rp = if c.funs[f].reports { ", rep" } else { "" };
        out.push(format!("bool ok = ty_fn_{}(cx, NO_LOC{}, {}, u);", c.funs[f].name, rp, v));
        out.push("auto rs = rep.finish(ok, cx);".into());
        out
    }

    fn api(&mut self) {
        let c = self.c;
        let n = self.n;
        let has_ext = self.has_ext();
        let multi = !c.features.is_empty();
        let diags = c.diagnostic_type.is_some();
        let d = n.diag(c);
        let ext_arg = if has_ext { "&x" } else { "nullptr" };
        let tables = if multi { "ty_tables_for(features)" } else { "&ty_tables" };
        // Parameters of the parse functions: the externs, the features and the levels
        let mut decl_ps = Vec::new();
        let mut def_ps = Vec::new();
        let mut pass = Vec::new();
        if has_ext {
            decl_ps.push("const Externs& x".to_string());
            def_ps.push("const Externs& x".to_string());
            pass.push("x");
        }
        if multi {
            decl_ps.push("const Features& features = Features()".to_string());
            def_ps.push("const Features& features".to_string());
            pass.push("features");
        }
        if diags {
            decl_ps.push("const Levels& levels = Levels()".to_string());
            def_ps.push("const Levels& levels".to_string());
            pass.push("levels");
        }
        let tail = |ps: &[String]| ps.iter().map(|p| format!(", {}", p)).collect::<String>();
        let pass_s: String = pass.iter().map(|p| format!(", {}", p)).collect();
        self.hl("// ---------------- Parser API ----------------");
        self.hl("");
        let lex = if c.tokens_vary { "ty_lexer_for(features)" } else { "&ty_lexer" };
        if !c.lexers.is_empty() {
            let mut dp = Vec::new();
            let mut fp = Vec::new();
            if has_ext {
                dp.push("const Externs& x".to_string());
                fp.push("const Externs& x".to_string());
            }
            if c.tokens_vary {
                dp.push("const Features& features = Features()".to_string());
                fp.push("const Features& features".to_string());
            }
            self.hl("/// Split the input into tokens. The last token is EOF; lexical errors become ERROR tokens. The");
            self.hl("/// text is copied into the arena; the tokens' texts and values point into it.");
            self.hl(format!("std::vector<Token> tokenize(Arena& arena, std::string_view text{});", tail(&dp)));
            self.hl("");
            self.line(format!("std::vector<Token> tokenize(Arena& arena, std::string_view text{}) {{", tail(&fp)));
            self.line(format!("    return TyLexer(arena, {}, text, {}).all();", lex, ext_arg));
            self.line("}");
            self.line("");
        }
        let mut taken = n.taken.clone();
        let mut claim = |base: String| {
            let mut cand = base;
            while taken.contains(&cand) {
                cand.push('_');
            }
            taken.insert(cand.clone());
            cand
        };
        let lex_pass = format!("{}{}", if has_ext { ", x" } else { "" }, if c.tokens_vary { ", features" } else { "" });
        let limit = if c.glr { ", arena.glr_limit()" } else { "" };
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let rt = self.ct(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let snake = ident(&r.name);
            let f_parse = claim(format!("parse_{}", snake));
            let f_throw = claim(format!("parse_{}_or_throw", snake));
            let f_try = claim(format!("try_parse_{}", snake));
            let f_parse_t = claim(format!("parse_{}_tokens", snake));
            let f_try_t = claim(format!("try_parse_{}_tokens", snake));
            let f_start = claim(format!("start_{}", snake));
            // The parses of the tokens of a text and of an array, which differ in the type of the source
            let (t_parse, t_try) = (format!("ty_parse_{}", snake), format!("ty_try_parse_{}", snake));
            let f_check = r.check.map(|_| claim(format!("check_{}", snake)));
            let res = format!("Result<{}, SyntaxError>", rt);
            let pres = format!("ParseResult<{}, {}>", rt, d);
            self.line("template <class Src>");
            self.line(format!("static {} {}(Arena& arena, Src&& tokens{}) {{", res, t_parse, tail(&def_ps)));
            let unused_levels = r.check.is_none() && diags;
            if unused_levels {
                self.line("    (void)levels;");
            }
            self.line(format!("    auto r = {}(arena, {}, {}, std::move(tokens), {}{});", if c.glr { "ty_glr_run" } else { "ty_run" }, tables, state, ext_arg, limit));
            self.line("    if (!r) return Err<SyntaxError>{r.error()};");
            self.line(format!("    {} v = ty_get<{}>(*r);", rt, rt));
            if let Some(f) = r.check {
                // `#[check(f)]`: the first error-level report fails the parse
                self.line("    {");
                for l in self.run_check(f, "v", ext_arg, diags) {
                    self.line(format!("        {}", l));
                }
                self.line("        if (auto e = ty_first_error(rs)) return Err<SyntaxError>{std::move(*e)};");
                self.line("    }");
            }
            self.line("    return v;");
            self.line("}");
            self.line("");
            self.line("template <class Src>");
            self.line(format!("static {} {}(Arena& arena, Src&& tokens{}) {{", pres, t_try, tail(&def_ps)));
            if unused_levels {
                self.line("    (void)levels;");
            }
            self.line(format!("    TyRecovered rec = {}(arena, {}, {}, std::move(tokens), {}{});", if c.glr { "ty_glr_run_recover" } else { "ty_run_recover" }, tables, state, ext_arg, limit));
            self.line(format!("    {} r;", pres));
            self.line(format!("    if (rec.value) r.value.emplace(ty_get<{}>(*rec.value));", rt));
            self.line("    r.errors = std::move(rec.errors);");
            self.line("    r.accepted = rec.accepted;");
            if let Some(f) = r.check {
                self.line("    if (r.value) {");
                for l in self.run_check(f, "*r.value", ext_arg, diags) {
                    self.line(format!("        {}", l));
                }
                self.line("        r.diagnostics = std::move(rs);");
                self.line("    }");
            }
            self.line("    return r;");
            self.line("}");
            self.line("");
            if !c.lexers.is_empty() {
                self.hl(format!("/// Parse the whole input as `{}`, into the arena. Stops at the first error.", r.name));
                self.hl(format!("{} {}(Arena& arena, std::string_view text{});", res, f_parse, tail(&decl_ps)));
                self.line(format!("{} {}(Arena& arena, std::string_view text{}) {{", res, f_parse, tail(&def_ps)));
                self.line(format!("    return {}(arena, TyLexer(arena, {}, text, {}){});", t_parse, lex, ext_arg, pass_s));
                self.line("}");
                self.line("");
                self.hl(format!("/// Parse the whole input as `{}`, into the arena, with error recovery.", r.name));
                self.hl(format!("{} {}(Arena& arena, std::string_view text{});", pres, f_try, tail(&decl_ps)));
                self.line(format!("{} {}(Arena& arena, std::string_view text{}) {{", pres, f_try, tail(&def_ps)));
                self.line(format!("    return {}(arena, TyLexer(arena, {}, text, {}){});", t_try, lex, ext_arg, pass_s));
                self.line("}");
                self.line("");
                self.hl("#if defined(__cpp_exceptions) || defined(__EXCEPTIONS)");
                self.hl(format!("/// Like `{}`, but throws `ParseError` at the first error.", f_parse));
                self.hl(format!("inline {} {}(Arena& arena, std::string_view text{}) {{", rt, f_throw, tail(&decl_ps)));
                self.hl(format!("    auto r = {}(arena, text{});", f_parse, pass_s));
                self.hl("    if (!r) throw ParseError(r.error());");
                self.hl("    return *r;");
                self.hl("}");
                self.hl("#endif");
                self.hl("");
            }
            let _ = lex_pass;
            self.hl("/// Parse a token sequence produced by an external lexer, into the arena. It must end with EOF");
            self.hl("/// (kind 0).");
            self.hl(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{});", res, f_parse_t, tail(&decl_ps)));
            self.line(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{}) {{", res, f_parse_t, tail(&def_ps)));
            self.line(format!("    return {}(arena, TyTokens(tokens){});", t_parse, pass_s));
            self.line("}");
            self.line("");
            self.hl("/// Parse a token sequence with error recovery, into the arena. ERROR tokens are reported as errors.");
            self.hl(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{});", pres, f_try_t, tail(&decl_ps)));
            self.line(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{}) {{", pres, f_try_t, tail(&def_ps)));
            self.line(format!("    return {}(arena, TyTokens(tokens){});", t_try, pass_s));
            self.line("}");
            self.line("");
            // `check_<rule>`: the check function on a value of the rule
            if let (Some(name), Some(f)) = (f_check, r.check) {
                self.hl(format!("/// What `#[check]` reports on a value of `{}`, in the order it reports it. An error raised in", r.name));
                self.hl("/// the check function (`fail`) is the last report, an error.");
                self.hl("/// The reports' diagnostics are made in the arena.");
                let mut dp = vec!["Arena& arena".to_string(), format!("{} value", if n.scalar(&r.ty) { rt.clone() } else { format!("const {}&", rt) })];
                let mut fp = dp.clone();
                if has_ext {
                    dp.push("const Externs& x".into());
                    fp.push("const Externs& x".into());
                }
                if diags {
                    dp.push("const Levels& levels = Levels()".into());
                    fp.push("const Levels& levels".into());
                }
                self.hl(format!("std::vector<Report<{}>> {}({});", d, name, dp.join(", ")));
                self.line(format!("std::vector<Report<{}>> {}({}) {{", d, name, fp.join(", ")));
                for l in self.run_check(f, "value", ext_arg, diags) {
                    self.line(format!("    {}", l));
                }
                self.line("    return rs;");
                self.line("}");
                self.line("");
            }
            if !c.glr {
                self.hl("/// Entry point of the checkpoint API. The arena and the externs must outlive the parser states.");
                let mut dp = vec!["Arena& arena".to_string()];
                let mut fp = vec!["Arena& arena".to_string()];
                if has_ext {
                    dp.push("const Externs& x".to_string());
                    fp.push("const Externs& x".to_string());
                }
                if multi {
                    dp.push("const Features& features = Features()".to_string());
                    fp.push("const Features& features".to_string());
                }
                self.hl(format!("Checkpoint {}({});", f_start, dp.join(", ")));
                self.line(format!("Checkpoint {}({}) {{", f_start, fp.join(", ")));
                self.line(format!("    return ty_start(arena, {}, {}, {});", tables, state, ext_arg));
                self.line("}");
                self.line("");
            }
            self.hl("");
        }
    }
}

// ---------------- Action bodies ----------------

/// Action context: slot values and locations, and `$loc`.
struct Ctx {
    slots: Vec<String>,
    slot_locs: Vec<String>,
    loc: String,
}

struct FnGen<'a> {
    c: &'a Checked,
    n: &'a Names,
    lines: Vec<String>,
    indent: usize,
    used: HashSet<String>,
    scope: Vec<(String, String)>,
    /// The variables of the parameters, in a function
    params: Vec<String>,
}

impl<'a> FnGen<'a> {
    fn new(c: &'a Checked, n: &'a Names) -> Self {
        let used: HashSet<String> = KEYWORDS.iter().chain(LOCALS).map(|s| s.to_string()).collect();
        FnGen { c, n, lines: vec![], indent: 1, used, scope: vec![], params: vec![] }
    }

    fn ct(&self, t: &Ty) -> String {
        self.n.ct(t)
    }

    fn emit(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("{}{}", "    ".repeat(self.indent), s.as_ref()));
    }

    fn fresh(&mut self, base: &str) -> String {
        let mut base = ident(base);
        if base.to_ascii_lowercase().starts_with("ty") || base.contains("__") || base.starts_with('_') {
            base = format!("u_{}", base.trim_start_matches('_'));
        }
        let mut cand = base.clone();
        let mut k = 2;
        // Locals must not hide the names the generated code uses unqualified: the types and the
        // runtime's (capitalized) names, besides keywords and the ty_ helpers
        while self.used.contains(&cand) || (cand.starts_with(|c: char| c.is_ascii_uppercase()) && self.n.taken.contains(&cand)) || cand == self.n.ns {
            cand = format!("{}_{}", base, k);
            k += 1;
        }
        self.used.insert(cand.clone());
        cand
    }

    fn lookup(&self, user: &str) -> String {
        self.scope.iter().rev().find(|(u, _)| u == user).map(|(_, p)| p.clone()).expect("unbound local after type checking")
    }

    /// Declare a variable initialized to value.
    fn declare(&mut self, base: &str, ty: &Ty, value: &str) -> String {
        let v = self.fresh(base);
        let ct = self.ct(ty);
        self.emit(format!("{} {} = {};", ct, v, value));
        self.emit(format!("(void){};", v));
        v
    }

    /// Declare a reference to a value (a part of another variable, or a temporary it keeps alive).
    fn declare_ref(&mut self, base: &str, ty: &Ty, value: &str) -> String {
        let v = self.fresh(base);
        let ct = self.ct(ty);
        // Scalars, and parts of a list tail (a temporary), are copied: a reference into a
        // temporary's part would dangle as far as the compiler can tell
        if self.n.scalar(ty) || value.contains(".tail(") {
            self.emit(format!("const {} {} = {};", ct, v, value));
        } else {
            self.emit(format!("const {}& {} = {};", ct, v, value));
        }
        self.emit(format!("(void){};", v));
        v
    }

    /// Declare a value-initialized variable.
    fn declare_zero(&mut self, base: &str, ty: &Ty) -> String {
        let v = self.fresh(base);
        let ct = self.ct(ty);
        self.emit(format!("{} {}{{}};", ct, v));
        v
    }

    fn block(&mut self, f: impl FnOnce(&mut Self) -> String) -> (Vec<String>, String) {
        let saved = std::mem::take(&mut self.lines);
        self.indent += 1;
        let r = f(self);
        self.indent -= 1;
        let body = std::mem::replace(&mut self.lines, saved);
        (body, r)
    }

    fn user_action(&mut self, ua: &UserAction, loc: String) -> String {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        let mut slot_locs = Vec::new();
        for (i, src) in ua.slots.iter().enumerate() {
            let item = &alt.items[i];
            match src {
                SlotSrc::Rhs(j) => {
                    let get = format!("ty_get<{}>(v_[{}])", self.ct(&item.ty), j);
                    match &item.binder {
                        Some(b) => {
                            let v = self.declare_ref(b, &item.ty, &get);
                            slots.push(v);
                        }
                        None => slots.push(get),
                    }
                    slot_locs.push(format!("l_[{}]", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("loc");
                    self.emit(format!("Loc {} = ty_range_loc(l_, {}, {}, loc_);", lv, inner.range.0, inner.range.1));
                    self.emit(format!("(void){};", lv));
                    let r = self.user_action(inner, lv.clone());
                    let v = self.declare(item.binder.as_deref().unwrap_or("inl"), &item.ty, &r);
                    slots.push(v);
                    slot_locs.push(lv);
                }
            }
        }
        let cx = Ctx { slots, slot_locs, loc };
        self.expr(&alt.action, &cx)
    }

    /// A call of a function returning false on error: `T c{}; if (!f(..., c)) return false;`
    fn fallible(&mut self, ty: &Ty, call_head: &str) -> String {
        let v = self.declare_zero("c", ty);
        self.emit(format!("if (!{}{})) return false;", call_head, v));
        v
    }

    fn expr(&mut self, e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        let n = self.n;
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(x)) => self.lookup(x),
            TExprKind::Int(v) => cpp_int(*v),
            TExprKind::Float(f) => cpp_float(*f),
            TExprKind::Str(s) => cpp_string(s),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "Unit{}".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                let tn = &n.ty[ty.0 as usize];
                let cn = &n.ctor[&(*ty, *ctor)];
                if c.types.get(*ty).is_enum() {
                    return format!("{}::{}", tn, cn);
                }
                let parts: Vec<String> = args.iter().map(|a| self.expr(a, cx)).collect();
                if Names::ctor_user_loc(c, *ty, *ctor).is_some() {
                    format!("{}(*cx.a, {}::{}{{{}}})", tn, tn, cn, parts.join(", "))
                } else {
                    format!("{}(*cx.a, {}::{}{{{}}}, {})", tn, tn, cn, parts.join(", "), cx.loc)
                }
            }
            TExprKind::Record { ty, fields } => {
                let parts: Vec<String> = fields.iter().map(|f| self.expr(f, cx)).collect();
                format!("{}{{{}}}", n.ty[ty.0 as usize], parts.join(", "))
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                let f = &Names::record_fields(c, *ty)[*field];
                format!("{}.{}", paren(&v), f)
            }
            TExprKind::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("{}({})", self.ct(&e.ty), parts.join(", "))
            }
            TExprKind::List(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                let lt = self.ct(&e.ty);
                if parts.is_empty() {
                    return format!("{}()", lt);
                }
                format!("{}::of(*cx.a, {{{}}})", lt, parts.join(", "))
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("ty_cons<{}>(*cx.a, {}, {})", self.ct(et), hv, tv)
            }
            TExprKind::Append(a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("ty_append<{}>(*cx.a, {}, {})", self.ct(et), av, bv)
            }
            TExprKind::None => format!("{}()", self.ct(&e.ty)),
            TExprKind::Some(x) => {
                let v = self.expr(x, cx);
                format!("{}(std::in_place, {})", self.ct(&e.ty), v)
            }
            TExprKind::Call(Callee::Report(l), args) => {
                // The message and the location are evaluated only if the report is kept
                let d = if c.diagnostic_type.is_some() {
                    let v = self.expr(&args[0], cx);
                    self.declare("d", &args[0].ty, &v)
                } else {
                    "std::nullopt".to_string()
                };
                let lvar = self.fresh("l");
                self.emit(format!("Level {} = r_.level(Level::{}, {});", lvar, camel_case(l.name()), d));
                self.emit(format!("if ({} != Level::None) {{", lvar));
                let (body, _) = self.block(|s| {
                    let m = s.expr(&args[1], cx);
                    let at = s.expr(&args[2], cx);
                    s.emit(format!("r_.add({}, {}, {}, {});", lvar, d, m, at));
                    String::new()
                });
                self.lines.extend(body);
                self.emit("}");
                "Unit{}".into()
            }
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                // Calls are hoisted into statements so they are evaluated left to right in every language
                self.call(callee, &a, args, e, cx)
            }
            TExprKind::Let(p, e1, e2) => {
                let depth = self.scope.len();
                self.bind_let(p, e1, cx);
                let r = self.expr(e2, cx);
                self.scope.truncate(depth);
                r
            }
            TExprKind::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                let r = self.declare_zero("r", &e.ty);
                let (tb, tv) = self.block(|s| s.expr(t, cx));
                let (fb, fv) = self.block(|s| s.expr(f, cx));
                self.emit(format!("if ({}) {{", if_cond(&cv)));
                self.lines.extend(tb);
                self.indent += 1;
                self.emit(format!("{} = {};", r, tv));
                self.indent -= 1;
                self.emit("} else {");
                self.lines.extend(fb);
                self.indent += 1;
                self.emit(format!("{} = {};", r, fv));
                self.indent -= 1;
                self.emit("}");
                r
            }
            TExprKind::Match(scrut, arms) => {
                let sv = self.expr(scrut, cx);
                let sv = self.declare_ref("s", &scrut.ty, &sv);
                let r = self.declare_zero("r", &e.ty);
                self.arms(&sv, &scrut.ty, &assign_arms(arms, &r), cx);
                r
            }
            TExprKind::Binary(op, a, b) => {
                let av = self.expr(a, cx);
                match op {
                    BinOp::Eq | BinOp::Ne => {
                        let bv = self.expr(b, cx);
                        format!("({} {} {})", av, if *op == BinOp::Eq { "==" } else { "!=" }, bv)
                    }
                    // Wrapping: in unsigned arithmetic
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let bv = self.expr(b, cx);
                        format!("(int64_t)((uint64_t){} {} (uint64_t){})", paren(&av), op.spelling(), paren(&bv))
                    }
                    // The operators that can fail (`division by zero`, ...)
                    BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr => {
                        let bv = self.expr(b, cx);
                        let c = match op {
                            BinOp::Div => '/',
                            BinOp::Rem => '%',
                            BinOp::Shl => '<',
                            _ => '>',
                        };
                        self.fallible(&Ty::Int, &format!("ty_int_op(cx, '{}', {}, {}, {}, ", c, av, bv, cx.loc))
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let bv = self.expr(b, cx);
                        format!("({} {} {})", paren(&av), op.spelling(), paren(&bv))
                    }
                    BinOp::And | BinOp::Or => {
                        let (bb, bv) = self.block(|s| s.expr(b, cx));
                        let cop = if *op == BinOp::And { "&&" } else { "||" };
                        if bb.is_empty() {
                            return format!("({} {} {})", av, cop, bv);
                        }
                        // The right operand needs statements: express short-circuiting with if
                        let r = self.declare("r", &Ty::Bool, &av);
                        self.emit(format!("if ({}{}) {{", if *op == BinOp::And { "" } else { "!" }, r));
                        self.lines.extend(bb);
                        self.indent += 1;
                        self.emit(format!("{} = {};", r, bv));
                        self.indent -= 1;
                        self.emit("}");
                        r
                    }
                }
            }
            TExprKind::Unary(op, a) => {
                let v = self.expr(a, cx);
                match op {
                    UnOp::Neg => format!("(int64_t)(0 - (uint64_t){})", paren(&v)),
                    UnOp::BitNot => format!("(~{})", paren(&v)),
                }
            }
            TExprKind::Not(a) => {
                let v = self.expr(a, cx);
                format!("(!{})", v)
            }
            TExprKind::Fail(msg, at) => {
                let m = self.expr(msg, cx);
                let at = self.expr(at, cx);
                let v = self.declare_zero("c", &e.ty);
                self.emit(format!("(void){};", v));
                self.emit(format!("return ty_fail(cx, {}, {});", m, at));
                v
            }
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// A call of a built-in, a function or an extern, on the evaluated arguments `a`. The built-ins
    /// (and the integer operators) are all here: a new one needs a case here and, if the runtime
    /// implements it, a `ty_*` helper in runtime.cpp.
    fn call(&mut self, callee: &Callee, a: &[String], args: &[TExpr], e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        let n = self.n;
        match callee {
            Callee::Builtin(Builtin::IntOfString) => self.fallible(&e.ty, &format!("ty_int_of_string(cx, {}, {}, ", a[0], cx.loc)),
            Callee::Builtin(Builtin::FloatOfString) => self.fallible(&e.ty, &format!("ty_float_of_string(cx, {}, {}, ", a[0], cx.loc)),
            Callee::Builtin(Builtin::StringOfInt) => self.declare("c", &e.ty, &format!("ty_string_of_int(*cx.a, {})", a[0])),
            Callee::Builtin(Builtin::MapEmpty) => format!("{}()", self.ct(&e.ty)),
            Callee::Builtin(Builtin::MapGet) => self.declare("c", &e.ty, &format!("{}.get({})", paren(&a[0]), a[1])),
            Callee::Builtin(Builtin::MapSet) => self.declare("c", &e.ty, &format!("{}.set(*cx.a, {}, {})", paren(&a[0]), a[1], a[2])),
            Callee::Builtin(Builtin::MapRemove) => self.declare("c", &e.ty, &format!("{}.remove(*cx.a, {})", paren(&a[0]), a[1])),
            Callee::Builtin(Builtin::StringConcat) => self.declare("c", &e.ty, &format!("ty_concat(*cx.a, {})", a[0])),
            Callee::Builtin(Builtin::ListRev) => {
                let Ty::List(et) = &e.ty else { unreachable!() };
                let call = format!("ty_rev<{}>(*cx.a, {})", self.ct(et), a[0]);
                self.declare("c", &e.ty, &call)
            }
            Callee::Builtin(Builtin::ListLength) => self.declare("c", &e.ty, &format!("(int64_t){}.size()", paren(&a[0]))),
            Callee::Builtin(Builtin::Trace) => a[0].clone(),
            Callee::Builtin(Builtin::LocOf) => format!("{}.loc()", paren(&a[0])),
            Callee::Builtin(Builtin::SameStart) => format!("ty_same_start({}, {})", a[0], a[1]),
            Callee::Builtin(Builtin::Chars) => self.declare("c", &e.ty, &format!("ty_chars(*cx.a, {})", a[0])),
            Callee::Builtin(Builtin::CharCode) => format!("ty_char_code({})", a[0]),
            Callee::Builtin(Builtin::CharOf) => self.declare("c", &e.ty, &format!("ty_char_of(*cx.a, {})", a[0])),
            Callee::Builtin(Builtin::At) => {
                // A copy of the node with the location replaced
                let _ = args;
                self.declare("c", &e.ty, &format!("{}.with_loc(*cx.a, {})", paren(&a[1]), a[0]))
            }
            Callee::Op { .. } => unreachable!("refused by `unsupported`"),
            Callee::Report(_) => unreachable!("reports are generated in expr"),
            Callee::Fun(i) => {
                let rp = if c.funs[*i].reports { ", r_" } else { "" };
                let args: String = a.iter().map(|x| format!(", {}", x)).collect();
                self.fallible(&e.ty, &format!("ty_fn_{}(cx, {}{}{}, ", c.funs[*i].name, cx.loc, rp, args))
            }
            Callee::Extern(i) => {
                let m = self.fresh("m");
                let mut xs = vec!["*cx.a".to_string()];
                xs.extend(a.iter().cloned());
                self.emit(format!("auto {} = cx.x->{}({});", m, n.externs[*i], xs.join(", ")));
                // Extern errors are reported at the whole rule (as in the other languages)
                self.emit(format!("if (!{}) return ty_fail(cx, {}.error(), loc_);", m, m));
                self.declare("c", &e.ty, &format!("*{}", m))
            }
        }
    }

    /// Evaluate `e1` and bind the variables of `p` to its parts, for `let p = e1 in ...`
    fn bind_let(&mut self, p: &TPat, e1: &TExpr, cx: &Ctx) {
        let v = self.expr(e1, cx);
        let v = if is_simple(&v) { v } else { self.declare_ref("t", &e1.ty, &v) };
        if matches!(p, TPat::Wild) {
            // `e1; e2` (or `let _ = e1 in e2`): e1's value is not used
            self.emit(format!("(void){};", v));
        }
        let mut conds = Vec::new();
        let mut binds = Vec::new();
        self.pat(p, &v, &e1.ty, &mut conds, &mut binds);
        self.bind(binds);
    }

    /// The body of a function with self tail calls, inside its loop: each path ends in `return` or
    /// `continue`.
    fn tail(&mut self, t: &Tail, cx: &Ctx) {
        match t {
            Tail::Return(e) => {
                let r = self.expr(e, cx);
                self.emit(format!("out = {};", if is_simple(&r) { format!("std::move({})", r) } else { r }));
                self.emit("return true;");
            }
            Tail::Again(args) => {
                // All arguments are evaluated before the first parameter changes
                let mut new = Vec::new();
                for (i, e) in args {
                    let v = self.expr(e, cx);
                    let v = if args.len() > 1 { self.declare("n", &e.ty, &v) } else { v };
                    new.push((self.params[*i].clone(), v));
                }
                for (p, v) in new {
                    self.emit(format!("{} = {};", p, v));
                }
                self.emit("continue;");
            }
            Tail::Let(p, e1, e2) => {
                let depth = self.scope.len();
                self.bind_let(p, e1, cx);
                self.tail(e2, cx);
                self.scope.truncate(depth);
            }
            Tail::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                self.emit(format!("if ({}) {{", if_cond(&cv)));
                self.indent += 1;
                self.tail(t, cx);
                self.indent -= 1;
                self.emit("} else {");
                self.indent += 1;
                self.tail(f, cx);
                self.indent -= 1;
                self.emit("}");
            }
            Tail::Match(scrut, arms) => {
                let sv = self.expr(scrut, cx);
                let sv = self.declare_ref("s", &scrut.ty, &sv);
                self.arms(&sv, &scrut.ty, &tail_arms(arms), cx);
            }
        }
    }

    fn body(&mut self, b: Body, cx: &Ctx) {
        match b {
            Body::Assign(r, e) => {
                let v = self.expr(e, cx);
                self.emit(format!("{} = {};", r, v));
            }
            Body::Tail(t) => self.tail(t, cx),
        }
    }

    /// The arms of a `match` on the variable `sv`
    fn arms(&mut self, sv: &str, sty: &Ty, arms: &[Arm], cx: &Ctx) {
        if arms.iter().any(|a| a.guard.is_some()) {
            return self.guarded_match(sv, sty, arms, cx);
        }
        let mut first = true;
        let mut closed = false;
        for arm in arms {
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.pat(arm.pat, sv, sty, &mut conds, &mut binds);
            let depth = self.scope.len();
            let catch_all = conds.is_empty();
            if catch_all && first {
                self.emit("{");
            } else if catch_all {
                self.emit("} else {");
            } else if first {
                self.emit(format!("if ({}) {{", conds.join(" && ")));
            } else {
                self.emit(format!("}} else if ({}) {{", conds.join(" && ")));
            }
            self.indent += 1;
            self.bind(binds);
            self.body(arm.body, cx);
            self.indent -= 1;
            self.scope.truncate(depth);
            first = false;
            if catch_all {
                closed = true;
                break;
            }
        }
        if !closed {
            self.emit("} else {");
            self.emit("    std::abort();");
        }
        if !first {
            self.emit("}");
        }
    }

    /// A `match` with guards: the arm taken leaves the block (an arm whose guard is false falls
    /// through to the next one).
    fn guarded_match(&mut self, sv: &str, sty: &Ty, arms: &[Arm], cx: &Ctx) {
        // (In tail position, the arm taken leaves the function or starts it again)
        let tail = arms.iter().all(|a| a.body.is_tail());
        self.emit(if tail { "{" } else { "do {" });
        self.indent += 1;
        let mut closed = false;
        for arm in arms {
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.pat(arm.pat, sv, sty, &mut conds, &mut binds);
            let depth = self.scope.len();
            self.emit(if conds.is_empty() { "{".to_string() } else { format!("if ({}) {{", conds.join(" && ")) });
            self.indent += 1;
            self.bind(binds);
            if let Some(g) = arm.guard {
                let gv = self.expr(g, cx);
                self.emit(format!("if ({}) {{", if_cond(&gv)));
                self.indent += 1;
            }
            self.body(arm.body, cx);
            if !tail {
                self.emit("break;");
            }
            if arm.guard.is_some() {
                self.indent -= 1;
                self.emit("}");
            }
            self.indent -= 1;
            self.emit("}");
            self.scope.truncate(depth);
            if conds.is_empty() && arm.guard.is_none() {
                closed = true;
                break;
            }
        }
        if !closed {
            self.emit("std::abort();");
        }
        self.indent -= 1;
        self.emit(if tail { "}" } else { "} while (false);" });
    }

    fn bind(&mut self, binds: Vec<(String, String, Ty)>) {
        for (user, acc, ty) in binds {
            let v = self.declare_ref(&user, &ty, &acc);
            self.scope.push((user, v));
        }
    }

    /// Turn a pattern into conditions and bindings. Conditions are ordered for short-circuit evaluation.
    fn pat(&mut self, p: &TPat, acc: &str, ty: &Ty, conds: &mut Vec<String>, binds: &mut Vec<(String, String, Ty)>) {
        let c = self.c;
        let n = self.n;
        match p {
            TPat::Wild | TPat::Unit => {}
            TPat::Var(x) => binds.push((x.clone(), acc.to_string(), ty.clone())),
            TPat::As(x, inner) => {
                binds.push((x.clone(), acc.to_string(), ty.clone()));
                self.pat(inner, acc, ty, conds, binds);
            }
            TPat::Int(v) => conds.push(format!("{} == {}", acc, cpp_int(*v))),
            TPat::Str(s) => conds.push(format!("{} == {}", acc, cpp_string(s))),
            TPat::Bool(b) => conds.push(if *b { acc.to_string() } else { format!("!{}", acc) }),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    self.pat(p, &format!("std::get<{}>({})", i, acc), t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                let tn = &n.ty[tid.0 as usize];
                let cn = &n.ctor[&(*tid, *ctor)];
                if c.types.get(*tid).is_enum() {
                    conds.push(format!("{} == {}::{}", acc, tn, cn));
                    return;
                }
                conds.push(format!("{}.is<{}::{}>()", acc, tn, cn));
                let fields = Names::ctor_fields(c, *tid, *ctor);
                let tys = c.types.ctor(*tid, *ctor).payload.tys();
                for ((p, f), t) in args.iter().zip(&fields).zip(&tys) {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    self.pat(p, &format!("{}.as<{}::{}>().{}", acc, tn, cn, f), t, conds, binds);
                }
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                for ((p, f), t) in fields.iter().zip(&names).zip(&tys) {
                    self.pat(p, &format!("{}.{}", acc, f), t, conds, binds);
                }
            }
            TPat::Nil => conds.push(format!("{}.empty()", acc)),
            TPat::Cons(h, tl) => {
                let Ty::List(et) = ty else { unreachable!() };
                conds.push(format!("!{}.empty()", acc));
                self.pat(h, &format!("{}[0]", acc), et, conds, binds);
                self.pat(tl, &format!("{}.tail()", acc), ty, conds, binds);
            }
            TPat::None => conds.push(format!("!{}.has_value()", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{}.has_value()", acc));
                self.pat(inner, &format!("(*{})", acc), it, conds, binds);
            }
        }
    }
}
