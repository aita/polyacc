//! Rust backend: generates a single Rust module file (`mod calc;`) with the types, lexer, parser tables,
//! runtime and the public API (`parse_<start>`, `try_parse_<start>`, `start_<start>`, `tokenize`, `to_sexp`).
//! No external crates.
//!
//! Two tiers (DESIGN §6.5): the parser and the actions build `Copy` values in an `Arena` the caller
//! passes in (module `arena`: handles, `&'a [T]`, `&'a str`), and the owned API copies them into
//! immutable, cheaply cloned owned values (`Rc` wrappers, `Rc<[T]>`, `String`).

use super::layout::{self, LexLayout, Nums, ParseLayout};
use super::{camel_case, snake_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::{assign_arms, tail_arms, Arm, Body, Tail};
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert};
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

const RUNTIME: &str = include_str!("runtime.rs");
const ARENA_RUNTIME: &str = include_str!("arena_rt.rs");

/// What the generated code defines for the runtime (`runtime.rs`): the values on the stack are
/// arena values, and actions get the arena and the externs.
const GLUE: &str = r#"#[allow(unused_imports)]
pub use arena::{Arena, ArenaValue, ToArena, ToOwnedValue};

/// A value on the parser's stack: an arena value (`arena::Value`).
type TyV<'a> = arena::Value<'a>;

/// What actions and conversions get: the arena the values go in, and the externs.
#[derive(Clone, Copy)]
struct TyCx<'a> {
    a: &'a Arena,
    x: &'a dyn Externs,
}

type TyActionFn = for<'a> fn(&[TyV<'a>], &[Loc], Loc, TyCx<'a>) -> TyResult<TyV<'a>>;
type TyConvertFn = for<'a> fn(usize, &'a str, Loc, TyCx<'a>) -> Option<TyResult<TyV<'a>>>;

fn ty_unit<'a>() -> TyV<'a> {
    arena::Value::unit()
}

/// The value of the error symbol (and of an ERROR token)
fn ty_err_val<'a>(cx: TyCx<'a>, e: &SyntaxError) -> TyV<'a> {
    arena::Value::new(cx.a, arena::SyntaxError::new_in(cx.a, e))
}

fn ty_val_err(v: &TyV<'_>) -> Option<SyntaxError> {
    v.get::<arena::SyntaxError<'_>>().map(|e| e.to_owned())
}

/// A token given to the checkpoint API must have a value of its terminal's type.
fn ty_check_token(t: &TyToken<'_>) {
    assert!(arena::ty_token_ok(t), "polyacc: the value of a token of kind {} has the wrong type", t.kind);
}

"#;

/// The owned tier's tokens.
const OWNED_RUNTIME: &str = r#"/// The value of an owned token (`Token::value`): `value_as` reads it.
pub type Value = Rc<dyn Any>;

/// One token of the owned tier (`tokenize`, `parse_<start>_tokens`). `kind` is a `TOK_*`
/// constant; kind 1 (ERROR) carries a `SyntaxError`.
#[derive(Clone)]
pub struct Token {
    pub kind: usize,
    pub value: Value,
    pub loc: Loc,
    pub text: String,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Token({}, {:?}, {})", self.kind, self.text, self.loc)
    }
}

impl Token {
    /// A token with a typed value.
    pub fn new<T: 'static>(kind: usize, value: T, loc: Loc, text: &str) -> Token {
        Token { kind, value: Rc::new(value), loc, text: text.to_string() }
    }
}

/// The value of an owned token without one: one shared `()` per thread.
fn ty_owned_unit() -> Value {
    thread_local!(static TY_UNIT: Value = Rc::new(()));
    TY_UNIT.with(|u| u.clone())
}

/// Downcast the value of an owned token.
pub fn value_as<T: Clone + 'static>(v: &Value) -> Option<T> {
    v.downcast_ref::<T>().cloned()
}
"#;

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
    "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro", "override",
    "priv", "typeof", "unsized", "virtual", "yield", "try", "gen", "union",
];

/// Type-level names that generated types must not take (std prelude and the runtime's public names).
const RESERVED_TYPES: &[&str] = &[
    "Option", "Some", "None", "Result", "Ok", "Err", "String", "Vec", "Box", "Rc", "Any", "Clone", "Copy", "Send", "Sync", "Sized",
    "Drop", "Fn", "FnMut", "FnOnce", "Default", "Iterator", "Eq", "PartialEq", "Ord", "PartialOrd", "ToString", "Into", "From",
    "Pos", "Loc", "List", "SyntaxError", "ParseResult", "Value", "Token", "ActionError", "Element", "Item", "Env", "HandlingError",
    "Checkpoint", "Externs", "NoExterns", "Sexp", "Debug", "Display", "Level", "DiagnosticInfo", "Report", "Map", "HashMap",
    "RefCell", "Arena", "ArenaValue", "ToOwnedValue", "ToArena", "PhantomData", "TypeId", "Cell", "MaybeUninit",
    // Internal names of the runtime
    "TyActionFn", "TyBuilder", "TyConvertFn", "TyErrList", "TyFrame", "TyLexTables", "TyParseTables", "TyResult", "TyCx", "TyV",
    "TyToken", "TyMapNode", "TyMapLink", "TyReporter", "TyInsert", "TyNums", "TyCells", "TyErrInfo", "TyActCells", "TyGotoCells",
    "TyActBase", "TyActDefault", "TyGotoBase", "TyStateKernel", "TyStateError", "TyLexClass", "TyLexTrans", "TyLexAccept",
];

/// Value-level names locals must avoid.
const RESERVED_VALUES: &[&str] = &["v_", "l_", "loc_", "x_", "r_", "cx_", "d_", "to_sexp", "tokenize", "fmt"];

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
    let names = Names::new(c, g);
    let mut e = Emitter { c, g, v, n: &names, tables: layout::parse_layout(c, g, v), lex: (!c.lexers.is_empty()).then(|| layout::lex_layout(c)), out: String::new(), ar: String::new() };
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
    /// TypeId -> `ExprKind` / `DefData` (variants / records)
    inner: Vec<String>,
    /// TypeId -> `ExprNode` (variants)
    node: Vec<String>,
    /// TypeId -> whether the arena tier's `ExprKind` / `DefData` (and `ExprNode`) hold
    /// references into the arena, so that they take the lifetime `'a`
    inner_lt: Vec<bool>,
    /// (TypeId, constructor) -> enum variant name
    ctor: HashMap<(TypeId, usize), String>,
    term: Vec<String>,
    kinds: Vec<Kind>,
    /// Struct of the feature settings (`Features`), and the enum of each enumerated feature
    features: String,
    feature_enum: Vec<String>,
    /// Struct of the diagnostics' levels (`Levels`), when the spec declares diagnostics
    levels: String,
    /// The type of the diagnostics in reports: `Diagnostic`, or `()` without declarations
    diag: String,
}

impl Names {
    fn diag(&self) -> &str {
        &self.diag
    }

    fn new(c: &Checked, g: &Grammar) -> Names {
        let mut taken: HashSet<String> = RESERVED_TYPES.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        let mut claim = |base: String| {
            let mut cand = if base.is_empty() { "T".to_string() } else { base };
            while taken.contains(&cand) {
                cand.push('_');
            }
            taken.insert(cand.clone());
            cand
        };
        let (mut ty, mut inner, mut node, mut kinds) = (vec![], vec![], vec![], vec![]);
        for (i, d) in c.types.decls.iter().enumerate() {
            let kind = if TypeId(i as u32) == c.syntax_error_type {
                Kind::SyntaxError
            } else {
                match &d.kind {
                    TypeKind::Variant(_) if d.is_enum() => Kind::Enum,
                    TypeKind::Variant(_) => Kind::Variant,
                    TypeKind::Record(_) => Kind::Record,
                    TypeKind::Pending => Kind::Pending,
                }
            };
            kinds.push(kind);
            if kind == Kind::SyntaxError {
                ty.push("SyntaxError".into());
                inner.push(String::new());
                node.push(String::new());
                continue;
            }
            let base = claim(camel_case(&d.name));
            inner.push(match kind {
                Kind::Variant => claim(format!("{}Kind", base)),
                Kind::Record => claim(format!("{}Data", base)),
                _ => String::new(),
            });
            node.push(if kind == Kind::Variant { claim(format!("{}Node", base)) } else { String::new() });
            ty.push(base);
        }
        let mut ctor = HashMap::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if let TypeKind::Variant(cs) = &d.kind {
                for (k, ct) in cs.iter().enumerate() {
                    let n = if KEYWORDS.contains(&ct.name.as_str()) { format!("{}_", ct.name) } else { ct.name.clone() };
                    ctor.insert((TypeId(i as u32), k), n);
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
        let term = terminal_idents(g, c).into_iter().map(|t| format!("TOK_{}", t.to_ascii_uppercase())).collect();
        let diag = c.diagnostic_type.map_or("()".to_string(), |d| ty[d.0 as usize].clone());
        let mut n = Names { ty, inner, node, inner_lt: vec![], ctor, term, kinds, features, feature_enum, levels, diag };
        n.inner_lt = c
            .types
            .decls
            .iter()
            .map(|d| match &d.kind {
                TypeKind::Variant(cs) => cs.iter().flat_map(|ct| ct.payload.tys()).any(|t| n.has_lt(&t)),
                TypeKind::Record(fs) => fs.iter().any(|f| n.has_lt(&f.ty)),
                TypeKind::Pending => false,
            })
            .collect();
        n
    }

    fn kind(&self, id: TypeId) -> Kind {
        self.kinds[id.0 as usize]
    }

    fn field(name: &str) -> String {
        let f = snake_case(name);
        if KEYWORDS.contains(&f.as_str()) || f.is_empty() {
            format!("{}_", f)
        } else {
            f
        }
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        c.types.record_fields(ty).unwrap().iter().map(|f| Self::field(&f.name)).collect()
    }

    fn rs(&self, t: &Ty) -> String {
        match t {
            Ty::Int => "i64".into(),
            Ty::Float => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "String".into(),
            Ty::Loc => "Loc".into(),
            Ty::Unit => "()".into(),
            Ty::Named(id) => self.ty[id.0 as usize].clone(),
            Ty::List(x) => format!("List<{}>", self.rs(x)),
            Ty::Option(x) => format!("Option<{}>", self.rs(x)),
            Ty::Map(k, v) => format!("Map<{}, {}>", self.rs(k), self.rs(v)),
            Ty::Tuple(ts) => format!("({},)", ts.iter().map(|t| self.rs(t)).collect::<Vec<_>>().join(", ")),
            Ty::Var(_) | Ty::Error => "()".into(),
        }
    }

    /// Whether the arena tier's type for `t` holds a reference into the arena (or the input)
    fn has_lt(&self, t: &Ty) -> bool {
        match t {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Loc | Ty::Unit | Ty::Var(_) | Ty::Error => false,
            Ty::String | Ty::List(_) | Ty::Map(..) => true,
            Ty::Named(id) => self.kind(*id) != Kind::Enum,
            Ty::Option(x) => self.has_lt(x),
            Ty::Tuple(ts) => ts.iter().any(|t| self.has_lt(t)),
        }
    }

    /// `ExprKind` / `DefData` of the arena tier, with its lifetime if it has one
    fn inner_a(&self, id: TypeId) -> String {
        let i = id.0 as usize;
        if self.inner_lt[i] {
            format!("{}<'a>", self.inner[i])
        } else {
            self.inner[i].clone()
        }
    }

    /// The arena tier's type for `t` (in the `arena` module, with the lifetime `'a`)
    fn ra(&self, t: &Ty) -> String {
        match t {
            Ty::String => "&'a str".into(),
            Ty::Named(id) => match self.kind(*id) {
                Kind::Enum => self.ty[id.0 as usize].clone(),
                _ => format!("{}<'a>", self.ty[id.0 as usize]),
            },
            Ty::List(x) => format!("&'a [{}]", self.ra(x)),
            Ty::Option(x) => format!("Option<{}>", self.ra(x)),
            Ty::Map(k, v) => format!("Map<'a, {}, {}>", self.ra(k), self.ra(v)),
            Ty::Tuple(ts) => format!("({},)", ts.iter().map(|t| self.ra(t)).collect::<Vec<_>>().join(", ")),
            _ => self.rs(t),
        }
    }

    /// The owned tier's type for `t`, as written in the `arena` module
    fn rso(&self, t: &Ty) -> String {
        match t {
            Ty::Named(id) => format!("super::{}", self.ty[id.0 as usize]),
            Ty::List(x) => format!("List<{}>", self.rso(x)),
            Ty::Option(x) => format!("Option<{}>", self.rso(x)),
            Ty::Map(k, v) => format!("super::Map<{}, {}>", self.rso(k), self.rso(v)),
            Ty::Tuple(ts) => format!("({},)", ts.iter().map(|t| self.rso(t)).collect::<Vec<_>>().join(", ")),
            _ => self.rs(t),
        }
    }

    /// The owned diagnostic type of reports, as written in the `arena` module
    fn diag_o(&self) -> String {
        if self.diag == "()" {
            "()".into()
        } else {
            format!("super::{}", self.diag)
        }
    }
}

fn rs_str(s: &str) -> String {
    format!("{:?}", s)
}

fn rs_int(n: i64) -> String {
    if n == i64::MIN {
        "i64::MIN".into()
    } else if n < 0 {
        format!("({}_i64)", n)
    } else {
        format!("{}_i64", n)
    }
}

fn rs_float(f: f64) -> String {
    if f.is_nan() {
        return "f64::NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "f64::INFINITY".into() } else { "f64::NEG_INFINITY".into() };
    }
    let s = format!("{:?}", f);
    let s = if s.contains('.') || s.contains('e') { s } else { format!("{}.0", s) };
    if f < 0.0 {
        format!("({}_f64)", s)
    } else {
        format!("{}_f64", s)
    }
}

// ---------------- Whole file ----------------

struct Emitter<'a> {
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    n: &'a Names,
    tables: ParseLayout,
    /// None if the spec has no lexer
    lex: Option<LexLayout>,
    out: String,
    /// The `arena` module: the arena tier's types, the actions and functions
    ar: String,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// A line of the `arena` module
    fn aline(&mut self, s: impl AsRef<str>) {
        self.ar.push_str(s.as_ref());
        self.ar.push('\n');
    }

    fn emit_all(&mut self) {
        let c = self.c;
        self.line(format!("//! {} parser. Generated by polyacc; do not edit.", c.name));
        self.line("#![allow(dead_code, unused_variables, unused_mut, unused_parens, unused_braces, unreachable_code, unreachable_patterns)]");
        self.line("#![allow(non_snake_case, non_camel_case_types, clippy::all)]");
        self.line("");
        self.line("use std::any::Any;");
        self.line("use std::fmt;");
        self.line("use std::rc::Rc;");
        self.line("");
        self.out.push_str(GLUE);
        self.table_types();
        self.out.push_str(RUNTIME);
        self.line("");
        self.out.push_str(OWNED_RUNTIME);
        self.line("");
        self.aline("/// The arena tier: the spec's types as `Copy` handles into an `Arena` (see `parse_<start>_in`).");
        self.aline("pub mod arena {");
        self.aline("    use super::*;");
        self.aline("");
        self.ar.push_str(ARENA_RUNTIME);
        self.aline("");
        self.token_kinds();
        self.types();
        self.arena_types();
        self.externs();
        self.features();
        self.levels();
        self.actions_and_tables();
        self.lexer();
        self.sexp(false);
        self.sexp(true);
        self.token_conversions();
        self.api();
        self.aline("}");
        let ar = std::mem::take(&mut self.ar);
        self.out.push_str(&ar);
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
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = &self.g.terminals[i].name;
            self.line(format!("pub const {}: usize = {}; // {}", name, i, disp));
        }
        self.line("");
    }

    fn types(&mut self) {
        let c = self.c;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let name = self.n.ty[i].clone();
            match self.n.kind(id) {
                Kind::Enum => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    self.line(format!("/// The enum `{}`.", d.name));
                    // Ord: in the key order of maps (declaration order)
                    self.line("#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]");
                    self.line(format!("pub enum {} {{", name));
                    for k in 0..cs.len() {
                        self.line(format!("    {},", self.n.ctor[&(id, k)]));
                    }
                    self.line("}");
                    self.line("");
                }
                Kind::Variant => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let (kind, node) = (self.n.inner[i].clone(), self.n.node[i].clone());
                    self.line(format!("/// The variant type `{}`: an immutable, cheaply cloned node (`Rc`).", d.name));
                    self.line("/// Equality ignores locations.");
                    self.line("#[derive(Clone)]");
                    self.line(format!("pub struct {}(Rc<{}>);", name, node));
                    self.line("");
                    self.line("#[derive(Debug)]");
                    self.line(format!("pub struct {} {{", node));
                    self.line(format!("    pub kind: {},", kind));
                    self.line("    /// Source range the node was built from (not compared, not in `to_sexp`).");
                    self.line("    pub loc: Loc,");
                    self.line("}");
                    self.line("");
                    self.line("#[derive(Clone, Debug, PartialEq)]");
                    self.line(format!("pub enum {} {{", kind));
                    for (k, ct) in cs.iter().enumerate() {
                        let cn = &self.n.ctor[&(id, k)];
                        match &ct.payload {
                            Payload::None => self.line(format!("    {},", cn)),
                            Payload::Tuple(ts) => {
                                let parts: Vec<String> = ts.iter().map(|t| self.n.rs(t)).collect();
                                self.line(format!("    {}({}),", cn, parts.join(", ")));
                            }
                            Payload::Record(fs) => {
                                let parts: Vec<String> = fs.iter().map(|f| format!("{}: {}", Names::field(&f.name), self.n.rs(&f.ty))).collect();
                                self.line(format!("    {} {{ {} }},", cn, parts.join(", ")));
                            }
                        }
                    }
                    self.line("}");
                    self.line("");
                    self.line(format!("impl {} {{", name));
                    self.line(format!("    pub fn new(kind: {}, loc: Loc) -> {} {{", kind, name));
                    self.line(format!("        {}(Rc::new({} {{ kind, loc }}))", name, node));
                    self.line("    }");
                    self.line("}");
                    self.line("");
                    self.wrapper_impls(&name, &node, "kind");
                }
                Kind::Record => {
                    let TypeKind::Record(fs) = &d.kind else { unreachable!() };
                    let data = self.n.inner[i].clone();
                    self.line(format!("/// The record type `{}`: immutable and cheaply cloned (`Rc`).", d.name));
                    self.line("#[derive(Clone)]");
                    self.line(format!("pub struct {}(Rc<{}>);", name, data));
                    self.line("");
                    self.line("#[derive(Debug, PartialEq)]");
                    self.line(format!("pub struct {} {{", data));
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        self.line(format!("    pub {}: {},", f, self.n.rs(&fd.ty)));
                    }
                    self.line("}");
                    self.line("");
                    self.line(format!("impl {} {{", name));
                    self.line(format!("    pub fn new(data: {}) -> {} {{", data, name));
                    self.line(format!("        {}(Rc::new(data))", name));
                    self.line("    }");
                    self.line("}");
                    self.line("");
                    self.wrapper_impls(&name, &data, "");
                }
                Kind::SyntaxError | Kind::Pending => {}
            }
        }
    }

    /// The arena tier's types, in the `arena` module, and the conversions between the tiers
    fn arena_types(&mut self) {
        let c = self.c;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let name = self.n.ty[i].clone();
            match self.n.kind(id) {
                Kind::Enum => {
                    // The owned enum (`Copy`) serves both tiers
                    self.aline(format!("unsafe impl<'a> ArenaValue<'a> for {} {{", name));
                    self.aline(format!("    type Static = {};", name));
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("impl ToOwnedValue for {} {{", name));
                    self.aline(format!("    type Owned = {};", name));
                    self.aline(format!("    fn to_owned_value(&self) -> {} {{", name));
                    self.aline("        *self");
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("impl ToArena for {} {{", name));
                    self.aline(format!("    type In<'a> = {};", name));
                    self.aline(format!("    fn to_arena<'a>(&self, _a: &'a Arena) -> {} {{", name));
                    self.aline("        *self");
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                }
                Kind::Variant => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let (kind, node) = (self.n.inner[i].clone(), self.n.node[i].clone());
                    let lt = if self.n.inner_lt[i] { "<'a>" } else { "" };
                    let (kind_a, node_a) = (format!("{}{}", kind, lt), format!("{}{}", node, lt));
                    self.aline(format!("/// The variant type `{}` in an arena: a `Copy` handle to a node.", d.name));
                    self.aline("/// Equality ignores locations.");
                    self.aline("#[derive(Clone, Copy)]");
                    self.aline(format!("pub struct {}<'a>(&'a {});", name, node_a));
                    self.aline("");
                    self.aline("#[derive(Clone, Copy, Debug)]");
                    self.aline(format!("pub struct {} {{", node_a));
                    self.aline(format!("    pub kind: {},", kind_a));
                    self.aline("    /// Source range the node was built from (not compared, not in `to_sexp`).");
                    self.aline("    pub loc: Loc,");
                    self.aline("}");
                    self.aline("");
                    self.aline("#[derive(Clone, Copy, Debug, PartialEq)]");
                    self.aline(format!("pub enum {} {{", kind_a));
                    let mut to_owned = Vec::new();
                    let mut to_arena = Vec::new();
                    for (k, ct) in cs.iter().enumerate() {
                        let cn = &self.n.ctor[&(id, k)];
                        match &ct.payload {
                            Payload::None => {
                                self.aline(format!("    {},", cn));
                                to_owned.push(format!("{}::{} => super::{}::{},", kind, cn, kind, cn));
                                to_arena.push(format!("super::{}::{} => {}::{},", kind, cn, kind, cn));
                            }
                            Payload::Tuple(ts) => {
                                let parts: Vec<String> = ts.iter().map(|t| self.n.ra(t)).collect();
                                self.aline(format!("    {}({}),", cn, parts.join(", ")));
                                let vs: Vec<String> = (0..ts.len()).map(|j| format!("f{}", j)).collect();
                                let os: Vec<String> = vs.iter().map(|v| format!("{}.to_owned_value()", v)).collect();
                                let ins: Vec<String> = vs.iter().map(|v| format!("{}.to_arena(a)", v)).collect();
                                to_owned.push(format!("{}::{}({}) => super::{}::{}({}),", kind, cn, vs.join(", "), kind, cn, os.join(", ")));
                                to_arena.push(format!("super::{}::{}({}) => {}::{}({}),", kind, cn, vs.join(", "), kind, cn, ins.join(", ")));
                            }
                            Payload::Record(fs) => {
                                let parts: Vec<String> = fs.iter().map(|f| format!("{}: {}", Names::field(&f.name), self.n.ra(&f.ty))).collect();
                                self.aline(format!("    {} {{ {} }},", cn, parts.join(", ")));
                                let fns: Vec<String> = fs.iter().map(|f| Names::field(&f.name)).collect();
                                let os: Vec<String> = fns.iter().map(|f| format!("{}: {}.to_owned_value()", f, f)).collect();
                                let ins: Vec<String> = fns.iter().map(|f| format!("{}: {}.to_arena(a)", f, f)).collect();
                                to_owned.push(format!("{}::{} {{ {} }} => super::{}::{} {{ {} }},", kind, cn, fns.join(", "), kind, cn, os.join(", ")));
                                to_arena.push(format!("super::{}::{} {{ {} }} => {}::{} {{ {} }},", kind, cn, fns.join(", "), kind, cn, ins.join(", ")));
                            }
                        }
                    }
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("impl<'a> {}<'a> {{", name));
                    self.aline(format!("    pub fn new(a: &'a Arena, kind: {}, loc: Loc) -> {}<'a> {{", kind_a, name));
                    self.aline(format!("        {}(a.alloc({} {{ kind, loc }}))", name, node));
                    self.aline("    }");
                    self.aline("");
                    self.aline("    /// A deep copy as the owned value, which outlives the arena.");
                    self.aline(format!("    pub fn to_owned(&self) -> super::{} {{", name));
                    self.aline("        self.to_owned_value()");
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("unsafe impl<'a> ArenaValue<'a> for {}<'a> {{", name));
                    self.aline(format!("    type Static = {}<'static>;", name));
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("impl ToOwnedValue for {}<'_> {{", name));
                    self.aline(format!("    type Owned = super::{};", name));
                    self.aline(format!("    fn to_owned_value(&self) -> super::{} {{", name));
                    self.aline(format!("        let k = match &self.0.kind {{ {} }};", to_owned.join(" ")));
                    self.aline(format!("        super::{}::new(k, self.0.loc)", name));
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("impl ToArena for super::{} {{", name));
                    self.aline(format!("    type In<'a> = {}<'a>;", name));
                    self.aline(format!("    fn to_arena<'a>(&self, a: &'a Arena) -> {}<'a> {{", name));
                    self.aline(format!("        let k = match &self.kind {{ {} }};", to_arena.join(" ")));
                    self.aline(format!("        {}::new(a, k, self.loc)", name));
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                    self.arena_wrapper_impls(&name, &node_a, "kind");
                }
                Kind::Record => {
                    let TypeKind::Record(fs) = &d.kind else { unreachable!() };
                    let data = self.n.inner[i].clone();
                    let data_a = self.n.inner_a(id);
                    self.aline(format!("/// The record type `{}` in an arena: a `Copy` handle.", d.name));
                    self.aline("#[derive(Clone, Copy)]");
                    self.aline(format!("pub struct {}<'a>(&'a {});", name, data_a));
                    self.aline("");
                    self.aline("#[derive(Clone, Copy, Debug, PartialEq)]");
                    self.aline(format!("pub struct {} {{", data_a));
                    let fns = Names::record_fields(c, id);
                    for (f, fd) in fns.iter().zip(fs) {
                        self.aline(format!("    pub {}: {},", f, self.n.ra(&fd.ty)));
                    }
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("impl<'a> {}<'a> {{", name));
                    self.aline(format!("    pub fn new(a: &'a Arena, data: {}) -> {}<'a> {{", data_a, name));
                    self.aline(format!("        {}(a.alloc(data))", name));
                    self.aline("    }");
                    self.aline("");
                    self.aline("    /// A deep copy as the owned value, which outlives the arena.");
                    self.aline(format!("    pub fn to_owned(&self) -> super::{} {{", name));
                    self.aline("        self.to_owned_value()");
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("unsafe impl<'a> ArenaValue<'a> for {}<'a> {{", name));
                    self.aline(format!("    type Static = {}<'static>;", name));
                    self.aline("}");
                    self.aline("");
                    let os: Vec<String> = fns.iter().map(|f| format!("{}: self.0.{}.to_owned_value()", f, f)).collect();
                    let ins: Vec<String> = fns.iter().map(|f| format!("{}: self.{}.to_arena(a)", f, f)).collect();
                    self.aline(format!("impl ToOwnedValue for {}<'_> {{", name));
                    self.aline(format!("    type Owned = super::{};", name));
                    self.aline(format!("    fn to_owned_value(&self) -> super::{} {{", name));
                    self.aline(format!("        super::{}::new(super::{} {{ {} }})", name, data, os.join(", ")));
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                    self.aline(format!("impl ToArena for super::{} {{", name));
                    self.aline(format!("    type In<'a> = {}<'a>;", name));
                    self.aline(format!("    fn to_arena<'a>(&self, a: &'a Arena) -> {}<'a> {{", name));
                    self.aline(format!("        {}::new(a, {} {{ {} }})", name, data, ins.join(", ")));
                    self.aline("    }");
                    self.aline("}");
                    self.aline("");
                    self.arena_wrapper_impls(&name, &data_a, "");
                }
                Kind::SyntaxError | Kind::Pending => {}
            }
        }
        // The diagnostics' indices in `DIAGNOSTICS`, for the levels of reports
        if let Some(dt) = c.diagnostic_type {
            let dn = self.n.ty[dt.0 as usize].clone();
            let kind = self.n.inner[dt.0 as usize].clone();
            self.aline(format!("impl {}<'_> {{", dn));
            self.aline("    /// Its declaration's index in `DIAGNOSTICS`.");
            self.aline("    pub fn index(&self) -> usize {");
            self.aline("        match &self.kind {");
            for (i, d) in c.diagnostics.iter().enumerate() {
                let ct = c.types.ctor(dt, d.ctor);
                let pat = match &ct.payload {
                    Payload::None => String::new(),
                    Payload::Tuple(_) => "(..)".into(),
                    Payload::Record(_) => " { .. }".into(),
                };
                self.aline(format!("            {}::{}{} => {},", kind, self.n.ctor[&(dt, d.ctor)], pat, i));
            }
            self.aline("        }");
            self.aline("    }");
            self.aline("}");
            self.aline("");
        }
    }

    /// Deref, PartialEq and Debug for an arena handle.
    fn arena_wrapper_impls(&mut self, name: &str, target: &str, eq_field: &str) {
        self.aline(format!("impl<'a> std::ops::Deref for {}<'a> {{", name));
        self.aline(format!("    type Target = {};", target));
        self.aline(format!("    fn deref(&self) -> &{} {{", target));
        self.aline("        self.0");
        self.aline("    }");
        self.aline("}");
        self.aline("");
        let acc = if eq_field.is_empty() { "*self.0".to_string() } else { format!("self.0.{}", eq_field) };
        let acc2 = if eq_field.is_empty() { "*other.0".to_string() } else { format!("other.0.{}", eq_field) };
        self.aline(format!("impl PartialEq for {}<'_> {{", name));
        self.aline("    fn eq(&self, other: &Self) -> bool {");
        self.aline(format!("        std::ptr::eq(self.0, other.0) || {} == {}", acc, acc2));
        self.aline("    }");
        self.aline("}");
        self.aline("");
        self.aline(format!("impl fmt::Debug for {}<'_> {{", name));
        self.aline("    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {");
        self.aline("        self.0.fmt(f)");
        self.aline("    }");
        self.aline("}");
        self.aline("");
    }

    /// Deref, PartialEq and Debug for an `Rc` wrapper.
    fn wrapper_impls(&mut self, name: &str, target: &str, eq_field: &str) {
        self.line(format!("impl std::ops::Deref for {} {{", name));
        self.line(format!("    type Target = {};", target));
        self.line(format!("    fn deref(&self) -> &{} {{", target));
        self.line("        &self.0");
        self.line("    }");
        self.line("}");
        self.line("");
        let acc = if eq_field.is_empty() { "*self.0".to_string() } else { format!("self.0.{}", eq_field) };
        let acc2 = if eq_field.is_empty() { "*other.0".to_string() } else { format!("other.0.{}", eq_field) };
        self.line(format!("impl PartialEq for {} {{", name));
        self.line(format!("    fn eq(&self, other: &{}) -> bool {{", name));
        self.line(format!("        {} == {}", acc, acc2));
        self.line("    }");
        self.line("}");
        self.line("");
        self.line(format!("impl fmt::Debug for {} {{", name));
        self.line("    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {");
        self.line("        self.0.fmt(f)");
        self.line("    }");
        self.line("}");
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
        self.line("/// at the rule being reduced.");
        self.line("pub trait Externs {");
        for x in &c.externs {
            let ps: Vec<String> = x.params.iter().enumerate().map(|(i, t)| format!("a{}: {}", i, self.n.rs(t))).collect();
            self.line(format!("    fn {}(&self, {}) -> Result<{}, String>;", Names::field(&x.name), ps.join(", "), self.n.rs(&x.ret)));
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
        let dn = self.n.ty[dt.0 as usize].clone();
        let kind = self.n.inner[dt.0 as usize].clone();
        self.line(format!("impl {} {{", dn));
        self.line("    /// Its declaration's index in `DIAGNOSTICS`.");
        self.line("    pub fn index(&self) -> usize {");
        self.line("        match &self.kind {");
        for (i, d) in c.diagnostics.iter().enumerate() {
            let ct = c.types.ctor(dt, d.ctor);
            let pat = match &ct.payload {
                Payload::None => String::new(),
                Payload::Tuple(_) => "(..)".into(),
                Payload::Record(_) => " { .. }".into(),
            };
            self.line(format!("            {}::{}{} => {},", kind, self.n.ctor[&(dt, d.ctor)], pat, i));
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
        let st = self.n.levels.clone();
        self.line("/// The level each diagnostic is reported at; `None` (the default) keeps the level the check");
        self.line("/// function reports it at, and `Some(Level::None)` drops it.");
        self.line("#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]");
        self.line(format!("pub struct {} {{", st));
        for d in &c.diagnostics {
            self.line(format!("    pub {}: Option<Level>,", Names::field(&d.field())));
        }
        self.line("}");
        self.line("");
        self.line(format!("impl {} {{", st));
        self.line("    /// The level of the diagnostic with this index in `DIAGNOSTICS`, if it is set.");
        self.line("    pub fn get(&self, index: usize) -> Option<Level> {");
        self.line("        match index {");
        for (i, d) in c.diagnostics.iter().enumerate() {
            self.line(format!("            {} => self.{},", i, Names::field(&d.field())));
        }
        self.line("            _ => None,");
        self.line("        }");
        self.line("    }");
        self.line("");
        self.line("    /// Set the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`);");
        self.line("    /// false if there is none.");
        self.line("    pub fn set(&mut self, name_or_code: &str, level: Level) -> bool {");
        self.line("        match name_or_code {");
        for d in &c.diagnostics {
            let mut pats = vec![rs_str(&d.kebab())];
            pats.extend(d.code.iter().map(|x| rs_str(x)));
            self.line(format!("            {} => self.{} = Some(level),", pats.join(" | "), Names::field(&d.field())));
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
        for (f, e) in c.features.iter().zip(self.n.feature_enum.clone()) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("/// Values of feature `{}`, in order.", f.name));
            self.line("#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]");
            self.line(format!("pub enum {} {{", e));
            for (i, v) in f.values.iter().enumerate() {
                if i == 0 {
                    self.line("    #[default]");
                }
                self.line(format!("    {},", camel_case(v)));
            }
            self.line("}");
            self.line("");
        }
        let st = self.n.features.clone();
        self.line("/// Which grammar the parser accepts: the spec's `feature` declarations.");
        self.line("#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]");
        self.line(format!("pub struct {} {{", st));
        for (f, e) in c.features.iter().zip(self.n.feature_enum.clone()) {
            let ty = if f.is_bool() { "bool".to_string() } else { e };
            self.line(format!("    pub {}: {},", Names::field(&f.name), ty));
        }
        self.line("}");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = c.features.iter().zip(&strides).map(|(f, s)| format!("f.{} as usize * {}", Names::field(&f.name), s)).collect();
        self.line(format!("fn ty_config(f: {}) -> usize {{", st));
        self.line(format!("    {}", terms.join(" + ")));
        self.line("}");
        self.line("");
        self.line(format!("fn ty_tables(f: {}) -> &'static TyParseTables {{", st));
        self.line("    TY_TABLES[TY_BY_CONFIG[ty_config(f)]]");
        self.line("}");
        self.line("");
    }

    /// The spec's `fn` declarations (`ty_fn_<name>`, in the `arena` module). They take the
    /// location of the rule being reduced (where their errors are reported) and the context
    /// (arena and externs) before their own parameters.
    fn funs(&mut self) {
        for fd in &self.c.funs {
            let mut f = FnGen::new(self.c, self.n);
            let mut params = Vec::new();
            for (i, (p, t)) in fd.params.iter().enumerate() {
                let v = f.fresh(p);
                let assigned = fd.looped.as_ref().is_some_and(|l| l.assigned[i]);
                params.push(format!(", {}{}: {}", if assigned { "mut " } else { "" }, v, self.n.ra(t)));
                f.params.push((v.clone(), t.clone()));
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "loc_".into() };
            let r = match &fd.looped {
                Some(l) => format!("loop {{ {} }}", f.tail(&l.body, &cx)),
                None => f.expr(&fd.body, &cx),
            };
            let rt = self.n.ra(&fd.ret);
            // A function that reports takes the collector of the reports
            let rp = if fd.reports { format!(", r_: &TyReporter<{}>", self.n.diag_o()) } else { String::new() };
            let _ = writeln!(self.ar, "pub(super) fn ty_fn_{}<'a>(loc_: Loc, cx_: TyCx<'a>{}{}) -> TyResult<{}> {{", fd.name, rp, params.concat(), rt);
            for l in &f.lines {
                self.ar.push_str(l);
                self.ar.push('\n');
            }
            if fd.looped.is_some() {
                let _ = writeln!(self.ar, "    {}", r);
            } else {
                let _ = writeln!(self.ar, "    let ty_r: {} = {};", rt, r);
                self.aline("    Ok(ty_r)");
            }
            self.aline("}");
            self.aline("");
        }
    }

    /// The reports of the check function `f` on the arena value `v`, at the levels in `levels`
    fn run_check(&self, f: usize, v: &str, cx: &str) -> String {
        let level_of = if self.c.diagnostic_type.is_some() { "|d: usize| levels.get(d)" } else { "|_d: usize| None" };
        format!(
            "{{ let level_of = {}; let r_ = TyReporter::new(&level_of); let res = arena::ty_fn_{}(NO_LOC, {}, &r_, {}); r_.finish(res) }}",
            level_of, self.c.funs[f].name, cx, v
        )
    }

    fn actions_and_tables(&mut self) {
        self.funs();
        let mut fns = Vec::new();
        for p in 0..self.g.prods.len() {
            fns.push(self.production_fn(p));
        }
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
                "    TyErrInfo {{ desc: {}, ctx: {}, message: {}, single: {}, bracket: {} }},",
                rs_str(&e.desc),
                rs_str(&e.ctx),
                rs_str(&e.message),
                e.single,
                e.bracket
            );
        }
        out.push_str("];\n");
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
            ("goto_base", nums(&st.goto_base)),
            ("prods", "TY_PRODS".into()),
            ("term_names", "TY_TERM_NAMES".into()),
            ("state_kernel", nums(&st.kernel)),
            ("kernels", "TY_KERNELS".into()),
            ("prod_lhs", "TY_PROD_LHS".into()),
            ("prod_rhs", "TY_PROD_RHS".into()),
            ("state_error", nums(&st.error)),
            ("errors", "TY_ERRORS".into()),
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

    /// Emit the action function for a production (in the `arena` module) and return the
    /// expression to put in the table.
    fn production_fn(&mut self, p: usize) -> String {
        let pr = &self.g.prods[p];
        let lhs_ty = &self.g.nonterms[pr.lhs].ty;
        let elem = |t: &Ty| match t {
            Ty::List(x) | Ty::Option(x) => (**x).clone(),
            _ => unreachable!("macro nonterminal of unexpected type"),
        };
        // The actions of the EBNF expansions that need the element type: a wrapper that names it
        let typed = |e: &mut Self, call: String| {
            let name = format!("ty_a{}", p);
            let _ = writeln!(e.ar, "// {}", e.g.show_prod(p, None));
            let _ = writeln!(e.ar, "pub(super) fn {}<'a>(v_: &[Value<'a>], l_: &[Loc], loc_: Loc, cx_: TyCx<'a>) -> TyResult<Value<'a>> {{", name);
            let _ = writeln!(e.ar, "    {}", call);
            e.aline("}");
            e.aline("");
            format!("arena::{}", name)
        };
        match &pr.action {
            ProdAction::Accept => "arena::ty_m_unit".into(),
            ProdAction::BuilderNil => "arena::ty_m_nil".into(),
            ProdAction::OptNone => {
                let t = self.n.ra(&elem(lhs_ty));
                typed(self, format!("ty_m_none::<{}>(cx_)", t))
            }
            ProdAction::OptSome => {
                let t = self.n.ra(&elem(lhs_ty));
                typed(self, format!("ty_m_some::<{}>(v_, cx_)", t))
            }
            ProdAction::Identity => "arena::ty_m_first".into(),
            ProdAction::ListEmpty => {
                let t = self.n.ra(&elem(lhs_ty));
                typed(self, format!("ty_m_empty::<{}>(cx_)", t))
            }
            ProdAction::ListFreeze => {
                let t = self.n.ra(&elem(lhs_ty));
                typed(self, format!("ty_m_freeze::<{}>(v_, cx_)", t))
            }
            ProdAction::BuilderSingle => "arena::ty_m_single".into(),
            ProdAction::BuilderCons { list, elem } => format!("arena::ty_m_cons::<{}, {}>", list, elem),
            ProdAction::User(ua) => {
                let name = format!("ty_a{}", p);
                let rule = &self.c.rules[ua.rule];
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "loc_".into());
                let _ = writeln!(self.ar, "// {}", self.g.show_prod(p, None));
                let _ = writeln!(self.ar, "pub(super) fn {}<'a>(v_: &[Value<'a>], l_: &[Loc], loc_: Loc, cx_: TyCx<'a>) -> TyResult<Value<'a>> {{", name);
                for l in &f.lines {
                    self.ar.push_str(l);
                    self.ar.push('\n');
                }
                let _ = writeln!(self.ar, "    let ty_r: {} = {};", self.n.ra(&rule.ty), r);
                self.aline("    Ok(Value::new(cx_.a, ty_r))");
                self.aline("}");
                self.aline("");
                format!("arena::{}", name)
            }
        }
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
        self.line(format!("fn ty_lexer(f: {}) -> &'static TyLexTables {{", self.n.features));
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
        self.line("    convert: arena::ty_convert,");
        self.line("};");
        self.line("");
    }

    /// The conversion of a token's text to its value (in the `arena` module). A token whose
    /// value is its text borrows it from the input.
    fn convert_fn(&mut self) {
        self.aline("pub(super) fn ty_convert<'a>(kind: usize, s: &'a str, l: Loc, cx: TyCx<'a>) -> Option<TyResult<Value<'a>>> {");
        self.aline("    match kind {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let body = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "Some(Ok(Value::new(cx.a, s)))".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "Some(ty_int_of_string(s, l).map(|v| Value::new(cx.a, v)))".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "Some(ty_float_of_string(s, l).map(|v| Value::new(cx.a, v)))".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Extern(i)) => format!(
                    "Some(cx.x.{}(s.to_string()).map_err(|m| ty_err(&m, l)).map(|v| Value::new(cx.a, v.to_arena(cx.a))))",
                    Names::field(&self.c.externs[i].name)
                ),
            };
            self.aline(format!("        {} => {}, // {}", k + FIRST_TOKEN, body, tok.display()));
        }
        self.aline("        _ => None,");
        self.aline("    }");
        self.aline("}");
        self.aline("");
    }

    /// The conversions of tokens between the tiers, and the check of a token's value (in the
    /// `arena` module)
    fn token_conversions(&mut self) {
        let typed: Vec<(usize, Ty)> = self
            .c
            .tokens
            .iter()
            .enumerate()
            .filter(|(_, t)| t.has_value && t.ty != Ty::Unit)
            .map(|(k, t)| (k + FIRST_TOKEN, t.ty.clone()))
            .collect();
        self.aline("/// An arena token as an owned one.");
        self.aline("pub(super) fn ty_tok_out(t: &Token<'_>) -> super::Token {");
        self.aline("    super::Token { kind: t.kind, value: ty_value_out(t.kind, &t.value), loc: t.loc, text: t.text.to_string() }");
        self.aline("}");
        self.aline("");
        self.aline("fn ty_value_out<'a>(kind: usize, v: &Value<'a>) -> super::Value {");
        self.aline("    match kind {");
        self.aline("        1 => if let Some(e) = v.get::<SyntaxError<'a>>() { return Rc::new(e.to_owned_value()) },");
        for (k, t) in &typed {
            self.aline(format!("        {} => if let Some(x) = v.get::<{}>() {{ return Rc::new(x.to_owned_value()) }},", k, self.n.ra(t)));
        }
        self.aline("        _ => {}");
        self.aline("    }");
        self.aline("    ty_owned_unit()");
        self.aline("}");
        self.aline("");
        self.aline("/// An owned token in the arena (its text borrows from the token).");
        self.aline("pub(super) fn ty_tok_in<'a>(a: &'a Arena, t: &'a super::Token) -> Token<'a> {");
        self.aline("    Token { kind: t.kind, value: ty_value_in(a, t.kind, &t.value), loc: t.loc, text: &t.text }");
        self.aline("}");
        self.aline("");
        self.aline("fn ty_value_in<'a>(a: &'a Arena, kind: usize, v: &super::Value) -> Value<'a> {");
        self.aline("    match kind {");
        self.aline("        1 => if let Some(e) = v.downcast_ref::<super::SyntaxError>() { return Value::new(a, e.to_arena(a)) },");
        for (k, t) in &typed {
            self.aline(format!("        {} => if let Some(x) = v.downcast_ref::<{}>() {{ return Value::new(a, x.to_arena(a)) }},", k, self.n.rso(t)));
        }
        self.aline("        _ => {}");
        self.aline("    }");
        self.aline("    Value::unit()");
        self.aline("}");
        self.aline("");
        self.aline("/// Whether the token's value has its terminal's type (the parser reads it as that type).");
        self.aline("pub(super) fn ty_token_ok<'a>(t: &Token<'a>) -> bool {");
        self.aline("    match t.kind {");
        for (k, t) in &typed {
            self.aline(format!("        {} => t.value.is::<{}>(),", k, self.n.ra(t)));
        }
        self.aline("        _ => true,");
        self.aline("    }");
        self.aline("}");
        self.aline("");
    }

    /// `Sexp` for the owned types, or (`arena`) for the arena tier's
    fn sexp(&mut self, arena: bool) {
        let c = self.c;
        let mut out = String::new();
        let mut line = |s: String| {
            out.push_str(&s);
            out.push('\n');
        };
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let name = if arena { format!("{}<'_>", self.n.ty[i]) } else { self.n.ty[i].clone() };
            match self.n.kind(id) {
                Kind::Enum if arena => continue,
                Kind::Enum => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    line(format!("impl Sexp for {} {{", name));
                    line("    fn sexp(&self) -> String {".into());
                    line("        match self {".into());
                    for (k, ct) in cs.iter().enumerate() {
                        line(format!("            {}::{} => {}.into(),", name, self.n.ctor[&(id, k)], rs_str(&ct.name)));
                    }
                    line("        }".into());
                    line("    }".into());
                    line("}".into());
                }
                Kind::Variant => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let kind = &self.n.inner[i];
                    let mut arms = Vec::new();
                    for (k, ct) in cs.iter().enumerate() {
                        let cn = &self.n.ctor[&(id, k)];
                        let (pat, parts) = match &ct.payload {
                            Payload::None => (format!("{}::{}", kind, cn), vec![]),
                            Payload::Tuple(ts) => {
                                let vs: Vec<String> = (0..ts.len()).map(|j| format!("ty_f{}", j)).collect();
                                let parts = vs.iter().map(|v| format!("{}.sexp()", v)).collect();
                                (format!("{}::{}({})", kind, cn, vs.join(", ")), parts)
                            }
                            Payload::Record(fs) => {
                                let binds: Vec<String> =
                                    fs.iter().enumerate().map(|(j, f)| format!("{}: ty_f{}", Names::field(&f.name), j)).collect();
                                let parts =
                                    fs.iter().enumerate().map(|(j, f)| format!("format!(\":{} {{}}\", ty_f{}.sexp())", f.name, j)).collect();
                                (format!("{}::{} {{ {} }}", kind, cn, binds.join(", ")), parts)
                            }
                        };
                        arms.push(format!("            {} => ty_sexp_node({}, &[{}]),", pat, rs_str(&ct.name), parts.join(", ")));
                    }
                    line(format!("impl Sexp for {} {{", name));
                    line("    fn sexp(&self) -> String {".into());
                    line("        match &self.kind {".into());
                    for a in arms {
                        line(a.to_string());
                    }
                    line("        }".into());
                    line("    }".into());
                    line("}".into());
                }
                Kind::Record => {
                    let TypeKind::Record(fs) = &d.kind else { unreachable!() };
                    let parts: Vec<String> = Names::record_fields(c, id)
                        .iter()
                        .zip(fs)
                        .map(|(f, fd)| format!("format!(\":{} {{}}\", self.{}.sexp())", fd.name, f))
                        .collect();
                    line(format!("impl Sexp for {} {{", name));
                    line("    fn sexp(&self) -> String {".into());
                    line(format!("        ty_sexp_record({}, &[{}])", rs_str(&d.name), parts.join(", ")));
                    line("    }".into());
                    line("}".into());
                }
                Kind::SyntaxError | Kind::Pending => continue,
            }
            line(String::new());
        }
        if arena {
            self.ar.push_str(&out);
        } else {
            self.out.push_str(&out);
        }
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let multi = !c.features.is_empty();
        // Parameters after the input: the externs, the features, the levels. The arena tier's
        // externs live as long as the arena (`'a`)
        let mut tail_p = String::new();
        let mut tail_a = String::new();
        if multi {
            tail_p.push_str(&format!(", features: {}", self.n.features));
            tail_a.push_str(", features");
        }
        let mut diag_ty = String::new();
        if c.diagnostic_type.is_some() {
            diag_ty = format!(", {}", self.n.diag());
            tail_p.push_str(&format!(", levels: &{}", self.n.levels));
            tail_a.push_str(", levels");
        }
        let (xp_o, xp_a, xa) = if has_ext { (", x: &dyn Externs", ", x: &'a dyn Externs", ", x") } else { ("", "", "") };
        let cx = if has_ext { "TyCx { a: arena, x }" } else { "TyCx { a: arena, x: &TY_NO_EXTERNS }" };
        let tables = if multi { "ty_tables(features)" } else { "&TY_TABLES" };
        let lex = if c.tokens_vary { "ty_lexer(features)" } else { "&TY_LEXER" };
        if !c.lexers.is_empty() {
            let (fp, fa) = if c.tokens_vary { (format!(", features: {}", self.n.features), ", features") } else { (String::new(), "") };
            self.line("/// Split the input into tokens in `arena` (their text borrows from the input). The last token");
            self.line("/// is EOF; lexical errors become ERROR tokens.");
            self.line(format!("pub fn tokenize_in<'a>(arena: &'a Arena, text: &'a str{}{}) -> Vec<arena::Token<'a>> {{", xp_a, fp));
            self.line(format!("    ty_lex({}, text, {})", lex, cx));
            self.line("}");
            self.line("");
            self.line("/// Split the input into tokens. The last token is EOF; lexical errors become ERROR tokens.");
            self.line(format!("pub fn tokenize(text: &str{}{}) -> Vec<Token> {{", xp_o, fp));
            self.line("    let arena = Arena::new();");
            self.line(format!("    tokenize_in(&arena, text{}{}).iter().map(arena::ty_tok_out).collect()", xa, fa));
            self.line("}");
            self.line("");
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.n.rs(&r.ty);
            let reta = self.arena_path(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = module_name(&r.name);
            let run = if c.glr { "ty_glr_run" } else { "ty_run" };
            let run_rec = if c.glr { "ty_glr_run_recover" } else { "ty_run_recover" };
            // The parse of a token sequence, shared by the arena tier's functions
            self.line(format!("fn ty_parse_{}<'a>(cx: TyCx<'a>, tokens: Vec<arena::Token<'a>>{}) -> Result<{}, SyntaxError> {{", base, tail_p, reta));
            self.line(format!("    let v = {}({}, {}, tokens, cx).map(|v| arena::ty_get::<{}>(&v))?;", run, tables, state, reta));
            if let Some(f) = r.check {
                // `#[check(f)]`: the first error-level report fails the parse
                self.line(format!("    if let Some(r) = {}.iter().find(|r| r.level == Level::Error) {{", self.run_check(f, "v", "cx")));
                self.line("        return Err(ty_report_error(r));");
                self.line("    }");
            }
            self.line("    Ok(v)");
            self.line("}");
            self.line("");
            self.line(format!("fn ty_try_parse_{}<'a>(cx: TyCx<'a>, tokens: Vec<arena::Token<'a>>{}) -> ParseResult<{}{}> {{", base, tail_p, reta, diag_ty));
            self.line(format!("    let (v, errors, accepted) = {}({}, {}, tokens, cx);", run_rec, tables, state));
            self.line(format!("    let v = v.map(|v| arena::ty_get::<{}>(&v));", reta));
            if let Some(f) = r.check {
                self.line(format!("    let diagnostics = v.map_or(vec![], |v| {});", self.run_check(f, "v", "cx")));
            } else {
                self.line("    let diagnostics = vec![];");
            }
            self.line("    ParseResult { value: v, errors, accepted, diagnostics }");
            self.line("}");
            self.line("");
            if !c.lexers.is_empty() {
                self.line(format!("/// Parse the whole input as `{}` into `arena`. Stops at the first error. The value borrows", r.name));
                self.line("/// from the arena and the input; `to_owned()` copies it out.");
                self.line(format!("pub fn parse_{}_in<'a>(arena: &'a Arena, text: &'a str{}{}) -> Result<{}, SyntaxError> {{", base, xp_a, tail_p, reta));
                self.line(format!("    let cx = {};", cx));
                self.line(format!("    ty_parse_{}(cx, ty_lex({}, text, cx){})", base, lex, tail_a));
                self.line("}");
                self.line("");
                self.line(format!("/// Parse the whole input as `{}` into `arena`, with error recovery.", r.name));
                self.line(format!("pub fn try_parse_{}_in<'a>(arena: &'a Arena, text: &'a str{}{}) -> ParseResult<{}{}> {{", base, xp_a, tail_p, reta, diag_ty));
                self.line(format!("    let cx = {};", cx));
                self.line(format!("    ty_try_parse_{}(cx, ty_lex({}, text, cx){})", base, lex, tail_a));
                self.line("}");
                self.line("");
                self.line(format!("/// Parse the whole input as `{}`. Stops at the first error.", r.name));
                self.line(format!("pub fn parse_{}(text: &str{}{}) -> Result<{}, SyntaxError> {{", base, xp_o, tail_p, ret));
                self.line("    let arena = Arena::new();");
                self.line(format!("    parse_{}_in(&arena, text{}{}).map(|v| v.to_owned_value())", base, xa, tail_a));
                self.line("}");
                self.line("");
                self.line(format!("/// Parse the whole input as `{}` with error recovery.", r.name));
                self.line(format!("pub fn try_parse_{}(text: &str{}{}) -> ParseResult<{}{}> {{", base, xp_o, tail_p, ret, diag_ty));
                self.line("    let arena = Arena::new();");
                self.line(format!("    let r = try_parse_{}_in(&arena, text{}{});", base, xa, tail_a));
                self.line("    ParseResult { value: r.value.map(|v| v.to_owned_value()), errors: r.errors, accepted: r.accepted, diagnostics: r.diagnostics }");
                self.line("}");
                self.line("");
            }
            self.line("/// Parse a token sequence produced by an external lexer into `arena`. It must end with EOF");
            self.line("/// (kind 0). A token's value must have its terminal's type.");
            self.line(format!("pub fn parse_{}_tokens_in<'a>(arena: &'a Arena, tokens: Vec<arena::Token<'a>>{}{}) -> Result<{}, SyntaxError> {{", base, xp_a, tail_p, reta));
            self.line("    tokens.iter().for_each(ty_check_token);");
            self.line(format!("    ty_parse_{}({}, tokens{})", base, cx, tail_a));
            self.line("}");
            self.line("");
            self.line("/// Parse a token sequence into `arena` with error recovery. ERROR tokens are reported as errors.");
            self.line(format!("pub fn try_parse_{}_tokens_in<'a>(arena: &'a Arena, tokens: Vec<arena::Token<'a>>{}{}) -> ParseResult<{}{}> {{", base, xp_a, tail_p, reta, diag_ty));
            self.line("    tokens.iter().for_each(ty_check_token);");
            self.line(format!("    ty_try_parse_{}({}, tokens{})", base, cx, tail_a));
            self.line("}");
            self.line("");
            self.line("/// Parse a token sequence produced by an external lexer. It must end with EOF (kind 0).");
            self.line(format!("pub fn parse_{}_tokens(tokens: Vec<Token>{}{}) -> Result<{}, SyntaxError> {{", base, xp_o, tail_p, ret));
            self.line("    let arena = Arena::new();");
            self.line("    let toks = tokens.iter().map(|t| arena::ty_tok_in(&arena, t)).collect();");
            self.line(format!("    parse_{}_tokens_in(&arena, toks{}{}).map(|v| v.to_owned_value())", base, xa, tail_a));
            self.line("}");
            self.line("");
            self.line("/// Parse a token sequence with error recovery. ERROR tokens are reported as errors.");
            self.line(format!("pub fn try_parse_{}_tokens(tokens: Vec<Token>{}{}) -> ParseResult<{}{}> {{", base, xp_o, tail_p, ret, diag_ty));
            self.line("    let arena = Arena::new();");
            self.line("    let toks = tokens.iter().map(|t| arena::ty_tok_in(&arena, t)).collect();");
            self.line(format!("    let r = try_parse_{}_tokens_in(&arena, toks{}{});", base, xa, tail_a));
            self.line("    ParseResult { value: r.value.map(|v| v.to_owned_value()), errors: r.errors, accepted: r.accepted, diagnostics: r.diagnostics }");
            self.line("}");
            self.line("");
            // `check_<rule>`: the check function on a value of the rule
            if let Some(f) = r.check {
                let lp = if c.diagnostic_type.is_some() { format!(", levels: &{}", self.n.levels) } else { String::new() };
                self.line(format!("/// What `#[check]` reports on a value of `{}` in `arena`, in the order it reports it. An", r.name));
                self.line("/// error raised in the check function (`fail`) is the last report, an error.");
                self.line(format!("pub fn check_{}_in<'a>(arena: &'a Arena, value: {}{}{}) -> Vec<Report<{}>> {{", base, reta, xp_a, lp, self.n.diag()));
                self.line(format!("    let cx = {};", cx));
                self.line(format!("    {}", self.run_check(f, "value", "cx")));
                self.line("}");
                self.line("");
                self.line(format!("/// What `#[check]` reports on a value of `{}`, in the order it reports it (`check_{}_in` on", r.name, base));
                self.line("/// a copy of the value in an arena).");
                let la = if c.diagnostic_type.is_some() { ", levels" } else { "" };
                self.line(format!("pub fn check_{}(value: &{}{}{}) -> Vec<Report<{}>> {{", base, ret, xp_o, lp, self.n.diag()));
                self.line("    let arena = Arena::new();");
                self.line(format!("    check_{}_in(&arena, value.to_arena(&arena){}{})", base, xa, la));
                self.line("}");
                self.line("");
            }
            if c.glr {
                continue;
            }
            self.line("/// Entry point of the checkpoint API: the values it builds live in `arena`.");
            let fparam = if multi { format!(", features: {}", self.n.features) } else { String::new() };
            self.line(format!("pub fn start_{}<'a>(arena: &'a Arena{}{}) -> Checkpoint<'a> {{", base, xp_a, fparam));
            self.line(format!("    ty_start({}, {}, {})", tables, state, cx));
            self.line("}");
            self.line("");
        }
    }

    /// The arena tier's type for `t` as written outside the `arena` module
    fn arena_path(&self, t: &Ty) -> String {
        match t {
            Ty::String => "&'a str".into(),
            Ty::Named(id) => match self.n.kind(*id) {
                Kind::Enum => self.n.ty[id.0 as usize].clone(),
                Kind::SyntaxError => "arena::SyntaxError<'a>".into(),
                _ => format!("arena::{}<'a>", self.n.ty[id.0 as usize]),
            },
            Ty::List(x) => format!("&'a [{}]", self.arena_path(x)),
            Ty::Option(x) => format!("Option<{}>", self.arena_path(x)),
            Ty::Map(k, v) => format!("arena::Map<'a, {}, {}>", self.arena_path(k), self.arena_path(v)),
            Ty::Tuple(ts) => format!("({},)", ts.iter().map(|t| self.arena_path(t)).collect::<Vec<_>>().join(", ")),
            _ => self.n.rs(t),
        }
    }
}

// ---------------- Action bodies ----------------
//
// Actions and functions are generated once, in the `arena` module, against the arena tier's
// types: every value is `Copy` (handles, `&'a [T]`, `&'a str`, ...), so a variable is used
// without a clone, a list's tail is a subslice, and whatever an action builds goes in the arena
// (`cx_.a`).

/// Action context: slot values and locations, and `$loc`.
struct Ctx {
    slots: Vec<(String, Ty)>,
    slot_locs: Vec<String>,
    loc: String,
}

struct FnGen<'a> {
    c: &'a Checked,
    n: &'a Names,
    lines: Vec<String>,
    used: HashSet<String>,
    scope: Vec<(String, String)>,
    /// The variables of the parameters and their types, in a function
    params: Vec<(String, Ty)>,
}

impl<'a> FnGen<'a> {
    fn new(c: &'a Checked, n: &'a Names) -> Self {
        let used: HashSet<String> = RESERVED_VALUES.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        FnGen { c, n, lines: vec![], used, scope: vec![], params: vec![] }
    }

    fn fresh(&mut self, base: &str) -> String {
        let mut base = snake_case(base);
        if base.starts_with("ty_") || base.is_empty() {
            base = format!("u_{}", base);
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

    fn user_action(&mut self, ua: &UserAction, loc: String) -> String {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        let mut slot_locs = Vec::new();
        for (i, src) in ua.slots.iter().enumerate() {
            let item = &alt.items[i];
            let rt = self.n.ra(&item.ty);
            match src {
                SlotSrc::Rhs(j) => {
                    let get = format!("ty_get::<{}>(&v_[{}])", rt, j);
                    let v = self.fresh(item.binder.as_deref().unwrap_or("slot"));
                    self.lines.push(format!("    let {}: {} = {};", v, rt, get));
                    slots.push((v, item.ty.clone()));
                    slot_locs.push(format!("l_[{}]", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("loc");
                    self.lines.push(format!("    let {}: Loc = ty_range_loc(l_, {}, {}, loc_);", lv, inner.range.0, inner.range.1));
                    let r = self.user_action(inner, lv.clone());
                    let v = self.fresh(item.binder.as_deref().unwrap_or("inl"));
                    self.lines.push(format!("    let {}: {} = {};", v, rt, r));
                    slots.push((v, item.ty.clone()));
                    slot_locs.push(lv);
                }
            }
        }
        let cx = Ctx { slots, slot_locs, loc };
        self.expr(&alt.action, &cx)
    }

    /// A constructor's own `loc: loc` field is its location
    fn own_loc_ctors(&self, id: TypeId) -> Vec<String> {
        match &self.c.types.get(id).kind {
            TypeKind::Variant(cs) => cs
                .iter()
                .enumerate()
                .filter(|(_, ct)| matches!(&ct.payload, Payload::Record(fs) if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc)))
                .map(|(k, _)| format!("{}::{} {{ loc, .. }}", self.n.inner[id.0 as usize], self.n.ctor[&(id, k)]))
                .collect(),
            _ => vec![],
        }
    }

    /// A Rust expression for `e` (a `Copy` value of the arena tier). Rust evaluates operands left
    /// to right, which matches the hoisting order of the other backends.
    fn expr(&mut self, e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        let n = self.n;
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].0.clone(),
            TExprKind::Var(VarRef::Local(x)) => self.lookup(x),
            TExprKind::Int(v) => rs_int(*v),
            TExprKind::Float(f) => rs_float(*f),
            TExprKind::Str(s) => rs_str(s),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "()".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                let tn = &n.ty[ty.0 as usize];
                let cn = &n.ctor[&(*ty, *ctor)];
                if c.types.get(*ty).is_enum() {
                    return format!("{}::{}", tn, cn);
                }
                let kind = &n.inner[ty.0 as usize];
                let vals: Vec<String> = args.iter().map(|a| self.expr(a, cx)).collect();
                let k = match &c.types.ctor(*ty, *ctor).payload {
                    Payload::None => format!("{}::{}", kind, cn),
                    Payload::Tuple(_) => format!("{}::{}({})", kind, cn, vals.join(", ")),
                    Payload::Record(fs) => {
                        let parts: Vec<String> = fs.iter().zip(&vals).map(|(f, v)| format!("{}: {}", Names::field(&f.name), v)).collect();
                        let k = format!("{}::{} {{ {} }}", kind, cn, parts.join(", "));
                        if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc) {
                            return format!(
                                "{{ let ty_k = {}; let ty_l = match ty_k {{ {}::{} {{ loc, .. }} => loc, _ => unreachable!() }}; {}::new(cx_.a, ty_k, ty_l) }}",
                                k, kind, cn, tn
                            );
                        }
                        k
                    }
                };
                format!("{}::new(cx_.a, {}, {})", tn, k, cx.loc)
            }
            TExprKind::Record { ty, fields } => {
                let names = Names::record_fields(c, *ty);
                let vals: Vec<String> = fields.iter().map(|f| self.expr(f, cx)).collect();
                let parts: Vec<String> = names.iter().zip(&vals).map(|(f, v)| format!("{}: {}", f, v)).collect();
                if n.kind(*ty) == Kind::SyntaxError {
                    return format!("SyntaxError {{ {} }}", parts.join(", "));
                }
                format!("{}::new(cx_.a, {} {{ {} }})", n.ty[ty.0 as usize], n.inner[ty.0 as usize], parts.join(", "))
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                let f = &Names::record_fields(c, *ty)[*field];
                format!("({}).{}", v, f)
            }
            TExprKind::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("({},)", parts.join(", "))
            }
            TExprKind::List(es) => {
                let Ty::List(et) = &e.ty else { unreachable!() };
                if es.is_empty() {
                    return format!("(&[] as &'a [{}])", n.ra(et));
                }
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("cx_.a.alloc_slice::<{}>(&[{}])", n.ra(et), parts.join(", "))
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                format!("ty_cons(cx_.a, {}, {})", hv, tv)
            }
            TExprKind::Append(a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                format!("ty_append(cx_.a, {}, {})", av, bv)
            }
            TExprKind::None => format!("None::<{}>", match &e.ty {
                Ty::Option(x) => n.ra(x),
                _ => "()".into(),
            }),
            TExprKind::Some(x) => format!("Some({})", self.expr(x, cx)),
            TExprKind::Call(Callee::Builtin(Builtin::StringConcat), args) if matches!(args[0].kind, TExprKind::List(_)) => {
                // `a ++ b` on strings: the parts on the stack, joined in the arena
                let TExprKind::List(es) = &args[0].kind else { unreachable!() };
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("ty_concat(cx_.a, &[{}])", parts.join(", "))
            }
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                match callee {
                    Callee::Builtin(Builtin::IntOfString) => format!("ty_int_of_string({}, {})?", a[0], cx.loc),
                    Callee::Builtin(Builtin::FloatOfString) => format!("ty_float_of_string({}, {})?", a[0], cx.loc),
                    Callee::Builtin(Builtin::StringOfInt) => format!("ty_int_str(cx_.a, {})", a[0]),
                    Callee::Builtin(Builtin::MapEmpty) => "Map::new()".to_string(),
                    Callee::Builtin(Builtin::MapGet) => format!("({}).get(&{})", a[0], a[1]),
                    Callee::Builtin(Builtin::MapSet) => format!("({}).set(cx_.a, {}, {})", a[0], a[1], a[2]),
                    Callee::Builtin(Builtin::MapRemove) => format!("({}).remove(cx_.a, &{})", a[0], a[1]),
                    Callee::Builtin(Builtin::StringConcat) => format!("ty_concat(cx_.a, {})", a[0]),
                    Callee::Builtin(Builtin::ListRev) => format!("ty_rev(cx_.a, {})", a[0]),
                    Callee::Builtin(Builtin::ListLength) => format!("(({}).len() as i64)", a[0]),
                    Callee::Builtin(Builtin::Trace) => a[0].clone(),
                    Callee::Builtin(Builtin::LocOf) => format!("({}).loc", a[0]),
                    Callee::Builtin(Builtin::At) => match &args[1].ty {
                        Ty::Named(id) => {
                            let own = self.own_loc_ctors(*id);
                            if own.is_empty() {
                                format!("{}::new(cx_.a, ({}).kind, {})", n.ty[id.0 as usize], a[1], a[0])
                            } else {
                                format!(
                                    "{{ let mut ty_k = ({}).kind; let ty_l: Loc = {}; if let {} = &mut ty_k {{ *loc = ty_l; }} {}::new(cx_.a, ty_k, ty_l) }}",
                                    a[1],
                                    a[0],
                                    own.join(" | "),
                                    n.ty[id.0 as usize]
                                )
                            }
                        }
                        _ => unreachable!("`at` takes a variant"),
                    },
                    Callee::Builtin(Builtin::Chars) => format!("ty_chars(cx_.a, {})", a[0]),
                    Callee::Builtin(Builtin::CharCode) => format!("ty_char_code({})", a[0]),
                    Callee::Builtin(Builtin::CharOf) => format!("ty_char_of(cx_.a, {})", a[0]),
                    // Externs take and return owned values
                    Callee::Extern(i) => format!(
                        "cx_.x.{}({}).map_err(|m| ty_err(&m, {}))?.to_arena(cx_.a)",
                        Names::field(&c.externs[*i].name),
                        a.iter().map(|x| format!("({}).to_owned_value()", x)).collect::<Vec<_>>().join(", "),
                        cx.loc
                    ),
                    Callee::Fun(i) => format!(
                        "ty_fn_{}({}, cx_{}{})?",
                        c.funs[*i].name,
                        cx.loc,
                        if c.funs[*i].reports { ", r_" } else { "" },
                        a.iter().map(|x| format!(", {}", x)).collect::<String>()
                    ),
                    // The message and the location are evaluated only if the report is kept
                    Callee::Op { .. } => unreachable!("refused by `unsupported`"),
                    Callee::Report(l) => {
                        let index = if c.diagnostic_type.is_some() { "d_.map(|d| d.index())" } else { "None" };
                        format!(
                            "{{ let d_ = {}; let l_ = r_.level(Level::{}, {}); if l_ != Level::None {{ r_.add(l_, d_.map(|d| d.to_owned_value()), ({}).to_string(), {}) }} }}",
                            a[0],
                            camel_case(l.name()),
                            index,
                            a[1],
                            a[2]
                        )
                    }
                }
            }
            TExprKind::Let(p, e1, e2) => {
                let depth = self.scope.len();
                let bs = self.bind_let(p, e1, cx);
                let r = self.expr(e2, cx);
                self.scope.truncate(depth);
                format!("{{ {} {} }}", bs, r)
            }
            TExprKind::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                let tv = self.expr(t, cx);
                let fv = self.expr(f, cx);
                format!("(if {} {{ {} }} else {{ {} }})", cv, tv, fv)
            }
            TExprKind::Match(scrut, arms) => {
                let arms: Vec<Arm> = assign_arms(arms, "");
                self.matching(scrut, &arms, cx)
            }
            TExprKind::Binary(op, a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                match op {
                    BinOp::Add => format!("i64::wrapping_add({}, {})", av, bv),
                    BinOp::Sub => format!("i64::wrapping_sub({}, {})", av, bv),
                    BinOp::Mul => format!("i64::wrapping_mul({}, {})", av, bv),
                    BinOp::Div => format!("ty_int_div({}, {}, {})?", av, bv, cx.loc),
                    BinOp::Rem => format!("ty_int_rem({}, {}, {})?", av, bv, cx.loc),
                    BinOp::Shl => format!("ty_int_shl({}, {}, {})?", av, bv, cx.loc),
                    BinOp::Shr => format!("ty_int_shr({}, {}, {})?", av, bv, cx.loc),
                    _ => format!("({} {} {})", av, op.spelling(), bv),
                }
            }
            TExprKind::Not(a) => format!("(!{})", self.expr(a, cx)),
            TExprKind::Unary(UnOp::Neg, a) => format!("i64::wrapping_neg({})", self.expr(a, cx)),
            TExprKind::Unary(UnOp::BitNot, a) => format!("(!{})", self.expr(a, cx)),
            TExprKind::Fail(msg) => match &msg.kind {
                TExprKind::Str(m) => format!("(return Err(ty_err({}, {})))", rs_str(m), cx.loc),
                _ => {
                    let m = self.expr(msg, cx);
                    format!("(return Err(ty_err({}, {})))", m, cx.loc)
                }
            },
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// The statements of `let p = e1 in`: evaluate `e1` and bind the variables of `p` to its parts
    fn bind_let(&mut self, p: &TPat, e1: &TExpr, cx: &Ctx) -> String {
        let v = self.expr(e1, cx);
        let t = self.fresh("t");
        let mut conds = Vec::new();
        let mut binds = Vec::new();
        self.pat(p, &t, &e1.ty, &mut conds, &mut binds);
        let bs = self.bind(binds);
        format!("let {}: {} = {}; {}", t, self.n.ra(&e1.ty), v, bs)
    }

    /// The body of a function with self tail calls, inside its loop: each path ends in `return` or
    /// `continue`.
    fn tail(&mut self, t: &Tail, cx: &Ctx) -> String {
        match t {
            Tail::Return(e) => format!("return Ok({});", self.expr(e, cx)),
            Tail::Again(args) => {
                // All arguments are evaluated before the first parameter changes
                let mut lets = String::new();
                let mut sets = String::new();
                for (i, e) in args {
                    let v = self.expr(e, cx);
                    let (p, t) = self.params[*i].clone();
                    if args.len() == 1 {
                        let _ = write!(sets, "{} = {}; ", p, v);
                    } else {
                        let n = self.fresh("n");
                        let _ = write!(lets, "let {}: {} = {}; ", n, self.n.ra(&t), v);
                        let _ = write!(sets, "{} = {}; ", p, n);
                    }
                }
                format!("{}{}continue;", lets, sets)
            }
            Tail::Let(p, e1, e2) => {
                let depth = self.scope.len();
                let bs = self.bind_let(p, e1, cx);
                let r = self.tail(e2, cx);
                self.scope.truncate(depth);
                format!("{} {}", bs, r)
            }
            Tail::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                let tv = self.tail(t, cx);
                let fv = self.tail(f, cx);
                format!("if {} {{ {} }} else {{ {} }}", cv, tv, fv)
            }
            Tail::Match(scrut, arms) => self.matching(scrut, &tail_arms(arms), cx),
        }
    }

    fn body(&mut self, b: Body, cx: &Ctx) -> String {
        match b {
            Body::Assign(_, e) => self.expr(e, cx),
            Body::Tail(t) => self.tail(t, cx),
        }
    }

    /// A `match`, as an expression (its value is that of the arm taken)
    fn matching(&mut self, scrut: &TExpr, arms: &[Arm], cx: &Ctx) -> String {
        let s = self.fresh("s");
        let sv = self.expr(scrut, cx);
        let mut out = format!("{{ let {}: {} = {}; ", s, self.n.ra(&scrut.ty), sv);
        if arms.iter().any(|a| a.guard.is_some()) {
            out.push_str(&self.guarded_match(&s, &scrut.ty, arms, cx));
            out.push_str(" }");
            return out;
        }
        let mut first = true;
        let mut closed = false;
        for arm in arms {
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.pat(arm.pat, &s, &scrut.ty, &mut conds, &mut binds);
            let depth = self.scope.len();
            let bs = self.bind(binds);
            let v = self.body(arm.body, cx);
            self.scope.truncate(depth);
            let block = format!("{{ {} {} }}", bs, v);
            if conds.is_empty() {
                if first {
                    out.push_str(&block);
                } else {
                    let _ = write!(out, " else {}", block);
                }
                closed = true;
                break;
            }
            let _ = write!(out, "{}if {} {}", if first { "" } else { " else " }, conds.join(" && "), block);
            first = false;
        }
        if !closed {
            out.push_str(" else { unreachable!() }");
        }
        out.push_str(" }");
        out
    }

    /// A `match` with guards, as a labeled block that the arm taken leaves with `break` (an arm
    /// whose guard is false falls through to the next one). In tail position, the arm taken leaves
    /// the function or starts it again, and the block needs no label.
    fn guarded_match(&mut self, s: &str, sty: &Ty, arms: &[Arm], cx: &Ctx) -> String {
        let label = arms.iter().any(|a| !a.body.is_tail()).then(|| format!("'{}", self.fresh("m")));
        let mut out = label.as_ref().map_or("{ ".to_string(), |l| format!("{}: {{ ", l));
        let mut closed = false;
        for arm in arms {
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.pat(arm.pat, s, sty, &mut conds, &mut binds);
            let depth = self.scope.len();
            let bs = self.bind(binds);
            let g = arm.guard.map(|g| self.expr(g, cx));
            let v = self.body(arm.body, cx);
            self.scope.truncate(depth);
            let leave = label.as_ref().map_or(v.clone(), |l| format!("break {} ({});", l, v));
            let inner = match &g {
                Some(g) => format!("{} if {} {{ {} }}", bs, g, leave),
                None if conds.is_empty() => format!("{} {}", bs, v),
                None => format!("{} {}", bs, leave),
            };
            if conds.is_empty() {
                let _ = write!(out, "{{ {} }} ", inner);
            } else {
                let _ = write!(out, "if {} {{ {} }} ", conds.join(" && "), inner);
            }
            if conds.is_empty() && g.is_none() {
                closed = true;
                break;
            }
        }
        if !closed {
            out.push_str("unreachable!() ");
        }
        out.push('}');
        out
    }

    fn bind(&mut self, binds: Vec<(String, String, Ty)>) -> String {
        let mut out = String::new();
        for (user, acc, ty) in binds {
            let v = self.fresh(&user);
            let _ = write!(out, "let {}: {} = {}; ", v, self.n.ra(&ty), acc);
            self.scope.push((user, v));
        }
        out
    }

    /// Turn a pattern into conditions and bindings. `acc` is an expression of type `ty` (a place
    /// or a `Copy` value).
    fn pat(&mut self, p: &TPat, acc: &str, ty: &Ty, conds: &mut Vec<String>, binds: &mut Vec<(String, String, Ty)>) {
        let c = self.c;
        let n = self.n;
        match p {
            TPat::Wild | TPat::Unit => {}
            TPat::Var(x) => binds.push((x.clone(), acc.to_string(), ty.clone())),
            TPat::As(x, inner) => {
                binds.push((x.clone(), acc.to_string(), ty.clone()));
                self.pat(inner, acc, ty, conds, binds);
            }
            TPat::Int(v) => conds.push(format!("{} == {}", acc, rs_int(*v))),
            TPat::Str(s) => conds.push(format!("{} == {}", acc, rs_str(s))),
            TPat::Bool(b) => conds.push(if *b { acc.to_string() } else { format!("!{}", acc) }),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    self.pat(p, &format!("{}.{}", acc, i), t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                let tn = &n.ty[tid.0 as usize];
                let cn = &n.ctor[&(*tid, *ctor)];
                if c.types.get(*tid).is_enum() {
                    conds.push(format!("{} == {}::{}", acc, tn, cn));
                    return;
                }
                let kind = &n.inner[tid.0 as usize];
                let payload = &c.types.ctor(*tid, *ctor).payload;
                let any = match payload {
                    Payload::None => format!("{}::{}", kind, cn),
                    Payload::Tuple(_) => format!("{}::{}(..)", kind, cn),
                    Payload::Record(_) => format!("{}::{} {{ .. }}", kind, cn),
                };
                conds.push(format!("matches!({}.kind, {})", acc, any));
                let tys = payload.tys();
                for (j, (p, t)) in args.iter().zip(&tys).enumerate() {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    let pat = match payload {
                        Payload::Tuple(_) => format!("{}::{}({}ty_f, ..)", kind, cn, "_, ".repeat(j)),
                        Payload::Record(fs) => format!("{}::{} {{ {}: ty_f, .. }}", kind, cn, Names::field(&fs[j].name)),
                        Payload::None => unreachable!(),
                    };
                    let field = format!("(match {}.kind {{ {} => ty_f, _ => unreachable!() }})", acc, pat);
                    self.pat(p, &field, t, conds, binds);
                }
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                for ((p, f), t) in fields.iter().zip(&names).zip(&tys) {
                    self.pat(p, &format!("{}.{}", acc, f), t, conds, binds);
                }
            }
            TPat::Nil => conds.push(format!("{}.is_empty()", acc)),
            TPat::Cons(h, tl) => {
                let Ty::List(et) = ty else { unreachable!() };
                conds.push(format!("!{}.is_empty()", acc));
                self.pat(h, &format!("{}[0]", acc), et, conds, binds);
                self.pat(tl, &format!("(&{}[1..])", acc), ty, conds, binds);
            }
            TPat::None => conds.push(format!("{}.is_none()", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{}.is_some()", acc));
                self.pat(inner, &format!("{}.unwrap()", acc), it, conds, binds);
            }
        }
    }
}
