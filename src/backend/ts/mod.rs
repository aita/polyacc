//! Code generation for TypeScript.
//!
//! Emits a single `.ts` module (ES module, no dependencies) with the runtime (`runtime.ts`, embedded
//! verbatim), the types, the compressed tables, the semantic actions and the public API
//! (`parse<Start>`, `ParseOptions`, `start<Start>`, `tokenize`, `toSexp`, ...). It type-checks
//! with `tsc --strict --noUncheckedIndexedAccess --erasableSyntaxOnly` against the ES2022 library
//! alone, so it also runs with `node --experimental-strip-types`.
//!
//! Where to add things:
//! - a built-in function or an operator: `Body::prim` in `body.rs`, and its helper, if any, in the
//!   runtime's "Built-in functions" section;
//! - a type: `types.rs` (how it is written, its S-expression) and `Body::place` and `Body::test` (patterns).

use super::layout::{self, Nums, Sections};
use super::{camel_case, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::{Grammar, Variants};
use crate::ir::code::{FunId, Type};
use std::collections::HashMap;
use std::fmt::Write as _;
use types::Cx;

mod body;
mod host;
pub mod style;
mod types;

pub use body::POLICY;
pub use host::problems as host_problems;

const RUNTIME: &str = include_str!("runtime.ts");
const STRINGS: &str = include_str!("strings.ts");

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
    "Uint16Array", "Uint32Array", "Int8Array", "Int16Array", "Int32Array", "PersistentMap", "Pos", "Loc", "START_POS", "NO_LOC", "Unit", "Some", "SyntaxErrorInfo", "ParseError", "ActionError", "Level",
    "DiagnosticInfo", "Report", "Token", "TokenKind", "StackElement", "LrItem", "Env", "Checkpoint", "InputNeeded", "Shifting",
    "AboutToReduce", "HandlingError", "Accepted", "Rejected", "Externs", "ParseOptions", "DIAGNOSTICS", "LOCALES", "messageIn", "SyntaxError",
];

/// Constructs the TypeScript backend cannot represent: none.
pub fn unsupported(_c: &Checked, _g: &Grammar) -> Vec<String> {
    vec![]
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let mut p = Program::new(c, g, &style::TsStyle);
    let hosts = host::hosts(c);
    host::apply(&hosts, &mut p.names);
    hosts.publish(&mut p);
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    let mut e = Emitter { dialects, x: &Cx { p: &p, hosts }, c, g, v, out: String::new(), strs: Vec::new(), str_index: HashMap::new() };
    e.emit_all();
    OutputFile { path: format!("{}.ts", c.output.module.clone().unwrap_or_else(|| super::snake_case(&c.name))), contents: e.out }
}

/// The name of a property. (`{ __proto__: x }` sets the prototype)
fn property(name: &str) -> String {
    if name == "__proto__" { format!("{}_", name) } else { name.to_string() }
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

/// Text for a `//` comment: one line
fn comment(s: &str) -> String {
    s.replace(['\n', '\r', '\u{2028}', '\u{2029}'], " ")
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
    /// The strings the tables refer to (`$S`)
    strs: Vec<String>,
    str_index: HashMap<String, usize>,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    fn str_id(&mut self, s: &str) -> usize {
        if let Some(&i) = self.str_index.get(s) {
            return i;
        }
        self.strs.push(s.to_string());
        self.str_index.insert(s.to_string(), self.strs.len() - 1);
        self.strs.len() - 1
    }

    fn strs_definition(&self) -> String {
        let mut o = String::from("// Strings of the tables, which refer to them by index\nconst $S: readonly string[] = [\n");
        for s in &self.strs {
            let _ = writeln!(o, "  {},", ts_str(s));
        }
        o.push_str("];\n\n");
        o
    }

    /// The expression that reads tables: the compressed data in a template literal broken into lines
    fn reader(tables: &Sections) -> String {
        let b64 = tables.base64();
        let lines: Vec<&str> = b64.as_bytes().chunks(120).map(|c| std::str::from_utf8(c).unwrap()).collect();
        format!("new $Reader(`{}`, {})", lines.join("\n"), tables.bytes().len())
    }

    fn emit_all(&mut self) {
        let c = self.c;
        self.line(crate::emit::line_header(&c.name, "// "));
        self.line("/* eslint-disable */");
        self.line("");
        self.host_imports();
        self.out.push_str(&super::runtime_for(RUNTIME, self.c, self.dialects.is_some()));
        self.locales();
        self.line("");
        if self.x.p.code.uses_strings() {
            self.out.push_str(STRINGS);
            self.line("");
        }
        self.token_kinds();
        self.types();
        self.host_locations();
        self.externs();
        self.features();
        self.states();
        self.levels();
        self.helpers();
        self.actions_and_tables();
        self.lexer();
        self.sexp();
        self.api();
    }

    /// `LOCALES` and the messages
    fn locales(&mut self) {
        let c = self.c;
        if c.locales.is_empty() {
            return;
        }
        let names: Vec<String> = c.locales.iter().map(|l| ts_str(&l.name)).collect();
        self.line("");
        self.line("/** The languages of `messageIn` */");
        self.line(format!("export const LOCALES: readonly string[] = [{}];", names.join(", ")));
        self.line("");
        self.line("const $LOCALES: ReadonlyMap<string, ReadonlyMap<string, string>> = new Map([");
        for (l, name) in c.locales.iter().zip(names) {
            self.line(format!("  [{}, new Map<string, string>([", name));
            for e in &l.entries {
                self.line(format!("    [{}, {}],", ts_str(&e.key), ts_str(&e.text)));
            }
            self.line("  ])],");
        }
        self.line("]);");
        self.line("");
    }

    fn token_kinds(&mut self) {
        self.line("/** Terminal numbers (`Token.kind`). */");
        self.line("export const TokenKind = {");
        for (i, name) in self.x.p.names.terminals.iter().enumerate() {
            let disp = super::kind_name(self.g, self.c, i);
            self.line(format!("  {}: {}, // {}", name, i, disp));
        }
        self.line("} as const;");
        self.line("export type TokenKind = (typeof TokenKind)[keyof typeof TokenKind];");
        self.line("");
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
        for (x, name) in self.x.p.code.externs.iter().zip(&self.x.p.names.externs) {
            let ps: Vec<String> = x.params.iter().enumerate().map(|(i, t)| format!("a{}: {}", i, self.x.ts(*t))).collect();
            self.line(format!("  {}({}): {};", name, ps.join(", "), self.x.ts(x.ret)));
        }
        self.line("}");
        self.line("");
    }

    /// `DIAGNOSTICS`, `diagnosticInfo` and `Levels`
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        let dn = self.x.name(dt.0 as usize);
        self.line("/** The spec's `diagnostic` declarations, in order. */");
        self.line("export const DIAGNOSTICS: readonly DiagnosticInfo[] = [");
        for d in &c.diagnostics {
            self.line(format!("  {{ code: {}, name: {} }},", d.code.as_deref().map_or("null".to_string(), ts_str), ts_str(&d.kebab())));
        }
        self.line("];");
        self.line("");
        let ctors = self.x.types().ctors(dt.0 as usize);
        let idx: Vec<String> = c.diagnostics.iter().enumerate().map(|(i, d)| format!("{}: {}", ts_str(&ctors[d.ctor].name), i)).collect();
        self.line(format!("const $DIAG_INDEX: {{ readonly [tag: string]: number }} = {{ {} }};", idx.join(", ")));
        self.line("");
        self.line("/** The declaration of a diagnostic: its code and name. */");
        self.line(format!("export function diagnosticInfo(d: {}): DiagnosticInfo {{", dn));
        self.line("  return DIAGNOSTICS[$DIAG_INDEX[d.tag]!]!;");
        self.line("}");
        self.line("");
        let fields = &self.x.p.names.level_fields;
        let st = &self.x.p.names.levels;
        self.line("/** The level each diagnostic is reported at. null (the default) keeps the level the check gives; \"none\" drops it. */");
        self.line(format!("export class {} {{", st));
        for f in fields {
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
        for (d, f) in c.diagnostics.iter().zip(fields) {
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
        let names = &self.x.p.names;
        for (f, n) in c.features.iter().zip(&names.feature) {
            if f.is_bool() {
                continue;
            }
            let vs: Vec<String> = f.values.iter().map(|v| ts_str(v)).collect();
            self.line(format!("/** Values of feature `{}`, in order (the first is the default). */", f.name));
            self.line(format!("export type {} = {};", n.ty, vs.join(" | ")));
            self.line(format!("const $values_{}: readonly {}[] = [{}];", f.name, n.ty, vs.join(", ")));
            self.line("");
        }
        let st = &names.features;
        self.line("/** Which grammar the parser accepts: the spec's `feature` declarations (absent: off, or the first value). */");
        self.line(format!("export interface {} {{", st));
        for (f, n) in c.features.iter().zip(&names.feature) {
            self.line(format!("  readonly {}?: {};", n.field, if f.is_bool() { "boolean" } else { &n.ty }));
        }
        self.line("}");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        self.line(format!("function $config(f: {} | undefined): number {{", st));
        self.line("  let i = 0;");
        for ((f, x), s) in c.features.iter().zip(&names.feature).zip(&strides) {
            if f.is_bool() {
                self.line(format!("  if (f?.{} === true) i += {};", x.field, s));
            } else {
                self.line(format!("  i += Math.max(0, $values_{}.indexOf(f?.{} ?? {})) * {};", f.name, x.field, ts_str(&f.values[0]), s));
            }
        }
        self.line("  return i;");
        self.line("}");
        self.line("");
    }

    /// `States`, and `$host`, which makes what actions get
    fn states(&mut self) {
        if !self.c.has_effects() {
            return;
        }
        let x = self.x;
        let (code, names) = (&x.p.code, &x.p.names);
        if code.handlers.is_empty() {
            self.line("type $States = object;");
            self.line("function $host(x: unknown): $Cx {");
            self.line("  return { x, s: {} };");
            self.line("}");
            self.line("");
            return;
        }
        let st = &names.states;
        self.line("/** The states of the handlers. */");
        self.line(format!("export interface {} {{", st));
        for (h, f) in code.handlers.iter().zip(&names.state) {
            self.line(format!("  /** The state of handler `{}` */", h.name));
            self.line(format!("  readonly {}: {};", f, x.ts(h.state)));
        }
        self.line("}");
        self.line(format!("type $States = {};", st));
        self.line("");
        self.line("/** The canonical S-expressions of the states (a top-level option is shown as its value). */");
        self.line(format!("export function statesToSexp(s: {}): {{ readonly [K in keyof {}]: string }} {{", st, st));
        self.line("  return {");
        for (h, f) in code.handlers.iter().zip(&names.state) {
            self.line(format!("    {}: {},", f, self.sexp_top(h.state, &format!("s.{}", f))));
        }
        self.line("  };");
        self.line("}");
        self.line("");
        let ext = if self.c.externs.is_empty() { ("x: unknown", "null") } else { ("x: Externs", "x") };
        self.line(format!("function $host({}, given: Partial<{}> | undefined): $Cx {{", ext.0, st));
        let indent = if self.init_fails() {
            self.line("  try {");
            "    "
        } else {
            "  "
        };
        self.line(format!("{}return {{", indent));
        self.line(format!("{}  x,", indent));
        self.line(format!("{}  s: {{", indent));
        for (h, f) in code.handlers.iter().zip(&names.state) {
            self.line(format!("{}    {}: given?.{} !== undefined ? given.{} : {},", indent, f, f, f, body::call(x, h.init, ext.1, &[], "NO_LOC")));
        }
        self.line(format!("{}  }},", indent));
        self.line(format!("{}}};", indent));
        if self.init_fails() {
            self.line("  } catch (e) {");
            self.line("    const ae = $asActionError(e, NO_LOC);");
            self.line("    throw new ParseError([$syntaxError(ae.loc, ae.message, [], \"\")]);");
            self.line("  }");
        }
        self.line("}");
        self.line("");
    }

    /// Whether an initial state can raise an error
    fn init_fails(&self) -> bool {
        let code = &self.x.p.code;
        code.handlers.iter().any(|h| code.fun(h.init).flags.fails.holds(crate::ir::code::IntModel::Wrap64))
    }

    /// The S-expression of a value `v`, which is a variable or a property of one: an option as its value
    fn sexp_top(&self, ty: crate::ir::code::TyId, v: &str) -> String {
        let x = self.x;
        match x.types().get(ty) {
            Type::Option(t) => format!("{} === null ? \"None\" : {}", v, x.sexp(*t, &x.inner(*t, v), 0)),
            _ => x.sexp(ty, v, 0),
        }
    }

    fn actions_and_tables(&mut self) {
        let mut lines = body::functions(self.x);
        let fns = body::actions(self.x, &mut lines);
        if self.c.has_effects() {
            body::guards(self.x, &mut lines);
        }
        lines.iter().for_each(|l| self.line(l));
        let g = self.g;
        self.line("const $FNS: readonly $ActionFn[] = [");
        for (p, f) in fns.iter().enumerate() {
            self.line(format!("  {}, // {}", f, g.show_prod(p, None).replace('\n', " ")));
        }
        self.line("];");
        self.line("");
        // Shared by every configuration
        let l = layout::parse_layout(self.c, g, self.v);
        let mut data = Sections::default();
        data.nums(&Nums::of(g.prods.iter().map(|p| p.lhs)));
        data.nums(&Nums::of(g.prods.iter().map(|p| p.rhs.len())));
        data.nums(&Nums::of(g.prods.iter().map(|p| p.prefer as usize)));
        let (pool, nesting) = self.x.p.nesting_pool();
        data.nums(&Nums::of(nesting.iter().map(|k| k.map_or(0, |k| k + 1))));
        data.nums(&Nums::of(pool));
        let terms = (0..g.terminals.len()).map(|i| if i == 0 { "end of input" } else { g.terminals[i].shown() });
        data.nums(&Nums::of(terms.map(|x| self.str_id(x))));
        data.nums(&Nums::of(crate::backend::nonterm_names(self.c, g).iter().map(|x| self.str_id(x))));
        data.nums(&Nums::of(g.prods.iter().map(|p| self.str_id(&g.nonterms[p.lhs].name))));
        data.nums(&Nums::of(g.prods.iter().flat_map(|p| &p.rhs).map(|&x| self.str_id(g.sym_name(x)))));
        data.nums(&l.act.columns(g.terminals.len()));
        // The state's most frequent reduction: the production after the last
        data.signed(l.act.codes(-(g.prods.len() as i64) - 2));
        data.nums(&l.goto.columns(g.nonterms.len()));
        data.signed(l.goto.codes(0));
        l.record_sections(&mut data, |x| self.str_id(x));
        let r = crate::backend::repair_tables(self.c, g);
        let ints = |xs: &[i64]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ");
        let nts: Vec<String> = r.nts.iter().map(|(n, p)| format!("[{}, {}]", n, p)).collect();
        self.out.push_str(&self.strs_definition());
        self.line("let $shared: $Shared | null = null;");
        self.line("function $sh(): $Shared {");
        self.line(format!("  return ($shared ??= $loadShared({}, $S, $FNS, {{", Self::reader(&data)));
        self.line(format!("    repairTerms: [{}],", ints(&r.terms)));
        self.line(format!("    repairNts: [{}],", nts.join(", ")));
        self.line(format!("    repair: {}, recovers: {},", r.keep, r.recovers));
        self.line(format!("    brackets: [{}],", ints(&r.brackets)));
        if self.c.has_effects() {
            let k = &l.classify;
            let hidden: Vec<String> = k.hidden.iter().map(|(h, t)| format!("[{}, {}]", h, t)).collect();
            let bases: Vec<String> = k.bases.iter().map(|x| x.to_string()).collect();
            self.line(format!("    bases: [{}], width: {},", bases.join(", "), k.width));
            self.line(format!("    steps: [{}],", k.steps.literals().join(", ")));
            self.line(format!("    hidden: [{}], guard: $guard,", hidden.join(", ")));
        }
        self.line("  }));");
        self.line("}");
        self.line("");
        // The states of each configuration, loaded when first used
        self.line(format!("const $TABLES: ($Tables | null)[] = [{}];", vec!["null"; l.configs.len()].join(", ")));
        let reducing: Vec<String> = l.configs.iter().map(|s| s.reducing.to_string()).collect();
        self.line(format!("const $REDUCING: readonly number[] = [{}];", reducing.join(", ")));
        self.line("function $tables(i: number): $Tables {");
        self.line("  return ($TABLES[i] ??= $loadTables($tableData(i), $REDUCING[i]!, $sh()));");
        self.line("}");
        self.line("function $tableData(i: number): $Reader {");
        self.line("  switch (i) {");
        for (i, (s, (_, t))) in l.configs.iter().zip(&self.v.tables).enumerate() {
            let mut data = Sections::default();
            for x in [&s.act_base, &s.act_default, &s.goto_base, &s.kernel, &s.error] {
                data.nums(x);
            }
            if self.c.has_effects() {
                data.nums(&l.classify.rows[i]);
            }
            let extra = crate::backend::glr_extra(self.c, t);
            data.signed(extra.into_iter().flat_map(|((s, k), codes)| [s as i64, k as i64, codes.len() as i64].into_iter().chain(codes)));
            self.line(format!("    case {}:", i));
            self.line(format!("      return {};", Self::reader(&data)));
        }
        self.line("  }");
        self.line("  return $unreachable();");
        self.line("}");
        if !self.c.features.is_empty() {
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("const $BY_CONFIG: readonly number[] = [{}];", by.join(", ")));
        }
        self.line("");
    }

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        let mut convs = Vec::new();
        for (code, _, convert) in layout::conversions(c) {
            let conv = match Some(convert) {
                None => continue,
                Some(Convert::Identity) => "(s) => s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "(s, l) => $intOfString(s, l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "(s, l) => $floatOfString(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(k)) => {
                    let call = body::call(self.x, self.x.p.code.tokens[k], "x as Externs", &["s".into()], "l");
                    format!("(s, l, x) => {}", call)
                }
                Some(Convert::Extern(i)) => format!("(s, _l, x) => (x as Externs).{}(s)", self.x.p.names.externs[i]),
            };
            convs.push(format!("{}: {}", code, conv));
        }
        // One table for all, loaded when first used
        let l = layout::lex_layout(c, self.dialects.as_ref());
        let mut data = Sections::default();
        l.sections(&mut data);
        let starts: Vec<String> = l.starts.iter().map(|s| s.to_string()).collect();
        self.line("let $lexers: readonly $LexTables[] | null = null;");
        self.line("function $lexer(i: number): $LexTables {");
        let mut modes = Vec::new();
        if !c.kept.is_empty() {
            modes.push(format!("kinds: {}", self.g.terminals.len()));
        }
        if c.uses_contexts() {
            let special: Vec<String> = l.special.iter().map(|s| format!("[{}, {}, {}]", s.kind, s.convert, s.step)).collect();
            let names: Vec<String> = l.context_names.iter().map(|n| ts_str(n)).collect();
            let starts: Vec<String> = l.context_starts.iter().map(|x| format!("[{}]", x.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", "))).collect();
            modes.push(format!("specialFrom: {}, special: [{}], contexts: [{}], starts: [{}]", l.special_from, special.join(", "), names.join(", "), starts.join(", ")));
        }
        let modes = if modes.is_empty() { String::new() } else { format!(", {{ {} }}", modes.join(", ")) };
        self.line(format!("  return ($lexers ??= $loadLexers({}, [{}], {{ {} }}{}))[i]!;", Self::reader(&data), starts.join(", "), convs.join(", "), modes));
        self.line("}");
        if c.tokens_vary {
            let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("const $LEX_BY_CONFIG: readonly number[] = [{}];", by.join(", ")));
        }
        self.line("");
        let Some(d) = &self.dialects else { return };
        let mut data = Sections::default();
        for nums in layout::dialect_nums(d, &l) {
            data.nums(&nums);
        }
        let lexer = if c.tokens_vary { "$lexer($LEX_BY_CONFIG[k]!)" } else { "$lexer(0)" };
        let mut out = String::from("let $dialects: $Dialects | null = null;\nfunction $dia(): $Dialects {\n");
        let _ = writeln!(out, "  return ($dialects ??= $loadDialects((k) => $tables($BY_CONFIG[k]!), (k) => {}, [", lexer);
        for w in &d.conditions {
            let _ = writeln!(out, "    [{}, {}],", ts_str(&w.what), ts_str(&w.text));
        }
        let _ = writeln!(out, "  ], {}));\n}}\n", Self::reader(&data));
        self.out.push_str(&out);
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let multi = !c.features.is_empty();
        let (x, names) = (self.x, &self.x.p.names);
        let diags = !names.levels.is_empty();
        let dty = match c.diagnostic_type {
            Some(dt) => x.name(dt.0 as usize),
            None => "unknown",
        };
        self.line("/** Options of the parse functions (`tokenize` and `start*` read only the features). */");
        self.line("export interface ParseOptions {");
        self.line("  /** Stop at this many syntax errors (0: the default, 100). With 1, nothing is done to go on after an error. */");
        self.line("  readonly maxErrors?: number;");
        self.line("  /** How deep values may be nested (0: the default, 1000; Infinity: no limit). Input that is nested deeper is an error, since code that follows a value may take stack for each level. */");
        self.line("  readonly maxDepth?: number;");
        if multi {
            self.line("  /** Which grammar the parser accepts */");
            self.line(format!("  readonly features?: {};", names.features));
        }
        if diags {
            self.line("  /** The level each diagnostic is reported at */");
            self.line(format!("  readonly levels?: {};", names.levels));
        }
        if c.glr {
            self.line("  /** How much work a parse may take if the input is ambiguous: this many reductions for each token read, and for 1000 more (0: the default, 200). An input that takes more is an error. */");
            self.line("  readonly glrLimit?: number;");
        }
        if !names.states.is_empty() {
            self.line("  /** The states of the handlers at the start (absent: the initial ones of the spec) */");
            self.line(format!("  readonly states?: Partial<{}>;", names.states));
        }
        if self.dialects.is_some() {
            self.line("  /** If the text is of another dialect, parse it as that, and report at this level what is not of the one that `features` chooses (absent: these are syntax errors). */");
            self.line("  readonly lenient?: Level;");
        }
        self.line("  /** What the start rule's `#[check]` function reports is added to this array, also if the parse succeeds. */");
        self.line(format!("  readonly reports?: Report<{}>[];", dty));
        if !c.kept.is_empty() {
            self.line("  /** It gets what the skips with names matched, such as comments (not if the tokens come from elsewhere). `tokenize` takes it too. */");
            self.line("  readonly skipped?: SkippedList;");
        }
        self.line("}");
        self.line("");
        let ext_param = if has_ext { ", externs: Externs" } else { "" };
        let opt_param = ", options: ParseOptions = {}";
        let ext_arg = if has_ext { "externs" } else { "null" };
        let tables = if multi { "$tables($BY_CONFIG[$config(options.features)]!)" } else { "$tables(0)" };
        let lex = if c.tokens_vary { "$lexer($LEX_BY_CONFIG[$config(options.features)]!)" } else { "$lexer(0)" };
        let (run, max) = if c.glr { ("$glrRun", "options.maxErrors ?? 0, options.glrLimit ?? 0") } else { ("$run", "options.maxErrors ?? 0") };
        let host = match (c.has_effects(), names.states.is_empty()) {
            (false, _) => ext_arg.to_string(),
            (true, true) => format!("$host({})", ext_arg),
            (true, false) => format!("$host({}, options.states)", ext_arg),
        };
        let skipped = if c.kept.is_empty() { "" } else { ", options.skipped" };
        let level_of = if diags { "$levelOf(options.levels)" } else { "null" };
        if !c.lexers.is_empty() {
            let params = format!("text: string{}{}", ext_param, if c.tokens_vary || !c.kept.is_empty() { opt_param } else { "" });
            self.line("/** Split the input into tokens with the generated lexer. The last token is EOF; lexical errors are ERROR tokens. */");
            self.line(format!("export function tokenize({}): Token[] {{", params));
            self.line(format!("  return $lex({}, text, {}{});", lex, ext_arg, skipped));
            self.line("}");
            self.line("");
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ty = x.p.rules[rule];
            let ret = x.ts(ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = &names.starts[k].base;
            let check = r.check.map(|f| format!("($r, v) => {}", body::call(x, FunId(f as u32), ext_arg, &["v".into()], "NO_LOC")));
            let parse = |toks: &str| {
                let f = check.as_deref().unwrap_or("null");
                format!("$value<{}>({}({}, {}, {}, {}, options.maxDepth ?? 0, {}), options.reports, {}, {})", ret, run, tables, state, toks, max, host, f, level_of)
            };
            if !c.lexers.is_empty() {
                self.line(format!("/** Parse the whole input as `{}`. Throws ParseError if it has errors. */", r.name));
                self.line(format!("export function parse{}(text: string{}{}): {} {{", base, ext_param, opt_param, ret));
                if self.dialects.is_some() {
                    let thunk = if c.has_effects() { "() => " } else { "" };
                    self.line("  const first: Report[] = [];");
                    self.line("  const d = $dia();");
                    self.line("  const parse = (k: number): $Parsed =>");
                    self.line(format!("    {}(d.table(k), {}, $lex(d.lexer(k), text, {}{}), {}, options.maxDepth ?? 0, {});", run, state, ext_arg, skipped, max, host));
                    self.line(format!("  const r = $runDialects(parse, d, $config(options.features), {}, text, options.maxErrors ?? 0, [{}, options.maxDepth ?? 0], {}{}, options.lenient, first);", state, if c.glr { "options.glrLimit ?? 0" } else { "0" }, thunk, host));
                    self.line(format!("  return $value<{}>(r, options.reports, {}, {}, first);", ret, check.as_deref().unwrap_or("null"), level_of));
                } else {
                    self.line(format!("  return {};", parse(&format!("$lex({}, text, {}{})", lex, ext_arg, skipped))));
                }
                self.line("}");
                self.line("");
            }
            self.line("/** Parse a token sequence produced by an external lexer. It may leave out EOF (kind 0) at the end. Tokens of kind ERROR are reported as errors. */");
            self.line(format!("export function parse{}Tokens(tokens: Iterable<Token>{}{}): {} {{", base, ext_param, opt_param, ret));
            self.line(format!("  return {};", parse("tokens")));
            self.line("}");
            self.line("");
            if let Some(f) = &check {
                let lp = if diags { format!(", levels?: {}", names.levels) } else { String::new() };
                let lo = if diags { "$levelOf(levels)" } else { "null" };
                self.line(format!("/** What `#[check]` reports on a value of `{}`, in order; an error thrown by the check (`fail`) is the last report. */", r.name));
                self.line(format!("export function check{}(value: {}{}{}): readonly Report<{}>[] {{", base, ret, ext_param, lp, dty));
                self.line(format!("  return $runCheck<{}, {}>({}, value, {});", ret, dty, f, lo));
                self.line("}");
                self.line("");
            }
            if !c.glr {
                let sp = format!("{}{}", ext_param, if multi || !names.states.is_empty() { ", options: ParseOptions = {}" } else { "" });
                self.line("/** Entry point of the checkpoint API. */");
                // An initial state may raise an error
                let cp = if self.init_fails() { "Checkpoint" } else { "InputNeeded" };
                self.line(format!("export function start{}({}): {}<{}> {{", base, sp.trim_start_matches(", "), cp, ret));
                if self.init_fails() {
                    self.line("  try {");
                    self.line(format!("    return $start<{}>({}, {}, {});", ret, tables, state, host));
                    self.line("  } catch (e) {");
                    self.line("    if (!(e instanceof ParseError)) throw e;");
                    self.line("    return new Rejected(e, e.errors);");
                    self.line("  }");
                } else {
                    self.line(format!("  return $start<{}>({}, {}, {});", ret, tables, state, host));
                }
                self.line("}");
                self.line("");
            }
            self.line(format!("/** The canonical S-expression of a `{}` value (a top-level option is shown as its value). */", r.name));
            self.line(format!("export function toSexp{}(v: {}): string {{", base, ret));
            self.line(format!("  return {};", self.sexp_top(ty, "v")));
            self.line("}");
            self.line("");
        }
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
