//! Java backend: generates one Java 21 source file, `<package>/<Class>.java`, holding one public final
//! class with the types (records, sealed interfaces, enums), the runtime, the tables (compressed
//! into strings, decoded when first used) and the public API (`parse<Start>`, `ParseOptions`,
//! `start<Start>`, `tokenize`, `toSexp`).

use super::layout::{self, LexLayout, Nums, ParseLayout, Sections};
use super::{camel_case, snake_case, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::{Grammar, Variants};
use crate::ir::code::FunId;
use std::collections::HashMap;
use std::fmt::Write as _;
use types::Cx;

mod body;
mod host;
pub mod style;
mod types;

pub use body::POLICY;
pub use host::problems as host_problems;

const RUNTIME: &str = include_str!("runtime.java");
const STRINGS: &str = include_str!("strings.java");

pub(super) const KEYWORDS: &[&str] = &[
    "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class", "const", "continue", "default", "do", "double",
    "else", "enum", "extends", "final", "finally", "float", "for", "goto", "if", "implements", "import", "instanceof", "int",
    "interface", "long", "native", "new", "package", "private", "protected", "public", "return", "short", "static", "strictfp",
    "super", "switch", "synchronized", "this", "throw", "throws", "transient", "try", "void", "volatile", "while", "true", "false",
    "null", "var", "yield", "record", "sealed", "permits", "when", "exports", "module", "open", "opens", "provides", "requires",
    "to", "transitive", "uses", "with",
];

/// Type names the generated class uses unqualified: java.lang, the imports and the runtime's public ones.
const RESERVED: &[&str] = &[
    "Object", "String", "Long", "Double", "Boolean", "Integer", "Math", "Character", "Override", "SuppressWarnings", "Deprecated",
    "RuntimeException", "IllegalStateException", "IllegalArgumentException", "NumberFormatException", "Exception", "Error",
    "Throwable", "StringBuilder", "System", "Class", "Void", "Record", "Enum", "Iterable", "Comparable", "Number", "Runnable",
    "Thread", "Short", "Byte", "Float", "CharSequence", "FunctionalInterface", "SafeVarargs", "Cloneable", "AutoCloseable",
    "ArrayDeque", "ArrayList", "Arrays", "Collections", "HashMap", "List", "Map", "Objects", "Optional", "Comparator", "Pos", "Loc", "Unit",
    "SyntaxError", "ParseError", "ActionError", "Level", "DiagnosticInfo", "Report", "ParseOptions", "Token", "StackElement", "LrItem",
    "Env", "Checkpoint", "InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted", "Rejected", "Externs",
];

/// The other types that the runtime declares, and the classes with the tables
fn runtime_types(c: &Checked) -> Vec<String> {
    let words: Vec<&str> = RUNTIME.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    words
        .windows(2)
        .filter(|w| matches!(w[0], "class" | "record" | "interface" | "enum") && w[1].starts_with("Ty"))
        .map(|w| w[1].to_string())
        .chain(["TySh".into(), "TyLex".into(), "TyHost".into()])
        .chain((0..c.lexer_by_config.len()).map(|i| format!("TyTab{}", i)))
        .collect()
}

/// Names of record components that would clash with the methods of every record or variant.
const FIELD_RESERVED: &[&str] = &[
    "hashCode", "equals", "toString", "getClass", "notify", "notifyAll", "wait", "clone", "finalize", "withLoc", "index",
];

/// Every construct can be represented in Java.
pub fn unsupported(_c: &Checked, _g: &Grammar) -> Vec<String> {
    vec![]
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let mut p = Program::new(c, g, &style::JavaStyle::new(c));
    let hosts = host::hosts(c);
    host::apply(&hosts, &mut p.names);
    let x = Cx { p: &p, class: class(c), hosts };
    let tables = layout::parse_layout(c, g, v);
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    let mut e = Emitter {
        x: &x,
        c,
        g,
        v,
        out: String::new(),
        // The state's most frequent reduction: the production after the last
        act: (tables.act.columns(g.terminals.len()), tables.act.codes(-(g.prods.len() as i64) - 2)),
        goto: (tables.goto.columns(g.nonterms.len()), tables.goto.codes(0)),
        tables,
        lex: (!c.lexers.is_empty()).then(|| layout::lex_layout(c, dialects.as_ref())),
        dialects,
    };
    e.emit_all();
    OutputFile { path: format!("{}/{}.java", package(c).replace('.', "/"), x.class), contents: e.out }
}

fn package(c: &Checked) -> String {
    c.output.package.clone().unwrap_or_else(|| package_name(&c.name))
}

fn class(c: &Checked) -> String {
    c.output.class.clone().unwrap_or_else(|| class_name(&c.name))
}

/// The package: the grammar name in lower case (`Calc` -> `calc`).
pub fn package_name(grammar: &str) -> String {
    let s: String = grammar.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    if s.is_empty() || s.chars().next().unwrap().is_ascii_digit() || KEYWORDS.contains(&s.as_str()) || s == "java" {
        format!("p{}", s)
    } else {
        s
    }
}

/// The class: the grammar name in CamelCase (`c_pp` -> `CPp`).
pub fn class_name(grammar: &str) -> String {
    let s = camel_case(&grammar.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>());
    let s = if s.is_empty() || s.chars().next().unwrap().is_ascii_digit() { format!("P{}", s) } else { s };
    if RESERVED.contains(&s.as_str()) || s == "SkippedText" || s == "SkippedList" {
        format!("{}Parser", s)
    } else {
        s
    }
}

fn lower_camel(s: &str) -> String {
    let c = camel_case(s);
    let mut it = c.chars();
    match it.next() {
        Some(f) if f.is_ascii_digit() => format!("f{}", c),
        Some(f) => f.to_ascii_lowercase().to_string() + it.as_str(),
        None => "f".into(),
    }
}

fn upper_snake(s: &str) -> String {
    snake_case(s).to_ascii_uppercase()
}

pub fn java_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            // Octal escapes: a \u escape would be translated before the string is lexed
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(o, "\\{:03o}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Text for a `//` comment: one line, and no `\u` (javac translates those everywhere).
fn comment(s: &str) -> String {
    s.replace('\\', "\\\\").replace(['\n', '\r'], " ")
}

fn java_float(f: f64) -> String {
    if f.is_nan() {
        return "Double.NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Double.POSITIVE_INFINITY".into() } else { "Double.NEGATIVE_INFINITY".into() };
    }
    let s = format!("{:?}", f);
    let s = if s.contains('.') || s.contains('e') { s } else { format!("{}.0", s) };
    if f.is_sign_negative() {
        format!("({})", s)
    } else {
        s
    }
}

// ---------------- Table encoding ----------------

/// Arrays and the strings they refer to, zlib-compressed, as Java string constants of a character per
/// byte (`TyReader` decodes it).
struct Blob {
    tables: Sections,
    strs: Vec<String>,
    index: HashMap<String, usize>,
}

impl Blob {
    fn new() -> Blob {
        Blob { tables: Sections::without_bytes(), strs: vec![], index: HashMap::new() }
    }

    fn str(&mut self, s: &str) -> usize {
        if let Some(&k) = self.index.get(s) {
            return k;
        }
        self.strs.push(s.to_string());
        self.index.insert(s.to_string(), self.strs.len() - 1);
        self.strs.len() - 1
    }

    fn nums(&mut self, xs: impl IntoIterator<Item = usize>) {
        self.tables.nums(&Nums::of(xs));
    }

    fn strs<'a>(&mut self, xs: impl IntoIterator<Item = &'a str>) {
        let xs: Vec<usize> = xs.into_iter().map(|x| self.str(x)).collect();
        self.nums(xs);
    }

    /// The Java expression of the encoded blob: `new String[] {"...", ...}`
    fn finish(self) -> String {
        let mut out = Vec::new();
        varint(&mut out, self.strs.len());
        for s in &self.strs {
            varint(&mut out, s.len());
            out.extend_from_slice(s.as_bytes());
        }
        out.extend_from_slice(self.tables.bytes());
        // A class file has at most 65535 bytes for a constant, and two for a zero or a byte above 127
        let chunks: Vec<String> = crate::backend::python::deflate::zlib(&out).chunks(32767).map(latin1).collect();
        format!("new String[] {{\n            {}}}", chunks.join(",\n            "))
    }
}

/// A string literal of the characters with these codes. (Octal escapes are the shortest, and keep the source ASCII.)
fn latin1(bytes: &[u8]) -> String {
    let mut out = String::from("\"");
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' | b'\\' => out.extend(['\\', b as char]),
            b' '..=b'~' => out.push(b as char),
            // A digit would continue a short escape
            _ if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) => out.push_str(&format!("\\{:03o}", b)),
            _ => out.push_str(&format!("\\{:o}", b)),
        }
    }
    out.push('"');
    out
}

/// 7 bits per byte, low first
fn varint(out: &mut Vec<u8>, mut v: usize) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

// ---------------- Whole file ----------------

struct Emitter<'a> {
    /// If a parser tries other configurations after a syntax error
    dialects: Option<crate::grammar::dialects::Dialects>,
    x: &'a Cx<'a>,
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    out: String,
    tables: ParseLayout,
    /// The cells of the action and goto tables: the columns and the codes
    act: (Nums, Vec<i64>),
    goto: (Nums, Vec<i64>),
    lex: Option<LexLayout>,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        let s = s.as_ref();
        if !s.is_empty() {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn emit_all(&mut self) {
        let c = self.c;
        let class = &self.x.class;
        self.out.push_str(&crate::emit::line_header(&c.name, "// "));
        self.out.push('\n');
        self.out.push_str(&format!("package {};\n\n", package(c)));
        for imp in ["ArrayDeque", "ArrayList", "Arrays", "Collections", "HashMap", "List", "Objects", "Optional"] {
            self.out.push_str(&format!("import java.util.{};\n", imp));
        }
        self.out.push('\n');
        self.out.push_str(&format!("/** The {} parser: its types, {}, and the runtime. */\n", comment(&c.name), "the parse functions"));
        self.out.push_str("@SuppressWarnings({\"unchecked\", \"rawtypes\"})\n");
        self.out.push_str(&format!("public final class {} {{\n", class));
        self.line(format!("private {}() {{}}", class));
        self.line("");
        // The runtime's names for the element types of the tables
        let mut types: Vec<(&str, &str)> = layout::number_types(&self.tables, self.lex.as_ref()).into_iter().map(|(name, bits)| (name, if bits <= 16 { "char[]" } else { "int[]" })).collect();
        for (col, code, cells) in [("TyActCol", "TyActCode", &self.act), ("TyGotoCol", "TyGotoCode", &self.goto)] {
            types.push((col, if cells.0.bits <= 16 { "char[]" } else { "int[]" }));
            types.push((code, if layout::signed_size(&cells.1) <= 2 { "short[]" } else { "int[]" }));
        }
        let states = &self.x.p.names.states;
        let mut runtime = super::runtime_for(RUNTIME, c, self.dialects.is_some())
            .replace("TyCx ", if c.has_effects() { "TyHost " } else { "Externs " })
            .replace("TyStates ", &format!("{} ", if states.is_empty() { "Unit" } else { states }));
        for (name, ty) in types {
            runtime = runtime.replace(&format!("{}[]", name), ty);
        }
        self.out.push_str(&runtime);
        self.locales();
        self.line("");
        if self.x.p.code.uses_strings() {
            self.out.push_str(STRINGS);
            self.line("");
        }
        self.token_kinds();
        self.tuple_types();
        self.types();
        self.hosted();
        self.externs();
        self.features();
        self.states();
        self.levels();
        self.functions();
        self.actions();
        self.convert();
        self.tables();
        self.sexp();
        self.api();
        self.out.push_str("}\n");
    }

    /// `LOCALES` and the messages
    fn locales(&mut self) {
        let c = self.c;
        if c.locales.is_empty() {
            return;
        }
        let names: Vec<String> = c.locales.iter().map(|l| java_str(&l.name)).collect();
        self.line("");
        self.line("/** The languages of {@code messageIn}. */");
        self.line(format!("public static final List<String> LOCALES = List.of({});", names.join(", ")));
        for (k, l) in c.locales.iter().enumerate() {
            self.line("");
            self.line("/** The messages of a language. (A class, so that they are made when they are needed) */");
            self.line(format!("static final class TyLocale{} {{", k));
            self.line("    static final java.util.HashMap<String, String> TABLE = new java.util.HashMap<>();");
            self.line("");
            self.line("    static {");
            for e in &l.entries {
                self.line(format!("        TABLE.put({}, {});", java_str(&e.key), java_str(&e.text)));
            }
            self.line("    }");
            self.line("}");
        }
        self.line("");
        self.line("static java.util.Map<String, String> tyLocale(String locale) {");
        self.line("    return switch (locale) {");
        for (k, name) in names.iter().enumerate() {
            self.line(format!("        case {} -> TyLocale{}.TABLE;", name, k));
        }
        self.line("        default -> java.util.Map.of();");
        self.line("    };");
        self.line("}");
    }

    fn token_kinds(&mut self) {
        self.line("// ---------------- Token kinds (Token.kind) ----------------");
        self.line("");
        for (i, name) in self.x.p.names.terminals.iter().enumerate() {
            let disp = comment(super::kind_name(self.g, self.c, i));
            self.line(format!("public static final int {} = {}; // {}", name, i, disp));
        }
        self.line("");
    }

    fn externs(&mut self) {
        let x = self.x;
        if x.p.code.externs.is_empty() {
            self.line("/** The grammar declares no extern functions. */");
            self.line("public interface Externs {}");
            self.line("");
            return;
        }
        self.line("/**");
        self.line(" * The extern functions declared in the grammar. Implementations may throw ActionError to report");
        self.line(" * an error at the rule being reduced (or at the token, for a token conversion).");
        self.line(" */");
        self.line("public interface Externs {");
        for (e, name) in x.p.code.externs.iter().zip(&x.p.names.externs) {
            let ps: Vec<String> = e.params.iter().enumerate().map(|(i, t)| format!("{} a{}", x.java(*t), i)).collect();
            self.line(format!("    {} {}({});", x.java(e.ret), name, ps.join(", ")));
        }
        self.line("}");
        self.line("");
    }

    /// `DIAGNOSTICS`, `diagnosticInfo` and `Levels`
    fn levels(&mut self) {
        let c = self.c;
        if c.diagnostic_type.is_none() {
            return;
        }
        let dn = self.x.diagnostic();
        self.line("/** The spec's `diagnostic` declarations, in order (a diagnostic's index is that of its constructor). */");
        let infos: Vec<String> =
            c.diagnostics.iter().map(|d| format!("new DiagnosticInfo({}, {})", java_str(d.code.as_deref().unwrap_or("")), java_str(&d.kebab()))).collect();
        self.line(format!("public static final List<DiagnosticInfo> DIAGNOSTICS = List.of({});", infos.join(", ")));
        self.line("");
        self.line("/** The declaration of a diagnostic: its code and name. */");
        self.line(format!("public static DiagnosticInfo diagnosticInfo({} d) {{ return DIAGNOSTICS.get(d.index()); }}", dn));
        self.line("");
        let st = &self.x.p.names.levels;
        let fields = &self.x.p.names.level_fields;
        self.line("/**");
        self.line(" * The level each diagnostic is reported at. Level.DEFAULT (the initial value) keeps the level the");
        self.line(" * check function reports it at; Level.NONE drops it.");
        self.line(" */");
        self.line(format!("public static final class {} {{", st));
        for (d, f) in c.diagnostics.iter().zip(fields) {
            self.line(format!("    /** `{}` */", comment(&d.kebab())));
            self.line(format!("    public Level {} = Level.DEFAULT;", f));
        }
        self.line("");
        self.line("    /** The level of the diagnostic with this index in DIAGNOSTICS. */");
        self.line("    public Level get(int index) {");
        self.line("        return switch (index) {");
        for (i, f) in fields.iter().enumerate() {
            self.line(format!("            case {} -> {};", i, f));
        }
        self.line("            default -> Level.DEFAULT;");
        self.line("        };");
        self.line("    }");
        self.line("");
        self.line("    /** Sets the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`); false if there is none. */");
        self.line("    public boolean set(String nameOrCode, Level level) {");
        self.line("        switch (nameOrCode) {");
        for (d, f) in c.diagnostics.iter().zip(fields) {
            let mut pats = vec![java_str(&d.kebab())];
            pats.extend(d.code.iter().map(|x| java_str(x)));
            self.line(format!("            case {} -> {} = level;", pats.join(", "), f));
        }
        self.line("            default -> {");
        self.line("                return false;");
        self.line("            }");
        self.line("        }");
        self.line("        return true;");
        self.line("    }");
        self.line("}");
        self.line("");
        self.line(format!("static java.util.function.Function<{}, Level> tyLevelOf({} l) {{", dn, st));
        self.line("    return l == null ? null : d -> l.get(d.index());");
        self.line("}");
        self.line("");
    }

    /// `Features`, the settings of the spec's `feature` declarations
    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        let names = &self.x.p.names;
        for (f, crate::emit::names::FeatureNames { ty: t, values: vs, .. }) in c.features.iter().zip(&names.feature) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("/** The value of feature `{}`, ordered as declared. */", comment(&f.name)));
            self.line(format!("public enum {} {{ {} }}", t, vs.join(", ")));
            self.line("");
        }
        let st = &names.features;
        let comps: Vec<(&str, &str)> =
            c.features.iter().zip(&names.feature).map(|(f, n)| (if f.is_bool() { "boolean" } else { n.ty.as_str() }, n.field.as_str())).collect();
        let defaults: Vec<String> =
            c.features.iter().zip(&names.feature).map(|(f, n)| if f.is_bool() { "false".to_string() } else { format!("{}.{}", n.ty, n.values[0]) }).collect();
        self.line("/** Selects the grammar the parser accepts: the spec's `feature` declarations. */");
        self.line(format!("public record {}({}) {{", st, comps.iter().map(|(t, f)| format!("{} {}", t, f)).collect::<Vec<_>>().join(", ")));
        self.line("    /** The defaults: booleans off, the first value of the others. */");
        self.line(format!("    public {}() {{ this({}); }}", st, defaults.join(", ")));
        for (i, (t, f)) in comps.iter().enumerate() {
            let args: Vec<&str> = comps.iter().enumerate().map(|(j, (_, g))| if i == j { "value" } else { *g }).collect();
            let w = format!("with{}{}", f[..1].to_ascii_uppercase(), &f[1..]);
            self.line("");
            self.line(format!("    public {} {}({} value) {{ return new {}({}); }}", st, w, t, st, args.join(", ")));
        }
        // By the spec's names, as `polypact run -F std=c17` takes them
        self.line("");
        self.line("    /** These features with one set by the names in the spec: with(\"std\", \"c17\"), with(\"gnu\", \"true\"). */");
        self.line(format!("    public {} with(String feature, String value) {{", st));
        self.line("        return switch (feature) {");
        for ((f, (t, fl)), n) in c.features.iter().zip(&comps).zip(&names.feature) {
            let w = format!("with{}{}", fl[..1].to_ascii_uppercase(), &fl[1..]);
            if f.is_bool() {
                self.line(format!("            case {} -> {}(switch (value) {{", java_str(&f.name), w));
                self.line("                case \"true\" -> true;");
                self.line("                case \"false\" -> false;");
            } else {
                self.line(format!("            case {} -> {}(switch (value) {{", java_str(&f.name), w));
                for (pv, jv) in f.values.iter().zip(&n.values) {
                    self.line(format!("                case {} -> {}.{};", java_str(pv), t, jv));
                }
            }
            self.line(format!("                default -> throw new IllegalArgumentException(\"no value \" + value + \" for feature {}\");", comment(&f.name).replace('"', "")));
            self.line("            });");
        }
        self.line("            default -> throw new IllegalArgumentException(\"no feature \" + feature);");
        self.line("        };");
        self.line("    }");
        self.line("}");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        self.line(format!("static int tyConfig({} f) {{", st));
        self.line("    int i = 0;");
        for ((f, s), (_, fl)) in c.features.iter().zip(&strides).zip(&comps) {
            if f.is_bool() {
                self.line(format!("    if (f.{}()) {{", fl));
                self.line(format!("        i += {};", s));
                self.line("    }");
            } else {
                self.line(format!("    i += f.{}().ordinal() * {};", fl, s));
            }
        }
        self.line("    return i;");
        self.line("}");
        self.line("");
    }

    /// `States`, and `TyHost`: what the actions get, the externs and the current states
    fn states(&mut self) {
        if !self.c.has_effects() {
            return;
        }
        let x = self.x;
        let (code, names) = (&x.p.code, &x.p.names);
        let handlers: Vec<(String, &String, &crate::ir::code::Handler)> = code.handlers.iter().zip(&names.state).map(|(h, f)| (x.java(h.state), f, h)).collect();
        let st = &names.states;
        let ext = if self.c.externs.is_empty() { ("", "") } else { ("Externs x", "x") };
        let all = |f: &dyn Fn(&str, &str) -> String| handlers.iter().map(|(t, n, _)| f(t, n)).collect::<Vec<_>>().join(", ");
        if !handlers.is_empty() {
            self.line("/**");
            self.line(" * The states of the handlers.");
            self.line(" *");
            for (_, n, h) in &handlers {
                self.line(format!(" * @param {} the state of handler `{}`", n, comment(&h.name)));
            }
            self.line(" */");
            self.line(format!("public record {}({}) {{", st, all(&|t, n| format!("{} {}", t, n))));
            self.line(format!("    /** The initial states of the spec.{} */", if self.init_fails() { " Throws ParseError if one of them raises an error." } else { "" }));
            self.line(format!("    public {}({}) {{ this(tyStates({})); }}", st, ext.0, ext.1));
            self.line("");
            self.line(format!("    private {}({} s) {{ this({}); }}", st, st, all(&|_, n| format!("s.{}()", n))));
            for (i, (t, n, _)) in handlers.iter().enumerate() {
                let args: Vec<&str> = handlers.iter().enumerate().map(|(j, (_, m, _))| if i == j { "value" } else { m.as_str() }).collect();
                self.line("");
                self.line(format!("    public {} with{}{}({} value) {{ return new {}({}); }}", st, n[..1].to_ascii_uppercase(), &n[1..], t, st, args.join(", ")));
            }
            self.line("}");
            self.line("");
            self.line(format!("static {} tyStates({}) {{", st, ext.0));
            let inits: Vec<String> = handlers.iter().map(|(_, _, h)| body::call(x, h.init, "x", &[], "NO_LOC")).collect();
            let new = format!("return new {}({});", st, inits.join(", "));
            if self.init_fails() {
                self.line("    SyntaxError info;");
                self.line("    try {");
                self.line(format!("        {}", new));
                self.line("    } catch (TyActionFailure e) {");
                self.line("        info = tyError(e.loc, e.getMessage(), List.of(), \"\");");
                self.line("    } catch (ActionError e) {");
                self.line("        info = tyError(NO_LOC, tyText(e.getMessage()), List.of(), \"\");");
                self.line("    }");
                self.line("    throw new ParseError(List.of(info), List.of(), false, null);");
            } else {
                self.line(format!("    {}", new));
            }
            self.line("}");
            self.line("");
        }
        let st = if handlers.is_empty() { "Unit" } else { st };
        self.line("/** What actions and guards get: the externs, and the current states of the handlers, which operations change. */");
        self.line("static final class TyHost {");
        self.line("    final Externs x;");
        for (t, n, _) in &handlers {
            self.line(format!("    {} s_{};", t, n));
        }
        self.line("");
        self.line(format!("    TyHost(Externs x, {} states) {{", st));
        self.line("        this.x = x;");
        for (_, n, _) in &handlers {
            self.line(format!("        s_{} = states.{}();", n, n));
        }
        self.line("    }");
        self.line("");
        let value = if handlers.is_empty() { "Unit.UNIT".into() } else { format!("new {}({})", st, all(&|_, n| format!("s_{}", n))) };
        self.line(format!("    {} states() {{ return {}; }}", st, value));
        self.line("}");
        self.line("");
    }

    /// Whether an initial state can raise an error
    fn init_fails(&self) -> bool {
        let code = &self.x.p.code;
        code.handlers.iter().any(|h| code.fun(h.init).flags.fails.holds(crate::ir::code::IntModel::Wrap64))
    }

    /// The `TyHost` of a parse that starts with the states `given`, or the initial ones if that is null
    fn host(&self, given: &str, xarg: &str) -> String {
        let args = if self.c.externs.is_empty() { "" } else { "x" };
        let states = if self.x.p.names.states.is_empty() { "Unit.UNIT".into() } else { format!("{} != null ? {} : tyStates({})", given, given, args) };
        format!("new TyHost({}, {})", xarg, states)
    }

    fn functions(&mut self) {
        if !self.c.funs.is_empty() {
            self.line("// ---------------- Functions ----------------");
            self.line("");
        }
        body::functions(self.x).iter().for_each(|l| self.line(l));
    }

    fn actions(&mut self) {
        self.line("// ---------------- Actions ----------------");
        self.line("");
        let mut methods = vec![];
        let cases = body::actions(self.x, &mut methods);
        methods.iter().for_each(|l| self.line(l));
        if self.c.has_effects() {
            body::guards(self.x).iter().for_each(|l| self.line(l));
        }
        let (host, h) = body::host_param(self.x);
        // The dispatch, in methods of at most 512 cases (a method's code is limited to 64 KiB)
        let chunks: Vec<&[String]> = cases.chunks(512).collect();
        self.line("/** Runs the action of production p on the values v[b..] at locations l[b..]. */");
        self.line(format!("static Object tyAction(int p, Object[] v_, Loc[] l_, int b_, Loc loc_, {}) {{", host));
        if chunks.len() == 1 {
            self.line(format!("    return tyAction0(p, v_, l_, b_, loc_, {});", h));
        } else {
            self.line("    return switch (p >> 9) {");
            for k in 0..chunks.len() {
                self.line(format!("        case {} -> tyAction{}(p, v_, l_, b_, loc_, {});", k, k, h));
            }
            self.line("        default -> throw new IllegalStateException(\"no production \" + p);");
            self.line("    };");
        }
        self.line("}");
        self.line("");
        for (k, ch) in chunks.iter().enumerate() {
            self.line(format!("private static Object tyAction{}(int p, Object[] v_, Loc[] l_, int b_, Loc loc_, {}) {{", k, host));
            self.line("    return switch (p) {");
            for (i, body) in ch.iter().enumerate() {
                self.line(format!("        case {} -> {};", k * 512 + i, body));
            }
            self.line("        default -> throw new IllegalStateException(\"no production \" + p);");
            self.line("    };");
            self.line("}");
            self.line("");
        }
    }

    /// `tyConvertToken`: the value of a token from its text (null: the token has no value)
    fn convert(&mut self) {
        self.line("static Object tyConvertToken(int kind, String s, Loc l, Externs x) {");
        self.line("    return switch (kind) {");
        for (code, k, convert) in layout::conversions(self.c) {
            let tok = &self.c.tokens[k];
            let body = match Some(convert) {
                None => continue,
                Some(Convert::Identity) => "s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "tyIntOfString(s, l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "tyFloatOfString(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(k)) => body::call(self.x, self.x.p.code.tokens[k], "x", &["s".into()], "l"),
                Some(Convert::Extern(i)) => format!("x.{}(s)", self.x.p.names.externs[i]),
            };
            self.line(format!("        case {} -> {}; // {}", code, body, comment(&tok.display())));
        }
        self.line("        default -> null;");
        self.line("    };");
        self.line("}");
        self.line("");
    }

    fn tables(&mut self) {
        let c = self.c;
        let g = self.g;
        self.line("// ---------------- Tables (decoded when first used) ----------------");
        self.line("");
        let l = &self.tables;
        let mut b = Blob::new();
        b.nums(g.prods.iter().map(|p| p.lhs));
        b.nums(g.prods.iter().map(|p| p.rhs.len()));
        let (pool, nesting) = self.x.p.nesting_pool();
        b.nums(nesting.iter().map(|k| k.map_or(0, |k| k + 1)));
        b.nums(pool);
        b.nums(g.prods.iter().map(|p| p.prefer as usize));
        b.strs((0..g.terminals.len()).map(|i| if i == 0 { "end of input" } else { g.terminals[i].shown() }));
        b.strs(crate::backend::nonterm_names(c, g).iter().map(|x| x.as_str()));
        b.strs(g.prods.iter().map(|p| g.nonterms[p.lhs].name.as_str()));
        b.strs(g.prods.iter().flat_map(|p| &p.rhs).map(|&x| g.sym_name(x)));
        for (cols, codes) in [&self.act, &self.goto] {
            b.tables.nums(cols);
            b.tables.signed(codes.iter().copied());
        }
        let mut tables = std::mem::take(&mut b.tables);
        l.record_sections(&mut tables, |x| b.str(x));
        b.tables = tables;
        let r = crate::backend::repair_tables(c, g);
        b.tables.signed(r.terms);
        b.nums(r.nts.into_iter().flat_map(|(n, p)| [n, p]));
        b.nums([r.keep as usize, r.recovers as usize]);
        b.tables.signed(r.brackets);
        if c.has_effects() {
            let k = &self.tables.classify;
            b.nums(k.bases.iter().copied());
            b.tables.nums(&k.steps);
            b.nums(k.hidden.iter().flat_map(|&(h, t)| [h, t]));
        }
        self.line("private static final class TySh {");
        self.line(format!("    static final TyShared S = new TyShared(new TyReader({}));", b.finish()));
        self.line("}");
        self.line("");
        for (i, (_, t)) in self.v.tables.iter().enumerate() {
            let st = &self.tables.configs[i];
            let mut b = Blob::new();
            for x in [&st.act_base, &st.act_default, &st.goto_base, &st.kernel, &st.error] {
                b.tables.nums(x);
            }
            if c.has_effects() {
                b.tables.nums(&self.tables.classify.rows[i]);
            }
            let reducing = st.reducing;
            let extra = crate::backend::glr_extra(c, t);
            b.tables.signed(extra.into_iter().flat_map(|((s, k), codes)| [s as i64, k as i64, codes.len() as i64].into_iter().chain(codes)));
            self.line(format!("private static final class TyTab{} {{", i));
            self.line(format!("    static final TyParseTables T = new TyParseTables(TySh.S, {}, new TyReader({}));", reducing, b.finish()));
            self.line("}");
            self.line("");
        }
        let multi = !c.features.is_empty();
        if multi {
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("private static final int[] TY_BY_CONFIG = {{{}}};", by.join(", ")));
            self.line("");
            self.line(format!("static TyParseTables tyTablesFor({} f) {{", self.x.p.names.features));
            if self.dialects.is_some() {
                self.line("    return tyConfigTables(tyConfig(f));");
                self.line("}");
                self.line("");
                self.line("static TyParseTables tyConfigTables(int config) {");
                self.line("    return switch (TY_BY_CONFIG[config]) {");
            } else {
                self.line("    return switch (TY_BY_CONFIG[tyConfig(f)]) {");
            }
            for i in 0..self.v.tables.len() {
                self.line(format!("        case {} -> TyTab{}.T;", i, i));
            }
            self.line("        default -> throw new IllegalStateException();");
            self.line("    };");
            self.line("}");
            self.line("");
        }
        if let Some(l) = &self.lex {
            let mut b = Blob::new();
            l.sections(&mut b.tables);
            b.nums(l.starts.iter().copied());
            let load = format!("TyLexTables.load(new TyReader({}))", b.finish());
            let mut modes = Vec::new();
            if !c.kept.is_empty() {
                modes.push(self.g.terminals.len().to_string());
            }
            if c.uses_contexts() {
                let nums = |x: &[usize]| format!("{{{}}}", x.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", "));
                let special: Vec<String> = l.special.iter().map(|s| nums(&[s.kind, s.convert, s.step])).collect();
                let starts: Vec<String> = l.context_starts.iter().map(|x| nums(x)).collect();
                let names: Vec<String> = l.context_names.iter().map(|n| java_str(n)).collect();
                modes.push(format!("{}, new int[][] {{{}}}, new int[][] {{{}}}, new String[] {{{}}}", l.special_from, special.join(", "), starts.join(", "), names.join(", ")));
            }
            let load = if modes.is_empty() { load } else { format!("TyLexTables.with({}, {})", load, modes.join(", ")) };
            self.line("private static final class TyLex {");
            self.line(format!("    static final TyLexTables[] T = {};", load));
            self.line("}");
            self.line("");
        }
        if c.tokens_vary {
            let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("private static final int[] TY_LEX_BY_CONFIG = {{{}}};", by.join(", ")));
            self.line("");
            self.line(format!("static TyLexTables tyLexerFor({} f) {{", self.x.p.names.features));
            self.line("    return TyLex.T[TY_LEX_BY_CONFIG[tyConfig(f)]];");
            self.line("}");
            self.line("");
        }
        if let Some(d) = &self.dialects {
            let mut b = Blob::new();
            b.strs(d.conditions.iter().map(|w| w.what.as_str()));
            b.strs(d.conditions.iter().map(|w| w.text.as_str()));
            for nums in layout::dialect_nums(d, self.lex.as_ref().unwrap()) {
                b.tables.nums(&nums);
            }
            let lexer = if c.tokens_vary { "k -> TyLex.T[TY_LEX_BY_CONFIG[k]]" } else { "k -> TyLex.T[0]" };
            self.line("private static final class TyDia {");
            self.line(format!("    static final TyDialects T = new TyDialects(k -> tyConfigTables(k), {}, new TyReader({}));", lexer, b.finish()));
            self.line("}");
            self.line("");
        }
    }

    /// `ParseOptions`: what a parse can be told, with the features and levels if the spec has some
    fn parse_options(&mut self, features: bool, levels: bool) {
        let names = &self.x.p.names;
        // The type, the name and the default of each, and what it is for
        let mut fields = vec![(
            "int",
            "maxErrors",
            "0".to_string(),
            "Stop at this many syntax errors (0: the default, 100). With 1, nothing is done to go on after an error.",
        )];
        fields.push((
            "int",
            "maxDepth",
            "0".into(),
            "How deep values may be nested (0: the default, 1000). Input that is nested deeper is an error, since code that follows a value may take stack for each level.",
        ));
        if features {
            fields.push((&names.features, "features", format!("new {}()", names.features), "Which grammar the parser accepts."));
        }
        if levels {
            fields.push((&names.levels, "levels", "null".into(), "The level each diagnostic is reported at (null: that of the check)."));
        }
        if self.c.glr {
            fields.push((
                "int",
                "glrLimit",
                "0".into(),
                "How much work the parse may take, if the input is ambiguous: this many reductions for each token read, and for 1000 more (0: the default, 200). An input that takes more is an error.",
            ));
        }
        if !names.states.is_empty() {
            fields.push((&names.states, "states", "null".into(), "The states of the handlers at the start (null: the initial ones of the spec)."));
        }
        if self.dialects.is_some() {
            fields.push((
                "Level",
                "lenient",
                "Level.DEFAULT".into(),
                "If the text is of another dialect, parse it as that, and report at this level what is not of the one that the features choose. By default these are syntax errors.",
            ));
        }
        fields.push((
            "List<Report>",
            "reports",
            "null".into(),
            "A list to which the reports of the {@code #[check]} function are added, also those of a parse that succeeds (null: none).",
        ));
        if !self.c.kept.is_empty() {
            fields.push((
                "SkippedList",
                "skipped",
                "null".into(),
                "It gets what the skips with names matched, such as comments, if the parser reads a text (null: nothing does).",
            ));
        }
        self.line("/**");
        self.line(" * How to parse: {@code new ParseOptions().maxErrors(1)}. It is immutable: each method gives a copy with");
        self.line(" * one option set.");
        self.line(" */");
        self.line("public static final class ParseOptions {");
        for (t, f, ..) in &fields {
            self.line(format!("    final {} {};", t, f));
        }
        self.line("");
        self.line("    /** The defaults. */");
        self.line("    public ParseOptions() {");
        self.line(format!("        this({});", fields.iter().map(|f| f.2.as_str()).collect::<Vec<_>>().join(", ")));
        self.line("    }");
        self.line("");
        let params: Vec<String> = fields.iter().map(|(t, f, ..)| format!("{} {}", t, f)).collect();
        self.line(format!("    private ParseOptions({}) {{", params.join(", ")));
        for (_, f, ..) in &fields {
            self.line(format!("        this.{} = {};", f, f));
        }
        self.line("    }");
        let args = fields.iter().map(|f| f.1).collect::<Vec<_>>().join(", ");
        for (t, f, _, doc) in &fields {
            self.line("");
            self.line(format!("    /** {} */", doc));
            self.line(format!("    public ParseOptions {}({} {}) {{", f, t, f));
            self.line(format!("        return new ParseOptions({});", args));
            self.line("    }");
        }
        self.line("}");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        self.line("// ---------------- Parse functions ----------------");
        self.line("");
        let has_ext = !c.externs.is_empty();
        let xarg = if has_ext { "x" } else { "null" };
        let multi = !c.features.is_empty();
        let lex = if c.tokens_vary { "tyLexerFor(features)" } else { "TyLex.T[0]" };
        let tables = if multi { "tyTablesFor(features)" } else { "TyTab0.T" };
        let feats = &self.x.p.names.features;
        let levels = &self.x.p.names.levels;
        // Parameters: the externs, the features, the levels (each only if the spec has them)
        let x_param = if has_ext { ", Externs x" } else { "" };
        let f_param = if multi { format!(", {} features", feats) } else { String::new() };
        let f_default = if multi { format!(", new {}()", feats) } else { String::new() };
        let l_param = if levels.is_empty() { String::new() } else { format!(", {} levels", levels) };
        let xp = if has_ext { ", x" } else { "" };
        self.parse_options(multi, !levels.is_empty());
        let fx = c.has_effects();
        let states = &self.x.p.names.states;
        let s_param = if states.is_empty() { String::new() } else { format!(", {} states", states) };
        if !c.lexers.is_empty() {
            let tf_param = if c.tokens_vary { f_param.clone() } else { String::new() };
            let skipped = if c.kept.is_empty() { "" } else { ", null" };
            self.line("/** Splits the input into tokens. The last token is EOF; lexical errors become ERROR tokens. */");
            self.line(format!("public static List<Token> tokenize(String text{}{}) {{", x_param, tf_param));
            self.line(format!("    return tyLex({}, text, {}{});", lex, xarg, skipped));
            self.line("}");
            self.line("");
            if !c.kept.is_empty() {
                self.line("/** tokenize; skipped gets what the skips with names matched. */");
                self.line(format!("public static List<Token> tokenize(String text{}{}, SkippedList skipped) {{", x_param, tf_param));
                self.line(format!("    return tyLex({}, text, {}, skipped);", lex, xarg));
                self.line("}");
                self.line("");
            }
            if c.tokens_vary {
                self.line("/** tokenize with the default features. */");
                self.line(format!("public static List<Token> tokenize(String text{}) {{", x_param));
                self.line(format!("    return tokenize(text{}{});", xp, f_default));
                self.line("}");
                self.line("");
            }
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ty = self.x.p.rules[rule];
            let (ret, retb) = (self.x.java(ty), self.x.arg(ty));
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.x.p.names.starts[k].base;
            let run_check = |f: usize, v: &str, levels_: &str| {
                let level_of = if levels.is_empty() { "null".to_string() } else { format!("tyLevelOf({})", levels_) };
                format!("tyRunCheck({}, r_ -> {})", level_of, body::call(self.x, FunId(f as u32), xarg, &[v.to_string()], "NO_LOC"))
            };
            let mut inputs = vec![("Tokens", "List<Token> tokens", "tokens")];
            if !c.lexers.is_empty() {
                inputs.insert(0, ("", "String text", "text"));
            }
            for (suffix, param, arg) in inputs {
                let (what, tokens) = if suffix.is_empty() {
                    let lex = if c.tokens_vary { "tyLexerFor(options.features)" } else { "TyLex.T[0]" };
                    ("the whole input", format!("tyLex({}, text, {}{})", lex, xarg, if c.kept.is_empty() { "" } else { ", options.skipped" }))
                } else {
                    ("a token sequence produced by an external lexer, which may leave out EOF (kind 0) at the end,", arg.to_string())
                };
                self.line(format!("/** Parses {} as `{}`. Throws ParseError if it has errors. */", what, comment(&r.name)));
                self.line(format!("public static {} parse{}{}({}{}) {{", ret, base, suffix, param, x_param));
                self.line(format!("    return parse{}{}({}{}, new ParseOptions());", base, suffix, arg, xp));
                self.line("}");
                self.line("");
                self.line(format!("/** parse{}{} with options. */", base, suffix));
                self.line(format!("public static {} parse{}{}({}{}, ParseOptions options) {{", ret, base, suffix, param, x_param));
                let tables = if multi { "tyTablesFor(options.features)" } else { "TyTab0.T" };
                let (run, max) = if c.glr { ("tyGlrRun", "maxErrors, options.glrLimit") } else { ("tyRun", "maxErrors") };
                let check = match r.check {
                    Some(f) => format!("v -> {}", run_check(f, &format!("({}) v", retb), "options.levels")),
                    None => "null".into(),
                };
                let host = if fx { self.host("options.states", xarg) } else { xarg.into() };
                if self.dialects.is_none() || !suffix.is_empty() {
                    self.line(format!("    TyParsed r = {}({}, {}, {}, options.{}, options.maxDepth, {});", run, tables, state, tokens, max, host));
                    self.line(format!("    return ({}) tyResult(r, {}, {}options.reports);", ret, check, if self.dialects.is_some() { "List.of(), " } else { "" }));
                } else {
                    let skipped = if c.kept.is_empty() { "" } else { ", options.skipped" };
                    self.line("    ArrayList<Report> first = new ArrayList<>();");
                    self.line("    TyDialects d = TyDia.T;");
                    self.line("    TyParsed r = tyRunDialects(");
                    self.line(format!("        k -> {}(d.table.apply(k), {}, tyLex(d.lexer.apply(k), text, {}{}), options.{}, options.maxDepth, {}),", run, state, xarg, skipped, max, host));
                    self.line(format!("        d, tyConfig(options.features), {}, text, options.maxErrors, new int[] {{{}, options.maxDepth}}, {}{}, options.lenient, first);", state, if c.glr { "options.glrLimit" } else { "0" }, if fx { "() -> " } else { "" }, host));
                    self.line(format!("    return ({}) tyResult(r, {}, first, options.reports);", ret, check));
                }
                self.line("}");
                self.line("");
            }
            if let Some(f) = r.check {
                self.line(format!("/** What `#[check]` reports on a value of `{}`, in order; an error raised in the check (`fail`) is the last report. */", comment(&r.name)));
                self.line(format!("public static List<Report> check{}({} value{}{}) {{", base, ret, x_param, l_param));
                self.line(format!("    return {};", run_check(f, "value", "levels")));
                self.line("}");
                self.line("");
                if !levels.is_empty() {
                    self.line(format!("/** check{} with the levels the check gives. */", base));
                    self.line(format!("public static List<Report> check{}({} value{}) {{", base, ret, x_param));
                    self.line(format!("    return check{}(value{}, null);", base, xp));
                    self.line("}");
                    self.line("");
                }
            }
            if !c.glr {
                self.line(format!("/** The entry point of the checkpoint API for `{}`. */", comment(&r.name)));
                // An initial state may raise an error
                let cp = if self.init_fails() { "Checkpoint" } else { "InputNeeded" };
                self.line(format!("public static {} start{}({}) {{", cp, base, format!("{}{}{}", x_param, f_param, s_param).trim_start_matches(", ")));
                let start = format!("return tyStart({}, {}, {});", tables, state, if fx { self.host("states", xarg) } else { xarg.into() });
                if self.init_fails() {
                    self.line("    try {");
                    self.line(format!("        {}", start));
                    self.line("    } catch (ParseError e) {");
                    self.line("        return new Rejected(e.errors().get(0), e.errors());");
                    self.line("    }");
                } else {
                    self.line(format!("    {}", start));
                }
                self.line("}");
                self.line("");
                if multi || !states.is_empty() {
                    let what = [multi.then_some("default features"), (!states.is_empty()).then_some("initial states of the spec")];
                    self.line(format!("/** start{} with the {}. */", base, what.into_iter().flatten().collect::<Vec<_>>().join(" and the ")));
                    self.line(format!("public static {} start{}({}) {{", cp, base, x_param.trim_start_matches(", ")));
                    self.line(format!("    return start{}({});", base, format!("{}{}{}", xp, f_default, if states.is_empty() { "" } else { ", null" }).trim_start_matches(", ")));
                    self.line("}");
                    self.line("");
                }
            }
        }
    }
}
