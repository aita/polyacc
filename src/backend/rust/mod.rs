//! Rust backend: generates a single Rust module file (`mod calc;`) with the types, lexer, parser tables,
//! runtime and the public API (`parse_<start>`, `try_parse_<start>`, `start_<start>`, `tokenize`, `to_sexp`).
//! No external crates.
//!
//! The parser and the actions build `Copy` values in an `Arena` the caller passes in (handles,
//! `&'a [T]`, `&'a str`; DESIGN §6.5). `Owned<T>` keeps a value together with its arena.

use super::layout::{self, LexLayout, Nums, ParseLayout};
use super::{camel_case, snake_case, OutputFile};
use crate::elab::types::{Builtin, Ty, TypeKind};
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, Variants, FIRST_TOKEN};
use crate::ir::code::{FunId, Type};
use std::fmt::Write as _;
use types::Cx;

mod body;
pub mod style;
mod types;
#[cfg(test)]
pub(crate) use body::POLICY;

const RUNTIME: &str = include_str!("runtime.rs");
const ARENA_RUNTIME: &str = include_str!("arena_rt.rs");
const ARENA_GLR: &str = "
impl Arena {
    /// How much work a parse into this arena may take, if the input is ambiguous: this many
    /// reductions for each token read, and for 1000 more; 0 for no limit. The default is 200. An
    /// input that takes more is an error.
    pub fn set_glr_limit(&self, reductions: usize) {
        self.glr_limit.set(reductions);
    }
}
";

/// What the generated code defines for the runtime (`runtime.rs`): the values on the stack are
/// arena values, and actions get the arena and the externs.
const GLUE: &str = r#"/// A value on the parser's stack
type TyV<'a> = Value<'a>;

/// What actions and conversions get: the arena the values go in, and the externs.
#[derive(Clone, Copy)]
struct TyCx<'a> {
    a: &'a Arena,
    x: &'a dyn Externs,
}

type TyActionFn = for<'a> fn(&[TyV<'a>], &[Loc], Loc, TyCx<'a>) -> TyResult<TyV<'a>>;
type TyConvertFn = for<'a> fn(usize, &'a str, Loc, TyCx<'a>) -> Option<TyResult<TyV<'a>>>;

fn ty_unit<'a>() -> TyV<'a> {
    Value::unit()
}

/// The value of the error symbol (and of an ERROR token)
fn ty_err_val<'a>(cx: TyCx<'a>, e: &SyntaxError) -> TyV<'a> {
    Value::new(cx.a, ErrorValue::new(cx.a, e))
}

fn ty_val_err(v: &TyV<'_>) -> Option<SyntaxError> {
    v.get::<ErrorValue<'_>>().map(|e| e.to_error())
}

/// A token given to the parser must have a value of its terminal's type. One of a kind that is none
/// of the grammar's becomes an error token: the tables have no rows for it.
fn ty_check_token<'a>(t: &TyParseTables, cx: TyCx<'a>, tok: Token<'a>) -> Token<'a> {
    if tok.kind >= t.term_names.len() {
        let e = SyntaxError { loc: tok.loc, message: format!("unknown token kind {}", tok.kind), expected: vec![], found: ty_py_repr(tok.text) };
        return Token { kind: 1, value: ty_err_val(cx, &e), ..tok };
    }
    assert!(ty_token_ok(&tok), "polypact: the value of a token of kind {} has the wrong type", tok.kind);
    tok
}

fn ty_check_tokens<'a>(t: &TyParseTables, cx: TyCx<'a>, tokens: Vec<Token<'a>>) -> impl Iterator<Item = Token<'a>> {
    tokens.into_iter().map(|tok| ty_check_token(t, cx, tok)).collect::<Vec<_>>().into_iter()
}

"#;

/// The externs of a parse that ends before the function that got them does
const TY_CX_FN: &str = r#"/// The context of a function that borrows the externs only until it returns.
fn ty_cx<'a>(a: &'a Arena, x: &dyn Externs) -> TyCx<'a> {
    // Safety: every parse state that holds the context is gone when the function that called this
    // returns, and the values in the arena cannot refer to the externs: the methods of `Externs`
    // return data of any lifetime the caller chooses, not of `self`.
    TyCx { a, x: unsafe { std::mem::transmute::<&dyn Externs, &'a dyn Externs>(x) } }
}

"#;

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
    "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro", "override",
    "priv", "typeof", "unsized", "virtual", "yield", "try", "gen", "union",
];

/// Type-level names that generated types must not take (std prelude and the runtime's names).
const RESERVED_TYPES: &[&str] = &[
    "Option", "Some", "None", "Result", "Ok", "Err", "String", "Vec", "Box", "Rc", "Arc", "Clone", "Copy", "Send", "Sync", "Sized",
    "Drop", "Fn", "FnMut", "FnOnce", "Default", "Iterator", "IntoIterator", "Eq", "PartialEq", "Ord", "PartialOrd", "ToString", "Into",
    "From", "Pos", "Loc", "SyntaxError", "ErrorValue", "ParseResult", "Value", "Token", "ActionError", "Element", "Item", "Env",
    "HandlingError", "Checkpoint", "Externs", "NoExterns", "Sexp", "Debug", "Display", "Level", "DiagnosticInfo", "Report", "Map",
    "Arena", "ArenaValue", "Family", "Owned", "Borrowed", "PhantomData", "TypeId", "Cell", "MaybeUninit",
    // Internal names of the generated code; those of the runtime are found by `declared_type`
    "TyActionFn", "TyConvertFn", "TyCx", "TyV", "TyActCells", "TyGotoCells",
    "TyActBase", "TyActDefault", "TyGotoBase", "TyStateKernel", "TyStateError", "TyCat", "TyLexClass", "TyLexTrans", "TyLexAccept",
    "TyLexer", "TyShared", "TyScratch", "TyStack", "TyDiag",
];

/// The type that a line of the runtime declares
fn declared_type(line: &'static str) -> Option<&'static str> {
    let line = line.strip_prefix("pub ").unwrap_or(line);
    let name = ["struct ", "enum ", "trait ", "type ", "union "].iter().find_map(|k| line.strip_prefix(k))?;
    name.split(|c: char| !c.is_ascii_alphanumeric()).next()
}

/// The types of the runtime
fn runtime_types() -> Vec<&'static str> {
    [RUNTIME, ARENA_RUNTIME].into_iter().flat_map(str::lines).flat_map(declared_type).collect()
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
pub fn unsupported(c: &Checked, g: &Grammar) -> Vec<String> {
    let effects = super::effects_unsupported(c, "Rust");
    if !effects.is_empty() {
        return effects;
    }
    fn too_wide(t: &Ty) -> bool {
        match t {
            Ty::Tuple(ts) => ts.len() > 8 || ts.iter().any(too_wide),
            Ty::List(x) | Ty::Option(x) => too_wide(x),
            Ty::Map(k, v) => too_wide(k) || too_wide(v),
            _ => false,
        }
    }
    let mut out = Vec::new();
    for n in &g.nonterms {
        if too_wide(&n.ty) {
            out.push(format!("`{}` has type `{}`; tuples wider than 8 are not supported by the Rust backend", n.name, c.types.show(&n.ty)));
        }
    }
    for d in &c.types.decls {
        let tys: Vec<Ty> = match &d.kind {
            TypeKind::Variant(cs) => cs.iter().flat_map(|ct| ct.payload.tys()).collect(),
            TypeKind::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
            TypeKind::Pending => vec![],
        };
        if tys.iter().any(too_wide) {
            out.push(format!("type `{}` uses a tuple wider than 8, which the Rust backend does not support", d.name));
        }
    }
    for f in &c.funs {
        if f.params.iter().map(|(_, t)| t).chain(std::iter::once(&f.ret)).any(too_wide) {
            out.push(format!("function `{}` uses a tuple wider than 8, which the Rust backend does not support", f.name));
        }
    }
    out
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let p = Program::new(c, g, &style::RustStyle);
    let x = Cx::new(&p, g);
    let mut e = Emitter { c, g, v, x: &x, tables: layout::parse_layout(c, g, v), lex: (!c.lexers.is_empty()).then(|| layout::lex_layout(c)), out: String::new() };
    e.emit_all();
    OutputFile { path: format!("{}.rs", module_name(&c.name)), contents: e.out }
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
        self.line("use std::rc::Rc;");
        self.line("");
        self.out.push_str(GLUE);
        if !c.externs.is_empty() {
            self.out.push_str(TY_CX_FN);
        }
        self.line("/// The type of the diagnostics in reports");
        let diag = self.x.diagnostic().unwrap_or("()".into());
        self.line(format!("type TyDiag<'a> = {};", diag));
        self.line("");
        self.table_types();
        self.out.push_str(RUNTIME);
        self.line("");
        self.out.push_str(ARENA_RUNTIME);
        if self.c.glr {
            self.out.push_str(ARENA_GLR);
        }
        self.line("");
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.actions_and_tables();
        self.lexer();
        self.token_ok();
        self.sexp();
        self.api();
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
            let disp = &self.g.terminals[i].name;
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
            self.line(format!("/// Values of feature `{}`, in order.", f.name));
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
        self.line("    let cx_ = TyCx { a: scratch.arena(), x: cx.x };");
        let call = body::call(self.x, f, &["v".into()], || "NO_LOC".into(), "&r_");
        self.line(format!("    let res = {};", if body::can_fail(self.x, f) { call } else { format!("Ok({})", call) }));
        self.line("    r_.finish(res)");
        self.line("}");
        self.line("");
    }

    fn actions_and_tables(&mut self) {
        body::functions(self.x, &mut self.out);
        let fns = body::actions(self.x, &mut self.out);
        let g = self.g;
        self.line("static TY_PRODS: &[(usize, usize, TyActionFn)] = &[");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            self.line(format!("    ({}, {}, {} as TyActionFn), // {}", pr.lhs, pr.rhs.len(), f, g.show_prod(p, None)));
        }
        self.line("];");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { rs_str("end of input") } else { rs_str(&g.terminals[i].name) }).collect();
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
                "    TyErrInfo {{ expects: {}, ctx: {}, bracket: {} }},",
                e.expects,
                rs_str(&e.ctx),
                e.bracket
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
        let (terms, nts) = crate::backend::repair_tables(self.c, self.g);
        let terms: Vec<String> = terms.iter().map(|x| x.to_string()).collect();
        self.line(format!("    repair_terms: &[{}],", terms.join(", ")));
        let nts: Vec<String> = nts.iter().map(|(n, p)| format!("({}, {})", n, p)).collect();
        self.line(format!("    repair_nts: &[{}],", nts.join(", ")));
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
        self.line("};");
        self.line("");
    }

    /// The conversion of a token's text to its value  (a token whose value is its
    /// text borrows it).
    fn convert_fn(&mut self) {
        self.line("fn ty_convert<'a>(kind: usize, s: &'a str, l: Loc, cx: TyCx<'a>) -> Option<TyResult<Value<'a>>> {");
        self.line("    match kind {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let body = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "Some(Ok(Value::new(cx.a, s)))".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "Some(ty_int_of_string(s, l).map(|v| Value::new(cx.a, v)))".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "Some(ty_float_of_string(s, l).map(|v| Value::new(cx.a, v)))".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(_)) => unreachable!("rejected"),
                Some(Convert::Extern(i)) => format!(
                    "Some(cx.x.{}(cx.a, s).map_err(|m| ty_err(&m, l)).map(|v| Value::new(cx.a, v)))",
                    self.x.p.names.externs[i]
                ),
            };
            self.line(format!("        {} => {}, // {}", k + FIRST_TOKEN, body, tok.display()));
        }
        self.line("        _ => None,");
        self.line("    }");
        self.line("}");
        self.line("");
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

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let multi = !c.features.is_empty();
        let has_diag = c.diagnostic_type.is_some();
        // Parameters after the input: the externs, the features, the levels
        let mut tail_p = String::new();
        let mut tail_a = String::new();
        if multi {
            tail_p.push_str(&format!(", features: {}", self.x.p.names.features));
            tail_a.push_str(", features");
        }
        let (mut lp, mut la) = (String::new(), "");
        if has_diag {
            lp = format!(", levels: &{}", self.x.p.names.levels);
            la = ", levels";
        }
        tail_p.push_str(&lp);
        tail_a.push_str(la);
        let xp = if has_ext { ", x: &dyn Externs" } else { "" };
        let cx = if has_ext { "ty_cx(arena, x)" } else { "TyCx { a: arena, x: &TY_NO_EXTERNS }" };
        let tables = if multi { "ty_tables(features)" } else { "&TY_TABLES" };
        let lex = if c.tokens_vary { "ty_lexer(features)" } else { "&TY_LEXER" };
        let diag = self.x.diagnostic();
        let report = diag.as_ref().map_or("Report".to_string(), |d| format!("Report<{}>", d));
        let diag_ty = diag.map_or(String::new(), |d| format!(", {}", d));
        if !c.lexers.is_empty() {
            let fp = if c.tokens_vary { format!(", features: {}", self.x.p.names.features) } else { String::new() };
            self.line("/// Split the input, which is copied into `arena`, into tokens. The last token is EOF; lexical");
            self.line("/// errors become ERROR tokens.");
            self.line(format!("pub fn tokenize<'a>(arena: &'a Arena, text: &str{}{}) -> Vec<Token<'a>> {{", xp, fp));
            self.line(format!("    ty_lexer_new({}, arena.alloc_str(text), {}).collect()", lex, cx));
            self.line("}");
            self.line("");
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.x.ty(self.x.p.rules[rule]);
            let check = self.x.p.code.checks[k];
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.x.p.names.starts[k].base;
            let run = if c.glr { "ty_glr_run" } else { "ty_run" };
            let run_rec = if c.glr { "ty_glr_run_recover" } else { "ty_run_recover" };
            let limit = if c.glr { ", cx.a.glr_limit.get()" } else { "" };
            if let Some(f) = check {
                self.check_fn(base, f, &ret);
            }
            // The parse of a token sequence, shared by the public functions
            self.line(format!("fn ty_parse_{}<'a>(cx: TyCx<'a>, tokens: impl Iterator<Item = Token<'a>>{}) -> Result<{}, SyntaxError> {{", base, tail_p, ret));
            self.line(format!("    let v = {}({}, {}, tokens{}, cx).map(|v| ty_get::<{}>(&v))?;", run, tables, state, limit, ret));
            if check.is_some() {
                // `#[check(f)]`: the first error-level report fails the parse
                self.line(format!("    if let Some(r) = ty_check_{}(cx, v{}).iter().find(|r| r.level == Level::Error) {{", base, la));
                self.line("        return Err(ty_report_error(r));");
                self.line("    }");
            }
            self.line("    Ok(v)");
            self.line("}");
            self.line("");
            self.line(format!("fn ty_try_parse_{}<'a>(cx: TyCx<'a>, tokens: impl Iterator<Item = Token<'a>>{}) -> ParseResult<{}{}> {{", base, tail_p, ret, diag_ty));
            self.line(format!("    let (v, errors, accepted) = {}({}, {}, tokens{}, cx);", run_rec, tables, state, limit));
            self.line(format!("    let v = v.map(|v| ty_get::<{}>(&v));", ret));
            if check.is_some() {
                self.line(format!("    let diagnostics = v.map_or(vec![], |v| ty_check_{}(cx, v{}));", base, la));
            } else {
                self.line("    let diagnostics = vec![];");
            }
            self.line("    ParseResult { value: v, errors, accepted, diagnostics }");
            self.line("}");
            self.line("");
            if !c.lexers.is_empty() {
                self.line(format!("/// Parse the whole input as `{}`. Stops at the first error. The value lives in `arena`, into", r.name));
                self.line("/// which the text is copied; `to_owned` and `Owned::try_new` make a value without a lifetime.");
                self.line(format!("pub fn parse_{}<'a>(arena: &'a Arena, text: &str{}{}) -> Result<{}, SyntaxError> {{", base, xp, tail_p, ret));
                self.line(format!("    let cx = {};", cx));
                self.line(format!("    ty_parse_{}(cx, ty_lexer_new({}, arena.alloc_str(text), cx){})", base, lex, tail_a));
                self.line("}");
                self.line("");
                self.line(format!("/// Parse the whole input as `{}` with error recovery. The value and the diagnostics live in", r.name));
                self.line("/// `arena`; `Owned::new_result` makes a result without a lifetime.");
                self.line(format!("pub fn try_parse_{}<'a>(arena: &'a Arena, text: &str{}{}) -> ParseResult<{}{}> {{", base, xp, tail_p, ret, diag_ty));
                self.line(format!("    let cx = {};", cx));
                self.line(format!("    ty_try_parse_{}(cx, ty_lexer_new({}, arena.alloc_str(text), cx){})", base, lex, tail_a));
                self.line("}");
                self.line("");
            }
            self.line("/// Parse a token sequence produced by an external lexer. It must end with EOF (kind 0). A");
            self.line("/// token's value must have its terminal's type.");
            self.line(format!("pub fn parse_{}_tokens<'a>(arena: &'a Arena, tokens: Vec<Token<'a>>{}{}) -> Result<{}, SyntaxError> {{", base, xp, tail_p, ret));
            self.line(format!("    let cx = {};", cx));
            self.line(format!("    let tokens = ty_check_tokens({}, cx, tokens);", tables));
            self.line(format!("    ty_parse_{}(cx, tokens{})", base, tail_a));
            self.line("}");
            self.line("");
            self.line("/// Parse a token sequence with error recovery. ERROR tokens are reported as errors.");
            self.line(format!("pub fn try_parse_{}_tokens<'a>(arena: &'a Arena, tokens: Vec<Token<'a>>{}{}) -> ParseResult<{}{}> {{", base, xp, tail_p, ret, diag_ty));
            self.line(format!("    let cx = {};", cx));
            self.line(format!("    let tokens = ty_check_tokens({}, cx, tokens);", tables));
            self.line(format!("    ty_try_parse_{}(cx, tokens{})", base, tail_a));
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
            let fparam = if multi { format!(", features: {}", self.x.p.names.features) } else { String::new() };
            let (xp, cx) = if has_ext { (", x: &'a dyn Externs", "TyCx { a: arena, x }") } else { ("", cx) };
            self.line(format!("pub fn start_{}<'a>(arena: &'a Arena{}{}) -> Checkpoint<'a> {{", base, xp, fparam));
            self.line(format!("    ty_start({}, {}, {})", tables, state, cx));
            self.line("}");
            self.line("");
        }
    }
}
