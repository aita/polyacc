//! Rust backend: generates a single Rust module file (`mod calc;`) with the types, lexer, parser tables,
//! runtime and the public API (`parse_<start>`, `ParseOptions`, `start_<start>`, `tokenize`, `to_sexp`).
//! No external crates.
//!
//! The parser and the actions build `Copy` values in an `Arena` the caller passes in (handles,
//! `&'a [T]`, `&'a str`; DESIGN §6.5). `Owned<T>` keeps a value together with its arena.

use super::layout::{self, LexLayout, Nums, ParseLayout};
use super::{camel_case, snake_case, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::dialects::{dialects, Dialects};
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, Variants, FIRST_TOKEN};
use crate::ir::code::{FunId, Type};
use std::fmt::Write as _;
use types::Cx;

mod body;
mod host;
pub mod style;
mod types;
#[cfg(test)]
pub(crate) use body::POLICY;

const RUNTIME: &str = include_str!("runtime.rs");
const ARENA_RUNTIME: &str = include_str!("arena_rt.rs");
const STRINGS: &str = include_str!("strings.rs");
/// What the generated code defines for the runtime (`runtime.rs`): the values on the stack are
/// arena values, and actions get the arena and the externs.
const GLUE: &str = r#"/// A value on the parser's stack
type TyV<'a> = StackValue<'a>;

/// What actions and conversions get: the arena the values go in, and the externs.
#[derive(Clone, Copy)]
struct TyCx<'a> {
    a: &'a Arena,
    x: &'a dyn Externs,
    //@fx
    /// The current states of the handlers
    s: &'a TyStateCells<'a>,
    //@end
}

type TyActionFn = for<'a> fn(&[TyV<'a>], &[Loc], Loc, TyCx<'a>) -> TyResult<TyV<'a>>;
type TyConvertFn = for<'a> fn(usize, &'a str, Loc, TyCx<'a>) -> Option<TyResult<TyV<'a>>>;
//@fx
type TyGuardFn = for<'a> fn(usize, &TyV<'a>, Loc, TyCx<'a>) -> TyResult<bool>;
//@end

fn ty_unit<'a>() -> TyV<'a> {
    StackValue::unit()
}

/// The value of the error symbol (and of an ERROR token)
fn ty_err_val<'a>(cx: TyCx<'a>, e: &SyntaxError) -> TyV<'a> {
    StackValue::new(cx.a, ErrorValue::new(cx.a, e))
}

fn ty_val_err(v: &TyV<'_>) -> Option<SyntaxError> {
    v.get::<ErrorValue<'_>>().map(|e| e.to_error())
}

/// A token given to the parser must have a value of its terminal's type. One of a kind that is none
/// of the grammar's becomes an error token: the tables have no rows for it.
fn ty_check_token<'a>(t: &TyParseTables, cx: TyCx<'a>, tok: Token<'a>) -> Token<'a> {
    if tok.kind >= t.term_names.len() {
        let e = ty_error(tok.loc, ty_msg("unknown token kind {0}", &[&tok.kind.to_string()]), vec![], ty_py_repr(tok.text));
        return Token { kind: 1, value: ty_err_val(cx, &e), ..tok };
    }
    assert!(ty_token_ok(&tok), "polypact: the value of a token of kind {} has the wrong type", tok.kind);
    tok
}

/// The tokens, checked, with EOF after them if the caller left it out
fn ty_check_tokens<'a>(t: &TyParseTables, cx: TyCx<'a>, tokens: Vec<Token<'a>>) -> impl Iterator<Item = Token<'a>> {
    let mut tokens: Vec<_> = tokens.into_iter().map(|tok| ty_check_token(t, cx, tok)).collect();
    if tokens.last().map_or(true, |tok| tok.kind != 0) {
        tokens.push(ty_end(tokens.last()));
    }
    tokens.into_iter()
}

"#;

/// The messages in the languages of the `locale` declarations, `TY_LOCALES`
const LOCALES: &str = r#"
/// The messages of a locale (none, if there is no such locale)
fn ty_locale(name: &str) -> &'static [(&'static str, &'static str)] {
    TY_LOCALES.iter().find(|l| l.0 == name).map_or(&[], |l| l.1)
}

impl SyntaxError {
    /// The message in a language of `LOCALES`. What that does not translate stays English.
    pub fn message_in(&self, locale: &str) -> String {
        ty_render(&ty_said(self), ty_locale(locale))
    }
}

impl ErrorValue<'_> {
    /// `SyntaxError::message_in`
    pub fn message_in(&self, locale: &str) -> String {
        self.to_error().message_in(locale)
    }
}

impl<D> Report<D> {
    /// `SyntaxError::message_in`
    pub fn message_in(&self, locale: &str) -> String {
        ty_render(&self.source, ty_locale(locale))
    }
}

impl ParseError {
    /// The text of the error, as `to_string` gives it, in a language of `LOCALES`
    pub fn message_in(&self, locale: &str) -> String {
        let reports = self.diagnostics.iter().filter(|r| r.level == Level::Error);
        let mut all = self.errors.iter().map(|e| (e.loc, ty_said(e))).chain(reports.map(|r| (r.loc, r.source.clone())));
        let Some((loc, first)) = all.next() else { return String::new() };
        let message = match all.count() {
            0 => first,
            1 => ty_msg("{0} (and 1 more error)", &[&first]),
            n => ty_msg("{0} (and {1} more errors)", &[&first, &n.to_string()]),
        };
        format!("{}: {}", loc.start, ty_render(&message, ty_locale(locale)))
    }
}

"#;

/// The externs of a parse that ends before the function that got them does
const TY_CX_FN: &str = r#"/// The context of a function that borrows the externs only until it returns.
fn ty_cx<'a>(a: &'a Arena, x: &dyn Externs) -> TyCx<'a> {
    // Safety: every parse state that holds the context is gone when the function that called this
    // returns, and the values in the arena cannot refer to the externs: the methods of `Externs`
    // return data of any lifetime the caller chooses, not of `self`.
    let x = unsafe { std::mem::transmute::<&dyn Externs, &'a dyn Externs>(x) };
    TyCx {
        a,
        x,
        //@fx
        s: ty_state_cells(a),
        //@end
    }
}

"#;

pub(super) const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
    "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro", "override",
    "priv", "typeof", "unsized", "virtual", "yield", "try", "gen", "union",
];

/// Type-level names that generated types must not take (std prelude and the runtime's names).
const RESERVED_TYPES: &[&str] = &[
    "Option", "Some", "None", "Result", "Ok", "Err", "String", "Vec", "Box", "Clone", "Copy", "Send", "Sync", "Sized",
    "Drop", "Fn", "FnMut", "FnOnce", "Default", "Iterator", "IntoIterator", "Eq", "PartialEq", "Ord", "PartialOrd", "ToString", "Into",
    "From", "Pos", "Loc", "SyntaxError", "ErrorValue", "Parsed", "ParseError", "ParseOptions", "StackValue", "Token", "ActionError", "StackElement", "LrItem", "Env",
    "HandlingError", "Checkpoint", "Externs", "NoExterns", "ToSexp", "Level", "DiagnosticInfo", "Report", "Map",
    "Arena", "ArenaValue", "Family", "Owned", "Borrowed",
    // Names under which the generated code uses std
    "TyArc", "TyCell", "TyMaybeUninit", "TyPhantomData", "TyRc", "TyTypeId",
    // Internal names of the generated code; those of the runtime are found by `declared_type`
    "TyActionFn", "TyConvertFn", "TyCx", "TyV", "TyActCells", "TyGotoCells",
    "TyActBase", "TyActDefault", "TyGotoBase", "TyStateKernel", "TyStateError", "TyCat", "TyLexClass", "TyLexTrans", "TyLexAccept",
    "TyLexer", "TyShared", "TyScratch", "TyStack", "TyDiag", "TyStates", "TyStateCells", "TyReadRow", "TyReadStep",
];

/// The type that a line of the runtime declares
fn declared_type(line: &'static str) -> Option<&'static str> {
    let line = line.strip_prefix("pub ").unwrap_or(line);
    let name = ["struct ", "enum ", "trait ", "type ", "union "].iter().find_map(|k| line.strip_prefix(k))?;
    name.split(|c: char| !c.is_ascii_alphanumeric()).next()
}

/// The types of the runtime
fn runtime_types() -> Vec<&'static str> {
    [RUNTIME, ARENA_RUNTIME].into_iter().flat_map(str::lines).flat_map(declared_type).filter(|n| !n.starts_with("Skipped")).collect()
}

/// A byte string literal, on lines of about 120 columns
fn rs_bytes(b: &[u8]) -> String {
    let mut out = String::with_capacity(3 * b.len());
    out.push_str("b\"");
    let mut start = 0;
    for &x in b {
        if out.len() - start > 120 {
            // A backslash at the end of a line skips the white space that follows
            out.push_str("\\\n");
            start = out.len();
        }
        match x {
            0 => out.push_str("\\0"),
            b'"' | b'\\' => {
                out.push('\\');
                out.push(x as char);
            }
            b'!'..=b'~' => out.push(x as char),
            _ => {
                let _ = write!(out, "\\x{:02x}", x);
            }
        }
    }
    out.push('"');
    out
}

/// Constructs that cannot be represented by the Rust backend.
pub fn unsupported(_c: &Checked, _g: &Grammar) -> Vec<String> {
    vec![]
}

pub use host::problems as host_problems;

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let mut p = Program::new(c, g, &style::RustStyle);
    let hosts = host::RustHosts::new(c);
    hosts.apply(&mut p.names);
    let x = Cx::new(&p, g, hosts);
    let dialects = dialects(c, g, v);
    let mut e = Emitter { c, g, v, x: &x, tables: layout::parse_layout(c, g, v), lex: (!c.lexers.is_empty()).then(|| layout::lex_layout(c, dialects.as_ref())), dialects, out: String::new() };
    e.emit_all();
    OutputFile { path: format!("{}.rs", c.output.module.clone().unwrap_or_else(|| module_name(&c.name))), contents: e.out }
}

pub fn module_name(grammar: &str) -> String {
    let s = snake_case(grammar);
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.is_empty() || s.chars().next().unwrap().is_ascii_digit() || KEYWORDS.contains(&s.as_str()) {
        format!("p_{}", s)
    } else {
        s
    }
}

/// The name of a field, or of something else in snake case
fn field(name: &str) -> String {
    let f = snake_case(name);
    if KEYWORDS.contains(&f.as_str()) || f.is_empty() {
        format!("{}_", f)
    } else {
        f
    }
}

fn rs_str(s: &str) -> String {
    format!("{:?}", s)
}

fn rs_float(f: f64) -> String {
    if f.is_nan() {
        return "f64::NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "f64::INFINITY".into() } else { "f64::NEG_INFINITY".into() };
    }
    let s = format!("{:?}", f);
    if s.contains('.') || s.contains('e') { s } else { format!("{}.0", s) }
}

// ---------------- Whole file ----------------

struct Emitter<'a> {
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    x: &'a Cx<'a>,
    tables: ParseLayout,
    /// None if the spec has no lexer
    lex: Option<LexLayout>,
    /// If a parser tries other configurations after a syntax error
    dialects: Option<Dialects>,
    out: String,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    fn emit_all(&mut self) {
        let c = self.c;
        self.line(crate::emit::line_header(&c.name, "// "));
        self.line(format!("//! The {} parser.", c.name));
        self.line("#![allow(dead_code, unused_variables, unused_mut, unused_parens, unused_braces, unreachable_code, unreachable_patterns)]");
        self.line("#![allow(non_snake_case, non_camel_case_types, clippy::all)]");
        self.line("");
        self.line("use std::fmt;");
        self.line("use std::rc::Rc as TyRc;");
        self.line("");
        let dialects = self.dialects.is_some();
        let runtime = |text: &str| super::runtime_for(text, c, dialects);
        self.out.push_str(&runtime(GLUE));
        if !c.externs.is_empty() {
            self.out.push_str(&runtime(TY_CX_FN));
        }
        self.line("/// The type of the diagnostics in reports");
        let diag = self.x.diagnostic().unwrap_or("()".into());
        self.line(format!("type TyDiag<'a> = {};", diag));
        self.line("");
        self.table_types();
        self.out.push_str(&runtime(RUNTIME));
        self.line("");
        self.out.push_str(&runtime(ARENA_RUNTIME));
        self.locales();
        self.line("");
        if self.x.p.code.uses_strings() {
            self.out.push_str(STRINGS);
            self.line("");
        }
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.states();
        self.levels();
        self.actions_and_tables();
        self.lexer();
        self.token_ok();
        self.dialects();
        self.sexp();
        self.api();
    }

    /// `LOCALES` and the messages, sorted
    fn locales(&mut self) {
        let c = self.c;
        if c.locales.is_empty() {
            return;
        }
        let names: Vec<String> = c.locales.iter().map(|l| rs_str(&l.name)).collect();
        self.line("");
        self.line("/// The languages of `message_in`");
        self.line(format!("pub const LOCALES: &[&str] = &[{}];", names.join(", ")));
        self.line("");
        self.line("static TY_LOCALES: &[(&str, &[(&str, &str)])] = &[");
        for (l, name) in c.locales.iter().zip(names) {
            self.line(format!("    ({}, &[", name));
            for e in &l.entries {
                self.line(format!("        ({}, {}),", rs_str(&e.key), rs_str(&e.text)));
            }
            self.line("    ]),");
        }
        self.line("];");
        self.out.push_str(LOCALES);
    }

    /// The number types of the tables, which the runtime uses
    fn table_types(&mut self) {
        let mut out = String::from("// Types of the tables\n");
        for (name, bits) in layout::number_types(&self.tables, self.lex.as_ref()) {
            let _ = match name {
                "TyKernelOff" | "TyKernelItem" => continue,
                "TyActCell" | "TyGotoCell" => writeln!(out, "type {}s = TyCells<{}>;", name, bits / 8),
                _ => writeln!(out, "type {} = TyNums<{}>;", name, bits / 8),
            };
        }
        self.line(out);
    }

    fn token_kinds(&mut self) {
        self.line("// Token kinds (`Token::kind`).");
        for (i, name) in self.x.p.names.terminals.iter().enumerate() {
            let disp = super::kind_name(self.g, self.c, i);
            self.line(format!("pub const {}: usize = {}; // {}", name, i, disp));
        }
        self.line("");
    }

    fn externs(&mut self) {
        let c = self.c;
        if c.externs.is_empty() {
            self.line("/// The grammar declares no extern functions.");
            self.line("pub trait Externs {}");
            self.line("");
            self.line("/// The (empty) implementation of `Externs`.");
            self.line("pub struct NoExterns;");
            self.line("");
            self.line("impl Externs for NoExterns {}");
            self.line("");
            self.line("static TY_NO_EXTERNS: NoExterns = NoExterns;");
            self.line("");
            return;
        }
        self.line("/// The extern functions declared in the grammar. Returning `Err(message)` reports an error");
        self.line("/// at the rule being reduced. Strings, lists and new nodes of a result go in `arena`.");
        self.line("pub trait Externs {");
        for (x, name) in self.x.p.code.externs.iter().zip(&self.x.p.names.externs) {
            let ps: Vec<String> = x.params.iter().enumerate().map(|(i, t)| format!(", a{}: {}", i, self.x.ty(*t))).collect();
            self.line(format!("    fn {}<'a>(&self, arena: &'a Arena{}) -> Result<{}, String>;", name, ps.concat(), self.x.ty(x.ret)));
        }
        self.line("}");
        self.line("");
    }

    /// `DIAGNOSTICS`, the table of the spec's `diagnostic` declarations, the methods of
    /// `Diagnostic` that look a value up in it, and `Levels`, the levels the parse functions
    /// report diagnostics at instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        self.line("/// The spec's `diagnostic` declarations, in order: code (\"\" if none) and name.");
        self.line("pub const DIAGNOSTICS: &[DiagnosticInfo] = &[");
        for d in &c.diagnostics {
            self.line(format!("    DiagnosticInfo {{ code: {}, name: {} }},", rs_str(d.code.as_deref().unwrap_or("")), rs_str(&d.kebab())));
        }
        self.line("];");
        self.line("");
        let dt = dt.0 as usize;
        let dn = self.x.name(dt);
        self.line(format!("impl {}<'_> {{", dn));
        self.line("    /// Its declaration's index in `DIAGNOSTICS`.");
        self.line("    pub fn index(&self) -> usize {");
        self.line("        match &self.kind {");
        for (i, d) in c.diagnostics.iter().enumerate() {
            let ct = &self.x.types().ctors(dt)[d.ctor];
            let pat = match ct.labeled {
                true => " { .. }",
                false if ct.fields.is_empty() => "",
                false => "(..)",
            };
            self.line(format!("            {}{} => {},", self.x.ctor(dt, d.ctor), pat, i));
        }
        self.line("        }");
        self.line("    }");
        self.line("");
        self.line("    /// Its entry in `DIAGNOSTICS`.");
        self.line("    pub fn info(&self) -> &'static DiagnosticInfo {");
        self.line("        &DIAGNOSTICS[self.index()]");
        self.line("    }");
        self.line("");
        self.line("    /// Its code (\"\" if it has none).");
        self.line("    pub fn code(&self) -> &'static str {");
        self.line("        self.info().code");
        self.line("    }");
        self.line("");
        self.line("    /// Its name in kebab-case (`duplicate-case`).");
        self.line("    pub fn name(&self) -> &'static str {");
        self.line("        self.info().name");
        self.line("    }");
        self.line("}");
        self.line("");
        self.line(format!("impl TyInfo for {}<'_> {{", dn));
        self.line("    fn ty_info(&self) -> Option<DiagnosticInfo> {");
        self.line("        Some(*self.info())");
        self.line("    }");
        self.line("}");
        self.line("");
        let st = &self.x.p.names.levels;
        self.line("/// The level each diagnostic is reported at; `None` (the default) keeps the level the check");
        self.line("/// function reports it at, and `Some(Level::None)` drops it.");
        self.line("#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]");
        self.line(format!("pub struct {} {{", st));
        let fields = &self.x.p.names.level_fields;
        for f in fields {
            self.line(format!("    pub {}: Option<Level>,", f));
        }
        self.line("}");
        self.line("");
        self.line(format!("impl {} {{", st));
        self.line("    /// The level of the diagnostic with this index in `DIAGNOSTICS`, if it is set.");
        self.line("    pub fn get(&self, index: usize) -> Option<Level> {");
        self.line("        match index {");
        for (i, f) in fields.iter().enumerate() {
            self.line(format!("            {} => self.{},", i, f));
        }
        self.line("            _ => None,");
        self.line("        }");
        self.line("    }");
        self.line("");
        self.line("    /// Set the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`);");
        self.line("    /// false if there is none.");
        self.line("    pub fn set(&mut self, name_or_code: &str, level: Level) -> bool {");
        self.line("        match name_or_code {");
        for (d, f) in c.diagnostics.iter().zip(fields) {
            let mut pats = vec![rs_str(&d.kebab())];
            pats.extend(d.code.iter().map(|x| rs_str(x)));
            self.line(format!("            {} => self.{} = Some(level),", pats.join(" | "), f));
        }
        self.line("            _ => return false,");
        self.line("        }");
        self.line("        true");
        self.line("    }");
        self.line("}");
        self.line("");
    }

    /// `<'a>` if the states of the handlers are in the arena
    fn states_lifetime(&self) -> &'static str {
        if self.x.p.code.handlers.iter().any(|h| self.x.p.facts[h.state.index()].arena) { "<'a>" } else { "" }
    }

    /// The type `States`, the cells in which the actions find them, and `ty_states`, the initial ones
    fn states(&mut self) {
        if !self.c.has_effects() {
            return;
        }
        let x = self.x;
        let (code, names) = (&x.p.code, &x.p.names);
        let lt = self.states_lifetime();
        if code.handlers.is_empty() {
            self.line("type TyStates<'a> = ();\n");
        } else {
            self.line("/// The states of the handlers. `States::new` gives the initial ones of the spec.");
            self.line("#[derive(Clone, Copy, Debug)]");
            self.line(format!("pub struct {}{} {{", names.states, lt));
            for (h, f) in code.handlers.iter().zip(&names.state) {
                self.line(format!("    /// The state of handler `{}`", h.name));
                self.line(format!("    pub {}: {},", f, x.ty(h.state)));
            }
            self.line("}\n");
            let externs = if self.c.externs.is_empty() { "" } else { ", x: &dyn Externs" };
            let fails = self.init_fails();
            self.line(format!("impl{} {}{} {{", lt, names.states, lt));
            self.line("    /// The initial states");
            let (ret, call) = if fails { ("Result<Self, SyntaxError>", "ty_states(cx).map_err(ty_action_error)") } else { ("Self", "ty_states(cx)") };
            let arena = if lt.is_empty() { "arena: &Arena" } else { "arena: &'a Arena" };
            self.line(format!("    pub fn new({}{}) -> {} {{", arena, externs, ret));
            self.line(format!("        let cx = {};", if externs.is_empty() { "TyCx { a: arena, x: &TY_NO_EXTERNS, s: ty_state_cells(arena) }" } else { "ty_cx(arena, x)" }));
            self.line(format!("        {}", call));
            self.line("    }");
            self.line("}\n");
            self.line(format!("type TyStates<'a> = {}{};\n", names.states, lt));
        }
        self.line("/// The current states");
        self.line("struct TyStateCells<'a> {");
        for (h, f) in code.handlers.iter().zip(&names.state) {
            self.line(format!("    {}: TyState<{}>,", f, x.ty(h.state)));
        }
        self.line("    ty_a: TyPhantomData<&'a ()>,");
        self.line("}\n");
        self.line("fn ty_state_cells<'a>(a: &'a Arena) -> &'a TyStateCells<'a> {");
        self.line("    // Safety: a cell needs no value (`TyState`)");
        self.line("    unsafe { &*(a.alloc_raw(size_of::<TyStateCells<'a>>(), align_of::<TyStateCells<'a>>()) as *const TyStateCells<'a>) }");
        self.line("}\n");
        self.line("#[inline]");
        self.line("fn ty_get_states<'a>(cx: TyCx<'a>) -> TyStates<'a> {");
        let all = |value: &dyn Fn(&String) -> String| names.state.iter().map(|f| format!("{}: {}", f, value(f))).collect::<Vec<_>>().join(", ");
        let get = all(&|f| format!("cx.s.{}.get()", f));
        self.line(if code.handlers.is_empty() { "    ()".into() } else { format!("    {} {{ {} }}", names.states, get) });
        self.line("}\n");
        self.line("#[inline]");
        self.line("fn ty_set_states<'a>(cx: TyCx<'a>, states: &TyStates<'a>) {");
        for f in &names.state {
            self.line(format!("    cx.s.{}.set(states.{});", f, f));
        }
        self.line("}\n");
        let fails = self.init_fails();
        self.line(format!("fn ty_states<'a>(cx_: TyCx<'a>) -> {} {{", if fails { "TyResult<TyStates<'a>>" } else { "TyStates<'a>" }));
        let mut inits = vec![];
        for (h, f) in code.handlers.iter().zip(&names.state) {
            let q = if body::can_fail(x, h.init) { "?" } else { "" };
            inits.push(format!("{}: {}{}", f, body::call(x, h.init, &[], || "NO_LOC".into(), "cx_", "r_"), q));
        }
        let value = if code.handlers.is_empty() { "()".into() } else { format!("{} {{ {} }}", names.states, inits.join(", ")) };
        self.line(if fails { format!("    Ok({})", value) } else { format!("    {}", value) });
        self.line("}\n");
    }

    /// Whether an initial state can raise an error
    fn init_fails(&self) -> bool {
        self.x.p.code.handlers.iter().any(|h| body::can_fail(self.x, h.init))
    }

    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        let public = &self.x.p.names.feature;
        for (f, x) in c.features.iter().zip(public) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("/// Values of feature `{}`, the default first.", f.name));
            self.line("#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]");
            self.line(format!("pub enum {} {{", x.ty));
            for (i, v) in x.values.iter().enumerate() {
                if i == 0 {
                    self.line("    #[default]");
                }
                self.line(format!("    {},", v));
            }
            self.line("}");
            self.line("");
        }
        let st = &self.x.p.names.features;
        self.line("/// Which grammar the parser accepts: the spec's `feature` declarations.");
        self.line("#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]");
        self.line(format!("pub struct {} {{", st));
        for (f, x) in c.features.iter().zip(public) {
            let ty = if f.is_bool() { "bool" } else { &x.ty };
            self.line(format!("    pub {}: {},", x.field, ty));
        }
        self.line("}");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = public.iter().zip(&strides).map(|(x, s)| format!("f.{} as usize * {}", x.field, s)).collect();
        self.line(format!("fn ty_config(f: {}) -> usize {{", st));
        self.line(format!("    {}", terms.join(" + ")));
        self.line("}");
        self.line("");
        self.line(format!("fn ty_tables(f: {}) -> &'static TyParseTables {{", st));
        self.line("    TY_TABLES[TY_BY_CONFIG[ty_config(f)]]");
        self.line("}");
        self.line("");
    }

    /// `ty_check_<base>`: the reports of the check function `f` on a value of the rule `base`, at
    /// the levels in `levels`. What the function makes goes in a scratch arena.
    fn check_fn(&mut self, base: &str, f: FunId, reta: &str) {
        let (lp, level_of) = if self.c.diagnostic_type.is_some() {
            (format!(", levels: &{}", self.x.p.names.levels), "|d: usize| levels.get(d)")
        } else {
            (String::new(), "|_d: usize| None")
        };
        self.line(format!("fn ty_check_{}<'a>(cx: TyCx<'a>, v: {}{}) -> Vec<Report<TyDiag<'a>>> {{", base, reta, lp));
        self.line(format!("    let level_of = {};", level_of));
        self.line("    let scratch = TyScratch::new(cx.a);");
        self.line("    let r_ = TyReporter::new(cx.a, &level_of);");
        let cells = if self.c.has_effects() { ", s: ty_state_cells(scratch.arena())" } else { "" };
        self.line(format!("    let cx_ = TyCx {{ a: scratch.arena(), x: cx.x{} }};", cells));
        let call = body::call(self.x, f, &["v".into()], || "NO_LOC".into(), "cx_", "&r_");
        self.line(format!("    let res = {};", if body::can_fail(self.x, f) { call } else { format!("Ok({})", call) }));
        self.line("    r_.finish(res)");
        self.line("}");
        self.line("");
    }

    fn actions_and_tables(&mut self) {
        body::functions(self.x, &mut self.out);
        let fns = body::actions(self.x, &mut self.out);
        if self.c.has_effects() {
            body::guards(self.x, &mut self.out);
        }
        let g = self.g;
        self.line("static TY_PRODS: &[(usize, usize, TyActionFn, &[u16])] = &[");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            let nesting: Vec<String> = self.x.p.nesting_code(p).iter().map(|x| x.to_string()).collect();
            self.line(format!("    ({}, {}, {} as TyActionFn, &[{}]), // {}", pr.lhs, pr.rhs.len(), f, nesting.join(", "), g.show_prod(p, None)));
        }
        self.line("];");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { rs_str("end of input") } else { rs_str(g.terminals[i].shown()) }).collect();
        self.line(format!("static TY_TERM_NAMES: &[&str] = &[{}];", names.join(", ")));
        let prefer: Vec<String> = g.prods.iter().map(|p| p.prefer.to_string()).collect();
        self.line(format!("static TY_PREFER: &[bool] = &[{}];", prefer.join(", ")));
        let ntn: Vec<String> = crate::backend::nonterm_names(self.c, g).iter().map(|x| rs_str(x)).collect();
        self.line(format!("static TY_NT_NAMES: &[&str] = &[{}];", ntn.join(", ")));
        let lhs: Vec<String> = g.prods.iter().map(|pr| rs_str(&g.nonterms[pr.lhs].name)).collect();
        self.line(format!("static TY_PROD_LHS: &[&str] = &[{}];", lhs.join(", ")));
        self.line("static TY_PROD_RHS: &[&[&str]] = &[");
        for pr in &g.prods {
            let rhs: Vec<String> = pr.rhs.iter().map(|&x| rs_str(g.sym_name(x))).collect();
            self.line(format!("    &[{}],", rhs.join(", ")));
        }
        self.line("];");
        let t = &self.tables;
        let mut out = String::new();
        let _ = writeln!(out, "static TY_ACT_CELLS: &[u8] = {};", rs_bytes(&t.act.bytes()));
        let _ = writeln!(out, "static TY_GOTO_CELLS: &[u8] = {};", rs_bytes(&t.goto.bytes()));
        out.push_str("static TY_KERNELS: &[&[(usize, usize)]] = &[\n");
        for k in t.kernels() {
            let items: Vec<String> = k.iter().map(|(p, d)| format!("({}, {})", p, d)).collect();
            let _ = writeln!(out, "    &[{}],", items.join(", "));
        }
        out.push_str("];\nstatic TY_ERRORS: &[TyErrInfo] = &[\n");
        for e in &t.errors {
            let _ = writeln!(
                out,
                "    TyErrInfo {{ expects: {}, ctx: {}, bracket: {}, inside: {} }},",
                e.expects,
                rs_str(&e.ctx),
                e.bracket,
                e.inside
            );
        }
        let names: Vec<String> = t.cat_names.iter().map(|x| rs_str(x)).collect();
        let _ = writeln!(out, "];\nstatic TY_CATS: &[u8] = {};\nstatic TY_CAT_NAMES: &[&str] = &[{}];", rs_bytes(&t.cats.bytes()), names.join(", "));
        self.line(out);
        let multi = !self.c.features.is_empty();
        for (i, (_, t)) in self.v.tables.iter().enumerate() {
            let name = if multi { format!("TY_TABLES_{}", i) } else { "TY_TABLES".to_string() };
            self.parse_tables(i, &name, t);
        }
        if multi {
            let all: Vec<String> = (0..self.v.tables.len()).map(|i| format!("&TY_TABLES_{}", i)).collect();
            self.line(format!("static TY_TABLES: &[&TyParseTables] = &[{}];", all.join(", ")));
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("static TY_BY_CONFIG: &[usize] = &[{}];", by.join(", ")));
            self.line("");
        }
    }

    /// The table of one configuration
    fn parse_tables(&mut self, i: usize, name: &str, t: &Tables) {
        self.line(format!("static {}: TyParseTables = TyParseTables {{", name));
        let st = &self.tables.configs[i];
        let nums = |t: &Nums| format!("TyNums::new({})", rs_bytes(&t.bytes()));
        let fields = [
            ("act_cells", "TyCells::new(TY_ACT_CELLS)".to_string()),
            ("goto_cells", "TyCells::new(TY_GOTO_CELLS)".into()),
            ("act_base", nums(&st.act_base)),
            ("act_default", nums(&st.act_default)),
            ("reducing", st.reducing.to_string()),
            ("goto_base", nums(&st.goto_base)),
            ("prods", "TY_PRODS".into()),
            ("term_names", "TY_TERM_NAMES".into()),
            ("state_kernel", nums(&st.kernel)),
            ("kernels", "TY_KERNELS".into()),
            ("prod_lhs", "TY_PROD_LHS".into()),
            ("prod_rhs", "TY_PROD_RHS".into()),
            ("state_error", nums(&st.error)),
            ("errors", "TY_ERRORS".into()),
            ("cats", "TyNums::new(TY_CATS)".into()),
            ("cat_names", "TY_CAT_NAMES".into()),
        ];
        for (field, value) in fields {
            self.line(format!("    {}: {},", field, value));
        }
        let extra: Vec<String> = crate::backend::glr_extra(self.c, t)
            .iter()
            .map(|((s, k), codes)| {
                let cs: Vec<String> = codes.iter().map(|c| c.to_string()).collect();
                format!("(({}, {}), &[{}])", s, k, cs.join(", "))
            })
            .collect();
        self.line(format!("    extra: &[{}],", extra.join(", ")));
        self.line("    prefer: TY_PREFER,");
        self.line("    nt_names: TY_NT_NAMES,");
        let r = crate::backend::repair_tables(self.c, self.g);
        let terms: Vec<String> = r.terms.iter().map(|x| x.to_string()).collect();
        self.line(format!("    repair_terms: &[{}],", terms.join(", ")));
        let nts: Vec<String> = r.nts.iter().map(|(n, p)| format!("({}, {})", n, p)).collect();
        self.line(format!("    repair_nts: &[{}],", nts.join(", ")));
        self.line(format!("    repair: {},", r.keep));
        self.line(format!("    recovers: {},", r.recovers));
        let brackets: Vec<String> = r.brackets.iter().map(|x| x.to_string()).collect();
        self.line(format!("    brackets: &[{}],", brackets.join(", ")));
        if self.c.has_effects() {
            let k = &self.tables.classify;
            let bases: Vec<String> = k.bases.iter().map(|x| x.to_string()).collect();
            let hidden: Vec<String> = k.hidden.iter().map(|(h, b)| format!("({}, {})", h, b)).collect();
            let more = format!(
                "    bases: &[{}],\n    width: {},\n    reads: {},\n    steps: {},\n    hidden: &[{}],\n    guard: ty_guard,",
                bases.join(", "),
                k.width,
                nums(&k.rows[i]),
                nums(&k.steps),
                hidden.join(", ")
            );
            self.line(more);
        }
        self.line("};");
        self.line("");
    }

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        self.convert_fn();
        let l = self.lex.as_ref().unwrap();
        let mut out = String::new();
        if c.uses_contexts() {
            let special: Vec<String> = l.special.iter().map(|s| format!("({}, {}, {})", s.kind, s.convert, s.step)).collect();
            let names: Vec<String> = l.context_names.iter().map(|n| rs_str(n)).collect();
            let _ = writeln!(out, "static TY_LEX_SPECIAL: &[(usize, usize, usize)] = &[{}];", special.join(", "));
            let _ = writeln!(out, "static TY_LEX_CONTEXTS: &[&str] = &[{}];", names.join(", "));
        }
        for (name, t) in [("CLASS", &l.class), ("TRANS", &l.trans), ("ACCEPT", &l.accept)] {
            let _ = writeln!(out, "static TY_LEX_{}: &[u8] = {};", name, rs_bytes(&t.bytes()));
        }
        self.line(out);
        if !c.tokens_vary {
            self.lexer_tables("TY_LEXER", 0);
            return;
        }
        // One start state per distinct set of tokens, chosen by the features like the parse tables
        for i in 0..c.lexers.len() {
            self.lexer_tables(&format!("TY_LEXER_{}", i), i);
        }
        let all: Vec<String> = (0..c.lexers.len()).map(|i| format!("&TY_LEXER_{}", i)).collect();
        self.line(format!("static TY_LEXERS: &[&TyLexTables] = &[{}];", all.join(", ")));
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.line(format!("static TY_LEX_BY_CONFIG: &[usize] = &[{}];", by.join(", ")));
        self.line("");
        self.line(format!("fn ty_lexer(f: {}) -> &'static TyLexTables {{", self.x.p.names.features));
        self.line("    TY_LEXERS[TY_LEX_BY_CONFIG[ty_config(f)]]");
        self.line("}");
        self.line("");
    }

    /// Lexer `i`
    fn lexer_tables(&mut self, name: &str, i: usize) {
        let l = self.lex.as_ref().unwrap();
        let (num_classes, start) = (l.num_classes, l.starts[i]);
        self.line(format!("static {}: TyLexTables = TyLexTables {{", name));
        self.line("    byte_class: TyNums::new(TY_LEX_CLASS),");
        self.line(format!("    num_classes: {},", num_classes));
        self.line("    trans: TyNums::new(TY_LEX_TRANS),");
        self.line("    accept: TyNums::new(TY_LEX_ACCEPT),");
        self.line(format!("    start: {},", start));
        self.line("    convert: ty_convert,");
        if !self.c.kept.is_empty() {
            self.line(format!("    kinds: {},", self.g.terminals.len()));
        }
        if self.c.uses_contexts() {
            let l = self.lex.as_ref().unwrap();
            let starts: Vec<String> = l.context_starts[i].iter().map(|s| s.to_string()).collect();
            let from = l.special_from;
            self.line(format!("    special_from: {},", from));
            self.line("    special: TY_LEX_SPECIAL,");
            self.line(format!("    starts: &[{}],", starts.join(", ")));
            self.line("    contexts: TY_LEX_CONTEXTS,");
        }
        self.line("};");
        self.line("");
    }

    /// The conversion of a token's text to its value  (a token whose value is its
    /// text borrows it).
    fn convert_fn(&mut self) {
        self.line("fn ty_convert<'a>(kind: usize, s: &'a str, l: Loc, cx: TyCx<'a>) -> Option<TyResult<StackValue<'a>>> {");
        self.line("    match kind {");
        for (code, k, convert) in layout::conversions(self.c) {
            let tok = &self.c.tokens[k];
            let body = match Some(convert) {
                None => continue,
                Some(Convert::Identity) => "Some(Ok(StackValue::new(cx.a, s)))".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "Some(ty_int_of_string(s, l).map(|v| StackValue::new(cx.a, v)))".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "Some(ty_float_of_string(s, l).map(|v| StackValue::new(cx.a, v)))".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(k)) => {
                    let f = self.x.p.code.tokens[k];
                    let call = body::call(self.x, f, &["s".into()], || "l".into(), "cx", "");
                    match body::can_fail(self.x, f) {
                        true => format!("Some({}.map(|v| StackValue::new(cx.a, v)))", call),
                        false => format!("Some(Ok(StackValue::new(cx.a, {})))", call),
                    }
                }
                Some(Convert::Extern(i)) => format!(
                    "Some(cx.x.{}(cx.a, s).map_err(|m| ty_err(&m, l)).map(|v| StackValue::new(cx.a, v)))",
                    self.x.p.names.externs[i]
                ),
            };
            self.line(format!("        {} => {}, // {}", code, body, tok.display()));
        }
        self.line("        _ => None,");
        self.line("    }");
        self.line("}");
        self.line("");
    }

    /// `TY_DIALECTS`
    fn dialects(&mut self) {
        let Some(d) = &self.dialects else { return };
        let list = |xs: Vec<String>| xs.join(", ");
        let mut out = String::from("static TY_DIALECTS: TyDialects = TyDialects {\n    tables: TY_TABLES,\n    by_config: TY_BY_CONFIG,\n");
        let lexers = if self.c.tokens_vary { "lexers: TY_LEXERS,\n    lex_by_config: TY_LEX_BY_CONFIG" } else { "lexers: &[&TY_LEXER],\n    lex_by_config: &[0; TY_BY_CONFIG.len()]" };
        let _ = writeln!(out, "    {},\n    whens: &[", lexers);
        for w in &d.conditions {
            let _ = writeln!(out, "        ({}, {}),", rs_str(&w.what), rs_str(&w.text));
        }
        let holds: Vec<u8> = d.conditions.iter().flat_map(|w| w.holds.iter().map(|&h| h as u8)).collect();
        let _ = writeln!(out, "    ],\n    holds: {},\n    configs: {},", rs_bytes(&holds), d.tries.len());
        let _ = writeln!(out, "    prods: &[{}],", list(d.prod_when.iter().zip(&d.prod_live).map(|x| format!("{:?}", x)).collect()));
        let _ = writeln!(out, "    terms: &{:?},", d.term_when);
        let _ = writeln!(out, "    skips: &{:?},", self.lex.as_ref().unwrap().skips);
        let _ = writeln!(out, "    tries: &[{}],", list(d.tries.iter().map(|t| format!("&{:?}", t)).collect()));
        let _ = writeln!(out, "    glr: {},\n    fx: {},\n}};\n", self.c.glr, self.c.has_effects());
        self.out.push_str(&out);
    }

    /// The check of the type of a token's value
    fn token_ok(&mut self) {
        self.line("/// Whether the token's value has its terminal's type (the parser reads it as that type).");
        self.line("fn ty_token_ok<'a>(t: &Token<'a>) -> bool {");
        self.line("    match t.kind {");
        for (k, (t, ty)) in self.c.tokens.iter().zip(&self.x.tokens).enumerate() {
            if t.has_value && *self.x.types().get(*ty) != Type::Unit {
                self.line(format!("        {} => t.value.is::<{}>(),", k + FIRST_TOKEN, self.x.ty(*ty)));
            }
        }
        self.line("        _ => true,");
        self.line("    }");
        self.line("}");
        self.line("");
    }

    /// `ParseOptions`: what a parse can be told, with the features and levels if the spec has some
    fn parse_options(&mut self, features: bool, levels: bool) {
        self.line("/// How to parse: `ParseOptions { max_errors: 1, ..Default::default() }.parse_x(&arena, text)`.");
        self.line("#[derive(Clone, Debug)]");
        let lt = self.states_lifetime();
        self.line(format!("pub struct ParseOptions{} {{", lt));
        self.line("    /// Stop at this many syntax errors (0: the default, 100). With 1, nothing is done to go on after an error.");
        self.line("    pub max_errors: usize,");
        self.line("    /// How deep values may be nested (0: the default, 1000). Input that is nested deeper is an error, since");
        self.line("    /// code that follows a value may take stack for each level.");
        self.line("    pub max_depth: usize,");
        if features {
            self.line("    /// Which grammar the parser accepts");
            self.line(format!("    pub features: {},", self.x.p.names.features));
        }
        if levels {
            self.line("    /// The level each diagnostic is reported at");
            self.line(format!("    pub levels: {},", self.x.p.names.levels));
        }
        if self.dialects.is_some() {
            self.line("    /// If the text is of another dialect, parse it as that, and report at this level what is not");
            self.line("    /// of the one that `features` chooses. With `None` these are syntax errors.");
            self.line("    pub lenient: Option<Level>,");
        }
        if self.c.glr {
            self.line("    /// How much work the parse may take, if the input is ambiguous: this many reductions for each");
            self.line("    /// token read, and for 1000 more (0: the default, 200). An input that takes more is an error.");
            self.line("    pub glr_limit: usize,");
        }
        let states = &self.x.p.names.states;
        if !states.is_empty() {
            self.line("    /// The states of the handlers at the start; None: the initial ones of the spec");
            self.line(format!("    pub states: Option<{}{}>,", states, lt));
        }
        self.line("}");
        self.line("");
        self.line(format!("impl Default for ParseOptions{} {{", if lt.is_empty() { "" } else { "<'_>" }));
        self.line("    fn default() -> Self {");
        let mut fields = vec!["max_errors: TY_MAX_ERRORS", "max_depth: TY_MAX_DEPTH"];
        if features {
            fields.push("features: Default::default()");
        }
        if levels {
            fields.push("levels: Default::default()");
        }
        if self.dialects.is_some() {
            fields.push("lenient: None");
        }
        if self.c.glr {
            fields.push("glr_limit: TY_GLR_LIMIT");
        }
        if !states.is_empty() {
            fields.push("states: None");
        }
        self.line(format!("        ParseOptions {{ {} }}", fields.join(", ")));
        self.line("    }");
        self.line("}");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let multi = !c.features.is_empty();
        let has_diag = c.diagnostic_type.is_some();
        let (mut lp, mut la) = (String::new(), "");
        if has_diag {
            lp = format!(", levels: &{}", self.x.p.names.levels);
            la = ", levels";
        }
        let xp = if has_ext { ", x: &dyn Externs" } else { "" };
        let fx = c.has_effects();
        let states = self.x.p.names.states.clone();
        let lt = self.states_lifetime();
        // `ParseOptions<'a>` takes the lifetime of the methods
        let (olt, mlt) = if lt.is_empty() { ("", "<'a>") } else { (lt, "") };
        let cells = if fx { ", s: ty_state_cells(arena)" } else { "" };
        let cx = if has_ext { "ty_cx(arena, x)".to_string() } else { format!("TyCx {{ a: arena, x: &TY_NO_EXTERNS{} }}", cells) };
        let tables = if multi { "ty_tables(features)" } else { "&TY_TABLES" };
        let lex = if c.tokens_vary { "ty_lexer(features)" } else { "&TY_LEXER" };
        let diag = self.x.diagnostic();
        let report = diag.as_ref().map_or("Report".to_string(), |d| format!("Report<{}>", d));
        let diag_ty = diag.map_or(String::new(), |d| format!(", {}", d));
        if !c.lexers.is_empty() {
            let mut fp = if c.tokens_vary { format!(", features: {}", self.x.p.names.features) } else { String::new() };
            self.line("/// Split the input, which is copied into `arena`, into tokens. The last token is EOF; lexical");
            self.line("/// errors become ERROR tokens.");
            if !c.kept.is_empty() {
                self.line("/// `skipped` gets what the skips with names matched.");
                fp.push_str(", skipped: &mut SkippedList");
            }
            self.line(format!("pub fn tokenize<'a>(arena: &'a Arena, text: &str{}{}) -> Vec<Token<'a>> {{", xp, fp));
            if c.kept.is_empty() {
                self.line(format!("    ty_lexer_new({}, arena.alloc_str(text), {}).collect()", lex, cx));
            } else {
                self.line(format!("    let mut lexer = ty_lexer_new({}, arena.alloc_str(text), {});", lex, cx));
                self.line("    let tokens = lexer.by_ref().collect();");
                self.line("    *skipped = lexer.skipped;");
                self.line("    tokens");
            }
            self.line("}");
            self.line("");
        }
        self.parse_options(multi, has_diag);
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.x.ty(self.x.p.rules[rule]);
            let check = self.x.p.code.checks[k];
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.x.p.names.starts[k].base;
            let run = if c.glr { "ty_glr_run" } else { "ty_run" };
            let max = if c.glr { "o.max_errors, o.glr_limit" } else { "o.max_errors" };
            let otables = if multi { "ty_tables(o.features)" } else { "&TY_TABLES" };
            let olex = if c.tokens_vary { "ty_lexer(o.features)" } else { "&TY_LEXER" };
            if let Some(f) = check {
                self.check_fn(base, f, &ret);
            }
            // The parse of a token sequence, shared by the public functions
            let clone = if fx { " + Clone" } else { "" };
            // (With other dialects, the tables are not always those of the features)
            let (tparam, t) = if self.dialects.is_some() { (", t: &'static TyParseTables", "t") } else { ("", otables) };
            self.line(format!("fn ty_parse_{}<'a>(cx: TyCx<'a>{}, tokens: impl Iterator<Item = Token<'a>>{}, o: &ParseOptions{}) -> Parsed<{}{}> {{", base, tparam, clone, olt, ret, diag_ty));
            if !states.is_empty() && self.init_fails() {
                self.line("    let states = match o.states.map_or_else(|| ty_states(cx), Ok) {");
                self.line("        Ok(states) => states,");
                self.line("        Err(e) => return Parsed { value: None, errors: vec![ty_action_error(e)], diagnostics: vec![] },");
                self.line("    };");
            } else if fx {
                self.line(if states.is_empty() { "    let states = ();" } else { "    let states = o.states.unwrap_or_else(|| ty_states(cx));" });
            }
            self.line(format!("    let (v, errors) = {}({}, {}, tokens, {}, o.max_depth, cx{});", run, t, state, max, if fx { ", states" } else { "" }));
            self.line(format!("    let v = v.map(|v| ty_get::<{}>(&v));", ret));
            if check.is_some() {
                self.line(format!("    let diagnostics = v.map_or(vec![], |v| ty_check_{}(cx, v{}));", base, if has_diag { ", &o.levels" } else { "" }));
            } else {
                self.line("    let diagnostics = vec![];");
            }
            let skipped = if c.kept.is_empty() { "" } else { ", skipped: SkippedList::default()" };
            self.line(format!("    Parsed {{ value: v, errors, diagnostics{} }}", skipped));
            self.line("}");
            self.line("");
            let xa = if has_ext { ", x" } else { "" };
            if !c.lexers.is_empty() {
                self.line(format!("/// Parse the whole input as `{}`. The value and the diagnostics live in `arena`, into which the", r.name));
                self.line("/// text is copied; `to_owned`, `Owned::try_new` and `Owned::new_parsed` make values without a lifetime.");
                self.line(format!("pub fn parse_{}<'a>(arena: &'a Arena, text: &str{}) -> Parsed<{}{}> {{", base, xp, ret, diag_ty));
                self.line(format!("    ParseOptions::default().parse_{}(arena, text{})", base, xa));
                self.line("}");
                self.line("");
            }
            self.line("/// Parse a token sequence produced by an external lexer. It may leave out EOF (kind 0) at the end. A");
            self.line("/// token's value must have its terminal's type. ERROR tokens are reported as errors.");
            self.line(format!("pub fn parse_{}_tokens<'a>(arena: &'a Arena, tokens: Vec<Token<'a>>{}) -> Parsed<{}{}> {{", base, xp, ret, diag_ty));
            self.line(format!("    ParseOptions::default().parse_{}_tokens(arena, tokens{})", base, xa));
            self.line("}");
            self.line("");
            self.line(format!("impl{} ParseOptions{} {{", olt, olt));
            if !c.lexers.is_empty() {
                self.line(format!("    /// `parse_{}` with these options", base));
                self.line(format!("    pub fn parse_{}{}(&self, arena: &'a Arena, text: &str{}) -> Parsed<{}{}> {{", base, mlt, xp, ret, diag_ty));
                self.line(format!("        let (o, cx) = (self, {});", cx));
                // (A parser with effects may read the tokens twice)
                let tokens = match (c.kept.is_empty(), fx) {
                    (true, _) => "lexer",
                    (_, false) => "&mut lexer",
                    _ => "lexer.by_ref().collect::<Vec<_>>().into_iter()",
                };
                if self.dialects.is_some() {
                    self.line("        let text = arena.alloc_str(text);");
                    self.line("        let parse = |t: &'static TyParseTables, l: &'static TyLexTables| {");
                    if c.kept.is_empty() {
                        self.line(format!("            ty_parse_{}(cx, t, ty_lexer_new(l, text, cx), o)", base));
                    } else {
                        self.line("            let mut lexer = ty_lexer_new(l, text, cx);");
                        self.line(format!("            let mut parsed = ty_parse_{}(cx, t, {}, o);", base, tokens));
                        self.line("            parsed.skipped = lexer.skipped;");
                        self.line("            parsed");
                    }
                    self.line("        };");
                    self.line(format!("        let mut r = parse({}, {});", otables, olex));
                    self.line("        if ty_misread(&r.errors) {");
                    let start = match (states.is_empty(), self.init_fails()) {
                        _ if !fx => "",
                        (true, _) => ", ()",
                        (_, false) => ", o.states.unwrap_or_else(|| ty_states(cx))",
                        // (They were made before)
                        _ => ", o.states.unwrap_or_else(|| ty_states(cx).ok().unwrap())",
                    };
                    self.line(format!("            if let Some((other, why)) = ty_dialect(&TY_DIALECTS, ty_config(o.features), {}, text, {}, o.max_depth, cx{}) {{", state, if c.glr { "o.glr_limit" } else { "0" }, start));
                    self.line("                let Some(level) = o.lenient else {");
                    self.line("                    r.errors = ty_requires(r.errors, why, o.max_errors);");
                    self.line("                    return r;");
                    self.line("                };");
                    self.line("                let why = ty_reasons(r.errors, why);");
                    self.line("                r = parse(TY_DIALECTS.table(other), TY_DIALECTS.lexer(other));");
                    self.line("                if level != Level::None {");
                    self.line("                    r.diagnostics.splice(0..0, why.into_iter().map(|e| ty_report(level, None, ty_unfailed(e))));");
                    self.line("                }");
                    self.line("            }");
                    self.line("        }");
                    self.line("        r");
                } else if c.kept.is_empty() {
                    self.line(format!("        ty_parse_{}(cx, ty_lexer_new({}, arena.alloc_str(text), cx), o)", base, olex));
                } else {
                    self.line(format!("        let mut lexer = ty_lexer_new({}, arena.alloc_str(text), cx);", olex));
                    self.line(format!("        let mut parsed = ty_parse_{}(cx, {}, o);", base, tokens));
                    self.line("        parsed.skipped = lexer.skipped;");
                    self.line("        parsed");
                }
                self.line("    }");
                self.line("");
            }
            self.line(format!("    /// `parse_{}_tokens` with these options", base));
            self.line(format!("    pub fn parse_{}_tokens{}(&self, arena: &'a Arena, tokens: Vec<Token<'a>>{}) -> Parsed<{}{}> {{", base, mlt, xp, ret, diag_ty));
            self.line(format!("        let (o, cx) = (self, {});", cx));
            if fx {
                self.line(format!("        let tokens: Vec<Token<'a>> = ty_check_tokens({}, cx, tokens).collect();", otables));
                self.line(format!("        ty_parse_{}(cx, {}tokens.iter().cloned(), o)", base, if self.dialects.is_some() { format!("{}, ", otables) } else { String::new() }));
            } else if self.dialects.is_some() {
                self.line(format!("        ty_parse_{}(cx, {}, ty_check_tokens({}, cx, tokens), o)", base, otables, otables));
            } else {
                self.line(format!("        ty_parse_{}(cx, ty_check_tokens({}, cx, tokens), o)", base, otables));
            }
            self.line("    }");
            self.line("}");
            self.line("");
            // `check_<rule>`: the check function on a value of the rule
            if check.is_some() {
                self.line(format!("/// What `#[check]` reports on a value of `{}`, in the order it reports it. An error raised in", r.name));
                self.line("/// the check function (`fail`) is the last report, an error. The diagnostics live in `arena`.");
                self.line(format!("pub fn check_{}<'a>(arena: &'a Arena, value: {}{}{}) -> Vec<{}> {{", base, ret, xp, lp, report));
                self.line(format!("    ty_check_{}({}, value{})", base, cx, la));
                self.line("}");
                self.line("");
            }
            if c.glr {
                continue;
            }
            self.line("/// Entry point of the checkpoint API: the values it builds live in `arena`.");
            let mut fparam = if multi { format!(", features: {}", self.x.p.names.features) } else { String::new() };
            if !states.is_empty() {
                self.line("/// `states`: of the handlers; None: the initial ones of the spec.");
                fparam += &format!(", states: Option<{}{}>", states, lt);
            }
            let (xp, cx) = if has_ext { (", x: &'a dyn Externs", format!("TyCx {{ a: arena, x{} }}", cells)) } else { ("", cx.clone()) };
            self.line(format!("pub fn start_{}<'a>(arena: &'a Arena{}{}) -> Checkpoint<'a> {{", base, xp, fparam));
            if !fx {
                self.line(format!("    ty_start({}, {}, {})", tables, state, cx));
            } else if states.is_empty() {
                self.line(format!("    ty_start({}, {}, {}, ())", tables, state, cx));
            } else {
                self.line(format!("    let cx = {};", cx));
                if self.init_fails() {
                    self.line("    let states = match states.map_or_else(|| ty_states(cx), Ok).map_err(ty_action_error) {");
                    self.line("        Ok(states) => states,");
                    self.line("        Err(error) => return Checkpoint::Rejected { errors: vec![error.clone()], error },");
                    self.line("    };");
                } else {
                    self.line("    let states = states.unwrap_or_else(|| ty_states(cx));");
                }
                self.line(format!("    ty_start({}, {}, cx, states)", tables, state));
            }
            self.line("}");
            self.line("");
        }
    }
}
