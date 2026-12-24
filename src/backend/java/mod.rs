//! Java backend: generates one Java 21 source file, `<package>/<Class>.java`, holding one public final
//! class with the types (records, sealed interfaces, enums), the runtime, the tables (compressed
//! into strings, decoded when first used) and the public API (`parse<Start>`, `tryParse<Start>`,
//! `start<Start>`, `tokenize`, `toSexp`).
//!
//! Adding a built-in function or an operator: `FnGen::builtin` maps each `Builtin` to a Java
//! expression (runtime helpers go in `runtime.java`, named `ty...`), `FnGen::binary` each `BinOp`,
//! and `FnGen::expr` (`TExprKind::Unary`) each `UnOp`.

use super::layout::{self, LexLayout, Nums, ParseLayout, Sections};
use super::{camel_case, snake_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::{assign_arms, tail_arms, Arm, Body, Tail};
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert};
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

pub mod style;

const RUNTIME: &str = include_str!("runtime.java");

const KEYWORDS: &[&str] = &[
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
    "SyntaxError", "ParseError", "ActionError", "Level", "DiagnosticInfo", "Report", "ParseResult", "Token", "Element", "Item",
    "Env", "Checkpoint", "InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted", "Rejected", "Externs",
];

/// The other types that the runtime declares, and the classes with the tables
fn runtime_types(c: &Checked) -> Vec<String> {
    let words: Vec<&str> = RUNTIME.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    words
        .windows(2)
        .filter(|w| matches!(w[0], "class" | "record" | "interface" | "enum") && w[1].starts_with("Ty"))
        .map(|w| w[1].to_string())
        .chain(["TySh".into(), "TyLex".into()])
        .chain((0..c.lexer_by_config.len()).map(|i| format!("TyTab{}", i)))
        .collect()
}

/// Names of record components that would clash with the methods of every record or variant.
const FIELD_RESERVED: &[&str] = &[
    "hashCode", "equals", "toString", "getClass", "notify", "notifyAll", "wait", "clone", "finalize", "withLoc", "index",
];

/// Every construct can be represented in Java.
pub fn unsupported(c: &Checked, _g: &Grammar) -> Vec<String> {
    super::effects_unsupported(c, "Java")
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let names = Names::new(c, g);
    let tables = layout::parse_layout(c, g, v);
    let mut e = Emitter {
        c,
        g,
        v,
        n: &names,
        out: String::new(),
        tuples: BTreeSet::new(),
        // The state's most frequent reduction: the production after the last
        act: (tables.act.columns(g.terminals.len()), tables.act.codes(-(g.prods.len() as i64) - 2)),
        goto: (tables.goto.columns(g.nonterms.len()), tables.goto.codes(0)),
        tables,
        lex: (!c.lexers.is_empty()).then(|| layout::lex_layout(c)),
    };
    e.emit_all();
    OutputFile { path: format!("{}/{}.java", package_name(&c.name), names.class), contents: e.out }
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
    if RESERVED.contains(&s.as_str()) {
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

// ---------------- Names ----------------

struct Names {
    class: String,
    /// TypeId -> Java type name
    ty: Vec<String>,
    /// (TypeId, constructor) -> record name nested in the sealed interface, or enum constant
    ctor: HashMap<(TypeId, usize), String>,
    term: Vec<String>,
    syntax_error: TypeId,
    kinds: Vec<Kind>,
    /// `Features` (empty without features); for each feature its component, enum type and constants
    features: String,
    feature_fields: Vec<String>,
    feature_enum: Vec<(String, Vec<String>)>,
    /// `Levels`, when the spec declares diagnostics
    levels: String,
    /// The diagnostic type's name (`Diagnostic`, or a placeholder interface without diagnostics)
    diagnostic: String,
    externs: Vec<String>,
    /// From `crate::emit`: the names of externs, features, levels and start rules
    public: crate::emit::Names,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Enum,
    Variant,
    Record,
    SyntaxError,
    Pending,
}

fn claim_in(taken: &mut HashSet<String>, base: String) -> String {
    let mut cand = base;
    while taken.contains(&cand) {
        cand.push('_');
    }
    taken.insert(cand.clone());
    cand
}

impl Names {
    fn new(c: &Checked, g: &Grammar) -> Names {
        let class = class_name(&c.name);
        let mut taken: HashSet<String> = RESERVED.iter().chain(KEYWORDS).map(|s| s.to_string()).chain(runtime_types(c)).collect();
        taken.insert(class.clone());
        for n in 1..=24 {
            taken.insert(format!("Tuple{}", n));
        }
        let mut diagnostic = String::new();
        if c.diagnostic_type.is_none() {
            diagnostic = "Diagnostic".into();
            taken.insert(diagnostic.clone());
        }
        let mut ty = Vec::new();
        let mut kinds = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if TypeId(i as u32) == c.syntax_error_type {
                ty.push("SyntaxError".to_string());
                kinds.push(Kind::SyntaxError);
                continue;
            }
            kinds.push(match &d.kind {
                TypeKind::Variant(_) if d.is_enum() => Kind::Enum,
                TypeKind::Variant(_) => Kind::Variant,
                TypeKind::Record(_) => Kind::Record,
                TypeKind::Pending => Kind::Pending,
            });
            ty.push(claim_in(&mut taken, camel_case(&d.name)));
        }
        if let Some(dt) = c.diagnostic_type {
            diagnostic = ty[dt.0 as usize].clone();
        }
        let mut ctor = HashMap::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if let TypeKind::Variant(cs) = &d.kind {
                // Records nested in the interface: unique among themselves, and not the names the
                // interface's body uses unqualified
                let mut local: HashSet<String> = RESERVED.iter().chain(KEYWORDS).map(|s| s.to_string()).chain(runtime_types(c)).collect();
                local.insert(class.clone());
                local.insert(ty[i].clone());
                for (k, ct) in cs.iter().enumerate() {
                    let base = if d.is_enum() { upper_snake(&ct.name) } else { ct.name.clone() };
                    ctor.insert((TypeId(i as u32), k), claim_in(&mut local, base));
                }
            }
        }
        let (mut features, mut feature_fields, mut feature_enum) = (String::new(), Vec::new(), Vec::new());
        if !c.features.is_empty() {
            features = claim_in(&mut taken, "Features".into());
            let mut fl: HashSet<String> = KEYWORDS.iter().chain(FIELD_RESERVED).map(|s| s.to_string()).collect();
            for f in &c.features {
                feature_fields.push(claim_in(&mut fl, lower_camel(&f.name)));
                if f.is_bool() {
                    feature_enum.push((String::new(), vec![]));
                    continue;
                }
                let t = claim_in(&mut taken, camel_case(&f.name));
                let mut vl = HashSet::new();
                let vs = f.values.iter().map(|v| claim_in(&mut vl, upper_snake(v))).collect();
                feature_enum.push((t, vs));
            }
        }
        let levels = if c.diagnostics.is_empty() { String::new() } else { claim_in(&mut taken, "Levels".into()) };
        let term = terminal_idents(g, c).into_iter().map(|t| format!("TOK_{}", t)).collect();
        let mut xl: HashSet<String> = KEYWORDS.iter().chain(FIELD_RESERVED).map(|s| s.to_string()).collect();
        let externs = c.externs.iter().map(|x| claim_in(&mut xl, lower_camel(&x.name))).collect();
        Names { class, ty, ctor, term, syntax_error: c.syntax_error_type, kinds, features, feature_fields, feature_enum, levels, diagnostic, externs, public: crate::emit::names(c, g, &style::JavaStyle::new(c)) }
    }

    fn kind(&self, id: TypeId) -> Kind {
        self.kinds[id.0 as usize]
    }

    fn field_name(name: &str, auto_loc: bool) -> String {
        let f = lower_camel(name);
        if KEYWORDS.contains(&f.as_str()) || FIELD_RESERVED.contains(&f.as_str()) || (auto_loc && f == "loc") {
            format!("{}_", f)
        } else {
            f
        }
    }

    /// The record components of a constructor (without its automatic location).
    fn ctor_fields(c: &Checked, ty: TypeId, k: usize) -> Vec<String> {
        match &c.types.ctor(ty, k).payload {
            Payload::None => vec![],
            Payload::Tuple(ts) => (0..ts.len()).map(|i| format!("f{}", i)).collect(),
            Payload::Record(fs) => crate::emit::field_names(fs, true, |f, own, auto| if own { "loc".into() } else { Self::field_name(f, auto) }),
        }
    }

    /// The location of a constructor: Err if it is the user's own `loc: loc` field, Ok if automatic.
    /// Either way the component is `loc`.
    fn ctor_loc(c: &Checked, ty: TypeId, k: usize) -> Result<(), ()> {
        if let Payload::Record(fs) = &c.types.ctor(ty, k).payload {
            if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc) {
                return Err(());
            }
        }
        Ok(())
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        crate::emit::field_names(c.types.record_fields(ty).unwrap(), false, |f, _, _| Self::field_name(f, false))
    }

    /// The Java type of `t`; `boxed` for type arguments; `q` qualifies the generated and runtime
    /// types (inside a nested type, whose own members could hide them).
    fn jt(&self, t: &Ty, boxed: bool, q: &str) -> String {
        match t {
            Ty::Int => (if boxed { "Long" } else { "long" }).into(),
            Ty::Float => (if boxed { "Double" } else { "double" }).into(),
            Ty::Bool => (if boxed { "Boolean" } else { "boolean" }).into(),
            Ty::String => "String".into(),
            Ty::Loc => format!("{}Loc", q),
            Ty::Unit => format!("{}Unit", q),
            Ty::Named(id) => format!("{}{}", q, self.ty[id.0 as usize]),
            Ty::List(x) => format!("List<{}>", self.jt(x, true, q)),
            Ty::Option(x) => format!("Optional<{}>", self.jt(x, true, q)),
            Ty::Map(k, v) => format!("{}Map<{}, {}>", q, self.jt(k, true, q), self.jt(v, true, q)),
            Ty::Tuple(ts) => format!("{}Tuple{}<{}>", q, ts.len(), ts.iter().map(|t| self.jt(t, true, q)).collect::<Vec<_>>().join(", ")),
            Ty::Var(_) | Ty::Error => "Object".into(),
        }
    }

    fn j(&self, t: &Ty) -> String {
        self.jt(t, false, "")
    }

    fn jb(&self, t: &Ty) -> String {
        self.jt(t, true, "")
    }

    /// Path of a constructor's record (`Expr.Num`)
    fn ctor_class(&self, ty: TypeId, k: usize) -> String {
        format!("{}.{}", self.ty[ty.0 as usize], self.ctor[&(ty, k)])
    }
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

fn java_int(n: i64) -> String {
    if n < 0 {
        format!("({}L)", n)
    } else {
        format!("{}L", n)
    }
}

fn is_simple(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn tuple_arities(t: &Ty, out: &mut BTreeSet<usize>) {
    match t {
        Ty::Tuple(ts) => {
            out.insert(ts.len());
            ts.iter().for_each(|t| tuple_arities(t, out));
        }
        Ty::List(x) | Ty::Option(x) => tuple_arities(x, out),
        Ty::Map(k, v) => {
            tuple_arities(k, out);
            tuple_arities(v, out);
        }
        _ => {}
    }
}

fn expr_tuple_arities(e: &TExpr, out: &mut BTreeSet<usize>) {
    tuple_arities(&e.ty, out);
    for x in e.children() {
        expr_tuple_arities(x, out);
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
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    n: &'a Names,
    out: String,
    tuples: BTreeSet<usize>,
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
        let class = self.n.class.clone();
        self.out.push_str(&crate::emit::line_header(&c.name, "// "));
        self.out.push('\n');
        self.out.push_str(&format!("package {};\n\n", package_name(&c.name)));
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
        let mut runtime = RUNTIME.to_string();
        for (name, ty) in types {
            runtime = runtime.replace(&format!("{}[]", name), ty);
        }
        self.out.push_str(&runtime);
        self.line("");
        self.collect_tuples();
        self.token_kinds();
        self.tuple_types();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.funs();
        self.actions();
        self.convert();
        self.tables();
        self.sexp();
        self.api();
        self.out.push_str("}\n");
    }

    fn collect_tuples(&mut self) {
        let mut out = BTreeSet::new();
        for d in &self.c.types.decls {
            match &d.kind {
                TypeKind::Variant(cs) => cs.iter().flat_map(|ct| ct.payload.tys()).for_each(|t| tuple_arities(&t, &mut out)),
                TypeKind::Record(fs) => fs.iter().for_each(|f| tuple_arities(&f.ty, &mut out)),
                TypeKind::Pending => {}
            }
        }
        for nt in &self.g.nonterms {
            tuple_arities(&nt.ty, &mut out);
        }
        for r in &self.c.rules {
            for a in &r.alts {
                expr_tuple_arities(&a.action, &mut out);
                for it in &a.items {
                    tuple_arities(&it.ty, &mut out);
                }
            }
        }
        for x in &self.c.externs {
            x.params.iter().chain(std::iter::once(&x.ret)).for_each(|t| tuple_arities(t, &mut out));
        }
        for f in &self.c.funs {
            f.params.iter().map(|(_, t)| t).chain(std::iter::once(&f.ret)).for_each(|t| tuple_arities(t, &mut out));
            expr_tuple_arities(&f.body, &mut out);
        }
        self.tuples = out;
    }

    fn token_kinds(&mut self) {
        self.line("// ---------------- Token kinds (Token.kind) ----------------");
        self.line("");
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = comment(&self.g.terminals[i].name);
            self.line(format!("public static final int {} = {}; // {}", name, i, disp));
        }
        self.line("");
    }

    fn tuple_types(&mut self) {
        for &n in &self.tuples.clone() {
            let params: Vec<String> = (0..n).map(|i| format!("A{}", i)).collect();
            let comps: Vec<String> = (0..n).map(|i| format!("A{} f{}", i, i)).collect();
            self.line(format!("/** An immutable {}-tuple. */", n));
            self.line(format!("public record Tuple{}<{}>({}) {{}}", n, params.join(", "), comps.join(", ")));
            self.line("");
        }
    }

    /// equals and hashCode of a constructor's record that ignore its automatic location
    fn record_equality(&mut self, cls: &str, fields: &[String], tys: &[Ty]) {
        let mut eqs = Vec::new();
        for (f, t) in fields.iter().zip(tys) {
            eqs.push(match t {
                Ty::Int | Ty::Bool => format!("{} == o.{}", f, f),
                Ty::Float => format!("Double.compare({}, o.{}) == 0", f, f),
                _ => format!("Objects.equals({}, o.{})", f, f),
            });
        }
        let cond = if eqs.is_empty() { String::new() } else { format!(" && {}", eqs.join(" && ")) };
        self.line("        /** Equality ignores the automatic location. */");
        self.line("        @Override");
        self.line(format!("        public boolean equals(Object other) {{ return other instanceof {} o{}; }}", cls, cond));
        self.line("");
        self.line("        @Override");
        self.line(format!("        public int hashCode() {{ return Objects.hash({}); }}", if fields.is_empty() { format!("{:?}", cls) } else { fields.join(", ") }));
    }

    fn types(&mut self) {
        let c = self.c;
        let q = format!("{}.", self.n.class);
        self.line("// ---------------- Types ----------------");
        self.line("");
        if c.diagnostic_type.is_none() {
            self.line("/** The spec declares no diagnostics: no value has this type (Report.diagnostic is always empty). */");
            self.line(format!("public interface {} {{}}", self.n.diagnostic));
            self.line("");
        }
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type {
                continue;
            }
            let name = self.n.ty[i].clone();
            let is_diag = Some(id) == c.diagnostic_type;
            match &d.kind {
                TypeKind::Variant(cs) if d.is_enum() => {
                    self.line(format!("/** The enum `{}`. */", comment(&d.name)));
                    let consts: Vec<String> = (0..cs.len()).map(|k| self.n.ctor[&(id, k)].clone()).collect();
                    self.line(format!("public enum {} {{ {} }}", name, consts.join(", ")));
                    self.line("");
                }
                TypeKind::Variant(cs) => {
                    let ctors: Vec<String> = (0..cs.len()).map(|k| format!("{}.{}", name, self.n.ctor[&(id, k)])).collect();
                    self.line(format!("/** The variant type `{}`. Every constructor is a record with the automatic location `loc` last. */", comment(&d.name)));
                    self.line(format!("public sealed interface {} permits {} {{", name, ctors.join(", ")));
                    self.line("    /** The source range the value was built from. */");
                    self.line(format!("    {}Loc loc();", q));
                    self.line("");
                    self.line("    /** This value with another location (Pact's `at`). */");
                    self.line(format!("    {} withLoc({}Loc loc);", name, q));
                    if is_diag {
                        self.line("");
                        self.line("    /** The index of the declaration in DIAGNOSTICS. */");
                        self.line("    int index();");
                    }
                    for (k, ct) in cs.iter().enumerate() {
                        let cn = self.n.ctor[&(id, k)].clone();
                        let fields = Names::ctor_fields(c, id, k);
                        let tys = ct.payload.tys();
                        let auto = Names::ctor_loc(c, id, k).is_ok();
                        let mut comps: Vec<String> = fields.iter().zip(&tys).map(|(f, t)| format!("{} {}", self.n.jt(t, false, &q), f)).collect();
                        if auto {
                            comps.push(format!("{}Loc loc", q));
                        }
                        self.line("");
                        self.line(format!("    /** The constructor `{}`. */", comment(&ct.name)));
                        self.line(format!("    record {}({}) implements {} {{", cn, comps.join(", "), name));
                        if auto {
                            let params: Vec<String> = fields.iter().zip(&tys).map(|(f, t)| format!("{} {}", self.n.jt(t, false, &q), f)).collect();
                            self.line(format!("        /** With the empty location ({}.NO_LOC). */", self.n.class));
                            let mut args = fields.clone();
                            args.push(format!("{}NO_LOC", q));
                            self.line(format!("        public {}({}) {{ this({}); }}", cn, params.join(", "), args.join(", ")));
                            self.line("");
                        }
                        // The parameter `loc` stands for the location, automatic or the user's `loc` field
                        let with: Vec<String> = fields.iter().cloned().chain(auto.then(|| "loc".to_string())).collect();
                        self.line("        @Override");
                        self.line(format!("        public {} withLoc({}Loc loc) {{ return new {}({}); }}", name, q, cn, with.join(", ")));
                        if is_diag {
                            self.line("");
                            self.line("        @Override");
                            self.line(format!("        public int index() {{ return {}; }}", k));
                        }
                        if auto {
                            self.line("");
                            self.record_equality(&cn, &fields, &tys);
                        }
                        self.line("    }");
                    }
                    self.line("}");
                    self.line("");
                }
                TypeKind::Record(fs) => {
                    let comps: Vec<String> = Names::record_fields(c, id).iter().zip(fs).map(|(f, fd)| format!("{} {}", self.n.jt(&fd.ty, false, &q), f)).collect();
                    self.line(format!("/** The record type `{}`. */", comment(&d.name)));
                    self.line(format!("public record {}({}) {{}}", name, comps.join(", ")));
                    self.line("");
                }
                TypeKind::Pending => {}
            }
        }
    }

    fn externs(&mut self) {
        let c = self.c;
        if c.externs.is_empty() {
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
        for (k, x) in c.externs.iter().enumerate() {
            let ps: Vec<String> = x.params.iter().enumerate().map(|(i, t)| format!("{} a{}", self.n.j(t), i)).collect();
            self.line(format!("    {} {}({});", self.n.j(&x.ret), self.n.externs[k], ps.join(", ")));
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
        let dn = self.n.diagnostic.clone();
        self.line("/** The spec's `diagnostic` declarations, in order (a diagnostic's index is that of its constructor). */");
        let infos: Vec<String> =
            c.diagnostics.iter().map(|d| format!("new DiagnosticInfo({}, {})", java_str(d.code.as_deref().unwrap_or("")), java_str(&d.kebab()))).collect();
        self.line(format!("public static final List<DiagnosticInfo> DIAGNOSTICS = List.of({});", infos.join(", ")));
        self.line("");
        self.line("/** The declaration of a diagnostic: its code and name. */");
        self.line(format!("public static DiagnosticInfo diagnosticInfo({} d) {{ return DIAGNOSTICS.get(d.index()); }}", dn));
        self.line("");
        let st = self.n.levels.clone();
        let mut fl: HashSet<String> = KEYWORDS.iter().chain(FIELD_RESERVED).map(|s| s.to_string()).collect();
        fl.insert("get".into());
        fl.insert("set".into());
        let fields: Vec<String> = c.diagnostics.iter().map(|d| claim_in(&mut fl, lower_camel(&d.field()))).collect();
        self.line("/**");
        self.line(" * The level each diagnostic is reported at. Level.DEFAULT (the initial value) keeps the level the");
        self.line(" * check function reports it at; Level.NONE drops it.");
        self.line(" */");
        self.line(format!("public static final class {} {{", st));
        for (d, f) in c.diagnostics.iter().zip(&fields) {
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
        for (d, f) in c.diagnostics.iter().zip(&fields) {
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
        for (f, (t, vs)) in c.features.iter().zip(self.n.feature_enum.clone()) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("/** The value of feature `{}`, ordered as declared. */", comment(&f.name)));
            self.line(format!("public enum {} {{ {} }}", t, vs.join(", ")));
            self.line("");
        }
        let st = self.n.features.clone();
        let comps: Vec<(String, String)> = c
            .features
            .iter()
            .zip(self.n.feature_enum.clone())
            .zip(&self.n.feature_fields)
            .map(|((f, (t, _)), fl)| (if f.is_bool() { "boolean".to_string() } else { t }, fl.clone()))
            .collect();
        let defaults: Vec<String> = c
            .features
            .iter()
            .zip(self.n.feature_enum.clone())
            .map(|(f, (t, vs))| if f.is_bool() { "false".to_string() } else { format!("{}.{}", t, vs[0]) })
            .collect();
        self.line("/** Selects the grammar the parser accepts: the spec's `feature` declarations. */");
        self.line(format!("public record {}({}) {{", st, comps.iter().map(|(t, f)| format!("{} {}", t, f)).collect::<Vec<_>>().join(", ")));
        self.line("    /** The defaults: booleans off, the first value of the others. */");
        self.line(format!("    public {}() {{ this({}); }}", st, defaults.join(", ")));
        for (i, (t, f)) in comps.iter().enumerate() {
            let args: Vec<String> = comps.iter().enumerate().map(|(j, (_, g))| if i == j { "value".to_string() } else { g.clone() }).collect();
            let w = format!("with{}{}", f[..1].to_ascii_uppercase(), &f[1..]);
            self.line("");
            self.line(format!("    public {} {}({} value) {{ return new {}({}); }}", st, w, t, st, args.join(", ")));
        }
        // By the spec's names, as `polyacc run -F std=c17` takes them
        self.line("");
        self.line("    /** These features with one set by the names in the spec: with(\"std\", \"c17\"), with(\"gnu\", \"true\"). */");
        self.line(format!("    public {} with(String feature, String value) {{", st));
        self.line("        return switch (feature) {");
        for ((f, (t, fl)), (_, vs)) in c.features.iter().zip(&comps).zip(self.n.feature_enum.clone()) {
            let w = format!("with{}{}", fl[..1].to_ascii_uppercase(), &fl[1..]);
            if f.is_bool() {
                self.line(format!("            case {} -> {}(switch (value) {{", java_str(&f.name), w));
                self.line("                case \"true\" -> true;");
                self.line("                case \"false\" -> false;");
            } else {
                self.line(format!("            case {} -> {}(switch (value) {{", java_str(&f.name), w));
                for (pv, jv) in f.values.iter().zip(&vs) {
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
        for ((f, s), fl) in c.features.iter().zip(&strides).zip(&self.n.feature_fields) {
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

    /// The spec's `fn` declarations (`tyFn_<name>`). They take the externs and the location of the
    /// rule being reduced (where their errors are reported) before their own parameters.
    fn funs(&mut self) {
        if !self.c.funs.is_empty() {
            self.line("// ---------------- Functions ----------------");
            self.line("");
        }
        for fd in &self.c.funs {
            let mut f = FnGen::new(self.c, self.n);
            let mut params = Vec::new();
            for (p, t) in &fd.params {
                let v = f.fresh(p);
                params.push(format!(", {} {}", self.n.j(t), v));
                f.params.push(v.clone());
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "loc_".into() };
            match &fd.looped {
                Some(l) => {
                    f.emit("while (true) {");
                    f.indent += 1;
                    f.tail(&l.body, &cx);
                    f.indent -= 1;
                    f.emit("}");
                }
                None => {
                    let r = f.expr(&fd.body, &cx);
                    f.emit(format!("return {};", r));
                }
            }
            let rp = if fd.reports { ", TyReporter r_" } else { "" };
            self.line(format!("static {} tyFn_{}(Externs x_, Loc loc_{}{}) {{", self.n.j(&fd.ret), fd.name, rp, params.concat()));
            for l in &f.lines {
                self.line(l);
            }
            self.line("}");
            self.line("");
        }
    }

    fn actions(&mut self) {
        self.line("// ---------------- Actions ----------------");
        self.line("");
        let g = self.g;
        let mut cases = Vec::new();
        for p in 0..g.prods.len() {
            cases.push(self.production(p));
        }
        // The dispatch, in methods of at most 512 cases (a method's code is limited to 64 KiB)
        let chunks: Vec<&[String]> = cases.chunks(512).collect();
        self.line("/** Runs the action of production p on the values v[b..] at locations l[b..]. */");
        self.line("static Object tyAction(int p, Object[] v_, Loc[] l_, int b_, Loc loc_, Externs x_) {");
        if chunks.len() == 1 {
            self.line("    return tyAction0(p, v_, l_, b_, loc_, x_);");
        } else {
            self.line("    return switch (p >> 9) {");
            for k in 0..chunks.len() {
                self.line(format!("        case {} -> tyAction{}(p, v_, l_, b_, loc_, x_);", k, k));
            }
            self.line("        default -> throw new IllegalStateException(\"no production \" + p);");
            self.line("    };");
        }
        self.line("}");
        self.line("");
        for (k, ch) in chunks.iter().enumerate() {
            self.line(format!("private static Object tyAction{}(int p, Object[] v_, Loc[] l_, int b_, Loc loc_, Externs x_) {{", k));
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

    /// Emit the action method of a production if it needs one, and return the expression of its value.
    fn production(&mut self, p: usize) -> String {
        let pr = &self.g.prods[p];
        match &pr.action {
            ProdAction::Accept | ProdAction::BuilderNil => "null".into(),
            ProdAction::OptNone => "Optional.empty()".into(),
            ProdAction::Identity => "v_[b_]".into(),
            ProdAction::OptSome => "Optional.of(v_[b_])".into(),
            ProdAction::ListEmpty => "List.of()".into(),
            ProdAction::ListFreeze => "tyMFreeze(v_[b_])".into(),
            ProdAction::BuilderSingle => "new TyBuilder(v_[b_], null)".into(),
            ProdAction::BuilderCons { list, elem } => format!("new TyBuilder(v_[b_ + {}], (TyBuilder) v_[b_ + {}])", elem, list),
            ProdAction::User(ua) => {
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "loc_".into());
                self.line(format!("// {}", comment(&self.g.show_prod(p, None))));
                self.line(format!("private static Object tyA{}(Object[] v_, Loc[] l_, int b_, Loc loc_, Externs x_) {{", p));
                for l in &f.lines {
                    self.line(l);
                }
                self.line(format!("    return {};", r));
                self.line("}");
                self.line("");
                format!("tyA{}(v_, l_, b_, loc_, x_)", p)
            }
        }
    }

    /// `tyConvertToken`: the value of a token from its text (null: the token has no value)
    fn convert(&mut self) {
        self.line("static Object tyConvertToken(int kind, String s, Loc l, Externs x) {");
        self.line("    return switch (kind) {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let body = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "tyIntOfString(s, l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "tyFloatOfString(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(_)) => unreachable!("rejected"),
                Some(Convert::Extern(i)) => format!("x.{}(s)", self.n.externs[i]),
            };
            self.line(format!("        case {} -> {}; // {}", k + FIRST_TOKEN, body, comment(&tok.display())));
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
        b.nums(g.prods.iter().map(|p| p.prefer as usize));
        b.strs((0..g.terminals.len()).map(|i| if i == 0 { "end of input" } else { &g.terminals[i].name }));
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
        let (terms, nts) = crate::backend::repair_tables(c, g);
        b.tables.signed(terms);
        b.nums(nts.into_iter().flat_map(|(n, p)| [n, p]));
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
            self.line(format!("static TyParseTables tyTablesFor({} f) {{", self.n.features));
            self.line("    return switch (TY_BY_CONFIG[tyConfig(f)]) {");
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
            self.line("private static final class TyLex {");
            self.line(format!("    static final TyLexTables[] T = TyLexTables.load(new TyReader({}));", b.finish()));
            self.line("}");
            self.line("");
        }
        if c.tokens_vary {
            let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("private static final int[] TY_LEX_BY_CONFIG = {{{}}};", by.join(", ")));
            self.line("");
            self.line(format!("static TyLexTables tyLexerFor({} f) {{", self.n.features));
            self.line("    return TyLex.T[TY_LEX_BY_CONFIG[tyConfig(f)]];");
            self.line("}");
            self.line("");
        }
    }

    // ---------------- S-expressions ----------------

    /// Java expression computing the S-expression of `acc` (of type `t`). `depth` keeps lambda parameters distinct.
    fn sx(&self, t: &Ty, acc: &str, depth: usize) -> String {
        match t {
            Ty::Int => format!("Long.toString({})", acc),
            Ty::Float => format!("tySexpFloat({})", acc),
            Ty::Bool => format!("String.valueOf({})", acc),
            Ty::String => format!("tySexpStr({})", acc),
            Ty::Unit => "\"()\"".into(),
            Ty::Loc => format!("tySexpLoc({})", acc),
            Ty::Named(id) if *id == self.n.syntax_error => format!("tySexpSyntaxError({})", acc),
            Ty::Named(id) => format!("tySexpT{}({})", id.0, acc),
            Ty::List(x) => {
                let p = format!("e{}", depth);
                format!("tySexpList({}, ({} {}) -> {})", acc, self.n.jb(x), p, self.sx(x, &p, depth + 1))
            }
            Ty::Option(x) => {
                let p = format!("e{}", depth);
                format!("tySexpOpt({}, ({} {}) -> {})", acc, self.n.jb(x), p, self.sx(x, &p, depth + 1))
            }
            Ty::Map(k, v) => {
                let (pk, pv) = (format!("k{}", depth), format!("e{}", depth));
                format!(
                    "tySexpMap({}, ({} {}) -> {}, ({} {}) -> {})",
                    acc,
                    self.n.jb(k),
                    pk,
                    self.sx(k, &pk, depth + 1),
                    self.n.jb(v),
                    pv,
                    self.sx(v, &pv, depth + 1)
                )
            }
            Ty::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().enumerate().map(|(i, t)| self.sx(t, &format!("{}.f{}()", acc, i), depth + 1)).collect();
                format!("\"#(\" + {} + \")\"", parts.join(" + \" \" + "))
            }
            Ty::Var(_) | Ty::Error => format!("tySexpAny({}, false)", acc),
        }
    }

    fn sexp(&mut self) {
        let c = self.c;
        self.line("// ---------------- S-expressions ----------------");
        self.line("");
        let mut user = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type {
                continue;
            }
            let ty = Ty::Named(id);
            let jt = self.n.j(&ty);
            match &d.kind {
                TypeKind::Variant(cs) if d.is_enum() => {
                    self.line(format!("static String tySexpT{}({} v) {{", i, jt));
                    self.line("    return switch (v) {");
                    for (k, ct) in cs.iter().enumerate() {
                        self.line(format!("        case {} -> {};", self.n.ctor[&(id, k)], java_str(&ct.name)));
                    }
                    self.line("    };");
                    self.line("}");
                }
                TypeKind::Variant(cs) => {
                    self.line(format!("static String tySexpT{}({} v) {{", i, jt));
                    self.line("    return switch (v) {");
                    for (k, ct) in cs.iter().enumerate() {
                        let fields = Names::ctor_fields(c, id, k);
                        let mut parts = vec![java_str(&ct.name)];
                        for (j, (f, fty)) in fields.iter().zip(ct.payload.tys()).enumerate() {
                            let s = self.sx(&fty, &format!("n.{}()", f), 0);
                            match &ct.payload {
                                Payload::Record(fs) => parts.push(format!("{} + {}", java_str(&format!(":{} ", fs[j].name)), s)),
                                _ => parts.push(s),
                            }
                        }
                        self.line(format!("        case {} n -> tySexpNode({});", self.n.ctor_class(id, k), parts.join(", ")));
                    }
                    self.line("    };");
                    self.line("}");
                }
                TypeKind::Record(fs) => {
                    self.line(format!("static String tySexpT{}({} n) {{", i, jt));
                    let mut parts = vec![java_str(&d.name)];
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        parts.push(format!("{} + {}", java_str(&format!(":{} ", fd.name)), self.sx(&fd.ty, &format!("n.{}()", f), 0)));
                    }
                    self.line(format!("    return tySexpRecord({});", parts.join(", ")));
                    self.line("}");
                }
                TypeKind::Pending => continue,
            }
            self.line("");
            user.push((jt, i));
        }
        self.line("/** The S-expression of a value of a generated type, or null. */");
        self.line("static String tySexpUser(Object v) {");
        for (jt, i) in user {
            self.line(format!("    if (v instanceof {} x) {{", jt));
            self.line(format!("        return tySexpT{}(x);", i));
            self.line("    }");
        }
        for &n in &self.tuples.clone() {
            let ps = vec!["?"; n].join(", ");
            let parts: Vec<String> = (0..n).map(|i| format!("tySexpAny(t.f{}(), false)", i)).collect();
            self.line(format!("    if (v instanceof Tuple{}<{}> t) {{", n, ps));
            self.line(format!("        return \"#(\" + {} + \")\";", parts.join(" + \" \" + ")));
            self.line("    }");
        }
        self.line("    return null;");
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
        let feats = &self.n.features;
        let levels = &self.n.levels;
        // Parameters: the externs, the features, the levels (each only if the spec has them)
        let x_param = if has_ext { ", Externs x" } else { "" };
        let x_pass = if has_ext { ", x" } else { "" };
        let f_param = if multi { format!(", {} features", feats) } else { String::new() };
        let f_pass = if multi { ", features" } else { "" };
        let f_default = if multi { format!(", new {}()", feats) } else { String::new() };
        let l_param = if levels.is_empty() { String::new() } else { format!(", {} levels", levels) };
        let l_pass = if levels.is_empty() { "" } else { ", levels" };
        let l_default = if levels.is_empty() { "" } else { ", null" };
        let level_of = if levels.is_empty() { "null" } else { "tyLevelOf(levels)" };
        let has_defaults = multi || !levels.is_empty();
        if !c.lexers.is_empty() {
            let tf_param = if c.tokens_vary { f_param.clone() } else { String::new() };
            self.line("/** Splits the input into tokens. The last token is EOF; lexical errors become ERROR tokens. */");
            self.line(format!("public static List<Token> tokenize(String text{}{}) {{", x_param, tf_param));
            self.line(format!("    return tyLex({}, text, {});", lex, xarg));
            self.line("}");
            self.line("");
            if c.tokens_vary {
                self.line("/** tokenize with the default features. */");
                self.line(format!("public static List<Token> tokenize(String text{}) {{", x_param));
                self.line(format!("    return tokenize(text{}{});", x_pass, f_default));
                self.line("}");
                self.line("");
            }
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.n.j(&r.ty);
            let retb = self.n.jb(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.n.public.starts[k].base;
            let params = format!("{}{}{}{}", x_param, f_param, l_param, if c.glr { ", int glrLimit" } else { "" });
            let pass = format!("{}{}{}{}", x_pass, f_pass, l_pass, if c.glr { ", glrLimit" } else { "" });
            let limit = if c.glr { "glrLimit, " } else { "" };
            if c.glr {
                let inputs = [("", "String text", "text"), ("Tokens", "List<Token> tokens", "tokens")];
                for (suffix, param, arg) in inputs.into_iter().filter(|i| i.0 == "Tokens" || !c.lexers.is_empty()) {
                    for (f, ret) in [("parse", ret.clone()), ("tryParse", format!("ParseResult<{}>", retb))] {
                        self.line(format!("/** {}{}{} with the default limit of the work for ambiguous input. */", f, base, suffix));
                        self.line(format!("public static {} {}{}{}({}{}{}{}) {{", ret, f, base, suffix, param, x_param, f_param, l_param));
                        self.line(format!("    return {}{}{}({}{}{}{}, TY_GLR_LIMIT);", f, base, suffix, arg, x_pass, f_pass, l_pass));
                        self.line("}");
                        self.line("");
                    }
                }
            }
            let run_check = |f: usize, v: &str| format!("tyRunCheck({}, r_ -> tyFn_{}({}, NO_LOC, r_, {}))", level_of, c.funs[f].name, xarg, v);
            if !c.lexers.is_empty() {
                self.line(format!("/** Parses the whole input as `{}`. Throws ParseError at the first error. */", comment(&r.name)));
                self.line(format!("public static {} parse{}(String text{}) {{", ret, base, params));
                self.line(format!("    return parse{}Tokens(tyLex({}, text, {}){});", base, lex, xarg, pass));
                self.line("}");
                self.line("");
                self.line(format!("/** Parses the whole input as `{}` with error recovery. */", comment(&r.name)));
                self.line(format!("public static ParseResult<{}> tryParse{}(String text{}) {{", retb, base, params));
                self.line(format!("    return tryParse{}Tokens(tyLex({}, text, {}){});", base, lex, xarg, pass));
                self.line("}");
                self.line("");
                if has_defaults {
                    self.line(format!("/** parse{} with the default features and levels. */", base));
                    self.line(format!("public static {} parse{}(String text{}) {{", ret, base, x_param));
                    self.line(format!("    return parse{}(text{}{}{});", base, x_pass, f_default, l_default));
                    self.line("}");
                    self.line("");
                    self.line(format!("/** tryParse{} with the default features and levels. */", base));
                    self.line(format!("public static ParseResult<{}> tryParse{}(String text{}) {{", retb, base, x_param));
                    self.line(format!("    return tryParse{}(text{}{}{});", base, x_pass, f_default, l_default));
                    self.line("}");
                    self.line("");
                }
            }
            self.line("/** Parses a token sequence produced by an external lexer; it must end with EOF (kind 0). */");
            self.line(format!("public static {} parse{}Tokens(List<Token> tokens{}) {{", ret, base, params));
            self.line(format!("    Object v = {}({}, {}, tokens, {}{});", if c.glr { "tyGlrRun" } else { "tyRun" }, tables, state, limit, xarg));
            if let Some(f) = r.check {
                // The first error-level report fails the parse
                self.line(format!("    SyntaxError err = tyFirstError({});", run_check(f, &format!("({}) v", retb))));
                self.line("    if (err != null) {");
                self.line("        throw new ParseError(err);");
                self.line("    }");
            }
            self.line(format!("    return ({}) v;", ret));
            self.line("}");
            self.line("");
            self.line("/** Parses a token sequence with error recovery. ERROR tokens are reported as errors. */");
            self.line(format!("public static ParseResult<{}> tryParse{}Tokens(List<Token> tokens{}) {{", retb, base, params));
            self.line(format!("    TyRecovered r = {}({}, {}, tokens, {}{});", if c.glr { "tyGlrRunRecover" } else { "tyRunRecover" }, tables, state, limit, xarg));
            self.line("    List<Report> reports = List.of();");
            if let Some(f) = r.check {
                self.line("    if (r.accepted()) {");
                self.line(format!("        reports = {};", run_check(f, &format!("({}) r.value()", retb))));
                self.line("    }");
            }
            self.line(format!("    Optional<{}> value = r.accepted() ? Optional.of(({}) r.value()) : Optional.empty();", retb, retb));
            self.line("    return new ParseResult<>(value, r.errors(), r.accepted(), reports);");
            self.line("}");
            self.line("");
            if let Some(f) = r.check {
                let xp = if has_ext { ", Externs x" } else { "" };
                self.line(format!("/** What `#[check]` reports on a value of `{}`, in order; an error raised in the check (`fail`) is the last report. */", comment(&r.name)));
                self.line(format!("public static List<Report> check{}({} value{}{}) {{", base, ret, xp, l_param));
                self.line(format!("    return {};", run_check(f, "value")));
                self.line("}");
                self.line("");
                if !levels.is_empty() {
                    self.line(format!("/** check{} with the levels the check gives. */", base));
                    self.line(format!("public static List<Report> check{}({} value{}) {{", base, ret, xp));
                    self.line(format!("    return check{}(value{}, null);", base, x_pass));
                    self.line("}");
                    self.line("");
                }
            }
            if !c.glr {
                self.line(format!("/** The entry point of the checkpoint API for `{}`. */", comment(&r.name)));
                self.line(format!("public static InputNeeded start{}({}) {{", base, format!("{}{}", x_param, f_param).trim_start_matches(", ")));
                self.line(format!("    return tyStart({}, {}, {});", tables, state, xarg));
                self.line("}");
                self.line("");
                if multi {
                    self.line(format!("/** start{} with the default features. */", base));
                    self.line(format!("public static InputNeeded start{}({}) {{", base, x_param.trim_start_matches(", ")));
                    self.line(format!("    return start{}({});", base, format!("{}{}", x_pass, f_default).trim_start_matches(", ")));
                    self.line("}");
                    self.line("");
                }
            }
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
        let mut used: HashSet<String> = RESERVED.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        used.extend(["v_", "l_", "b_", "loc_", "x_", "r_", "java"].map(String::from));
        used.extend(n.ty.iter().cloned());
        used.insert(n.class.clone());
        FnGen { c, n, lines: vec![], indent: 1, used, scope: vec![], params: vec![] }
    }

    fn emit(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("{}{}", "    ".repeat(self.indent), s.as_ref()));
    }

    fn fresh(&mut self, base: &str) -> String {
        let mut base = base.to_string();
        if base.starts_with("ty") || base.starts_with("Ty") || base.starts_with("TOK_") || base.ends_with('_') {
            base = format!("u_{}", base.trim_end_matches('_'));
        }
        let mut cand = base.clone();
        let mut k = 2;
        while self.used.contains(&cand) {
            cand = format!("{}_{}", base, k);
            k += 1;
        }
        self.used.insert(cand.clone());
        cand
    }

    fn lookup(&self, user: &str) -> String {
        self.scope.iter().rev().find(|(u, _)| u == user).map(|(_, p)| p.clone()).expect("unbound local after type checking")
    }

    /// Declare a local variable.
    fn declare(&mut self, base: &str, ty: &Ty, value: &str) -> String {
        let v = self.fresh(base);
        let jt = self.n.j(ty);
        self.emit(format!("{} {} = {};", jt, v, value));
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

    /// A stack value of type t, cast to its Java type
    fn get(&self, t: &Ty, v: &str) -> String {
        match t {
            Ty::Unit => "Unit.UNIT".into(),
            Ty::Var(_) | Ty::Error => v.into(),
            _ => format!("({}) {}", self.n.j(t), v),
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
                    let get = self.get(&item.ty, &format!("v_[b_ + {}]", j));
                    match &item.binder {
                        Some(b) => {
                            let v = self.declare(b, &item.ty, &get);
                            slots.push(v);
                        }
                        None => slots.push(format!("({})", get)),
                    }
                    slot_locs.push(format!("l_[b_ + {}]", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("loc");
                    self.emit(format!("Loc {} = tyRangeLoc(l_, b_, {}, {}, loc_);", lv, inner.range.0, inner.range.1));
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

    /// The Java expression of a built-in applied to evaluated arguments.
    fn builtin(&self, b: Builtin, a: &[String], e: &TExpr, cx: &Ctx) -> String {
        let cls = &self.n.class;
        match b {
            Builtin::IntOfString => format!("tyIntOfString({}, {})", a[0], cx.loc),
            Builtin::FloatOfString => format!("tyFloatOfString({}, {})", a[0], cx.loc),
            Builtin::StringOfInt => format!("Long.toString({})", a[0]),
            Builtin::StringConcat => format!("tyConcat({})", a[0]),
            Builtin::ListRev => {
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("{}.<{}>tyRev({})", cls, self.n.jb(et), a[0])
            }
            Builtin::ListLength => format!("(long) ({}).size()", a[0]),
            Builtin::Trace => a[0].clone(),
            Builtin::LocOf => format!("({}).loc()", a[0]),
            Builtin::SameStart => format!("({}).start().equals(({}).start())", a[0], a[1]),
            Builtin::At => format!("({}).withLoc({})", a[1], a[0]),
            Builtin::MapEmpty => {
                let Ty::Map(k, v) = &e.ty else { unreachable!() };
                format!("Map.<{}, {}>empty()", self.n.jb(k), self.n.jb(v))
            }
            Builtin::MapGet => format!("({}).get({})", a[0], a[1]),
            Builtin::MapSet => format!("({}).set({}, {})", a[0], a[1], a[2]),
            Builtin::MapRemove => format!("({}).remove({})", a[0], a[1]),
            Builtin::Chars => format!("tyChars({})", a[0]),
            Builtin::CharCode => format!("tyCharCode({})", a[0]),
            Builtin::CharOf => format!("tyCharOf({})", a[0]),
        }
    }

    /// `a op b` for the binary operators of Pact. Operands of type int, float and bool may be boxed
    /// (from a list, an option or a tuple), so they are compared by helpers that take primitives.
    fn binary(&mut self, op: BinOp, a: &TExpr, b: &TExpr, cx: &Ctx) -> String {
        let av = self.expr(a, cx);
        match op {
            BinOp::Eq | BinOp::Ne => {
                let bv = self.expr(b, cx);
                let eq = match &a.ty {
                    Ty::Int => format!("tyEqInt({}, {})", av, bv),
                    Ty::Float => format!("tyEqFloat({}, {})", av, bv),
                    Ty::Bool => format!("tyEqBool({}, {})", av, bv),
                    Ty::Named(id) if self.n.kind(*id) == Kind::Enum => format!("{} == {}", av, bv),
                    _ => format!("Objects.equals({}, {})", av, bv),
                };
                if op == BinOp::Eq {
                    format!("({})", eq)
                } else {
                    format!("(!({}))", eq)
                }
            }
            // long arithmetic wraps in Java, as in Pact
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let bv = self.expr(b, cx);
                format!("({} {} {})", av, op.spelling(), bv)
            }
            BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr => {
                let bv = self.expr(b, cx);
                let f = match op {
                    BinOp::Div => "tyIntDiv",
                    BinOp::Rem => "tyIntRem",
                    BinOp::Shl => "tyIntShl",
                    _ => "tyIntShr",
                };
                format!("{}({}, {}, {})", f, av, bv, cx.loc)
            }
            BinOp::And | BinOp::Or => {
                let (bb, bv) = self.block(|s| s.expr(b, cx));
                let jop = if op == BinOp::And { "&&" } else { "||" };
                if bb.is_empty() {
                    return format!("({} {} {})", av, jop, bv);
                }
                // The right operand needs statements: express short-circuiting with if
                let r = self.declare("r", &Ty::Bool, &av);
                self.emit(format!("if ({}{}) {{", if op == BinOp::And { "" } else { "!" }, r));
                self.lines.extend(bb);
                self.indent += 1;
                self.emit(format!("{} = {};", r, bv));
                self.indent -= 1;
                self.emit("}");
                r
            }
        }
    }

    fn expr(&mut self, e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        let cls = self.n.class.clone();
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(n)) => self.lookup(n),
            TExprKind::Int(n) => java_int(*n),
            TExprKind::Float(f) => java_float(*f),
            TExprKind::Str(s) => java_str(s),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "Unit.UNIT".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                if c.types.get(*ty).is_enum() {
                    return format!("{}.{}", self.n.ty[ty.0 as usize], self.n.ctor[&(*ty, *ctor)]);
                }
                let mut parts: Vec<String> = args.iter().map(|a| self.expr(a, cx)).collect();
                if Names::ctor_loc(c, *ty, *ctor).is_ok() {
                    parts.push(cx.loc.clone());
                }
                format!("new {}({})", self.n.ctor_class(*ty, *ctor), parts.join(", "))
            }
            TExprKind::Record { ty, fields } => {
                let parts: Vec<String> = fields.iter().map(|f| self.expr(f, cx)).collect();
                format!("new {}({})", self.n.ty[ty.0 as usize], parts.join(", "))
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                let f = &Names::record_fields(c, *ty)[*field];
                if is_simple(&v) {
                    format!("{}.{}()", v, f)
                } else {
                    format!("({}).{}()", v, f)
                }
            }
            TExprKind::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("new {}({})", self.n.j(&e.ty), parts.join(", "))
            }
            TExprKind::List(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("List.<{}>of({})", self.n.jb(et), parts.join(", "))
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("{}.<{}>tyCons({}, {})", cls, self.n.jb(et), hv, tv)
            }
            TExprKind::Append(a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("{}.<{}>tyAppend({}, {})", cls, self.n.jb(et), av, bv)
            }
            TExprKind::None => match &e.ty {
                Ty::Option(x) => format!("Optional.<{}>empty()", self.n.jb(x)),
                _ => "Optional.empty()".into(),
            },
            TExprKind::Some(x) => {
                let v = self.expr(x, cx);
                format!("Optional.<{}>of({})", self.n.jb(&x.ty), v)
            }
            TExprKind::Call(Callee::Report(l), args) => {
                // The message and the location are evaluated only if the report is kept
                let dt = format!("Optional<{}>", self.n.diagnostic);
                let d = if c.diagnostic_type.is_some() {
                    let v = self.expr(&args[0], cx);
                    let dv = self.fresh("d");
                    self.emit(format!("{} {} = {};", dt, dv, v));
                    dv
                } else {
                    "Optional.empty()".to_string()
                };
                let lv = self.fresh("l");
                self.emit(format!("Level {} = r_.level(Level.{}, {});", lv, l.name().to_ascii_uppercase(), d));
                self.emit(format!("if ({} != Level.NONE) {{", lv));
                let (body, _) = self.block(|s| {
                    let m = s.expr(&args[1], cx);
                    let at = s.expr(&args[2], cx);
                    s.emit(format!("r_.add({}, {}, {}, {});", lv, d, m, at));
                    String::new()
                });
                self.lines.extend(body);
                self.emit("}");
                "Unit.UNIT".into()
            }
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                let call = match callee {
                    Callee::Builtin(b) => self.builtin(*b, &a, e, cx),
                    Callee::Extern(i) => format!("x_.{}({})", self.n.externs[*i], a.join(", ")),
                    Callee::Fun(i) => format!(
                        "tyFn_{}(x_, {}{}{})",
                        c.funs[*i].name,
                        cx.loc,
                        if c.funs[*i].reports { ", r_" } else { "" },
                        a.iter().map(|x| format!(", {}", x)).collect::<String>()
                    ),
                    Callee::Op { .. } => unreachable!("refused by `unsupported`"),
                    Callee::Report(_) => unreachable!("reports are generated above"),
                };
                // Hoist calls into statements so they are evaluated left to right in every language
                self.declare("c", &e.ty, &call)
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
                let r = self.fresh("r");
                let jt = self.n.j(&e.ty);
                let (tb, tv) = self.block(|s| s.expr(t, cx));
                let (fb, fv) = self.block(|s| s.expr(f, cx));
                self.emit(format!("{} {};", jt, r));
                self.emit(format!("if ({}) {{", cv));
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
                let r = self.fresh("r");
                let jt = self.n.j(&e.ty);
                self.emit(format!("{} {};", jt, r));
                self.arms(&sv, &scrut.ty, &assign_arms(arms, &r), cx);
                r
            }
            TExprKind::Binary(op, a, b) => self.binary(*op, a, b, cx),
            TExprKind::Not(a) => {
                let v = self.expr(a, cx);
                format!("(!{})", v)
            }
            TExprKind::Unary(op, a) => {
                let v = self.expr(a, cx);
                match op {
                    UnOp::Neg => format!("(-{})", v),
                    UnOp::BitNot => format!("(~{})", v),
                }
            }
            TExprKind::Fail(msg, at) => {
                // Hoisted like a call, so errors are raised in the same order as in other languages
                let m = self.expr(msg, cx);
                let at = self.expr(at, cx);
                let call = format!("{}.<{}>tyFail({}, {})", cls, self.n.jb(&e.ty), m, at);
                self.declare("c", &e.ty, &call)
            }
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// Evaluate `e1` and bind the variables of `p` to its parts, for `let p = e1 in ...`
    fn bind_let(&mut self, p: &TPat, e1: &TExpr, cx: &Ctx) {
        let v = self.expr(e1, cx);
        let v = if is_simple(&v) { v } else { self.declare("t", &e1.ty, &v) };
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
                self.emit(format!("return {};", r));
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
                self.emit(format!("if ({}) {{", cv));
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
            self.emit("    throw new IllegalStateException(\"unreachable\");");
        }
        if !first {
            self.emit("}");
        }
    }

    /// A `match` with guards: the arms are tried in a labeled block that the arm taken leaves with
    /// `break` (an arm whose guard is false falls through to the next one). In tail position, the arm
    /// taken leaves the function or starts it again, and the block needs no label.
    fn guarded_match(&mut self, sv: &str, sty: &Ty, arms: &[Arm], cx: &Ctx) {
        let label = arms.iter().any(|a| !a.body.is_tail()).then(|| self.fresh("m"));
        self.emit(label.as_ref().map_or("{".to_string(), |l| format!("{}: {{", l)));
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
                self.emit(format!("if ({}) {{", gv));
                self.indent += 1;
            }
            self.body(arm.body, cx);
            if let Some(l) = &label {
                self.emit(format!("break {};", l));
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
            self.emit("throw new IllegalStateException(\"unreachable\");");
        }
        self.indent -= 1;
        self.emit("}");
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
        match p {
            TPat::Wild | TPat::Unit => {}
            TPat::Var(x) => binds.push((x.clone(), acc.to_string(), ty.clone())),
            TPat::As(x, inner) => {
                binds.push((x.clone(), acc.to_string(), ty.clone()));
                self.pat(inner, acc, ty, conds, binds);
            }
            TPat::Int(n) => conds.push(format!("{} == {}", acc, java_int(*n))),
            TPat::Str(s) => conds.push(format!("{}.equals({})", acc, java_str(s))),
            TPat::Bool(b) => conds.push(if *b { acc.to_string() } else { format!("!{}", acc) }),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    self.pat(p, &format!("{}.f{}()", acc, i), t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                if c.types.get(*tid).is_enum() {
                    conds.push(format!("{} == {}.{}", acc, self.n.ty[tid.0 as usize], self.n.ctor[&(*tid, *ctor)]));
                    return;
                }
                let cls = self.n.ctor_class(*tid, *ctor);
                conds.push(format!("{} instanceof {}", acc, cls));
                let fields = Names::ctor_fields(c, *tid, *ctor);
                let tys = c.types.ctor(*tid, *ctor).payload.tys();
                for ((p, f), t) in args.iter().zip(&fields).zip(&tys) {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    self.pat(p, &format!("(({}) {}).{}()", cls, acc, f), t, conds, binds);
                }
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                for ((p, f), t) in fields.iter().zip(&names).zip(&tys) {
                    self.pat(p, &format!("{}.{}()", acc, f), t, conds, binds);
                }
            }
            TPat::Nil => conds.push(format!("{}.isEmpty()", acc)),
            TPat::Cons(h, tl) => {
                let Ty::List(et) = ty else { unreachable!() };
                conds.push(format!("!{}.isEmpty()", acc));
                self.pat(h, &format!("{}.get(0)", acc), et, conds, binds);
                // The tail of a tail names its list twice, not four times: the text must not double
                // with each element of `[a, b, c, ..]`
                let rest = |base: &str, k: usize| format!("{}.subList({}, {}.size())", base, k, base);
                let of_tail = acc.split_once(".subList(").and_then(|(base, k)| {
                    let k = k.split_once(',')?.0.parse::<usize>().ok()?;
                    (rest(base, k) == acc).then(|| rest(base, k + 1))
                });
                let tail = of_tail.unwrap_or_else(|| rest(acc, 1));
                self.pat(tl, &tail, ty, conds, binds);
            }
            TPat::None => conds.push(format!("{}.isEmpty()", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{}.isPresent()", acc));
                self.pat(inner, &format!("{}.get()", acc), it, conds, binds);
            }
        }
    }
}
