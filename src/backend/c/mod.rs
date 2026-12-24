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
use crate::grammar::{Grammar, Variants, FIRST_TOKEN};
use crate::ir::code::{FunId, Type};
use std::collections::HashSet;
use std::fmt::Write as _;
use style::CStyle;
use types::Cx;

mod body;
pub mod expr;
pub mod style;
mod types;
#[cfg(test)]
pub(crate) use body::POLICY;

const RUNTIME_H: &str = include_str!("runtime.h");
const RUNTIME_API_H: &str = include_str!("runtime_api.h");
const RUNTIME_C: &str = include_str!("runtime.c");
/// With `#[glr]`: the limit of the work, in the header and the source
const GLR_H: &str = "/* How much work a parse into this arena may take if the input is ambiguous: this many reductions for
 * each token read, and for 1000 more (0: no limit; default 200). An input that takes more is an error. */
void tyP_arena_set_glr_limit(TyPArena *a, size_t reductions);
";
const GLR_C: &str = "
void tyP_arena_set_glr_limit(TyPArena *a, size_t reductions) { a->glr_limit = reductions; }
";

/// C keywords and standard macros or type names that generated identifiers must avoid.
const KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for",
    "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "bool", "true", "false", "NULL", "EOF", "errno",
    "assert", "offsetof", "alignas", "alignof", "static_assert", "noreturn", "thread_local", "complex", "imaginary", "stdin",
    "stdout", "stderr", "isnan", "isinf", "INFINITY", "NAN", "int64_t", "uint64_t", "int32_t", "uint32_t", "uint16_t", "size_t",
    "max_align_t", "PRId64", "INT64_C", "INT64_MAX", "INT64_MIN", "SIZE_MAX", "main", "TY_UNUSED", "abort",
];

/// Constructs that cannot be represented in C. Everything is supported.
pub fn unsupported(c: &Checked, _g: &Grammar) -> Vec<String> {
    super::effects_unsupported(c, "C")
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> Vec<OutputFile> {
    let style = CStyle::new(c);
    let p = Program::new(c, g, &style);
    let x = Cx::new(&p, &style);
    let mut e = Emitter { c, g, v, x: &x, tables: CTables::new(c, g, v), h: String::new(), out: String::new() };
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
fn runtime_names(camel: &str, lower: &str, upper: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for src in [RUNTIME_H, RUNTIME_API_H, RUNTIME_C, GLR_H] {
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
        self.hl("");
        self.hl("#ifdef __cplusplus");
        self.hl("extern \"C\" {");
        self.hl("#endif");
        self.hl("");
        self.h.push_str(&subst(RUNTIME_H, n));
        self.hl("");
        if c.glr {
            self.h.push_str(&subst(GLR_H, n));
            self.hl("");
        }
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.h.push_str(&subst(RUNTIME_API_H, n));
        self.hl("");

        self.line(&head);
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
        if c.glr {
            self.out.push_str(&subst(GLR_C, n));
        }
        self.line("");
        self.constructors();
        self.helpers();
        self.actions_and_tables();
        self.lexer();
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
            let disp = comment(&self.g.terminals[i].name);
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
            self.hl(format!("/* Values of feature `{}`, in order. */", f.name));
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
        self.hl(" * is a C string, so that `return \"no such type\";` is all it takes. */");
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
        let g = self.g;
        // Shared by every configuration
        self.line("static const TyProd ty_prods[] = {");
        for (p, pr) in g.prods.iter().enumerate() {
            let (pick, f) = body::action(self.x, p, &names);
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
        self.line(format!("static const TyLexTables *ty_lexer_for({} f) {{", self.x.p.names.features));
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
        let (n, x) = (self.x.s, self.x);
        self.line(format!("static bool ty_convert(TyCtx *cx, int kind, {}str s, {}Loc loc, void **out) {{", n.lower, n.camel));
        self.line("    (void)cx, (void)s, (void)loc;");
        self.line("    switch (kind) {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let Some(conv) = &tok.convert else { continue };
            self.line(format!("    case {}: {{ /* {} */", k + FIRST_TOKEN, comment(&tok.display())));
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
                Convert::Expr(_) => unreachable!("rejected"),
                Convert::Extern(i) => {
                    self.line(format!("        {} = {{0}};", decl(&x.ct(x.p.code.externs[*i].ret), "r")));
                    self.line(format!("        if (!ty_ok(cx, cx->x->{}(cx->x->ctx, cx->arena, s, &r), &loc)) return false;", x.p.names.externs[*i]));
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
        let fpass = if multi { ", features" } else { "" };
        let ext_arg = if has_ext { "x" } else { "NULL" };
        // The parse functions also take the levels of the diagnostics, after the features
        let (pparam, ppass) = if names.levels.is_empty() {
            (fparam.clone(), fpass.to_string())
        } else {
            (format!("{}, const {} *levels", fparam, names.levels), format!("{}, levels", fpass))
        };
        let level_of = if names.levels.is_empty() { "NULL" } else { "levels ? ty_level_of : NULL" };
        let levels_arg = if names.levels.is_empty() { "NULL" } else { "levels" };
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
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ty = x.p.rules[rule];
            let rt = x.ct(ty);
            // The pointer to a value of type `()` may be NULL
            let read = if x.types().is_unit(ty) { "0".to_string() } else { format!("*({})v", ptr(&rt)) };
            let state = self.v.tables[0].1.start_states[k];
            let part = |p: &str| &names.starts[k].parts[p];
            let (res, f_parse, f_try) = (part("result"), part("parse"), part("try_parse"));
            let (f_parse_t, f_try_t) = (part("parse_tokens"), part("try_parse_tokens"));
            let (f_start, f_sexp) = (part("start"), part("sexp"));
            let check = x.p.code.checks[k];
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
            let unused_levels = check.is_none() && !names.levels.is_empty();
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
            let run_check = |f: FunId, v: &str, lv: &str| {
                let copy = if c.diagnostic_type.is_some() { "ty_copy_diagnostic" } else { "NULL" };
                let call = body::call(x, f, &[v.to_string()], || "&ty_no_loc".into(), "");
                // (A check has no value)
                let ok = if body::can_fail(x, f) { call } else { format!("({}, true)", call) };
                [
                    format!("TyReporter rep = {{a, {}, {}, {}, NULL, 0, 0}};", copy, level_of, lv),
                    format!("TyCtx cx_ = {{ty_scratch_open(a), {}, {{0}}, ty_no_loc, &rep}}, *cx = &cx_;", ext_arg),
                    format!("{}Reports rs = ty_reports_done(cx, {});", cm, ok),
                ]
            };
            if let Some(f) = check {
                // The first error-level report fails the parse
                self.line("    {");
                run_check(f, &read, levels_arg).iter().for_each(|s| self.line(format!("        {}", s)));
                self.line(format!("        {}SyntaxError *ce = ty_first_error(a, rs);", cm));
                self.line("        if (ce) {");
                self.line("            if (err) *err = ce;");
                self.line("            return false;");
                self.line("        }");
                self.line("    }");
            }
            self.line(format!("    if (out) *out = {};", read));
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
            self.line(format!("    if (r.accepted) r.value = {};", read));
            if let Some(f) = check {
                self.line("    if (r.accepted) {");
                run_check(f, "r.value", levels_arg).iter().for_each(|s| self.line(format!("        {}", s)));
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
            self.line(format!("    TySource src = ty_from_tokens({}, a, tokens);", tables));
            self.line(format!("    return ty_parse_{}{}, out, err);", k, run_args));
            self.line("}");
            self.line("");
            self.hl("/* Parse a token sequence with error recovery. ERROR tokens are reported as errors. */");
            let sig = format!("{} {}({}Arena *a, {}Tokens tokens{}{})", res, f_try_t, cm, cm, ext_param, pparam);
            self.hl(format!("{};", sig));
            self.line(format!("{} {{", sig));
            self.line(format!("    TySource src = ty_from_tokens({}, a, tokens);", tables));
            self.line(format!("    return ty_try_parse_{}{});", k, run_args));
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
                run_check(f, "value", levels_arg).iter().for_each(|s| self.line(format!("    {}", s)));
                self.line("    return rs;");
                self.line("}");
                self.line("");
            }
            if !c.glr {
                let value = if x.types().is_unit(ty) { "has no meaning: the rule has no value".into() } else { format!("points to a {}", rt.trim_end()) };
                self.hl(format!("/* Entry point of the checkpoint API. On ACCEPTED, value {}. */", value));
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
            let s = match x.types().get(ty) {
                Type::Option(e) if x.nilable(*e) => format!("v ? {} : \"None\"", x.sx(*e, "v")),
                Type::Option(e) => format!("v.has ? {} : \"None\"", x.sx(*e, "v.val")),
                _ => x.sx(ty, "v"),
            };
            self.line(format!("    return {};", s));
            self.line("}");
            self.line("");
        }
    }
}
