//! Go backend: generates a single Go file (one package) with the types, lexer, parser tables,
//! runtime and the public API (`Parse<Start>`, `TryParse<Start>`, `Start<Start>`, `Tokenize`, `ToSexp`).

use super::layout::{self, LexLayout, Nums, ParseLayout};
use super::{camel_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::{assign_arms, tail_arms, Arm, Body, Tail};
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert};
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

pub mod style;

const RUNTIME: &str = include_str!("runtime.go");

const KEYWORDS: &[&str] = &[
    "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if",
    "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var",
];

/// Predeclared identifiers, imported packages and the runtime's names.
const RESERVED: &[&str] = &[
    "any", "bool", "byte", "comparable", "complex64", "complex128", "error", "float32", "float64", "int", "int8", "int16", "int32",
    "int64", "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "true", "false", "iota", "nil", "append",
    "cap", "clear", "close", "complex", "copy", "delete", "imag", "len", "make", "max", "min", "new", "panic", "print", "println",
    "real", "recover", "math", "sort", "strconv", "strings", "sync", "utf8", "Pos", "Loc", "StartPos", "NoLoc", "SyntaxError",
    "ParseResult", "Token", "ActionError", "Element", "Item", "Env", "Checkpoint", "InputNeeded", "Shifting", "AboutToReduce",
    "HandlingError", "Accepted", "Rejected", "Externs", "Tokenize", "ToSexp", "v_", "l_", "loc_", "x_", "r_", "Level", "LevelDefault",
    "LevelNone", "LevelWarning", "LevelError", "DiagnosticInfo", "Report", "Diagnostics", "DiagnosticInfoOf", "Map",
];

/// Constructs that cannot be represented in Go.
pub fn unsupported(c: &Checked, g: &Grammar) -> Vec<String> {
    let effects = super::effects_unsupported(c, "Go");
    if !effects.is_empty() {
        return effects;
    }
    fn nested_option(t: &Ty) -> bool {
        match t {
            Ty::Option(x) => matches!(**x, Ty::Option(_)) || nested_option(x),
            Ty::List(x) => nested_option(x),
            // `map_get` gives an option of the value
            Ty::Map(k, v) => matches!(**v, Ty::Option(_)) || nested_option(k) || nested_option(v),
            Ty::Tuple(ts) => ts.iter().any(nested_option),
            _ => false,
        }
    }
    let mut tys: Vec<(String, Ty)> = Vec::new();
    for d in &c.types.decls {
        match &d.kind {
            TypeKind::Variant(cs) => {
                for ct in cs {
                    for t in ct.payload.tys() {
                        tys.push((format!("constructor `{}`", ct.name), t));
                    }
                }
            }
            TypeKind::Record(fs) => {
                for f in fs {
                    tys.push((format!("field `{}.{}`", d.name, f.name), f.ty.clone()));
                }
            }
            TypeKind::Pending => {}
        }
    }
    for n in &g.nonterms {
        tys.push((format!("`{}`", n.name), n.ty.clone()));
    }
    tys.into_iter()
        .filter(|(_, t)| nested_option(t))
        .map(|(w, t)| format!("{} has type `{}`; nested options are not supported by the Go backend", w, c.types.show(&t)))
        .collect()
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let names = Names::new(c, g);
    let mut e = Emitter { c, g, v, n: &names, tables: layout::parse_layout(c, g, v), lex: (!c.lexers.is_empty()).then(|| layout::lex_layout(c)), out: String::new(), tuples: BTreeSet::new() };
    e.emit_all();
    OutputFile { path: format!("{}.go", package_name(&c.name)), contents: e.out }
}

pub fn package_name(grammar: &str) -> String {
    let s: String = grammar.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    if s.is_empty() || s.chars().next().unwrap().is_ascii_digit() || KEYWORDS.contains(&s.as_str()) {
        format!("p{}", s)
    } else {
        s
    }
}

// ---------------- Names ----------------

struct Names {
    /// TypeId -> Go type name (declared name, without `*`)
    ty: Vec<String>,
    /// (TypeId, constructor) -> struct name (variants) or constant name (enums)
    ctor: HashMap<(TypeId, usize), String>,
    term: Vec<String>,
    syntax_error: TypeId,
    kinds: Vec<Kind>,
    /// Struct of the feature settings (`Features`); for each enumerated feature its type and constants
    features: String,
    feature_enum: Vec<(String, Vec<String>)>,
    /// Struct of the diagnostics' levels (`Levels`), when the spec declares diagnostics
    levels: String,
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

impl Names {
    fn new(c: &Checked, g: &Grammar) -> Names {
        // Nothing here starts with `ty`, as the runtime's names do
        let term: Vec<String> = terminal_idents(g, c).into_iter().map(|t| format!("Tok{}", t)).collect();
        let mut taken: HashSet<String> = RESERVED.iter().chain(KEYWORDS).map(|s| s.to_string()).chain(term.iter().cloned()).collect();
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
            ty.push(claim(camel_case(&d.name)));
        }
        let mut ctor = HashMap::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if let TypeKind::Variant(cs) = &d.kind {
                for (k, ct) in cs.iter().enumerate() {
                    ctor.insert((TypeId(i as u32), k), claim(ct.name.clone()));
                }
            }
        }
        let (mut features, mut feature_enum) = (String::new(), Vec::new());
        if !c.features.is_empty() {
            features = claim("Features".into());
            for f in &c.features {
                if f.is_bool() {
                    feature_enum.push((String::new(), vec![]));
                    continue;
                }
                let t = claim(camel_case(&f.name));
                let vs = f.values.iter().map(|v| claim(format!("{}{}", t, camel_case(v)))).collect();
                feature_enum.push((t, vs));
            }
        }
        let levels = if c.diagnostics.is_empty() { String::new() } else { claim("Levels".into()) };
        Names { ty, ctor, term, syntax_error: c.syntax_error_type, kinds, features, feature_enum, levels, public: crate::emit::names(c, g, &style::GoStyle::new(c, g)) }
    }

    fn kind(&self, id: TypeId) -> Kind {
        self.kinds[id.0 as usize]
    }

    /// Exported field name.
    fn field(name: &str) -> String {
        let f = camel_case(name);
        let f = if f.is_empty() || f.starts_with(|c: char| c.is_ascii_digit()) { format!("F{}", f) } else { f };
        if f == "L" || f == "Location" {
            format!("{}_", f)
        } else {
            f
        }
    }

    fn ctor_fields(c: &Checked, ty: TypeId, k: usize) -> Vec<String> {
        match &c.types.ctor(ty, k).payload {
            Payload::None => vec![],
            Payload::Tuple(ts) => (0..ts.len()).map(|i| format!("F{}", i)).collect(),
            Payload::Record(fs) => crate::emit::field_names(fs, true, |f, _, _| Self::field(f)),
        }
    }

    /// The location of a constructor: Err(user field) if it has `loc: loc`, Ok(auto field) otherwise.
    fn ctor_loc(c: &Checked, ty: TypeId, k: usize) -> Result<String, String> {
        if let Payload::Record(fs) = &c.types.ctor(ty, k).payload {
            if let Some(f) = fs.iter().find(|f| f.name == "loc" && f.ty == Ty::Loc) {
                return Err(Self::field(&f.name));
            }
        }
        Ok("L".into())
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        crate::emit::field_names(c.types.record_fields(ty).unwrap(), false, |f, _, _| Self::field(f))
    }

    /// Whether values of this type can be nil (options of them need no extra pointer).
    fn nilable(&self, t: &Ty) -> bool {
        match t {
            Ty::Named(id) => matches!(self.kind(*id), Kind::Variant | Kind::Record | Kind::SyntaxError),
            _ => false,
        }
    }

    fn go(&self, t: &Ty) -> String {
        match t {
            Ty::Int => "int64".into(),
            Ty::Float => "float64".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "string".into(),
            Ty::Loc => "Loc".into(),
            Ty::Unit => "struct{}".into(),
            Ty::Named(id) => match self.kind(*id) {
                Kind::Record | Kind::SyntaxError => format!("*{}", self.ty[id.0 as usize]),
                _ => self.ty[id.0 as usize].clone(),
            },
            Ty::List(x) => format!("[]{}", self.go(x)),
            Ty::Map(k, v) => format!("*Map[{}, {}]", self.go(k), self.go(v)),
            Ty::Option(x) => {
                if self.nilable(x) {
                    self.go(x)
                } else {
                    format!("*{}", self.go(x))
                }
            }
            Ty::Tuple(ts) => format!("Tuple{}[{}]", ts.len(), ts.iter().map(|t| self.go(t)).collect::<Vec<_>>().join(", ")),
            Ty::Var(_) | Ty::Error => "any".into(),
        }
    }
}

pub fn go_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(o, "\\x{:02x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn go_float(f: f64) -> String {
    if f.is_nan() {
        return "math.NaN()".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "math.Inf(1)".into() } else { "math.Inf(-1)".into() };
    }
    let s = format!("{:?}", f);
    if s.contains('.') || s.contains('e') {
        s
    } else {
        format!("{}.0", s)
    }
}

fn is_simple(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Collect the tuple arities used by a type.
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
    let mut sub = |x: &TExpr| expr_tuple_arities(x, out);
    match &e.kind {
        TExprKind::Ctor { args, .. } => args.iter().for_each(sub),
        TExprKind::Record { fields, .. } => fields.iter().for_each(sub),
        TExprKind::Field { expr, .. } => sub(expr),
        TExprKind::Tuple(es) | TExprKind::List(es) | TExprKind::Call(_, es) => es.iter().for_each(sub),
        TExprKind::Cons(a, b) | TExprKind::Append(a, b) | TExprKind::Binary(_, a, b) | TExprKind::Let(_, a, b) => {
            sub(a);
            sub(b);
        }
        TExprKind::Some(a) | TExprKind::Not(a) => sub(a),
        TExprKind::If(a, b, c) => {
            sub(a);
            sub(b);
            sub(c);
        }
        TExprKind::Match(s, arms) => {
            sub(s);
            for a in arms {
                if let Some(g) = &a.guard {
                    expr_tuple_arities(g, out);
                }
                expr_tuple_arities(&a.body, out);
            }
        }
        _ => {}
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
    tuples: BTreeSet<usize>,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// The number types of the tables, which the runtime uses
    fn table_types(&mut self) {
        let mut out = String::from("// Number types of the tables\ntype (\n");
        for (name, bits) in layout::number_types(&self.tables, self.lex.as_ref()) {
            if !name.starts_with("TyKernel") {
                let _ = writeln!(out, "\tty{} = uint{}", &name[2..], bits);
            }
        }
        let _ = writeln!(out, ")\n\nconst (\n\ttyActBits  = {}\n\ttyGotoBits = {}\n)\n", self.tables.act.bits, self.tables.goto.bits);
        self.out.push_str(&out);
    }

    /// `ty{name}{...}`: a slice of numbers
    fn nums(name: &str, t: &Nums) -> String {
        format!("[]ty{}{{{}}}", name, t.literals().join(", "))
    }

    fn emit_all(&mut self) {
        let c = self.c;
        // The first line in the form by which Go's tools know generated files
        let [_, rights, file] = crate::emit::header(&c.name);
        self.line(format!("// Code generated by polyacc from {}. DO NOT EDIT.\n//\n// {}\n// {}\n", c.name, rights, file));
        self.line(format!("// Package {} is the {} parser.", package_name(&c.name), c.name));
        self.line(format!("package {}", package_name(&c.name)));
        self.line("");
        self.line("import (");
        for imp in ["math", "sort", "strconv", "strings", "sync", "unicode/utf8"] {
            self.line(format!("\t{}", go_str(imp)));
        }
        self.line(")");
        self.line("");
        self.table_types();
        self.out.push_str(RUNTIME);
        self.line("");
        self.collect_tuples();
        self.token_kinds();
        self.tuple_types();
        self.types();
        self.externs();
        self.features();
        self.levels();
        self.actions_and_tables();
        self.lexer();
        self.sexp();
        self.api();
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
        self.line("// Token kinds (Token.Kind).");
        self.line("const (");
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = &self.g.terminals[i].name;
            self.line(format!("\t{} = {} // {}", name, i, disp));
        }
        self.line(")");
        self.line("");
    }

    fn tuple_types(&mut self) {
        for &n in &self.tuples.clone() {
            let params: Vec<String> = (0..n).map(|i| format!("A{}", i)).collect();
            self.line(format!("// Tuple{} is an immutable {}-tuple.", n, n));
            self.line(format!("type Tuple{}[{} any] struct {{", n, params.join(", ")));
            for (i, p) in params.iter().enumerate() {
                self.line(format!("\tF{} {}", i, p));
            }
            self.line("}");
            self.line("");
        }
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
                    self.line(format!("// {} is the enum `{}`.", name, d.name));
                    self.line(format!("type {} int", name));
                    self.line("");
                    self.line("const (");
                    for k in 0..cs.len() {
                        let cn = &self.n.ctor[&(id, k)];
                        if k == 0 {
                            self.line(format!("\t{} {} = iota", cn, name));
                        } else {
                            self.line(format!("\t{}", cn));
                        }
                    }
                    self.line(")");
                    self.line("");
                    self.line(format!("func (v {}) String() string {{", name));
                    self.line("\tswitch v {");
                    for (k, ct) in cs.iter().enumerate() {
                        self.line(format!("\tcase {}:", self.n.ctor[&(id, k)]));
                        self.line(format!("\t\treturn {}", go_str(&ct.name)));
                    }
                    self.line("\t}");
                    self.line(format!("\treturn \"{}(\" + strconv.Itoa(int(v)) + \")\"", name));
                    self.line("}");
                    self.line("");
                }
                TypeKind::Variant(cs) => {
                    self.line(format!("// {} is the variant type `{}`: one of {}.", name, d.name, {
                        let v: Vec<String> = (0..cs.len()).map(|k| format!("*{}", self.n.ctor[&(id, k)])).collect();
                        v.join(", ")
                    }));
                    self.line(format!("type {} interface {{", name));
                    self.line("\ttyTag() int");
                    // A method of its own, so that variant types differ in a type switch (ToSexp)
                    self.line(format!("\ttyIs{}()", name));
                    self.line("\t// Location is the source range the node was built from.");
                    self.line("\tLocation() Loc");
                    self.line(format!("\ttyAt(Loc) {}", name));
                    self.line("}");
                    self.line("");
                    for (k, ct) in cs.iter().enumerate() {
                        let cn = self.n.ctor[&(id, k)].clone();
                        self.line(format!("// {} is the constructor `{}` of `{}`.", cn, ct.name, d.name));
                        self.line(format!("type {} struct {{", cn));
                        let fields = Names::ctor_fields(c, id, k);
                        for (f, ty) in fields.iter().zip(ct.payload.tys()) {
                            self.line(format!("\t{} {}", f, self.n.go(&ty)));
                        }
                        let loc = Names::ctor_loc(c, id, k);
                        if let Ok(lf) = &loc {
                            self.line(format!("\t{} Loc // automatic location (not compared by ToSexp)", lf));
                        }
                        self.line("}");
                        self.line("");
                        self.line(format!("func (*{}) tyTag() int {{ return {} }}", cn, k));
                        self.line(format!("func (*{}) tyIs{}() {{}}", cn, name));
                        let lf = match &loc {
                            Ok(f) | Err(f) => f.clone(),
                        };
                        if loc.is_ok() {
                            // A node built by an extern may leave its automatic location zero
                            self.line(format!("func (n *{}) Location() Loc {{ return tyLocOr(n.{}) }}", cn, lf));
                        } else {
                            self.line(format!("func (n *{}) Location() Loc {{ return n.{} }}", cn, lf));
                        }
                        self.line(format!("func (n *{}) tyAt(l Loc) {} {{ m := *n; m.{} = l; return &m }}", cn, name, lf));
                        self.line("");
                    }
                }
                TypeKind::Record(fs) => {
                    self.line(format!("// {} is the record type `{}` (used as *{}).", name, d.name, name));
                    self.line(format!("type {} struct {{", name));
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        self.line(format!("\t{} {}", f, self.n.go(&fd.ty)));
                    }
                    self.line("}");
                    self.line("");
                }
                TypeKind::Pending => {}
            }
        }
    }

    fn externs(&mut self) {
        let c = self.c;
        if c.externs.is_empty() {
            self.line("// Externs is empty: the grammar declares no extern functions.");
            self.line("type Externs interface{}");
            self.line("");
            return;
        }
        self.line("// Externs are the extern functions declared in the grammar. Implementations may panic");
        self.line("// with *ActionError to report an error at the rule being reduced.");
        self.line("type Externs interface {");
        for (x, name) in c.externs.iter().zip(self.n.public.externs.clone()) {
            let ps: Vec<String> = x.params.iter().enumerate().map(|(i, t)| format!("a{} {}", i, self.n.go(t))).collect();
            self.line(format!("\t{}({}) {}", name, ps.join(", "), self.n.go(&x.ret)));
        }
        self.line("}");
        self.line("");
    }

    /// `Diagnostics`, the table of the spec's `diagnostic` declarations, `DiagnosticInfoOf`, which
    /// looks a value up in it, and `Levels`, the levels the parse functions report diagnostics at
    /// instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        let dn = self.n.ty[dt.0 as usize].clone();
        self.line("// Diagnostics are the spec's `diagnostic` declarations, in order (a diagnostic's index is");
        self.line("// that of its constructor).");
        self.line("var Diagnostics = []DiagnosticInfo{");
        for d in &c.diagnostics {
            self.line(format!("\t{{{}, {}}},", go_str(d.code.as_deref().unwrap_or("")), go_str(&d.kebab())));
        }
        self.line("}");
        self.line("");
        self.line("// DiagnosticInfoOf returns the declaration of a diagnostic: its code and name.");
        self.line(format!("func DiagnosticInfoOf(d {}) DiagnosticInfo {{ return Diagnostics[d.tyTag()] }}", dn));
        self.line("");
        let st = self.n.levels.clone();
        let fields = self.n.public.level_fields.clone();
        self.line(format!("// {} is the level each diagnostic is reported at. LevelDefault (the zero value) keeps the", st));
        self.line("// level the check function reports it at; LevelNone drops it.");
        self.line(format!("type {} struct {{", st));
        for f in &fields {
            self.line(format!("\t{} Level", f));
        }
        self.line("}");
        self.line("");
        self.line("// Get returns the level of the diagnostic with this index in Diagnostics.");
        self.line(format!("func (l *{}) Get(index int) Level {{", st));
        self.line("\tswitch index {");
        for (i, f) in fields.iter().enumerate() {
            self.line(format!("\tcase {}:", i));
            self.line(format!("\t\treturn l.{}", f));
        }
        self.line("\t}");
        self.line("\treturn LevelDefault");
        self.line("}");
        self.line("");
        self.line("// Set sets the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`);");
        self.line("// false if there is none.");
        self.line(format!("func (l *{}) Set(nameOrCode string, level Level) bool {{", st));
        self.line("\tswitch nameOrCode {");
        for (d, f) in c.diagnostics.iter().zip(&fields) {
            let mut pats = vec![go_str(&d.kebab())];
            pats.extend(d.code.iter().map(|x| go_str(x)));
            self.line(format!("\tcase {}:", pats.join(", ")));
            self.line(format!("\t\tl.{} = level", f));
        }
        self.line("\tdefault:");
        self.line("\t\treturn false");
        self.line("\t}");
        self.line("\treturn true");
        self.line("}");
        self.line("");
        self.line(format!("func tyLevelOf(l *{}) func(any) Level {{", st));
        self.line("\tif l == nil {");
        self.line("\t\treturn nil");
        self.line("\t}");
        self.line(format!("\treturn func(d any) Level {{ return l.Get(d.({}).tyTag()) }}", dn));
        self.line("}");
        self.line("");
    }

    /// `Features`, the settings of the spec's `feature` declarations, passed to the parse functions
    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        for (f, (t, vs)) in c.features.iter().zip(self.n.feature_enum.clone()) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("// {} is the value of feature `{}`. The values are ordered as declared.", t, f.name));
            self.line(format!("type {} int", t));
            self.line("");
            self.line("const (");
            for (i, v) in vs.iter().enumerate() {
                if i == 0 {
                    self.line(format!("\t{} {} = iota", v, t));
                } else {
                    self.line(format!("\t{}", v));
                }
            }
            self.line(")");
            self.line("");
        }
        let st = self.n.features.clone();
        self.line(format!("// {} selects the grammar the parser accepts: the spec's `feature` declarations.", st));
        self.line(format!("type {} struct {{", st));
        let public = self.n.public.feature.clone();
        for (f, x) in c.features.iter().zip(&public) {
            let ty = if f.is_bool() { "bool".to_string() } else { x.ty.clone() };
            self.line(format!("\t{} {}", x.field, ty));
        }
        self.line("}");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        self.line(format!("func tyConfig(f {}) int {{", st));
        self.line("\ti := 0");
        for ((f, x), s) in c.features.iter().zip(&public).zip(&strides) {
            if f.is_bool() {
                self.line(format!("\tif f.{} {{", x.field));
                self.line(format!("\t\ti += {}", s));
                self.line("\t}");
            } else {
                self.line(format!("\ti += int(f.{}) * {}", x.field, s));
            }
        }
        self.line("\treturn i");
        self.line("}");
        self.line("");
        self.line(format!("func tyTablesFor(f {}) *tyParseTables {{ return tyTablesAll[tyByConfig[tyConfig(f)]] }}", st));
        self.line("");
    }

    /// The spec's `fn` declarations (`tyFn_<name>`). They take the externs and the location of the
    /// rule being reduced (where their errors are reported) before their own parameters.
    fn funs(&mut self) {
        for fd in &self.c.funs {
            let mut f = FnGen::new(self.c, self.n);
            let mut params = Vec::new();
            for (p, t) in &fd.params {
                let v = f.fresh(p);
                params.push(format!(", {} {}", v, self.n.go(t)));
                f.params.push(v.clone());
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "loc_".into() };
            match &fd.looped {
                Some(l) => {
                    f.emit("for {");
                    f.indent += 1;
                    f.tail(&l.body, &cx);
                    f.indent -= 1;
                    f.emit("}");
                }
                None => {
                    let r = f.expr(&fd.body, &cx);
                    f.emit(format!("return {}", r));
                }
            }
            // A function that reports takes the collector of the reports
            let rp = if fd.reports { ", r_ *tyReporter" } else { "" };
            let _ = writeln!(self.out, "func tyFn_{}(x_ Externs, loc_ Loc{}{}) {} {{", fd.name, rp, params.concat(), self.n.go(&fd.ret));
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
        self.line("var tyProds = []tyProd{");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            self.line(format!("\t{{{}, {}, {}}}, // {}", pr.lhs, pr.rhs.len(), f, g.show_prod(p, None)));
        }
        self.line("}");
        self.line("");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { go_str("end of input") } else { go_str(&g.terminals[i].name) }).collect();
        self.line(format!("var tyTermNames = []string{{{}}}", names.join(", ")));
        self.line("");
        let prefer: Vec<String> = g.prods.iter().map(|p| p.prefer.to_string()).collect();
        self.line(format!("var tyPrefer = []bool{{{}}}", prefer.join(", ")));
        self.line("");
        let ntn: Vec<String> = crate::backend::nonterm_names(self.c, g).iter().map(|x| go_str(x)).collect();
        self.line(format!("var tyNtNames = []string{{{}}}", ntn.join(", ")));
        self.line("");
        let lhs: Vec<String> = g.prods.iter().map(|pr| go_str(&g.nonterms[pr.lhs].name)).collect();
        self.line(format!("var tyProdLhs = []string{{{}}}", lhs.join(", ")));
        self.line("");
        self.line("var tyProdRhs = [][]string{");
        for pr in &g.prods {
            let rhs: Vec<String> = pr.rhs.iter().map(|&x| go_str(g.sym_name(x))).collect();
            self.line(format!("\t{{{}}},", rhs.join(", ")));
        }
        self.line("}");
        self.line("");
        let t = &self.tables;
        let mut out = String::new();
        let _ = writeln!(out, "var tyActCells = []tyActCell{{{}}}\n", t.act.literals().join(", "));
        let _ = writeln!(out, "var tyGotoCells = []tyGotoCell{{{}}}\n", t.goto.literals().join(", "));
        out.push_str("var tyKernels = [][][2]int{\n");
        for k in t.kernels() {
            let items: Vec<String> = k.iter().map(|(p, d)| format!("{{{}, {}}}", p, d)).collect();
            let _ = writeln!(out, "\t{{{}}},", items.join(", "));
        }
        out.push_str("}\n\nvar tyErrors = []tyErrInfo{\n");
        for e in &t.errors {
            let _ = writeln!(out, "\t{{{}, {}, {}}},", e.expects, go_str(&e.ctx), e.bracket);
        }
        let names: Vec<String> = t.cat_names.iter().map(|x| go_str(x)).collect();
        let _ = writeln!(out, "}}\n\nvar tyCats = {}\n\nvar tyCatNames = []string{{{}}}", Self::nums("Cat", &t.cats), names.join(", "));
        self.line(out);
        let multi = !self.c.features.is_empty();
        for (i, (_, t)) in self.v.tables.iter().enumerate() {
            let name = if multi { format!("tyTables{}", i) } else { "tyTables".to_string() };
            self.parse_tables(i, &name, t);
        }
        if multi {
            let all: Vec<String> = (0..self.v.tables.len()).map(|i| format!("tyTables{}", i)).collect();
            self.line(format!("var tyTablesAll = []*tyParseTables{{{}}}", all.join(", ")));
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("var tyByConfig = []int{{{}}}", by.join(", ")));
            self.line("");
        }
    }

    /// The table of one configuration
    fn parse_tables(&mut self, i: usize, name: &str, t: &Tables) {
        self.line(format!("var {} = &tyParseTables{{", name));
        let st = &self.tables.configs[i];
        let fields = [
            ("actCells", "tyActCells".to_string()),
            ("gotoCells", "tyGotoCells".into()),
            ("actBase", Self::nums("ActBase", &st.act_base)),
            ("actDefault", Self::nums("ActDefault", &st.act_default)),
            ("reducing", st.reducing.to_string()),
            ("gotoBase", Self::nums("GotoBase", &st.goto_base)),
            ("prods", "tyProds".into()),
            ("termNames", "tyTermNames".into()),
            ("stateKernel", Self::nums("StateKernel", &st.kernel)),
            ("kernels", "tyKernels".into()),
            ("prodLhs", "tyProdLhs".into()),
            ("prodRhs", "tyProdRhs".into()),
            ("stateError", Self::nums("StateError", &st.error)),
            ("errors", "tyErrors".into()),
            ("cats", "tyCats".into()),
            ("catNames", "tyCatNames".into()),
        ];
        for (field, value) in fields {
            self.line(format!("\t{}: {},", field, value));
        }
        let extra: Vec<String> = crate::backend::glr_extra(self.c, t)
            .iter()
            .map(|((s, k), codes)| {
                let cs: Vec<String> = codes.iter().map(|c| c.to_string()).collect();
                format!("{{{}, {}}}: {{{}}}", s, k, cs.join(", "))
            })
            .collect();
        self.line(format!("\textra: map[[2]int][]int{{{}}},", extra.join(", ")));
        self.line("\tprefer: tyPrefer,");
        self.line("\tntNames: tyNtNames,");
        let (terms, nts) = crate::backend::repair_tables(self.c, self.g);
        if !terms.is_empty() {
            let terms: Vec<String> = terms.iter().map(|x| x.to_string()).collect();
            self.line(format!("\trepairTerms: []int{{{}}},", terms.join(", ")));
            let nts: Vec<String> = nts.iter().map(|(n, p)| format!("{{{}, {}}}", n, p)).collect();
            self.line(format!("\trepairNts: [][2]int{{{}}},", nts.join(", ")));
        }
        self.line("}");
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
            ProdAction::Accept | ProdAction::OptNone | ProdAction::BuilderNil => "tyMNone".into(),
            ProdAction::Identity => "tyMFirst".into(),
            ProdAction::OptSome => {
                let x = elem(lhs_ty);
                if self.n.nilable(&x) {
                    "tyMFirst".into()
                } else {
                    format!("tyMSome[{}]", self.n.go(&x))
                }
            }
            ProdAction::ListEmpty => format!("tyMEmpty[{}]", self.n.go(&elem(lhs_ty))),
            ProdAction::ListFreeze => format!("tyMFreeze[{}]", self.n.go(&elem(lhs_ty))),
            ProdAction::BuilderSingle => "tyMSingle".into(),
            ProdAction::BuilderCons { list, elem } => format!("tyMCons({}, {})", list, elem),
            ProdAction::User(ua) => {
                let name = format!("tyA{}", p);
                let mut f = FnGen::new(self.c, self.n);
                let mut r = f.user_action(ua, "loc_".into());
                // An untyped constant would become an `int` in the result, an `any`
                if *lhs_ty == Ty::Int && r.trim_matches(['(', ')']).parse::<i64>().is_ok() {
                    r = format!("int64({})", r);
                }
                let _ = writeln!(self.out, "// {}", self.g.show_prod(p, None));
                let _ = writeln!(self.out, "func {}(v_ []any, l_ []Loc, loc_ Loc, x_ Externs) any {{", name);
                for l in &f.lines {
                    self.out.push_str(l);
                    self.out.push('\n');
                }
                let _ = writeln!(self.out, "\treturn {}", r);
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
        let l = self.lex.as_ref().unwrap();
        let tables = [("tyLexClasses", Self::nums("LexClass", &l.class)), ("tyLexTransitions", Self::nums("LexTrans", &l.trans)), ("tyLexAccepts", Self::nums("LexAccept", &l.accept))];
        for (name, t) in tables {
            self.line(format!("var {} = {}", name, t));
            self.line("");
        }
        self.converters();
        if !c.tokens_vary {
            self.lexer_tables("tyLexer", 0);
            return;
        }
        // One start state per distinct set of tokens, chosen by the features like the parse tables
        for i in 0..c.lexers.len() {
            self.lexer_tables(&format!("tyLexer{}", i), i);
        }
        let all: Vec<String> = (0..c.lexers.len()).map(|i| format!("tyLexer{}", i)).collect();
        self.line(format!("var tyLexersAll = []*tyLexTables{{{}}}", all.join(", ")));
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.line(format!("var tyLexByConfig = []int{{{}}}", by.join(", ")));
        self.line("");
        self.line(format!("func tyLexerFor(f {}) *tyLexTables {{ return tyLexersAll[tyLexByConfig[tyConfig(f)]] }}", self.n.features));
        self.line("");
    }

    /// Lexer `i`
    fn lexer_tables(&mut self, name: &str, i: usize) {
        let l = self.lex.as_ref().unwrap();
        self.line(format!("var {} = &tyLexTables{{tyLexClasses, {}, tyLexTransitions, tyLexAccepts, {}, tyConverters}}", name, l.num_classes, l.starts[i]));
        self.line("");
    }

    /// The conversions of tokens' texts to their values
    fn converters(&mut self) {
        self.line("var tyConverters = map[int]tyConverter{");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let body = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "return s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "return tyIntOfString(s, l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "return tyFloatOfString(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(_)) => unreachable!("rejected"),
                Some(Convert::Extern(i)) => format!("return x.{}(s)", self.n.public.externs[i]),
            };
            self.line(format!("\t{}: func(s string, l Loc, x Externs) any {{ {} }}, // {}", k + FIRST_TOKEN, body, tok.display()));
        }
        self.line("}");
        self.line("");
    }

    // ---------------- S-expressions ----------------

    /// Go expression computing the S-expression of `acc` (of type `t`). `depth` keeps closure parameters distinct.
    fn sx(&self, t: &Ty, acc: &str, depth: usize) -> String {
        match t {
            Ty::Int => format!("tyStringOfInt({})", acc),
            Ty::Float => format!("tySexpFloat({})", acc),
            Ty::Bool => format!("tySexpBool({})", acc),
            Ty::String => format!("tySexpStr({})", acc),
            Ty::Unit => "\"()\"".into(),
            Ty::Loc => format!("tySexpLoc({})", acc),
            Ty::Named(id) if *id == self.n.syntax_error => format!("tySexpSyntaxError({})", acc),
            Ty::Named(id) => format!("tySexpT{}({})", id.0, acc),
            Ty::List(x) => {
                let p = format!("e{}", depth);
                format!("tySexpList({}, func({} {}) string {{ return {} }})", acc, p, self.n.go(x), self.sx(x, &p, depth + 1))
            }
            Ty::Option(x) => {
                if self.n.nilable(x) {
                    format!(
                        "func() string {{ if {} == nil {{ return \"None\" }}; return \"(Some \" + {} + \")\" }}()",
                        acc,
                        self.sx(x, acc, depth + 1)
                    )
                } else {
                    let p = format!("e{}", depth);
                    format!("tySexpOptPtr({}, func({} {}) string {{ return {} }})", acc, p, self.n.go(x), self.sx(x, &p, depth + 1))
                }
            }
            Ty::Map(k, v) => {
                let (pk, pv) = (format!("k{}", depth), format!("e{}", depth));
                let (gk, gv) = (self.n.go(k), self.n.go(v));
                let less = if **k == Ty::Bool { "tyLessBool".to_string() } else { format!("func(a, b {}) bool {{ return a < b }}", gk) };
                format!(
                    "tySexpMap({}, {}, func({} {}) string {{ return {} }}, func({} {}) string {{ return {} }})",
                    acc,
                    less,
                    pk,
                    gk,
                    self.sx(k, &pk, depth + 1),
                    pv,
                    gv,
                    self.sx(v, &pv, depth + 1)
                )
            }
            Ty::Tuple(ts) => {
                let parts: Vec<String> =
                    ts.iter().enumerate().map(|(i, t)| self.sx(t, &format!("{}.F{}", acc, i), depth + 1)).collect();
                format!("\"#(\" + {} + \")\"", parts.join(" + \" \" + "))
            }
            Ty::Var(_) | Ty::Error => "\"?\"".into(),
        }
    }

    fn sexp(&mut self) {
        let c = self.c;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type {
                continue;
            }
            let ty = Ty::Named(id);
            match &d.kind {
                TypeKind::Variant(cs) if d.is_enum() => {
                    self.line(format!("func tySexpT{}(v {}) string {{ return v.String() }}", i, self.n.go(&ty)));
                    let _ = cs;
                }
                TypeKind::Variant(cs) => {
                    self.line(format!("func tySexpT{}(v {}) string {{", i, self.n.go(&ty)));
                    self.line("\tswitch n := v.(type) {");
                    for (k, ct) in cs.iter().enumerate() {
                        self.line(format!("\tcase *{}:", self.n.ctor[&(id, k)]));
                        let fields = Names::ctor_fields(c, id, k);
                        let mut parts = vec![go_str(&ct.name)];
                        for (j, (f, fty)) in fields.iter().zip(ct.payload.tys()).enumerate() {
                            let s = self.sx(&fty, &format!("n.{}", f), 0);
                            match &ct.payload {
                                Payload::Record(fs) => parts.push(format!("{} + {}", go_str(&format!(":{} ", fs[j].name)), s)),
                                _ => parts.push(s),
                            }
                        }
                        self.line("\t\t_ = n");
                        self.line(format!("\t\treturn tySexpNode({})", parts.join(", ")));
                    }
                    self.line("\t}");
                    self.line("\tpanic(\"unreachable\")");
                    self.line("}");
                }
                TypeKind::Record(fs) => {
                    self.line(format!("func tySexpT{}(n {}) string {{", i, self.n.go(&ty)));
                    let mut parts = vec![go_str(&d.name)];
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        parts.push(format!("{} + {}", go_str(&format!(":{} ", fd.name)), self.sx(&fd.ty, &format!("n.{}", f), 0)));
                    }
                    self.line(format!("\treturn tySexpRecord({})", parts.join(", ")));
                    self.line("}");
                }
                TypeKind::Pending => continue,
            }
            self.line("");
        }
        // ToSexp: dispatch on the dynamic type
        let mut cases: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut add = |gt: String, body: String, cases: &mut Vec<(String, String)>| {
            if seen.insert(gt.clone()) {
                cases.push((gt, body));
            }
        };
        let mut tys: Vec<Ty> = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if !matches!(d.kind, TypeKind::Pending) {
                tys.push(Ty::Named(TypeId(i as u32)));
            }
        }
        for &s in &c.starts {
            tys.push(c.rules[s].ty.clone());
        }
        tys.extend([Ty::Int, Ty::Float, Ty::Bool, Ty::String, Ty::Loc, Ty::Unit]);
        for t in &tys {
            match t {
                // A top-level option is shown as its value (as in the Python backend)
                Ty::Option(x) if !self.n.nilable(x) => {
                    add(self.n.go(t), format!("if x == nil {{ return \"None\" }}; return {}", self.sx(x, "(*x)", 0)), &mut cases)
                }
                Ty::Option(x) => add(self.n.go(x), format!("return {}", self.sx(x, "x", 0)), &mut cases),
                _ => add(self.n.go(t), format!("return {}", self.sx(t, "x", 0)), &mut cases),
            }
        }
        self.line("// ToSexp converts a value to a canonical S-expression (automatic location fields are omitted).");
        self.line("// A top-level option is shown as its value; nil is None.");
        self.line("func ToSexp(v any) string {");
        self.line("\tswitch x := v.(type) {");
        self.line("\tcase nil:");
        self.line("\t\treturn \"None\"");
        for (gt, body) in cases {
            self.line(format!("\tcase {}:", gt));
            self.line(format!("\t\t{}", body));
        }
        self.line("\t}");
        self.line("\tpanic(\"ToSexp: unsupported value\")");
        self.line("}");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let ext_arg = if has_ext { "x" } else { "nil" };
        let lex = if c.tokens_vary { "tyLexerFor(features)" } else { "tyLexer" };
        if !c.lexers.is_empty() {
            let mut params = if has_ext { ", x Externs".to_string() } else { String::new() };
            if c.tokens_vary {
                params.push_str(&format!(", features {}", self.n.features));
            }
            self.line("// Tokenize splits the input into tokens. The last token is EOF; lexical errors become ERROR tokens.");
            self.line(format!("func Tokenize(text string{}) []Token {{ return tyLex({}, text, {}) }}", params, lex, ext_arg));
            self.line("");
        }
        let multi = !c.features.is_empty();
        let mut ext_param = if has_ext { ", x Externs".to_string() } else { String::new() };
        let mut ext_pass = if has_ext { ", x".to_string() } else { String::new() };
        let tables = if multi { "tyTablesFor(features)" } else { "tyTables" };
        if multi {
            ext_param.push_str(&format!(", features {}", self.n.features));
            ext_pass.push_str(", features");
        }
        // The levels of the diagnostics, after the features (the checkpoint API runs no checks)
        let start_param = ext_param.clone();
        let level_of = if self.n.levels.is_empty() {
            "nil"
        } else {
            ext_param.push_str(&format!(", levels *{}", self.n.levels));
            ext_pass.push_str(", levels");
            "tyLevelOf(levels)"
        };
        // The limit of a GLR parser, which may be left out
        let mut limit = "";
        if c.glr {
            ext_param.push_str(", glrLimit ...int");
            ext_pass.push_str(", glrLimit...");
            limit = "tyGlrLimitOf(glrLimit), ";
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.n.go(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.n.public.starts[k].base;
            if !c.lexers.is_empty() {
                self.line(format!("// Parse{} parses the whole input as `{}`. It stops at the first error (a *SyntaxError).", base, r.name));
                self.line(format!("func Parse{}(text string{}) ({}, error) {{", base, ext_param, ret));
                self.line(format!("\treturn Parse{}Tokens(tyLex({}, text, {}){})", base, lex, ext_arg, ext_pass));
                self.line("}");
                self.line("");
                self.line(format!("// TryParse{} parses the whole input as `{}` with error recovery.", base, r.name));
                self.line(format!("func TryParse{}(text string{}) ParseResult[{}] {{", base, ext_param, ret));
                self.line(format!(
                    "\treturn TryParse{}Tokens(tyLex({}, text, {}){})",
                    base,
                    lex,
                    ext_arg,
                    ext_pass
                ));
                self.line("}");
                self.line("");
            }
            self.line(format!("// Parse{}Tokens parses a token sequence produced by an external lexer. It must end with EOF (kind 0).", base));
            self.line(format!("func Parse{}Tokens(tokens []Token{}) ({}, error) {{", base, ext_param, ret));
            self.line(format!("\tv, err := {}({}, {}, tokens, {}{})", if c.glr { "tyGlrRun" } else { "tyRun" }, tables, state, limit, ext_arg));
            self.line("\tif err != nil {");
            self.line(format!("\t\tvar z {}", ret));
            self.line("\t\treturn z, err");
            self.line("\t}");
            // `#[check(f)]`: its reports
            let run_check = |f: usize, v: &str| format!("tyRunCheck({}, func(r_ *tyReporter) {{ tyFn_{}({}, NoLoc, r_, {}) }})", level_of, c.funs[f].name, ext_arg, v);
            if let Some(f) = r.check {
                // The first error-level report fails the parse
                self.line(format!("\tif err := tyFirstError({}); err != nil {{", run_check(f, &format!("tyAs[{}](v)", ret))));
                self.line(format!("\t\tvar z {}", ret));
                self.line("\t\treturn z, err");
                self.line("\t}");
            }
            self.line(format!("\treturn tyAs[{}](v), nil", ret));
            self.line("}");
            self.line("");
            self.line(format!("// TryParse{}Tokens parses a token sequence with error recovery. ERROR tokens are reported as errors.", base));
            self.line(format!("func TryParse{}Tokens(tokens []Token{}) ParseResult[{}] {{", base, ext_param, ret));
            self.line(format!("\tv, errs, ok := {}({}, {}, tokens, {}{})", if c.glr { "tyGlrRunRecover" } else { "tyRunRecover" }, tables, state, limit, ext_arg));
            self.line("\tvar reports []Report");
            if let Some(f) = r.check {
                self.line("\tif ok {");
                self.line(format!("\t\treports = {}", run_check(f, &format!("tyAs[{}](v)", ret))));
                self.line("\t}");
            }
            self.line(format!("\treturn ParseResult[{}]{{tyAs[{}](v), errs, ok, reports}}", ret, ret));
            self.line("}");
            self.line("");
            // `Check<Rule>`: the check function on a value of the rule
            if let Some(f) = r.check {
                let xp = if has_ext { "x Externs, " } else { "" };
                let lp = if self.n.levels.is_empty() { String::new() } else { format!(", levels *{}", self.n.levels) };
                self.line(format!("// Check{} returns what `#[check]` reports on a value of `{}`, in the order it reports it.", base, r.name));
                self.line("// An error raised in the check function (`fail`) is the last report, an error.");
                self.line(format!("func Check{}({}value {}{}) []Report {{", base, xp, ret, lp));
                self.line(format!("\treturn {}", run_check(f, "value")));
                self.line("}");
                self.line("");
            }
            if !c.glr {
                self.line(format!("// Start{} is the entry point of the checkpoint API.", base));
                self.line(format!("func Start{}({}) *InputNeeded {{ return tyStart({}, {}, {}) }}", base, start_param.trim_start_matches(", "), tables, state, ext_arg));
                self.line("");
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
        used.extend(n.ty.iter().cloned());
        used.extend(n.ctor.values().cloned());
        FnGen { c, n, lines: vec![], indent: 1, used, scope: vec![], params: vec![] }
    }

    fn emit(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("{}{}", "\t".repeat(self.indent), s.as_ref()));
    }

    fn fresh(&mut self, base: &str) -> String {
        let mut base = base.to_string();
        if base.starts_with("ty") || base.starts_with("Tok") || base.starts_with("Tuple") {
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

    /// Declare a variable and mark it used.
    fn declare(&mut self, base: &str, ty: &Ty, value: &str) -> String {
        let v = self.fresh(base);
        let gt = self.n.go(ty);
        self.emit(format!("var {} {} = {}", v, gt, value));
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

    fn user_action(&mut self, ua: &UserAction, loc: String) -> String {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        let mut slot_locs = Vec::new();
        for (i, src) in ua.slots.iter().enumerate() {
            let item = &alt.items[i];
            match src {
                SlotSrc::Rhs(j) => {
                    let get = format!("tyAs[{}](v_[{}])", self.n.go(&item.ty), j);
                    match &item.binder {
                        Some(b) => {
                            let v = self.declare(b, &item.ty, &get);
                            self.emit(format!("_ = {}", v));
                            slots.push(v);
                        }
                        None => slots.push(get),
                    }
                    slot_locs.push(format!("l_[{}]", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("loc");
                    self.emit(format!("var {} Loc = tyRangeLoc(l_, {}, {}, loc_)", lv, inner.range.0, inner.range.1));
                    self.emit(format!("_ = {}", lv));
                    let r = self.user_action(inner, lv.clone());
                    let v = self.declare(item.binder.as_deref().unwrap_or("inl"), &item.ty, &r);
                    self.emit(format!("_ = {}", v));
                    slots.push(v);
                    slot_locs.push(lv);
                }
            }
        }
        let cx = Ctx { slots, slot_locs, loc };
        self.expr(&alt.action, &cx)
    }

    fn expr(&mut self, e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(n)) => self.lookup(n),
            TExprKind::Int(n) => {
                if *n < 0 {
                    format!("({})", n)
                } else {
                    n.to_string()
                }
            }
            TExprKind::Float(f) => go_float(*f),
            TExprKind::Str(s) => go_str(s),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "struct{}{}".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                if c.types.get(*ty).is_enum() {
                    return self.n.ctor[&(*ty, *ctor)].clone();
                }
                let fields = Names::ctor_fields(c, *ty, *ctor);
                let mut parts: Vec<String> = Vec::new();
                for (a, f) in args.iter().zip(&fields) {
                    let v = self.expr(a, cx);
                    parts.push(format!("{}: {}", f, v));
                }
                if let Ok(lf) = Names::ctor_loc(c, *ty, *ctor) {
                    parts.push(format!("{}: {}", lf, cx.loc));
                }
                format!("&{}{{{}}}", self.n.ctor[&(*ty, *ctor)], parts.join(", "))
            }
            TExprKind::Record { ty, fields } => {
                let names = Names::record_fields(c, *ty);
                let mut parts = Vec::new();
                for (f, n) in fields.iter().zip(&names) {
                    let v = self.expr(f, cx);
                    parts.push(format!("{}: {}", n, v));
                }
                format!("&{}{{{}}}", self.n.ty[ty.0 as usize], parts.join(", "))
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
                format!("{}{{{}}}", self.n.go(&e.ty), parts.join(", "))
            }
            TExprKind::List(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("{}{{{}}}", self.n.go(&e.ty), parts.join(", "))
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("tyCons[{}]({}, {})", self.n.go(et), hv, tv)
            }
            TExprKind::Append(a, b) => {
                let av = self.expr(a, cx);
                let bv = self.expr(b, cx);
                let Ty::List(et) = &e.ty else { unreachable!() };
                format!("tyAppend[{}]({}, {})", self.n.go(et), av, bv)
            }
            TExprKind::None => "nil".into(),
            TExprKind::Some(x) => {
                let v = self.expr(x, cx);
                if self.n.nilable(&x.ty) {
                    v
                } else {
                    format!("tyPtr[{}]({})", self.n.go(&x.ty), v)
                }
            }
            TExprKind::Call(Callee::Report(l), args) => {
                // The message and the location are evaluated only if the report is kept. An option
                // of a diagnostic is the interface value itself (nil: none)
                let d = if self.c.diagnostic_type.is_some() {
                    let v = self.expr(&args[0], cx);
                    self.declare("d", &args[0].ty, &v)
                } else {
                    "nil".to_string()
                };
                let lv = self.fresh("l");
                self.emit(format!("{} := r_.level(Level{}, {})", lv, camel_case(l.name()), d));
                self.emit(format!("if {} != LevelNone {{", lv));
                let (body, _) = self.block(|s| {
                    let m = s.expr(&args[1], cx);
                    let at = s.expr(&args[2], cx);
                    s.emit(format!("r_.add({}, {}, {}, {})", lv, d, m, at));
                    String::new()
                });
                self.lines.extend(body);
                self.emit("}");
                "struct{}{}".into()
            }
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                let call = match callee {
                    Callee::Builtin(Builtin::IntOfString) => format!("tyIntOfString({}, {})", a[0], cx.loc),
                    Callee::Builtin(Builtin::FloatOfString) => format!("tyFloatOfString({}, {})", a[0], cx.loc),
                    Callee::Builtin(Builtin::StringOfInt) => format!("tyStringOfInt({})", a[0]),
                    Callee::Builtin(Builtin::MapEmpty) => {
                        let Ty::Map(k, v) = &e.ty else { unreachable!() };
                        format!("tyMapEmpty[{}, {}]()", self.n.go(k), self.n.go(v))
                    }
                    Callee::Builtin(Builtin::MapGet) => {
                        let Ty::Option(v) = &e.ty else { unreachable!() };
                        format!("{}({}, {})", if self.n.nilable(v) { "tyMapGetN" } else { "tyMapGetP" }, a[0], a[1])
                    }
                    Callee::Builtin(Builtin::MapSet) => format!("{}.Set({}, {})", a[0], a[1], a[2]),
                    Callee::Builtin(Builtin::MapRemove) => format!("{}.Remove({})", a[0], a[1]),
                    Callee::Builtin(Builtin::StringConcat) => format!("tyConcat({})", a[0]),
                    Callee::Builtin(Builtin::ListRev) => {
                        let Ty::List(et) = &e.ty else { unreachable!() };
                        format!("tyRev[{}]({})", self.n.go(et), a[0])
                    }
                    Callee::Builtin(Builtin::ListLength) => format!("int64(len({}))", a[0]),
                    Callee::Builtin(Builtin::Trace) => a[0].clone(),
                    Callee::Builtin(Builtin::LocOf) => format!("({}).Location()", a[0]),
                    Callee::Builtin(Builtin::SameStart) => format!("(({}).Start == ({}).Start)", a[0], a[1]),
                    Callee::Builtin(Builtin::Chars) => format!("tyChars({})", a[0]),
                    Callee::Builtin(Builtin::CharCode) => format!("tyCharCode({})", a[0]),
                    Callee::Builtin(Builtin::CharOf) => format!("tyCharOf({})", a[0]),
                    Callee::Extern(i) => format!("x_.{}({})", self.n.public.externs[*i], a.join(", ")),
                    Callee::Fun(i) => format!(
                        "tyFn_{}(x_, {}{}{})",
                        c.funs[*i].name,
                        cx.loc,
                        if c.funs[*i].reports { ", r_" } else { "" },
                        a.iter().map(|x| format!(", {}", x)).collect::<String>()
                    ),
                    Callee::Builtin(Builtin::At) => format!("({}).tyAt({})", a[1], a[0]),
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
                let gt = self.n.go(&e.ty);
                let (tb, tv) = self.block(|s| s.expr(t, cx));
                let (fb, fv) = self.block(|s| s.expr(f, cx));
                self.emit(format!("var {} {}", r, gt));
                self.emit(format!("if {} {{", cv));
                self.lines.extend(tb);
                self.indent += 1;
                self.emit(format!("{} = {}", r, tv));
                self.indent -= 1;
                self.emit("} else {");
                self.lines.extend(fb);
                self.indent += 1;
                self.emit(format!("{} = {}", r, fv));
                self.indent -= 1;
                self.emit("}");
                r
            }
            TExprKind::Match(scrut, arms) => {
                let sv = self.expr(scrut, cx);
                let sv = self.declare("s", &scrut.ty, &sv);
                self.emit(format!("_ = {}", sv));
                let r = self.fresh("r");
                let gt = self.n.go(&e.ty);
                self.emit(format!("var {} {}", r, gt));
                self.arms(&sv, &scrut.ty, &assign_arms(arms, &r), cx);
                r
            }
            TExprKind::Binary(op, a, b) => {
                let av = self.expr(a, cx);
                match op {
                    BinOp::Eq | BinOp::Ne => {
                        let bv = self.expr(b, cx);
                        format!("({} {} {})", av, if *op == BinOp::Eq { "==" } else { "!=" }, bv)
                    }
                    // int64 arithmetic wraps in Go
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
                    // Through functions, so that Go does not evaluate constant operands at compile
                    // time (where overflow is an error instead of wrapping)
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let bv = self.expr(b, cx);
                        let f = match op {
                            BinOp::Add => "tyIntAdd",
                            BinOp::Sub => "tyIntSub",
                            _ => "tyIntMul",
                        };
                        format!("{}({}, {})", f, av, bv)
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let bv = self.expr(b, cx);
                        format!("({} {} {})", av, op.spelling(), bv)
                    }
                    BinOp::And | BinOp::Or => {
                        let (bb, bv) = self.block(|s| s.expr(b, cx));
                        let goop = if *op == BinOp::And { "&&" } else { "||" };
                        if bb.is_empty() {
                            return format!("({} {} {})", av, goop, bv);
                        }
                        // The right operand needs statements: express short-circuiting with if
                        let r = self.declare("r", &Ty::Bool, &av);
                        self.emit(format!("if {}{} {{", if *op == BinOp::And { "" } else { "!" }, r));
                        self.lines.extend(bb);
                        self.indent += 1;
                        self.emit(format!("{} = {}", r, bv));
                        self.indent -= 1;
                        self.emit("}");
                        r
                    }
                }
            }
            TExprKind::Unary(op, a) => {
                let v = self.expr(a, cx);
                if *op == UnOp::Neg { format!("tyIntSub(0, {})", v) } else { format!("(^{})", v) }
            }
            TExprKind::Not(a) => {
                let v = self.expr(a, cx);
                format!("(!{})", v)
            }
            TExprKind::Fail(msg, at) => {
                // Hoisted like a call, so errors are raised in the same order as in other languages
                let m = self.expr(msg, cx);
                let at = self.expr(at, cx);
                let call = format!("tyFail[{}]({}, {})", self.n.go(&e.ty), m, at);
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
        if matches!(p, TPat::Wild) {
            // `e1; e2` (or `let _ = e1 in e2`): e1's value is not used
            self.emit(format!("_ = {}", v));
        }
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
                self.emit(format!("return {}", r));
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
                    self.emit(format!("{} = {}", p, v));
                }
                self.emit("continue");
            }
            Tail::Let(p, e1, e2) => {
                let depth = self.scope.len();
                self.bind_let(p, e1, cx);
                self.tail(e2, cx);
                self.scope.truncate(depth);
            }
            Tail::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                self.emit(format!("if {} {{", cv));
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
                self.emit(format!("_ = {}", sv));
                self.arms(&sv, &scrut.ty, &tail_arms(arms), cx);
            }
        }
    }

    fn body(&mut self, b: Body, cx: &Ctx) {
        match b {
            Body::Assign(r, e) => {
                let v = self.expr(e, cx);
                self.emit(format!("{} = {}", r, v));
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
                self.emit(format!("if {} {{", conds.join(" && ")));
            } else {
                self.emit(format!("}} else if {} {{", conds.join(" && ")));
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
            self.emit("\tpanic(\"unreachable\")");
        }
        if !first {
            self.emit("}");
        }
    }

    /// A `match` with guards: the arms are tried in a loop that the arm taken leaves with `break`
    /// (an arm whose guard is false falls through to the next one). In tail position, the arm taken
    /// leaves the function or starts it again, and a block is enough.
    fn guarded_match(&mut self, sv: &str, sty: &Ty, arms: &[Arm], cx: &Ctx) {
        let label = arms.iter().any(|a| !a.body.is_tail()).then(|| self.fresh("m"));
        match &label {
            Some(l) => {
                self.emit(format!("{}:", l));
                self.emit("for {");
            }
            None => self.emit("{"),
        }
        self.indent += 1;
        let mut closed = false;
        for arm in arms {
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.pat(arm.pat, sv, sty, &mut conds, &mut binds);
            let depth = self.scope.len();
            self.emit(if conds.is_empty() { "{".to_string() } else { format!("if {} {{", conds.join(" && ")) });
            self.indent += 1;
            self.bind(binds);
            if let Some(g) = arm.guard {
                let gv = self.expr(g, cx);
                self.emit(format!("if {} {{", gv));
                self.indent += 1;
            }
            self.body(arm.body, cx);
            if let Some(l) = &label {
                self.emit(format!("break {}", l));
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
            self.emit("panic(\"unreachable\")");
        }
        self.indent -= 1;
        self.emit("}");
    }

    fn bind(&mut self, binds: Vec<(String, String, Ty)>) {
        for (user, acc, ty) in binds {
            let v = self.declare(&user, &ty, &acc);
            self.emit(format!("_ = {}", v));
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
            TPat::Int(n) => conds.push(format!("{} == {}", acc, if *n < 0 { format!("({})", n) } else { n.to_string() })),
            TPat::Str(s) => conds.push(format!("{} == {}", acc, go_str(s))),
            TPat::Bool(b) => conds.push(if *b { acc.to_string() } else { format!("!{}", acc) }),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    self.pat(p, &format!("{}.F{}", acc, i), t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                if c.types.get(*tid).is_enum() {
                    conds.push(format!("{} == {}", acc, self.n.ctor[&(*tid, *ctor)]));
                    return;
                }
                let cls = self.n.ctor[&(*tid, *ctor)].clone();
                conds.push(format!("{}.tyTag() == {}", acc, ctor));
                let fields = Names::ctor_fields(c, *tid, *ctor);
                let tys = c.types.ctor(*tid, *ctor).payload.tys();
                for ((p, f), t) in args.iter().zip(&fields).zip(&tys) {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    self.pat(p, &format!("{}.(*{}).{}", acc, cls, f), t, conds, binds);
                }
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                for ((p, f), t) in fields.iter().zip(&names).zip(&tys) {
                    self.pat(p, &format!("{}.{}", acc, f), t, conds, binds);
                }
            }
            TPat::Nil => conds.push(format!("len({}) == 0", acc)),
            TPat::Cons(h, tl) => {
                let Ty::List(et) = ty else { unreachable!() };
                conds.push(format!("len({}) > 0", acc));
                self.pat(h, &format!("{}[0]", acc), et, conds, binds);
                self.pat(tl, &format!("{}[1:]", acc), ty, conds, binds);
            }
            TPat::None => conds.push(format!("{} == nil", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{} != nil", acc));
                let inner_acc = if self.n.nilable(it) { acc.to_string() } else { format!("(*{})", acc) };
                self.pat(inner, &inner_acc, it, conds, binds);
            }
        }
    }
}
