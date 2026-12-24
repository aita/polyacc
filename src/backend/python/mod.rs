//! Code generation for Python (3.10+).
//!
//! Emits a single .py file containing the runtime, AST types, lexer DFA, LR table, semantic actions,
//! and the public API (`parse_<start>`, `tokenize`, `start_<start>`, `to_sexp`).

use super::layout::{self, Nums, Sections};
use super::{camel_case, snake_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::tail::{assign_arms, tail_arms, Arm, Body, Tail};
use crate::elab::texpr::{Callee, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert, FunInfo};
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

pub mod style;

mod cython;
pub(crate) mod deflate;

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
    "ParseResult", "Element", "Item", "ActionError", "Level", "DiagnosticInfo", "Report", "DIAGNOSTICS", "Map",
    "tokenize", "to_sexp", "diagnostic_info",
];

/// Find types Python cannot represent. `T option option` cannot be distinguished with `T | None`.
pub fn unsupported(c: &Checked, g: &Grammar) -> Vec<String> {
    let effects = super::effects_unsupported(c, "Python");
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
    for f in &c.funs {
        for (p, t) in &f.params {
            tys.push((format!("parameter `{}` of `{}`", p, f.name), t.clone()));
        }
        tys.push((format!("the result of `{}`", f.name), f.ret.clone()));
    }
    let nested = |w: &str, t: &str| format!("{} has type `{}`; nested options cannot be represented in Python (`T | None`)", w, t);
    let mut out: Vec<String> = tys.into_iter().filter(|(_, t)| nested_option(t)).map(|(w, t)| nested(&w, &c.types.show(&t))).collect();
    if out.is_empty() {
        // The values that are only inside an action or function
        let mut code = crate::lower::lower(c, g, false);
        let facts = crate::ir::facts::facts(c, g, &mut code);
        for f in &code.funs {
            if let Some(v) = f.vars.iter().find(|v| facts[v.ty.index()].nested_option) {
                out.push(nested(&format!("a value in `{}`", f.name), &code.types.show(v.ty)));
            }
        }
    }
    out
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let names = Names::new(c, g);
    let mut e = Emitter { c, g, v, n: &names, out: String::new(), strs: Vec::new(), str_index: HashMap::new(), made: Default::default() };
    e.emit_all();
    OutputFile { path: format!("{}.py", snake_case(&c.name)), contents: e.out }
}

/// The Cython source of the extension module that a module `generate` writes uses when it is built beside
/// it (`cythonize -i _polyacc_<module>.pyx`): typed AST classes, and the lexer, the parsing loop, the
/// actions and the functions in C.
pub fn generate_cython(c: &Checked, g: &Grammar) -> OutputFile {
    let names = Names::new(c, g);
    let (contents, _) = cython::generate(c, g, &names);
    OutputFile { path: format!("{}.pyx", cython::extension(c)), contents }
}

// ---------------- Values of externs ----------------

/// The types whose values can hold an object that an extern made: those from which the result type of
/// an extern can be reached. Such objects belong to the user, who may have made them part of a reference
/// cycle, so the garbage collector must go on tracking them and all that refers to them. Results of
/// plain types (`int`, `string`, enums, ...) do not count: they are not containers, and the compiled
/// parsing loop checks that when it runs. Maps count as well: they share a mutable dict.
struct OpenTypes<'a> {
    c: &'a Checked,
    /// The types externs return and all that is part of them, without plain types
    made: Vec<Ty>,
}

impl<'a> OpenTypes<'a> {
    fn new(c: &'a Checked) -> Self {
        let mut o = OpenTypes { c, made: Vec::new() };
        for x in &c.externs {
            let mut reached = Vec::new();
            o.walk(&x.ret, &mut reached);
            for t in reached {
                if !o.made.contains(&t) {
                    o.made.push(t);
                }
            }
        }
        o
    }

    /// Collect the container types that a value of type `t` can hold, itself included
    fn walk(&self, t: &Ty, out: &mut Vec<Ty>) {
        let parts: Vec<Ty> = match t {
            Ty::Option(x) => return self.walk(x, out),
            Ty::List(x) => vec![(**x).clone()],
            Ty::Tuple(ts) => ts.clone(),
            Ty::Map(k, v) => vec![(**k).clone(), (**v).clone()],
            Ty::Named(id) => {
                let d = self.c.types.get(*id);
                match &d.kind {
                    TypeKind::Variant(_) if d.is_enum() => return,
                    TypeKind::Variant(cs) => cs.iter().flat_map(|c| c.payload.tys()).collect(),
                    TypeKind::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
                    TypeKind::Pending => vec![],
                }
            }
            _ => return,
        };
        if out.contains(t) {
            return;
        }
        out.push(t.clone());
        for p in &parts {
            self.walk(p, out);
        }
    }

    fn is_open(&self, t: &Ty) -> bool {
        let mut reached = Vec::new();
        self.walk(t, &mut reached);
        reached.iter().any(|r| matches!(r, Ty::Map(..)) || self.made.contains(r))
    }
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
    /// (TypeId, constructor) of a variant, or (TypeId, 0) of a record -> the prefix of the setters of
    /// its slots, with which actions build it (`_mk_<class>`, see `Emitter::makers`)
    mk: HashMap<(TypeId, usize), String>,
    /// `fn` declarations -> Python function names (`_fn_<name>`)
    fun: Vec<String>,
    /// Class of the diagnostics' levels (`Levels`), when the spec declares diagnostics
    levels: String,
    /// From `crate::emit`: the names of externs, features, levels and start rules
    public: crate::emit::Names,
}

/// What `object`, type objects, dataclasses, pickle and `_ctors` look up in a class
#[rustfmt::skip]
const SPECIAL: &[&str] = &[
    "__abstractmethods__", "__annotate__", "__annotate_func__", "__annotations__", "__annotations_cache__", "__bases__",
    "__bool__", "__class__", "__class_getitem__", "__copy__", "__dataclass_fields__", "__dataclass_params__", "__deepcopy__",
    "__del__", "__delattr__", "__delete__", "__dict__", "__dir__", "__doc__", "__eq__", "__firstlineno__", "__format__",
    "__ge__", "__get__", "__getattr__", "__getattribute__", "__getinitargs__", "__getnewargs__", "__getnewargs_ex__",
    "__getstate__", "__gt__", "__hash__", "__init__", "__init_subclass__", "__instancecheck__", "__le__", "__len__", "__lt__",
    "__match_args__", "__module__", "__mro__", "__name__", "__ne__", "__new__", "__orig_bases__", "__parameters__",
    "__post_init__", "__prepare__", "__protocol_attrs__", "__qualname__", "__reduce__", "__reduce_ex__", "__replace__",
    "__repr__", "__set__", "__set_name__", "__setattr__", "__setstate__", "__sizeof__", "__slots__",
    "__static_attributes__", "__str__", "__subclasscheck__", "__subclasshook__", "__type_params__", "__weakref__",
    "_ctor_", "_builtins", "_dc", "_is_protocol", "_is_runtime_protocol",
];

/// Whether an `Enum` can have a member of this name: not a keyword (`True`), nor `_x_` and `__x__`,
/// which `Enum` keeps for itself, nor `__x`, which Python renames in a class
fn enum_member(name: &str) -> bool {
    let inner = name.trim_matches('_');
    let (lead, trail) = (name.len() - name.trim_start_matches('_').len(), name.len() - name.trim_end_matches('_').len());
    !KEYWORDS.contains(&name) && (inner.is_empty() || !(lead == 1 && trail == 1 || lead == 2 && trail == 2 || lead >= 2 && trail < 2))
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
        let mut mk = HashMap::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            match &d.kind {
                TypeKind::Variant(cs) if !d.is_enum() => {
                    for k in 0..cs.len() {
                        mk.insert((id, k), claim(format!("_mk_{}", ctor[&(id, k)]), &mut taken));
                    }
                }
                TypeKind::Record(_) if id != c.syntax_error_type => {
                    mk.insert((id, 0), claim(format!("_mk_{}", ty[i]), &mut taken));
                }
                _ => {}
            }
        }
        let (mut features, mut feature_enum) = (String::new(), Vec::new());
        if !c.features.is_empty() {
            features = claim("Features".into(), &mut taken);
            for f in &c.features {
                feature_enum.push(if f.is_bool() { String::new() } else { claim(camel_case(&f.name), &mut taken) });
            }
        }
        let fun = c.funs.iter().map(|f| claim(format!("_fn_{}", f.name), &mut taken)).collect();
        let levels = if c.diagnostics.is_empty() { String::new() } else { claim("Levels".into(), &mut taken) };
        let mut tused = HashSet::new();
        let term = terminal_idents(g, c)
            .into_iter()
            .map(|mut t| {
                while !enum_member(&t) || !tused.insert(t.clone()) {
                    t.push('_');
                }
                t
            })
            .collect();
        Names { ty, ctor, term, features, feature_enum, taken, mk, fun, levels, public: crate::emit::names(c, g, &style::PythonStyle) }
    }

    /// A field or method. Not a name that a dataclass, `object` or the runtime uses, nor `__x`, which
    /// Python renames in a class
    fn field(name: &str) -> String {
        let mut f = name.to_string();
        while KEYWORDS.contains(&f.as_str()) || SPECIAL.contains(&f.as_str()) || (f.starts_with("__") && !f.ends_with("__")) {
            f.push('_');
        }
        f
    }

    /// A type annotation in a class with these members, which hide the built-in types there
    fn ann_beside(&self, t: &Ty, members: &[String]) -> String {
        beside(&self.ann(t), members)
    }

    /// Field names of a constructor (declaration order).
    fn ctor_fields(c: &Checked, ty: TypeId, k: usize) -> Vec<String> {
        match &c.types.ctor(ty, k).payload {
            Payload::None => vec![],
            Payload::Tuple(ts) => (0..ts.len()).map(|i| format!("_{}", i)).collect(),
            Payload::Record(fs) => crate::emit::field_names(fs, true, |f, _, _| Self::field(f)),
        }
    }

    /// Name of the automatic location field. Not added if the user already has `loc: loc`.
    fn auto_loc(c: &Checked, ty: TypeId, k: usize) -> Option<String> {
        if let Payload::Record(fs) = &c.types.ctor(ty, k).payload {
            if let Some(f) = fs.iter().find(|f| f.name == "loc") {
                return if f.ty == Ty::Loc { None } else { Some(crate::emit::auto_loc_name("loc_".into(), &Self::ctor_fields(c, ty, k))) };
            }
        }
        Some("loc".into())
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        crate::emit::field_names(c.types.record_fields(ty).unwrap(), false, |f, _, _| Self::field(f))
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
            Ty::Map(k, v) => format!("Map[{}, {}]", self.ann(k), self.ann(v)),
            Ty::Option(x) => format!("{} | None", self.ann(x)),
            Ty::Tuple(ts) => format!("tuple[{}]", ts.iter().map(|t| self.ann(t)).collect::<Vec<_>>().join(", ")),
            Ty::Var(_) | Ty::Error => "_t.Any".into(),
        }
    }
}

/// The built-in types of annotations
const BUILTINS: &[&str] = &["int", "float", "bool", "str", "tuple"];

/// `ann` where these names stand for something else than the built-in types
fn beside(ann: &str, members: &[String]) -> String {
    let mut out = ann.to_string();
    for &t in BUILTINS {
        if members.iter().any(|m| m == t) {
            let words = out.split_inclusive(|c: char| !(c.is_alphanumeric() || c == '_'));
            out = words.map(|w| if w.trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '_')) == t { format!("_builtins.{}", w) } else { w.to_string() }).collect();
        }
    }
    out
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
        Ty::Map(k, v) => format!("(\"M\", {}, {})", desc(k), desc(v)),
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
    /// The strings the tables refer to (`_S`). The tables are ints, stored compressed (see `data`)
    strs: Vec<String>,
    str_index: HashMap<String, usize>,
    /// The constructors and records that actions build (keys of `Names::mk`)
    made: std::collections::BTreeSet<(TypeId, usize)>,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// The index of a string in `_S`
    fn str_id(&mut self, s: &str) -> usize {
        if let Some(&i) = self.str_index.get(s) {
            return i;
        }
        self.strs.push(s.to_string());
        self.str_index.insert(s.to_string(), self.strs.len() - 1);
        self.strs.len() - 1
    }

    fn strs_definition(&self) -> String {
        let mut o = String::from("# Strings of the tables below, which refer to them by index\n_S: tuple[str, ...] = (\n");
        for s in &self.strs {
            let _ = writeln!(o, "    {},", py_str(s));
        }
        o.push_str(")\n\n");
        o
    }

    /// Tables as a string for `_arrays`, in parentheses, in lines indented by `ind`. Compact data keeps both
    /// the import and a Cython build fast: a literal table is thousands of constants to build at import,
    /// and as many lines of C.
    fn data(tables: &Sections, ind: &str) -> String {
        let b64 = tables.base64();
        let mut o = String::from("(\n");
        for chunk in b64.as_bytes().chunks(120) {
            let _ = writeln!(o, "{}    \"{}\"", ind, std::str::from_utf8(chunk).unwrap());
        }
        let _ = write!(o, "{})", ind);
        o
    }

    fn emit_all(&mut self) {
        let c = self.c;
        self.line(crate::emit::line_header(&c.name, "# "));
        // In case the module itself is compiled with Cython: annotations are for mypy, not C types
        self.line("# cython: annotation_typing=False, language_level=3");
        // Pattern casts are always emitted in case mypy can't narrow, so silence redundant-cast warnings
        self.line("# mypy: disable-error-code=\"redundant-cast\"");
        self.line(format!("\"\"\"The {} parser.\"\"\"", c.name));
        self.line("");
        self.line("from __future__ import annotations");
        self.line("");
        self.line("import array as _array");
        self.line("import binascii as _binascii");
        // (See `beside`)
        let c = self.c;
        let fields = c.types.decls.iter().flat_map(|d| match &d.kind {
            TypeKind::Record(fs) => fs.iter().collect(),
            TypeKind::Variant(cs) => cs.iter().flat_map(|k| if let Payload::Record(fs) = &k.payload { &fs[..] } else { &[] }).collect::<Vec<_>>(),
            TypeKind::Pending => vec![],
        });
        let members = fields.map(|f| &f.name).chain(c.externs.iter().map(|x| &x.name)).chain(c.features.iter().map(|f| &f.name));
        if members.chain(&self.n.public.level_fields).any(|m| BUILTINS.contains(&m.as_str())) {
            self.line("import builtins as _builtins");
        }
        self.line("import collections.abc as _abc");
        self.line("import dataclasses as _dc");
        self.line("import enum as _enum");
        self.line("import importlib as _importlib");
        self.line("import os as _os");
        self.line("import re as _re");
        self.line("import sys as _sys");
        self.line("import typing as _t");
        self.line("import warnings as _warnings");
        self.line("import zlib as _zlib");
        self.line("");
        self.line("");
        let (_, abi) = cython::generate(c, self.g, self.n);
        self.out.push_str(&RUNTIME.replace("@ABI@", &abi).replace("@EXTENSION@", &cython::extension(c)));
        self.line("");
        self.line("");
        self.token_kinds();
        self.types();
        self.line("# From here on the names above stand for the compiled classes, if there are any");
        self.line("if _SPEEDUPS is not None:");
        self.line("    _SPEEDUPS.classes()");
        self.line("");
        self.line("");
        self.externs();
        self.features();
        self.levels();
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
                    if (0..cs.len()).all(|k| Names::auto_loc(c, id, k).as_deref().is_none_or(|l| l == "loc")) {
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
                            self.line(format!("    {}: {}", f, self.n.ann_beside(&ty, &fields)));
                        }
                        if let Some(lf) = Names::auto_loc(c, id, k) {
                            self.line(format!("    {}: Loc = _dc.field(default=NO_LOC, compare=False, repr=False, kw_only=True)", lf));
                        } else if fields.is_empty() {
                            self.line("    pass");
                        }
                        self.line("");
                        self.line("");
                    }
                    let names: Vec<&str> = (0..cs.len()).map(|k| self.n.ctor[&(id, k)].as_str()).collect();
                    let call = format!("_ctors({})", names.join(", "));
                    self.line(call);
                    self.line("");
                    self.line("");
                }
                TypeKind::Record(fs) => {
                    self.line("@_dc.dataclass(frozen=True, slots=True)");
                    self.line(format!("class {}:", cls));
                    let fields = Names::record_fields(c, id);
                    for (f, fd) in fields.iter().zip(fs) {
                        self.line(format!("    {}: {}", f, self.n.ann_beside(&fd.ty, &fields)));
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

    /// `DIAGNOSTICS`, the table of the spec's `diagnostic` declarations, `diagnostic_info`, which
    /// looks a value up in it, and `Levels`, the levels the parse functions report diagnostics at
    /// instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        let ann = self.n.ty[dt.0 as usize].clone();
        self.line("DIAGNOSTICS: tuple[DiagnosticInfo, ...] = (");
        for d in &c.diagnostics {
            self.line(format!("    DiagnosticInfo({}, {}),", d.code.as_deref().map_or("None".to_string(), py_str), py_str(&d.kebab())));
        }
        self.line(")");
        self.line("\"\"\"The spec's `diagnostic` declarations, in order.\"\"\"");
        self.line("");
        let idx: Vec<String> = c.diagnostics.iter().enumerate().map(|(i, d)| format!("{}: {}", self.n.ctor[&(dt, d.ctor)], i)).collect();
        self.line(format!("_DIAG_INDEX: dict[type, int] = {{{}}}", idx.join(", ")));
        self.line("");
        self.line("");
        self.line(format!("def diagnostic_info(d: {}) -> DiagnosticInfo:", ann));
        self.line("    \"\"\"The declaration of a diagnostic: its code and name.\"\"\"");
        self.line("    return DIAGNOSTICS[_DIAG_INDEX[type(d)]]");
        self.line("");
        self.line("");
        let fields = self.n.public.level_fields.clone();
        let st = self.n.levels.clone();
        self.line("@_dc.dataclass");
        self.line(format!("class {}:", st));
        self.line("    \"\"\"The level each diagnostic is reported at. None (the default) keeps the level the check");
        self.line("    function reports it at; ``Level.NONE`` drops it.\"\"\"");
        self.line("");
        for f in &fields {
            self.line(format!("    {}: Level | None = None", f));
        }
        self.line("");
        self.line(beside("    def get(self, index: int) -> Level | None:", &fields));
        self.line("        \"\"\"The level of the diagnostic with this index in DIAGNOSTICS, if it is set.\"\"\"");
        self.line("        return _t.cast(\"Level | None\", getattr(self, _LEVEL_FIELDS[index]))");
        self.line("");
        self.line(beside("    def set(self, name_or_code: str, level: Level) -> bool:", &fields));
        self.line("        \"\"\"Set the level of the diagnostic with this name or code (``duplicate-case``,");
        self.line("        ``PC0703``); False if there is none.\"\"\"");
        self.line("        f = _LEVEL_KEYS.get(name_or_code)");
        self.line("        if f is None:");
        self.line("            return False");
        self.line("        setattr(self, f, level)");
        self.line("        return True");
        self.line("");
        self.line("");
        self.line(format!("_LEVEL_FIELDS: tuple[str, ...] = ({})", fields.iter().map(|f| format!("{}, ", py_str(f))).collect::<String>()));
        let mut keys = Vec::new();
        for (d, f) in c.diagnostics.iter().zip(&fields) {
            keys.push(format!("{}: {}", py_str(&d.kebab()), py_str(f)));
            if let Some(code) = &d.code {
                keys.push(format!("{}: {}", py_str(code), py_str(f)));
            }
        }
        self.line(format!("_LEVEL_KEYS: dict[str, str] = {{{}}}", keys.join(", ")));
        self.line("");
        self.line("");
        self.line(format!("def _level_of(levels: {} | None) -> _abc.Callable[[_t.Any], Level | None] | None:", st));
        self.line("    if levels is None:");
        self.line("        return None");
        self.line("    return lambda d: levels.get(_DIAG_INDEX[type(d)])");
        self.line("");
        self.line("");
    }

    /// `Features`, the settings of the spec's `feature` declarations, passed to the parse functions
    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        let public = self.n.public.feature.clone();
        for ((f, e), x) in c.features.iter().zip(self.n.feature_enum.clone()).zip(&public) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("class {}(_enum.IntEnum):", e));
            self.line(format!("    \"\"\"Values of feature `{}`, in order.\"\"\"", f.name));
            self.line("");
            for (i, v) in x.values.iter().enumerate() {
                self.line(format!("    {} = {}", v, i));
            }
            self.line("");
            self.line("");
        }
        let cls = self.n.features.clone();
        self.line("@_dc.dataclass(frozen=True)");
        self.line(format!("class {}:", cls));
        self.line("    \"\"\"Which grammar the parser accepts: the spec's `feature` declarations.\"\"\"");
        self.line("");
        let fields: Vec<String> = public.iter().map(|x| x.field.clone()).collect();
        for ((f, e), x) in c.features.iter().zip(self.n.feature_enum.clone()).zip(&public) {
            if f.is_bool() {
                self.line(format!("    {}: {} = False", x.field, beside("bool", &fields)));
            } else {
                self.line(format!("    {}: {} = {}.{}", x.field, e, e, x.values[0]));
            }
        }
        self.line("");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = self.n.public.feature.iter().zip(&strides).map(|(x, s)| format!("int(features.{}) * {}", x.field, s)).collect();
        // Tables are loaded when first used
        self.line(format!("def _tables(features: {}) -> \"_ParseTables\":", cls));
        self.line(format!("    i = _BY_CONFIG[{}]", terms.join(" + ")));
        self.line("    t = _TABLES[i]");
        self.line("    if t is None:");
        self.line("        t = _TABLES[i] = _load_config(i)");
        self.line("    return t");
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
        let names = &self.n.public.externs;
        for (x, name) in self.c.externs.iter().zip(names) {
            let params: Vec<String> = x.params.iter().enumerate().map(|(i, p)| format!("a{}: {}", i, self.n.ann_beside(p, names))).collect();
            self.line(format!("    def {}(self, {}) -> {}: ...", name, params.join(", "), self.n.ann_beside(&x.ret, names)));
        }
        self.line("");
        self.line("");
    }

    /// The spec's `fn` declarations. They take the externs and the location of the rule being
    /// reduced (where their errors are reported) before their own parameters.
    fn funs(&mut self) {
        for (i, fd) in self.c.funs.iter().enumerate() {
            let mut f = FnGen::new(self.c, self.n);
            f.in_fun = true;
            let mut params = Vec::new();
            for (p, t) in &fd.params {
                let py = f.fresh(p);
                params.push(format!(", {}: {}", py, self.n.ann(t)));
                f.params.push(py.clone());
                f.scope.push((p.clone(), py));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "__loc".into() };
            f.fun_body(fd, &cx);
            self.made.extend(f.made.iter().copied());
            // A function that reports takes the collector of the reports
            let rp = if fd.reports { ", __r: _Reporter" } else { "" };
            let _ = writeln!(self.out, "def {}(__x: _t.Any, __loc: Loc{}{}) -> {}:", self.n.fun[i], rp, params.concat(), self.n.ann(&fd.ret));
            for l in &f.lines {
                self.out.push_str(l);
                self.out.push('\n');
            }
            self.line("");
            self.line("");
        }
    }

    fn actions_and_tables(&mut self) {
        self.funs();
        let mut fns = Vec::new();
        for p in 0..self.g.prods.len() {
            fns.push(self.production_fn(p));
        }
        self.makers();
        let g = self.g;
        // Shared by every configuration
        self.line("_PRODS: tuple[tuple[int, int, _ActionFn], ...] = (");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            self.line(format!("    ({}, {}, {}),  # {}", pr.lhs, pr.rhs.len(), f, g.show_prod(p, None)));
        }
        self.line(")");
        self.line("if _SPEEDUPS is not None:");
        self.line("    _PRODS = _SPEEDUPS.functions(_PRODS)");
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
        let mut data = Sections::default();
        data.nums(&Nums::of(g.prods.iter().map(|p| p.rhs.len())));
        data.nums(&Nums::of(g.prods.iter().map(|p| self.str_id(&g.nonterms[p.lhs].name))));
        data.nums(&Nums::of(g.prods.iter().flat_map(|p| &p.rhs).map(|&x| self.str_id(g.sym_name(x)))));
        let l = layout::parse_layout(self.c, g, self.v);
        let (act, act_rows) = l.act_rows(g);
        let (goto, goto_rows) = l.goto_rows(g);
        // The fields of `_Shared`
        let mut shared = Sections::default();
        for x in [act.default_ptr, act.defaults, act.ptr, act.columns] {
            shared.nums(&Nums::of(x));
        }
        shared.signed(act.codes);
        shared.nums(&Nums::of(goto.ptr));
        shared.nums(&Nums::of(goto.columns));
        shared.signed(goto.codes);
        l.record_sections(&mut shared, |x| self.str_id(x));
        self.out.push_str(&self.strs_definition());
        self.line(format!("_PROD_SYMS = _load_prod_syms({}, _S)", Self::data(&data, "")));
        self.line("");
        // The tables of each configuration
        let mut configs = Vec::new();
        for (i, (s, (_, t))) in l.configs.iter().zip(&self.v.tables).enumerate() {
            let mut data = Sections::default();
            for x in [&act_rows[i], &s.act_default, &goto_rows[i], &s.kernel, &s.error] {
                data.nums(x);
            }
            let extra = crate::backend::glr_extra(self.c, t);
            data.signed(extra.into_iter().flat_map(|((s, k), codes)| [s as i64, k as i64, codes.len() as i64].into_iter().chain(codes)));
            configs.push(data);
        }
        let load = |data: &str, reducing: &str, shared: &str| format!("_load_tables({}, {}, {}, _S, _PRODS, _TERM_NAMES, _PROD_SYMS, _PREFER, _NT_NAMES, _REPAIR_TERMS, _REPAIR_NTS)", data, reducing, shared);
        if self.c.features.is_empty() {
            self.line(format!("_SHARED = _load_shared({})", Self::data(&shared, "")));
            self.line(format!("_TABLES = {}", load(&Self::data(&configs[0], ""), &l.configs[0].reducing.to_string(), "_SHARED")));
            self.line("");
        } else {
            // Loaded when first used
            self.line(format!("_SHARED_DATA = {}", Self::data(&shared, "")));
            self.line("_SHARED: _Shared | None = None");
            self.line("_TABLE_DATA: tuple[str, ...] = (");
            for data in &configs {
                self.line(format!("    {},", Self::data(data, "    ")));
            }
            self.line(")");
            let reducing: Vec<String> = l.configs.iter().map(|s| s.reducing.to_string()).collect();
            self.line(format!("_REDUCING: tuple[int, ...] = ({})", tuple_body(&reducing)));
            self.line(format!("_TABLES: list[_ParseTables | None] = [None] * {}", configs.len()));
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("_BY_CONFIG: tuple[int, ...] = ({})", tuple_body(&by)));
            self.line("");
            self.line("");
            self.line("def _load_config(i: int) -> _ParseTables:");
            self.line("    global _SHARED");
            self.line("    shared = _SHARED");
            self.line("    if shared is None:");
            self.line("        shared = _SHARED = _load_shared(_SHARED_DATA)");
            self.line(format!("    return {}", load("_TABLE_DATA[i]", "_REDUCING[i]", "shared")));
            self.line("");
            self.line("");
        }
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
                // `{ x }` and `{ [] }` (with no inlined rule, whose action would run first) are done by
                // the runtime, so the parsing loops can run them without a call
                let alt = &self.c.rules[ua.rule].alts[ua.alt];
                if ua.slots.iter().all(|s| matches!(s, SlotSrc::Rhs(_))) {
                    match &alt.action.kind {
                        TExprKind::Var(VarRef::Slot(i)) => {
                            let SlotSrc::Rhs(j) = ua.slots[*i] else { unreachable!() };
                            return if j == 0 { "_m_first".into() } else { format!("_m_pick({})", j) };
                        }
                        TExprKind::List(es) if es.is_empty() => return "_m_empty".into(),
                        _ => {}
                    }
                }
                let name = format!("_a{}", p);
                let rule = &self.c.rules[ua.rule];
                let mut f = FnGen::new(self.c, self.n);
                let r = f.user_action(ua, "__loc".into());
                self.made.extend(f.made.iter().copied());
                f.drop_dead_locs(&r);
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

    /// The setters of the slots of the user types that actions build (`_mk_<class>_<field number>`): an
    /// action builds a value with `object.__new__` and the setters, which is about twice as fast as
    /// calling a frozen dataclass.
    fn makers(&mut self) {
        let c = self.c;
        for (id, k) in self.made.clone() {
            let (cls, fields) = match &c.types.get(id).kind {
                TypeKind::Variant(_) => {
                    let mut fields = Names::ctor_fields(c, id, k);
                    if let Some(lf) = Names::auto_loc(c, id, k) {
                        fields.push(lf);
                    }
                    (self.n.ctor[&(id, k)].clone(), fields)
                }
                TypeKind::Record(_) => (self.n.ty[id.0 as usize].clone(), Names::record_fields(c, id)),
                TypeKind::Pending => unreachable!(),
            };
            let mk = self.n.mk[&(id, k)].clone();
            for (i, f) in fields.iter().enumerate() {
                self.line(format!("{}_{} = _setter({}, {})", mk, i, cls, py_str(f)));
            }
        }
        if !self.made.is_empty() {
            self.line("");
            self.line("");
        }
    }

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        let l = layout::lex_layout(c);
        let mut data = Sections::default();
        l.sections(&mut data);
        data.nums(&Nums::of(l.starts));
        let mut convert = String::from("_CONVERT: dict[int, _Converter] = {\n");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let conv = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "_conv_str".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "_conv_int".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "lambda s, l, x: _float_of_string(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(_)) => unreachable!("rejected"),
                Some(Convert::Extern(i)) => format!("lambda s, l, x: x.{}(s)", self.n.public.externs[i]),
            };
            let _ = writeln!(convert, "    {}: {},  # {}", k + FIRST_TOKEN, conv, tok.display());
        }
        convert.push_str("}\n");
        self.out.push_str(&convert);
        if !c.tokens_vary {
            self.line(format!("_LEX = _load_lexers({}, _CONVERT)[0]", Self::data(&data, "")));
            self.line("");
            self.line("");
            return;
        }
        // One lexer per distinct set of tokens, chosen by the features like the parse tables, and
        // loaded when first used
        self.line(format!("_LEXER_DATA = {}", Self::data(&data, "")));
        self.line("_LEXERS: tuple[_LexTables, ...] | None = None");
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.line(format!("_LEX_BY_CONFIG: tuple[int, ...] = ({})", tuple_body(&by)));
        self.line("");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = self.n.public.feature.iter().zip(&strides).map(|(x, s)| format!("int(features.{}) * {}", x.field, s)).collect();
        self.line(format!("def _lexer(features: {}) -> _LexTables:", self.n.features));
        self.line("    global _LEXERS");
        self.line("    lexers = _LEXERS");
        self.line("    if lexers is None:");
        self.line("        lexers = _LEXERS = _load_lexers(_LEXER_DATA, _CONVERT)");
        self.line(format!("    return lexers[_LEX_BY_CONFIG[{}]]", terms.join(" + ")));
        self.line("");
        self.line("");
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
            "Pos", "Loc", "START_POS", "NO_LOC", "FrozenList", "Map", "SyntaxErrorInfo", "ParseError", "ActionError", "ParseResult", "Token", "TokenKind",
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
        // The levels of the diagnostics, after the features (the checkpoint API runs no checks)
        let start_param = ext_param.clone();
        let level_of = if self.n.levels.is_empty() {
            "None"
        } else {
            ext_param.push_str(&format!("{}levels: {} | None = None", if multi { ", " } else { ", *, " }, self.n.levels));
            all.extend(["Level", "DiagnosticInfo", "Report", "DIAGNOSTICS", "diagnostic_info", &self.n.levels].map(String::from));
            "_level_of(levels)"
        };
        if self.n.levels.is_empty() && c.rules.iter().any(|r| r.check.is_some()) {
            all.extend(["Level", "Report"].map(String::from));
        }
        // The limit of a GLR parser, last: an argument of the parse functions, and of the runtime's
        let mut limit = "";
        if c.glr {
            ext_param.push_str(if ext_param.contains(", *, ") { ", " } else { ", *, " });
            ext_param.push_str("glr_limit: int = _GLR_LIMIT");
            limit = "glr_limit, ";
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
            let base = &self.n.public.starts[k].base;
            // `#[check(f)]`: run `f` on the value; `wrap` / `wrap_result` apply it
            let check = r.check.map(|f| self.n.fun[f].clone());
            let wrap = |e: String| match &check {
                Some(f) => format!("_check({}, {}, {}, {})", f, ext_arg, e, level_of),
                None => e,
            };
            let wrap_result = |e: String| match &check {
                Some(f) => format!("_check_result({}, {}, {}, {})", f, ext_arg, e, level_of),
                None => e,
            };
            if !c.lexers.is_empty() {
                self.line(format!("def parse_{}(text: str{}) -> {}:", base, ext_param, ret));
                self.line(format!("    \"\"\"Parse the whole input as `{}`. Raises ParseError on failure.\"\"\"", r.name));
                self.line(format!(
                    "    return _t.cast({}, {})",
                    py_str(&ret),
                    wrap(format!("{}({}, {}, _lex({}, text, {}), {}{})", run, tables, state, lex, ext_arg, limit, ext_arg))
                ));
                self.line("");
                self.line("");
                self.line(format!("def try_parse_{}(text: str{}) -> ParseResult[{}]:", base, ext_param, ret));
                self.line(format!("    \"\"\"Parse the whole input as `{}` with error recovery. Never raises ParseError.\"\"\"", r.name));
                self.line(format!(
                    "    return _t.cast({}, {})",
                    py_str(&format!("ParseResult[{}]", ret)),
                    wrap_result(format!("{}({}, {}, _lex({}, text, {}), {}{})", run_recover, tables, state, lex, ext_arg, limit, ext_arg))
                ));
                self.line("");
                self.line("");
                all.push(format!("parse_{}", base));
                all.push(format!("try_parse_{}", base));
            }
            self.line(format!("def parse_{}_tokens(tokens: _abc.Iterable[Token]{}) -> {}:", base, ext_param, ret));
            self.line("    \"\"\"Parse a token sequence produced by an external lexer. It must end with EOF (kind 0).\"\"\"");
            self.line(format!("    return _t.cast({}, {})", py_str(&ret), wrap(format!("{}({}, {}, tokens, {}{})", run, tables, state, limit, ext_arg))));
            self.line("");
            self.line("");
            self.line(format!("def try_parse_{}_tokens(tokens: _abc.Iterable[Token]{}) -> ParseResult[{}]:", base, ext_param, ret));
            self.line("    \"\"\"Parse a token sequence with error recovery. Tokens of kind ERROR are reported as errors.\"\"\"");
            self.line(format!(
                "    return _t.cast({}, {})",
                py_str(&format!("ParseResult[{}]", ret)),
                wrap_result(format!("{}({}, {}, tokens, {}{})", run_recover, tables, state, limit, ext_arg))
            ));
            self.line("");
            self.line("");
            all.push(format!("try_parse_{}_tokens", base));
            all.push(format!("parse_{}_tokens", base));
            // `check_<rule>`: the check function on a value of the rule
            if let Some(f) = &check {
                let xp = if has_ext { ", externs: Externs" } else { "" };
                let lp = if self.n.levels.is_empty() { String::new() } else { format!(", *, levels: {} | None = None", self.n.levels) };
                self.line(format!("def check_{}(value: {}{}{}) -> FrozenList[Report]:", base, py_str(&ret), xp, lp));
                self.line(format!("    \"\"\"What `#[check]` reports on a value of `{}`, in the order it reports it. An error", r.name));
                self.line("    raised in the check function (`fail`) is the last report, an error.\"\"\"");
                self.line(format!("    return _run_check({}, {}, value, {})", f, ext_arg, level_of));
                self.line("");
                self.line("");
                all.push(format!("check_{}", base));
            }
            if !c.glr {
                self.line(format!("def start_{}({}) -> InputNeeded:", base, start_param.trim_start_matches(", ")));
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

/// The names the runtime defines at module level (functions, classes and constants), and the
/// modules it imports.
fn runtime_globals() -> Vec<String> {
    let mut out: Vec<String> = ["_array", "_binascii", "_importlib", "_os", "_sys", "_warnings", "_zlib"].iter().map(|s| s.to_string()).collect();
    for l in RUNTIME.lines() {
        let l = l.strip_prefix("def ").or_else(|| l.strip_prefix("class ")).unwrap_or(l);
        let end = l.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(l.len());
        if end > 0 && !l.starts_with(|c: char| c.is_ascii_digit()) && l[end..].trim_start().starts_with(['(', ':', '=']) {
            out.push(l[..end].to_string());
        }
    }
    out
}

/// Whether Python code mentions an identifier
fn mentions(code: &str, ident: &str) -> bool {
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    code.match_indices(ident).any(|(i, _)| {
        !code[..i].chars().next_back().is_some_and(is_id) && !code[i + ident.len()..].chars().next().is_some_and(is_id)
    })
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

/// Whether a pattern looks into a constructor or an option, which static types do not allow without a cast
fn needs_any(p: &TPat) -> bool {
    match p {
        // (An enum's members have no arguments: at worst, this drops a type nothing needs)
        TPat::Ctor { .. } => true,
        TPat::Some(x) => !matches!(**x, TPat::Wild),
        TPat::As(_, x) => needs_any(x),
        TPat::Tuple(ps) => ps.iter().any(needs_any),
        TPat::Record { fields, .. } => fields.iter().any(needs_any),
        TPat::Cons(h, tl) => needs_any(h) || needs_any(tl),
        _ => false,
    }
}

fn strip_as(p: &TPat) -> &TPat {
    match p {
        TPat::As(_, x) => strip_as(x),
        p => p,
    }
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
    /// Keys of `Names::mk` this action uses
    made: Vec<(TypeId, usize)>,
    /// Whether this is a `fn` body (calls from actions raise the recursion limit, see `_deep`)
    in_fun: bool,
    /// Generate Cython for the extension module rather than Python
    cy: Option<&'a cython::Cython<'a>>,
    /// What a `match` computed once, by expression: `len(_s)`, `_s[0]`, `_s._ctor_` -> variable
    shared: HashMap<String, String>,
}

impl<'a> FnGen<'a> {
    fn new(c: &'a Checked, n: &'a Names) -> Self {
        let mut used: HashSet<String> = n.taken.clone();
        for p in ["__v", "__l", "__loc", "__x", "__r", "_t", "_abc", "_re", "_dc", "_enum"] {
            used.insert(p.into());
        }
        // The runtime's module-level names, which actions and functions call (`_int_of_string`, ...)
        used.extend(runtime_globals());
        FnGen { c, n, lines: vec![], indent: 1, used, scope: vec![], params: vec![], made: vec![], in_fun: false, cy: None, shared: HashMap::new() }
    }

    /// Assign to a new variable (with its type, in Python)
    fn assign(&mut self, var: &str, ty: &Ty, expr: &str) {
        if self.cy.is_some() {
            self.emit(format!("{} = {}", var, expr));
        } else {
            self.emit(format!("{}: {} = {}", var, self.n.ann(ty), expr));
        }
    }

    /// Declare a variable that is assigned later
    fn declare(&mut self, var: &str, ty: &Ty) {
        if self.cy.is_none() {
            self.emit(format!("{}: {}", var, self.n.ann(ty)));
        }
    }

    /// The name of a runtime function or class: `_x` in Python, `x` in the extension
    fn rt(&self, name: &str) -> String {
        if self.cy.is_some() {
            name.trim_start_matches('_').to_string()
        } else {
            name.to_string()
        }
    }

    /// Field `i`, called `name`, of a record
    fn field(&self, v: &str, ty: TypeId, i: usize, name: &str) -> String {
        match self.cy {
            // The class is checked: the value can come from an extern
            Some(cy) if ty != self.c.syntax_error_type => format!("(<{}?>{}).f{}", cy.class((ty, 0)), v, i),
            _ if is_simple(v) => format!("{}.{}", v, name),
            _ => format!("({}).{}", v, name),
        }
    }

    /// A member of an enum
    fn member(&self, ty: TypeId, ctor: usize) -> String {
        let (cls, name) = (&self.n.ty[ty.0 as usize], &self.c.types.ctor(ty, ctor).name);
        match self.cy {
            Some(cy) => format!("K({})", cy.constant(format!("ns[{}].{}", py_str(cls), name))),
            None => format!("{}.{}", cls, name),
        }
    }

    fn emit(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("{}{}", "    ".repeat(self.indent), s.as_ref()));
    }

    fn fresh(&mut self, base: &str) -> String {
        if self.cy.is_some() {
            // The names of the extension module do not start with `u_`
            let base = format!("u_{}", base);
            let cand = (1..).map(|k| if k == 1 { base.clone() } else { format!("{}_{}", base, k) }).find(|x| !self.used.contains(x)).unwrap();
            self.used.insert(cand.clone());
            return cand;
        }
        let mut base = if KEYWORDS.contains(&base) { format!("{}_", base) } else { base.to_string() };
        // `_mk_<C>_<i>` and `_fn_<f>` are module-level names
        if base.starts_with("_mk_") || base.starts_with("_fn_") {
            base = format!("u{}", base);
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

    /// Drop the locations of inlined rules that nothing reads. r: the value of the action
    fn drop_dead_locs(&mut self, r: &str) {
        let dead: Vec<usize> = (0..self.lines.len())
            .filter(|&i| {
                let Some((var, rhs)) = self.lines[i].trim_start().split_once(" = ") else { return false };
                rhs.trim_start_matches('_').starts_with("range_loc(")
                    && !self.lines.iter().enumerate().any(|(j, o)| j != i && mentions(o, var))
                    && !mentions(r, var)
            })
            .collect();
        for i in dead.into_iter().rev() {
            self.lines.remove(i);
        }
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
        self.assign(&t, ty, &expr);
        t
    }

    fn user_action(&mut self, ua: &UserAction, loc: String) -> String {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        let mut slot_locs = Vec::new();
        let cy = self.cy.is_some();
        for (i, src) in ua.slots.iter().enumerate() {
            let item = &alt.items[i];
            match src {
                SlotSrc::Rhs(j) => {
                    let v = if cy { format!("V(a, {})", j) } else { format!("__v[{}]", j) };
                    match &item.binder {
                        Some(b) => {
                            let py = self.fresh(b);
                            self.assign(&py, &item.ty, &v);
                            slots.push(py);
                        }
                        None => slots.push(v),
                    }
                    slot_locs.push(if cy { format!("SYM_LOC(a, {})", j) } else { format!("__l[{}]", j) });
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("_loc");
                    let args = format!("{}, {}, {}", inner.range.0, inner.range.1, loc);
                    self.emit(if cy { format!("{} = range_loc(a, {})", lv, args) } else { format!("{} = _range_loc(__l, {})", lv, args) });
                    let r = self.user_action(inner, lv.clone());
                    let py = self.fresh(item.binder.as_deref().unwrap_or("_inl"));
                    self.assign(&py, &item.ty, &r);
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
        let cy = self.cy;
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(n)) => self.lookup(n),
            // (Not a C integer in Cython: the arithmetic is on Python's)
            TExprKind::Int(n) => match cy {
                Some(cy) => format!("K({})", cy.constant(n.to_string())),
                None => n.to_string(),
            },
            TExprKind::Float(f) => py_float(*f),
            TExprKind::Str(s) => py_str(s),
            TExprKind::Bool(b) => if *b { "True" } else { "False" }.into(),
            TExprKind::Unit => "()".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                let d = c.types.get(*ty);
                if d.is_enum() {
                    return self.member(*ty, *ctor);
                }
                let mut parts: Vec<String> = args.iter().map(|a| self.expr(a, cx)).collect();
                if Names::auto_loc(c, *ty, *ctor).is_some() {
                    parts.push(cx.loc.clone());
                }
                self.make((*ty, *ctor), &self.n.ctor[&(*ty, *ctor)], parts)
            }
            TExprKind::Record { ty, fields } => {
                let parts: Vec<String> = fields.iter().map(|f| self.expr(f, cx)).collect();
                if *ty == c.syntax_error_type {
                    return format!("{}({})", self.n.ty[ty.0 as usize], parts.join(", "));
                }
                self.make((*ty, 0), &self.n.ty[ty.0 as usize], parts)
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                self.field(&v, *ty, *field, &Names::record_fields(c, *ty)[*field])
            }
            TExprKind::Tuple(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                format!("({})", tuple_body(&parts))
            }
            TExprKind::List(es) => {
                let parts: Vec<String> = es.iter().map(|x| self.expr(x, cx)).collect();
                if cy.is_some() {
                    format!("fl_new(a, ({}))", tuple_body(&parts))
                } else if parts.is_empty() {
                    "_NIL".into()
                } else {
                    format!("FrozenList._wrap(({}))", tuple_body(&parts))
                }
            }
            TExprKind::Cons(h, t) => {
                let hv = self.expr(h, cx);
                let tv = self.expr(t, cx);
                if cy.is_some() {
                    return format!("fl_prepend(a, {}, {})", hv, tv);
                }
                format!("({}).prepend({})", tv, hv)
            }
            TExprKind::Append(a, b) => {
                // A list literal gets its type spelled out: mypy infers `[SType(t)]` as a
                // FrozenList[SType], which cannot be added to a FrozenList[Spec]
                let mut operand = |x: &TExpr| match &x.kind {
                    TExprKind::List(es) if cy.is_none() => {
                        let parts: Vec<String> = es.iter().map(|y| self.expr(y, cx)).collect();
                        format!("{}(({}))", self.n.ann(&x.ty), tuple_body(&parts))
                    }
                    _ => self.expr(x, cx),
                };
                let av = operand(a);
                let bv = operand(b);
                if cy.is_some() {
                    return format!("fl_append(a, {}, {})", av, bv);
                }
                format!("({} + {})", av, bv)
            }
            TExprKind::None => "None".into(),
            TExprKind::Some(x) => self.expr(x, cx),
            TExprKind::Call(Callee::Report(l), args) => {
                // The message and the location are evaluated only if the report is kept
                let d = self.expr(&args[0], cx);
                let d = self.name_of(d, &args[0].ty, "_d");
                let lv = self.fresh("_l");
                let rep = if cy.is_some() { "reporter" } else { "__r" };
                let ann = if cy.is_some() { "" } else { ": Level" };
                self.emit(format!("{}{} = {}.level(Level.{}, {})", lv, ann, rep, l.name().to_uppercase(), d));
                self.emit(format!("if {} is not Level.NONE:", lv));
                let (body, _) = self.block(|s| {
                    let m = s.expr(&args[1], cx);
                    let at = s.expr(&args[2], cx);
                    s.emit(format!("{rep}.add({}, {}, {}, {})", lv, d, m, at));
                    String::new()
                });
                self.lines.extend(body);
                "()".into()
            }
            TExprKind::Call(callee, args) => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x, cx)).collect();
                let call = match callee {
                    Callee::Builtin(Builtin::IntOfString) => format!("{}({}, {})", self.rt("_int_of_string"), a[0], cx.loc),
                    Callee::Builtin(Builtin::FloatOfString) => format!("{}({}, {})", self.rt("_float_of_string"), a[0], cx.loc),
                    Callee::Builtin(Builtin::StringOfInt) => format!("str({})", a[0]),
                    Callee::Builtin(Builtin::MapEmpty) => "Map()".to_string(),
                    Callee::Builtin(Builtin::MapGet) => format!("{}.get({})", a[0], a[1]),
                    Callee::Builtin(Builtin::MapSet) => format!("{}.set({}, {})", a[0], a[1], a[2]),
                    Callee::Builtin(Builtin::MapRemove) => format!("{}.remove({})", a[0], a[1]),
                    Callee::Builtin(Builtin::StringConcat) => format!("\"\".join({})", a[0]),
                    Callee::Builtin(Builtin::ListRev) if cy.is_some() => format!("fl_reverse(a, {})", a[0]),
                    Callee::Builtin(Builtin::ListLength) if cy.is_some() => format!("fl_len({})", a[0]),
                    Callee::Builtin(Builtin::Chars) if cy.is_some() => format!("fl_new(a, {})", a[0]),
                    Callee::Builtin(Builtin::ListRev) => format!("FrozenList(reversed({}))", a[0]),
                    Callee::Builtin(Builtin::ListLength) => format!("len({})", a[0]),
                    Callee::Builtin(Builtin::Trace) => a[0].clone(),
                    Callee::Builtin(Builtin::SameStart) => format!("(({}).start == ({}).start)", a[0], a[1]),
                    Callee::Builtin(Builtin::LocOf) => {
                        // The automatic field is `loc_` in constructors with a `loc` field of another type
                        let Ty::Named(id) = &args[0].ty else { unreachable!("loc_of of a non-variant") };
                        let n_ctors = match &c.types.get(*id).kind {
                            TypeKind::Variant(cs) => cs.len(),
                            _ => 0,
                        };
                        let mut renamed: std::collections::BTreeMap<String, Vec<String>> = Default::default();
                        for k in 0..n_ctors {
                            if let Some(l) = Names::auto_loc(c, *id, k).filter(|l| l != "loc") {
                                renamed.entry(l).or_default().push(cy.map_or_else(|| self.n.ctor[&(*id, k)].clone(), |cy| cy.class((*id, k))));
                            }
                        }
                        if renamed.is_empty() {
                            format!("({}).loc", a[0])
                        } else {
                            let v = self.name_of(a[0].clone(), &args[0].ty, "_v");
                            // (The base class then declares no `loc`)
                            let cases: String = renamed.iter().map(|(l, cs)| format!("{}.{} if isinstance({}, ({},)) else ", v, l, v, cs.join(", "))).collect();
                            format!("({}getattr({}, \"loc\"))", cases, v)
                        }
                    }
                    Callee::Builtin(Builtin::Chars) => format!("FrozenList({})", a[0]),
                    Callee::Builtin(Builtin::CharCode) => format!("{}({})", self.rt("_char_code"), a[0]),
                    Callee::Builtin(Builtin::CharOf) => format!("{}({})", self.rt("_char_of"), a[0]),
                    Callee::Extern(i) => format!("{}.{}({})", if cy.is_some() { "(<object>a.externs)" } else { "__x" }, self.n.public.externs[*i], a.join(", ")),
                    Callee::Fun(i) if cy.is_some() => {
                        let rep = if c.funs[*i].reports { ", reporter" } else { "" };
                        format!("fn_{}(a, {}{}{})", i, cx.loc, rep, a.iter().map(|x| format!(", {}", x)).collect::<String>())
                    }
                    Callee::Fun(i) => {
                        let args = format!("{}{}", if c.funs[*i].reports { ", __r" } else { "" }, a.iter().map(|x| format!(", {}", x)).collect::<String>());
                        // Functions recurse as deep as the values they walk: an action calls them with
                        // the recursion limit raised
                        if self.in_fun {
                            format!("{}(__x, {}{})", self.n.fun[*i], cx.loc, args)
                        } else {
                            format!("_deep({}, __x, {}{})", self.n.fun[*i], cx.loc, args)
                        }
                    }
                    Callee::Builtin(Builtin::At) => format!("{}({}, {})", self.rt("_at"), a[1], a[0]),
                    Callee::Op { .. } => unreachable!("refused by `unsupported`"),
                    Callee::Report(_) => unreachable!("reports are generated above"),
                };
                // Hoist fallible calls into statements so they are evaluated left to right
                let t = self.fresh("_c");
                self.assign(&t, &e.ty, &call);
                t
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
                    return format!("({} if {} else {})", tv, cv, fv);
                }
                let r = self.fresh("_r");
                self.declare(&r, &e.ty);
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
                let outer = self.shared.clone();
                let pats: Vec<&TPat> = arms.iter().map(|a| &a.pat).collect();
                let subject = self.subject(scrut, &pats, cx);
                let r = self.fresh("_r");
                self.declare(&r, &e.ty);
                self.arms(&subject, &assign_arms(arms, &r), cx);
                self.shared = outer;
                r
            }
            TExprKind::Binary(op, a, b) => {
                let av = self.expr(a, cx);
                match op {
                    BinOp::Eq | BinOp::Ne => {
                        let bv = self.expr(b, cx);
                        format!("({} {} {})", av, if *op == BinOp::Eq { "==" } else { "!=" }, bv)
                    }
                    BinOp::Add | BinOp::Sub | BinOp::Mul => {
                        let bv = self.expr(b, cx);
                        format!("{}({} {} {})", self.rt("_i64"), av, op.spelling(), bv)
                    }
                    BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr => {
                        let bv = self.expr(b, cx);
                        let f = match op {
                            BinOp::Div => "_int_div",
                            BinOp::Rem => "_int_rem",
                            BinOp::Shl => "_int_shl",
                            _ => "_int_shr",
                        };
                        format!("{}({}, {}, {})", self.rt(f), av, bv, cx.loc)
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let bv = self.expr(b, cx);
                        format!("({} {} {})", av, op.spelling(), bv)
                    }
                    BinOp::And | BinOp::Or => {
                        let (bb, bv) = self.block(|s| s.expr(b, cx));
                        let pyop = if *op == BinOp::And { "and" } else { "or" };
                        if bb.is_empty() {
                            return format!("({} {} {})", av, pyop, bv);
                        }
                        // If the right operand needs statements, express short-circuiting with if
                        let r = self.fresh("_r");
                        self.assign(&r, &Ty::Bool, &av);
                        self.emit(format!("if {}{}:", if *op == BinOp::And { "" } else { "not " }, r));
                        self.lines.extend(bb);
                        self.indent += 1;
                        self.emit(format!("{} = {}", r, bv));
                        self.indent -= 1;
                        r
                    }
                }
            }
            TExprKind::Unary(op, a) => {
                let v = self.expr(a, cx);
                if *op == UnOp::Neg { format!("{}(-{})", self.rt("_i64"), v) } else { format!("(~{})", v) }
            }
            TExprKind::Not(a) => {
                let v = self.expr(a, cx);
                format!("(not {})", v)
            }
            TExprKind::Fail(msg, at) => {
                let m = self.expr(msg, cx);
                let at = self.expr(at, cx);
                self.emit(format!("raise {}({}, {})", if cy.is_some() { "ActionError_" } else { "_ActionError" }, m, at));
                "None".into()
            }
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// Evaluate the scrutinee of a `match`: the expressions the patterns look at, with their types (the
    /// components of a tuple that no arm needs whole, or one expression). What several arms test is
    /// computed once (`shared`).
    fn subject(&mut self, scrut: &TExpr, arms: &[&TPat], cx: &Ctx) -> Vec<(String, Ty)> {
        if self.cy.is_some() {
            let v = self.expr(scrut, cx);
            let t = self.fresh("_s");
            self.assign(&t, &scrut.ty, &v);
            return vec![(t, scrut.ty.clone())];
        }
        let columns: Vec<(&TExpr, Vec<&TPat>)> = match &scrut.kind {
            TExprKind::Tuple(es) if arms.iter().all(|p| matches!(p, TPat::Tuple(_) | TPat::Wild)) => {
                let column = |i: usize| arms.iter().filter_map(move |p| if let TPat::Tuple(ps) = p { Some(&ps[i]) } else { None }).collect();
                es.iter().enumerate().map(|(i, e)| (e, column(i))).collect()
            }
            _ => vec![(scrut, arms.to_vec())],
        };
        let values: Vec<String> = columns.iter().map(|(e, _)| self.expr(e, cx)).collect();
        let mut out = Vec::new();
        for (v, (e, pats)) in values.iter().zip(&columns) {
            let t = if pats.iter().any(|p| needs_any(p)) { self.any(v, "_s") } else { self.name_of(v.clone(), &e.ty, "_s") };
            self.share(&t, pats);
            out.push((t, e.ty.clone()));
        }
        out
    }

    /// Compute once what several of the patterns test of the variable v
    fn share(&mut self, v: &str, pats: &[&TPat]) {
        let pats: Vec<&TPat> = pats.iter().map(|p| strip_as(p)).collect();
        let heads: Vec<&TPat> = pats.iter().filter_map(|p| if let TPat::Cons(h, _) = p { Some(strip_as(h)) } else { None }).collect();
        let lists = heads.len() + pats.iter().filter(|p| matches!(p, TPat::Nil)).count();
        let is_ctor = |p: &&TPat| matches!(p, TPat::Ctor { ty, .. } if !self.c.types.get(*ty).is_enum());
        if lists >= 2 {
            let n = self.compute(format!("len({})", v), "_n", "int", "");
            if heads.iter().filter(|p| !matches!(p, TPat::Wild)).count() >= 2 {
                let of_ctors = heads.iter().filter(|p| is_ctor(p)).count() >= 2;
                let nonempty = format!(" if {} else None", n);
                let h = self.compute(format!("{}[0]", v), "_h", "_t.Any", &nonempty);
                if of_ctors {
                    self.compute(format!("{}._ctor_", h), "_k", "_t.Any", &nonempty);
                }
            }
        }
        let optional = pats.iter().any(|p| matches!(p, TPat::None | TPat::Some(_)));
        let ctors = pats.iter().map(|p| if let TPat::Some(x) = p { strip_as(x) } else { p }).filter(|p| is_ctor(p)).count();
        if ctors >= 2 {
            let none = if optional { format!(" if {} is not None else None", v) } else { String::new() };
            self.compute(format!("{}._ctor_", v), "_k", "_t.Any", &none);
        }
    }

    /// The variable that holds e, assigned here (with a condition) unless an enclosing `match` did
    fn compute(&mut self, e: String, base: &str, ty: &str, cond: &str) -> String {
        if let Some(v) = self.shared.get(&e) {
            return v.clone();
        }
        let v = self.fresh(base);
        self.emit(format!("{}: {} = {}{}", v, ty, e, cond));
        self.shared.insert(e, v.clone());
        v
    }

    /// The variable that holds an expression, or the expression
    fn shared(&self, e: String) -> String {
        self.shared.get(&e).cloned().unwrap_or(e)
    }

    /// Assign to a new variable without a static type: patterns look into it without casts, which are calls
    fn any(&mut self, v: &str, base: &str) -> String {
        let t = self.fresh(base);
        self.emit(if self.cy.is_some() { format!("{} = {}", t, v) } else { format!("{}: _t.Any = {}", t, v) });
        t
    }

    /// [`FnGen::pat`] for an arm of a `match` (see `subject`)
    fn arm(&mut self, p: &TPat, subject: &[(String, Ty)], conds: &mut Vec<String>, binds: &mut Vec<(String, String, Ty)>) {
        match (p, subject) {
            (_, [(v, ty)]) => self.pat(p, v, ty, conds, binds),
            (TPat::Tuple(ps), _) => {
                for (p, (v, ty)) in ps.iter().zip(subject) {
                    self.pat(p, v, ty, conds, binds);
                }
            }
            _ => {}
        }
    }

    /// Evaluate `e1` and bind the variables of `p` to its parts, for `let p = e1 in ...`
    fn bind_let(&mut self, p: &TPat, e1: &TExpr, cx: &Ctx) {
        let v = self.expr(e1, cx);
        let v = if needs_any(p) { self.any(&v, "_t") } else { self.name_of(v, &e1.ty, "_t") };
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
                self.leave(&r);
            }
            Tail::Again(args) => {
                // All arguments are evaluated before the first parameter changes
                let new: Vec<String> = args.iter().map(|(_, e)| self.expr(e, cx)).collect();
                let params: Vec<&str> = args.iter().map(|(i, _)| self.params[*i].as_str()).collect();
                if !args.is_empty() {
                    self.emit(format!("{} = {}", params.join(", "), new.join(", ")));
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
                self.emit(format!("if {}:", cv));
                self.indent += 1;
                self.tail(t, cx);
                self.indent -= 1;
                self.emit("else:");
                self.indent += 1;
                self.tail(f, cx);
                self.indent -= 1;
            }
            Tail::Match(scrut, arms) => {
                let outer = self.shared.clone();
                let pats: Vec<&TPat> = arms.iter().map(|a| &a.pat).collect();
                let subject = self.subject(scrut, &pats, cx);
                self.arms(&subject, &tail_arms(arms), cx);
                self.shared = outer;
            }
        }
    }

    /// Return from a function
    fn leave(&mut self, r: &str) {
        if self.cy.is_some() {
            // (After an exception the whole action is over, and the depth with it)
            self.emit(format!("result = {}", r));
            self.emit("a.depth -= 1");
            self.emit("return result");
        } else {
            self.emit(format!("return {}", r));
        }
    }

    /// The body of a function
    fn fun_body(&mut self, fd: &FunInfo, cx: &Ctx) {
        match &fd.looped {
            Some(l) => {
                self.emit("while True:");
                self.indent += 1;
                self.tail(&l.body, cx);
                self.indent -= 1;
            }
            None => {
                let r = self.expr(&fd.body, cx);
                self.leave(&r);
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

    /// The arms of a `match`
    fn arms(&mut self, subject: &[(String, Ty)], arms: &[Arm], cx: &Ctx) {
        if arms.iter().any(|a| a.guard.is_some()) {
            return self.guarded_match(subject, arms, cx);
        }
        let mut first = true;
        let mut closed = false;
        let shared = self.shared.clone();
        for arm in arms {
            self.shared.clone_from(&shared); // without what the arm before computed
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.arm(arm.pat, subject, &mut conds, &mut binds);
            let depth = self.scope.len();
            let catch_all = conds.is_empty();
            if catch_all && first {
                self.bind(binds);
                self.body(arm.body, cx);
            } else {
                let head = if catch_all {
                    "else:".to_string()
                } else {
                    format!("{} {}:", if first { "if" } else { "elif" }, conds.join(" and "))
                };
                self.emit(head);
                self.indent += 1;
                self.bind(binds);
                self.body(arm.body, cx);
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
            self.emit(format!("raise {}()", self.rt("_Unreachable")));
            self.indent -= 1;
        }
    }

    /// A `match` with guards: the arms are tried in a loop that the arm taken leaves with `break`
    /// (an arm whose guard is false falls through to the next one). In tail position, the arm taken
    /// leaves the function or starts it again, and there is no loop (`continue` is for the
    /// function's).
    fn guarded_match(&mut self, subject: &[(String, Ty)], arms: &[Arm], cx: &Ctx) {
        let tail = arms.iter().all(|a| a.body.is_tail());
        if !tail {
            self.emit("while True:");
            self.indent += 1;
        }
        let mut closed = false;
        let shared = self.shared.clone();
        for arm in arms {
            self.shared.clone_from(&shared);
            let mut conds = Vec::new();
            let mut binds = Vec::new();
            self.arm(arm.pat, subject, &mut conds, &mut binds);
            let depth = self.scope.len();
            let opened = !conds.is_empty();
            if opened {
                self.emit(format!("if {}:", conds.join(" and ")));
                self.indent += 1;
            }
            self.bind(binds);
            if let Some(g) = arm.guard {
                let gv = self.expr(g, cx);
                self.emit(format!("if {}:", gv));
                self.indent += 1;
            }
            self.body(arm.body, cx);
            if !tail {
                self.emit("break");
            }
            if arm.guard.is_some() {
                self.indent -= 1;
            }
            if opened {
                self.indent -= 1;
            }
            self.scope.truncate(depth);
            if !opened && arm.guard.is_none() {
                closed = true;
                break;
            }
        }
        if !closed {
            self.emit(format!("raise {}()", self.rt("_Unreachable")));
        }
        if !tail {
            self.indent -= 1;
        }
    }

    /// Build a value of a user type, setting its slots directly (see `Emitter::makers`)
    fn make(&mut self, key: (TypeId, usize), cls: &str, fields: Vec<String>) -> String {
        if let Some(cy) = self.cy {
            return cy.node(key, &fields);
        }
        self.made.push(key);
        let o = self.fresh("_o");
        self.emit(format!("{}: {} = _onew({})", o, cls, cls));
        for (i, f) in fields.iter().enumerate() {
            self.emit(format!("{}_{}({}, {})", self.n.mk[&key], i, o, f));
        }
        o
    }

    fn bind(&mut self, binds: Vec<(String, String, Ty)>) {
        for (user, acc, ty) in binds {
            let py = self.fresh(&user);
            self.assign(&py, &ty, &acc);
            self.scope.push((user, py));
        }
    }

    /// Turn a pattern into conditions and bindings. Conditions are ordered for short-circuit evaluation.
    fn pat(&mut self, p: &TPat, acc: &str, ty: &Ty, conds: &mut Vec<String>, binds: &mut Vec<(String, String, Ty)>) {
        let c = self.c;
        let cy = self.cy;
        match p {
            TPat::Wild | TPat::Unit => {}
            TPat::Var(x) => binds.push((x.clone(), acc.to_string(), ty.clone())),
            TPat::As(x, inner) => {
                binds.push((x.clone(), acc.to_string(), ty.clone()));
                self.pat(inner, acc, ty, conds, binds);
            }
            TPat::Int(n) if cy.is_some() => {
                let n = self.expr(&TExpr { kind: TExprKind::Int(*n), ty: Ty::Int, span: Default::default() }, &Ctx { slots: vec![], slot_locs: vec![], loc: String::new() });
                conds.push(format!("{} == {}", acc, n));
            }
            TPat::Int(n) => conds.push(format!("{} == {}", acc, n)),
            TPat::Str(s) => conds.push(format!("{} == {}", acc, py_str(s))),
            TPat::Bool(b) => conds.push(format!("{} is {}", acc, if *b { "True" } else { "False" })),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                for (i, (p, t)) in ps.iter().zip(ts).enumerate() {
                    let part = if cy.is_some() { format!("item({}, {})", acc, i) } else { format!("{}[{}]", acc, i) };
                    self.pat(p, &part, t, conds, binds);
                }
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                let d = c.types.get(*tid);
                if d.is_enum() {
                    conds.push(format!("{} is {}", acc, self.member(*tid, *ctor)));
                    return;
                }
                let cls = &cy.map_or_else(|| self.n.ctor[&(*tid, *ctor)].clone(), |cy| cy.class((*tid, *ctor)));
                conds.push(if cy.is_some() { format!("isinstance({}, {})", acc, cls) } else { format!("{} is {}", self.shared(format!("{}._ctor_", acc)), cls) });
                let fields = Names::ctor_fields(c, *tid, *ctor);
                let tys = c.types.ctor(*tid, *ctor).payload.tys();
                for (i, ((p, f), t)) in args.iter().zip(&fields).zip(&tys).enumerate() {
                    if matches!(p, TPat::Wild) {
                        continue;
                    }
                    let part = if cy.is_some() { format!("(<{}>{}).f{}", cls, acc, i) } else { format!("{}.{}", acc, f) };
                    self.pat(p, &part, t, conds, binds);
                }
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                for (i, ((p, f), t)) in fields.iter().zip(&names).zip(&tys).enumerate() {
                    self.pat(p, &self.field(acc, *tid, i, f), t, conds, binds);
                }
            }
            TPat::Nil | TPat::Cons(..) => {
                // `[a, b, ..rest]`: one test of the length, elements by index, and the rest
                let Ty::List(et) = ty else { unreachable!() };
                let mut heads = Vec::new();
                let mut rest = p;
                while let TPat::Cons(h, tl) = rest {
                    heads.push(&**h);
                    rest = tl;
                }
                let k = heads.len();
                let len = if cy.is_some() { format!("fl_len({})", acc) } else { self.shared(format!("len({})", acc)) };
                let nil = matches!(rest, TPat::Nil);
                // (Several arms test the class of the first element, which is None for an empty list)
                let implied = !nil && k == 1 && matches!(strip_as(heads[0]), TPat::Ctor { .. }) && self.shared.contains_key(&format!("{}._ctor_", self.shared(format!("{}[0]", acc))));
                if !implied {
                    conds.push(if nil { format!("{} == {}", len, k) } else { format!("{} > {}", len, k - 1) });
                }
                for (i, h) in heads.into_iter().enumerate() {
                    let part = if cy.is_some() { format!("fl_at({}, {})", acc, i) } else { self.shared(format!("{}[{}]", acc, i)) };
                    self.pat(h, &part, et, conds, binds);
                }
                if !nil {
                    let tail = match k {
                        _ if cy.is_some() => format!("fl_rest(a, {}, {})", acc, k),
                        1 => format!("_rest({})", acc),
                        _ => format!("{}[{}:]", acc, k),
                    };
                    self.pat(rest, &tail, ty, conds, binds);
                }
            }
            TPat::None => conds.push(format!("{} is None", acc)),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                conds.push(format!("{} is not None", acc));
                self.pat(inner, acc, it, conds, binds);
            }
        }
    }
}
