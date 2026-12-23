//! C backend: generates a header (`<name>.h`) and a source file (`<name>.c`) in C11.
//!
//! Every value lives in an arena (`<Prefix>Arena`) and is freed with it. Variants are tagged unions behind
//! pointers, records are pointers to structs, lists are `{len, items}` structs, options are `{has, val}` structs
//! (or a nullable pointer for variant and record types), and tuples are structs with fields `f0, f1, ...`.
//! All public names start with the grammar's prefix (`Calc`, `calc_`, `CALC_` for `grammar Calc`).

use super::layout::CTables;
use super::{camel_case, snake_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::{assign_arms, tail_arms, Arm, Body, Tail};
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert};
use crate::grammar::lalr::Tables;
use crate::grammar::{Variants, Grammar, ProdAction, SlotSrc, UserAction, FIRST_TOKEN};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

pub mod style;

const RUNTIME_H: &str = include_str!("runtime.h");
const RUNTIME_API_H: &str = include_str!("runtime_api.h");
const RUNTIME_C: &str = include_str!("runtime.c");

/// C keywords and standard macros or type names that generated identifiers must avoid.
const KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for",
    "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "bool", "true", "false", "NULL", "EOF", "errno",
    "assert", "offsetof", "alignas", "alignof", "static_assert", "noreturn", "thread_local", "complex", "imaginary", "stdin",
    "stdout", "stderr", "isnan", "isinf", "INFINITY", "NAN", "int64_t", "uint64_t", "int32_t", "uint32_t", "uint16_t", "size_t",
    "max_align_t", "PRId64", "INT64_C", "INT64_MAX", "INT64_MIN", "SIZE_MAX", "main", "TY_UNUSED", "abort",
];

/// Names used by the generated action functions.
const LOCALS: &[&str] = &["cx", "v_", "l_", "loc_", "out"];

/// Constructs that cannot be represented in C. Everything is supported.
pub fn unsupported(c: &Checked, _g: &Grammar) -> Vec<String> {
    super::effects_unsupported(c, "C")
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> Vec<OutputFile> {
    let names = Names::new(c, g);
    let mut e = Emitter { c, g, v, n: &names, tables: CTables::new(c, g, v), h: String::new(), out: String::new() };
    e.emit_all();
    let base = file_base(&c.name);
    vec![OutputFile { path: format!("{}.h", base), contents: e.h }, OutputFile { path: format!("{}.c", base), contents: e.out }]
}

pub fn file_base(grammar: &str) -> String {
    let s = snake_case(grammar);
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    if s.is_empty() {
        "parser".into()
    } else {
        s
    }
}

/// Replace the runtime's placeholder prefixes (`TyP`, `tyP_`, `TYP_`).
fn subst(src: &str, n: &Names) -> String {
    subst_prefixes(src, &n.camel, &n.lower, &n.upper)
}

fn subst_prefixes(src: &str, camel: &str, lower: &str, upper: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < b.len() {
        let rest = &src[i..];
        let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if boundary && rest.starts_with("TyP") && rest.len() > 3 && b[i + 3].is_ascii_uppercase() {
            out.push_str(camel);
            i += 3;
        } else if boundary && rest.starts_with("tyP_") {
            out.push_str(lower);
            i += 4;
        } else if boundary && rest.starts_with("TYP_") {
            out.push_str(upper);
            i += 4;
        } else {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Identifiers that the runtime defines, after prefix substitution.
fn runtime_names(camel: &str, lower: &str, upper: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for src in [RUNTIME_H, RUNTIME_API_H, RUNTIME_C] {
        let s = subst_prefixes(src, camel, lower, upper);
        let mut cur = String::new();
        for ch in s.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                cur.push(ch);
            } else {
                if cur.starts_with(camel) || cur.starts_with(lower) || cur.starts_with(upper) {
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
    /// `Calc`, `calc_`, `CALC_`
    camel: String,
    lower: String,
    upper: String,
    /// TypeId -> C type name (struct or enum typedef, without `*`)
    ty: Vec<String>,
    /// TypeId -> tag enum name (variants)
    tag_ty: Vec<String>,
    /// TypeId -> `calc_sexp_<type>`
    sexp_fn: Vec<String>,
    /// TypeId -> `calc_<record>_new` (records)
    new_fn: Vec<String>,
    /// (TypeId, constructor) -> tag / enum constant
    ctor_const: HashMap<(TypeId, usize), String>,
    /// (TypeId, constructor) -> union member name (variants)
    ctor_member: HashMap<(TypeId, usize), String>,
    /// (TypeId, constructor) -> constructor function (variants)
    ctor_fn: HashMap<(TypeId, usize), String>,
    /// Token kind constants
    term: Vec<String>,
    /// extern -> struct member
    externs: Vec<String>,
    kinds: Vec<Kind>,
    /// `CalcFeatures`; for each enumerated feature its enum type and constants
    features: String,
    feature_enum: Vec<(String, Vec<String>)>,
    /// `CalcLevels`, `calc_diagnostics` and `calc_diagnostic_info`, when the spec declares
    /// diagnostics
    levels: String,
    diag_table: String,
    diag_info: String,
    taken: HashSet<String>,
}

fn c_field(name: &str) -> String {
    let f: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if KEYWORDS.contains(&f.as_str()) || f.starts_with("ty") || f.is_empty() {
        format!("{}_", f)
    } else {
        f
    }
}

/// The name of a constructor function's own parameter (`a`, the arena, or `loc`), unless a field
/// already takes it: then `ty_a` / `ty_loc`, which no field can be (see `c_field`).
fn helper_param(name: &str, fields: &[String]) -> String {
    if fields.iter().any(|f| f == name) {
        format!("ty_{}", name)
    } else {
        name.to_string()
    }
}

impl Names {
    fn new(c: &Checked, g: &Grammar) -> Names {
        let camel = {
            let s = camel_case(&file_base(&c.name));
            if s.is_empty() || s.starts_with(|ch: char| ch.is_ascii_digit()) {
                format!("P{}", s)
            } else {
                s
            }
        };
        let lower = format!("{}_", snake_case(&camel));
        let upper = lower.to_ascii_uppercase();
        let mut n = Names {
            camel,
            lower,
            upper,
            ty: vec![],
            tag_ty: vec![],
            sexp_fn: vec![],
            new_fn: vec![],
            ctor_const: HashMap::new(),
            ctor_member: HashMap::new(),
            ctor_fn: HashMap::new(),
            term: vec![],
            externs: vec![],
            kinds: vec![],
            features: String::new(),
            feature_enum: vec![],
            levels: String::new(),
            diag_table: String::new(),
            diag_info: String::new(),
            taken: HashSet::new(),
        };
        n.taken = runtime_names(&n.camel, &n.lower, &n.upper);
        n.taken.extend(KEYWORDS.iter().map(|s| s.to_string()));
        for t in terminal_idents(g, c) {
            let name = n.claim(format!("{}TOK_{}", n.upper, t));
            n.term.push(name);
        }
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let snake = c_ident(&snake_case(&d.name));
            if id == c.syntax_error_type {
                n.kinds.push(Kind::SyntaxError);
                n.ty.push(format!("{}SyntaxError", n.camel));
                n.tag_ty.push(String::new());
                n.sexp_fn.push(format!("{}sexp_syntax_error", n.lower));
                n.new_fn.push("ty_new_syntax_error".into());
                continue;
            }
            let kind = match &d.kind {
                TypeKind::Variant(_) if d.is_enum() => Kind::Enum,
                TypeKind::Variant(_) => Kind::Variant,
                TypeKind::Record(_) => Kind::Record,
                TypeKind::Pending => Kind::Pending,
            };
            n.kinds.push(kind);
            let tn = n.claim(format!("{}{}", n.camel, camel_case(&snake)));
            n.ty.push(tn.clone());
            let tag = if kind == Kind::Variant { n.claim(format!("{}Tag", tn)) } else { String::new() };
            n.tag_ty.push(tag);
            let sx = n.claim(format!("{}sexp_{}", n.lower, snake));
            n.sexp_fn.push(sx);
            let nf = if kind == Kind::Record { n.claim(format!("{}{}_new", n.lower, snake)) } else { String::new() };
            n.new_fn.push(nf);
            if let TypeKind::Variant(cs) = &d.kind {
                for (k, ct) in cs.iter().enumerate() {
                    let cs_ = c_ident(&ct.name);
                    let cc = n.claim(format!("{}{}_{}", n.upper, snake.to_ascii_uppercase(), cs_.to_ascii_uppercase()));
                    n.ctor_const.insert((id, k), cc);
                    if kind == Kind::Variant {
                        n.ctor_member.insert((id, k), c_field(&snake_case(&cs_)));
                        let f = n.claim(format!("{}{}_{}", n.lower, snake, snake_case(&cs_)));
                        n.ctor_fn.insert((id, k), f);
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        for x in &c.externs {
            let mut f = c_field(&x.name);
            while f == "ctx" || !seen.insert(f.clone()) {
                f.push('_');
            }
            n.externs.push(f);
        }
        if !c.features.is_empty() {
            n.features = n.claim(format!("{}Features", n.camel));
            for f in &c.features {
                if f.is_bool() {
                    n.feature_enum.push((String::new(), vec![]));
                    continue;
                }
                let t = n.claim(format!("{}{}", n.camel, camel_case(&f.name)));
                let up = format!("{}{}", n.upper, c_ident(&f.name).to_ascii_uppercase());
                let vs = f.values.iter().map(|v| n.claim(format!("{}_{}", up, c_ident(v).to_ascii_uppercase()))).collect();
                n.feature_enum.push((t, vs));
            }
        }
        if !c.diagnostics.is_empty() {
            n.levels = n.claim(format!("{}Levels", n.camel));
            n.diag_table = n.claim(format!("{}diagnostics", n.lower));
            n.diag_info = n.claim(format!("{}diagnostic_info", n.lower));
        }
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
            Payload::Record(fs) => fs.iter().map(|f| c_field(&f.name)).collect(),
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
        c.types.record_fields(ty).unwrap().iter().map(|f| c_field(&f.name)).collect()
    }

    /// Whether values of this type are pointers (options of them use NULL for None).
    fn nilable(&self, t: &Ty) -> bool {
        match t {
            Ty::Named(id) => matches!(self.kind(*id), Kind::Variant | Kind::Record | Kind::SyntaxError),
            _ => false,
        }
    }

    /// Mangled name of a type, used in composite type names and helper functions.
    fn mangle(&self, c: &Checked, t: &Ty) -> String {
        match t {
            Ty::Int => "int".into(),
            Ty::Float => "float".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "str".into(),
            Ty::Loc => "loc".into(),
            Ty::Unit => "unit".into(),
            Ty::Named(id) => c_ident(&snake_case(&c.types.decls[id.0 as usize].name)),
            Ty::List(x) => format!("list_{}", self.mangle(c, x)),
            Ty::Option(x) => format!("opt_{}", self.mangle(c, x)),
            Ty::Map(k, v) => format!("map_{}_{}", self.mangle(c, k), self.mangle(c, v)),
            Ty::Tuple(ts) => format!("tup{}_{}", ts.len(), ts.iter().map(|t| self.mangle(c, t)).collect::<Vec<_>>().join("_")),
            Ty::Var(_) | Ty::Error => "any".into(),
        }
    }

    /// Name of a composite (list / struct option / tuple) type.
    fn composite(&self, c: &Checked, t: &Ty) -> String {
        match t {
            Ty::List(x) => format!("{}List_{}", self.camel, self.mangle(c, x)),
            Ty::Option(x) => format!("{}Opt_{}", self.camel, self.mangle(c, x)),
            Ty::Tuple(_) => format!("{}Tup{}", self.camel, &self.mangle(c, t)[3..]),
            // Every map has the runtime's type
            Ty::Map(..) => format!("{}Map *", self.camel),
            _ => unreachable!(),
        }
    }

    /// The C type of a value.
    fn ct(&self, c: &Checked, t: &Ty) -> String {
        match t {
            Ty::Int => "int64_t".into(),
            Ty::Float => "double".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "const char *".into(),
            Ty::Loc => format!("{}Loc", self.camel),
            Ty::Unit => "char".into(),
            Ty::Named(id) => match self.kind(*id) {
                Kind::Enum | Kind::Pending => self.ty[id.0 as usize].clone(),
                _ => format!("{} *", self.ty[id.0 as usize]),
            },
            Ty::Option(x) if self.nilable(x) => self.ct(c, x),
            Ty::List(_) | Ty::Option(_) | Ty::Tuple(_) | Ty::Map(..) => self.composite(c, t),
            Ty::Var(_) | Ty::Error => "void *".into(),
        }
    }
}

fn c_ident(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

/// Pointer to a type: `T *` or `T **`.
fn ptr(ty: &str) -> String {
    if ty.ends_with('*') {
        format!("{}*", ty)
    } else {
        format!("{} *", ty)
    }
}

/// An `if` condition without redundant outer parentheses (clang warns about `if ((a == b))`).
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

/// `T x` with pointer types written as `T *x`.
fn decl(ty: &str, name: &str) -> String {
    if ty.ends_with('*') {
        format!("{}{}", ty, name)
    } else {
        format!("{} {}", ty, name)
    }
}

pub fn c_str(s: &str) -> String {
    let mut o = String::from("\"");
    for b in s.bytes() {
        match b {
            b'\\' => o.push_str("\\\\"),
            b'"' => o.push_str("\\\""),
            b'?' => o.push_str("\\?"),
            b'\n' => o.push_str("\\n"),
            b'\t' => o.push_str("\\t"),
            b'\r' => o.push_str("\\r"),
            0x20..=0x7e => o.push(b as char),
            _ => {
                let _ = write!(o, "\\{:03o}", b);
            }
        }
    }
    o.push('"');
    o
}

/// Text safe inside a C comment.
fn comment(s: &str) -> String {
    s.replace("*/", "* /").replace("/*", "/ *").replace("??", "? ?").replace('\n', " ")
}

fn c_float(f: f64) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INFINITY".into() } else { "(-INFINITY)".into() };
    }
    let s = format!("{:?}", f);
    let s = if s.contains('.') || s.contains('e') || s.contains("inf") { s } else { format!("{}.0", s) };
    if f < 0.0 {
        format!("({})", s)
    } else {
        s
    }
}

fn c_int(n: i64) -> String {
    if n == i64::MIN {
        "INT64_MIN".into()
    } else if n < 0 {
        format!("(-INT64_C({}))", -n)
    } else if n > i32::MAX as i64 {
        format!("INT64_C({})", n)
    } else {
        n.to_string()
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

/// Visit every type that occurs in an action expression.
fn expr_types(e: &TExpr, out: &mut Vec<Ty>) {
    out.push(e.ty.clone());
    let mut sub = |x: &TExpr| expr_types(x, out);
    match &e.kind {
        TExprKind::Ctor { args, .. } => args.iter().for_each(sub),
        TExprKind::Record { fields, .. } => fields.iter().for_each(sub),
        TExprKind::Field { expr, .. } => sub(expr),
        TExprKind::Tuple(es) | TExprKind::List(es) | TExprKind::Call(_, es) => es.iter().for_each(sub),
        TExprKind::Cons(a, b) | TExprKind::Append(a, b) | TExprKind::Binary(_, a, b) | TExprKind::Let(_, a, b) => {
            sub(a);
            sub(b);
        }
        TExprKind::Some(a) | TExprKind::Not(a) => sub(a),
        TExprKind::If(a, b, c) => {
            sub(a);
            sub(b);
            sub(c);
        }
        TExprKind::Match(s, arms) => {
            sub(s);
            for a in arms {
                if let Some(g) = &a.guard {
                    expr_types(g, out);
                }
                expr_types(&a.body, out);
            }
        }
        _ => {}
    }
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

/// A composite type with what it needs defined first.
struct Composite {
    ty: Ty,
    name: String,
    mangled: String,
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
        self.n.ct(self.c, t)
    }

    fn mangle(&self, t: &Ty) -> String {
        self.n.mangle(self.c, t)
    }

    fn has_ext(&self) -> bool {
        !self.c.externs.is_empty()
    }

    fn emit_all(&mut self) {
        let c = self.c;
        let n = self.n;
        let guard = format!("{}H_INCLUDED", n.upper);
        self.hl(format!("/* {} parser. Generated by polyacc; do not edit. */", c.name));
        self.hl(format!("#ifndef {}", guard));
        self.hl(format!("#define {}", guard));
        self.hl("");
        self.hl("#include <stdbool.h>");
        self.hl("#include <stddef.h>");
        self.hl("#include <stdint.h>");
        self.hl("");
        self.hl("#ifdef __cplusplus");
        self.hl("extern \"C\" {");
        self.hl("#endif");
        self.hl("");
        self.h.push_str(&subst(RUNTIME_H, n));
        self.hl("");
        self.token_kinds();
        let comps = self.composites();
        self.types(&comps);
        self.externs();
        self.features();
        self.levels();
        self.h.push_str(&subst(RUNTIME_API_H, n));
        self.hl("");

        self.line(format!("/* {} parser. Generated by polyacc; do not edit. */", c.name));
        self.line(format!("#include \"{}.h\"", file_base(&c.name)));
        self.line("");
        for inc in ["inttypes.h", "math.h", "stdio.h", "stdlib.h", "string.h", "time.h"] {
            self.line(format!("#include <{}>", inc));
        }
        self.line("#ifndef __STDC_NO_ATOMICS__");
        self.line("#include <stdatomic.h>");
        self.line("#endif");
        self.line("");
        self.line("#if defined(__GNUC__) || defined(__clang__)");
        self.line("#define TY_UNUSED __attribute__((unused))");
        self.line("#else");
        self.line("#define TY_UNUSED");
        self.line("#endif");
        self.line("");
        self.line("/* Number types of the tables */");
        for l in self.tables.types() {
            self.line(l);
        }
        self.line("");
        let rt = subst(RUNTIME_C, n);
        // Internal helpers may be unused by a given grammar
        for l in rt.lines() {
            if let Some(rest) = l.strip_prefix("static ") {
                if !rest.starts_with("TY_UNUSED") && l.contains('(') {
                    self.line(format!("static TY_UNUSED {}", rest));
                    continue;
                }
            }
            self.line(l);
        }
        self.line("");
        self.constructors();
        self.helpers(&comps);
        self.actions_and_tables();
        self.lexer();
        self.sexp(&comps);
        self.copies();
        self.api();

        self.hl("#ifdef __cplusplus");
        self.hl("}");
        self.hl("#endif");
        self.hl("");
        self.hl(format!("#endif /* {} */", guard));
    }

    fn token_kinds(&mut self) {
        self.hl("/* Token kinds (Token.kind). */");
        self.hl("enum {");
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = comment(&self.g.terminals[i].name);
            self.hl(format!("    {} = {}, /* {} */", name, i, disp));
        }
        self.hl("};");
        self.hl("");
    }

    /// All list / option / tuple types, in an order where by-value members come first.
    fn composites(&self) -> Vec<Composite> {
        let c = self.c;
        let mut all: Vec<Ty> = Vec::new();
        for d in &c.types.decls {
            match &d.kind {
                TypeKind::Variant(cs) => cs.iter().for_each(|ct| all.extend(ct.payload.tys())),
                TypeKind::Record(fs) => fs.iter().for_each(|f| all.push(f.ty.clone())),
                TypeKind::Pending => {}
            }
        }
        for nt in &self.g.nonterms {
            all.push(nt.ty.clone());
        }
        for r in &c.rules {
            all.push(r.ty.clone());
            for a in &r.alts {
                expr_types(&a.action, &mut all);
                for it in &a.items {
                    all.push(it.ty.clone());
                }
            }
        }
        for x in &c.externs {
            all.extend(x.params.iter().cloned());
            all.push(x.ret.clone());
        }
        for f in &c.funs {
            all.extend(f.params.iter().map(|(_, t)| t.clone()));
            all.push(f.ret.clone());
            expr_types(&f.body, &mut all);
        }
        // concat and SyntaxError.expected use [String]
        all.push(Ty::List(Box::new(Ty::String)));
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        fn visit(e: &Emitter, t: &Ty, seen: &mut HashSet<String>, out: &mut Vec<Composite>) {
            match t {
                Ty::List(x) | Ty::Option(x) => visit(e, x, seen, out),
                Ty::Tuple(ts) => ts.iter().for_each(|t| visit(e, t, seen, out)),
                Ty::Map(k, v) => {
                    visit(e, k, seen, out);
                    visit(e, v, seen, out);
                    // map_get gives an option of the value
                    visit(e, &Ty::option((**v).clone()), seen, out);
                }
                _ => return,
            }
            if matches!(t, Ty::Option(x) if e.n.nilable(x)) {
                return;
            }
            let m = e.mangle(t);
            if seen.insert(m.clone()) {
                out.push(Composite { ty: t.clone(), name: e.n.composite(e.c, t), mangled: m });
            }
        }
        for t in &all {
            visit(self, t, &mut seen, &mut out);
        }
        out
    }

    fn types(&mut self, comps: &[Composite]) {
        let c = self.c;
        let n = self.n;
        // Forward declarations
        for (i, d) in c.types.decls.iter().enumerate() {
            if matches!(n.kinds[i], Kind::Variant | Kind::Record) {
                self.hl(format!("typedef struct {} {}; /* {} */", n.ty[i], n.ty[i], d.name));
            }
        }
        for cp in comps {
            if cp.mangled != "list_str" && !matches!(cp.ty, Ty::Map(..)) {
                self.hl(format!("typedef struct {} {};", cp.name, cp.name));
            }
        }
        self.hl("");
        // Enums
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let TypeKind::Variant(cs) = &d.kind else { continue };
            let (tn, what) = match n.kinds[i] {
                Kind::Enum => (n.ty[i].clone(), format!("The enum `{}`.", d.name)),
                Kind::Variant => (n.tag_ty[i].clone(), format!("Constructors of `{}`.", d.name)),
                _ => continue,
            };
            self.hl(format!("/* {} */", what));
            self.hl("typedef enum {");
            for (k, ct) in cs.iter().enumerate() {
                self.hl(format!("    {}, /* {} */", n.ctor_const[&(id, k)], ct.name));
            }
            self.hl(format!("}} {};", tn));
            self.hl("");
        }
        // Composite types
        for cp in comps {
            match &cp.ty {
                Ty::List(x) => {
                    if cp.mangled == "list_str" {
                        continue;
                    }
                    self.hl(format!("struct {} {{", cp.name));
                    self.hl("    size_t len;");
                    self.hl(format!("    {};", decl(&ptr(&self.ct(x)), "items")));
                    self.hl("};");
                }
                Ty::Option(x) => {
                    self.hl(format!("struct {} {{", cp.name));
                    self.hl("    bool has;");
                    self.hl(format!("    {};", decl(&self.ct(x), "val")));
                    self.hl("};");
                }
                Ty::Tuple(ts) => {
                    self.hl(format!("struct {} {{", cp.name));
                    for (i, t) in ts.iter().enumerate() {
                        self.hl(format!("    {};", decl(&self.ct(t), &format!("f{}", i))));
                    }
                    self.hl("};");
                }
                Ty::Map(..) => continue,
                _ => unreachable!(),
            }
            self.hl("");
        }
        // Variants and records
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            match (&d.kind, n.kinds[i]) {
                (TypeKind::Variant(cs), Kind::Variant) => {
                    self.hl(format!("/* The variant type `{}`. loc is the source range the node was built from", d.name));
                    self.hl(" * (the constructor's `loc` field if it has one). */");
                    self.hl(format!("struct {} {{", n.ty[i]));
                    self.hl(format!("    {} tag;", n.tag_ty[i]));
                    self.hl(format!("    {}Loc loc;", n.camel));
                    self.hl("    union {");
                    for (k, ct) in cs.iter().enumerate() {
                        let tys = ct.payload.tys();
                        if tys.is_empty() {
                            continue;
                        }
                        self.hl("        struct {");
                        for (f, t) in Names::ctor_fields(c, id, k).iter().zip(&tys) {
                            self.hl(format!("            {};", decl(&self.ct(t), f)));
                        }
                        self.hl(format!("        }} {}; /* {} */", n.ctor_member[&(id, k)], ct.name));
                    }
                    self.hl("    } u;");
                    self.hl("};");
                    self.hl("");
                    for (k, ct) in cs.iter().enumerate() {
                        let sig = self.ctor_sig(id, k);
                        self.hl(format!("/* Build `{}`. */", ct.name));
                        self.hl(format!("{};", sig));
                    }
                    self.hl("");
                }
                (TypeKind::Record(fs), Kind::Record) => {
                    self.hl(format!("/* The record type `{}` (used as {} *). */", d.name, n.ty[i]));
                    self.hl(format!("struct {} {{", n.ty[i]));
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        self.hl(format!("    {};", decl(&self.ct(&fd.ty), f)));
                    }
                    self.hl("};");
                    self.hl("");
                    let sig = self.record_sig(id);
                    self.hl(format!("{};", sig));
                    self.hl("");
                }
                _ => {}
            }
        }
        // S-expressions of named types
        self.hl("/* Canonical S-expressions (automatic locations are omitted), allocated in the arena. */");
        for (i, d) in c.types.decls.iter().enumerate() {
            if matches!(d.kind, TypeKind::Pending) || TypeId(i as u32) == c.syntax_error_type {
                continue;
            }
            let t = Ty::Named(TypeId(i as u32));
            self.hl(format!("const char *{}({}Arena *a, {});", n.sexp_fn[i], n.camel, decl(&self.ct(&t), "v")));
        }
        self.hl("");
    }

    fn ctor_sig(&self, id: TypeId, k: usize) -> String {
        let c = self.c;
        let n = self.n;
        let ct = c.types.ctor(id, k);
        let fields = Names::ctor_fields(c, id, k);
        let mut ps = vec![format!("{}Arena *{}", n.camel, helper_param("a", &fields))];
        if Names::ctor_user_loc(c, id, k).is_none() {
            ps.push(format!("{}Loc {}", n.camel, helper_param("loc", &fields)));
        }
        for (f, t) in Names::ctor_fields(c, id, k).iter().zip(ct.payload.tys()) {
            ps.push(decl(&self.ct(&t), f));
        }
        format!("{} *{}({})", n.ty[id.0 as usize], n.ctor_fn[&(id, k)], ps.join(", "))
    }

    fn record_sig(&self, id: TypeId) -> String {
        let c = self.c;
        let n = self.n;
        let fields = Names::record_fields(c, id);
        let mut ps = vec![format!("{}Arena *{}", n.camel, helper_param("a", &fields))];
        for (f, fd) in fields.iter().zip(c.types.record_fields(id).unwrap()) {
            ps.push(decl(&self.ct(&fd.ty), f));
        }
        format!("{} *{}({})", n.ty[id.0 as usize], n.new_fn[id.0 as usize], ps.join(", "))
    }

    /// `<Prefix>Features`, the settings of the spec's `feature` declarations, passed to the parse functions
    /// The table of the spec's `diagnostic` declarations, `<prefix>diagnostic_info`, which looks a
    /// value up in it, and `<P>Levels`, the levels the parse functions report diagnostics at
    /// instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let n = self.n;
        let Some(dt) = c.diagnostic_type else { return };
        let cm = n.camel.clone();
        let dn = n.ty[dt.0 as usize].clone();
        let count = c.diagnostics.len();
        self.hl("/* The spec's `diagnostic` declarations, in order (a diagnostic's index is its tag). */");
        self.hl(format!("extern const {}DiagnosticInfo {}[{}];", cm, n.diag_table, count));
        self.hl("/* The declaration of a diagnostic: its code and name. */");
        self.hl(format!("const {}DiagnosticInfo *{}(const {} *d);", cm, n.diag_info, dn));
        self.hl("");
        self.hl("/* The level each diagnostic is reported at. LEVEL_DEFAULT (zero) keeps the level the check");
        self.hl(" * function reports it at; LEVEL_NONE drops it. */");
        self.hl("typedef struct {");
        for d in &c.diagnostics {
            self.hl(format!("    {}Level {};", cm, c_field(&d.field())));
        }
        self.hl(format!("}} {};", n.levels));
        self.hl("");
        self.hl("/* Set the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`); false if");
        self.hl(" * there is none. */");
        let set = format!("bool {}levels_set({} *levels, const char *name_or_code, {}Level level)", n.lower, n.levels, cm);
        self.hl(format!("{};", set));
        self.hl("");
    }

    /// The definitions of `levels`' declarations (in the .c file, after the runtime)
    fn levels_impl(&mut self) {
        let c = self.c;
        let n = self.n;
        let Some(dt) = c.diagnostic_type else { return };
        let cm = n.camel.clone();
        let dn = n.ty[dt.0 as usize].clone();
        let count = c.diagnostics.len();
        let set = format!("bool {}levels_set({} *levels, const char *name_or_code, {}Level level)", n.lower, n.levels, cm);
        self.line(format!("const {}DiagnosticInfo {}[{}] = {{", cm, n.diag_table, count));
        for d in &c.diagnostics {
            self.line(format!("    {{{}, {}}},", c_str(d.code.as_deref().unwrap_or("")), c_str(&d.kebab())));
        }
        self.line("};");
        self.line("");
        self.line(format!("const {}DiagnosticInfo *{}(const {} *d) {{", cm, n.diag_info, dn));
        self.line(format!("    return &{}[d->tag];", n.diag_table));
        self.line("}");
        self.line("");
        self.line(format!("{} {{", set));
        for d in &c.diagnostics {
            let mut conds = vec![format!("strcmp(name_or_code, {}) == 0", c_str(&d.kebab()))];
            conds.extend(d.code.iter().map(|x| format!("strcmp(name_or_code, {}) == 0", c_str(x))));
            self.line(format!("    if ({}) {{", conds.join(" || ")));
            self.line(format!("        levels->{} = level;", c_field(&d.field())));
            self.line("        return true;");
            self.line("    }");
        }
        self.line("    return false;");
        self.line("}");
        self.line("");
        self.line(format!("static {}Level ty_level_of(const void *levels, const void *d) {{", cm));
        self.line(format!("    const {} *l = levels;", n.levels));
        self.line(format!("    switch (((const {} *)d)->tag) {{", dn));
        for d in &c.diagnostics {
            self.line(format!("    case {}: return l->{};", n.ctor_const[&(dt, d.ctor)], c_field(&d.field())));
        }
        self.line("    }");
        self.line(format!("    return {}LEVEL_DEFAULT;", n.upper));
        self.line("}");
        self.line("");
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
            self.hl(format!("/* Values of feature `{}`, in order. */", f.name));
            self.hl("typedef enum {");
            for v in vs {
                self.hl(format!("    {},", v));
            }
            self.hl(format!("}} {};", t));
            self.hl("");
        }
        self.hl("/* Which grammar the parser accepts: the spec's `feature` declarations. Zero-initialize for the defaults. */");
        self.hl("typedef struct {");
        for (f, (t, _)) in c.features.iter().zip(&n.feature_enum) {
            let ty = if f.is_bool() { "bool" } else { t.as_str() };
            self.hl(format!("    {} {};", ty, c_field(&f.name)));
        }
        self.hl(format!("}} {};", n.features));
        self.hl("");
    }

    fn externs(&mut self) {
        let c = self.c;
        let n = self.n;
        if c.externs.is_empty() {
            self.hl("/* The grammar declares no extern functions. */");
            self.hl(format!("struct {}Externs {{", n.camel));
            self.hl("    void *ctx;");
            self.hl("};");
            self.hl("");
            return;
        }
        self.hl("/* The extern functions declared in the grammar. Each receives ctx and the arena, stores its result");
        self.hl(" * in *out and returns NULL, or returns an error message reported at the rule being reduced. */");
        self.hl(format!("struct {}Externs {{", n.camel));
        self.hl("    void *ctx;");
        for (x, f) in c.externs.iter().zip(&n.externs) {
            let mut ps = vec!["void *ctx".to_string(), format!("{}Arena *arena", n.camel)];
            for (i, t) in x.params.iter().enumerate() {
                ps.push(decl(&self.ct(t), &format!("a{}", i)));
            }
            ps.push(decl(&ptr(&self.ct(&x.ret)), "out"));
            self.hl(format!("    const char *(*{})({});", f, ps.join(", ")));
        }
        self.hl("};");
        self.hl("");
    }

    fn constructors(&mut self) {
        let c = self.c;
        let n = self.n;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            match (&d.kind, n.kinds[i]) {
                (TypeKind::Variant(cs), Kind::Variant) => {
                    for k in 0..cs.len() {
                        let sig = self.ctor_sig(id, k);
                        let fields = Names::ctor_fields(c, id, k);
                        let a = helper_param("a", &fields);
                        self.line(format!("{} {{", sig));
                        self.line(format!("    {} *ty_n = ty_alloc({}, sizeof *ty_n);", n.ty[i], a));
                        self.line(format!("    ty_n->tag = {};", n.ctor_const[&(id, k)]));
                        match Names::ctor_user_loc(c, id, k) {
                            Some(j) => self.line(format!("    ty_n->loc = {};", fields[j])),
                            None => self.line(format!("    ty_n->loc = {};", helper_param("loc", &fields))),
                        }
                        let m = &n.ctor_member[&(id, k)];
                        for f in &fields {
                            self.line(format!("    ty_n->u.{}.{} = {};", m, f, f));
                        }
                        self.line("    return ty_n;");
                        self.line("}");
                        self.line("");
                    }
                }
                (TypeKind::Record(_), Kind::Record) => {
                    let sig = self.record_sig(id);
                    let fields = Names::record_fields(c, id);
                    self.line(format!("{} {{", sig));
                    self.line(format!("    {} *ty_n = ty_alloc({}, sizeof *ty_n);", n.ty[i], helper_param("a", &fields)));
                    for f in &fields {
                        self.line(format!("    ty_n->{} = {};", f, f));
                    }
                    self.line("    return ty_n;");
                    self.line("}");
                    self.line("");
                }
                _ => {}
            }
        }
    }

    /// Typed helpers for composite types.
    fn helpers(&mut self, comps: &[Composite]) {
        let n = self.n;
        let arena = format!("{}Arena *a", n.camel);
        for cp in comps {
            let (l, m) = (&cp.name, &cp.mangled);
            self.line(format!("static TY_UNUSED bool ty_zero_{}(TyCtx *cx, void **v, const {}Loc *l, const {}Loc *loc, void **out) {{", m, n.camel, n.camel));
            self.line("    (void)cx, (void)v, (void)l, (void)loc;");
            self.line(format!("    static {};", decl(l, "zero")));
            self.line("    *out = &zero;");
            self.line("    return true;");
            self.line("}");
            match &cp.ty {
                Ty::List(x) => {
                    let e = self.ct(x);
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
                    self.line(format!("static TY_UNUSED bool ty_freeze_{}(TyCtx *cx, void **v, const {}Loc *l, const {}Loc *loc, void **out) {{", m, n.camel, n.camel));
                    self.line("    (void)l, (void)loc;");
                    self.line("    const TyBuilder *b = v[0];");
                    self.line(format!("    {} r = {{b ? b->len : 0, NULL}};", l));
                    self.line("    if (r.len) {");
                    self.line("        r.items = ty_alloc_n(cx->arena, r.len, sizeof *r.items);");
                    if matches!(**x, Ty::Unit) {
                        // Tokens without a value carry NULL
                        self.line("        for (size_t i = r.len; b; b = b->tail) r.items[--i] = 0;");
                    } else {
                        self.line(format!("        for (size_t i = r.len; b; b = b->tail) r.items[--i] = *({})b->head;", ptr(&e)));
                    }
                    self.line("    }");
                    self.line("    *out = ty_box(cx->arena, &r, sizeof r);");
                    self.line("    return true;");
                    self.line("}");
                }
                Ty::Option(x) => {
                    let e = self.ct(x);
                    self.line(format!("static TY_UNUSED bool ty_some_{}(TyCtx *cx, void **v, const {}Loc *l, const {}Loc *loc, void **out) {{", m, n.camel, n.camel));
                    self.line("    (void)l, (void)loc;");
                    self.line(format!("    {} r = {{true, *({})v[0]}};", l, ptr(&e)));
                    self.line("    *out = ty_box(cx->arena, &r, sizeof r);");
                    self.line("    return true;");
                    self.line("}");
                }
                Ty::Map(k, v) => {
                    // Keys are int64_t (int, bool, enum) or strings; values are boxed
                    let (kt, vt, ot) = (self.ct(k), self.ct(v), self.ct(&Ty::option((**v).clone())));
                    let key = if **k == Ty::String { "(TyMapKey){.s = k}" } else { "(TyMapKey){.i = (int64_t)k}" };
                    let str_ = if **k == Ty::String { "true" } else { "false" };
                    self.line(format!("static TY_UNUSED {} ty_mapget_{}({}Map *m, {}) {{", ot, m, n.camel, decl(&kt, "k")));
                    self.line(format!("    {} = ty_map_get(m, {});", decl(&ptr(&vt), "p"), key));
                    if n.nilable(v) {
                        self.line("    return p ? *p : NULL;");
                    } else {
                        self.line(format!("    {} r = {{0}};", ot));
                        self.line("    if (p) {");
                        self.line("        r.has = true;");
                        self.line("        r.val = *p;");
                        self.line("    }");
                        self.line("    return r;");
                    }
                    self.line("}");
                    self.line(format!(
                        "static TY_UNUSED {}Map *ty_mapset_{}({}, {}Map *m, {}, {}) {{",
                        n.camel,
                        m,
                        arena,
                        n.camel,
                        decl(&kt, "k"),
                        decl(&vt, "v")
                    ));
                    self.line(format!("    {} = ty_alloc(a, sizeof *b);", decl(&ptr(&vt), "b")));
                    self.line("    *b = v;");
                    self.line(format!("    return ty_map_with(a, m, {}, {}, (void *)b);", str_, key));
                    self.line("}");
                    self.line(format!("static TY_UNUSED {}Map *ty_mapremove_{}({}, {}Map *m, {}) {{", n.camel, m, arena, n.camel, decl(&kt, "k")));
                    self.line(format!("    return ty_map_with(a, m, {}, {}, NULL);", str_, key));
                    self.line("}");
                }
                _ => {}
            }
        }
        // Options of pointers and other types (None as an EBNF action) are all zero
        self.line(format!("static TY_UNUSED bool ty_zero_ptr(TyCtx *cx, void **v, const {}Loc *l, const {}Loc *loc, void **out) {{", n.camel, n.camel));
        self.line("    (void)cx, (void)v, (void)l, (void)loc;");
        self.line("    static void *zero;");
        self.line("    *out = &zero;");
        self.line("    return true;");
        self.line("}");
        self.line("");
    }

    /// The spec's `fn` declarations (`ty_fn_<name>`). Like actions, they return false after reporting
    /// an error (at `loc_`, the location of the rule being reduced) and store their result in `*out`.
    fn funs(&mut self) {
        let camel = self.n.camel.clone();
        let mut defs = Vec::new();
        for fd in &self.c.funs {
            let mut f = FnGen::new(self.c, self.n);
            let mut params = Vec::new();
            let mut voids = vec!["(void)cx".to_string(), "(void)loc_".to_string()];
            for (p, t) in &fd.params {
                let v = f.fresh(p);
                params.push(format!(", {}", decl(&self.ct(t), &v)));
                voids.push(format!("(void){}", v));
                f.params.push(v.clone());
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "(*loc_)".into() };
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
                    f.emit(format!("*out = {};", r));
                    f.emit("return true;");
                }
            }
            let rt = self.ct(&fd.ret);
            let head = format!("static TY_UNUSED bool ty_fn_{}(TyCtx *cx, const {}Loc *loc_{}, {})", fd.name, camel, params.concat(), decl(&ptr(&rt), "out"));
            self.line(format!("{};", head));
            defs.push((head, voids, f.lines));
        }
        if !defs.is_empty() {
            self.line("");
        }
        for (head, voids, lines) in defs {
            self.line(format!("{} {{", head));
            self.line(format!("    {};", voids.join(", ")));
            for l in &lines {
                self.line(l);
            }
            self.line("}");
            self.line("");
        }
    }

    fn actions_and_tables(&mut self) {
        self.levels_impl();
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
            let pick = self.pick(p).map_or(-1, |j| j as i64);
            self.line(format!("    {{{}, {}, {}, {}}}, /* {} */", pr.lhs, pr.rhs.len(), pick, f, comment(&g.show_prod(p, None))));
        }
        self.line("};");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { c_str("end of input") } else { c_str(&g.terminals[i].name) }).collect();
        self.table("char *const", "ty_term_names", &names);
        let prefer: Vec<String> = g.prods.iter().map(|p| p.prefer.to_string()).collect();
        self.table("bool", "ty_prefer", &prefer);
        let ntn: Vec<String> = crate::backend::nonterm_names(self.c, g).iter().map(|x| c_str(x)).collect();
        self.table("char *const", "ty_nt_names", &ntn);
        let lhs: Vec<String> = g.prods.iter().map(|pr| c_str(&g.nonterms[pr.lhs].name)).collect();
        self.table("char *const", "ty_prod_lhs", &lhs);
        let mut flat = Vec::new();
        let mut starts = Vec::new();
        for pr in &g.prods {
            starts.push(format!("ty_rhs_flat + {}", flat.len()));
            flat.extend(pr.rhs.iter().map(|&x| c_str(g.sym_name(x))));
            flat.push("NULL".to_string());
        }
        self.table("char *const", "ty_rhs_flat", &flat);
        self.table("char *const *const", "ty_prod_rhs", &starts);
        for (elem, name, items) in self.tables.shared_arrays(&c_str) {
            self.table(&elem, &name, &items);
        }
        let multi = !self.c.features.is_empty();
        for (i, (rg, t)) in self.v.tables.iter().enumerate() {
            let suffix = if multi { format!("_{}", i) } else { String::new() };
            self.parse_tables(i, &suffix, rg, t);
        }
        if multi {
            let all: Vec<String> = (0..self.v.tables.len()).map(|i| format!("&ty_tables_{}", i)).collect();
            self.table("TyParseTables *const", "ty_tables_all", &all);
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.table("uint8_t", "ty_by_config", &by);
            let c = self.c;
            let strides = crate::backend::feature_strides(c);
            self.line(format!("static size_t ty_config({} f) {{", self.n.features));
            self.line("    size_t i = 0;");
            for (f, s) in c.features.iter().zip(&strides) {
                let fld = c_field(&f.name);
                if f.is_bool() {
                    self.line(format!("    if (f.{}) i += {};", fld, s));
                } else {
                    self.line(format!("    if ((unsigned)f.{} >= {}) {{", fld, f.values.len()));
                    self.line(format!("        fprintf(stderr, \"{}: invalid value of feature `{}`\\n\");", self.n.features, f.name));
                    self.line("        abort();");
                    self.line("    }");
                    self.line(format!("    i += (size_t)f.{} * {};", fld, s));
                }
            }
            self.line("    return i;");
            self.line("}");
            self.line(format!("static const TyParseTables *ty_tables_for({} f) {{", self.n.features));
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
        self.line(format!("static const TyParseTables {} = {{", nm("ty_tables")));
        for f in [
            "ty_act_cells".into(),
            "ty_goto_cells".into(),
            states[0].1.clone(),
            states[1].1.clone(),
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
        self.line(format!("static const {} {}[] = {{", elem, name));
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

    /// The symbol of the right-hand side whose value (the pointer to it, on the stack) is that of
    /// production `p`: such a production needs no function.
    fn pick(&self, p: usize) -> Option<usize> {
        let lhs_ty = &self.g.nonterms[self.g.prods[p].lhs].ty;
        match &self.g.prods[p].action {
            ProdAction::Identity => Some(0),
            ProdAction::OptSome => matches!(lhs_ty, Ty::Option(x) if self.n.nilable(x)).then_some(0),
            ProdAction::User(ua) => {
                // Evaluating inlined rules may have effects (errors)
                if ua.slots.iter().any(|s| matches!(s, SlotSrc::Inline(_))) {
                    return None;
                }
                let alt = &self.c.rules[ua.rule].alts[ua.alt];
                let TExprKind::Var(VarRef::Slot(i)) = &alt.action.kind else { return None };
                let SlotSrc::Rhs(j) = &ua.slots[*i] else { return None };
                // (A token without a value is NULL)
                (*lhs_ty != Ty::Unit && self.ct(&alt.items[*i].ty) == self.ct(lhs_ty)).then_some(*j)
            }
            _ => None,
        }
    }

    /// Emit the action function for a production and return its name.
    fn production_fn(&mut self, p: usize) -> String {
        if self.pick(p).is_some() {
            return "NULL".into();
        }
        let pr = &self.g.prods[p];
        let lhs_ty = &self.g.nonterms[pr.lhs].ty;
        let elem = |t: &Ty| match t {
            Ty::List(x) | Ty::Option(x) => (**x).clone(),
            _ => unreachable!("macro nonterminal of unexpected type"),
        };
        match &pr.action {
            ProdAction::Accept | ProdAction::BuilderNil => "ty_m_null".into(),
            ProdAction::OptNone => {
                if self.n.nilable(&elem(lhs_ty)) {
                    "ty_zero_ptr".into()
                } else {
                    format!("ty_zero_{}", self.mangle(lhs_ty))
                }
            }
            ProdAction::Identity => unreachable!("see pick"),
            ProdAction::OptSome => format!("ty_some_{}", self.mangle(lhs_ty)),
            ProdAction::ListEmpty => format!("ty_zero_{}", self.mangle(lhs_ty)),
            ProdAction::ListFreeze => format!("ty_freeze_{}", self.mangle(lhs_ty)),
            ProdAction::BuilderSingle => "ty_m_single".into(),
            ProdAction::BuilderCons { list, elem } => {
                let name = format!("ty_a{}", p);
                let camel = &self.n.camel;
                self.line(format!("/* {} */", comment(&self.g.show_prod(p, None))));
                self.line(format!("static bool {}(TyCtx *cx, void **v, const {}Loc *l, const {}Loc *loc, void **out) {{", name, camel, camel));
                self.line("    (void)l, (void)loc;");
                self.line(format!("    return ty_m_cons_(cx, v, {}, {}, out);", list, elem));
                self.line("}");
                self.line("");
                name
            }
            ProdAction::User(ua) => {
                let name = format!("ty_a{}", p);
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "(*loc_)".into());
                let rt = self.ct(lhs_ty);
                let camel = &self.n.camel;
                let _ = writeln!(self.out, "/* {} */", comment(&self.g.show_prod(p, None)));
                let _ = writeln!(self.out, "static bool {}(TyCtx *cx, void **v_, const {}Loc *l_, const {}Loc *loc_, void **out) {{", name, camel, camel);
                self.line("    (void)cx, (void)v_, (void)l_, (void)loc_;");
                for l in &f.lines {
                    self.out.push_str(l);
                    self.out.push('\n');
                }
                let _ = writeln!(self.out, "    {} = {};", decl(&rt, "r_"), r);
                self.line("    *out = ty_box(cx->arena, &r_, sizeof r_);");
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
        let has_value: Vec<String> = (0..self.g.terminals.len())
            .map(|t| (t >= FIRST_TOKEN && c.tokens.get(t - FIRST_TOKEN).is_some_and(|tok| tok.convert.is_some())).to_string())
            .collect();
        self.table("bool", "ty_has_value", &has_value);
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
        self.table("TyLexTables *const", "ty_lexers_all", &all);
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.table("uint8_t", "ty_lex_by_config", &by);
        self.line(format!("static const TyLexTables *ty_lexer_for({} f) {{", self.n.features));
        self.line("    return ty_lexers_all[ty_lex_by_config[ty_config(f)]];");
        self.line("}");
        self.line("");
    }

    /// `ty_lexer{suffix}`: lexer `i`
    fn lexer_tables(&mut self, suffix: &str, i: usize) {
        let l = self.tables.lex.as_ref().unwrap();
        let s = format!("static const TyLexTables ty_lexer{} = {{ty_byte_class, {}, ty_trans, ty_accept, {}, ty_has_value, ty_convert}};", suffix, l.num_classes, l.starts[i]);
        self.line(s);
    }

    fn convert_fn(&mut self) {
        let n = self.n;
        self.line(format!("static bool ty_convert(TyCtx *cx, int kind, const char *s, {}Loc loc, void **out) {{", n.camel));
        self.line("    (void)cx, (void)s, (void)loc;");
        self.line("    switch (kind) {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let Some(conv) = &tok.convert else { continue };
            self.line(format!("    case {}: {{ /* {} */", k + FIRST_TOKEN, comment(&tok.display())));
            match conv {
                Convert::Identity => self.line("        const char *r = s;"),
                Convert::Builtin(Builtin::IntOfString) => {
                    self.line("        int64_t r;");
                    self.line("        if (!ty_int_of_string(cx, s, loc, &r)) return false;");
                }
                Convert::Builtin(Builtin::FloatOfString) => {
                    self.line("        double r;");
                    self.line("        if (!ty_float_of_string(cx, s, loc, &r)) return false;");
                }
                Convert::Builtin(b) => panic!("unexpected conversion {:?}", b),
                Convert::Extern(i) => {
                    let x = &self.c.externs[*i];
                    self.line(format!("        {};", decl(&self.ct(&x.ret), "r")));
                    self.line(format!("        const char *m = cx->x->{}(cx->x->ctx, cx->arena, s, &r);", n.externs[*i]));
                    self.line("        if (m) return ty_fail(cx, m, loc);");
                }
            }
            self.line("        *out = ty_box(cx->arena, &r, sizeof r);");
            self.line("        return true;");
            self.line("    }");
        }
        self.line("    default:");
        self.line("        *out = NULL;");
        self.line("        return true;");
        self.line("    }");
        self.line("}");
    }

    // ---------------- S-expressions ----------------

    /// C expression computing the S-expression of `acc` (of type `t`) in arena `a`.
    fn sx(&self, t: &Ty, acc: &str) -> String {
        let n = self.n;
        match t {
            Ty::Int => format!("ty_sexp_int(a, {})", acc),
            Ty::Float => format!("ty_sexp_float(a, {})", acc),
            Ty::Bool => format!("ty_sexp_bool(a, {})", acc),
            Ty::String => format!("ty_sexp_str(a, {})", acc),
            Ty::Unit => format!("ty_sexp_unit(a, {})", acc),
            Ty::Loc => format!("ty_sexp_loc(a, {})", acc),
            Ty::Named(id) => format!("{}(a, {})", n.sexp_fn[id.0 as usize], acc),
            Ty::Option(x) if n.nilable(x) => format!("ty_sx_opt_{}(a, {})", self.mangle(x), acc),
            Ty::List(_) | Ty::Option(_) | Ty::Tuple(_) | Ty::Map(..) => format!("ty_sx_{}(a, {})", self.mangle(t), acc),
            Ty::Var(_) | Ty::Error => "\"?\"".into(),
        }
    }

    fn sexp(&mut self, comps: &[Composite]) {
        let c = self.c;
        let n = self.n;
        let arena = format!("{}Arena *a", n.camel);
        // Options of pointer types are not composites; collect them separately
        let mut ptr_opts: BTreeMap<String, Ty> = BTreeMap::new();
        let mut note = |t: &Ty| {
            if let Ty::Option(x) = t {
                if n.nilable(x) {
                    ptr_opts.insert(self.mangle(x), (**x).clone());
                }
            }
        };
        let mut all: Vec<Ty> = comps.iter().map(|cp| cp.ty.clone()).collect();
        for d in &c.types.decls {
            match &d.kind {
                TypeKind::Variant(cs) => cs.iter().for_each(|ct| all.extend(ct.payload.tys())),
                TypeKind::Record(fs) => fs.iter().for_each(|f| all.push(f.ty.clone())),
                TypeKind::Pending => {}
            }
        }
        for &s in &c.starts {
            all.push(c.rules[s].ty.clone());
        }
        for t in &all {
            match t {
                Ty::List(x) | Ty::Option(x) => {
                    note(t);
                    note(x);
                }
                Ty::Tuple(ts) => ts.iter().for_each(&mut note),
                _ => {}
            }
        }
        // Prototypes
        for (m, x) in &ptr_opts {
            self.line(format!("static TY_UNUSED const char *ty_sx_opt_{}({}, {});", m, arena, decl(&self.ct(x), "v")));
        }
        for cp in comps {
            self.line(format!("static TY_UNUSED const char *ty_sx_{}({}, {} v);", cp.mangled, arena, cp.name));
        }
        for (m, x) in &ptr_opts {
            self.line(format!("static const char *ty_sx_opt_{}({}, {}) {{", m, arena, decl(&self.ct(x), "v")));
            self.line(format!("    return v ? ty_cat(a, \"(Some \", ty_cat(a, {}, \")\")) : \"None\";", self.sx(x, "v")));
            self.line("}");
        }
        for cp in comps {
            self.line(format!("static const char *ty_sx_{}({}, {} v) {{", cp.mangled, arena, cp.name));
            match &cp.ty {
                Ty::List(x) => {
                    self.line("    TyBuf b = {a, 0, 0, 0};");
                    self.line("    ty_buf_str(&b, \"[\");");
                    self.line("    for (size_t i = 0; i < v.len; i++) {");
                    self.line("        if (i) ty_buf_str(&b, \" \");");
                    self.line(format!("        ty_buf_str(&b, {});", self.sx(x, "v.items[i]")));
                    self.line("    }");
                    self.line("    ty_buf_str(&b, \"]\");");
                    self.line("    return ty_buf_done(&b);");
                }
                Ty::Option(x) => {
                    self.line(format!("    return v.has ? ty_cat(a, \"(Some \", ty_cat(a, {}, \")\")) : \"None\";", self.sx(x, "v.val")));
                }
                Ty::Tuple(ts) => {
                    let parts: Vec<String> = ts.iter().enumerate().map(|(i, t)| self.sx(t, &format!("v.f{}", i))).collect();
                    self.line(format!("    const char *p[] = {{{}, NULL}};", parts.join(", ")));
                    self.line("    return ty_sexp_join(a, \"#(\", \"\", p, \")\");");
                }
                Ty::Map(k, x) => {
                    let kt = self.ct(k);
                    let of_key = match &**k {
                        Ty::String => "ks[i].s".to_string(),
                        Ty::Int => "ks[i].i".to_string(),
                        Ty::Bool => "ks[i].i != 0".to_string(),
                        _ => format!("({})ks[i].i", kt),
                    };
                    self.line("    size_t len;");
                    self.line("    TyMapKey *ks = ty_map_keys(a, v, &len);");
                    self.line("    TyBuf b = {a, 0, 0, 0};");
                    self.line("    ty_buf_str(&b, \"(Map\");");
                    self.line("    for (size_t i = 0; i < len; i++) {");
                    self.line(format!("        {} = {};", decl(&kt, "k"), of_key));
                    self.line(format!("        {} = *({})ty_map_get(v, ks[i]);", decl(&self.ct(x), "x"), ptr(&self.ct(x))));
                    self.line("        ty_buf_str(&b, \" (\");");
                    self.line(format!("        ty_buf_str(&b, {});", self.sx(k, "k")));
                    self.line("        ty_buf_str(&b, \" \");");
                    self.line(format!("        ty_buf_str(&b, {});", self.sx(x, "x")));
                    self.line("        ty_buf_str(&b, \")\");");
                    self.line("    }");
                    self.line("    ty_buf_str(&b, \")\");");
                    self.line("    return ty_buf_done(&b);");
                }
                _ => unreachable!(),
            }
            self.line("}");
        }
        self.line("");
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type || matches!(d.kind, TypeKind::Pending) {
                continue;
            }
            let ty = Ty::Named(id);
            self.line(format!("const char *{}({}, {}) {{", n.sexp_fn[i], arena, decl(&self.ct(&ty), "v")));
            match &d.kind {
                TypeKind::Variant(cs) => {
                    let enum_ = d.is_enum();
                    self.line(if enum_ { "    switch (v) {" } else { "    switch (v->tag) {" });
                    for (k, ct) in cs.iter().enumerate() {
                        self.line(format!("    case {}: {{", n.ctor_const[&(id, k)]));
                        if enum_ {
                            self.line("        (void)a;");
                            self.line(format!("        return {};", c_str(&ct.name)));
                            self.line("    }");
                            continue;
                        }
                        let fields = Names::ctor_fields(c, id, k);
                        let m = &n.ctor_member[&(id, k)];
                        let mut parts = Vec::new();
                        for (j, (f, fty)) in fields.iter().zip(ct.payload.tys()).enumerate() {
                            let s = self.sx(&fty, &format!("v->u.{}.{}", m, f));
                            match &ct.payload {
                                Payload::Record(fs) => parts.push(format!("ty_cat(a, {}, {})", c_str(&format!(":{} ", fs[j].name)), s)),
                                _ => parts.push(s),
                            }
                        }
                        parts.push("NULL".into());
                        self.line(format!("        const char *p[] = {{{}}};", parts.join(", ")));
                        self.line(format!("        return ty_sexp_join(a, \"(\", {}, p, \")\");", c_str(&ct.name)));
                        self.line("    }");
                    }
                    self.line("    }");
                    self.line("    abort();");
                }
                TypeKind::Record(fs) => {
                    let mut parts = Vec::new();
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        parts.push(format!("ty_cat(a, {}, {})", c_str(&format!(":{} ", fd.name)), self.sx(&fd.ty, &format!("v->{}", f))));
                    }
                    parts.push("NULL".into());
                    self.line(format!("    const char *p[] = {{{}}};", parts.join(", ")));
                    self.line(format!("    return ty_sexp_join(a, \"{{\", {}, p, \"}}\");", c_str(&d.name)));
                }
                TypeKind::Pending => {}
            }
            self.line("}");
            self.line("");
        }
    }

    /// `ty_copy_diagnostic`, a deep copy of a diagnostic in another arena, with `ty_cp_<type>` for the
    /// types in it.
    fn copies(&mut self) {
        let c = self.c;
        let n = self.n;
        let Some(dt) = c.diagnostic_type else { return };
        if c.rules.iter().all(|r| r.check.is_none()) {
            return;
        }
        // The types that a diagnostic consists of
        let mut tys = vec![Ty::Named(dt)];
        let mut seen: HashSet<String> = HashSet::from([self.mangle(&tys[0])]);
        let mut i = 0;
        while i < tys.len() {
            let parts: Vec<Ty> = match &tys[i] {
                Ty::Named(id) => match (&c.types.decls[id.0 as usize].kind, n.kind(*id)) {
                    (TypeKind::Variant(cs), Kind::Variant) => cs.iter().flat_map(|ct| ct.payload.tys()).collect(),
                    (TypeKind::Record(fs), Kind::Record) => fs.iter().map(|f| f.ty.clone()).collect(),
                    _ => vec![],
                },
                Ty::List(x) | Ty::Option(x) => vec![(**x).clone()],
                Ty::Tuple(ts) => ts.clone(),
                Ty::Map(k, v) => vec![(**k).clone(), (**v).clone()],
                _ => vec![],
            };
            for t in parts {
                let t = match t {
                    Ty::Option(x) if n.nilable(&x) => *x,
                    t => t,
                };
                if t != Ty::String && self.copied(&t) && seen.insert(self.mangle(&t)) {
                    tys.push(t);
                }
            }
            i += 1;
        }
        let sig = |t: &Ty| {
            let ct = self.ct(t);
            format!("static {}({}Arena *a, {})", decl(&ct, &format!("ty_cp_{}", self.mangle(t))), n.camel, decl(&ct, "v"))
        };
        let sigs: Vec<String> = tys.iter().map(sig).collect();
        sigs.iter().for_each(|s| self.line(format!("{};", s)));
        for (t, sig) in tys.iter().zip(&sigs) {
            self.line(format!("{} {{", sig));
            match t {
                Ty::Named(id) if n.kind(*id) == Kind::SyntaxError => {
                    self.line("    if (!v) return NULL;");
                    self.line(format!("    {} *r = ty_box(a, v, sizeof *v);", n.ty[id.0 as usize]));
                    self.line(format!("    r->message = {};", self.cp(&Ty::String, "v->message")));
                    self.line(format!("    r->found = {};", self.cp(&Ty::String, "v->found")));
                    self.line("    r->expected.items = ty_alloc_n(a, v->expected.len ? v->expected.len : 1, sizeof *r->expected.items);");
                    self.line(format!("    for (size_t i = 0; i < v->expected.len; i++) r->expected.items[i] = {};", self.cp(&Ty::String, "v->expected.items[i]")));
                    self.line("    return r;");
                }
                Ty::Named(id) => {
                    self.line("    if (!v) return NULL;");
                    self.line(format!("    {} *r = ty_box(a, v, sizeof *v);", n.ty[id.0 as usize]));
                    match &c.types.decls[id.0 as usize].kind {
                        TypeKind::Variant(cs) => {
                            self.line("    switch (v->tag) {");
                            for (k, ct) in cs.iter().enumerate() {
                                self.line(format!("    case {}:", n.ctor_const[&(*id, k)]));
                                let m = &n.ctor_member[&(*id, k)];
                                for (f, t) in Names::ctor_fields(c, *id, k).iter().zip(ct.payload.tys()) {
                                    if self.copied(&t) {
                                        self.line(format!("        r->u.{}.{} = {};", m, f, self.cp(&t, &format!("v->u.{}.{}", m, f))));
                                    }
                                }
                                self.line("        break;");
                            }
                            self.line("    }");
                        }
                        TypeKind::Record(fs) => {
                            for (f, fd) in Names::record_fields(c, *id).iter().zip(fs) {
                                if self.copied(&fd.ty) {
                                    self.line(format!("    r->{} = {};", f, self.cp(&fd.ty, &format!("v->{}", f))));
                                }
                            }
                        }
                        TypeKind::Pending => {}
                    }
                    self.line("    return r;");
                }
                Ty::List(x) => {
                    self.line(format!("    {} r = {{v.len, NULL}};", self.ct(t)));
                    self.line("    if (!v.len) return r;");
                    self.line("    r.items = ty_alloc_n(a, v.len, sizeof *r.items);");
                    self.line(format!("    for (size_t i = 0; i < v.len; i++) r.items[i] = {};", self.cp(x, "v.items[i]")));
                    self.line("    return r;");
                }
                Ty::Option(x) => {
                    self.line(format!("    if (v.has) v.val = {};", self.cp(x, "v.val")));
                    self.line("    return v;");
                }
                Ty::Tuple(ts) => {
                    for (i, t) in ts.iter().enumerate() {
                        if self.copied(t) {
                            self.line(format!("    v.f{} = {};", i, self.cp(t, &format!("v.f{}", i))));
                        }
                    }
                    self.line("    return v;");
                }
                Ty::Map(k, x) => {
                    let vt = self.ct(x);
                    self.line(format!("    {}Map *r = NULL;", n.camel));
                    self.line("    TyMapTable *d = v ? ty_map_data(v) : NULL;");
                    self.line("    for (size_t i = 0; d && i < d->cap; i++) {");
                    self.line("        if (d->state[i] != 1) continue;");
                    self.line("        TyMapKey k = d->keys[i];");
                    if **k == Ty::String {
                        self.line(format!("        k.s = {};", self.cp(&Ty::String, "k.s")));
                    }
                    self.line(format!("        {} = ty_alloc(a, sizeof *b);", decl(&ptr(&vt), "b")));
                    let of = format!("*({})d->vals[i]", ptr(&vt));
                    self.line(format!("        *b = {};", if self.copied(x) { self.cp(x, &of) } else { of }));
                    self.line("        if (r) ty_map_put(r->root, k, b);");
                    self.line("        else r = ty_map_with(a, NULL, d->str, k, b);");
                    self.line("    }");
                    self.line("    return r;");
                }
                _ => unreachable!(),
            }
            self.line("}");
        }
        let dn = &n.ty[dt.0 as usize];
        let t = Ty::Named(dt);
        if n.kind(dt) == Kind::Enum {
            self.line(format!("static void *ty_copy_diagnostic({}Arena *a, const void *d) {{ return ty_box(a, d, sizeof({})); }}", n.camel, dn));
        } else {
            self.line(format!("static void *ty_copy_diagnostic({}Arena *a, const void *d) {{ return {}; }}", n.camel, self.cp(&t, &format!("({} *)d", dn))));
        }
        self.line("");
    }

    /// Whether values of the type refer to memory, so that a copy for another arena is not the value.
    fn copied(&self, t: &Ty) -> bool {
        match t {
            Ty::String | Ty::List(_) | Ty::Map(..) => true,
            Ty::Named(id) => !matches!(self.n.kind(*id), Kind::Enum | Kind::Pending),
            Ty::Option(x) => self.copied(x),
            Ty::Tuple(ts) => ts.iter().any(|t| self.copied(t)),
            _ => false,
        }
    }

    /// A copy of the value `acc`.
    fn cp(&self, t: &Ty, acc: &str) -> String {
        match t {
            _ if !self.copied(t) => acc.to_string(),
            Ty::String => format!("{}arena_strdup(a, {})", self.n.lower, acc),
            // (A pointer or NULL)
            Ty::Option(x) if self.n.nilable(x) => self.cp(x, acc),
            _ => format!("ty_cp_{}(a, {})", self.mangle(t), acc),
        }
    }

    fn api(&mut self) {
        let c = self.c;
        let n = self.n;
        let (cm, lo) = (n.camel.clone(), n.lower.clone());
        let has_ext = self.has_ext();
        let ext_param = if has_ext { format!(", const {}Externs *x", cm) } else { String::new() };
        let multi = !c.features.is_empty();
        let tables = if multi { "ty_tables_for(features)" } else { "&ty_tables" };
        let fparam = if multi { format!(", {} features", n.features) } else { String::new() };
        let fpass = if multi { ", features" } else { "" };
        let ext_arg = if has_ext { "x" } else { "NULL" };
        // The parse functions also take the levels of the diagnostics, after the features
        let (pparam, ppass) = if n.levels.is_empty() {
            (fparam.clone(), fpass.to_string())
        } else {
            (format!("{}, const {} *levels", fparam, n.levels), format!("{}, levels", fpass))
        };
        let level_of = if n.levels.is_empty() { "NULL" } else { "levels ? ty_level_of : NULL" };
        let levels_arg = if n.levels.is_empty() { "NULL" } else { "levels" };
        self.hl("/* ---------------- Parser API ---------------- */");
        self.hl("");
        let lex = if c.tokens_vary { "ty_lexer_for(features)" } else { "&ty_lexer" };
        if !c.lexers.is_empty() {
            self.hl("/* Split text[0..len) into tokens. The last token is EOF; lexical errors become ERROR tokens. */");
            let tparam = if c.tokens_vary { fparam.as_str() } else { "" };
            let sig = format!("{}Tokens {}tokenize({}Arena *a, const char *text, size_t len{}{})", cm, lo, cm, ext_param, tparam);
            self.hl(format!("{};", sig));
            self.hl("");
            self.line(format!("{} {{", sig));
            self.line(format!("    return ty_lex({}, a, text, len, {});", lex, ext_arg));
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
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let rt = self.ct(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let snake = c_ident(&r.name);
            let res = claim(format!("{}{}Result", cm, camel_case(&snake)));
            let f_parse = claim(format!("{}parse_{}", lo, snake));
            let f_try = claim(format!("{}try_parse_{}", lo, snake));
            let f_parse_t = claim(format!("{}parse_{}_tokens", lo, snake));
            let f_try_t = claim(format!("{}try_parse_{}_tokens", lo, snake));
            let f_start = claim(format!("{}start_{}", lo, snake));
            let f_sexp = claim(format!("{}sexp_start_{}", lo, snake));
            let f_check = r.check.map(|_| claim(format!("{}check_{}", lo, snake)));
            let out_p = decl(&ptr(&rt), "out");
            // The parse functions from a text and from tokens differ in their source
            let from_text = format!("ty_from_text({}, a, text, len, {})", lex, ext_arg);
            let run_params = format!("({}Arena *a, TySource *src{}{}", cm, ext_param, pparam);
            let run_args = format!("(a, &src{}{}", if has_ext { ", x" } else { "" }, ppass);
            self.hl(format!("/* Result of {} (with error recovery). value is meaningful only if accepted. */", f_try));
            self.hl("typedef struct {");
            self.hl(format!("    {};", decl(&rt, "value")));
            self.hl(format!("    {}Errors errors;", cm));
            self.hl("    bool accepted;");
            self.hl(format!("    {}Reports diagnostics; /* what the `#[check]` function reported (empty without one) */", cm));
            self.hl(format!("}} {};", res));
            self.hl("");
            self.line(format!("static bool ty_parse_{}{}, {}, {}SyntaxError **err) {{", k, run_params, out_p, cm));
            let unused_levels = r.check.is_none() && !n.levels.is_empty();
            if unused_levels {
                self.line("    (void)levels;");
            }
            self.line(format!("    {}SyntaxError *e = NULL;", cm));
            self.line(format!("    void *v = {}({}, {}, a, src, {}, &e);", if c.glr { "ty_glr_run" } else { "ty_run" }, tables, state, ext_arg));
            self.line("    if (e) {");
            self.line("        if (err) *err = e;");
            self.line("        return false;");
            self.line("    }");
            // `#[check(f)]`: its reports, in the block `run_check` opens (`rs`)
            let run_check = |f: usize, v: &str, lv: &str| {
                format!(
                    "TyReporter rep = {{a, {}, {}, {}, NULL, 0, 0}};\n        TyCtx cx = {{ty_scratch_open(a), {}, NULL, ty_no_loc, &rep}};\n        char u;\n        {}Reports rs = ty_reports_done(&cx, ty_fn_{}(&cx, &ty_no_loc, {}, &u));",
                    if c.diagnostic_type.is_some() { "ty_copy_diagnostic" } else { "NULL" }, level_of, lv, ext_arg, cm, c.funs[f].name, v
                )
            };
            if let Some(f) = r.check {
                // The first error-level report fails the parse
                self.line(format!("    {{\n        {}", run_check(f, &format!("*({})v", ptr(&rt)), levels_arg)));
                self.line(format!("        {}SyntaxError *ce = ty_first_error(a, rs);", cm));
                self.line("        if (ce) {");
                self.line("            if (err) *err = ce;");
                self.line("            return false;");
                self.line("        }");
                self.line("    }");
            }
            self.line(format!("    if (out) *out = *({})v;", ptr(&rt)));
            self.line("    return true;");
            self.line("}");
            self.line("");
            self.line(format!("static {} ty_try_parse_{}{}) {{", res, k, run_params));
            if unused_levels {
                self.line("    (void)levels;");
            }
            self.line(format!("    {} r;", res));
            self.line("    memset(&r, 0, sizeof r);");
            self.line(format!("    void *v = {}({}, {}, a, src, {}, &r.errors, &r.accepted);", if c.glr { "ty_glr_run_recover" } else { "ty_run_recover" }, tables, state, ext_arg));
            self.line(format!("    if (r.accepted) r.value = *({})v;", ptr(&rt)));
            if let Some(f) = r.check {
                self.line("    if (r.accepted) {");
                self.line(format!("        {}", run_check(f, "r.value", levels_arg)));
                self.line("        r.diagnostics = rs;");
                self.line("    }");
            }
            self.line("    return r;");
            self.line("}");
            self.line("");
            if !c.lexers.is_empty() {
                self.hl(format!("/* Parse text[0..len) as `{}`. Stops at the first error: returns false and sets *err. */", r.name));
                let sig = format!(
                    "bool {}({}Arena *a, const char *text, size_t len{}{}, {}, {}SyntaxError **err)",
                    f_parse, cm, ext_param, pparam, out_p, cm
                );
                self.hl(format!("{};", sig));
                self.line(format!("{} {{", sig));
                self.line(format!("    TySource src = {};", from_text));
                self.line(format!("    return ty_parse_{}{}, out, err);", k, run_args));
                self.line("}");
                self.line("");
                self.hl(format!("/* Parse text[0..len) as `{}` with error recovery. */", r.name));
                let sig = format!("{} {}({}Arena *a, const char *text, size_t len{}{})", res, f_try, cm, ext_param, pparam);
                self.hl(format!("{};", sig));
                self.line(format!("{} {{", sig));
                self.line(format!("    TySource src = {};", from_text));
                self.line(format!("    return ty_try_parse_{}{});", k, run_args));
                self.line("}");
                self.line("");
            }
            self.hl("/* Parse a token sequence produced by an external lexer. It must end with EOF (kind 0). */");
            let sig = format!("bool {}({}Arena *a, {}Tokens tokens{}{}, {}, {}SyntaxError **err)", f_parse_t, cm, cm, ext_param, pparam, out_p, cm);
            self.hl(format!("{};", sig));
            self.line(format!("{} {{", sig));
            self.line("    TySource src = ty_from_tokens(tokens);");
            self.line(format!("    return ty_parse_{}{}, out, err);", k, run_args));
            self.line("}");
            self.line("");
            self.hl("/* Parse a token sequence with error recovery. ERROR tokens are reported as errors. */");
            let sig = format!("{} {}({}Arena *a, {}Tokens tokens{}{})", res, f_try_t, cm, cm, ext_param, pparam);
            self.hl(format!("{};", sig));
            self.line(format!("{} {{", sig));
            self.line("    TySource src = ty_from_tokens(tokens);");
            self.line(format!("    return ty_try_parse_{}{});", k, run_args));
            self.line("}");
            self.line("");
            // `<prefix>check_<rule>`: the check function on a value of the rule
            if let (Some(name), Some(f)) = (f_check, r.check) {
                self.hl(format!("/* What `#[check]` reports on a value of `{}`, in the order it reports it (allocated in a). An", r.name));
                self.hl(" * error raised in the check function (`fail`) is the last report, an error. */");
                let lp = if n.levels.is_empty() { String::new() } else { format!(", const {} *levels", n.levels) };
                let sig = format!("{}Reports {}({}Arena *a, {}{}{})", cm, name, cm, decl(&rt, "value"), ext_param, lp);
                self.hl(format!("{};", sig));
                self.line(format!("{} {{", sig));
                self.line(format!("    {}", run_check(f, "value", levels_arg).replace("\n        ", "\n    ")));
                self.line("    return rs;");
                self.line("}");
                self.line("");
            }
            if !c.glr {
                self.hl(format!("/* Entry point of the checkpoint API. On ACCEPTED, value points to a {}. */", rt.trim_end()));
                let sig = format!("{}Checkpoint {}({}Arena *a{}{})", cm, f_start, cm, ext_param, fparam);
                self.hl(format!("{};", sig));
                self.line(format!("{} {{", sig));
                self.line(format!("    return ty_start({}, {}, a, {});", tables, state, ext_arg));
                self.line("}");
                self.line("");
            }
            self.hl(format!("/* S-expression of a `{}` result (a top-level option is shown as its value). */", r.name));
            let sig = format!("const char *{}({}Arena *a, {})", f_sexp, cm, decl(&rt, "v"));
            self.hl(format!("{};", sig));
            self.hl("");
            self.line(format!("{} {{", sig));
            match &r.ty {
                Ty::Option(x) if n.nilable(x) => self.line(format!("    return v ? {} : \"None\";", self.sx(x, "v"))),
                Ty::Option(x) => self.line(format!("    return v.has ? {} : \"None\";", self.sx(x, "v.val"))),
                t => self.line(format!("    return {};", self.sx(t, "v"))),
            }
            self.line("}");
            self.line("");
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
        let mut used: HashSet<String> = KEYWORDS.iter().chain(LOCALS).map(|s| s.to_string()).collect();
        used.insert("r_".into());
        FnGen { c, n, lines: vec![], indent: 1, used, scope: vec![], params: vec![] }
    }

    fn ct(&self, t: &Ty) -> String {
        self.n.ct(self.c, t)
    }

    fn mangle(&self, t: &Ty) -> String {
        self.n.mangle(self.c, t)
    }

    fn emit(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("{}{}", "    ".repeat(self.indent), s.as_ref()));
    }

    fn fresh(&mut self, base: &str) -> String {
        let mut base = c_ident(base);
        let lower = base.to_ascii_lowercase();
        if lower.starts_with("ty") || lower.starts_with(&self.n.lower.to_ascii_lowercase()) || lower.starts_with(&self.n.camel.to_ascii_lowercase()) {
            base = format!("u_{}", base);
        }
        let mut cand = base.clone();
        let mut k = 2;
        while self.used.contains(&cand) || self.n.taken.contains(&cand) {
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
        self.emit(format!("{} = {};", decl(&ct, &v), value));
        self.emit(format!("(void){};", v));
        v
    }

    /// Declare a zero-initialized variable.
    fn declare_zero(&mut self, base: &str, ty: &Ty) -> String {
        let v = self.fresh(base);
        let ct = self.ct(ty);
        self.emit(format!("{} = {{0}};", decl(&ct, &v)));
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

    /// Value of a right-hand-side slot.
    fn slot(&self, ty: &Ty, j: usize) -> String {
        match ty {
            Ty::Unit => "(char)0".into(),
            _ => format!("(*({})v_[{}])", ptr(&self.ct(ty)), j),
        }
    }

    fn user_action(&mut self, ua: &UserAction, loc: String) -> String {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        let mut slot_locs = Vec::new();
        for (i, src) in ua.slots.iter().enumerate() {
            let item = &alt.items[i];
            match src {
                SlotSrc::Rhs(j) => {
                    let get = self.slot(&item.ty, *j);
                    match &item.binder {
                        Some(b) => {
                            let v = self.declare(b, &item.ty, &get);
                            slots.push(v);
                        }
                        None => slots.push(get),
                    }
                    slot_locs.push(format!("l_[{}]", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("loc");
                    let camel = self.n.camel.clone();
                    self.emit(format!("{}Loc {} = ty_range_loc(l_, {}, {}, *loc_);", camel, lv, inner.range.0, inner.range.1));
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

    fn expr(&mut self, e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        let n = self.n;
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(x)) => self.lookup(x),
            TExprKind::Int(v) => c_int(*v),
            TExprKind::Float(f) => c_float(*f),
            TExprKind::Str(s) => c_str(s),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "(char)0".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                if c.types.get(*ty).is_enum() {
                    return n.ctor_const[&(*ty, *ctor)].clone();
                }
                let mut parts = vec!["cx->arena".to_string()];
                if Names::ctor_user_loc(c, *ty, *ctor).is_none() {
                    parts.push(cx.loc.clone());
                }
                for a in args {
                    parts.push(self.expr(a, cx));
                }
                format!("{}({})", n.ctor_fn[&(*ty, *ctor)], parts.join(", "))
            }
            TExprKind::Record { ty, fields } => {
                let mut parts = vec!["cx->arena".to_string()];
                for f in fields {
                    parts.push(self.expr(f, cx));
                }
                format!("{}({})", n.new_fn[ty.0 as usize], parts.join(", "))
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                let f = &Names::record_fields(c, *ty)[*field];
                format!("{}->{}", paren(&v), f)
            }
            TExprKind::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("(({}){{{}}})", self.ct(&e.ty), parts.join(", "))
            }
            TExprKind::List(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                let Ty::List(et) = &e.ty else { unreachable!() };
                let lt = self.ct(&e.ty);
                if parts.is_empty() {
                    return format!("(({}){{0, NULL}})", lt);
                }
                let et_ = self.ct(et);
                let arr = if et_.ends_with('*') { format!("{}[]", et_) } else { format!("{} []", et_) };
                format!("ty_list_{}(cx->arena, {}, ({}){{{}}})", self.mangle(&e.ty), parts.len(), arr, parts.join(", "))
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                format!("ty_cons_{}(cx->arena, {}, {})", self.mangle(&e.ty), hv, tv)
            }
            TExprKind::Append(a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                format!("ty_append_{}(cx->arena, {}, {})", self.mangle(&e.ty), av, bv)
            }
            TExprKind::None => {
                if let Ty::Option(x) = &e.ty {
                    if n.nilable(x) {
                        return "NULL".into();
                    }
                }
                format!("(({}){{0}})", self.ct(&e.ty))
            }
            TExprKind::Some(x) => {
                let v = self.expr(x, cx);
                if n.nilable(&x.ty) {
                    v
                } else {
                    format!("(({}){{true, {}}})", self.ct(&e.ty), v)
                }
            }
            TExprKind::Call(Callee::Report(l), args) => {
                // The message and the location are evaluated only if the report is kept. An option
                // of a diagnostic is a pointer (NULL: none)
                let d = if self.c.diagnostic_type.is_some() {
                    let v = self.expr(&args[0], cx);
                    self.declare("d", &args[0].ty, &v)
                } else {
                    "NULL".to_string()
                };
                let lv = format!("{}LEVEL_{}", n.upper, l.name().to_ascii_uppercase());
                let lvar = self.fresh("l");
                self.emit(format!("{}Level {} = ty_report_level(cx, {}, {});", n.camel, lvar, lv, d));
                let lv = lvar;
                self.emit(format!("if ({} != {}LEVEL_NONE) {{", lv, n.upper));
                let (body, _) = self.block(|s| {
                    let m = s.expr(&args[1], cx);
                    let at = s.expr(&args[2], cx);
                    s.emit(format!("ty_report_add(cx, {}, {}, {}, {});", lv, d, m, at));
                    String::new()
                });
                self.lines.extend(body);
                self.emit("}");
                "(char)0".into()
            }
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                // Calls are hoisted into statements so they are evaluated left to right in every language
                match callee {
                    Callee::Builtin(Builtin::IntOfString) | Callee::Builtin(Builtin::FloatOfString) => {
                        let f = if matches!(callee, Callee::Builtin(Builtin::IntOfString)) { "ty_int_of_string" } else { "ty_float_of_string" };
                        let v = self.declare_zero("c", &e.ty);
                        self.emit(format!("if (!{}(cx, {}, {}, &{})) return false;", f, a[0], cx.loc, v));
                        v
                    }
                    Callee::Builtin(Builtin::StringOfInt) => self.declare("c", &e.ty, &format!("ty_string_of_int(cx->arena, {})", a[0])),
                    Callee::Builtin(Builtin::MapEmpty) => format!("(({})NULL)", self.ct(&e.ty)),
                    Callee::Builtin(Builtin::MapGet) => {
                        let call = format!("ty_mapget_{}({}, {})", self.mangle(&args[0].ty), a[0], a[1]);
                        self.declare("c", &e.ty, &call)
                    }
                    Callee::Builtin(Builtin::MapSet) => {
                        let call = format!("ty_mapset_{}(cx->arena, {}, {}, {})", self.mangle(&args[0].ty), a[0], a[1], a[2]);
                        self.declare("c", &e.ty, &call)
                    }
                    Callee::Builtin(Builtin::MapRemove) => {
                        let call = format!("ty_mapremove_{}(cx->arena, {}, {})", self.mangle(&args[0].ty), a[0], a[1]);
                        self.declare("c", &e.ty, &call)
                    }
                    Callee::Builtin(Builtin::StringConcat) => self.declare("c", &e.ty, &format!("ty_concat(cx->arena, {})", a[0])),
                    Callee::Builtin(Builtin::ListRev) => {
                        let call = format!("ty_rev_{}(cx->arena, {})", self.mangle(&e.ty), a[0]);
                        self.declare("c", &e.ty, &call)
                    }
                    Callee::Builtin(Builtin::ListLength) => self.declare("c", &e.ty, &format!("(int64_t){}.len", paren(&a[0]))),
                    Callee::Builtin(Builtin::Trace) => a[0].clone(),
                    Callee::Builtin(Builtin::LocOf) => format!("{}->loc", paren(&a[0])),
                    Callee::Builtin(Builtin::Chars) => self.declare("c", &e.ty, &format!("ty_chars(cx->arena, {})", a[0])),
                    Callee::Builtin(Builtin::CharCode) => format!("ty_char_code({})", a[0]),
                    Callee::Builtin(Builtin::CharOf) => self.declare("c", &e.ty, &format!("ty_char_of(cx->arena, {})", a[0])),
                    Callee::Builtin(Builtin::At) => {
                        // A copy of the node with the location replaced
                        let Ty::Named(id) = &args[1].ty else { unreachable!("`at` takes a variant") };
                        let tn = &n.ty[id.0 as usize];
                        let v = self.declare("c", &e.ty, &format!("ty_alloc(cx->arena, sizeof(struct {}))", tn));
                        self.emit(format!("*{} = *{};", v, paren(&a[1])));
                        self.emit(format!("{}->loc = {};", v, a[0]));
                        // A constructor's own `loc: loc` field is its location: replaced too
                        if let TypeKind::Variant(cs) = &c.types.get(*id).kind {
                            for k in 0..cs.len() {
                                if let Some(j) = Names::ctor_user_loc(c, *id, k) {
                                    let f = &Names::ctor_fields(c, *id, k)[j];
                                    self.emit(format!("if ({}->tag == {}) {}->u.{}.{} = {}->loc;", v, n.ctor_const[&(*id, k)], v, n.ctor_member[&(*id, k)], f, v));
                                }
                            }
                        }
                        v
                    }
                    Callee::Op { .. } => unreachable!("refused by `unsupported`"),
                    Callee::Report(_) => unreachable!("reports are generated above"),
                    Callee::Fun(i) => {
                        let v = self.declare_zero("c", &e.ty);
                        let args: String = a.iter().map(|x| format!(", {}", x)).collect();
                        self.emit(format!("if (!ty_fn_{}(cx, &{}{}, &{})) return false;", c.funs[*i].name, cx.loc, args, v));
                        v
                    }
                    Callee::Extern(i) => {
                        let v = self.declare_zero("c", &e.ty);
                        let m = self.fresh("m");
                        let mut ps = vec!["cx->x->ctx".to_string(), "cx->arena".to_string()];
                        ps.extend(a.iter().cloned());
                        ps.push(format!("&{}", v));
                        self.emit(format!("const char *{} = cx->x->{}({});", m, n.externs[*i], ps.join(", ")));
                        // Extern errors are reported at the whole rule (as in the other languages)
                        self.emit(format!("if ({}) return ty_fail(cx, {}, (*loc_));", m, m));
                        v
                    }
                }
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
                let sv = self.declare("s", &scrut.ty, &sv);
                let r = self.declare_zero("r", &e.ty);
                self.arms(&sv, &scrut.ty, &assign_arms(arms, &r), cx);
                r
            }
            TExprKind::Binary(op, a, b) => {
                let av = self.expr(a, cx);
                match op {
                    BinOp::Eq | BinOp::Ne => {
                        let bv = self.expr(b, cx);
                        if a.ty == Ty::String {
                            format!("({}ty_streq({}, {}))", if *op == BinOp::Eq { "" } else { "!" }, av, bv)
                        } else {
                            format!("({} {} {})", av, if *op == BinOp::Eq { "==" } else { "!=" }, bv)
                        }
                    }
                    // Wrapping: in unsigned arithmetic
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let bv = self.expr(b, cx);
                        format!("(int64_t)((uint64_t)({}) {} (uint64_t)({}))", av, op.spelling(), bv)
                    }
                    BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr => {
                        let bv = self.expr(b, cx);
                        let v = self.declare_zero("c", &Ty::Int);
                        let c = match op {
                            BinOp::Div => '/',
                            BinOp::Rem => '%',
                            BinOp::Shl => '<',
                            _ => '>',
                        };
                        self.emit(format!("if (!ty_int_op(cx, '{}', {}, {}, {}, &{})) return false;", c, av, bv, cx.loc, v));
                        v
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let bv = self.expr(b, cx);
                        format!("(({}) {} ({}))", av, op.spelling(), bv)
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
                if *op == UnOp::Neg { format!("(int64_t)(0 - (uint64_t)({}))", v) } else { format!("(~({}))", v) }
            }
            TExprKind::Not(a) => {
                let v = self.expr(a, cx);
                format!("(!{})", v)
            }
            TExprKind::Fail(msg) => {
                let m = self.expr(msg, cx);
                let v = self.declare_zero("c", &e.ty);
                self.emit(format!("(void){};", v));
                self.emit(format!("return ty_fail(cx, {}, {});", m, cx.loc));
                v
            }
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// Evaluate `e1` and bind the variables of `p` to its parts, for `let p = e1 in ...`
    fn bind_let(&mut self, p: &TPat, e1: &TExpr, cx: &Ctx) {
        let v = self.expr(e1, cx);
        let v = if is_simple(&v) { v } else { self.declare("t", &e1.ty, &v) };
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
                self.emit(format!("*out = {};", r));
                self.emit("return true;");
            }
            Tail::Again(args) => {
                // All arguments are evaluated before the first parameter changes
                let mut new = Vec::new();
                for (i, e) in args {
                    let v = self.expr(e, cx);
                    // (A variable of the loop's body keeps its value; a parameter may not)
                    let kept = is_simple(&v) && !self.params.contains(&v);
                    let v = if args.len() > 1 && !kept { self.declare("n", &e.ty, &v) } else { v };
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
                let sv = self.declare("s", &scrut.ty, &sv);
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
            self.emit("    abort();");
        }
        if !first {
            self.emit("}");
        }
    }

    /// A `match` with guards: the arm taken jumps past the others (an arm whose guard is false falls
    /// through to the next one).
    fn guarded_match(&mut self, sv: &str, sty: &Ty, arms: &[Arm], cx: &Ctx) {
        // (In tail position, the arm taken leaves the function or starts it again)
        let end = arms.iter().any(|a| !a.body.is_tail()).then(|| self.fresh("m_end"));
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
            if let Some(end) = &end {
                self.emit(format!("goto {};", end));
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
            self.emit("abort();");
        }
        if let Some(end) = end {
            self.emit(format!("{}:;", end));
        }
    }

    fn bind(&mut self, binds: Vec<(String, String, Ty)>) {
        for (user, acc, ty) in binds {
            let v = self.declare(&user, &ty, &acc);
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
            TPat::Int(v) => conds.push(format!("{} == {}", acc, c_int(*v))),
            TPat::Str(s) => conds.push(format!("ty_streq({}, {})", acc, c_str(s))),
            TPat::Bool(b) => conds.push(if *b { acc.to_string() } else { format!("!{}", acc) }),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    self.pat(p, &format!("{}.f{}", acc, i), t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                if c.types.get(*tid).is_enum() {
                    conds.push(format!("{} == {}", acc, n.ctor_const[&(*tid, *ctor)]));
                    return;
                }
                conds.push(format!("{}->tag == {}", acc, n.ctor_const[&(*tid, *ctor)]));
                let fields = Names::ctor_fields(c, *tid, *ctor);
                let tys = c.types.ctor(*tid, *ctor).payload.tys();
                let m = &n.ctor_member[&(*tid, *ctor)];
                for ((p, f), t) in args.iter().zip(&fields).zip(&tys) {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    self.pat(p, &format!("{}->u.{}.{}", acc, m, f), t, conds, binds);
                }
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                for ((p, f), t) in fields.iter().zip(&names).zip(&tys) {
                    self.pat(p, &format!("{}->{}", acc, f), t, conds, binds);
                }
            }
            TPat::Nil => conds.push(format!("{}.len == 0", acc)),
            TPat::Cons(h, tl) => {
                let Ty::List(et) = ty else { unreachable!() };
                conds.push(format!("{}.len > 0", acc));
                self.pat(h, &format!("{}.items[0]", acc), et, conds, binds);
                // The tail of a tail names its list twice, not four times: the text must not double
                // with each element of `[a, b, c, ..]`
                let rest = |base: &str, k: usize| format!("(({}){{{}.len - {}, {}.items + {}}})", self.ct(ty), base, k, base, k);
                let of_tail = acc.strip_suffix("})").and_then(|s| s.rsplit_once(" + ")).and_then(|(s, k)| {
                    let (k, open) = (k.parse::<usize>().ok()?, s.find("){")? + 2);
                    let base = s.get(open..open + (s.len() - open).checked_sub(format!(".len - {}, .items", k).len())? / 2)?;
                    (rest(base, k) == acc).then(|| rest(base, k + 1))
                });
                let tail = of_tail.unwrap_or_else(|| rest(acc, 1));
                self.pat(tl, &tail, ty, conds, binds);
            }
            TPat::None => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(if n.nilable(it) { format!("{} == NULL", acc) } else { format!("!{}.has", acc) });
            }
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                if n.nilable(it) {
                    conds.push(format!("{} != NULL", acc));
                    self.pat(inner, acc, it, conds, binds);
                } else {
                    conds.push(format!("{}.has", acc));
                    self.pat(inner, &format!("{}.val", acc), it, conds, binds);
                }
            }
        }
    }
}
