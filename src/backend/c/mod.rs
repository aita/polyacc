//! C backend: generates a header (`<name>.h`) and a source file (`<name>.c`) in C11.
//!
//! Every value lives in an arena (`<Prefix>Arena`) and is freed with it. Variants are tagged unions behind
//! pointers, records are pointers to structs, lists are `{len, items}` structs, options are `{has, val}` structs
//! (or a nullable pointer for variant and record types), and tuples are structs with fields `f0, f1, ...`.
//! All public names start with the grammar's prefix (`Calc`, `calc_`, `CALC_` for `grammar Calc`).

use super::layout::CTables;
use super::{camel_case, snake_case, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, Variants};
use crate::ir::code::{FunId, TyId, Type};
use std::collections::HashSet;
use std::fmt::Write as _;
use style::CStyle;
use types::Cx;

mod body;
mod host;
pub mod expr;
pub mod style;
mod types;
#[cfg(test)]
pub(crate) use body::POLICY;

const RUNTIME_H: &str = include_str!("runtime.h");
const RUNTIME_API_H: &str = include_str!("runtime_api.h");
const RUNTIME_C: &str = include_str!("runtime.c");
const STRINGS: &str = include_str!("strings.c");
/// Public names of the generated API that the runtime does not have
const API_NAMES: &str = "TyPParseOptions tyP_initial_states tyP_env_states";

/// C keywords and standard macros or type names that generated identifiers must avoid.
const KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for",
    "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "bool", "true", "false", "NULL", "EOF", "errno",
    "assert", "offsetof", "alignas", "alignof", "static_assert", "noreturn", "thread_local", "complex", "imaginary", "stdin",
    "stdout", "stderr", "isnan", "isinf", "INFINITY", "NAN", "int64_t", "uint64_t", "int32_t", "uint32_t", "uint16_t", "size_t",
    "max_align_t", "PRId64", "INT64_C", "INT64_MAX", "INT64_MIN", "SIZE_MAX", "main", "TY_UNUSED", "abort",
    // Of C23 and C++: the header can be included in C++ too
    "constexpr", "nullptr", "typeof", "typeof_unqual", "and", "and_eq", "asm", "bitand", "bitor", "catch", "char16_t",
    "char32_t", "char8_t", "class", "co_await", "co_return", "co_yield", "compl", "concept", "const_cast", "consteval",
    "constinit", "decltype", "delete", "dynamic_cast", "explicit", "export", "friend", "mutable", "namespace", "new",
    "noexcept", "not", "not_eq", "operator", "or", "or_eq", "private", "protected", "public", "reinterpret_cast", "requires",
    "static_cast", "template", "this", "throw", "try", "typeid", "typename", "using", "virtual", "wchar_t", "xor", "xor_eq",
];

/// Constructs that cannot be represented in C. Everything is supported.
pub fn unsupported(_c: &Checked, _g: &Grammar) -> Vec<String> {
    vec![]
}

pub use host::problems as host_problems;

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> Vec<OutputFile> {
    let style = CStyle::new(c);
    let mut p = Program::new(c, g, &style);
    let hosts = host::CHosts::new(c);
    hosts.apply(&mut p.names);
    hosts.all.publish(&mut p);
    let x = Cx::new(&p, &style, hosts);
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    let mut e = Emitter { c, g, v, x: &x, tables: CTables::new(c, g, v, dialects.as_ref()), dialects, h: String::new(), out: String::new() };
    e.emit_all();
    let base = base(c);
    vec![OutputFile { path: format!("{}.h", base), contents: e.h }, OutputFile { path: format!("{}.c", base), contents: e.out }]
}

/// The name of the files
pub(super) fn base(c: &Checked) -> String {
    c.output.module.clone().unwrap_or_else(|| file_base(&c.name))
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
fn subst(src: &str, n: &CStyle) -> String {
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
fn runtime_names(c: &Checked, camel: &str, lower: &str, upper: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for src in [RUNTIME_H, RUNTIME_API_H, RUNTIME_C, API_NAMES] {
        let s = subst_prefixes(&super::runtime_for(src, c, false), camel, lower, upper);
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

fn c_field(name: &str) -> String {
    let f: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if KEYWORDS.contains(&f.as_str()) || f.starts_with("ty") || f.is_empty() {
        format!("{}_", f)
    } else {
        f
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
/// `tyP_locales` and `ty_locales`: the languages, and the messages of each, sorted by the English ones
fn locales(c: &Checked) -> String {
    let mut out = String::new();
    for (k, l) in c.locales.iter().enumerate() {
        out.push_str(&format!("static const TyMessage ty_messages_{}[] = {{\n", k));
        for e in &l.entries {
            out.push_str(&format!("    {{{}, {}, {}, {}}},\n", c_str(&e.key), c_str(&e.text), e.key.len(), e.text.len()));
        }
        out.push_str("};\n");
    }
    let names: Vec<String> = c.locales.iter().map(|l| c_str(&l.name) + ", ").collect();
    let tables: Vec<String> = c.locales.iter().enumerate().map(|(k, l)| format!("{{{}, ty_messages_{}}}", l.entries.len(), k)).collect();
    out + &format!("\nconst char *const tyP_locales[] = {{{}NULL}};\n\nstatic const TyMessages ty_locales[] = {{{}}};\n\n", names.concat(), tables.join(", "))
}

fn comment(s: &str) -> String {
    s.replace("*/", "* /").replace("/*", "/ *").replace("??", "? ?").replace('\n', " ")
}

pub fn c_float(f: f64) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INFINITY".into() } else { "-INFINITY".into() };
    }
    let s = format!("{:?}", f);
    if s.contains('.') || s.contains('e') { s } else { format!("{}.0", s) }
}

pub fn c_int(n: i64) -> String {
    if n == i64::MIN {
        "INT64_MIN".into()
    } else if n < -(i32::MAX as i64) {
        format!("-INT64_C({})", -n)
    } else if n > i32::MAX as i64 {
        format!("INT64_C({})", n)
    } else {
        n.to_string()
    }
}

// ---------------- Whole output ----------------

struct Emitter<'a> {
    /// If a parser tries other configurations after a syntax error
    dialects: Option<crate::grammar::dialects::Dialects>,
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    x: &'a Cx<'a>,
    tables: CTables,
    /// header
    h: String,
    /// source
    out: String,
}

impl Emitter<'_> {
    fn hl(&mut self, s: impl AsRef<str>) {
        self.h.push_str(s.as_ref());
        self.h.push('\n');
    }

    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    fn has_ext(&self) -> bool {
        !self.c.externs.is_empty()
    }

    fn emit_all(&mut self) {
        let c = self.c;
        let n = self.x.s;
        let guard = format!("{}H_INCLUDED", n.upper);
        let head = crate::emit::block_header(&c.name, "/*", "*/");
        self.hl(&head);
        self.hl(format!("#ifndef {}", guard));
        self.hl(format!("#define {}", guard));
        self.hl("");
        self.hl("#include <stdbool.h>");
        self.hl("#include <stddef.h>");
        self.hl("#include <stdint.h>");
        self.x.host.includes().iter().for_each(|l| self.hl(l));
        self.hl("");
        self.hl("#ifdef __cplusplus");
        self.hl("extern \"C\" {");
        self.hl("#endif");
        self.hl("");
        self.h.push_str(&subst(&super::runtime_for(RUNTIME_H, c, false), n));
        self.hl("");
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.states();
        self.parse_options();
        self.h.push_str(&subst(&super::runtime_for(RUNTIME_API_H, c, false), n));
        self.hl("");

        self.line(&head);
        self.line(format!("#include \"{}.h\"", base(c)));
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
        if c.has_effects() {
            let st = &self.x.p.names.states;
            self.line(if st.is_empty() { "typedef struct {\n    char none;\n} TyStates;".into() } else { format!("typedef {} TyStates;", st) });
            self.line("");
        }
        let strings = if self.x.p.code.uses_strings() { STRINGS } else { "" };
        let rt = subst(&(super::runtime_for(RUNTIME_C, c, self.dialects.is_some()).replace("/*@@LOCALES@@*/\n", &locales(c)) + &super::runtime_for(strings, c, false)), n);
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
        self.host_types();
        self.constructors();
        self.helpers();
        self.actions_and_tables();
        self.lexer();
        self.dialects();
        self.sexp();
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
        for (i, name) in self.x.p.names.terminals.iter().enumerate() {
            let disp = comment(super::kind_name(self.g, self.c, i));
            self.hl(format!("    {} = {}, /* {} */", name, i, disp));
        }
        self.hl("};");
        self.hl("");
    }

    /// The table of the spec's `diagnostic` declarations, `<prefix>diagnostic_info`, which looks a
    /// value up in it, and `<P>Levels`, the levels the parse functions report diagnostics at
    /// instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let (n, names) = (self.x.s, &self.x.p.names);
        let Some(dt) = c.diagnostic_type else { return };
        let cm = &n.camel;
        let dn = self.x.name(dt.0 as usize);
        let count = c.diagnostics.len();
        self.hl("/* The spec's `diagnostic` declarations, in order (a diagnostic's index is its tag). */");
        self.hl(format!("extern const {}DiagnosticInfo {}[{}];", cm, names.diagnostic_parts["diagnostics"], count));
        self.hl("/* The declaration of a diagnostic: its code and name. */");
        self.hl(format!("const {}DiagnosticInfo *{}(const {} *d);", cm, names.diagnostic_parts["diagnostic_info"], dn));
        self.hl("");
        self.hl("/* The level each diagnostic is reported at. LEVEL_DEFAULT (zero) keeps the level the check");
        self.hl(" * function reports it at; LEVEL_NONE drops it. */");
        self.hl("typedef struct {");
        for f in &names.level_fields {
            self.hl(format!("    {}Level {};", cm, f));
        }
        self.hl(format!("}} {};", names.levels));
        self.hl("");
        self.hl("/* Set the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`); false if");
        self.hl(" * there is none. */");
        let set = format!("bool {}levels_set({} *levels, const char *name_or_code, {}Level level)", n.lower, names.levels, cm);
        self.hl(format!("{};", set));
        self.hl("");
    }

    /// The definitions of `levels`' declarations (in the .c file, after the runtime)
    fn levels_impl(&mut self) {
        let c = self.c;
        let (n, names) = (self.x.s, &self.x.p.names);
        let Some(dt) = c.diagnostic_type else { return };
        let cm = &n.camel;
        let dn = self.x.name(dt.0 as usize);
        let count = c.diagnostics.len();
        let set = format!("bool {}levels_set({} *levels, const char *name_or_code, {}Level level)", n.lower, names.levels, cm);
        self.line(format!("const {}DiagnosticInfo {}[{}] = {{", cm, names.diagnostic_parts["diagnostics"], count));
        for d in &c.diagnostics {
            self.line(format!("    {{{}, {}}},", c_str(d.code.as_deref().unwrap_or("")), c_str(&d.kebab())));
        }
        self.line("};");
        self.line("");
        self.line(format!("const {}DiagnosticInfo *{}(const {} *d) {{", cm, names.diagnostic_parts["diagnostic_info"], dn));
        self.line(format!("    return &{}[d->tag];", names.diagnostic_parts["diagnostics"]));
        self.line("}");
        self.line("");
        self.line(format!("{} {{", set));
        for (d, f) in c.diagnostics.iter().zip(&names.level_fields) {
            let mut conds = vec![format!("strcmp(name_or_code, {}) == 0", c_str(&d.kebab()))];
            conds.extend(d.code.iter().map(|x| format!("strcmp(name_or_code, {}) == 0", c_str(x))));
            self.line(format!("    if ({}) {{", conds.join(" || ")));
            self.line(format!("        levels->{} = level;", f));
            self.line("        return true;");
            self.line("    }");
        }
        self.line("    return false;");
        self.line("}");
        self.line("");
        self.line(format!("static {}Level ty_level_of(const void *levels, const void *d) {{", cm));
        self.line(format!("    const {} *l = levels;", names.levels));
        self.line(format!("    switch (((const {} *)d)->tag) {{", dn));
        for (d, f) in c.diagnostics.iter().zip(&names.level_fields) {
            self.line(format!("    case {}: return l->{};", names.types[dt.0 as usize].ctors[d.ctor].name, f));
        }
        self.line("    }");
        self.line(format!("    return {}LEVEL_DEFAULT;", n.upper));
        self.line("}");
        self.line("");
    }

    /// `<Prefix>Features`, the settings of the spec's `feature` declarations, passed to the parse functions
    fn features(&mut self) {
        let c = self.c;
        let names = &self.x.p.names;
        if c.features.is_empty() {
            return;
        }
        for (f, n) in c.features.iter().zip(&names.feature) {
            if f.is_bool() {
                continue;
            }
            self.hl(format!("/* Values of feature `{}`, the default first. */", f.name));
            self.hl("typedef enum {");
            for v in &n.values {
                self.hl(format!("    {},", v));
            }
            self.hl(format!("}} {};", n.ty));
            self.hl("");
        }
        self.hl("/* Which grammar the parser accepts: the spec's `feature` declarations. Zero-initialize for the defaults. */");
        self.hl("typedef struct {");
        for (f, n) in c.features.iter().zip(&names.feature) {
            let ty = if f.is_bool() { "bool" } else { &n.ty };
            self.hl(format!("    {} {};", ty, n.field));
        }
        self.hl(format!("}} {};", names.features));
        self.hl("");
    }

    /// `<Prefix>ParseOptions`: what a parse can be told, with the features and levels if the spec has some
    /// Whether an initial state can raise an error
    fn init_fails(&self) -> bool {
        self.x.p.code.handlers.iter().any(|h| body::can_fail(self.x, h.init))
    }

    /// The type of the states of the handlers
    /// How the user reads the maps in values
    fn maps(&mut self) {
        let x = self.x;
        let (cm, lo) = (&x.s.camel, &x.s.lower);
        for (k, t) in x.types().all.iter().enumerate() {
            let Type::Map(key, value) = t else { continue };
            if !x.p.facts[k].public {
                continue;
            }
            let m = x.mangle(TyId(k as u32));
            let string = *x.types().get(*key) == Type::Str;
            let of = if string { "(TyMapKey){.s = k}" } else { "(TyMapKey){.i = (int64_t)k}" };
            let sig = format!("{}{}{}_get({}Map *m, {})", decl(&ptr(&format!("const {}", x.ct(*value))), ""), lo, m, cm, decl(&x.ct(*key), "k"));
            self.hl("/* The value of k in m, or NULL. m may be NULL, the empty map. */");
            self.hl(format!("{};", sig));
            self.line(format!("{} {{ return ty_map_get(m, {}); }}", sig, of));
            self.line("");
        }
    }

    fn states(&mut self) {
        let (x, names) = (self.x, &self.x.p.names);
        if names.states.is_empty() {
            return;
        }
        self.hl(format!("/* The states of the handlers. {}initial_states gives the initial ones of the spec. */", x.s.lower));
        self.hl("typedef struct {");
        for (h, f) in x.p.code.handlers.iter().zip(&names.state) {
            self.hl(format!("    {}; /* of handler `{}` */", decl(&x.ct(h.state), f), h.name));
        }
        self.hl(format!("}} {};", names.states));
        self.hl("");
    }

    /// `initial_states`, `env_states` and the S-expressions of the states
    fn states_api(&mut self) {
        let (x, names) = (self.x, &self.x.p.names);
        if names.states.is_empty() {
            return;
        }
        let (cm, lo, st) = (&x.s.camel, &x.s.lower, &names.states);
        let (xp, xa) = if self.has_ext() { (format!(", const {}Externs *x", cm), "x") } else { (String::new(), "NULL") };
        let fails = self.init_fails();
        let sig = if fails {
            self.hl("/* The initial states of the handlers, in *out. False, with the error in *err, if one raises an error. */");
            format!("bool {}initial_states({}Arena *a{}, {} *out, {}SyntaxError **err)", lo, cm, xp, st, cm)
        } else {
            self.hl("/* The initial states of the handlers. */");
            format!("{} {}initial_states({}Arena *a{})", st, lo, cm, xp)
        };
        self.hl(format!("{};", sig));
        self.line(format!("{} {{", sig));
        self.line(format!("    TyCtx cx_ = TY_CTX(a, {}, ty_no_loc, NULL), *cx = &cx_;", xa));
        self.line("    (void)cx;");
        for (h, f) in x.p.code.handlers.iter().zip(&names.state) {
            let to = format!("cx_.s.{}", f);
            let call = body::call(x, h.init, &[], || "&ty_no_loc".into(), &format!("&{}", to));
            if body::can_fail(x, h.init) {
                self.line(format!("    if (!{}) {{", call));
                self.line("        *err = ty_failure(a, cx_.err_loc, cx_.err_msg, TY_STR(\"\"));");
                self.line("        return false;");
                self.line("    }");
            } else {
                self.line(format!("    {} = {};", to, call));
            }
        }
        if fails {
            self.line("    *out = cx_.s;");
            self.line("    return true;");
        } else {
            self.line("    return cx_.s;");
        }
        self.line("}");
        self.line("");
        self.hl("/* The states of the handlers; on ACCEPTED, those of its env are the states at the end. */");
        let sig = format!("const {} *{}env_states(const {}Env *env)", st, lo, cm);
        self.hl(format!("{};", sig));
        self.line(format!("{} {{ return &env->states; }}", sig));
        self.line("");
        // The host makes maps for the states at the start
        for (k, t) in x.types().all.iter().enumerate() {
            let Type::Map(key, value) = t else { continue };
            if !x.p.facts[k].public {
                continue;
            }
            let m = x.mangle(TyId(k as u32));
            let sig = format!("{}Map *{}{}_set({}Arena *a, {}Map *m, {}, {})", cm, lo, m, cm, cm, decl(&x.ct(*key), "k"), decl(&x.ct(*value), "v"));
            self.hl("/* The map with k bound to v, in the arena, which must also have what they point to. m does not change. */");
            self.hl(format!("{};", sig));
            self.line(format!("{} {{ return ty_mapset_{}(a, m, k, v); }}", sig, m));
            self.line("");
        }
        for (h, f) in x.p.code.handlers.iter().zip(&names.state) {
            let mut name = format!("{}sexp_state_{}", lo, f);
            while names.types.iter().any(|t| t.parts.values().any(|p| *p == name)) || names.starts.iter().any(|s| s.parts.values().any(|p| *p == name)) {
                name.push('_');
            }
            self.hl(format!("/* S-expression of the state of handler `{}`. */", h.name));
            let sig = format!("const char *{}({}Arena *a, {})", name, cm, decl(&x.ct(h.state), "v"));
            self.hl(format!("{};", sig));
            self.line(format!("{} {{", sig));
            self.sexp_top(h.state);
            self.line("}");
            self.line("");
        }
        self.hl("");
    }

    /// The body of a function that gives the S-expression of `v`, an option as its value
    fn sexp_top(&mut self, ty: crate::ir::code::TyId) {
        let x = self.x;
        let (has, top) = match x.types().get(ty) {
            Type::Option(e) if x.nilable(*e) => (Some("v"), x.sx(*e, "v")),
            Type::Option(e) => (Some("v.has"), x.sx(*e, "v.val")),
            _ => (None, x.sx(ty, "v")),
        };
        if let Some(has) = has {
            self.line(format!("    if (!{}) return \"None\";", has));
        }
        self.line("    TyBuf buf = {a, 0, 0, 0}, *b = &buf;");
        self.line(format!("    {};", top));
        self.line("    return ty_buf_done(b).ptr;");
    }

    fn parse_options(&mut self) {
        let names = &self.x.p.names;
        self.hl("/* How to parse. Zero-initialize for the defaults. */");
        self.hl("typedef struct {");
        self.hl("    /* Stop at this many syntax errors (0: 100). With 1, nothing is done to go on after an error. */");
        self.hl("    size_t max_errors;");
        self.hl("    /* How deep values may be nested (0: 1000; SIZE_MAX: no limit). Input that is nested deeper is an error,");
        self.hl("     * since code that follows a value may take stack for each level. */");
        self.hl("    size_t max_depth;");
        if !self.c.features.is_empty() {
            self.hl("    /* Which grammar the parser accepts */");
            self.hl(format!("    {} features;", names.features));
        }
        if !names.levels.is_empty() {
            self.hl("    /* The level each diagnostic is reported at */");
            self.hl(format!("    {} levels;", names.levels));
        }
        if self.c.glr {
            self.hl("    /* How much work the parse may take, if the input is ambiguous: this many reductions for each token");
            self.hl("     * read, and for 1000 more (0: 200; SIZE_MAX: no limit). An input that takes more is an error. */");
            self.hl("    size_t glr_limit;");
        }
        if !names.states.is_empty() {
            self.hl(format!("    /* The states of the handlers at the start (NULL: {}initial_states) */", self.x.s.lower));
            self.hl(format!("    const {} *states;", names.states));
        }
        if !self.c.kept.is_empty() {
            self.hl("    /* If not NULL, it gets what the skips with names matched, such as comments, up to where the parser");
            self.hl("     * stopped (not if the tokens come from elsewhere) */");
            self.hl(format!("    {}SkippedList *skipped;", self.x.s.camel));
        }
        if self.dialects.is_some() {
            self.hl("    /* If set, and the text is of another dialect, it is parsed as that, and what is not of the one that");
            self.hl("     * features chooses is reported at this level. By default these are syntax errors. */");
            self.hl(format!("    {}Level lenient;", self.x.s.camel));
        }
        self.hl(format!("}} {}ParseOptions;", self.x.s.camel));
        self.hl("");
    }

    fn externs(&mut self) {
        let x = self.x;
        let n = x.s;
        if x.p.code.externs.is_empty() {
            self.hl("/* The grammar declares no extern functions. */");
            self.hl(format!("struct {}Externs {{", n.camel));
            self.hl("    void *ctx;");
            self.hl("};");
            self.hl("");
            return;
        }
        self.hl("/* The extern functions declared in the grammar. Each receives ctx and the arena, stores its result");
        self.hl(" * in *out and returns NULL, or returns an error message reported at the rule being reduced. The message");
        self.hl(" * is a C string, which is copied: `return \"no such type\";` is all it takes. */");
        self.hl(format!("struct {}Externs {{", n.camel));
        self.hl("    void *ctx;");
        for (ext, f) in x.p.code.externs.iter().zip(&x.p.names.externs) {
            let mut ps = vec!["void *ctx".to_string(), format!("{}Arena *arena", n.camel)];
            for (i, t) in ext.params.iter().enumerate() {
                ps.push(decl(&x.ct(*t), &format!("a{}", i)));
            }
            ps.push(decl(&ptr(&x.ct(ext.ret)), "out"));
            self.hl(format!("    const char *(*{})({});", f, ps.join(", ")));
        }
        self.hl("};");
        self.hl("");
    }

    fn actions_and_tables(&mut self) {
        self.levels_impl();
        body::functions(self.x, &mut self.out);
        let names = body::actions(self.x, &mut self.out);
        if self.c.has_effects() {
            body::guards(self.x, &mut self.out);
        }
        let g = self.g;
        // Shared by every configuration
        let (pool, nesting) = self.x.p.nesting_pool();
        if !pool.is_empty() {
            let pool: Vec<String> = pool.iter().map(|x| x.to_string()).collect();
            self.table("unsigned short", "ty_nesting", &pool);
        }
        self.line("static const TyProd ty_prods[] = {");
        for (p, pr) in g.prods.iter().enumerate() {
            let (pick, f) = body::action(self.x, p, &names);
            let nest = nesting[p].map_or("NULL".to_string(), |k| format!("ty_nesting + {}", k));
            self.line(format!("    {{{}, {}, {}, {}, {}}}, /* {} */", pr.lhs, pr.rhs.len(), pick, nest, f, comment(&g.show_prod(p, None))));
        }
        self.line("};");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { c_str("end of input") } else { c_str(g.terminals[i].shown()) }).collect();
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
        if self.c.has_effects() {
            let k = &self.tables.parse.classify;
            let (bases, steps) = (k.bases.iter().map(|b| b.to_string()).collect::<Vec<_>>(), k.steps.literals());
            let hidden: Vec<String> = k.hidden.iter().map(|(h, b)| format!("{}, {}", h, b)).collect();
            self.table("uint16_t", "ty_bases", &bases);
            self.table("TyReadStep", "ty_steps", &steps);
            self.table("int32_t", "ty_hidden", &hidden);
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
            self.line(format!("static size_t ty_config({} f) {{", self.x.p.names.features));
            self.line("    size_t i = 0;");
            for (k, (f, s)) in c.features.iter().zip(&strides).enumerate() {
                let fld = &self.x.p.names.feature[k].field;
                if f.is_bool() {
                    self.line(format!("    if (f.{}) i += {};", fld, s));
                } else {
                    self.line(format!("    if ((unsigned)f.{} >= {}) {{", fld, f.values.len()));
                    self.line(format!("        fprintf(stderr, \"{}: invalid value of feature `{}`\\n\");", self.x.p.names.features, f.name));
                    self.line("        abort();");
                    self.line("    }");
                    self.line(format!("    i += (size_t)f.{} * {};", fld, s));
                }
            }
            self.line("    return i;");
            self.line("}");
            self.line(format!("static const TyParseTables *ty_tables_for({} f) {{", self.x.p.names.features));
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
        let r = crate::backend::repair_tables(self.c, g);
        let (rterms, rnts) = (r.terms, r.nts);
        let n_rterms = rterms.len();
        let n_rnts = rnts.len();
        let rterms: Vec<String> = rterms.iter().map(|x| x.to_string()).collect();
        let rnts: Vec<String> = rnts.iter().map(|(n, p)| format!("{}, {}", n, p)).collect();
        self.table("int32_t", &nm("ty_repair_terms"), &rterms);
        self.table("int32_t", &nm("ty_repair_nts"), &rnts);
        let brackets: Vec<String> = r.brackets.iter().map(|x| x.to_string()).collect();
        self.table("int8_t", &nm("ty_brackets"), &brackets);
        let mut more = vec![];
        if self.c.has_effects() {
            let k = &self.tables.parse.classify;
            more = vec!["ty_bases".to_string(), k.width.to_string(), nm("ty_reads"), "ty_steps".into(), "ty_hidden".into(), k.hidden.len().to_string(), "ty_guard".into()];
            let reads = k.rows[i].literals();
            self.table("TyReadRow", &nm("ty_reads"), &reads);
        }
        self.line(format!("static const TyParseTables {} = {{", nm("ty_tables")));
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
            r.keep.to_string(),
            r.recovers.to_string(),
            nm("ty_brackets"),
        ]
        .into_iter()
        .chain(more)
        {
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

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        self.convert_fn();
        let codes: Vec<usize> = super::layout::conversions(c).iter().map(|x| x.0).collect();
        let n = codes.iter().map(|k| k + 1).max().unwrap_or(0).max(self.g.terminals.len());
        let has_value: Vec<String> = (0..n).map(|t| codes.contains(&t).to_string()).collect();
        self.table("bool", "ty_has_value", &has_value);
        for (elem, name, items) in self.tables.lex_arrays() {
            self.table(&elem, &name, &items);
        }
        if c.uses_contexts() {
            let l = self.tables.lex.as_ref().unwrap();
            let special: Vec<String> = l.special.iter().map(|s| format!("{{{}, {}, {}}}", s.kind, s.convert, s.step)).collect();
            let names: Vec<String> = l.context_names.iter().map(|n| c_str(n)).collect();
            let starts: Vec<String> = l.context_starts.iter().map(|x| format!("{{{}}}", x.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", "))).collect();
            let n = names.len();
            self.line(format!("static const int ty_special[][3] = {{{}}};", special.join(", ")));
            self.line(format!("static const char *const ty_contexts[] = {{{}}};", names.join(", ")));
            self.line(format!("static const size_t ty_context_starts[][{}] = {{{}}};", n, starts.join(", ")));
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
        self.line(format!("static const TyLexTables *ty_lexer_for({} f) {{", self.x.p.names.features));
        self.line("    return ty_lexers_all[ty_lex_by_config[ty_config(f)]];");
        self.line("}");
        self.line("");
    }

    /// `ty_dialects`
    fn dialects(&mut self) {
        let Some(d) = self.dialects.take() else { return };
        let of = |all: &str, by: &[usize]| by.iter().map(|k| format!("&{}_{}", all, k)).collect::<Vec<_>>();
        let nums = crate::backend::layout::dialect_nums(&d, self.tables.lex.as_ref().unwrap()).map(|n| n.values.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        let [holds, prods, live, terms, skips, tries] = &nums;
        let by = &self.v.by_config;
        self.table("TyParseTables *const", "ty_dialect_tables", &of("ty_tables", by));
        let states: Vec<String> = by.iter().map(|&t| self.tables.parse.configs[t].goto_base.values.len().to_string()).collect();
        self.table("uint32_t", "ty_dialect_states", &states);
        let lexers = if self.c.tokens_vary { of("ty_lexer", &self.c.lexer_by_config) } else { vec!["&ty_lexer".into(); by.len()] };
        self.table("TyLexTables *const", "ty_dialect_lexers", &lexers);
        let whens: Vec<String> = d.conditions.iter().flat_map(|w| [c_str(&w.what), c_str(&w.text)]).collect();
        self.table("char *const", "ty_dialect_whens", &whens);
        self.table("uint8_t", "ty_dialect_holds", holds);
        self.table("uint16_t", "ty_dialect_prods", &prods.iter().zip(live).map(|(w, l)| format!("{}, {}", w, l)).collect::<Vec<_>>());
        self.table("uint16_t", "ty_dialect_terms", terms);
        self.table("uint32_t", "ty_dialect_skips", skips);
        self.table("uint8_t", "ty_dialect_tries", tries);
        self.line("static const TyDialects ty_dialects = {");
        self.line(format!("    ty_dialect_tables, ty_dialect_states, ty_dialect_lexers, {},", by.len()));
        self.line(format!("    ty_dialect_whens, ty_dialect_holds, ty_dialect_prods, ty_dialect_terms, ty_dialect_skips, {},", skips.len() / 2));
        self.line(format!("    ty_dialect_tries, {},", tries.len() / by.len()));
        self.line("};");
        self.line("");
        self.dialects = Some(d);
    }

    /// `ty_lexer{suffix}`: lexer `i`
    fn lexer_tables(&mut self, suffix: &str, i: usize) {
        let l = self.tables.lex.as_ref().unwrap();
        let mut more = String::new();
        if !self.c.kept.is_empty() {
            let _ = write!(more, ", {}", self.g.terminals.len());
        }
        if self.c.uses_contexts() {
            let _ = write!(more, ", {}, ty_special, ty_context_starts[{}], ty_contexts", l.special_from, i);
        }
        let s = format!("static const TyLexTables ty_lexer{} = {{ty_byte_class, {}, ty_trans, ty_accept, {}, ty_has_value, ty_convert{}}};", suffix, l.num_classes, l.starts[i], more);
        self.line(s);
    }

    fn convert_fn(&mut self) {
        let (n, x) = (self.x.s, self.x);
        self.line(format!("static bool ty_convert(TyCtx *cx, int kind, {}str s, {}Loc loc, void **out) {{", n.lower, n.camel));
        self.line("    (void)cx, (void)s, (void)loc;");
        self.line("    switch (kind) {");
        for (code, k, conv) in super::layout::conversions(self.c) {
            let tok = &self.c.tokens[k];
            self.line(format!("    case {}: {{ /* {} */", code, comment(&tok.display())));
            match conv {
                Convert::Identity => self.line(format!("        {}str r = s;", n.lower)),
                Convert::Builtin(Builtin::IntOfString) => {
                    self.line("        int64_t r;");
                    self.line("        if (!ty_int_of_string(cx, s, loc, &r)) return false;");
                }
                Convert::Builtin(Builtin::FloatOfString) => {
                    self.line("        double r;");
                    self.line("        if (!ty_float_of_string(cx, s, loc, &r)) return false;");
                }
                Convert::Builtin(b) => panic!("unexpected conversion {:?}", b),
                Convert::Expr(i) => {
                    let f = x.p.code.tokens[i];
                    let r = decl(&x.ct(x.p.code.fun(f).ret), "r");
                    let call = body::call(x, f, &["s".into()], || "&loc".into(), "&r");
                    match body::can_fail(x, f) {
                        true => {
                            self.line(format!("        {} = {{0}};", r));
                            self.line(format!("        if (!{}) return false;", call));
                        }
                        false => self.line(format!("        {} = {};", r, call)),
                    }
                }
                Convert::Extern(i) => {
                    self.line(format!("        {} = {{0}};", decl(&x.ct(x.p.code.externs[i].ret), "r")));
                    self.line(format!("        if (!ty_ok(cx, cx->x->{}(cx->x->ctx, cx->arena, s, &r), &loc)) return false;", x.p.names.externs[i]));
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

    fn api(&mut self) {
        let c = self.c;
        let (x, n, names) = (self.x, self.x.s, &self.x.p.names);
        let (cm, lo) = (n.camel.clone(), n.lower.clone());
        let has_ext = self.has_ext();
        let ext_param = if has_ext { format!(", const {}Externs *x", cm) } else { String::new() };
        let multi = !c.features.is_empty();
        let tables = if multi { "ty_tables_for(features)" } else { "&ty_tables" };
        let fparam = if multi { format!(", {} features", names.features) } else { String::new() };
        let ext_arg = if has_ext { "x" } else { "NULL" };
        let level_of = if names.levels.is_empty() { "NULL" } else { "levels ? ty_level_of : NULL" };
        let levels_arg = if names.levels.is_empty() { "NULL" } else { "levels" };
        self.hl("/* ---------------- Parser API ---------------- */");
        self.hl("");
        let lex = if c.tokens_vary { "ty_lexer_for(features)" } else { "&ty_lexer" };
        if !c.lexers.is_empty() {
            self.hl("/* Split text[0..len) into tokens. The last token is EOF; lexical errors become ERROR tokens. */");
            let mut tparam = if c.tokens_vary { fparam.clone() } else { String::new() };
            if !c.kept.is_empty() {
                self.hl("/* skipped, if it is not NULL, gets what the skips with names matched. */");
                let _ = write!(tparam, ", {}SkippedList *skipped", cm);
            }
            let sig = format!("{}Tokens {}tokenize({}Arena *a, const char *text, size_t len{}{})", cm, lo, cm, ext_param, tparam);
            self.hl(format!("{};", sig));
            self.hl("");
            self.line(format!("{} {{", sig));
            self.line(format!("    return ty_lex({}, a, text, len, {}{});", lex, ext_arg, if c.kept.is_empty() { "" } else { ", skipped" }));
            self.line("}");
            self.line("");
        }
        self.states_api();
        self.maps();
        let (fx, fails) = (c.has_effects(), self.init_fails());
        let init_args = if has_ext { "a, x" } else { "a" };
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ty = x.p.rules[rule];
            let rt = x.ct(ty);
            // The pointer to a value of type `()` may be NULL
            let read = if x.types().is_unit(ty) { "0".to_string() } else { format!("*({})v", ptr(&rt)) };
            let state = self.v.tables[0].1.start_states[k];
            let part = |p: &str| &names.starts[k].parts[p];
            let (f_parse, f_parse_t, f_start, f_sexp) = (part("parse"), part("parse_tokens"), part("start"), part("sexp"));
            let check = x.p.code.checks[k];
            // `#[check(f)]`: its reports, in the block `run_check` opens (`rs`)
            let run_check = |f: FunId, v: &str| {
                let copy = if c.diagnostic_type.is_some() { "ty_copy_diagnostic" } else { "NULL" };
                let call = body::call(x, f, &[v.to_string()], || "&ty_no_loc".into(), "");
                // (A check has no value)
                let ok = if body::can_fail(x, f) { call } else { format!("({}, true)", call) };
                [
                    format!("TyReporter rep = {{a, {}, {}, {}, NULL, 0, 0}};", copy, level_of, levels_arg),
                    format!("TyCtx cx_ = TY_CTX(ty_scratch_open(a), {}, ty_no_loc, &rep), *cx = &cx_;", ext_arg),
                    format!("{}Reports rs = ty_reports_done(cx, {});", cm, ok),
                ]
            };
            // The parse functions from a text and from tokens differ in their source
            let out = format!("const {}ParseOptions *opts, {}, {}ParseError *err", cm, decl(&ptr(&rt), "value"), cm);
            let defaults = format!("    static const {}ParseOptions defaults = {{0}};\n    if (!opts) opts = &defaults;", cm);
            let otables = if multi { "ty_tables_for(opts->features)" } else { tables };
            let olex = if c.tokens_vary { "ty_lexer_for(opts->features)" } else { lex };
            // (With other dialects, src is NULL for a text)
            let text = if self.dialects.is_some() { ", const char *text, size_t len" } else { "" };
            self.line(format!("static bool ty_parse_{}({}Arena *a, TySource *src{}{}, {}) {{", k, cm, text, ext_param, out));
            self.line(format!("    {}ParseError e = {{0}};", cm));
            self.line("    void *v = NULL;");
            let (run, max) = if c.glr { ("ty_glr_run", "max_errors, opts->glr_limit") } else { ("ty_run", "max_errors") };
            let mut states = "";
            if fx {
                states = ", states";
                self.line("    TyStates states = {0};");
            }
            let mut indent = "    ";
            if !names.states.is_empty() && fails {
                self.line(format!("    {}SyntaxError *failed = NULL;", cm));
                self.line("    if (opts->states) {");
                self.line("        states = *opts->states;");
                self.line(format!("    }} else if (!{}initial_states({}, &states, &failed)) {{", lo, init_args));
                self.line(format!("        e.errors = ({}Errors){{1, ty_box(a, &failed, sizeof failed)}};", cm));
                self.line("    }");
                self.line("    if (!failed) {");
                indent = "        ";
            } else if !names.states.is_empty() {
                self.line(format!("    states = opts->states ? *opts->states : {}initial_states({});", lo, init_args));
            }
            let end = if indent.len() > 4 { "    }" } else { "" };
            let parse = format!("e.has_value = {}({}, {}, a, src, {}, opts->{}, opts->max_depth, &v, &e.errors{});", run, otables, state, ext_arg, max, states);
            if self.dialects.is_some() {
                self.line(format!("{}if (src) {{", indent));
                self.line(format!("{}    {}", indent, parse));
                self.line(format!("{}}} else {{", indent));
                let mut fields = format!("{}, a, text, len, {}, opts->max_errors, opts->max_depth", state, ext_arg);
                for (on, field) in [(c.glr, "opts->glr_limit"), (!c.kept.is_empty(), "opts->skipped"), (fx, "states")] {
                    if on {
                        let _ = write!(fields, ", {}", field);
                    }
                }
                self.line(format!("{}    TyTextParse p = {{{}}};", indent, fields));
                self.line(format!("{}    e = ty_run_dialects(&p, &ty_dialects, ty_config(opts->features), opts->lenient, &v);", indent));
                self.line(format!("{}}}", indent));
            } else {
                self.line(format!("{}{}", indent, parse));
            }
            if !end.is_empty() {
                self.line(end);
            }
            if let Some(f) = check {
                self.line("    if (e.has_value) {");
                if !names.levels.is_empty() {
                    self.line(format!("        const {} *levels = &opts->levels;", names.levels));
                }
                run_check(f, &read).iter().for_each(|s| self.line(format!("        {}", s)));
                self.line(if self.dialects.is_some() { "        e.diagnostics = ty_reports_join(a, e.diagnostics, rs);" } else { "        e.diagnostics = rs;" });
                self.line("    }");
            }
            self.line(format!("    if (value && e.has_value) *value = {};", read));
            self.line("    if (err) *err = e;");
            self.line("    return ty_parse_ok(&e);");
            self.line("}");
            self.line("");
            let run_args = format!("(a, &src{}{}, opts, value, err)", if self.dialects.is_some() { ", NULL, 0" } else { "" }, if has_ext { ", x" } else { "" });
            if !c.lexers.is_empty() {
                self.hl(format!("/* Parse text[0..len) as `{}`. Returns true, with the value in *value, if there are neither syntax", r.name));
                self.hl(" * errors nor error-level reports. Otherwise there may be a value too: see err->has_value. opts, value and");
                self.hl(" * err may be NULL; opts is then the defaults. */");
                let sig = format!("bool {}({}Arena *a, const char *text, size_t len{}, {})", f_parse, cm, ext_param, out);
                self.hl(format!("{};", sig));
                self.line(format!("{} {{", sig));
                self.line(&defaults);
                if self.dialects.is_some() {
                    self.line(format!("    return ty_parse_{}(a, NULL, text, len{}, opts, value, err);", k, if has_ext { ", x" } else { "" }));
                } else {
                    self.line(format!("    TySource src = ty_from_text({}, a, text, len, {}{});", olex, ext_arg, if c.kept.is_empty() { "" } else { ", opts->skipped" }));
                    self.line(format!("    return ty_parse_{}{};", k, run_args));
                }
                self.line("}");
                self.line("");
            }
            self.hl("/* Parse a token sequence produced by an external lexer. It may leave out EOF (kind 0) at the end. ERROR tokens are");
            self.hl(" * reported as errors. */");
            let sig = format!("bool {}({}Arena *a, {}Tokens tokens{}, {})", f_parse_t, cm, cm, ext_param, out);
            self.hl(format!("{};", sig));
            self.line(format!("{} {{", sig));
            self.line(&defaults);
            self.line(format!("    TySource src = ty_from_tokens({}, a, tokens);", otables));
            self.line(format!("    return ty_parse_{}{};", k, run_args));
            self.line("}");
            self.line("");
            // `<prefix>check_<rule>`: the check function on a value of the rule
            if let Some(f) = check {
                let name = part("check");
                self.hl(format!("/* What `#[check]` reports on a value of `{}`, in the order it reports it (allocated in a). An", r.name));
                self.hl(" * error raised in the check function (`fail`) is the last report, an error. */");
                let lp = if names.levels.is_empty() { String::new() } else { format!(", const {} *levels", names.levels) };
                let sig = format!("{}Reports {}({}Arena *a, {}{}{})", cm, name, cm, decl(&rt, "value"), ext_param, lp);
                self.hl(format!("{};", sig));
                self.line(format!("{} {{", sig));
                run_check(f, "value").iter().for_each(|s| self.line(format!("    {}", s)));
                self.line("    return rs;");
                self.line("}");
                self.line("");
            }
            if !c.glr {
                let value = if x.types().is_unit(ty) { "has no meaning: the rule has no value".into() } else { format!("points to a {}", rt.trim_end()) };
                self.hl(format!("/* Entry point of the checkpoint API. On ACCEPTED, value {}. */", value));
                let sparam = if names.states.is_empty() { String::new() } else { format!(", const {} *states", names.states) };
                if !names.states.is_empty() {
                    self.hl(format!("/* states: of the handlers (NULL: {}initial_states). */", lo));
                }
                let sig = format!("{}Checkpoint {}({}Arena *a{}{}{})", cm, f_start, cm, ext_param, fparam, sparam);
                self.hl(format!("{};", sig));
                self.line(format!("{} {{", sig));
                if !fx {
                    self.line(format!("    return ty_start({}, {}, a, {});", tables, state, ext_arg));
                } else if names.states.is_empty() {
                    self.line(format!("    return ty_start({}, {}, a, {}, (TyStates){{0}});", tables, state, ext_arg));
                } else if fails {
                    self.line(format!("    {} initial = {{0}};", names.states));
                    self.line(format!("    {}SyntaxError *failed;", cm));
                    self.line(format!("    if (!states && !{}initial_states({}, &initial, &failed)) {{", lo, init_args));
                    self.line(format!("        {}Checkpoint cp = ty_cp({}REJECTED, NULL);", cm, n.upper));
                    self.line("        cp.error = failed;");
                    self.line(format!("        cp.errors = ({}Errors){{1, ty_box(a, &failed, sizeof failed)}};", cm));
                    self.line("        return cp;");
                    self.line("    }");
                    self.line(format!("    return ty_start({}, {}, a, {}, states ? *states : initial);", tables, state, ext_arg));
                } else {
                    self.line(format!("    return ty_start({}, {}, a, {}, states ? *states : {}initial_states({}));", tables, state, ext_arg, lo, init_args));
                }
                self.line("}");
                self.line("");
            }
            self.hl(format!("/* S-expression of a `{}` result (a top-level option is shown as its value). */", r.name));
            let sig = format!("const char *{}({}Arena *a, {})", f_sexp, cm, decl(&rt, "v"));
            self.hl(format!("{};", sig));
            self.hl("");
            self.line(format!("{} {{", sig));
            self.sexp_top(ty);
            self.line("}");
            self.line("");
        }
    }
}
