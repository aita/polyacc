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
//! is `int64_t`. The parse functions return a `Parsed<T, D>`, with the value, all the errors and the
//! reports; its `into_result()` gives a `Result<T, ParseError>`, and `value_or_throw()` throws.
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
use crate::grammar::{Grammar, Variants};
use crate::ir::code::FunId;
use std::collections::HashSet;
use types::Cx;

mod body;
mod host;
pub mod style;
mod types;
#[cfg(test)]
pub(crate) use body::POLICY;

const RUNTIME_HPP: &str = include_str!("runtime.hpp");
const RUNTIME_API_HPP: &str = include_str!("runtime_api.hpp");
const RUNTIME_CPP: &str = include_str!("runtime.cpp");
const STRINGS: &str = include_str!("strings.cpp");
/// C++ keywords, standard macros and names the generated code uses unqualified, which generated
/// identifiers must avoid.
pub(super) const KEYWORDS: &[&str] = &[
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
    match types::record_order(c) {
        Ok(_) => vec![],
        Err(cycle) => vec![format!(
            "the C++ backend holds records by value, so record `{}` cannot contain itself through options or tuples (wrap it in a variant or a list)",
            cycle
        )],
    }
}

pub use host::problems as host_problems;

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> Vec<OutputFile> {
    let mut p = Program::new(c, g, &style::CppStyle::new(c));
    let hosts = host::CppHosts::new(c);
    hosts.apply(&mut p.names);
    hosts.all.publish(&mut p);
    let x = Cx::new(&p, g, hosts);
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    let mut e = Emitter { c, g, v, x: &x, tables: CTables::new(c, g, v, dialects.as_ref()), dialects, h: String::new(), out: String::new() };
    e.emit_all();
    let base = super::c::base(c);
    vec![OutputFile { path: format!("{}.hpp", base), contents: e.h }, OutputFile { path: format!("{}.cpp", base), contents: e.out }]
}

pub fn file_base(grammar: &str) -> String {
    crate::backend::c::file_base(grammar)
}

/// What the headers of the standard library declare in the global namespace besides `std` (with GCC 13 on Linux, but for
/// names with a `_` in them), and `main`: no namespace can have such a name
const GLOBALS: &str = include_str!("globals.txt");

/// Whether a namespace outside of others cannot have the name
pub(super) fn is_global(name: &str) -> bool {
    GLOBALS.split_whitespace().any(|g| g == name)
}

/// The name of the namespace
fn namespace(c: &Checked) -> String {
    if let Some(ns) = &c.output.namespace {
        return ns.clone();
    }
    let mut ns = ident(&super::c::base(c));
    if KEYWORDS.contains(&ns.as_str()) || ns.starts_with("ty_") || is_global(&ns) {
        ns.push('_');
    }
    ns
}

/// Identifiers that occur in the runtime.
fn runtime_names(c: &Checked) -> HashSet<String> {
    let mut out = HashSet::new();
    for src in [RUNTIME_HPP, RUNTIME_API_HPP, RUNTIME_CPP, STRINGS] {
        let mut cur = String::new();
        // Without comments and strings
        let code: String = super::runtime_for(src, c, false)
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
/// `ty_locales`: the messages of each language, sorted by the English ones
fn locales(c: &Checked) -> String {
    let mut out = String::new();
    let view = |s: &str| format!("{{{}, {}}}", cpp_lit(s), s.len());
    for (k, l) in c.locales.iter().enumerate() {
        out.push_str(&format!("static constexpr TyMessage ty_messages_{}[] = {{\n", k));
        for e in &l.entries {
            out.push_str(&format!("    {{{}, {}}},\n", view(&e.key), view(&e.text)));
        }
        out.push_str("};\n");
    }
    out.push_str("static constexpr TyMessages ty_locales[] = {\n");
    for (k, l) in c.locales.iter().enumerate() {
        out.push_str(&format!("    {{{}, ty_messages_{}, {}}},\n", view(&l.name), k, l.entries.len()));
    }
    out + "};\n\n"
}

fn comment(s: &str) -> String {
    s.replace("*/", "* /").replace('\n', " ").replace('\\', "\\ ")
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
        let guard = format!("POLYPACT_{}_HPP_INCLUDED", n.ns.replace("::", "_").to_ascii_uppercase());
        self.hl(crate::emit::line_header(&c.name, "// "));
        self.hl(format!("#ifndef {}", guard));
        self.hl(format!("#define {}", guard));
        self.hl("");
        for inc in ["algorithm", "atomic", "cassert", "cstddef", "cstdint", "cstdlib", "cstring", "initializer_list", "new", "type_traits", "memory", "optional", "ostream", "stdexcept", "string", "string_view", "tuple", "unordered_map", "utility", "variant", "vector"] {
            self.hl(format!("#include <{}>", inc));
        }
        n.host.includes().iter().for_each(|l| self.hl(l));
        self.hl("");
        self.hl(format!("namespace {} {{", n.ns));
        self.hl("");
        self.host_first();
        self.h.push_str(&super::runtime_for(RUNTIME_HPP, c, false).replace("POLYPACT_NS", &n.ns));
        if !c.locales.is_empty() {
            let names: Vec<String> = c.locales.iter().map(|l| cpp_lit(&l.name)).collect();
            self.hl("");
            self.hl("/// The languages of `message_in`");
            self.hl(format!("inline constexpr const char* LOCALES[] = {{{}}};", names.join(", ")));
        }
        self.hl("");
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.states();
        self.parse_options();
        self.value_type();
        self.h.push_str(&super::runtime_for(RUNTIME_API_HPP, self.c, false));
        self.hl("");

        self.line(crate::emit::line_header(&c.name, "// "));
        self.line(format!("#include \"{}.hpp\"", super::c::base(c)));
        self.line("");
        for inc in ["algorithm", "chrono", "climits", "cmath", "cstdio", "cstdlib", "cstring", "deque", "limits", "random"] {
            self.line(format!("#include <{}>", inc));
        }
        if self.dialects.is_some() {
            self.line("#include <iterator>");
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
        let strings = if self.x.p.code.uses_strings() { super::runtime_for(STRINGS, c, false) } else { String::new() };
        let runtime = super::runtime_for(RUNTIME_CPP, c, self.dialects.is_some()).replace("/*@@LOCALES@@*/\n", &locales(c)).replace("POLYPACT_NS", &n.ns);
        for l in runtime.lines().chain(strings.lines()) {
            if l.starts_with("static ") && l.contains('(') {
                self.line(format!("[[maybe_unused]] {}", l));
            } else {
                self.line(l);
            }
        }
        self.line("");
        self.type_impls();
        self.host_impls();
        self.actions_and_tables();
        self.lexer();
        self.dialects();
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
            let disp = comment(super::kind_name(self.g, self.c, i));
            self.hl(format!("inline constexpr int {} = {}; // {}", name, i, disp));
        }
        self.hl("");
    }

    /// `ParseOptions`: what a parse can be told, with the features and levels if the spec has some
    fn parse_options(&mut self) {
        self.hl("/// How to parse.");
        self.hl("struct ParseOptions {");
        self.hl("    /// Stop at this many syntax errors (0: 100). With 1, nothing is done to go on after an error.");
        self.hl("    size_t max_errors = 0;");
        self.hl("    /// How deep values may be nested (0: 1000; SIZE_MAX: no limit). Input that is nested deeper is an error,");
        self.hl("    /// since code that follows a value may take stack for each level.");
        self.hl("    size_t max_depth = 0;");
        if !self.c.features.is_empty() {
            self.hl("    /// Which grammar the parser accepts");
            self.hl("    Features features = {};");
        }
        if self.c.diagnostic_type.is_some() {
            self.hl("    /// The level each diagnostic is reported at");
            self.hl("    Levels levels = {};");
        }
        if self.c.glr {
            self.hl("    /// How much work the parse may take, if the input is ambiguous: this many reductions for each");
            self.hl("    /// token read, and for 1000 more (0: 200; SIZE_MAX: no limit). An input that takes more is an error.");
            self.hl("    size_t glr_limit = 0;");
        }
        if self.dialects.is_some() {
            self.hl("    /// If set, and the text is of another dialect, it is parsed as that, and what is not of the one that");
            self.hl("    /// `features` chooses is reported at this level. By default these are syntax errors.");
            self.hl("    std::optional<Level> lenient = {};");
        }
        if !self.c.handlers.is_empty() {
            self.hl("    /// The states of the handlers at the start (nothing: `initial_states`)");
            self.hl(format!("    std::optional<{}> states = {{}};", self.x.p.names.states));
        }
        self.hl("};");
        self.hl("");
    }

    /// Whether an initial state can raise an error
    fn init_fails(&self) -> bool {
        self.x.p.code.handlers.iter().any(|h| body::can_fail(self.x, h.init))
    }

    /// The type `States`, and the declaration of the function for the initial ones
    fn states(&mut self) {
        let x = self.x;
        let names = &x.p.names;
        if !self.c.has_effects() {
            return;
        }
        if self.c.handlers.is_empty() {
            self.hl("struct TyStates {};");
            self.hl("");
            return;
        }
        self.hl("/// The states of the handlers. `initial_states` gives the initial ones of the spec.");
        self.hl(format!("struct {} {{", names.states));
        for (h, f) in x.p.code.handlers.iter().zip(&names.state) {
            self.hl(format!("    /// The state of handler `{}`", h.name));
            self.hl(format!("    {} {} = {{}};", x.ct(h.state), f));
        }
        self.hl("};");
        self.hl(format!("using TyStates = {};", names.states));
        self.hl("");
        let (ret, params) = self.initial();
        self.hl("/// The initial states of the handlers, in the arena.");
        self.hl(format!("{} initial_states({});", ret, params));
        self.hl("");
    }

    /// What `initial_states` returns and takes
    fn initial(&self) -> (String, String) {
        let st = &self.x.p.names.states;
        let ret = if self.init_fails() { format!("Result<{}, SyntaxError>", st) } else { st.clone() };
        (ret, format!("Arena& arena{}", if self.has_ext() { ", const Externs& x" } else { "" }))
    }

    /// `initial_states`
    fn states_fn(&mut self) {
        if self.c.handlers.is_empty() {
            return;
        }
        let x = self.x;
        let (ret, params) = self.initial();
        self.line(format!("{} initial_states({}) {{", ret, params));
        self.line(format!("    TyCtx cx{{&arena, {}, {{}}, NO_LOC}};", if self.has_ext() { "&x" } else { "nullptr" }));
        for (h, f) in x.p.code.handlers.iter().zip(&x.p.names.state) {
            let to = format!("cx.s.{}", f);
            let call = body::call(x, h.init, &[], || "NO_LOC".into(), "", Some(&to));
            if body::can_fail(x, h.init) {
                self.line(format!("    if (!{}) return Err<SyntaxError>{{ty_action_error(cx)}};", call));
            } else {
                self.line(format!("    {} = {};", to, call));
            }
        }
        self.line("    return cx.s;");
        self.line("}");
        self.line("");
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
        self.hl("/// Internal: the same, for `Parsed`");
        self.hl(format!("inline std::optional<DiagnosticInfo> ty_info(const {}& d) {{ return diagnostic_info(d); }}", dn));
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
            self.hl(format!("/// Values of feature `{}`, the default first.", f.name));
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
        self.hl(format!("using StackValue = std::variant<{}>;", ts.join(", ")));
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
        if self.c.has_effects() {
            body::guards(self.x, &mut self.out);
            self.states_fn();
        }
        let g = self.g;
        // Shared by every configuration
        let (pool, nesting) = self.x.p.nesting_pool();
        if !pool.is_empty() {
            let pool: Vec<String> = pool.iter().map(|x| x.to_string()).collect();
            self.table("unsigned short", "ty_nesting", &pool);
        }
        self.line("static const TyProd ty_prods[] = {");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            let nest = nesting[p].map_or("nullptr".to_string(), |k| format!("ty_nesting + {}", k));
            self.line(format!("    {{{}, {}, {}, {}}}, // {}", pr.lhs, pr.rhs.len(), nest, f, comment(&g.show_prod(p, None))));
        }
        self.line("};");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { cpp_lit("end of input") } else { cpp_lit(g.terminals[i].shown()) }).collect();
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
        if c.uses_contexts() {
            let l = self.tables.lex.as_ref().unwrap();
            let special: Vec<String> = l.special.iter().map(|s| format!("{{{}, {}, {}}}", s.kind, s.convert, s.step)).collect();
            let names: Vec<String> = l.context_names.iter().map(|n| cpp_lit(n)).collect();
            let starts: Vec<String> = l.context_starts.iter().map(|x| format!("{{{}}}", x.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", "))).collect();
            let n = names.len();
            self.line(format!("static const int ty_special[][3] = {{{}}};", special.join(", ")));
            self.line(format!("static const char* const ty_contexts[] = {{{}}};", names.join(", ")));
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
        self.table("TyLexTables* const", "ty_lexers_all", &all);
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.table("uint8_t", "ty_lex_by_config", &by);
        self.line("static const TyLexTables* ty_lexer_for(const Features& f) {");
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
        self.table("TyParseTables* const", "ty_dialect_tables", &of("ty_tables", by));
        let states: Vec<String> = by.iter().map(|&t| self.tables.parse.configs[t].goto_base.values.len().to_string()).collect();
        self.table("uint32_t", "ty_dialect_states", &states);
        let lexers = if self.c.tokens_vary { of("ty_lexer", &self.c.lexer_by_config) } else { vec!["&ty_lexer".into(); by.len()] };
        self.table("TyLexTables* const", "ty_dialect_lexers", &lexers);
        let whens: Vec<String> = d.conditions.iter().flat_map(|w| [cpp_lit(&w.what), cpp_lit(&w.text)]).collect();
        self.table("char* const", "ty_dialect_whens", &whens);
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
            more.push_str(&format!(", {}", self.g.terminals.len()));
        }
        if self.c.uses_contexts() {
            more.push_str(&format!(", {}, ty_special, ty_context_starts[{}], ty_contexts", l.special_from, i));
        }
        let s = format!("static const TyLexTables ty_lexer{} = {{ty_byte_class, {}, ty_trans, ty_accept, {}, ty_convert{}}};", suffix, l.num_classes, l.starts[i], more);
        self.line(s);
    }

    fn convert_fn(&mut self) {
        let x = self.x;
        self.line("static bool ty_convert(TyCtx& cx, int kind, std::string_view s, Loc loc, StackValue& out) {");
        self.line("    (void)cx, (void)s, (void)loc;");
        self.line("    switch (kind) {");
        for (code, k, conv) in super::layout::conversions(self.c) {
            let tok = &self.c.tokens[k];
            self.line(format!("    case {}: {{ // {}", code, comment(&tok.display())));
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
                Convert::Expr(i) => {
                    let f = x.p.code.tokens[i];
                    let t = x.ct(x.p.code.fun(f).ret);
                    let call = body::call(x, f, &["s".into()], || "loc".into(), "", Some("r"));
                    if body::can_fail(x, f) {
                        self.line(format!("        {} r{{}};", t));
                        self.line(format!("        if (!{}) return false;", call));
                    } else {
                        self.line(format!("        {} r = {};", t, call));
                    }
                    self.line(format!("        ty_put<{}>(*cx.a, out, r);", t));
                }
                Convert::Extern(i) => {
                    self.line(format!("        auto r = cx.x->{}(*cx.a, s);", x.p.names.externs[i]));
                    self.line("        if (!r) return ty_fail(cx, ty_text(r.error()), loc);");
                    self.line(format!("        ty_put<{}>(*cx.a, out, *r);", x.ct(x.p.code.externs[i].ret)));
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
        let tail = |ps: &[String]| ps.iter().map(|p| format!(", {}", p)).collect::<String>();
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
            if !c.kept.is_empty() {
                self.hl("/// `skipped`, if it is not null, gets what the skips with names matched.");
                dp.push("SkippedList* skipped = nullptr".to_string());
                fp.push("SkippedList* skipped".to_string());
            }
            self.hl(format!("std::vector<Token> tokenize(Arena& arena, std::string_view text{});", tail(&dp)));
            self.hl("");
            self.line(format!("std::vector<Token> tokenize(Arena& arena, std::string_view text{}) {{", tail(&fp)));
            self.line(format!("    return TyLexer(arena, {}, text, {}{}).all();", lex, ext_arg, if c.kept.is_empty() { "" } else { ", skipped" }));
            self.line("}");
            self.line("");
        }
        // The parse functions take the externs and the options
        let externs = if has_ext { ", const Externs& x" } else { "" };
        let args = format!("{}, options", if has_ext { ", x" } else { "" });
        let otables = if multi { "ty_tables_for(options.features)" } else { tables };
        let olex = if c.tokens_vary { "ty_lexer_for(options.features)" } else { lex };
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let rt = x.ct(x.p.rules[rule]);
            let check = x.p.code.checks[k];
            let state = self.v.tables[0].1.start_states[k];
            let names = &x.p.names.starts[k];
            let [f_parse, f_parse_t, f_start] = ["parse", "parse_tokens", "start"].map(|part| &names.parts[part]);
            // The parses of the tokens of a text and of an array differ in the type of the source
            let t_parse = format!("ty_parse_{}", names.base);
            let res = format!("Parsed<{}, {}>", rt, d);
            let (run, max) = if c.glr { ("ty_glr_run", "max_errors, options.glr_limit") } else { ("ty_run", "max_errors") };
            // (With other dialects, the source is a function that parses)
            let param = if self.dialects.is_some() { "const Src& parse" } else { "Src&& tokens" };
            self.line("template <class Src>");
            self.line(format!("static {} {}(Arena& arena, {}{}, const ParseOptions& options) {{", res, t_parse, param, externs));
            self.line(format!("    {} r;", res));
            let mut states = "";
            if c.has_effects() {
                states = ", TyStates()";
            }
            if !c.handlers.is_empty() {
                states = ", states";
                let st = &x.p.names.states;
                let init = if has_ext { "initial_states(arena, x)" } else { "initial_states(arena)" };
                self.line(format!("    {} states;", st));
                self.line("    if (options.states) {");
                self.line("        states = *options.states;");
                if self.init_fails() {
                    self.line(format!("    }} else if (auto initial = {}) {{", init));
                    self.line("        states = *initial;");
                    self.line("    } else {");
                    self.line("        r.errors.push_back(initial.error());");
                    self.line("        return r;");
                } else {
                    self.line("    } else {");
                    self.line(format!("        states = {};", init));
                }
                self.line("    }");
            }
            if self.dialects.is_some() {
                self.line(format!("    (void)arena, (void)options{};", if has_ext { ", (void)x" } else { "" }));
                self.line(format!("    std::vector<Report<{}>> first;", d));
                self.line(format!("    TyOutcome out = parse({}first);", states.strip_prefix(", ").map_or(String::new(), |s| format!("{}, ", s))));
            } else {
                self.line(format!("    TyOutcome out = {}(arena, {}, {}, std::move(tokens), {}, options.{}, options.max_depth{});", run, otables, state, ext_arg, max, states));
            }
            self.line(format!("    if (out.value) r.value.emplace(ty_get<{}>(*out.value));", rt));
            self.line("    r.errors = std::move(out.errors);");
            if self.dialects.is_some() {
                self.line("    r.diagnostics = std::move(first);");
            }
            if let Some(f) = check {
                self.line("    if (r.value) {");
                if diags {
                    self.line("        const Levels& levels = options.levels;");
                }
                for l in self.run_check(f, "*r.value", ext_arg, diags) {
                    self.line(format!("        {}", l));
                }
                if self.dialects.is_some() {
                    self.line("        r.diagnostics.insert(r.diagnostics.end(), std::make_move_iterator(rs.begin()), std::make_move_iterator(rs.end()));");
                } else {
                    self.line("        r.diagnostics = std::move(rs);");
                }
                self.line("    }");
            }
            self.line("    return r;");
            self.line("}");
            self.line("");
            if !c.lexers.is_empty() {
                self.hl(format!("/// Parse the whole input as `{}`, into the arena.", r.name));
                self.hl(format!("{} {}(Arena& arena, std::string_view text{}, const ParseOptions& options = {{}});", res, f_parse, externs));
                self.line(format!("{} {}(Arena& arena, std::string_view text{}, const ParseOptions& options) {{", res, f_parse, externs));
                let skipped = if c.kept.is_empty() { "" } else { ", &skipped" };
                if !skipped.is_empty() {
                    self.line("    SkippedList skipped;");
                }
                let source = if self.dialects.is_some() {
                    self.line(format!("    const auto parse = [&]({}auto& first) {{", if c.has_effects() { "const TyStates& states, " } else { "" }));
                    self.line("        const TyDialects& d = ty_dialects;");
                    self.line("        const auto run = [&](size_t k) {");
                    if !skipped.is_empty() {
                        self.line("            skipped = SkippedList();");
                    }
                    let lexer = format!("TyLexer(arena, d.lexers[k], text, {}{})", ext_arg, skipped);
                    self.line(format!("            return {}(arena, d.tables[k], {}, {}, {}, options.{}, options.max_depth{});", run, state, lexer, ext_arg, max, if c.has_effects() { ", states" } else { "" }));
                    self.line("        };");
                    self.line(format!(
                        "        return ty_run_dialects<{}>(run, d, ty_config(options.features), {}, arena, text, {}{}, options.max_errors, {}, options.max_depth, options.lenient, first);",
                        d,
                        state,
                        ext_arg,
                        if c.has_effects() { ", states" } else { "" },
                        if c.glr { "options.glr_limit" } else { "0" }
                    ));
                    self.line("    };");
                    "parse".to_string()
                } else {
                    format!("TyLexer(arena, {}, text, {}{})", olex, ext_arg, skipped)
                };
                if skipped.is_empty() {
                    self.line(format!("    return {}(arena, {}{});", t_parse, source, args));
                } else {
                    self.line(format!("    auto r = {}(arena, {}{});", t_parse, source, args));
                    self.line("    r.skipped = std::move(skipped);");
                    self.line("    return r;");
                }
                self.line("}");
                self.line("");
            }
            self.hl("/// Parse a token sequence produced by an external lexer, into the arena. It may leave out");
            self.hl("/// EOF (kind 0) at the end. ERROR tokens are reported as errors.");
            self.hl(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{}, const ParseOptions& options = {{}});", res, f_parse_t, externs));
            self.line(format!("{} {}(Arena& arena, const std::vector<Token>& tokens{}, const ParseOptions& options) {{", res, f_parse_t, externs));
            let source = format!("TyTokens(arena, ({})->num_terms, tokens)", otables);
            if self.dialects.is_some() {
                let (param, states) = if c.has_effects() { ("const TyStates& states, ", ", states") } else { ("", "") };
                self.line(format!("    const auto parse = [&]({}auto&) {{", param));
                self.line(format!("        return {}(arena, {}, {}, {}, {}, options.{}, options.max_depth{});", run, otables, state, source, ext_arg, max, states));
                self.line("    };");
                self.line(format!("    return {}(arena, parse{});", t_parse, args));
            } else {
                self.line(format!("    return {}(arena, {}{});", t_parse, source, args));
            }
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
                let st = &x.p.names.states;
                if !st.is_empty() {
                    self.hl("/// `states`: of the handlers (nothing: `initial_states`).");
                    dp.push(format!("const std::optional<{}>& states = std::nullopt", st));
                    fp.push(format!("const std::optional<{}>& states", st));
                }
                self.hl(format!("Checkpoint {}({});", f_start, dp.join(", ")));
                self.line(format!("Checkpoint {}({}) {{", f_start, fp.join(", ")));
                if !st.is_empty() {
                    let init = if has_ext { "initial_states(arena, x)" } else { "initial_states(arena)" };
                    if self.init_fails() {
                        self.line(format!("    if (states) return ty_start(arena, {}, {}, {}, *states);", tables, state, ext_arg));
                        self.line(format!("    auto initial = {};", init));
                        self.line("    if (!initial) return Checkpoint(Rejected{initial.error(), {initial.error()}});");
                        self.line(format!("    return ty_start(arena, {}, {}, {}, *initial);", tables, state, ext_arg));
                    } else {
                        self.line(format!("    return ty_start(arena, {}, {}, {}, states ? *states : {});", tables, state, ext_arg, init));
                    }
                } else {
                    self.line(format!("    return ty_start(arena, {}, {}, {}{});", tables, state, ext_arg, if c.has_effects() { ", TyStates()" } else { "" }));
                }
                self.line("}");
                self.line("");
            }
            self.hl("");
        }
    }
}
