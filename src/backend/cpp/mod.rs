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
//! Actions and functions (`body`) are printed from the lowered code: what can fail is a statement, so
//! that it is done in the order of the spec, and an error returns `false` with the message in the
//! context.

use super::layout::CTables;
use super::{camel_case, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, Variants, FIRST_TOKEN};
use crate::ir::code::FunId;
use std::collections::HashSet;
use types::Cx;

mod body;
pub mod style;
mod types;
#[cfg(test)]
pub(crate) use body::POLICY;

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
    "LONG_MIN", "main", "linux", "unix", "major", "minor", "makedev", "isnan", "isinf", "POLYPACT_NS",
];

/// Constructs that cannot be represented in C++: records that contain themselves by value
/// (through options or tuples; through lists and variants is fine).
pub fn unsupported(c: &Checked, _g: &Grammar) -> Vec<String> {
    let effects = super::effects_unsupported(c, "C++");
    if !effects.is_empty() {
        return effects;
    }
    match types::record_order(c) {
        Ok(_) => vec![],
        Err(cycle) => vec![format!(
            "the C++ backend holds records by value, so record `{}` cannot contain itself through options or tuples (wrap it in a variant or a list)",
            cycle
        )],
    }
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> Vec<OutputFile> {
    let p = Program::new(c, g, &style::CppStyle::new(c));
    let x = Cx::new(&p, g);
    let mut e = Emitter { c, g, v, x: &x, tables: CTables::new(c, g, v), h: String::new(), out: String::new() };
    e.emit_all();
    let base = file_base(&c.name);
    vec![OutputFile { path: format!("{}.hpp", base), contents: e.h }, OutputFile { path: format!("{}.cpp", base), contents: e.out }]
}

pub fn file_base(grammar: &str) -> String {
    crate::backend::c::file_base(grammar)
}

/// The name of the namespace
fn namespace(c: &Checked) -> String {
    let mut ns = ident(&file_base(&c.name));
    if KEYWORDS.contains(&ns.as_str()) || ns.starts_with("ty_") {
        ns.push('_');
    }
    ns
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

/// A C++ string literal (as `std::string` if it holds a NUL byte).
fn cpp_lit(s: &str) -> String {
    crate::backend::c::c_str(s)
}

/// Text safe inside a C++ comment.
fn comment(s: &str) -> String {
    s.replace("*/", "* /").replace('\n', " ").replace('\\', "\\ ")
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

impl<'a> Emitter<'a> {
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
        let n = self.x;
        let guard = format!("POLYPACT_{}_HPP_INCLUDED", n.ns.to_ascii_uppercase());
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
        self.h.push_str(&RUNTIME_HPP.replace("POLYPACT_NS", &n.ns).replace("    // @GLR@\n", if self.c.glr { ARENA_GLR } else { "" }));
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
        for (i, name) in self.x.p.names.terminals.iter().enumerate() {
            let disp = comment(&self.g.terminals[i].name);
            self.hl(format!("inline constexpr int {} = {}; // {}", name, i, disp));
        }
        self.hl("");
    }

    /// The table of the spec's `diagnostic` declarations, the functions that look a diagnostic up
    /// in it, and `Levels`, the levels the parse functions report diagnostics at instead of those
    /// the check function gives
    fn levels(&mut self) {
        let c = self.c;
        if c.diagnostic_type.is_none() {
            return;
        }
        let dn = self.x.diagnostic();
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
        let fields = &self.x.p.names.level_fields;
        for f in fields {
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
        for (d, f) in c.diagnostics.iter().zip(fields) {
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
        let names = &self.x.p.names.feature;
        if c.features.is_empty() {
            return;
        }
        for (f, n) in c.features.iter().zip(names) {
            if f.is_bool() {
                continue;
            }
            self.hl(format!("/// Values of feature `{}`, in order.", f.name));
            self.hl(format!("enum class {} {{ {} }};", n.ty, n.values.join(", ")));
            self.hl("");
        }
        self.hl("/// Which grammar the parser accepts: the spec's `feature` declarations. `Features()` is the");
        self.hl("/// defaults; `Features().with_x(...)` sets one.");
        self.hl("struct Features {");
        for (f, n) in c.features.iter().zip(names) {
            if f.is_bool() {
                self.hl(format!("    bool {} = false;", n.field));
            } else {
                self.hl(format!("    {} {} = {}::{};", n.ty, n.field, n.ty, n.values[0]));
            }
        }
        self.hl("");
        for (f, n) in c.features.iter().zip(names) {
            let fl = &n.field;
            let (ty, def) = if f.is_bool() { ("bool", " = true") } else { (&n.ty[..], "") };
            self.hl(format!("    Features with_{}({} v{}) const {{", fl, ty, def));
            self.hl("        Features f = *this;");
            self.hl(format!("        f.{} = v;", fl));
            self.hl("        return f;");
            self.hl("    }");
        }
        // Setting a feature by its spec name and value name, as `polypact run --feature` does
        self.hl("    /// Set a feature by name (`set(\"std\", \"c11\")`, `set(\"gnu\", \"true\")`); false if the name or value is unknown.");
        self.hl("    bool set(std::string_view name, std::string_view value) {");
        for (f, n) in c.features.iter().zip(names) {
            let fl = &n.field;
            self.hl(format!("        if (name == {}) {{", cpp_lit(&f.name)));
            if f.is_bool() {
                self.hl("            if (value != \"true\" && value != \"false\") return false;");
                self.hl(format!("            {} = value == \"true\";", fl));
                self.hl("            return true;");
            } else {
                for (v, cv) in f.values.iter().zip(&n.values) {
                    self.hl(format!("            if (value == {}) {{", cpp_lit(v)));
                    self.hl(format!("                {} = {}::{};", fl, n.ty, cv));
                    self.hl("                return true;");
                    self.hl("            }");
                }
                self.hl("            return false;");
            }
            self.hl("        }");
        }
        self.hl("        return false;");
        self.hl("    }");
        self.hl("};");
        self.hl("");
    }

    fn externs(&mut self) {
        let c = self.c;
        let x = self.x;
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
        for (e, f) in x.p.code.externs.iter().zip(&x.p.names.externs) {
            let mut ps: Vec<String> = vec!["Arena& a".into()];
            ps.extend(e.params.iter().enumerate().map(|(i, t)| x.param(*t, &format!("a{}", i))));
            self.hl(format!("    virtual Result<{}, std::string> {}({}) const = 0;", x.ct(e.ret), f, ps.join(", ")));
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
        self.x.tokens.iter().for_each(|t| add(self.x.ct(*t)));
        for (n, t) in self.g.nonterms.iter().zip(&self.x.p.nonterms) {
            if !matches!(n.kind, crate::grammar::NontermKind::Builder { .. }) {
                add(self.x.ct(*t));
            }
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
        if self.c.diagnostic_type.is_none() {
            return;
        }
        self.line(format!("static std::optional<Level> ty_level_of(const void* levels, const {}& d) {{", self.x.diagnostic()));
        self.line("    return static_cast<const Levels*>(levels)->get(diagnostic_index(d));");
        self.line("}");
        self.line("");
    }

    fn actions_and_tables(&mut self) {
        body::functions(self.x, &mut self.out);
        let fns = body::actions(self.x, &mut self.out);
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
                let fld = &self.x.p.names.feature[k].field;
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
        let x = self.x;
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
                    self.line(format!("        auto r = cx.x->{}(*cx.a, s);", x.p.names.externs[*i]));
                    self.line("        if (!r) return ty_fail(cx, r.error(), loc);");
                    self.line(format!("        ty_put<{}>(*cx.a, out, *r);", x.ct(x.p.code.externs[*i].ret)));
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

    // ---------------- API ----------------

    /// The statements running the check function `f` on `v` into `rs` (a vector of reports).
    fn run_check(&self, f: FunId, v: &str, ext_arg: &str, levels: bool) -> Vec<String> {
        let d = self.x.diagnostic();
        // What the function makes goes in a scratch arena
        let mut out = vec!["TyScratch scratch(arena);".to_string(), format!("TyReporter<{}> rep{{arena}};", d)];
        if levels {
            out.push("rep.level_of = ty_level_of;".into());
            out.push("rep.levels = &levels;".into());
        }
        out.push(format!("TyCtx cx{{&scratch.arena(), {}, {{}}, NO_LOC}};", ext_arg));
        let call = body::call(self.x, f, &[v.to_string()], || "NO_LOC".into(), "rep", None);
        if body::can_fail(self.x, f) {
            out.push(format!("bool ok = {};", call));
            out.push("auto rs = rep.finish(ok, cx);".into());
        } else {
            out.push(format!("{};", call));
            out.push("auto rs = rep.finish(true, cx);".into());
        }
        out
    }

    fn api(&mut self) {
        let c = self.c;
        let x = self.x;
        let has_ext = self.has_ext();
        let multi = !c.features.is_empty();
        let diags = c.diagnostic_type.is_some();
        let d = x.diagnostic();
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
        let limit = if c.glr { ", arena.glr_limit()" } else { "" };
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let rt = x.ct(x.p.rules[rule]);
            let check = x.p.code.checks[k];
            let state = self.v.tables[0].1.start_states[k];
            let names = &x.p.names.starts[k];
            let [f_parse, f_throw, f_try, f_parse_t, f_try_t, f_start] =
                ["parse", "parse_or_throw", "try_parse", "parse_tokens", "try_parse_tokens", "start"].map(|part| &names.parts[part]);
            // The parses of the tokens of a text and of an array, which differ in the type of the source
            let (t_parse, t_try) = (format!("ty_parse_{}", names.base), format!("ty_try_parse_{}", names.base));
            let res = format!("Result<{}, SyntaxError>", rt);
            let pres = format!("ParseResult<{}, {}>", rt, d);
            self.line("template <class Src>");
            self.line(format!("static {} {}(Arena& arena, Src&& tokens{}) {{", res, t_parse, tail(&def_ps)));
            let unused_levels = check.is_none() && diags;
            if unused_levels {
                self.line("    (void)levels;");
            }
            self.line(format!("    auto r = {}(arena, {}, {}, std::move(tokens), {}{});", if c.glr { "ty_glr_run" } else { "ty_run" }, tables, state, ext_arg, limit));
            self.line("    if (!r) return Err<SyntaxError>{r.error()};");
            self.line(format!("    {} v = ty_get<{}>(*r);", rt, rt));
            if let Some(f) = check {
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
            if let Some(f) = check {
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
            self.hl("/// Parse a token sequence produced by an external lexer, into the arena. It must end with EOF");
            self.hl("/// (kind 0).");
            self.hl(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{});", res, f_parse_t, tail(&decl_ps)));
            self.line(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{}) {{", res, f_parse_t, tail(&def_ps)));
            self.line(format!("    return {}(arena, TyTokens(arena, ({})->num_terms, tokens){});", t_parse, tables, pass_s));
            self.line("}");
            self.line("");
            self.hl("/// Parse a token sequence with error recovery, into the arena. ERROR tokens are reported as errors.");
            self.hl(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{});", pres, f_try_t, tail(&decl_ps)));
            self.line(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{}) {{", pres, f_try_t, tail(&def_ps)));
            self.line(format!("    return {}(arena, TyTokens(arena, ({})->num_terms, tokens){});", t_try, tables, pass_s));
            self.line("}");
            self.line("");
            // `check_<rule>`: the check function on a value of the rule
            if let (Some(name), Some(f)) = (names.parts.get("check"), check) {
                self.hl(format!("/// What `#[check]` reports on a value of `{}`, in the order it reports it. An error raised in", r.name));
                self.hl("/// the check function (`fail`) is the last report, an error.");
                self.hl("/// The reports' diagnostics are made in the arena.");
                let mut dp = vec!["Arena& arena".to_string(), format!("{} value", if x.scalar(x.p.rules[rule]) { rt.clone() } else { format!("const {}&", rt) })];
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
