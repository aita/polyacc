//! Code generation for TypeScript.
//!
//! Emits a single `.ts` module (ES module, no dependencies) with the runtime (`runtime.ts`, embedded
//! verbatim), the types, the compressed tables, the semantic actions and the public API
//! (`parse<Start>`, `tryParse<Start>`, `start<Start>`, `tokenize`, `toSexp`, ...). It type-checks
//! with `tsc --strict --noUncheckedIndexedAccess --erasableSyntaxOnly` against the ES2022 library
//! alone, so it also runs with `node --experimental-strip-types`.
//!
//! Where to add things:
//! - a built-in function: `FnGen::builtin` (the expression of a call), and its helper, if any, in
//!   the runtime's "Built-in functions" section;
//! - a binary operator: `FnGen::binary` (`TExprKind::Binary`); a unary one: `TExprKind::Unary` in `FnGen::expr`;
//! - a list operation: arrays, and the linked lists of `Names::linked`;
//! - a type: `Names::ts` (the annotation), `Emitter::sx` (S-expressions) and `FnGen::pat` (patterns).

use super::{camel_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::{assign_arms, tail_arms, Arm, Body, Tail};
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert, LexTarget};
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

pub mod style;

const RUNTIME: &str = include_str!("runtime.ts");

/// Stands for the string table `$S` in the output until it is complete
const STRS_MARK: &str = "\u{0}STRS\u{0}\n";

/// Reserved words of JavaScript / TypeScript, and globals the generated code uses
const KEYWORDS: &[&str] = &[
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "enum", "export", "extends",
    "false", "finally", "for", "function", "if", "import", "in", "instanceof", "new", "null", "return", "super", "switch", "this",
    "throw", "true", "try", "typeof", "var", "void", "while", "with", "yield", "let", "static", "implements", "interface", "package",
    "private", "protected", "public", "await", "arguments", "eval", "undefined", "NaN", "Infinity", "BigInt", "String", "Number",
    "Array", "Object", "Math", "Error", "Symbol", "Map", "Set", "JSON",
];

/// Names to avoid for types and constructors: TypeScript's built-in types and the runtime's public names
const RESERVED: &[&str] = &[
    "Boolean", "Date", "Function", "Promise", "RegExp", "Record", "Partial", "Readonly", "ReadonlyArray", "Iterable", "Uint8Array",
    "Int32Array", "PersistentMap", "Pos", "Loc", "START_POS", "NO_LOC", "Unit", "Some", "SyntaxErrorInfo", "ParseError", "ActionError", "Level",
    "DiagnosticInfo", "Report", "ParseResult", "Token", "TokenKind", "Element", "Item", "Env", "Checkpoint", "InputNeeded", "Shifting",
    "AboutToReduce", "HandlingError", "Accepted", "Rejected", "Externs", "ParseOptions", "DIAGNOSTICS", "SyntaxError",
];

/// Constructs the TypeScript backend cannot represent: none.
pub fn unsupported(c: &Checked, _g: &Grammar) -> Vec<String> {
    super::effects_unsupported(c, "TypeScript")
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let names = Names::new(c, g);
    let mut e = Emitter { c, g, v, n: &names, out: String::new(), strs: Vec::new(), str_index: HashMap::new() };
    e.emit_all();
    let strs = e.strs_definition();
    let out = e.out.replacen(STRS_MARK, &strs, 1);
    OutputFile { path: format!("{}.ts", super::snake_case(&c.name)), contents: out }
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
    /// TypeId -> type name
    ty: Vec<String>,
    kinds: Vec<Kind>,
    /// (TypeId, constructor) -> interface and constructor function (non-enum variants)
    ctor: HashMap<(TypeId, usize), String>,
    term: Vec<String>,
    /// Interface of the feature settings (`Features`), and the type of each enumerated feature
    features: String,
    feature_enum: Vec<String>,
    /// Class of the diagnostics' levels (`Levels`), when the spec declares diagnostics
    levels: String,
    /// Exported value names (functions), to keep the start rules' functions distinct
    values: HashSet<String>,
    /// The list types that are linked lists (`$List`)
    linked: HashSet<Ty>,
}

/// The list types whose values stay in the module: those that are not part of the value of a rule or a
/// token, of a diagnostic, or of a type of an extern. They are linked lists, whose rest is there and
/// to which an element is prepended in constant time. All others are arrays, as the user of the
/// parser sees them, and `[x, ..xs]` and the rest of a list copy those.
fn linked_lists(c: &Checked, g: &Grammar) -> HashSet<Ty> {
    let closure = |mut todo: Vec<Ty>| {
        let mut seen = HashSet::new();
        while let Some(t) = todo.pop() {
            if !seen.contains(&t) {
                todo.extend(t.parts(&c.types));
                seen.insert(t);
            }
        }
        seen
    };
    // All types in the module, but those of `SyntaxError` only if the spec uses it
    let error = Ty::Named(c.syntax_error_type);
    let mut all: Vec<Ty> = (0..c.types.decls.len()).map(|i| Ty::Named(TypeId(i as u32))).filter(|t| *t != error).collect();
    all.extend(c.funs.iter().flat_map(|f| f.params.iter().map(|(_, t)| t.clone())));
    let mut exprs: Vec<&TExpr> = c.funs.iter().map(|f| &f.body).chain(c.rules.iter().flat_map(|r| r.alts.iter().map(|a| &a.action))).collect();
    while let Some(e) = exprs.pop() {
        all.push(e.ty.clone());
        exprs.extend(e.children());
    }
    let mut all = closure(all);

    let mut public: Vec<Ty> = g.nonterms.iter().map(|n| n.ty.clone()).chain(c.tokens.iter().map(|t| t.ty.clone())).collect();
    for r in &c.rules {
        public.push(r.ty.clone());
        public.extend(r.alts.iter().flat_map(|a| a.items.iter().map(|i| i.ty.clone())));
    }
    public.extend(c.externs.iter().flat_map(|x| x.params.iter().chain([&x.ret]).cloned()));
    public.extend(c.diagnostic_type.map(Ty::Named));
    if all.contains(&error) {
        public.push(error);
    }
    let public = closure(public);
    all.retain(|t| matches!(t, Ty::List(_)) && !public.contains(t));
    all
}

impl Names {
    fn new(c: &Checked, g: &Grammar) -> Names {
        let mut taken: HashSet<String> = RESERVED.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        let mut claim = |base: String| {
            let mut cand = base.clone();
            while taken.contains(&cand) {
                cand.push('_');
            }
            taken.insert(cand.clone());
            cand
        };
        let mut ty = Vec::new();
        let mut kinds = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if TypeId(i as u32) == c.syntax_error_type {
                ty.push("SyntaxErrorInfo".to_string());
                kinds.push(Kind::SyntaxError);
                continue;
            }
            kinds.push(match &d.kind {
                TypeKind::Variant(_) if d.is_enum() => Kind::Enum,
                TypeKind::Variant(_) => Kind::Variant,
                TypeKind::Record(_) => Kind::Record,
                TypeKind::Pending => Kind::Pending,
            });
            ty.push(claim(camel_case(&d.name)));
        }
        let mut ctor = HashMap::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if let TypeKind::Variant(cs) = &d.kind {
                if d.is_enum() {
                    continue;
                }
                for (k, ct) in cs.iter().enumerate() {
                    ctor.insert((TypeId(i as u32), k), claim(ct.name.clone()));
                }
            }
        }
        let (mut features, mut feature_enum) = (String::new(), Vec::new());
        if !c.features.is_empty() {
            features = claim("Features".into());
            for f in &c.features {
                feature_enum.push(if f.is_bool() { String::new() } else { claim(camel_case(&f.name)) });
            }
        }
        let levels = if c.diagnostics.is_empty() { String::new() } else { claim("Levels".into()) };
        let term = terminal_idents(g, c);
        let values = ["tokenize", "toSexp", "diagnosticInfo"].iter().map(|s| s.to_string()).collect();
        Names { ty, kinds, ctor, term, features, feature_enum, levels, values, linked: linked_lists(c, g) }
    }

    fn kind(&self, id: TypeId) -> Kind {
        self.kinds[id.0 as usize]
    }

    /// A property name: `tag` is the discriminant of variants and records
    fn field(name: &str) -> String {
        if name == "tag" {
            "tag_".into()
        } else {
            name.to_string()
        }
    }

    /// Field names of a constructor (declaration order).
    fn ctor_fields(c: &Checked, ty: TypeId, k: usize) -> Vec<String> {
        match &c.types.ctor(ty, k).payload {
            Payload::None => vec![],
            Payload::Tuple(ts) => (0..ts.len()).map(|i| format!("_{}", i)).collect(),
            Payload::Record(fs) => fs.iter().map(|f| Self::field(&f.name)).collect(),
        }
    }

    /// Name of the automatic location field: none if the constructor has its own `loc: loc`
    fn auto_loc(c: &Checked, ty: TypeId, k: usize) -> Option<String> {
        if let Payload::Record(fs) = &c.types.ctor(ty, k).payload {
            if let Some(f) = fs.iter().find(|f| f.name == "loc") {
                return if f.ty == Ty::Loc { None } else { Some("loc_".into()) };
            }
        }
        Some("loc".into())
    }

    /// The field holding a constructor's location
    fn loc_field(c: &Checked, ty: TypeId, k: usize) -> String {
        Self::auto_loc(c, ty, k).unwrap_or_else(|| "loc".into())
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        c.types.record_fields(ty).unwrap().iter().map(|f| Self::field(&f.name)).collect()
    }

    /// The TypeScript type of a Pact type
    fn ts(&self, t: &Ty) -> String {
        match t {
            Ty::List(x) if self.linked.contains(t) => format!("$List<{}>", self.ts(x)),
            Ty::Int => "bigint".into(),
            Ty::Float => "number".into(),
            Ty::Bool => "boolean".into(),
            Ty::String => "string".into(),
            Ty::Loc => "Loc".into(),
            Ty::Unit => "Unit".into(),
            Ty::Named(id) => self.ty[id.0 as usize].clone(),
            Ty::List(x) => {
                let e = self.ts(x);
                if e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    format!("readonly {}[]", e)
                } else {
                    format!("ReadonlyArray<{}>", e)
                }
            }
            Ty::Option(x) if wrapped(x) => format!("Some<{}> | null", self.ts(x)),
            Ty::Option(x) => format!("{} | null", self.ts(x)),
            Ty::Tuple(ts) => format!("readonly [{}]", ts.iter().map(|t| self.ts(t)).collect::<Vec<_>>().join(", ")),
            Ty::Map(k, v) => format!("PersistentMap<{}, {}>", self.ts(k), self.ts(v)),
            Ty::Var(_) | Ty::Error => "unknown".into(),
        }
    }
}

/// Whether `Some(x)` of an option of `x`'s type is `{ some: x }`: when `x` may itself be null
fn wrapped(x: &Ty) -> bool {
    matches!(x, Ty::Option(_))
}

pub fn ts_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn ts_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    format!("{:?}", f)
}

fn is_simple(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

// ---------------- Whole file ----------------

struct Emitter<'a> {
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    n: &'a Names,
    out: String,
    /// The strings the tables refer to (`$S`)
    strs: Vec<String>,
    str_index: HashMap<String, usize>,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    fn str_id(&mut self, s: &str) -> i64 {
        if let Some(&i) = self.str_index.get(s) {
            return i as i64;
        }
        self.strs.push(s.to_string());
        self.str_index.insert(s.to_string(), self.strs.len() - 1);
        (self.strs.len() - 1) as i64
    }

    fn strs_definition(&self) -> String {
        let mut o = String::from("// Strings of the tables, which refer to them by index\nconst $S: readonly string[] = [\n");
        for s in &self.strs {
            let _ = writeln!(o, "  {},", ts_str(s));
        }
        o.push_str("];\n\n");
        o
    }

    /// A table of ints as a string for `$ints` (base64 of zlib-compressed little-endian int32), in
    /// a template literal broken into lines
    fn blob(data: &[i64]) -> String {
        let bytes: Vec<u8> = data.iter().flat_map(|&x| i32::try_from(x).expect("table entry out of range").to_le_bytes()).collect();
        let b64 = super::python::deflate::base64(&super::python::deflate::zlib(&bytes));
        let lines: Vec<&str> = b64.as_bytes().chunks(120).map(|c| std::str::from_utf8(c).unwrap()).collect();
        format!("`{}`", lines.join("\n"))
    }

    fn emit_all(&mut self) {
        let c = self.c;
        self.line(format!("// {} parser. Generated by polyacc; do not edit.", c.name));
        self.line("/* eslint-disable */");
        self.line("");
        self.out.push_str(RUNTIME);
        self.line("");
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.helpers();
        self.actions_and_tables();
        self.lexer();
        self.sexp();
        self.api();
    }

    fn token_kinds(&mut self) {
        self.line("/** Terminal numbers (`Token.kind`). */");
        self.line("export const TokenKind = {");
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = &self.g.terminals[i].name;
            self.line(format!("  {}: {}, // {}", name, i, disp));
        }
        self.line("} as const;");
        self.line("export type TokenKind = (typeof TokenKind)[keyof typeof TokenKind];");
        self.line("");
    }

    fn types(&mut self) {
        let c = self.c;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type {
                continue;
            }
            let name = self.n.ty[i].clone();
            match &d.kind {
                TypeKind::Variant(cs) if d.is_enum() => {
                    let vs: Vec<String> = cs.iter().map(|ct| ts_str(&ct.name)).collect();
                    self.line(format!("/** The enum `{}`. */", d.name));
                    self.line(format!("export type {} = {};", name, vs.join(" | ")));
                    let ord: Vec<String> = cs.iter().enumerate().map(|(k, ct)| format!("{}: {}", ts_str(&ct.name), k)).collect();
                    self.line(format!("const $ORD_{}: {{ readonly [k in {}]: number }} = {{ {} }};", i, name, ord.join(", ")));
                    self.line(format!("function $cmpEnum_{}(a: {}, b: {}): number {{", i, name, name));
                    self.line(format!("  return $ORD_{}[a] - $ORD_{}[b];", i, i));
                    self.line("}");
                    self.line("");
                }
                TypeKind::Variant(cs) => {
                    let alts: Vec<String> = (0..cs.len()).map(|k| self.n.ctor[&(id, k)].clone()).collect();
                    self.line(format!("/** The variant type `{}` (discriminated by `tag`). */", d.name));
                    self.line(format!("export type {} = {};", name, alts.join(" | ")));
                    self.line("");
                    for (k, ct) in cs.iter().enumerate() {
                        let cn = self.n.ctor[&(id, k)].clone();
                        let fields = Names::ctor_fields(c, id, k);
                        let tys = ct.payload.tys();
                        let auto = Names::auto_loc(c, id, k);
                        self.line(format!("/** The constructor `{}` of `{}`. */", ct.name, d.name));
                        self.line(format!("export interface {} {{", cn));
                        self.line(format!("  readonly tag: {};", ts_str(&ct.name)));
                        for (f, t) in fields.iter().zip(&tys) {
                            self.line(format!("  readonly {}: {};", f, self.n.ts(t)));
                        }
                        if let Some(lf) = &auto {
                            self.line("  /** Where the value was built (not compared by toSexp) */");
                            self.line(format!("  readonly {}: Loc;", lf));
                        }
                        self.line("}");
                        self.line("");
                        let mut params: Vec<String> = fields.iter().zip(&tys).map(|(f, t)| format!("{}: {}", param(f), self.n.ts(t))).collect();
                        let mut props: Vec<String> = fields.iter().map(|f| prop(f)).collect();
                        if let Some(lf) = &auto {
                            params.push(format!("{}: Loc = NO_LOC", param(lf)));
                            props.push(prop(lf));
                        }
                        self.line(format!("export function {}({}): {} {{", cn, params.join(", "), cn));
                        let body = std::iter::once(format!("tag: {}", ts_str(&ct.name))).chain(props).collect::<Vec<_>>();
                        self.line(format!("  return {{ {} }};", body.join(", ")));
                        self.line("}");
                        self.line("");
                    }
                }
                TypeKind::Record(fs) => {
                    let fields = Names::record_fields(c, id);
                    self.line(format!("/** The record type `{}`. */", d.name));
                    self.line(format!("export interface {} {{", name));
                    self.line(format!("  readonly tag: {};", ts_str(&d.name)));
                    for (f, fd) in fields.iter().zip(fs) {
                        self.line(format!("  readonly {}: {};", f, self.n.ts(&fd.ty)));
                    }
                    self.line("}");
                    self.line("");
                    let params: Vec<String> = fields.iter().zip(fs).map(|(f, fd)| format!("{}: {}", param(f), self.n.ts(&fd.ty))).collect();
                    let props: Vec<String> = std::iter::once(format!("tag: {}", ts_str(&d.name))).chain(fields.iter().map(|f| prop(f))).collect();
                    self.line(format!("export function {}({}): {} {{", name, params.join(", "), name));
                    self.line(format!("  return {{ {} }};", props.join(", ")));
                    self.line("}");
                    self.line("");
                }
                TypeKind::Pending => {}
            }
        }
    }

    /// `$loc_<T>` and `$at_<T>` for each variant type: a value's location, and the value with another
    fn helpers(&mut self) {
        let c = self.c;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let TypeKind::Variant(cs) = &d.kind else { continue };
            if self.n.kind(id) != Kind::Variant {
                continue;
            }
            let name = self.n.ty[i].clone();
            let lfs: Vec<String> = (0..cs.len()).map(|k| Names::loc_field(c, id, k)).collect();
            self.line(format!("function $loc_{}(x: {}): Loc {{", i, name));
            if lfs.iter().all(|f| f == "loc") {
                self.line("  return x.loc;");
            } else {
                self.line("  switch (x.tag) {");
                for (ct, f) in cs.iter().zip(&lfs) {
                    self.line(format!("    case {}:", ts_str(&ct.name)));
                    self.line(format!("      return x.{};", f));
                }
                self.line("  }");
            }
            self.line("}");
            self.line("");
            self.line(format!("function $at_{}(x: {}, l: Loc): {} {{", i, name, name));
            if lfs.iter().all(|f| f == "loc") {
                self.line("  return { ...x, loc: l };");
            } else {
                self.line("  switch (x.tag) {");
                for (ct, f) in cs.iter().zip(&lfs) {
                    self.line(format!("    case {}:", ts_str(&ct.name)));
                    self.line(format!("      return {{ ...x, {}: l }};", f));
                }
                self.line("  }");
            }
            self.line("}");
            self.line("");
        }
    }

    fn externs(&mut self) {
        let c = self.c;
        if c.externs.is_empty() {
            return;
        }
        self.line("/**");
        self.line(" * The spec's `extern` declarations, implemented by the user and passed to the parser. An");
        self.line(" * implementation may throw ActionError to report an error at the rule being reduced.");
        self.line(" */");
        self.line("export interface Externs {");
        for x in &c.externs {
            let ps: Vec<String> = x.params.iter().enumerate().map(|(i, t)| format!("a{}: {}", i, self.n.ts(t))).collect();
            self.line(format!("  {}({}): {};", x.name, ps.join(", "), self.n.ts(&x.ret)));
        }
        self.line("}");
        self.line("");
    }

    /// `DIAGNOSTICS`, `diagnosticInfo` and `Levels`
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        let dn = self.n.ty[dt.0 as usize].clone();
        self.line("/** The spec's `diagnostic` declarations, in order. */");
        self.line("export const DIAGNOSTICS: readonly DiagnosticInfo[] = [");
        for d in &c.diagnostics {
            self.line(format!("  {{ code: {}, name: {} }},", d.code.as_deref().map_or("null".to_string(), ts_str), ts_str(&d.kebab())));
        }
        self.line("];");
        self.line("");
        let ct = c.types.get(dt);
        let idx: Vec<String> = c.diagnostics.iter().enumerate().map(|(i, d)| format!("{}: {}", ts_str(&ct_name(ct, d.ctor)), i)).collect();
        self.line(format!("const $DIAG_INDEX: {{ readonly [tag: string]: number }} = {{ {} }};", idx.join(", ")));
        self.line("");
        self.line("/** The declaration of a diagnostic: its code and name. */");
        self.line(format!("export function diagnosticInfo(d: {}): DiagnosticInfo {{", dn));
        self.line("  return DIAGNOSTICS[$DIAG_INDEX[d.tag]!]!;");
        self.line("}");
        self.line("");
        let fields: Vec<String> = c
            .diagnostics
            .iter()
            .map(|d| {
                let f = lower_camel(&d.field());
                if f == "get" || f == "set" {
                    format!("{}_", f)
                } else {
                    f
                }
            })
            .collect();
        let st = self.n.levels.clone();
        self.line("/** The level each diagnostic is reported at. null (the default) keeps the level the check gives; \"none\" drops it. */");
        self.line(format!("export class {} {{", st));
        for f in &fields {
            self.line(format!("  {}: Level | null = null;", f));
        }
        self.line("");
        self.line("  /** The level of the diagnostic with this index in DIAGNOSTICS, if it is set. */");
        self.line("  get(index: number): Level | null {");
        self.line("    switch (index) {");
        for (i, f) in fields.iter().enumerate() {
            self.line(format!("      case {}:", i));
            self.line(format!("        return this.{};", f));
        }
        self.line("    }");
        self.line("    return null;");
        self.line("  }");
        self.line("");
        self.line("  /** Set the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`); false if there is none. */");
        self.line("  set(nameOrCode: string, level: Level): boolean {");
        self.line("    switch (nameOrCode) {");
        for (d, f) in c.diagnostics.iter().zip(&fields) {
            self.line(format!("      case {}:", ts_str(&d.kebab())));
            if let Some(code) = &d.code {
                self.line(format!("      case {}:", ts_str(code)));
            }
            self.line(format!("        this.{} = level;", f));
            self.line("        return true;");
        }
        self.line("    }");
        self.line("    return false;");
        self.line("  }");
        self.line("}");
        self.line("");
        self.line(format!("function $levelOf(l: {} | undefined): ((d: unknown) => Level | null) | null {{", st));
        self.line(format!("  return l === undefined ? null : (d) => l.get($DIAG_INDEX[(d as {}).tag]!);", dn));
        self.line("}");
        self.line("");
    }

    /// `Features`, the settings of the spec's `feature` declarations, and the configuration number
    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        for (f, e) in c.features.iter().zip(self.n.feature_enum.clone()) {
            if f.is_bool() {
                continue;
            }
            let vs: Vec<String> = f.values.iter().map(|v| ts_str(v)).collect();
            self.line(format!("/** Values of feature `{}`, in order (the first is the default). */", f.name));
            self.line(format!("export type {} = {};", e, vs.join(" | ")));
            self.line(format!("const $values_{}: readonly {}[] = [{}];", f.name, e, vs.join(", ")));
            self.line("");
        }
        let st = self.n.features.clone();
        self.line("/** Which grammar the parser accepts: the spec's `feature` declarations (absent: off, or the first value). */");
        self.line(format!("export interface {} {{", st));
        for (f, e) in c.features.iter().zip(self.n.feature_enum.clone()) {
            let t = if f.is_bool() { "boolean".to_string() } else { e };
            self.line(format!("  readonly {}?: {};", f.name, t));
        }
        self.line("}");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        self.line(format!("function $config(f: {} | undefined): number {{", st));
        self.line("  let i = 0;");
        for (f, s) in c.features.iter().zip(&strides) {
            if f.is_bool() {
                self.line(format!("  if (f?.{} === true) i += {};", f.name, s));
            } else {
                self.line(format!("  i += Math.max(0, $values_{}.indexOf(f?.{} ?? {})) * {};", f.name, f.name, ts_str(&f.values[0]), s));
            }
        }
        self.line("  return i;");
        self.line("}");
        self.line("");
    }

    /// The spec's `fn` declarations (`$fn_<name>`). They take the externs and the location of the rule
    /// being reduced (where their errors are reported) before their own parameters.
    fn funs(&mut self) {
        for fd in &self.c.funs {
            let mut f = FnGen::new(self.c, self.n);
            let mut params = Vec::new();
            for (p, t) in &fd.params {
                let v = f.fresh(p);
                params.push(format!(", {}: {}", v, self.n.ts(t)));
                f.params.push(v.clone());
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "$loc".into() };
            match &fd.looped {
                Some(l) => {
                    // The rest of an array is a copy: an array that is only walked stays, with an index
                    f.walked = l.walked.iter().zip(&fd.params).map(|(w, (_, t))| *w && !self.n.linked.contains(t)).collect();
                    for (p, _) in f.params.clone().iter().zip(f.walked.clone()).filter(|(_, w)| *w) {
                        let start = f.fresh(&format!("{}$i", p));
                        f.emit(format!("let {} = 0; // where the rest of {} starts", start, p));
                        f.starts.insert(p.clone(), start);
                    }
                    f.emit("for (;;) {");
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
            let rp = if fd.reports { ", $r: $Reporter" } else { "" };
            let _ = writeln!(self.out, "function $fn_{}($x: unknown, $loc: Loc{}{}): {} {{", fd.name, rp, params.concat(), self.n.ts(&fd.ret));
            for l in &f.lines {
                self.out.push_str(l);
                self.out.push('\n');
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
        self.line("const $FNS: readonly $ActionFn[] = [");
        for (p, f) in fns.iter().enumerate() {
            self.line(format!("  {}, // {}", f, g.show_prod(p, None).replace('\n', " ")));
        }
        self.line("];");
        self.line("");
        // Shared by every configuration
        let mut data: Vec<i64> = Vec::new();
        data.extend(g.prods.iter().map(|p| p.lhs as i64));
        data.extend(g.prods.iter().map(|p| p.rhs.len() as i64));
        data.extend(g.prods.iter().map(|p| p.prefer as i64));
        for i in 0..g.terminals.len() {
            let name = if i == 0 { "end of input".to_string() } else { g.terminals[i].name.clone() };
            data.push(self.str_id(&name));
        }
        for x in crate::backend::nonterm_names(self.c, g) {
            data.push(self.str_id(&x));
        }
        for pr in &g.prods {
            data.push(self.str_id(&g.nonterms[pr.lhs].name));
        }
        for pr in &g.prods {
            for &x in &pr.rhs {
                data.push(self.str_id(g.sym_name(x)));
            }
        }
        let (terms, nts) = crate::backend::repair_tables(self.c, g);
        let terms: Vec<String> = terms.iter().map(|x| x.to_string()).collect();
        let nts: Vec<String> = nts.iter().map(|(n, p)| format!("[{}, {}]", n, p)).collect();
        self.out.push_str(STRS_MARK);
        self.line("let $shared: $Shared | null = null;");
        self.line("function $sh(): $Shared {");
        self.line(format!(
            "  return ($shared ??= $loadShared($ints({}), $S, $FNS, {}, {}, [{}], [{}]));",
            Self::blob(&data),
            g.terminals.len(),
            g.nonterms.len(),
            terms.join(", "),
            nts.join(", ")
        ));
        self.line("}");
        self.line("");
        // One table per configuration, loaded when first used
        let mut blobs = Vec::new();
        for (rg, t) in &self.v.tables {
            let d = self.parse_tables(rg, t);
            blobs.push(Self::blob(&d));
        }
        self.line("const $TABLE_DATA: readonly string[] = [");
        for b in blobs {
            self.line(format!("  {},", b));
        }
        self.line("];");
        self.line(format!("const $TABLES: ($Tables | null)[] = [{}];", vec!["null"; self.v.tables.len()].join(", ")));
        self.line("function $tables(i: number): $Tables {");
        self.line("  return ($TABLES[i] ??= $loadTables($ints($TABLE_DATA[i]!), $S, $sh()));");
        self.line("}");
        if !self.c.features.is_empty() {
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("const $BY_CONFIG: readonly number[] = [{}];", by.join(", ")));
        }
        self.line("");
    }

    /// The ints of the tables of one configuration (see `$loadTables` in the runtime)
    fn parse_tables(&mut self, g: &Grammar, t: &Tables) -> Vec<i64> {
        let n = t.states.len();
        let mut data: Vec<i64> = vec![n as i64];
        for cb in [crate::backend::action_comb(g, t), crate::backend::goto_comb(g, t)] {
            data.extend(cb.base.iter().map(|&b| b as i64));
            data.push(cb.check.len() as i64);
            data.extend(&cb.check);
            data.extend(&cb.value);
        }
        for st in &t.states {
            let sym = match st.kernel.iter().find(|&&(_, d)| d > 0) {
                Some(&(p, d)) => g.sym_name(g.prods[p].rhs[d - 1]),
                None => "",
            };
            data.push(self.str_id(sym));
        }
        let mut ptr = vec![0i64];
        for st in &t.states {
            ptr.push(ptr.last().unwrap() + st.kernel.len() as i64);
        }
        data.extend(ptr);
        for st in &t.states {
            for &(p, d) in &st.kernel {
                data.extend([p as i64, d as i64]);
            }
        }
        let ei = crate::backend::error_info(self.c, g, t);
        for x in &ei.desc {
            data.push(self.str_id(x));
        }
        data.extend(ei.single.iter().map(|&b| b as i64));
        for x in &ei.ctx {
            data.push(self.str_id(x));
        }
        data.extend(ei.bracket.iter().copied());
        for x in &ei.message {
            data.push(self.str_id(x));
        }
        let extra = crate::backend::glr_extra(self.c, t);
        data.push(extra.len() as i64);
        for ((s, k), codes) in extra {
            data.extend([s as i64, k as i64, codes.len() as i64]);
            data.extend(codes);
        }
        data
    }

    /// Emit the action function for a production and return the expression to put in `$FNS`.
    fn production_fn(&mut self, p: usize) -> String {
        let pr = &self.g.prods[p];
        match &pr.action {
            ProdAction::Accept | ProdAction::OptNone | ProdAction::BuilderNil => "$mNone".into(),
            ProdAction::Identity => "$mFirst".into(),
            ProdAction::OptSome => match &self.g.nonterms[pr.lhs].ty {
                Ty::Option(x) if wrapped(x) => "$mSome".into(),
                _ => "$mFirst".into(),
            },
            ProdAction::ListEmpty => "$mEmpty".into(),
            ProdAction::ListFreeze => "$mFreeze".into(),
            ProdAction::BuilderSingle => "$mSingle".into(),
            ProdAction::BuilderCons { list, elem } => format!("$mCons({}, {})", list, elem),
            ProdAction::User(ua) => {
                // `{ x }` with x the first symbol (and no inlined rule, whose action would run first):
                // the parsing loop keeps the value without a call
                let alt = &self.c.rules[ua.rule].alts[ua.alt];
                if ua.slots.iter().all(|s| matches!(s, SlotSrc::Rhs(_))) {
                    if let TExprKind::Var(VarRef::Slot(i)) = &alt.action.kind {
                        if ua.slots[*i] == SlotSrc::Rhs(0) {
                            return "$mFirst".into();
                        }
                    }
                }
                let name = format!("$a{}", p);
                let rule = &self.c.rules[ua.rule];
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "$loc".into());
                let _ = writeln!(self.out, "// {}", self.g.show_prod(p, None).replace('\n', " "));
                let _ = writeln!(self.out, "function {}($v: readonly unknown[], $l: readonly Loc[], $loc: Loc, $x: unknown): {} {{", name, self.n.ts(&rule.ty));
                for l in &f.lines {
                    self.out.push_str(l);
                    self.out.push('\n');
                }
                let _ = writeln!(self.out, "  return {};", r);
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
        let mut loads = Vec::new();
        for l in &c.lexers {
            loads.push(self.lexer_tables(l));
        }
        self.line(format!("const $LEXERS: ($LexTables | null)[] = [{}];", vec!["null"; loads.len()].join(", ")));
        self.line("function $lexer(i: number): $LexTables {");
        self.line("  switch (i) {");
        for (i, l) in loads.iter().enumerate() {
            self.line(format!("    case {}:", i));
            self.line(format!("      return ($LEXERS[{}] ??= {});", i, l));
        }
        self.line("  }");
        self.line("  return $unreachable();");
        self.line("}");
        if c.tokens_vary {
            let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("const $LEX_BY_CONFIG: readonly number[] = [{}];", by.join(", ")));
        }
        self.line("");
    }

    /// The expression that loads a lexer (see `$loadLexer` in the runtime)
    fn lexer_tables(&mut self, l: &crate::elab::LexerInfo) -> String {
        let d = &l.dfa;
        let mut data: Vec<i64> = d.byte_class.iter().map(|&c| c as i64).collect();
        for row in &d.trans {
            data.extend(row.iter().map(|t| t.map_or(-1, |t| t as i64)));
        }
        data.extend(d.accept.iter().map(|a| match a.map(|p| l.targets[p]) {
            None => -1,
            Some(LexTarget::Skip(_)) => -2,
            Some(LexTarget::Token(k)) => (k + FIRST_TOKEN) as i64,
        }));
        let mut convs = Vec::new();
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let conv = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "(s) => s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "(s, l) => $intOfString(s, l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "(s, l) => $floatOfString(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Extern(i)) => format!("(s, _l, x) => (x as Externs).{}(s)", self.c.externs[i].name),
            };
            convs.push(format!("{}: {}", k + FIRST_TOKEN, conv));
        }
        format!("$loadLexer($ints({}), {}, {}, {{ {} }})", Self::blob(&data), d.trans.len(), d.num_classes, convs.join(", "))
    }

    // ---------------- S-expressions ----------------

    /// The expression computing the S-expression of `acc` (of type `t`). `depth` keeps lambda parameters distinct.
    fn sx(&self, t: &Ty, acc: &str, depth: usize) -> String {
        match t {
            Ty::Int => format!("{}.toString()", acc),
            Ty::Float => format!("$sexpFloat({})", acc),
            Ty::Bool => format!("({} ? \"true\" : \"false\")", acc),
            Ty::String => format!("$sexpStr({})", acc),
            Ty::Unit => "\"()\"".into(),
            Ty::Loc => format!("$sexpLoc({})", acc),
            Ty::Named(id) if self.n.kind(*id) == Kind::SyntaxError => format!("$sexpSyntaxError({})", acc),
            Ty::Named(id) => format!("$sx_{}({})", id.0, acc),
            Ty::List(x) => {
                let p = format!("e{}", depth);
                let acc = if self.n.linked.contains(t) { format!("$toArray({})", acc) } else { acc.to_string() };
                format!("$sexpList({}, ({}: {}) => {})", acc, p, self.n.ts(x), self.sx(x, &p, depth + 1))
            }
            Ty::Option(x) => {
                let inner = if wrapped(x) { format!("{}!.some", acc) } else { format!("{}!", acc) };
                format!("({} === null ? \"None\" : \"(Some \" + {} + \")\")", acc, self.sx(x, &inner, depth + 1))
            }
            Ty::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().enumerate().map(|(i, t)| self.sx(t, &format!("{}[{}]", acc, i), depth + 1)).collect();
                format!("(\"#(\" + {} + \")\")", parts.join(" + \" \" + "))
            }
            Ty::Map(k, v) => {
                let cmp = match &**k {
                    Ty::Int => "$cmpInt".to_string(),
                    Ty::Bool => "$cmpBool".to_string(),
                    Ty::String => "$cmpStr".to_string(),
                    Ty::Named(id) => format!("$cmpEnum_{}", id.0),
                    _ => unreachable!("map key of type {:?}", k),
                };
                let (pk, pv) = (format!("k{}", depth), format!("v{}", depth));
                format!(
                    "$sexpMap({}, {}, ({}: {}) => {}, ({}: {}) => {})",
                    acc,
                    cmp,
                    pk,
                    self.n.ts(k),
                    self.sx(k, &pk, depth + 1),
                    pv,
                    self.n.ts(v),
                    self.sx(v, &pv, depth + 1)
                )
            }
            Ty::Var(_) | Ty::Error => "\"?\"".into(),
        }
    }

    fn sexp(&mut self) {
        let c = self.c;
        let mut by_tag: Vec<String> = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let name = self.n.ty[i].clone();
            match (&d.kind, self.n.kind(id)) {
                (_, Kind::SyntaxError | Kind::Pending) => continue,
                (TypeKind::Variant(_), Kind::Enum) => {
                    self.line(format!("function $sx_{}(v: {}): string {{", i, name));
                    self.line("  return v;");
                    self.line("}");
                }
                (TypeKind::Variant(cs), _) => {
                    self.line(format!("function $sx_{}(v: {}): string {{", i, name));
                    self.line("  switch (v.tag) {");
                    for (k, ct) in cs.iter().enumerate() {
                        self.line(format!("    case {}:", ts_str(&ct.name)));
                        let fields = Names::ctor_fields(c, id, k);
                        let mut parts = vec![ts_str(&ct.name)];
                        for (j, (f, fty)) in fields.iter().zip(ct.payload.tys()).enumerate() {
                            let s = self.sx(&fty, &format!("v.{}", f), 0);
                            match &ct.payload {
                                Payload::Record(fs) => parts.push(format!("{} + {}", ts_str(&format!(":{} ", fs[j].name)), s)),
                                _ => parts.push(s),
                            }
                        }
                        self.line(format!("      return $sexpNode([{}]);", parts.join(", ")));
                        by_tag.push(format!("  {}: $sx_{} as (v: never) => string,", ts_str(&ct.name), i));
                    }
                    self.line("  }");
                    self.line("}");
                }
                (TypeKind::Record(fs), _) => {
                    self.line(format!("function $sx_{}(v: {}): string {{", i, name));
                    let mut parts = vec![ts_str(&d.name)];
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        parts.push(format!("{} + {}", ts_str(&format!(":{} ", fd.name)), self.sx(&fd.ty, &format!("v.{}", f), 0)));
                    }
                    self.line(format!("  return \"{{\" + [{}].join(\" \") + \"}}\";", parts.join(", ")));
                    self.line("}");
                    by_tag.push(format!("  {}: $sx_{} as (v: never) => string,", ts_str(&d.name), i));
                }
                _ => continue,
            }
            self.line("");
        }
        self.line("const $SEXP_BY_TAG: { readonly [tag: string]: (v: never) => string } = {");
        for l in by_tag {
            self.line(l);
        }
        self.line("};");
        self.line("");
        self.line("/**");
        self.line(" * The canonical S-expression of a value (automatic locations are left out), inferred from the");
        self.line(" * value itself: variants, records, errors, primitives, locations and arrays (as lists). Enum");
        self.line(" * values are strings to it; `toSexp<Start>` knows the type of a start rule's value.");
        self.line(" */");
        self.line("export function toSexp(v: unknown): string {");
        self.line("  if (v === null) return \"None\";");
        self.line("  if (v === undefined) return \"()\";");
        self.line("  switch (typeof v) {");
        self.line("    case \"bigint\":");
        self.line("      return v.toString();");
        self.line("    case \"number\":");
        self.line("      return $sexpFloat(v);");
        self.line("    case \"boolean\":");
        self.line("      return v ? \"true\" : \"false\";");
        self.line("    case \"string\":");
        self.line("      return $sexpStr(v);");
        self.line("  }");
        self.line("  if (v instanceof Loc) return $sexpLoc(v);");
        self.line("  if (Array.isArray(v)) return $sexpList(v as unknown[], toSexp);");
        self.line("  if (v instanceof PersistentMap) return $sexpMap(v as PersistentMap<unknown, unknown>, $cmpKey, toSexp, toSexp);");
        self.line("  const tag = (v as { tag?: unknown }).tag;");
        self.line("  if (tag === \"SyntaxError\") return $sexpSyntaxError(v as SyntaxErrorInfo);");
        self.line("  const f = typeof tag === \"string\" ? $SEXP_BY_TAG[tag] : undefined;");
        self.line("  if (f !== undefined) return f(v as never);");
        self.line("  if (typeof v === \"object\" && \"some\" in v) return \"(Some \" + toSexp(v.some) + \")\";");
        self.line("  throw new Error(\"toSexp: unsupported value\");");
        self.line("}");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let multi = !c.features.is_empty();
        let diags = !self.n.levels.is_empty();
        let has_opts = multi || diags;
        if has_opts {
            self.line("/** Options of the parse functions (`tokenize` and `start*` read only the features). */");
            self.line("export interface ParseOptions {");
            if multi {
                self.line(format!("  readonly features?: {};", self.n.features));
            }
            if diags {
                self.line(format!("  readonly levels?: {};", self.n.levels));
            }
            self.line("}");
            self.line("");
        }
        let ext_param = if has_ext { ", externs: Externs" } else { "" };
        let opt_param = if has_opts { ", options: ParseOptions = {}" } else { "" };
        let ext_arg = if has_ext { "externs" } else { "null" };
        let tables = if multi { "$tables($BY_CONFIG[$config(options.features)]!)" } else { "$tables(0)" };
        let lex = if c.tokens_vary { "$lexer($LEX_BY_CONFIG[$config(options.features)]!)" } else { "$lexer(0)" };
        let level_of = if diags { "$levelOf(options.levels)" } else { "null" };
        let dty = match c.diagnostic_type {
            Some(dt) => self.n.ty[dt.0 as usize].clone(),
            None => "unknown".into(),
        };
        if !c.lexers.is_empty() {
            let params = format!("text: string{}{}", ext_param, if c.tokens_vary { opt_param } else { "" });
            self.line("/** Split the input into tokens with the generated lexer. The last token is EOF; lexical errors are ERROR tokens. */");
            self.line(format!("export function tokenize({}): Token[] {{", params));
            self.line(format!("  return $lex({}, text, {});", lex, ext_arg));
            self.line("}");
            self.line("");
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.n.ts(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let mut base = camel_case(&r.name);
            if base.is_empty() {
                base = "Start".into();
            }
            let fnames = |b: &str| ["parse", "tryParse", "start", "check", "toSexp"].map(|p| format!("{}{}", p, b));
            while fnames(&base).iter().any(|f| self.n.values.contains(f)) {
                base.push('_');
            }
            let check = r.check.map(|f| format!("$fn_{} as $CheckFn", c.funs[f].name));
            let (run, run_recover) = if c.glr { ("$glrRun", "$glrRunRecover") } else { ("$run", "$runRecover") };
            let result = format!("ParseResult<{}, {}>", ret, dty);
            let strict = |toks: &str| {
                let e = format!("{}({}, {}, {}, {}) as {}", run, tables, state, toks, ext_arg, ret);
                match &check {
                    Some(f) => format!("$check({}, {}, {}, {})", f, ext_arg, e, level_of),
                    None => e,
                }
            };
            let recover = |toks: &str| {
                let e = format!("{}<{}, {}>({}, {}, {}, {})", run_recover, ret, dty, tables, state, toks, ext_arg);
                match &check {
                    Some(f) => format!("$checkResult({}, {}, {}, {})", f, ext_arg, e, level_of),
                    None => e,
                }
            };
            if !c.lexers.is_empty() {
                let lexed = format!("$lex({}, text, {})", lex, ext_arg);
                self.line(format!("/** Parse the whole input as `{}`. Throws ParseError at the first error. */", r.name));
                self.line(format!("export function parse{}(text: string{}{}): {} {{", base, ext_param, opt_param, ret));
                self.line(format!("  return {};", strict(&lexed)));
                self.line("}");
                self.line("");
                self.line(format!("/** Parse the whole input as `{}` with error recovery. Never throws ParseError. */", r.name));
                self.line(format!("export function tryParse{}(text: string{}{}): {} {{", base, ext_param, opt_param, result));
                self.line(format!("  return {};", recover(&lexed)));
                self.line("}");
                self.line("");
            }
            self.line("/** Parse a token sequence produced by an external lexer. It must end with EOF (kind 0). */");
            self.line(format!("export function parse{}Tokens(tokens: Iterable<Token>{}{}): {} {{", base, ext_param, opt_param, ret));
            self.line(format!("  return {};", strict("tokens")));
            self.line("}");
            self.line("");
            self.line("/** Parse a token sequence with error recovery. Tokens of kind ERROR are reported as errors. */");
            self.line(format!("export function tryParse{}Tokens(tokens: Iterable<Token>{}{}): {} {{", base, ext_param, opt_param, result));
            self.line(format!("  return {};", recover("tokens")));
            self.line("}");
            self.line("");
            if let Some(f) = &check {
                let lp = if diags { format!(", levels?: {}", self.n.levels) } else { String::new() };
                let lo = if diags { "$levelOf(levels)" } else { "null" };
                self.line(format!("/** What `#[check]` reports on a value of `{}`, in order; an error thrown by the check (`fail`) is the last report. */", r.name));
                self.line(format!("export function check{}(value: {}{}{}): readonly Report<{}>[] {{", base, ret, ext_param, lp, dty));
                self.line(format!("  return $runCheck<{}>({}, {}, value, {});", dty, f, ext_arg, lo));
                self.line("}");
                self.line("");
            }
            if !c.glr {
                let sp = format!("{}{}", ext_param, if multi { ", options: ParseOptions = {}" } else { "" });
                self.line("/** Entry point of the checkpoint API. */");
                self.line(format!("export function start{}({}): InputNeeded<{}> {{", base, sp.trim_start_matches(", "), ret));
                self.line(format!("  return $start<{}>({}, {}, {});", ret, tables, state, ext_arg));
                self.line("}");
                self.line("");
            }
            self.line(format!("/** The canonical S-expression of a `{}` value (a top-level option is shown as its value). */", r.name));
            self.line(format!("export function toSexp{}(v: {}): string {{", base, ret));
            match &r.ty {
                Ty::Option(x) => {
                    let inner = if wrapped(x) { "v!.some" } else { "v!" };
                    self.line(format!("  return v === null ? \"None\" : {};", self.sx(x, inner, 0)));
                }
                t => self.line(format!("  return {};", self.sx(t, "v", 0))),
            }
            self.line("}");
            self.line("");
        }
    }
}

/// The name of a constructor of a type declaration
fn ct_name(d: &crate::elab::types::TypeDecl, k: usize) -> String {
    match &d.kind {
        TypeKind::Variant(cs) => cs[k].name.clone(),
        _ => unreachable!(),
    }
}

/// A parameter name for a field: reserved words get `_`
fn param(f: &str) -> String {
    if KEYWORDS.contains(&f) {
        format!("{}_", f)
    } else {
        f.to_string()
    }
}

/// The shorthand property of a parameter (`f` or `case: case_`)
fn prop(f: &str) -> String {
    let p = param(f);
    if p == f {
        p
    } else {
        format!("{}: {}", f, p)
    }
}

fn lower_camel(s: &str) -> String {
    let c = camel_case(s);
    let mut it = c.chars();
    match it.next() {
        Some(f) => f.to_ascii_lowercase().to_string() + it.as_str(),
        None => c,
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
    /// The parameters that are only walked, and the lists that are walked: from where on (a variable)
    /// the list in this variable counts
    walked: Vec<bool>,
    starts: HashMap<String, String>,
    /// Where the rest of a walked list, in this variable or this expression, starts in it
    rests: HashMap<String, String>,
    /// Labels of guarded `match`es
    labels: usize,
}

impl<'a> FnGen<'a> {
    fn new(c: &'a Checked, n: &'a Names) -> Self {
        let used: HashSet<String> = KEYWORDS.iter().map(|s| s.to_string()).collect();
        FnGen { c, n, lines: vec![], indent: 1, used, scope: vec![], params: vec![], walked: vec![], starts: HashMap::new(), rests: HashMap::new(), labels: 0 }
    }

    fn emit(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("{}{}", "  ".repeat(self.indent), s.as_ref()));
    }

    fn fresh(&mut self, base: &str) -> String {
        let base = if KEYWORDS.contains(&base) { format!("{}_", base) } else { base.to_string() };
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

    fn block(&mut self, f: impl FnOnce(&mut Self) -> String) -> (Vec<String>, String) {
        let saved = std::mem::take(&mut self.lines);
        self.indent += 1;
        let r = f(self);
        self.indent -= 1;
        let body = std::mem::replace(&mut self.lines, saved);
        (body, r)
    }

    /// Bind to a typed temporary unless it is a simple name.
    fn name_of(&mut self, expr: String, ty: &Ty, base: &str) -> String {
        if is_simple(&expr) {
            return expr;
        }
        self.typed(expr, ty, base)
    }

    /// Bind to a typed temporary (which gives literals their type: `["Add"]` is a `readonly Binop[]`).
    fn typed(&mut self, expr: String, ty: &Ty, base: &str) -> String {
        let t = self.fresh(base);
        let ann = self.n.ts(ty);
        self.emit(format!("const {}: {} = {};", t, ann, expr));
        t
    }

    fn user_action(&mut self, ua: &UserAction, loc: String) -> String {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        let mut slot_locs = Vec::new();
        for (i, src) in ua.slots.iter().enumerate() {
            let item = &alt.items[i];
            match src {
                SlotSrc::Rhs(j) => {
                    let get = format!("($v[{}] as {})", j, self.n.ts(&item.ty));
                    match &item.binder {
                        Some(b) => {
                            let v = self.fresh(b);
                            let ann = self.n.ts(&item.ty);
                            self.emit(format!("const {}: {} = $v[{}] as {};", v, ann, j, ann));
                            slots.push(v);
                        }
                        None => slots.push(get),
                    }
                    slot_locs.push(format!("$l[{}]!", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("_loc");
                    self.emit(format!("const {}: Loc = $rangeLoc($l, {}, {}, $loc);", lv, inner.range.0, inner.range.1));
                    let r = self.user_action(inner, lv.clone());
                    let v = self.fresh(item.binder.as_deref().unwrap_or("_inl"));
                    let ann = self.n.ts(&item.ty);
                    self.emit(format!("const {}: {} = {};", v, ann, r));
                    slots.push(v);
                    slot_locs.push(lv);
                }
            }
        }
        let cx = Ctx { slots, slot_locs, loc };
        self.expr(&alt.action, &cx)
    }

    /// The expression of a call of a built-in function on evaluated arguments
    fn builtin(&mut self, b: Builtin, a: &[String], args: &[TExpr], ret: &Ty, loc: &str) -> String {
        match b {
            Builtin::MapEmpty => format!("new {}()", self.n.ts(ret)),
            Builtin::MapGet => match &args[0].ty {
                Ty::Map(_, v) if wrapped(v) => format!("$mapGetW({}, {})", a[0], a[1]),
                _ => format!("$mapGet({}, {})", a[0], a[1]),
            },
            Builtin::MapSet => format!("{}.set({}, {})", a[0], a[1], a[2]),
            Builtin::MapRemove => format!("{}.remove({})", a[0], a[1]),
            Builtin::IntOfString => format!("$intOfString({}, {})", a[0], loc),
            Builtin::FloatOfString => format!("$floatOfString({}, {})", a[0], loc),
            Builtin::StringOfInt => format!("{}.toString()", a[0]),
            Builtin::StringConcat if self.n.linked.contains(&args[0].ty) => format!("$toArray({}).join(\"\")", a[0]),
            Builtin::StringConcat => format!("{}.join(\"\")", a[0]),
            Builtin::ListRev if self.n.linked.contains(ret) => format!("$reverse({})", a[0]),
            Builtin::ListLength if self.n.linked.contains(&args[0].ty) => format!("BigInt({}.n)", a[0]),
            Builtin::ListRev => format!("[...{}].reverse()", a[0]),
            Builtin::ListLength => format!("BigInt({}.length)", a[0]),
            Builtin::Trace => a[0].clone(),
            Builtin::LocOf => match &args[0].ty {
                Ty::Named(id) => format!("$loc_{}({})", id.0, a[0]),
                _ => unreachable!("loc_of of a value that is not a variant"),
            },
            Builtin::At => match &args[1].ty {
                Ty::Named(id) => format!("$at_{}({}, {})", id.0, a[1], a[0]),
                _ => unreachable!("at of a value that is not a variant"),
            },
            Builtin::Chars if self.n.linked.contains(ret) => format!("$list($chars({}))", a[0]),
            Builtin::Chars => format!("$chars({})", a[0]),
            Builtin::CharCode => format!("$charCode({})", a[0]),
            Builtin::CharOf => format!("$charOf({})", a[0]),
        }
    }

    /// A binary operator. `==` / `!=` compare ints, floats, bools, strings and enums, all primitives.
    /// Integer arithmetic is 64-bit and wrapping (`$i64`); `/`, `%` and shifts can fail (§3.5).
    fn binary(&mut self, op: BinOp, a: &TExpr, b: &TExpr, cx: &Ctx) -> String {
        let av = self.expr(a, cx);
        match op {
            BinOp::Eq | BinOp::Ne => {
                let bv = self.expr(b, cx);
                format!("({} {} {})", av, if op == BinOp::Eq { "===" } else { "!==" }, bv)
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let bv = self.expr(b, cx);
                format!("$i64({} {} {})", av, op.spelling(), bv)
            }
            BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr => {
                let bv = self.expr(b, cx);
                let f = match op {
                    BinOp::Div => "$intDiv",
                    BinOp::Rem => "$intRem",
                    BinOp::Shl => "$intShl",
                    _ => "$intShr",
                };
                // A call that may fail: hoisted so errors come in evaluation order
                self.typed(format!("{}({}, {}, {})", f, av, bv, cx.loc), &Ty::Int, "_c")
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let bv = self.expr(b, cx);
                format!("({} {} {})", av, op.spelling(), bv)
            }
            BinOp::And | BinOp::Or => {
                let (bb, bv) = self.block(|s| s.expr(b, cx));
                let o = if op == BinOp::And { "&&" } else { "||" };
                if bb.is_empty() {
                    return format!("({} {} {})", av, o, bv);
                }
                // If the right operand needs statements, express short-circuiting with if
                let r = self.fresh("_r");
                self.emit(format!("let {}: boolean = {};", r, av));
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
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(n)) => self.lookup(n),
            TExprKind::Int(n) => format!("{}n", n),
            TExprKind::Float(f) => ts_float(*f),
            TExprKind::Str(s) => ts_str(s),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "undefined".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                let ct = c.types.ctor(*ty, *ctor);
                if c.types.get(*ty).is_enum() {
                    return ts_str(&ct.name);
                }
                let vals: Vec<String> = args.iter().map(|a| self.expr(a, cx)).collect();
                let mut props = vec![format!("tag: {}", ts_str(&ct.name))];
                for (f, v) in Names::ctor_fields(c, *ty, *ctor).iter().zip(vals) {
                    props.push(format!("{}: {}", f, v));
                }
                if let Some(lf) = Names::auto_loc(c, *ty, *ctor) {
                    props.push(format!("{}: {}", lf, cx.loc));
                }
                let iface = self.n.ctor[&(*ty, *ctor)].clone();
                let o = self.fresh("_o");
                self.emit(format!("const {}: {} = {{ {} }};", o, iface, props.join(", ")));
                o
            }
            TExprKind::Record { ty, fields } => {
                let vals: Vec<String> = fields.iter().map(|f| self.expr(f, cx)).collect();
                let name = if *ty == c.syntax_error_type { "SyntaxError".to_string() } else { c.types.get(*ty).name.clone() };
                let mut props = vec![format!("tag: {}", ts_str(&name))];
                for (f, v) in Names::record_fields(c, *ty).iter().zip(vals) {
                    props.push(format!("{}: {}", f, v));
                }
                let o = self.fresh("_o");
                self.emit(format!("const {}: {} = {{ {} }};", o, self.n.ty[ty.0 as usize], props.join(", ")));
                o
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                let f = &Names::record_fields(c, *ty)[*field];
                if is_simple(&v) {
                    format!("{}.{}", v, f)
                } else {
                    format!("({}).{}", v, f)
                }
            }
            TExprKind::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                self.typed(format!("[{}]", parts.join(", ")), &e.ty, "_t")
            }
            TExprKind::List(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                let list = match self.n.linked.contains(&e.ty) {
                    true if parts.is_empty() => return "$nil".into(),
                    true => format!("$list([{}])", parts.join(", ")),
                    false => format!("[{}]", parts.join(", ")),
                };
                self.typed(list, &e.ty, "_t")
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                let list = if self.n.linked.contains(&e.ty) { format!("$cons({}, {})", hv, tv) } else { format!("[{}, ...{}]", hv, tv) };
                self.typed(list, &e.ty, "_t")
            }
            TExprKind::Append(a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                if e.ty == Ty::String {
                    format!("({} + {})", av, bv)
                } else if self.n.linked.contains(&e.ty) {
                    self.typed(format!("$append({}, {})", av, bv), &e.ty, "_t")
                } else {
                    self.typed(format!("[...{}, ...{}]", av, bv), &e.ty, "_t")
                }
            }
            TExprKind::None => "null".into(),
            TExprKind::Some(x) => {
                let v = self.expr(x, cx);
                if wrapped(&x.ty) {
                    self.typed(format!("{{ some: {} }}", v), &e.ty, "_t")
                } else {
                    v
                }
            }
            TExprKind::Call(Callee::Report(l), args) => {
                // The message and the location are evaluated only if the report is kept
                let d = self.expr(&args[0], cx);
                let d = self.name_of(d, &args[0].ty, "_d");
                let lv = self.fresh("_lv");
                self.emit(format!("const {}: Level = $r.level({}, {});", lv, ts_str(l.name()), d));
                self.emit(format!("if ({} !== \"none\") {{", lv));
                let (body, _) = self.block(|s| {
                    let m = s.expr(&args[1], cx);
                    let at = s.expr(&args[2], cx);
                    s.emit(format!("$r.add({}, {}, {}, {});", lv, d, m, at));
                    String::new()
                });
                self.lines.extend(body);
                self.emit("}");
                "undefined".into()
            }
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                let call = match callee {
                    Callee::Builtin(b) => self.builtin(*b, &a, args, &e.ty, &cx.loc),
                    Callee::Extern(i) => format!("($x as Externs).{}({})", c.externs[*i].name, a.join(", ")),
                    Callee::Fun(i) => format!(
                        "$fn_{}($x, {}{}{})",
                        c.funs[*i].name,
                        cx.loc,
                        if c.funs[*i].reports { ", $r" } else { "" },
                        a.iter().map(|x| format!(", {}", x)).collect::<String>()
                    ),
                    Callee::Op { .. } => unreachable!("refused by `unsupported`"),
                    Callee::Report(_) => unreachable!("reports are generated above"),
                };
                // Hoist calls into statements so they are evaluated left to right
                self.typed(call, &e.ty, "_c")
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
                let (tb, tv) = self.block(|s| s.expr(t, cx));
                let (fb, fv) = self.block(|s| s.expr(f, cx));
                if tb.is_empty() && fb.is_empty() {
                    return format!("({} ? {} : {})", cv, tv, fv);
                }
                let r = self.fresh("_r");
                self.emit(format!("let {}: {};", r, self.n.ts(&e.ty)));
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
                let sv = self.typed(sv, &scrut.ty, "_s");
                let r = self.fresh("_r");
                self.emit(format!("let {}: {};", r, self.n.ts(&e.ty)));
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
                    UnOp::Neg => format!("$i64(-({}))", v),
                    UnOp::BitNot => format!("(~{})", v),
                }
            }
            TExprKind::Fail(msg) => {
                let m = self.expr(msg, cx);
                self.emit(format!("$fail({}, {});", m, cx.loc));
                "$unreachable()".into()
            }
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// Evaluate `e1` and bind the variables of `p` to its parts, for `let p = e1 in ...`
    fn bind_let(&mut self, p: &TPat, e1: &TExpr, cx: &Ctx) {
        let v = self.expr(e1, cx);
        let v = self.name_of(v, &e1.ty, "_t");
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
                    if self.walked[*i] {
                        let TExprKind::Var(VarRef::Local(x)) = &e.kind else { unreachable!("the rest of a walked list is a variable") };
                        let rest = self.rests[&self.lookup(x)].clone();
                        new.push((self.starts[&self.params[*i]].clone(), rest));
                        continue;
                    }
                    let v = self.expr(e, cx);
                    // (A variable of the loop's body keeps its value; a parameter may not)
                    let kept = is_simple(&v) && !self.params.contains(&v);
                    let v = if args.len() > 1 && !kept { self.typed(v, &e.ty, "_n") } else { v };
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
                let sv = if self.starts.contains_key(&sv) { sv } else { self.typed(sv, &scrut.ty, "_s") };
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
            self.skip_rests(&mut binds, arm);
            let catch_all = conds.is_empty();
            if catch_all && first {
                self.bind(binds);
                self.body(arm.body, cx);
            } else {
                let head = if catch_all { "{".to_string() } else { format!("if ({}) {{", conds.join(" && ")) };
                if first {
                    self.emit(head);
                } else {
                    let last = self.lines.pop().unwrap();
                    self.lines.push(format!("{} else {}", last, head));
                }
                self.indent += 1;
                self.bind(binds);
                self.body(arm.body, cx);
                self.indent -= 1;
                self.emit("}");
            }
            self.scope.truncate(depth);
            first = false;
            if catch_all {
                closed = true;
                break;
            }
        }
        if !closed {
            let last = self.lines.pop().unwrap();
            self.lines.push(format!("{} else {{", last));
            self.indent += 1;
            self.emit("$unreachable();");
            self.indent -= 1;
            self.emit("}");
        }
    }

    /// A `match` with guards: the arms are tried in a labeled block that the arm taken leaves with
    /// `break` (an arm whose guard is false falls through to the next one). In tail position, the arm
    /// taken leaves the function or starts it again, and the block needs no label.
    fn guarded_match(&mut self, sv: &str, sty: &Ty, arms: &[Arm], cx: &Ctx) {
        let label = arms.iter().any(|a| !a.body.is_tail()).then(|| {
            self.labels += 1;
            format!("$m{}", self.labels)
        });
        self.emit(label.as_ref().map_or("{".to_string(), |l| format!("{}: {{", l)));
        self.indent += 1;
        let mut closed = false;
        for arm in arms {
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.pat(arm.pat, sv, sty, &mut conds, &mut binds);
            let depth = self.scope.len();
            self.skip_rests(&mut binds, arm);
            let opened = !conds.is_empty();
            if opened {
                self.emit(format!("if ({}) {{", conds.join(" && ")));
                self.indent += 1;
            }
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
            if opened {
                self.indent -= 1;
                self.emit("}");
            }
            self.scope.truncate(depth);
            if conds.is_empty() && arm.guard.is_none() {
                closed = true;
                break;
            }
        }
        if !closed {
            self.emit("$unreachable();");
        }
        self.indent -= 1;
        self.emit("}");
    }

    fn bind(&mut self, binds: Vec<(String, String, Ty)>) {
        for (user, acc, ty) in binds {
            let v = self.fresh(&user);
            let ann = self.n.ts(&ty);
            self.emit(format!("const {}: {} = {};", v, ann, acc));
            if let Some(start) = self.rests.get(&acc).cloned() {
                self.rests.insert(v.clone(), start);
            }
            self.scope.push((user, v));
        }
    }

    /// Do not compute the rests of walked lists that an arm only passes on: they stand for the
    /// expression
    fn skip_rests(&mut self, binds: &mut Vec<(String, String, Ty)>, arm: &Arm) {
        let Body::Tail(body) = arm.body else { return };
        binds.retain(|(user, acc, _)| {
            let used = arm.guard.is_some_and(|g| g.uses(user)) || body.uses(user, &self.walked);
            let skip = self.rests.contains_key(acc) && !used;
            if skip {
                self.scope.push((user.clone(), acc.clone()));
            }
            !skip
        });
    }

    /// The index of element `off` of the list in the variable `base`
    fn index(&self, base: &str, off: usize) -> String {
        match self.starts.get(base) {
            None => off.to_string(),
            Some(s) if off == 0 => s.clone(),
            Some(s) => format!("{} + {}", s, off),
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
            TPat::Int(n) => conds.push(format!("{} === {}n", acc, n)),
            TPat::Str(s) => conds.push(format!("{} === {}", acc, ts_str(s))),
            TPat::Bool(b) => conds.push(format!("{} === {}", acc, b)),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    self.pat(p, &format!("{}[{}]", acc, i), t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                let ct = c.types.ctor(*tid, *ctor);
                if c.types.get(*tid).is_enum() {
                    conds.push(format!("{} === {}", acc, ts_str(&ct.name)));
                    return;
                }
                let iface = &self.n.ctor[&(*tid, *ctor)];
                conds.push(format!("{}.tag === {}", acc, ts_str(&ct.name)));
                let fields = Names::ctor_fields(c, *tid, *ctor);
                let tys = ct.payload.tys();
                for ((p, f), t) in args.iter().zip(&fields).zip(&tys) {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    self.pat(p, &format!("({} as {}).{}", acc, iface, f), t, conds, binds);
                }
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                for ((p, f), t) in fields.iter().zip(&names).zip(&tys) {
                    self.pat(p, &format!("{}.{}", acc, f), t, conds, binds);
                }
            }
            TPat::Nil if self.n.linked.contains(ty) => conds.push(format!("{}.n === 0", acc)),
            TPat::Cons(h, tl) if self.n.linked.contains(ty) => {
                let Ty::List(et) = ty else { unreachable!() };
                conds.push(format!("{}.n > 0", acc));
                self.pat(h, &format!("{}.head", acc), et, conds, binds);
                self.pat(tl, &format!("{}.tail", acc), ty, conds, binds);
            }
            TPat::Nil | TPat::Cons(..) => self.pat_list(p, acc, 0, ty, conds, binds),
            TPat::None => conds.push(format!("{} === null", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{} !== null", acc));
                let a = if wrapped(it) { format!("{}!.some", acc) } else { format!("({} as {})", acc, self.n.ts(it)) };
                self.pat(inner, &a, it, conds, binds);
            }
        }
    }

    /// A list pattern matched from element `off` of the list `base` on
    fn pat_list(&mut self, p: &TPat, base: &str, off: usize, ty: &Ty, conds: &mut Vec<String>, binds: &mut Vec<(String, String, Ty)>) {
        let Ty::List(et) = ty else { unreachable!() };
        match p {
            TPat::Nil => conds.push(format!("{}.length === {}", base, self.index(base, off))),
            TPat::Cons(h, tl) => {
                let i = self.index(base, off);
                conds.push(format!("{}.length > {}", base, i));
                self.pat(h, &format!("({}[{}] as {})", base, i, self.n.ts(et)), et, conds, binds);
                self.pat_list(tl, base, off + 1, ty, conds, binds);
            }
            TPat::Wild => {}
            _ => {
                let acc = if off == 0 { base.to_string() } else { format!("{}.slice({})", base, self.index(base, off)) };
                if self.starts.contains_key(base) {
                    self.rests.insert(acc.clone(), self.index(base, off));
                }
                self.pat(p, &acc, ty, conds, binds);
            }
        }
    }
}
