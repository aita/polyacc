//! Rust backend: generates a single Rust module file (`mod calc;`) with the types, lexer, parser tables,
//! runtime and the public API (`parse_<start>`, `try_parse_<start>`, `start_<start>`, `tokenize`, `to_sexp`).
//! No external crates.
//!
//! Values are immutable and cheap to clone: variant and record types are `Rc` wrappers and lists are `Rc<[T]>`.

use super::{camel_case, snake_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::texpr::{Callee, TArm, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert, LexTarget};
use crate::grammar::lalr::{Action, Tables};
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

const RUNTIME: &str = include_str!("runtime.rs");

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
    "RefCell",
    // Internal names of the runtime
    "TyActionFn", "TyBuilder", "TyConvertFn", "TyErrList", "TyFrame", "TyLexTables", "TyParseTables", "TyResult",
];

/// Value-level names locals must avoid.
const RESERVED_VALUES: &[&str] = &["v_", "l_", "loc_", "x_", "r_", "to_sexp", "tokenize", "fmt"];

/// Constructs that cannot be represented by the Rust backend.
pub fn unsupported(c: &Checked, g: &Grammar) -> Vec<String> {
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
    let mut e = Emitter { c, g, v, n: &names, out: String::new() };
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
        Names { ty, inner, node, ctor, term, kinds, features, feature_enum, levels, diag }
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

    fn is_copy(&self, t: &Ty) -> bool {
        match t {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Loc | Ty::Unit => true,
            Ty::Named(id) => self.kind(*id) == Kind::Enum,
            _ => false,
        }
    }

    /// Use of a variable or place of type `t` as an owned value.
    fn owned(&self, place: &str, t: &Ty) -> String {
        if self.is_copy(t) {
            place.to_string()
        } else {
            format!("{}.clone()", place)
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
    out: String,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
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
        self.line("type TyActionFn = fn(&[Value], &[Loc], Loc, &dyn Externs) -> TyResult<Value>;");
        self.line("type TyConvertFn = fn(usize, &str, Loc, &dyn Externs) -> Option<TyResult<Value>>;");
        self.out.push_str(RUNTIME);
        self.line("");
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.actions_and_tables();
        self.lexer();
        self.sexp();
        self.api();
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

    /// The spec's `fn` declarations (`ty_fn_<name>`). They take the location of the rule being
    /// reduced (where their errors are reported) and the externs before their own parameters.
    fn funs(&mut self) {
        for fd in &self.c.funs {
            let mut f = FnGen::new(self.c, self.n);
            let mut params = Vec::new();
            for (p, t) in &fd.params {
                let v = f.fresh(p);
                match t {
                    Ty::List(et) => {
                        params.push(format!(", {}: TyTail<{}>", v, self.n.rs(et)));
                        f.views.insert(v.clone());
                    }
                    _ => params.push(format!(", {}: {}", v, self.n.rs(t))),
                }
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "loc_".into() };
            let r = f.expr(&fd.body, &cx);
            let rt = self.n.rs(&fd.ret);
            // A function that reports takes the collector of the reports
            let rp = if fd.reports { format!(", r_: &TyReporter<{}>", self.n.diag()) } else { String::new() };
            let _ = writeln!(self.out, "fn ty_fn_{}(loc_: Loc, x_: &dyn Externs{}{}) -> TyResult<{}> {{", fd.name, rp, params.concat(), rt);
            for l in &f.lines {
                self.out.push_str(l);
                self.out.push('\n');
            }
            let _ = writeln!(self.out, "    let ty_r: {} = {};", rt, r);
            self.line("    Ok(ty_r)");
            self.line("}");
            self.line("");
        }
    }

    /// The reports of the check function `f` on `v` (a reference), at the levels in `levels`
    fn run_check(&self, f: usize, v: &str, ext_arg: &str) -> String {
        let arg = if matches!(self.c.funs[f].params[0].1, Ty::List(_)) { format!("TyTail::of(({}).clone())", v) } else { format!("({}).clone()", v) };
        let level_of = format!("|d: &{}| {}", self.n.diag(), if self.c.diagnostic_type.is_some() { "levels.get(d.index())" } else { "None" });
        format!(
            "{{ let level_of = {}; let r_ = TyReporter::new(&level_of); let res = ty_fn_{}(NO_LOC, {}, &r_, {}); r_.finish(res) }}",
            level_of, self.c.funs[f].name, ext_arg, arg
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
        self.line("");
        let multi = !self.c.features.is_empty();
        for (i, (rg, t)) in self.v.tables.iter().enumerate() {
            let name = if multi { format!("TY_TABLES_{}", i) } else { "TY_TABLES".to_string() };
            self.parse_tables(&name, rg, t);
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
    fn parse_tables(&mut self, name: &str, g: &Grammar, t: &Tables) {
        self.line(format!("static {}: TyParseTables = TyParseTables {{", name));
        self.line("    action: &[");
        for row in &t.action {
            let cells: Vec<String> = row
                .iter()
                .map(|(term, a)| {
                    let code = match a {
                        Action::Shift(s) => *s as i64,
                        Action::Accept => -1,
                        Action::Reduce(p) => -(*p as i64) - 2,
                    };
                    format!("({}, {})", term, code)
                })
                .collect();
            self.line(format!("        &[{}],", cells.join(", ")));
        }
        self.line("    ],");
        self.line("    goto: &[");
        for row in &t.goto {
            let cells: Vec<String> = row.iter().map(|(n, s)| format!("({}, {})", n, s)).collect();
            self.line(format!("        &[{}],", cells.join(", ")));
        }
        self.line("    ],");
        self.line("    prods: TY_PRODS,");
        self.line("    term_names: TY_TERM_NAMES,");
        let state_syms: Vec<String> = t
            .states
            .iter()
            .map(|st| match st.kernel.iter().find(|&&(_, d)| d > 0) {
                Some(&(p, d)) => rs_str(g.sym_name(g.prods[p].rhs[d - 1])),
                None => rs_str(""),
            })
            .collect();
        self.line(format!("    state_symbols: &[{}],", state_syms.join(", ")));
        self.line("    state_items: &[");
        for st in &t.states {
            let its: Vec<String> = st.kernel.iter().map(|&(p, d)| format!("({}, {})", p, d)).collect();
            self.line(format!("        &[{}],", its.join(", ")));
        }
        self.line("    ],");
        self.line("    prod_lhs: TY_PROD_LHS,");
        self.line("    prod_rhs: TY_PROD_RHS,");
        let ei = crate::backend::error_info(self.c, g, t);
        let desc: Vec<String> = ei.desc.iter().map(|x| rs_str(x)).collect();
        self.line(format!("    err_desc: &[{}],", desc.join(", ")));
        let single: Vec<String> = ei.single.iter().map(|x| x.to_string()).collect();
        self.line(format!("    err_single: &[{}],", single.join(", ")));
        let ctx: Vec<String> = ei.ctx.iter().map(|x| rs_str(x)).collect();
        self.line(format!("    err_ctx: &[{}],", ctx.join(", ")));
        let br: Vec<String> = ei.bracket.iter().map(|x| x.to_string()).collect();
        self.line(format!("    err_bracket: &[{}],", br.join(", ")));
        let msgs: Vec<String> = ei.message.iter().enumerate().filter(|(_, m)| !m.is_empty()).map(|(s, m)| format!("({}, {})", s, rs_str(m))).collect();
        self.line(format!("    err_message: &[{}],", msgs.join(", ")));
        for (name, cb) in [("act", crate::backend::action_comb(g, t)), ("goto", crate::backend::goto_comb(g, t))] {
            let base: Vec<String> = cb.base.iter().map(|x| x.to_string()).collect();
            let check: Vec<String> = cb.check.iter().map(|x| x.to_string()).collect();
            let value: Vec<String> = cb.value.iter().map(|x| x.to_string()).collect();
            self.line(format!("    {}_base: &[{}],", name, base.join(", ")));
            self.line(format!("    {}_check: &[{}],", name, check.join(", ")));
            self.line(format!("    {}_value: &[{}],", name, value.join(", ")));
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

    /// Emit the action function for a production and return the expression to put in the table.
    fn production_fn(&mut self, p: usize) -> String {
        let pr = &self.g.prods[p];
        let lhs_ty = &self.g.nonterms[pr.lhs].ty;
        let elem = |t: &Ty| match t {
            Ty::List(x) | Ty::Option(x) => (**x).clone(),
            _ => unreachable!("macro nonterminal of unexpected type"),
        };
        match &pr.action {
            ProdAction::Accept => "ty_m_unit".into(),
            ProdAction::BuilderNil => "ty_m_nil".into(),
            ProdAction::OptNone => format!("ty_m_none::<{}>", self.n.rs(&elem(lhs_ty))),
            ProdAction::OptSome => format!("ty_m_some::<{}>", self.n.rs(&elem(lhs_ty))),
            ProdAction::Identity => "ty_m_first".into(),
            ProdAction::ListEmpty => format!("ty_m_empty::<{}>", self.n.rs(&elem(lhs_ty))),
            ProdAction::ListFreeze => format!("ty_m_freeze::<{}>", self.n.rs(&elem(lhs_ty))),
            ProdAction::BuilderSingle => "ty_m_single".into(),
            ProdAction::BuilderCons { list, elem } => format!("ty_m_cons::<{}, {}>", list, elem),
            ProdAction::User(ua) => {
                let name = format!("ty_a{}", p);
                let rule = &self.c.rules[ua.rule];
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "loc_".into());
                let _ = writeln!(self.out, "// {}", self.g.show_prod(p, None));
                let _ = writeln!(self.out, "fn {}(v_: &[Value], l_: &[Loc], loc_: Loc, x_: &dyn Externs) -> TyResult<Value> {{", name);
                for l in &f.lines {
                    self.out.push_str(l);
                    self.out.push('\n');
                }
                let _ = writeln!(self.out, "    let ty_r: {} = {};", self.n.rs(&rule.ty), r);
                self.line("    Ok(ty_val(ty_r))");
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
        self.convert_fn();
        if !c.tokens_vary {
            self.lexer_tables("TY_LEXER", &c.lexers[0]);
            return;
        }
        // One lexer per distinct set of tokens, chosen by the features like the parse tables
        for (i, l) in c.lexers.iter().enumerate() {
            self.lexer_tables(&format!("TY_LEXER_{}", i), l);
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

    fn lexer_tables(&mut self, name: &str, l: &crate::elab::LexerInfo) {
        let d = &l.dfa;
        let classes: Vec<String> = d.byte_class.iter().map(|c| c.to_string()).collect();
        let mut trans = Vec::new();
        for row in &d.trans {
            for t in row {
                trans.push(t.map(|t| t as i64).unwrap_or(-1).to_string());
            }
        }
        let accept: Vec<String> = d
            .accept
            .iter()
            .map(|a| match a.map(|p| l.targets[p]) {
                None => "-1".to_string(),
                Some(LexTarget::Skip(_)) => "-2".to_string(),
                Some(LexTarget::Token(k)) => (k + FIRST_TOKEN).to_string(),
            })
            .collect();
        self.line(format!("static {}: TyLexTables = TyLexTables {{", name));
        self.line(format!("    byte_class: &[{}],", classes.join(", ")));
        self.line(format!("    num_classes: {},", d.num_classes));
        self.line(format!("    trans: &[{}],", trans.join(", ")));
        self.line(format!("    accept: &[{}],", accept.join(", ")));
        self.line("    convert: ty_convert,");
        self.line("};");
        self.line("");
    }

    fn convert_fn(&mut self) {
        self.line("fn ty_convert(kind: usize, s: &str, l: Loc, x: &dyn Externs) -> Option<TyResult<Value>> {");
        self.line("    match kind {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let body = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "Some(Ok(ty_val(s.to_string())))".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "Some(ty_int_of_string(s, l).map(ty_val))".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "Some(ty_float_of_string(s, l).map(ty_val))".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Extern(i)) => format!(
                    "Some(x.{}(s.to_string()).map_err(|m| ty_err(&m, l)).map(ty_val))",
                    Names::field(&self.c.externs[i].name)
                ),
            };
            self.line(format!("        {} => {}, // {}", k + FIRST_TOKEN, body, tok.display()));
        }
        self.line("        _ => None,");
        self.line("    }");
        self.line("}");
        self.line("");
    }

    fn sexp(&mut self) {
        let c = self.c;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let name = self.n.ty[i].clone();
            match self.n.kind(id) {
                Kind::Enum => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    self.line(format!("impl Sexp for {} {{", name));
                    self.line("    fn sexp(&self) -> String {");
                    self.line("        match self {");
                    for (k, ct) in cs.iter().enumerate() {
                        self.line(format!("            {}::{} => {}.into(),", name, self.n.ctor[&(id, k)], rs_str(&ct.name)));
                    }
                    self.line("        }");
                    self.line("    }");
                    self.line("}");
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
                    self.line(format!("impl Sexp for {} {{", name));
                    self.line("    fn sexp(&self) -> String {");
                    self.line("        match &self.kind {");
                    for a in arms {
                        self.line(a);
                    }
                    self.line("        }");
                    self.line("    }");
                    self.line("}");
                }
                Kind::Record => {
                    let TypeKind::Record(fs) = &d.kind else { unreachable!() };
                    let parts: Vec<String> = Names::record_fields(c, id)
                        .iter()
                        .zip(fs)
                        .map(|(f, fd)| format!("format!(\":{} {{}}\", self.{}.sexp())", fd.name, f))
                        .collect();
                    self.line(format!("impl Sexp for {} {{", name));
                    self.line("    fn sexp(&self) -> String {");
                    self.line(format!("        ty_sexp_record({}, &[{}])", rs_str(&d.name), parts.join(", ")));
                    self.line("    }");
                    self.line("}");
                }
                Kind::SyntaxError | Kind::Pending => continue,
            }
            self.line("");
        }
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let ext_param = if has_ext { ", x: &dyn Externs" } else { "" };
        let ext_arg = if has_ext { "x" } else { "&TY_NO_EXTERNS" };
        let multi = !c.features.is_empty();
        let mut ext_pass = if has_ext { ", x".to_string() } else { String::new() };
        let mut ext_param = ext_param.to_string();
        let tables = if multi { "ty_tables(features)" } else { "&TY_TABLES" };
        if multi {
            ext_param.push_str(&format!(", features: {}", self.n.features));
            ext_pass.push_str(", features");
        }
        // The diagnostics' type in `ParseResult`, and the levels the parse functions take
        let mut diag_ty = String::new();
        if c.diagnostic_type.is_some() {
            diag_ty = format!(", {}", self.n.diag());
            ext_param.push_str(&format!(", levels: &{}", self.n.levels));
            ext_pass.push_str(", levels");
        }
        self.line("/// Downcast a semantic value (e.g. `Element::value`, `Checkpoint::Accepted::value`).");
        self.line("pub fn value_as<T: Clone + 'static>(v: &Value) -> Option<T> {");
        self.line("    v.downcast_ref::<T>().cloned()");
        self.line("}");
        self.line("");
        let lex = if c.tokens_vary { "ty_lexer(features)" } else { "&TY_LEXER" };
        if !c.lexers.is_empty() {
            let mut params = if has_ext { ", x: &dyn Externs".to_string() } else { String::new() };
            if c.tokens_vary {
                params.push_str(&format!(", features: {}", self.n.features));
            }
            self.line("/// Split the input into tokens. The last token is EOF; lexical errors become ERROR tokens.");
            self.line(format!("pub fn tokenize(text: &str{}) -> Vec<Token> {{", params));
            self.line(format!("    ty_lex({}, text, {})", lex, ext_arg));
            self.line("}");
            self.line("");
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.n.rs(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = module_name(&r.name);
            if !c.lexers.is_empty() {
                self.line(format!("/// Parse the whole input as `{}`. Stops at the first error.", r.name));
                self.line(format!("pub fn parse_{}(text: &str{}) -> Result<{}, SyntaxError> {{", base, ext_param, ret));
                self.line(format!("    parse_{}_tokens(ty_lex({}, text, {}){})", base, lex, ext_arg, ext_pass));
                self.line("}");
                self.line("");
                self.line(format!("/// Parse the whole input as `{}` with error recovery.", r.name));
                self.line(format!("pub fn try_parse_{}(text: &str{}) -> ParseResult<{}{}> {{", base, ext_param, ret, diag_ty));
                self.line(format!("    try_parse_{}_tokens(ty_lex({}, text, {}){})", base, lex, ext_arg, ext_pass));
                self.line("}");
                self.line("");
            }
            self.line("/// Parse a token sequence produced by an external lexer. It must end with EOF (kind 0).");
            self.line(format!("pub fn parse_{}_tokens(tokens: Vec<Token>{}) -> Result<{}, SyntaxError> {{", base, ext_param, ret));
            self.line(format!("    let v = {}({}, {}, tokens, {}).map(|v| ty_get::<{}>(&v))?;", if c.glr { "ty_glr_run" } else { "ty_run" }, tables, state, ext_arg, ret));
            if let Some(k) = r.check {
                // `#[check(f)]`: the first error-level report fails the parse
                self.line(format!("    if let Some(r) = {}.iter().find(|r| r.level == Level::Error) {{", self.run_check(k, "&v", ext_arg)));
                self.line("        return Err(ty_report_error(r));");
                self.line("    }");
            }
            self.line("    Ok(v)");
            self.line("}");
            self.line("");
            self.line("/// Parse a token sequence with error recovery. ERROR tokens are reported as errors.");
            self.line(format!("pub fn try_parse_{}_tokens(tokens: Vec<Token>{}) -> ParseResult<{}{}> {{", base, ext_param, ret, diag_ty));
            self.line(format!("    let (v, mut errors, accepted) = {}({}, {}, tokens, {});", if c.glr { "ty_glr_run_recover" } else { "ty_run_recover" }, tables, state, ext_arg));
            self.line(format!("    let v = v.map(|v| ty_get::<{}>(&v));", ret));
            if let Some(k) = r.check {
                // `#[check(f)]`: its reports
                self.line(format!("    let diagnostics = v.as_ref().map_or(vec![], |v| {});", self.run_check(k, "v", ext_arg)));
            } else {
                self.line("    let diagnostics = vec![];");
            }
            self.line("    ParseResult { value: v, errors, accepted, diagnostics }");
            self.line("}");
            self.line("");
            // `check_<rule>`: the check function on a value of the rule
            if let Some(f) = r.check {
                self.line(format!("/// What `#[check]` reports on a value of `{}`, in the order it reports it. An error raised in", r.name));
                self.line("/// the check function (`fail`) is the last report, an error.");
                let xp = if has_ext { ", x: &dyn Externs" } else { "" };
                let lp = if c.diagnostic_type.is_some() { format!(", levels: &{}", self.n.levels) } else { String::new() };
                self.line(format!("pub fn check_{}(value: &{}{}{}) -> Vec<Report<{}>> {{", base, ret, xp, lp, self.n.diag()));
                self.line(format!("    {}", self.run_check(f, "value", ext_arg)));
                self.line("}");
                self.line("");
            }
            if c.glr {
                continue;
            }
            self.line("/// Entry point of the checkpoint API.");
            let fparam = if multi { format!("features: {}", self.n.features) } else { String::new() };
            if has_ext {
                let sep = if multi { ", " } else { "" };
                self.line(format!("pub fn start_{}<'a>(x: &'a dyn Externs{}{}) -> Checkpoint<'a> {{", base, sep, fparam));
            } else {
                self.line(format!("pub fn start_{}({}) -> Checkpoint<'static> {{", base, fparam));
            }
            self.line(format!("    ty_start({}, {}, {})", tables, state, ext_arg));
            self.line("}");
            self.line("");
        }
    }
}

// ---------------- Action bodies ----------------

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
    /// The locals and pattern places that hold a list as a `TyTail` (a suffix of a shared
    /// list): function parameters and the tails of `[x, ..rest]`, so that walking down a list
    /// copies nothing
    views: HashSet<String>,
}

impl<'a> FnGen<'a> {
    fn new(c: &'a Checked, n: &'a Names) -> Self {
        let used: HashSet<String> = RESERVED_VALUES.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        FnGen { c, n, lines: vec![], used, scope: vec![], views: HashSet::new() }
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

    /// The local that `e` reads, if it is a variable that holds a `TyTail`
    fn view_var(&self, e: &TExpr) -> Option<String> {
        match &e.kind {
            TExprKind::Var(VarRef::Local(x)) => Some(self.lookup(x)).filter(|v| self.views.contains(v)),
            _ => None,
        }
    }

    /// `acc` (a place of a list type) as a `TyTail` expression
    fn as_view(&self, acc: &str) -> String {
        if self.views.contains(acc) {
            acc.to_string()
        } else {
            format!("TyTail::of({}.clone())", acc)
        }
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
            let rt = self.n.rs(&item.ty);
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

    /// A Rust expression (owned value) for `e`. Rust evaluates operands left to right, which matches
    /// the hoisting order of the other backends.
    fn expr(&mut self, e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        let n = self.n;
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => n.owned(&cx.slots[*i].0, &cx.slots[*i].1),
            TExprKind::Var(VarRef::Local(x)) => match self.view_var(e) {
                Some(v) => format!("{}.list()", v),
                None => n.owned(&self.lookup(x), &e.ty),
            },
            TExprKind::Int(v) => rs_int(*v),
            TExprKind::Float(f) => rs_float(*f),
            TExprKind::Str(s) => format!("String::from({})", rs_str(s)),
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
                        // A constructor's own `loc: loc` field is its location
                        if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc) {
                            return format!(
                                "{{ let ty_k = {}; let ty_l = match &ty_k {{ {}::{} {{ loc, .. }} => *loc, _ => unreachable!() }}; {}::new(ty_k, ty_l) }}",
                                k, kind, cn, tn
                            );
                        }
                        k
                    }
                };
                format!("{}::new({}, {})", tn, k, cx.loc)
            }
            TExprKind::Record { ty, fields } => {
                let names = Names::record_fields(c, *ty);
                let vals: Vec<String> = fields.iter().map(|f| self.expr(f, cx)).collect();
                let parts: Vec<String> = names.iter().zip(&vals).map(|(f, v)| format!("{}: {}", f, v)).collect();
                if n.kind(*ty) == Kind::SyntaxError {
                    return format!("SyntaxError {{ {} }}", parts.join(", "));
                }
                format!("{}::new({} {{ {} }})", n.ty[ty.0 as usize], n.inner[ty.0 as usize], parts.join(", "))
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                let f = &Names::record_fields(c, *ty)[*field];
                n.owned(&format!("({}).{}", v, f), &e.ty)
            }
            TExprKind::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("({},)", parts.join(", "))
            }
            TExprKind::List(es) => {
                let Ty::List(et) = &e.ty else { unreachable!() };
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("Rc::<[{}]>::from(vec![{}])", n.rs(et), parts.join(", "))
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                format!("ty_cons({}, &{})", hv, tv)
            }
            TExprKind::Append(a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                format!("ty_append(&{}, &{})", av, bv)
            }
            TExprKind::None => format!("None::<{}>", match &e.ty {
                Ty::Option(x) => n.rs(x),
                _ => "()".into(),
            }),
            TExprKind::Some(x) => format!("Some({})", self.expr(x, cx)),
            TExprKind::Call(callee, args) => {
                // A list passed to a function is a `TyTail`; a list in a variable that holds one is
                // passed (and measured) without a copy
                let a: Vec<String> = args
                    .iter()
                    .map(|x| match (callee, &x.ty, self.view_var(x)) {
                        (Callee::Fun(_) | Callee::Builtin(Builtin::ListLength), Ty::List(_), Some(v)) => format!("{}.clone()", v),
                        (Callee::Fun(_), Ty::List(_), None) => format!("TyTail::of({})", self.expr(x, cx)),
                        _ => self.expr(x, cx),
                    })
                    .collect();
                match callee {
                    Callee::Builtin(Builtin::IntOfString) => format!("ty_int_of_string(&{}, {})?", a[0], cx.loc),
                    Callee::Builtin(Builtin::FloatOfString) => format!("ty_float_of_string(&{}, {})?", a[0], cx.loc),
                    Callee::Builtin(Builtin::StringOfInt) => format!("({}).to_string()", a[0]),
                    Callee::Builtin(Builtin::MapEmpty) => "Map::new()".to_string(),
                    Callee::Builtin(Builtin::MapGet) => format!("({}).get(&{})", a[0], a[1]),
                    Callee::Builtin(Builtin::MapSet) => format!("({}).set({}, {})", a[0], a[1], a[2]),
                    Callee::Builtin(Builtin::MapRemove) => format!("({}).remove(&{})", a[0], a[1]),
                    Callee::Builtin(Builtin::StringConcat) => format!("ty_concat(&{})", a[0]),
                    Callee::Builtin(Builtin::ListRev) => format!("ty_rev(&{})", a[0]),
                    Callee::Builtin(Builtin::ListLength) => format!("(({}).len() as i64)", a[0]),
                    Callee::Builtin(Builtin::Trace) => a[0].clone(),
                    Callee::Builtin(Builtin::LocOf) => format!("({}).loc", a[0]),
                    Callee::Builtin(Builtin::At) => match &args[1].ty {
                        Ty::Named(id) => {
                            // A constructor's own `loc: loc` field is its location: replaced too
                            let own: Vec<String> = match &c.types.get(*id).kind {
                                TypeKind::Variant(cs) => cs
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, ct)| matches!(&ct.payload, Payload::Record(fs) if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc)))
                                    .map(|(k, _)| format!("{}::{} {{ loc, .. }}", n.inner[id.0 as usize], n.ctor[&(*id, k)]))
                                    .collect(),
                                _ => vec![],
                            };
                            if own.is_empty() {
                                format!("{}::new(({}).kind.clone(), {})", n.ty[id.0 as usize], a[1], a[0])
                            } else {
                                format!(
                                    "{{ let mut ty_k = ({}).kind.clone(); let ty_l: Loc = {}; if let {} = &mut ty_k {{ *loc = ty_l; }} {}::new(ty_k, ty_l) }}",
                                    a[1],
                                    a[0],
                                    own.join(" | "),
                                    n.ty[id.0 as usize]
                                )
                            }
                        }
                        _ => unreachable!("`at` takes a variant"),
                    },
                    Callee::Builtin(Builtin::Chars) => format!("ty_chars(&{})", a[0]),
                    Callee::Builtin(Builtin::CharCode) => format!("ty_char_code(&{})", a[0]),
                    Callee::Builtin(Builtin::CharOf) => format!("ty_char_of({})", a[0]),
                    Callee::Extern(i) => format!(
                        "x_.{}({}).map_err(|m| ty_err(&m, {}))?",
                        Names::field(&c.externs[*i].name),
                        a.join(", "),
                        cx.loc
                    ),
                    Callee::Fun(i) => format!(
                        "ty_fn_{}({}, x_{}{})?",
                        c.funs[*i].name,
                        cx.loc,
                        if c.funs[*i].reports { ", r_" } else { "" },
                        a.iter().map(|x| format!(", {}", x)).collect::<String>()
                    ),
                    // The message and the location are evaluated only if the report is kept
                    Callee::Report(l) => format!(
                        "{{ let d_ = {}; let l_ = r_.level(Level::{}, d_.as_ref()); if l_ != Level::None {{ r_.add(l_, d_, {}, {}) }} }}",
                        a[0],
                        camel_case(l.name()),
                        a[1],
                        a[2]
                    ),
                }
            }
            TExprKind::Let(p, e1, e2) => {
                let v = self.expr(e1, cx);
                let t = self.fresh("t");
                let depth = self.scope.len();
                let mut conds = Vec::new();
                let mut binds = Vec::new();
                self.pat(p, &t, &e1.ty, &mut conds, &mut binds);
                let bs = self.bind(binds);
                let r = self.expr(e2, cx);
                self.scope.truncate(depth);
                format!("{{ let {}: {} = {}; {} {} }}", t, n.rs(&e1.ty), v, bs, r)
            }
            TExprKind::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                let tv = self.expr(t, cx);
                let fv = self.expr(f, cx);
                format!("(if {} {{ {} }} else {{ {} }})", cv, tv, fv)
            }
            TExprKind::Match(scrut, arms) => {
                let s = self.fresh("s");
                let mut out = match (&scrut.ty, self.view_var(scrut)) {
                    (Ty::List(et), Some(v)) => {
                        self.views.insert(s.clone());
                        format!("{{ let {}: TyTail<{}> = {}.clone(); ", s, n.rs(et), v)
                    }
                    _ => {
                        let sv = self.expr(scrut, cx);
                        format!("{{ let {}: {} = {}; ", s, n.rs(&scrut.ty), sv)
                    }
                };
                if arms.iter().any(|a| a.guard.is_some()) {
                    out.push_str(&self.guarded_match(&s, &scrut.ty, arms, cx));
                    out.push_str(" }");
                    return out;
                }
                let mut first = true;
                let mut closed = false;
                for TArm { pat: p, body, .. } in arms {
                    let mut conds = Vec::new();
                    let mut binds = Vec::new();
                    self.pat(p, &s, &scrut.ty, &mut conds, &mut binds);
                    let depth = self.scope.len();
                    let bs = self.bind(binds);
                    let v = self.expr(body, cx);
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
                    format!("(return Err(ty_err(&{}, {})))", m, cx.loc)
                }
            },
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// A `match` with guards, as a labeled block that the arm taken leaves with `break` (an arm
    /// whose guard is false falls through to the next one).
    fn guarded_match(&mut self, s: &str, sty: &Ty, arms: &[TArm], cx: &Ctx) -> String {
        let label = format!("'{}", self.fresh("m"));
        let mut out = format!("{}: {{ ", label);
        let mut closed = false;
        for arm in arms {
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.pat(&arm.pat, s, sty, &mut conds, &mut binds);
            let depth = self.scope.len();
            let bs = self.bind(binds);
            let g = arm.guard.as_ref().map(|g| self.expr(g, cx));
            let v = self.expr(&arm.body, cx);
            self.scope.truncate(depth);
            let inner = match &g {
                Some(g) => format!("{} if {} {{ break {} ({}); }}", bs, g, label, v),
                None if conds.is_empty() => format!("{} {}", bs, v),
                None => format!("{} break {} ({});", bs, label, v),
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

    /// `let` statements for pattern bindings (placed at the start of the arm's block).
    fn bind(&mut self, binds: Vec<(String, String, Ty)>) -> String {
        let mut out = String::new();
        for (user, acc, ty) in binds {
            let v = self.fresh(&user);
            match &ty {
                Ty::List(et) if self.views.contains(&acc) => {
                    let _ = write!(out, "let {}: TyTail<{}> = {}; ", v, self.n.rs(et), acc);
                    self.views.insert(v.clone());
                }
                _ => {
                    let _ = write!(out, "let {}: {} = {}; ", v, self.n.rs(&ty), acc);
                }
            }
            self.scope.push((user, v));
        }
        out
    }

    /// The value at a pattern place, to bind; a `TyTail` stays one
    fn place_value(&mut self, acc: &str, ty: &Ty) -> String {
        if self.views.contains(acc) {
            let v = format!("{}.clone()", acc);
            self.views.insert(v.clone());
            v
        } else {
            self.n.owned(acc, ty)
        }
    }

    /// Turn a pattern into conditions and bindings. `acc` is an owned expression of type `ty`.
    fn pat(&mut self, p: &TPat, acc: &str, ty: &Ty, conds: &mut Vec<String>, binds: &mut Vec<(String, String, Ty)>) {
        let c = self.c;
        let n = self.n;
        match p {
            TPat::Wild | TPat::Unit => {}
            TPat::Var(x) => binds.push((x.clone(), self.place_value(acc, ty), ty.clone())),
            TPat::As(x, inner) => {
                binds.push((x.clone(), self.place_value(acc, ty), ty.clone()));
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
                    let field = format!("(match &{}.kind {{ {} => ty_f.clone(), _ => unreachable!() }})", acc, pat);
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
                self.pat(h, &n.owned(&format!("{}[0]", acc), et), et, conds, binds);
                let tail = format!("{}.skip(1)", self.as_view(acc));
                self.views.insert(tail.clone());
                self.pat(tl, &tail, ty, conds, binds);
            }
            TPat::None => conds.push(format!("{}.is_none()", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{}.is_some()", acc));
                self.pat(inner, &format!("{}.clone().unwrap()", acc), it, conds, binds);
            }
        }
    }
}
