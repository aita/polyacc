//! Code generation for Python (3.10+).
//!
//! Emits a single .py file containing the runtime, AST types, lexer DFA, LALR table, semantic actions,
//! and the public API (`parse_<start>`, `tokenize`, `start_<start>`, `to_sexp`).

use super::{camel_case, snake_case, terminal_idents, OutputFile};
use crate::ast::BinOp;
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert, LexTarget};
use crate::grammar::lalr::{Action, Tables};
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const RUNTIME: &str = include_str!("runtime.py");

const KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
    "while", "with", "yield",
];

/// Names to avoid for classes and local variables (builtins and the runtime's public names).
const RESERVED: &[&str] = &[
    "SyntaxError", "Exception", "BaseException", "object", "int", "str", "float", "bool", "list", "tuple", "dict", "set", "type", "len",
    "print", "isinstance", "range", "iter", "next", "repr", "hash", "id", "super", "reversed", "sorted", "map", "filter", "zip", "any",
    "all", "min", "max", "sum", "abs", "getattr", "Pos", "Loc", "START_POS", "NO_LOC", "FrozenList", "ParseError", "Token", "TokenKind",
    "Env", "Checkpoint", "InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted", "Rejected", "Externs", "SyntaxErrorInfo",
    "ParseResult", "Element", "Item", "ActionError",
    "tokenize", "to_sexp",
];

/// Find types Python cannot represent. `T option option` cannot be distinguished with `T | None`.
pub fn unsupported(c: &Checked, g: &Grammar) -> Vec<String> {
    fn nested_option(t: &Ty) -> bool {
        match t {
            Ty::Option(x) => matches!(**x, Ty::Option(_)) || nested_option(x),
            Ty::List(x) => nested_option(x),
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
        .map(|(w, t)| format!("{} has type `{}`; nested options cannot be represented in Python (`T | None`)", w, c.types.show(&t)))
        .collect()
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let names = Names::new(c, g);
    let mut e = Emitter { c, g, v, n: &names, out: String::new() };
    e.emit_all();
    OutputFile { path: format!("{}.py", snake_case(&c.name)), contents: e.out }
}

// ---------------- Names ----------------

struct Names {
    /// TypeId -> class name
    ty: Vec<String>,
    /// (TypeId, constructor) -> class name (non-enum types)
    ctor: HashMap<(TypeId, usize), String>,
    term: Vec<String>,
    /// Class of the feature settings (`Features`), and the enum class of each enumerated feature
    features: String,
    feature_enum: Vec<String>,
    /// Names that must not be used for local variables (class names, etc.)
    taken: HashSet<String>,
}

impl Names {
    fn new(c: &Checked, g: &Grammar) -> Names {
        let mut taken: HashSet<String> = RESERVED.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        let claim = |base: String, taken: &mut HashSet<String>| {
            let mut cand = base.clone();
            while taken.contains(&cand) {
                cand.push('_');
            }
            taken.insert(cand.clone());
            cand
        };
        let mut ty = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if TypeId(i as u32) == c.syntax_error_type {
                ty.push("SyntaxErrorInfo".to_string());
            } else {
                ty.push(claim(camel_case(&d.name), &mut taken));
            }
        }
        let mut ctor = HashMap::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            if let TypeKind::Variant(cs) = &d.kind {
                if d.is_enum() {
                    continue;
                }
                for (k, ct) in cs.iter().enumerate() {
                    ctor.insert((TypeId(i as u32), k), claim(ct.name.clone(), &mut taken));
                }
            }
        }
        let (mut features, mut feature_enum) = (String::new(), Vec::new());
        if !c.features.is_empty() {
            features = claim("Features".into(), &mut taken);
            for f in &c.features {
                feature_enum.push(if f.is_bool() { String::new() } else { claim(camel_case(&f.name), &mut taken) });
            }
        }
        Names { ty, ctor, term: terminal_idents(g, c), features, feature_enum, taken }
    }

    fn field(name: &str) -> String {
        if KEYWORDS.contains(&name) {
            format!("{}_", name)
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

    /// Name of the automatic location field. Not added if the user already has `loc: loc`.
    fn auto_loc(c: &Checked, ty: TypeId, k: usize) -> Option<String> {
        if let Payload::Record(fs) = &c.types.ctor(ty, k).payload {
            if let Some(f) = fs.iter().find(|f| f.name == "loc") {
                return if f.ty == Ty::Loc { None } else { Some("loc_".into()) };
            }
        }
        Some("loc".into())
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        c.types.record_fields(ty).unwrap().iter().map(|f| Self::field(&f.name)).collect()
    }

    fn ann(&self, t: &Ty) -> String {
        match t {
            Ty::Int => "int".into(),
            Ty::Float => "float".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "str".into(),
            Ty::Loc => "Loc".into(),
            Ty::Unit => "tuple[()]".into(),
            Ty::Named(id) => self.ty[id.0 as usize].clone(),
            Ty::List(x) => format!("FrozenList[{}]", self.ann(x)),
            Ty::Option(x) => format!("{} | None", self.ann(x)),
            Ty::Tuple(ts) => format!("tuple[{}]", ts.iter().map(|t| self.ann(t)).collect::<Vec<_>>().join(", ")),
            Ty::Var(_) | Ty::Error => "_t.Any".into(),
        }
    }
}

pub fn py_str(s: &str) -> String {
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

fn py_float(f: f64) -> String {
    let s = format!("{:?}", f);
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{}.0", s)
    }
}

fn is_simple(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn desc(t: &Ty) -> String {
    match t {
        Ty::Int => "\"i\"".into(),
        Ty::Float => "\"f\"".into(),
        Ty::Bool => "\"b\"".into(),
        Ty::String => "\"s\"".into(),
        Ty::Unit => "\"u\"".into(),
        Ty::Loc => "\"l\"".into(),
        Ty::Named(_) => "\"N\"".into(),
        Ty::List(x) => format!("(\"L\", {})", desc(x)),
        Ty::Option(x) => format!("(\"O\", {})", desc(x)),
        Ty::Tuple(ts) => format!("(\"T\", ({},))", ts.iter().map(desc).collect::<Vec<_>>().join(", ")),
        Ty::Var(_) | Ty::Error => "\"?\"".into(),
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
        // Pattern casts are always emitted in case mypy can't narrow, so silence redundant-cast warnings
        self.line("# mypy: disable-error-code=\"redundant-cast\"");
        self.line(format!("\"\"\"{} parser. Generated by polyacc; do not edit.\"\"\"", c.name));
        self.line("");
        self.line("from __future__ import annotations");
        self.line("");
        self.line("import collections.abc as _abc");
        self.line("import dataclasses as _dc");
        self.line("import enum as _enum");
        self.line("import re as _re");
        self.line("import typing as _t");
        self.line("");
        self.line("");
        self.out.push_str(RUNTIME);
        self.line("");
        self.line("");
        self.token_kinds();
        self.types();
        self.externs();
        self.features();
        self.actions_and_tables();
        self.lexer();
        self.sexp();
        self.api();
    }

    fn token_kinds(&mut self) {
        self.line("class TokenKind(_enum.IntEnum):");
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = &self.g.terminals[i].name;
            self.line(format!("    {} = {}  # {}", name, i, disp));
        }
        self.line("");
        self.line("");
    }

    fn types(&mut self) {
        let c = self.c;
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            if id == c.syntax_error_type {
                // Defined by the runtime (shared with ParseResult.errors)
                continue;
            }
            let cls = self.n.ty[i].clone();
            match &d.kind {
                TypeKind::Variant(cs) if d.is_enum() => {
                    self.line(format!("class {}(_enum.Enum):", cls));
                    for ct in cs {
                        self.line(format!("    {} = {}", ct.name, py_str(&ct.name)));
                    }
                    self.line("");
                    self.line("");
                }
                TypeKind::Variant(cs) => {
                    self.line(format!("class {}:", cls));
                    self.line(format!("    \"\"\"Common base class for the constructors of `{}`.\"\"\"", d.name));
                    self.line("");
                    self.line("    __slots__ = ()");
                    // If every constructor has `loc: Loc`, expose it on the base class type as well
                    if (0..cs.len()).all(|k| Names::auto_loc(c, id, k).as_deref() != Some("loc_")) {
                        self.line("    loc: Loc");
                    }
                    self.line("");
                    self.line("");
                    for (k, ct) in cs.iter().enumerate() {
                        let ccls = self.n.ctor[&(id, k)].clone();
                        self.line("@_dc.dataclass(frozen=True, slots=True)");
                        self.line(format!("class {}({}):", ccls, cls));
                        let fields = Names::ctor_fields(c, id, k);
                        for (f, ty) in fields.iter().zip(ct.payload.tys()) {
                            self.line(format!("    {}: {}", f, self.n.ann(&ty)));
                        }
                        if let Some(lf) = Names::auto_loc(c, id, k) {
                            self.line(format!("    {}: Loc = _dc.field(default=NO_LOC, compare=False, repr=False, kw_only=True)", lf));
                        } else if fields.is_empty() {
                            self.line("    pass");
                        }
                        self.line("");
                        self.line("");
                    }
                }
                TypeKind::Record(fs) => {
                    self.line("@_dc.dataclass(frozen=True, slots=True)");
                    self.line(format!("class {}:", cls));
                    for (f, fd) in Names::record_fields(c, id).iter().zip(fs) {
                        self.line(format!("    {}: {}", f, self.n.ann(&fd.ty)));
                    }
                    if fs.is_empty() {
                        self.line("    pass");
                    }
                    self.line("");
                    self.line("");
                }
                TypeKind::Pending => {}
            }
        }
    }

    /// `Features`, the settings of the spec's `feature` declarations, passed to the parse functions
    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        for (f, e) in c.features.iter().zip(self.n.feature_enum.clone()) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("class {}(_enum.IntEnum):", e));
            self.line(format!("    \"\"\"Values of feature `{}`, in order.\"\"\"", f.name));
            self.line("");
            for (i, v) in f.values.iter().enumerate() {
                self.line(format!("    {} = {}", v.to_uppercase(), i));
            }
            self.line("");
            self.line("");
        }
        let cls = self.n.features.clone();
        self.line("@_dc.dataclass(frozen=True)");
        self.line(format!("class {}:", cls));
        self.line("    \"\"\"Which grammar the parser accepts: the spec's `feature` declarations.\"\"\"");
        self.line("");
        for (f, e) in c.features.iter().zip(self.n.feature_enum.clone()) {
            if f.is_bool() {
                self.line(format!("    {}: bool = False", Names::field(&f.name)));
            } else {
                self.line(format!("    {}: {} = {}.{}", Names::field(&f.name), e, e, f.values[0].to_uppercase()));
            }
        }
        self.line("");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = c.features.iter().zip(&strides).map(|(f, s)| format!("int(features.{}) * {}", Names::field(&f.name), s)).collect();
        self.line(format!("def _tables(features: {}) -> \"_ParseTables\":", cls));
        self.line(format!("    return _TABLES[_BY_CONFIG[{}]]", terms.join(" + ")));
        self.line("");
        self.line("");
    }

    fn externs(&mut self) {
        if self.c.externs.is_empty() {
            return;
        }
        self.line("class Externs(_t.Protocol):");
        self.line("    \"\"\"The spec's `extern` declarations. Implemented by the user and passed to the parser.\"\"\"");
        self.line("");
        for x in &self.c.externs.clone() {
            let params: Vec<String> = x.params.iter().enumerate().map(|(i, p)| format!("a{}: {}", i, self.n.ann(p))).collect();
            self.line(format!("    def {}(self, {}) -> {}: ...", Names::field(&x.name), params.join(", "), self.n.ann(&x.ret)));
        }
        self.line("");
        self.line("");
    }

    fn actions_and_tables(&mut self) {
        let mut fns = Vec::new();
        for p in 0..self.g.prods.len() {
            fns.push(self.production_fn(p));
        }
        let g = self.g;
        // Shared by every configuration
        self.line("_PRODS: tuple[tuple[int, int, _ActionFn], ...] = (");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            self.line(format!("    ({}, {}, {}),  # {}", pr.lhs, pr.rhs.len(), f, g.show_prod(p, None)));
        }
        self.line(")");
        self.line("");
        let names: Vec<String> = (0..g.terminals.len()).map(|i| if i == 0 { py_str("end of input") } else { py_str(&g.terminals[i].name) }).collect();
        self.line(format!("_TERM_NAMES: tuple[str, ...] = ({},)", names.join(", ")));
        self.line("");
        let prefer: Vec<String> = g.prods.iter().map(|p| if p.prefer { "True".to_string() } else { "False".to_string() }).collect();
        self.line(format!("_PREFER: tuple[bool, ...] = ({})", tuple_body(&prefer)));
        self.line("");
        let ntn: Vec<String> = crate::backend::nonterm_names(self.c, g).iter().map(|x| py_str(x)).collect();
        self.line(format!("_NT_NAMES: tuple[str, ...] = ({})", tuple_body(&ntn)));
        self.line("");
        let (terms, nts) = crate::backend::repair_tables(self.c, g);
        let terms: Vec<String> = terms.iter().map(|x| x.to_string()).collect();
        self.line(format!("_REPAIR_TERMS: tuple[int, ...] = ({})", tuple_body(&terms)));
        let nts: Vec<String> = nts.iter().map(|(n, p)| format!("({}, {})", n, p)).collect();
        self.line(format!("_REPAIR_NTS: tuple[tuple[int, int], ...] = ({})", tuple_body(&nts)));
        self.line("");
        self.line("_PROD_SYMS: tuple[tuple[str, tuple[str, ...]], ...] = (");
        for pr in &g.prods {
            let rhs: Vec<String> = pr.rhs.iter().map(|&x| py_str(g.sym_name(x))).collect();
            self.line(format!("    ({}, ({})),", py_str(&g.nonterms[pr.lhs].name), tuple_body(&rhs)));
        }
        self.line(")");
        self.line("");
        let multi = !self.c.features.is_empty();
        for (i, (rg, t)) in self.v.tables.iter().enumerate() {
            let suffix = if multi { format!("_{}", i) } else { String::new() };
            self.parse_tables(&suffix, rg, t);
        }
        if multi {
            let all: Vec<String> = (0..self.v.tables.len()).map(|i| format!("_TABLES_{}", i)).collect();
            self.line(format!("_TABLES: tuple[_ParseTables, ...] = ({})", tuple_body(&all)));
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("_BY_CONFIG: tuple[int, ...] = ({})", tuple_body(&by)));
            self.line("");
            self.line("");
        }
        self.line("");
    }

    /// The table of one configuration: `_TABLES{suffix}`
    fn parse_tables(&mut self, suffix: &str, g: &Grammar, t: &Tables) {
        self.line(format!("_ACTION{}: tuple[dict[int, int], ...] = (", suffix));
        for row in &t.action {
            let cells: Vec<String> = row
                .iter()
                .map(|(term, a)| {
                    let code = match a {
                        Action::Shift(s) => *s as i64,
                        Action::Accept => -1,
                        Action::Reduce(p) => -(*p as i64) - 2,
                    };
                    format!("{}: {}", term, code)
                })
                .collect();
            self.line(format!("    {{{}}},", cells.join(", ")));
        }
        self.line(")");
        self.line("");
        self.line(format!("_GOTO{}: tuple[dict[int, int], ...] = (", suffix));
        for row in &t.goto {
            let cells: Vec<String> = row.iter().map(|(n, s)| format!("{}: {}", n, s)).collect();
            self.line(format!("    {{{}}},", cells.join(", ")));
        }
        self.line(")");
        self.line("");
        self.line(format!("_TABLES{} = _ParseTables(", suffix));
        self.line(format!("    _ACTION{},", suffix));
        self.line(format!("    _GOTO{},", suffix));
        self.line("    _PRODS,");
        self.line("    _TERM_NAMES,");
        let state_syms: Vec<String> = t
            .states
            .iter()
            .map(|st| match st.kernel.iter().find(|&&(_, d)| d > 0) {
                Some(&(p, d)) => py_str(g.sym_name(g.prods[p].rhs[d - 1])),
                None => py_str(""),
            })
            .collect();
        self.line(format!("    ({},),", state_syms.join(", ")));
        self.line("    (");
        for st in &t.states {
            let its: Vec<String> = st.kernel.iter().map(|&(p, d)| format!("({}, {})", p, d)).collect();
            self.line(format!("        ({}),", tuple_body(&its)));
        }
        self.line("    ),");
        self.line("    _PROD_SYMS,");
        let ei = crate::backend::error_info(self.c, g, t);
        let desc: Vec<String> = ei.desc.iter().map(|x| py_str(x)).collect();
        self.line(format!("    ({}),", tuple_body(&desc)));
        let single: Vec<String> = ei.single.iter().map(|&x| if x { "True".to_string() } else { "False".to_string() }).collect();
        self.line(format!("    ({}),", tuple_body(&single)));
        let ctx: Vec<String> = ei.ctx.iter().map(|x| py_str(x)).collect();
        self.line(format!("    ({}),", tuple_body(&ctx)));
        let br: Vec<String> = ei.bracket.iter().map(|x| x.to_string()).collect();
        self.line(format!("    ({}),", tuple_body(&br)));
        // Hand-written messages: only the states that have one are spelled out
        if ei.message.iter().all(|m| m.is_empty()) {
            self.line(format!("    (\"\",) * {},", ei.message.len()));
        } else {
            let msgs: Vec<String> = ei.message.iter().map(|x| py_str(x)).collect();
            self.line(format!("    ({}),", tuple_body(&msgs)));
        }
        let extra: Vec<String> = crate::backend::glr_extra(self.c, t)
            .iter()
            .map(|((s, k), codes)| {
                let cs: Vec<String> = codes.iter().map(|c| c.to_string()).collect();
                format!("({}, {}): ({})", s, k, tuple_body(&cs))
            })
            .collect();
        self.line(format!("    {{{}}},", extra.join(", ")));
        self.line("    _PREFER,");
        self.line("    _NT_NAMES,");
        self.line("    _REPAIR_TERMS,");
        self.line("    _REPAIR_NTS,");
        self.line(")");
        self.line("");
    }

    /// Emit the action function for a production and return the expression to put in the table.
    fn production_fn(&mut self, p: usize) -> String {
        let pr = &self.g.prods[p];
        match &pr.action {
            ProdAction::Accept | ProdAction::OptNone | ProdAction::BuilderNil => "_m_none".into(),
            ProdAction::OptSome | ProdAction::Identity => "_m_first".into(),
            ProdAction::ListEmpty => "_m_empty".into(),
            ProdAction::ListFreeze => "_m_freeze".into(),
            ProdAction::BuilderSingle => "_m_single".into(),
            ProdAction::BuilderCons { list, elem } => format!("_m_cons({}, {})", list, elem),
            ProdAction::User(ua) => {
                let name = format!("_a{}", p);
                let rule = &self.c.rules[ua.rule];
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "__loc".into());
                let _ = write!(
                    self.out,
                    "def {}(__v: list[_t.Any], __l: list[Loc], __loc: Loc, __x: _t.Any) -> {}:\n    # {}\n",
                    name,
                    self.n.ann(&rule.ty),
                    self.g.show_prod(p, None)
                );
                for l in &f.lines {
                    self.out.push_str(l);
                    self.out.push('\n');
                }
                let _ = writeln!(self.out, "    return {}", r);
                self.line("");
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
        if !c.tokens_vary {
            self.lexer_tables("_LEX", &c.lexers[0]);
            return;
        }
        // One lexer per distinct set of tokens, chosen by the features like the parse tables
        for (i, l) in c.lexers.iter().enumerate() {
            self.lexer_tables(&format!("_LEX_{}", i), l);
        }
        let all: Vec<String> = (0..c.lexers.len()).map(|i| format!("_LEX_{}", i)).collect();
        self.line(format!("_LEXERS: tuple[_LexTables, ...] = ({})", tuple_body(&all)));
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.line(format!("_LEX_BY_CONFIG: tuple[int, ...] = ({})", tuple_body(&by)));
        self.line("");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = c.features.iter().zip(&strides).map(|(f, s)| format!("int(features.{}) * {}", Names::field(&f.name), s)).collect();
        self.line(format!("def _lexer(features: {}) -> _LexTables:", self.n.features));
        self.line(format!("    return _LEXERS[_LEX_BY_CONFIG[{}]]", terms.join(" + ")));
        self.line("");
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
        self.line(format!("{} = _LexTables(", name));
        self.line(format!("    bytes(({},)),", classes.join(", ")));
        self.line(format!("    {},", d.num_classes));
        self.line(format!("    ({},),", trans.join(", ")));
        self.line(format!("    ({},),", accept.join(", ")));
        self.line("    {");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let conv = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "lambda s, l, x: s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "lambda s, l, x: _int_of_string(s, l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "lambda s, l, x: _float_of_string(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Extern(i)) => format!("lambda s, l, x: x.{}(s)", Names::field(&self.c.externs[i].name)),
            };
            self.line(format!("        {}: {},  # {}", k + FIRST_TOKEN, conv, tok.display()));
        }
        self.line("    },");
        self.line(")");
        self.line("");
        if !self.c.tokens_vary {
            self.line("");
        }
    }

    fn sexp(&mut self) {
        let c = self.c;
        self.line("_SEXP_INFO: dict[type, _SexpInfo] = {");
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            match &d.kind {
                TypeKind::Variant(cs) if !d.is_enum() => {
                    for (k, ct) in cs.iter().enumerate() {
                        let fields = Names::ctor_fields(c, id, k);
                        let labeled = matches!(ct.payload, Payload::Record(_));
                        let parts: Vec<String> = fields
                            .iter()
                            .zip(ct.payload.tys())
                            .enumerate()
                            .map(|(j, (f, ty))| {
                                let label = if labeled {
                                    match &ct.payload {
                                        Payload::Record(fs) => fs[j].name.clone(),
                                        _ => unreachable!(),
                                    }
                                } else {
                                    String::new()
                                };
                                format!("({}, {}, {})", py_str(f), py_str(&label), desc(&ty))
                            })
                            .collect();
                        self.line(format!("    {}: ({}, \"c\", ({})),", self.n.ctor[&(id, k)], py_str(&ct.name), tuple_body(&parts)));
                    }
                }
                TypeKind::Record(fs) => {
                    let parts: Vec<String> = Names::record_fields(c, id)
                        .iter()
                        .zip(fs)
                        .map(|(f, fd)| format!("({}, {}, {})", py_str(f), py_str(&fd.name), desc(&fd.ty)))
                        .collect();
                    self.line(format!("    {}: ({}, \"r\", ({})),", self.n.ty[i], py_str(&d.name), tuple_body(&parts)));
                }
                _ => {}
            }
        }
        self.line("}");
        self.line("");
        self.line("");
        self.line("def to_sexp(value: object) -> str:");
        self.line("    \"\"\"Convert a value to a canonical S-expression (automatic location fields are omitted).");
        self.line("");
        self.line("    A top-level option is inferred from the runtime value, so `Just x` is shown as `x`.");
        self.line("    \"\"\"");
        self.line("    return _sexp(value, \"?\", _SEXP_INFO)");
        self.line("");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let mut all: Vec<String> = vec![
            "Pos", "Loc", "START_POS", "NO_LOC", "FrozenList", "SyntaxErrorInfo", "ParseError", "ActionError", "ParseResult", "Token", "TokenKind",
            "Env", "Element", "Item", "Checkpoint", "InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted",
            "Rejected", "to_sexp",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let mut ext_param = if has_ext { ", externs: Externs".to_string() } else { String::new() };
        let ext_arg = if has_ext { "externs" } else { "None" };
        let multi = !c.features.is_empty();
        let tables = if multi { "_tables(features)" } else { "_TABLES" };
        let (run, run_recover) = if c.glr { ("_glr_run", "_glr_run_recover") } else { ("_run", "_run_recover") };
        if c.glr {
            // The checkpoint API steps through one LR stack; a GLR parser has many
            all.retain(|n| !matches!(n.as_str(), "Env" | "Element" | "Item" | "Checkpoint" | "InputNeeded" | "Shifting" | "AboutToReduce" | "HandlingError" | "Accepted" | "Rejected"));
        }
        if multi {
            ext_param.push_str(&format!(", *, features: {} = {}()", self.n.features, self.n.features));
            all.push(self.n.features.clone());
            for e in &self.n.feature_enum {
                if !e.is_empty() {
                    all.push(e.clone());
                }
            }
        }
        if has_ext {
            all.push("Externs".into());
        }
        let lex = if c.tokens_vary { "_lexer(features)" } else { "_LEX" };
        if !c.lexers.is_empty() {
            let mut params = if has_ext { ", externs: Externs".to_string() } else { String::new() };
            if c.tokens_vary {
                params.push_str(&format!(", *, features: {} = {}()", self.n.features, self.n.features));
            }
            self.line(format!("def tokenize(text: str{}) -> _abc.Iterator[Token]:", params));
            self.line("    \"\"\"Split the input into tokens. The last token is EOF.\"\"\"");
            self.line(format!("    return _lex({}, text, {})", lex, ext_arg));
            self.line("");
            self.line("");
            all.push("tokenize".into());
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.n.ann(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = snake_case(&r.name);
            if !c.lexers.is_empty() {
                self.line(format!("def parse_{}(text: str{}) -> {}:", base, ext_param, ret));
                self.line(format!("    \"\"\"Parse the whole input as `{}`. Raises ParseError on failure.\"\"\"", r.name));
                self.line(format!(
                    "    return _t.cast({}, {}({}, {}, _lex({}, text, {}), {}))",
                    py_str(&ret),
                    run,
                    tables,
                    state,
                    lex,
                    ext_arg,
                    ext_arg
                ));
                self.line("");
                self.line("");
                self.line(format!("def try_parse_{}(text: str{}) -> ParseResult[{}]:", base, ext_param, ret));
                self.line(format!("    \"\"\"Parse the whole input as `{}` with error recovery. Never raises ParseError.\"\"\"", r.name));
                self.line(format!(
                    "    return _t.cast({}, {}({}, {}, _lex({}, text, {}), {}))",
                    py_str(&format!("ParseResult[{}]", ret)),
                    run_recover,
                    tables,
                    state,
                    lex,
                    ext_arg,
                    ext_arg
                ));
                self.line("");
                self.line("");
                all.push(format!("parse_{}", base));
                all.push(format!("try_parse_{}", base));
            }
            self.line(format!("def parse_{}_tokens(tokens: _abc.Iterable[Token]{}) -> {}:", base, ext_param, ret));
            self.line("    \"\"\"Parse a token sequence produced by an external lexer. It must end with EOF (kind 0).\"\"\"");
            self.line(format!("    return _t.cast({}, {}({}, {}, tokens, {}))", py_str(&ret), run, tables, state, ext_arg));
            self.line("");
            self.line("");
            self.line(format!("def try_parse_{}_tokens(tokens: _abc.Iterable[Token]{}) -> ParseResult[{}]:", base, ext_param, ret));
            self.line("    \"\"\"Parse a token sequence with error recovery. Tokens of kind ERROR are reported as errors.\"\"\"");
            self.line(format!(
                "    return _t.cast({}, {}({}, {}, tokens, {}))",
                py_str(&format!("ParseResult[{}]", ret)),
                run_recover,
                tables,
                state,
                ext_arg
            ));
            self.line("");
            self.line("");
            all.push(format!("try_parse_{}_tokens", base));
            all.push(format!("parse_{}_tokens", base));
            if !c.glr {
                self.line(format!("def start_{}({}) -> InputNeeded:", base, ext_param.trim_start_matches(", ")));
                self.line("    \"\"\"Entry point of the checkpoint API.\"\"\"");
                self.line(format!("    return _start({}, {}, {})", tables, state, ext_arg));
                self.line("");
                self.line("");
                all.push(format!("start_{}", base));
            }
        }
        for (i, d) in c.types.decls.iter().enumerate() {
            if matches!(d.kind, TypeKind::Pending) {
                continue;
            }
            all.push(self.n.ty[i].clone());
        }
        let mut ctors: Vec<&String> = self.n.ctor.values().collect();
        ctors.sort();
        all.extend(ctors.into_iter().cloned());
        self.line("__all__ = [");
        for a in all {
            self.line(format!("    {},", py_str(&a)));
        }
        self.line("]");
    }
}

fn tuple_body(parts: &[String]) -> String {
    match parts.len() {
        0 => String::new(),
        1 => format!("{},", parts[0]),
        _ => parts.join(", "),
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
}

impl<'a> FnGen<'a> {
    fn new(c: &'a Checked, n: &'a Names) -> Self {
        let mut used: HashSet<String> = n.taken.clone();
        for p in ["__v", "__l", "__loc", "__x", "_t", "_abc", "_re", "_dc", "_enum"] {
            used.insert(p.into());
        }
        FnGen { c, n, lines: vec![], indent: 1, used, scope: vec![] }
    }

    fn emit(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("{}{}", "    ".repeat(self.indent), s.as_ref()));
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

    /// Collect statements as a separate block.
    fn block(&mut self, f: impl FnOnce(&mut Self) -> String) -> (Vec<String>, String) {
        let saved = std::mem::take(&mut self.lines);
        self.indent += 1;
        let r = f(self);
        self.indent -= 1;
        let body = std::mem::replace(&mut self.lines, saved);
        (body, r)
    }

    /// Bind to a temporary unless it is a simple name.
    fn name_of(&mut self, expr: String, ty: &Ty, base: &str) -> String {
        if is_simple(&expr) {
            return expr;
        }
        let t = self.fresh(base);
        let ann = self.n.ann(ty);
        self.emit(format!("{}: {} = {}", t, ann, expr));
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
                    match &item.binder {
                        Some(b) => {
                            let py = self.fresh(b);
                            let ann = self.n.ann(&item.ty);
                            self.emit(format!("{}: {} = __v[{}]", py, ann, j));
                            slots.push(py);
                        }
                        None => slots.push(format!("__v[{}]", j)),
                    }
                    slot_locs.push(format!("__l[{}]", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("_loc");
                    self.emit(format!("{} = _range_loc(__l, {}, {}, __loc)", lv, inner.range.0, inner.range.1));
                    let r = self.user_action(inner, lv.clone());
                    let py = self.fresh(item.binder.as_deref().unwrap_or("_inl"));
                    let ann = self.n.ann(&item.ty);
                    self.emit(format!("{}: {} = {}", py, ann, r));
                    slots.push(py);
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
            TExprKind::Int(n) => n.to_string(),
            TExprKind::Float(f) => py_float(*f),
            TExprKind::Str(s) => py_str(s),
            TExprKind::Bool(b) => if *b { "True" } else { "False" }.into(),
            TExprKind::Unit => "()".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                let d = c.types.get(*ty);
                if d.is_enum() {
                    return format!("{}.{}", self.n.ty[ty.0 as usize], c.types.ctor(*ty, *ctor).name);
                }
                let mut parts: Vec<String> = args.iter().map(|a| self.expr(a, cx)).collect();
                if let Some(lf) = Names::auto_loc(c, *ty, *ctor) {
                    parts.push(format!("{}={}", lf, cx.loc));
                }
                format!("{}({})", self.n.ctor[&(*ty, *ctor)], parts.join(", "))
            }
            TExprKind::Record { ty, fields } => {
                let parts: Vec<String> = fields.iter().map(|f| self.expr(f, cx)).collect();
                format!("{}({})", self.n.ty[ty.0 as usize], parts.join(", "))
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
                format!("({})", tuple_body(&parts))
            }
            TExprKind::List(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("FrozenList(({}))", tuple_body(&parts))
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                format!("({}).prepend({})", tv, hv)
            }
            TExprKind::Append(a, b) => {
                // A list literal gets its type spelled out: mypy infers `[SType(t)]` as a
                // FrozenList[SType], which cannot be added to a FrozenList[Spec]
                let mut operand = |x: &TExpr| match &x.kind {
                    TExprKind::List(es) => {
                        let parts: Vec<String> = es.iter().map(|y| self.expr(y, cx)).collect();
                        format!("{}(({}))", self.n.ann(&x.ty), tuple_body(&parts))
                    }
                    _ => self.expr(x, cx),
                };
                let av = operand(a);
                let bv = operand(b);
                format!("({} + {})", av, bv)
            }
            TExprKind::None => "None".into(),
            TExprKind::Some(x) => self.expr(x, cx),
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                let call = match callee {
                    Callee::Builtin(Builtin::IntOfString) => format!("_int_of_string({}, {})", a[0], cx.loc),
                    Callee::Builtin(Builtin::FloatOfString) => format!("_float_of_string({}, {})", a[0], cx.loc),
                    Callee::Builtin(Builtin::StringOfInt) => format!("str({})", a[0]),
                    Callee::Builtin(Builtin::StringConcat) => format!("\"\".join({})", a[0]),
                    Callee::Builtin(Builtin::ListRev) => format!("FrozenList(reversed({}))", a[0]),
                    Callee::Builtin(Builtin::ListLength) => format!("len({})", a[0]),
                    Callee::Extern(i) => format!("__x.{}({})", Names::field(&c.externs[*i].name), a.join(", ")),
                };
                // Hoist fallible calls into statements so they are evaluated left to right
                let t = self.fresh("_c");
                let ann = self.n.ann(&e.ty);
                self.emit(format!("{}: {} = {}", t, ann, call));
                t
            }
            TExprKind::Let(p, e1, e2) => {
                let v = self.expr(e1, cx);
                let v = self.name_of(v, &e1.ty, "_t");
                let depth = self.scope.len();
                let mut conds = Vec::new();
                let mut binds = Vec::new();
                self.pat(p, &v, &e1.ty, &mut conds, &mut binds);
                self.bind(binds);
                let r = self.expr(e2, cx);
                self.scope.truncate(depth);
                r
            }
            TExprKind::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                let (tb, tv) = self.block(|s| s.expr(t, cx));
                let (fb, fv) = self.block(|s| s.expr(f, cx));
                if tb.is_empty() && fb.is_empty() {
                    return format!("({} if {} else {})", tv, cv, fv);
                }
                let r = self.fresh("_r");
                let ann = self.n.ann(&e.ty);
                self.emit(format!("{}: {}", r, ann));
                self.emit(format!("if {}:", cv));
                self.lines.extend(tb);
                self.indent += 1;
                self.emit(format!("{} = {}", r, tv));
                self.indent -= 1;
                self.emit("else:");
                self.lines.extend(fb);
                self.indent += 1;
                self.emit(format!("{} = {}", r, fv));
                self.indent -= 1;
                r
            }
            TExprKind::Match(scrut, arms) => {
                let sv = self.expr(scrut, cx);
                let sv = {
                    let t = self.fresh("_s");
                    let ann = self.n.ann(&scrut.ty);
                    self.emit(format!("{}: {} = {}", t, ann, sv));
                    t
                };
                let r = self.fresh("_r");
                let ann = self.n.ann(&e.ty);
                self.emit(format!("{}: {}", r, ann));
                let mut first = true;
                let mut closed = false;
                for (p, body) in arms {
                    let mut conds = Vec::new();
                    let mut binds = Vec::new();
                    self.pat(p, &sv, &scrut.ty, &mut conds, &mut binds);
                    let depth = self.scope.len();
                    let catch_all = conds.is_empty();
                    if catch_all && first {
                        self.bind(binds);
                        let v = self.expr(body, cx);
                        self.emit(format!("{} = {}", r, v));
                    } else {
                        let head = if catch_all {
                            "else:".to_string()
                        } else {
                            format!("{} {}:", if first { "if" } else { "elif" }, conds.join(" and "))
                        };
                        self.emit(head);
                        self.indent += 1;
                        self.bind(binds);
                        let v = self.expr(body, cx);
                        self.emit(format!("{} = {}", r, v));
                        self.indent -= 1;
                    }
                    self.scope.truncate(depth);
                    first = false;
                    if catch_all {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    self.emit("else:");
                    self.indent += 1;
                    self.emit("raise _Unreachable()");
                    self.indent -= 1;
                }
                r
            }
            TExprKind::Binary(op, a, b) => {
                let av = self.expr(a, cx);
                match op {
                    BinOp::Eq | BinOp::Ne => {
                        let bv = self.expr(b, cx);
                        format!("({} {} {})", av, if *op == BinOp::Eq { "==" } else { "!=" }, bv)
                    }
                    BinOp::And | BinOp::Or => {
                        let (bb, bv) = self.block(|s| s.expr(b, cx));
                        let pyop = if *op == BinOp::And { "and" } else { "or" };
                        if bb.is_empty() {
                            return format!("({} {} {})", av, pyop, bv);
                        }
                        // If the right operand needs statements, express short-circuiting with if
                        let r = self.fresh("_r");
                        self.emit(format!("{}: bool = {}", r, av));
                        self.emit(format!("if {}{}:", if *op == BinOp::And { "" } else { "not " }, r));
                        self.lines.extend(bb);
                        self.indent += 1;
                        self.emit(format!("{} = {}", r, bv));
                        self.indent -= 1;
                        r
                    }
                }
            }
            TExprKind::Not(a) => {
                let v = self.expr(a, cx);
                format!("(not {})", v)
            }
            TExprKind::Error(msg) => {
                let m = self.expr(msg, cx);
                self.emit(format!("raise _ActionError({}, {})", m, cx.loc));
                "None".into()
            }
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    fn bind(&mut self, binds: Vec<(String, String, Ty)>) {
        for (user, acc, ty) in binds {
            let py = self.fresh(&user);
            let ann = self.n.ann(&ty);
            self.emit(format!("{}: {} = {}", py, ann, acc));
            self.scope.push((user, py));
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
            TPat::Int(n) => conds.push(format!("{} == {}", acc, n)),
            TPat::Str(s) => conds.push(format!("{} == {}", acc, py_str(s))),
            TPat::Bool(b) => conds.push(format!("{} is {}", acc, if *b { "True" } else { "False" })),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    self.pat(p, &format!("{}[{}]", acc, i), t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                let d = c.types.get(*tid);
                if d.is_enum() {
                    conds.push(format!("{} is {}.{}", acc, self.n.ty[tid.0 as usize], c.types.ctor(*tid, *ctor).name));
                    return;
                }
                let cls = &self.n.ctor[&(*tid, *ctor)];
                conds.push(format!("isinstance({}, {})", acc, cls));
                let fields = Names::ctor_fields(c, *tid, *ctor);
                let tys = c.types.ctor(*tid, *ctor).payload.tys();
                for ((p, f), t) in args.iter().zip(&fields).zip(&tys) {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    self.pat(p, &format!("_t.cast({}, {}).{}", cls, acc, f), t, conds, binds);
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
            TPat::None => conds.push(format!("{} is None", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{} is not None", acc));
                let ann = self.n.ann(it);
                self.pat(inner, &format!("_t.cast({}, {})", py_str(&ann), acc), it, conds, binds);
            }
        }
    }
}
