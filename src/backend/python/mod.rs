//! Code generation for Python (3.10+).
//!
//! Emits a single .py file containing the runtime, AST types, lexer DFA, LR table, semantic actions,
//! and the public API (`parse_<start>`, `tokenize`, `start_<start>`, `to_sexp`).

use super::layout::{self, Nums, Sections};
use super::{camel_case, snake_case, OutputFile};
use crate::elab::types::{Builtin, Payload, TypeKind};
use crate::emit::Program;
use crate::elab::{Checked, Convert};
use crate::grammar::{Grammar, Variants};
use std::collections::HashMap;
use std::fmt::Write;

mod body;
pub mod style;
mod types;

pub use body::{CYTHON, POLICY};
use types::{beside, Cx, BUILTINS};

mod cython;
mod host;
mod plain;
pub(crate) mod deflate;

const RUNTIME: &str = include_str!("runtime.py");
const STRINGS: &str = include_str!("strings.py");
/// The class for options in options
const SOME: &str = include_str!("some.py");

pub(super) const KEYWORDS: &[&str] = &[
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
    "StackElement", "LrItem", "ActionError", "Level", "DiagnosticInfo", "Report", "DIAGNOSTICS", "Map",
    "tokenize", "to_sexp", "diagnostic_info", "LOCALES", "initial_states",
];

/// Options of the Python generator (`polypact build -t python --opt style=plain`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PythonOptions {
    /// A module for compilers of a typed subset of Python (docs/DESIGN.md §6.3)
    pub plain: bool,
}

impl PythonOptions {
    /// Set an option from `--opt key=value`
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match (key, value) {
            ("style", "full") => self.plain = false,
            ("style", "plain") => self.plain = true,
            ("style", v) => return Err(format!("unknown value `{}` for the Python option `style` (full or plain)", v)),
            (k, _) => return Err(format!("unknown Python option `{}` (the options are: style=full|plain, module=<name>)", k)),
        }
        Ok(())
    }
}

pub use plain::{generate as generate_plain, unsupported as plain_unsupported};

/// There is nothing in a spec that Python cannot have, other than effects
pub fn unsupported(_c: &Checked, _g: &Grammar) -> Vec<String> {
    vec![]
}

/// The names and the lowered code
fn program<'a>(c: &'a Checked, g: &'a Grammar) -> Program<'a> {
    let p = Program::new(c, g, &style::PythonStyle { some: false, plain: false });
    if types::has_some(&p) {
        // The runtime then has a public class of that name
        return Program::new(c, g, &style::PythonStyle { some: true, plain: false });
    }
    p
}

/// The same with the names of the types that the host has (`--types`)
fn with_hosts<'a>(c: &'a Checked, g: &'a Grammar) -> (Program<'a>, crate::backend::host::Hosts) {
    let mut p = program(c, g);
    let hosts = host::hosts(c);
    host::apply(&hosts, &mut p.names);
    (p, hosts)
}

pub use host::problems as host_problems;

/// The module
fn module(c: &Checked) -> String {
    c.output.module.clone().unwrap_or_else(|| {
        let name = snake_case(&c.name);
        if module_ok(&name) { name } else { format!("{}_", name) }
    })
}

/// The modules that the parser needs, those that these need, and those built into the interpreter, which it finds
/// before any file. A parser with such a name is not found, or keeps itself from being imported
const NEEDED_MODULES: &[&str] = &[
    "abc", "array", "ast", "atexit", "binascii", "builtins", "cmath", "codecs", "collections", "contextlib", "copy", "copyreg", "dataclasses",
    "dis", "encodings", "enum", "errno", "faulthandler", "fcntl", "functools", "gc", "genericpath", "grp", "importlib", "inspect", "io",
    "itertools", "keyword", "linecache", "marshal", "math", "mmap", "msvcrt", "nt", "ntpath", "opcode", "operator", "os", "posix", "posixpath",
    "pwd", "pyexpat", "re", "reprlib", "select", "site", "stat", "sys", "syslog", "time", "token", "tokenize", "types", "typing", "unicodedata",
    "warnings", "weakref", "winreg", "zipimport", "zlib",
];

/// Whether the module of a parser can have the name: no keyword, and no module that Python or the parser needs
pub fn module_ok(name: &str) -> bool {
    !KEYWORDS.contains(&name) && !NEEDED_MODULES.contains(&name)
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let (p, hosts) = with_hosts(c, g);
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    let mut x = Cx::new(&p);
    x.taken.extend((0..hosts.modules.len()).map(host::alias));
    x.hosts = hosts;
    let mut e = Emitter { dialects, c, g, v, x: &x, n: &p.names, out: String::new(), strs: Vec::new(), str_index: HashMap::new() };
    e.emit_all();
    OutputFile { path: format!("{}.py", module(c)), contents: e.out }
}

/// The Cython source of the extension module that a module `generate` writes uses when it is built beside
/// it (`cythonize -i _polypact_<module>.pyx`): typed AST classes, and the lexer, the parsing loop, the
/// actions and the functions in C.
pub fn generate_cython(c: &Checked, g: &Grammar) -> OutputFile {
    let p = program(c, g);
    let (contents, _) = cython::generate(&Cx::new(&p));
    OutputFile { path: format!("{}.pyx", cython::extension(c)), contents }
}

// ---------------- Names ----------------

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

/// A field or method. Not a name that a dataclass, `object` or the runtime uses, nor `__x`, which
/// Python renames in a class
fn field(name: &str) -> String {
    let mut f = name.to_string();
    while KEYWORDS.contains(&f.as_str()) || SPECIAL.contains(&f.as_str()) || (f.starts_with("__") && !f.ends_with("__")) {
        f.push('_');
    }
    f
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

// ---------------- Whole file ----------------

struct Emitter<'a> {
    /// If a parser tries other configurations after a syntax error
    dialects: Option<crate::grammar::dialects::Dialects>,
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    x: &'a Cx<'a>,
    n: &'a crate::emit::Names,
    out: String,
    /// The strings the tables refer to (`_S`). The tables are ints, stored compressed (see `data`)
    strs: Vec<String>,
    str_index: HashMap<String, usize>,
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

    /// Whether a class has members with the names of these built-in types (see `beside`)
    fn hides(&self, builtins: &[&str]) -> bool {
        let c = self.c;
        let fields = c.types.decls.iter().flat_map(|d| match &d.kind {
            TypeKind::Record(fs) => fs.iter().collect(),
            TypeKind::Variant(cs) => cs.iter().flat_map(|k| if let Payload::Record(fs) = &k.payload { &fs[..] } else { &[] }).collect::<Vec<_>>(),
            TypeKind::Pending => vec![],
        });
        let members = fields.map(|f| &f.name).chain(c.externs.iter().map(|x| &x.name)).chain(c.features.iter().map(|f| &f.name));
        let hides = members.chain(&self.n.level_fields).any(|m| builtins.contains(&m.as_str()));
        hides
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
        if self.hides(BUILTINS) {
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
        self.out.push_str(&host::imports(&self.x.hosts));
        self.line("");
        self.line("");
        let (_, abi) = cython::generate(self.x);
        self.locales();
        let runtime = crate::backend::runtime_for(RUNTIME, c, self.dialects.is_some()).replace("@ABI@", &abi).replace("@EXTENSION@", &cython::extension(c));
        self.out.push_str(&host::runtime(&self.x.hosts, runtime));
        self.line("");
        self.line("");
        if self.x.p.code.uses_strings() {
            self.out.push_str(STRINGS);
            self.line("");
            self.line("");
        }
        if self.x.has_some {
            self.out.push_str(SOME);
            self.line("");
            self.line("");
        }
        self.token_kinds();
        self.types();
        self.out.push_str(&host::conversions(&self.x.hosts, c));
        self.line("# From here on the names above stand for the compiled classes, if there are any");
        self.line("if _SPEEDUPS is not None:");
        self.line("    _SPEEDUPS.classes()");
        self.line("");
        self.line("");
        self.externs();
        self.features();
        self.states();
        self.levels();
        self.actions_and_tables();
        self.lexer();
        self.dialects();
        self.sexp();
        self.api();
    }

    fn token_kinds(&mut self) {
        self.line("class TokenKind(_enum.IntEnum):");
        for (i, name) in self.n.terminals.iter().enumerate() {
            let disp = crate::backend::kind_name(self.g, self.c, i);
            self.line(format!("    {} = {}  # {}", name, i, disp));
        }
        self.line("");
        self.line("");
    }

    /// `DIAGNOSTICS`, the table of the spec's `diagnostic` declarations, `diagnostic_info`, which
    /// looks a value up in it, and `Levels`, the levels the parse functions report diagnostics at
    /// instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        let ann = &self.n.types[dt.0 as usize];
        self.line("DIAGNOSTICS: tuple[DiagnosticInfo, ...] = (");
        for d in &c.diagnostics {
            self.line(format!("    DiagnosticInfo({}, {}),", d.code.as_deref().map_or("None".to_string(), py_str), py_str(&d.kebab())));
        }
        self.line(")");
        self.line("\"\"\"The spec's `diagnostic` declarations, in order.\"\"\"");
        self.line("");
        let idx: Vec<String> = c.diagnostics.iter().enumerate().map(|(i, d)| format!("{}: {}", ann.ctors[d.ctor].name, i)).collect();
        self.line(format!("_DIAG_INDEX: dict[type, int] = {{{}}}", idx.join(", ")));
        self.line("");
        self.line("");
        self.line(format!("def diagnostic_info(d: {}) -> DiagnosticInfo:", ann.name));
        self.line("    \"\"\"The declaration of a diagnostic: its code and name.\"\"\"");
        self.line("    return DIAGNOSTICS[_DIAG_INDEX[type(d)]]");
        self.line("");
        self.line("");
        let fields = self.n.level_fields.clone();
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
        for (f, x) in c.features.iter().zip(&self.n.feature) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("class {}(_enum.IntEnum):", x.ty));
            self.line(format!("    \"\"\"Values of feature `{}`, the default first.\"\"\"", f.name));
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
        let fields: Vec<String> = self.n.feature.iter().map(|x| x.field.clone()).collect();
        for (f, x) in c.features.iter().zip(&self.n.feature) {
            if f.is_bool() {
                self.line(format!("    {}: {} = False", x.field, beside("bool", &fields)));
            } else {
                self.line(format!("    {}: {} = {}.{}", x.field, x.ty, x.ty, x.values[0]));
            }
        }
        self.line("");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = self.n.feature.iter().zip(&strides).map(|(x, s)| format!("int(features.{}) * {}", x.field, s)).collect();
        // Tables are loaded when first used
        self.line(format!("def _tables(features: {}) -> \"_ParseTables\":", cls));
        if self.dialects.is_some() {
            self.line("    return _config_tables(_config(features))");
            self.line("");
            self.line("");
            self.line(format!("def _config(features: {}) -> int:", cls));
            self.line(format!("    return {}", terms.join(" + ")));
            self.line("");
            self.line("");
            self.line("def _config_tables(config: int) -> \"_ParseTables\":");
            self.line("    i = _BY_CONFIG[config]");
        } else {
            self.line(format!("    i = _BY_CONFIG[{}]", terms.join(" + ")));
        }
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
        let names = &self.n.externs;
        for (x, name) in self.x.p.code.externs.iter().zip(names) {
            let params: Vec<String> = x.params.iter().enumerate().map(|(i, p)| format!("a{}: {}", i, self.x.ann_beside(*p, names))).collect();
            self.line(format!("    def {}(self, {}) -> {}: ...", name, params.join(", "), self.x.ann_beside(x.ret, names)));
        }
        self.line("");
        self.line("");
    }

    /// The class of the handlers' states, and the function for the initial ones
    fn states(&mut self) {
        if !self.c.has_effects() {
            return;
        }
        let (x, n) = (self.x, self.n);
        let handlers = &x.p.code.handlers;
        if handlers.is_empty() {
            self.line("class _States(_t.NamedTuple):");
            self.line("    pass");
            self.line("");
            self.line("");
            return;
        }
        self.line(format!("class {}(_t.NamedTuple):", n.states));
        self.line("    \"\"\"The states of the handlers. initial_states gives those that the spec starts with, and `_replace`");
        self.line("    a copy with others.\"\"\"");
        self.line("");
        for (h, f) in handlers.iter().zip(&n.state) {
            self.line(format!("    # The state of handler `{}`", h.name));
            self.line(format!("    {}: {}", f, x.ann_beside(h.state, &n.state)));
        }
        self.line("");
        self.line("");
        self.line(format!("_States = {}", n.states));
        self.line("");
        self.line("");
        let ext = !self.c.externs.is_empty();
        self.line(format!("def initial_states({}) -> {}:", if ext { "externs: Externs" } else { "" }, n.states));
        self.line("    \"\"\"The states of the handlers that the spec starts with.\"\"\"");
        let call = |f: &crate::ir::code::Handler| {
            let s = body::shape(x, f.init);
            let args = [s.externs.then_some("externs"), s.loc.then_some("NO_LOC")].into_iter().flatten().collect::<Vec<_>>().join(", ");
            if x.deep[f.init.index()] { format!("_deep({}{}{})", x.fun(f.init), if args.is_empty() { "" } else { ", " }, args) } else { format!("{}({})", x.fun(f.init), args) }
        };
        let all: Vec<String> = handlers.iter().map(call).collect();
        let fails = handlers.iter().any(|h| x.p.code.fun(h.init).flags.fails != crate::ir::code::When::Never);
        if fails {
            self.line("    try:");
            self.line(format!("        return {}({})", n.states, all.join(", ")));
            self.line(if ext { "    except (ActionError, _ActionError) as e:" } else { "    except _ActionError as e:" });
            self.line("        raise ParseError([_action_error(e, NO_LOC)]) from None");
        } else {
            self.line(format!("    return {}({})", n.states, all.join(", ")));
        }
        self.line("");
        self.line("");
    }

    fn actions_and_tables(&mut self) {
        body::functions(self.x, &mut self.out);
        body::tokens(self.x, &mut self.out);
        let fns = body::actions(self.x, &mut self.out);
        if self.c.has_effects() {
            body::guards(self.x, &mut self.out);
        }
        self.makers();
        let g = self.g;
        // Shared by every configuration
        self.line("_PRODS: tuple[_Prod, ...] = (");
        for (p, f) in fns.iter().enumerate() {
            let pr = &g.prods[p];
            let nesting = self.x.p.nesting[p].as_ref().map_or("None".to_string(), |d| {
                let of: Vec<String> = d.of.iter().map(|&j| format!("{}", j as i64 - pr.rhs.len() as i64)).collect();
                format!("({}, ({}))", usize::from(d.adds), tuple_body(&of))
            });
            self.line(format!("    ({}, {}, {}, {}),  # {}", pr.lhs, pr.rhs.len(), f, nesting, g.show_prod(p, None)));
        }
        self.line(")");
        self.line("if _SPEEDUPS is not None:");
        self.line("    _PRODS = _SPEEDUPS.functions(_PRODS)");
        self.line("");
        let names: Vec<String> = (0..g.terminals.len()).map(|i| if i == 0 { py_str("end of input") } else { py_str(g.terminals[i].shown()) }).collect();
        self.line(format!("_TERM_NAMES: tuple[str, ...] = ({},)", names.join(", ")));
        self.line("");
        let prefer: Vec<String> = g.prods.iter().map(|p| py_bool(p.prefer).to_string()).collect();
        self.line(format!("_PREFER: tuple[bool, ...] = ({})", tuple_body(&prefer)));
        self.line("");
        let ntn: Vec<String> = crate::backend::nonterm_names(self.c, g).iter().map(|x| py_str(x)).collect();
        self.line(format!("_NT_NAMES: tuple[str, ...] = ({})", tuple_body(&ntn)));
        self.line("");
        let r = crate::backend::repair_tables(self.c, g);
        let terms: Vec<String> = r.terms.iter().map(|x| x.to_string()).collect();
        self.line(format!("_REPAIR_TERMS: tuple[int, ...] = ({})", tuple_body(&terms)));
        let nts: Vec<String> = r.nts.iter().map(|(n, p)| format!("({}, {})", n, p)).collect();
        self.line(format!("_REPAIR_NTS: tuple[tuple[int, int], ...] = ({})", tuple_body(&nts)));
        self.line(format!("_REPAIR: tuple[bool, bool, tuple[int, ...]] = ({}, {}, ({}))", py_bool(r.keep), py_bool(r.recovers), tuple_body(&r.brackets.iter().map(|x| x.to_string()).collect::<Vec<_>>())));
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
            if self.c.has_effects() {
                data.nums(&l.classify.rows[i]);
                data.nums(&l.classify.steps);
            }
            configs.push(data);
        }
        let fx = self.c.has_effects();
        if fx {
            let k = &l.classify;
            let bases: Vec<String> = k.bases.iter().enumerate().filter(|(_, b)| **b > 0).map(|(t, b)| format!("{}: {}", t, b - 1)).collect();
            let hidden: Vec<String> = k.hidden.iter().map(|(h, b)| format!("{}: {}", h, b)).collect();
            self.line(format!("_BASES: dict[int, int] = {{{}}}", bases.join(", ")));
            self.line(format!("_HIDDEN: dict[int, int] = {{{}}}", hidden.join(", ")));
            self.line("");
        }
        let load = |data: &str, reducing: &str, shared: &str| format!("_load_tables({}, {}, {}, _S, _PRODS, _TERM_NAMES, _PROD_SYMS, _PREFER, _NT_NAMES, _REPAIR_TERMS, _REPAIR_NTS, *_REPAIR{})", data, reducing, shared, if fx { ", _BASES, _HIDDEN, _guard" } else { "" });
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

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        let l = layout::lex_layout(c, self.dialects.as_ref());
        let mut data = Sections::default();
        l.sections(&mut data);
        data.nums(&Nums::of(l.starts));
        let mut modes = String::new();
        if !c.kept.is_empty() {
            let _ = write!(modes, ", {}", self.g.terminals.len());
        }
        if c.uses_contexts() {
            let special: Vec<String> = l.special.iter().map(|s| format!("({}, {}, {})", s.kind, s.convert, s.step)).collect();
            let names: Vec<String> = l.context_names.iter().map(|n| py_str(n)).collect();
            let starts: Vec<String> = l.context_starts.iter().map(|x| format!("({})", tuple_body(&x.iter().map(|s| s.to_string()).collect::<Vec<_>>()))).collect();
            let _ = write!(modes, ", {}, ({}), ({}), ({})", l.special_from, tuple_body(&special), tuple_body(&names), tuple_body(&starts));
        }
        let mut convert = String::from("_CONVERT: dict[int, _Converter] = {\n");
        for (code, k, x) in layout::conversions(c) {
            let tok = &c.tokens[k];
            let conv = match Some(x) {
                None => continue,
                Some(Convert::Identity) => "_conv_str".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "_conv_int".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "lambda s, l, x: _float_of_string(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(k)) => format!("_k{}", self.x.p.code.tokens[k].0),
                Some(Convert::Extern(i)) => format!("lambda s, l, x: x.{}(s)", self.n.externs[i]),
            };
            let _ = writeln!(convert, "    {}: {},  # {}", code, conv, tok.display());
        }
        convert.push_str("}\n");
        self.out.push_str(&convert);
        if !c.tokens_vary {
            self.line(format!("_LEX = _load_lexers({}, _CONVERT{})[0]", Self::data(&data, ""), modes));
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
        let terms: Vec<String> = self.n.feature.iter().zip(&strides).map(|(x, s)| format!("int(features.{}) * {}", x.field, s)).collect();
        self.line(format!("def _lexer(features: {}) -> _LexTables:", self.n.features));
        let mut config = terms.join(" + ");
        if self.dialects.is_some() {
            self.line("    return _config_lexer(_config(features))");
            self.line("");
            self.line("");
            self.line("def _config_lexer(config: int) -> _LexTables:");
            config = "config".into();
        }
        self.line("    global _LEXERS");
        self.line("    lexers = _LEXERS");
        self.line("    if lexers is None:");
        self.line(format!("        lexers = _LEXERS = _load_lexers(_LEXER_DATA, _CONVERT{})", modes));
        self.line(format!("    return lexers[_LEX_BY_CONFIG[{}]]", config));
        self.line("");
        self.line("");
    }

    /// `_DIALECTS`
    fn dialects(&mut self) {
        let Some(d) = &self.dialects else { return };
        let mut data = Sections::default();
        for nums in layout::dialect_nums(d, &layout::lex_layout(self.c, Some(d))) {
            data.nums(&nums);
        }
        let lexer = if self.c.tokens_vary { "_config_lexer" } else { "lambda _: _LEX" };
        let mut out = format!("_DIALECTS = _load_dialects(\n    _config_tables,\n    {},\n    (\n", lexer);
        for w in &d.conditions {
            let _ = writeln!(out, "        ({}, {}),", py_str(&w.what), py_str(&w.text));
        }
        let _ = writeln!(out, "    ),\n    {},\n)\n\n", Self::data(&data, "    "));
        self.out.push_str(&out);
    }

    /// `LOCALES`, the messages in other languages
    fn locales(&mut self) {
        let c = self.c;
        if c.locales.is_empty() {
            return;
        }
        self.line("# The messages in other languages, by the English ones");
        self.line("_LOCALES: dict[str, dict[str, str]] = {");
        for l in &c.locales {
            self.line(format!("    {}: {{", py_str(&l.name)));
            for e in &l.entries {
                self.line(format!("        {}: {},", py_str(&e.key), py_str(&e.text)));
            }
            self.line("    },");
        }
        self.line("}");
        self.line("# The languages of `message_in`");
        self.line("LOCALES: tuple[str, ...] = tuple(_LOCALES)");
        self.line("");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let mut all: Vec<String> = vec![
            "Pos", "Loc", "START_POS", "NO_LOC", "FrozenList", "Map", "SyntaxErrorInfo", "ParseError", "ActionError", "Token", "TokenKind",
            "Env", "StackElement", "LrItem", "Checkpoint", "InputNeeded", "Shifting", "AboutToReduce", "HandlingError", "Accepted",
            "Rejected", "to_sexp",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let mut ext_param = if has_ext { ", externs: Externs".to_string() } else { String::new() };
        let ext_arg = if has_ext { "externs" } else { "None" };
        let multi = !c.features.is_empty();
        let tables = if multi { "_tables(features)" } else { "_TABLES" };
        let run = if c.glr { "_glr_run" } else { "_run" };
        if c.glr {
            // The checkpoint API steps through one LR stack; a GLR parser has many
            all.retain(|n| !matches!(n.as_str(), "Env" | "StackElement" | "LrItem" | "Checkpoint" | "InputNeeded" | "Shifting" | "AboutToReduce" | "HandlingError" | "Accepted" | "Rejected"));
        }
        if multi {
            ext_param.push_str(&format!(", *, features: {} = {}()", self.n.features, self.n.features));
            all.push(self.n.features.clone());
            for f in &self.n.feature {
                if !f.ty.is_empty() {
                    all.push(f.ty.clone());
                }
            }
        }
        if !c.locales.is_empty() {
            all.push("LOCALES".into());
        }
        let fx = c.has_effects();
        let states = !self.n.states.is_empty();
        if states {
            ext_param.push_str(&format!("{}states: {} | None = None", if multi { ", " } else { ", *, " }, self.n.states));
            all.extend([self.n.states.clone(), "initial_states".into()]);
        }
        // What actions get
        let host = match (fx, states) {
            (false, _) => ext_arg.to_string(),
            (true, false) => format!("[{}]", ext_arg),
            (true, true) => format!("[{}, *(initial_states({}) if states is None else states)]", ext_arg, if has_ext { "externs" } else { "" }),
        };
        if has_ext {
            all.push("Externs".into());
        }
        // The levels of the diagnostics, after the features (the checkpoint API runs no checks)
        let start_param = ext_param.clone();
        let level_of = if self.n.levels.is_empty() {
            "None"
        } else {
            ext_param.push_str(&format!("{}levels: {} | None = None", if multi || states { ", " } else { ", *, " }, self.n.levels));
            all.extend(["Level", "DiagnosticInfo", "Report", "DIAGNOSTICS", "diagnostic_info", &self.n.levels].map(String::from));
            "_level_of(levels)"
        };
        if self.n.levels.is_empty() && c.rules.iter().any(|r| r.check.is_some()) {
            all.extend(["Level", "Report"].map(String::from));
        }
        if self.dialects.is_some() {
            for n in ["Level", "Report"] {
                if !all.iter().any(|a| a == n) {
                    all.push(n.into());
                }
            }
        }
        let checks = self.dialects.is_some() || c.rules.iter().any(|r| r.check.is_some());
        if checks {
            ext_param.push_str(if ext_param.contains(", *, ") { ", " } else { ", *, " });
            ext_param.push_str("reports: list[Report] | None = None");
        }
        // (What the parsers of tokens do not take)
        let mut text_param = String::new();
        if !c.kept.is_empty() {
            text_param = ", skipped: SkippedList | None = None".into();
            all.extend(["SkippedText", "SkippedList"].map(String::from));
        }
        // The limits, last: arguments of the parse functions, and of the runtime's
        ext_param.push_str(if ext_param.contains(", *, ") { ", " } else { ", *, " });
        ext_param.push_str("max_errors: int = _MAX_ERRORS, max_depth: int = _MAX_DEPTH");
        let mut limit = "max_errors";
        if c.glr {
            ext_param.push_str(", glr_limit: int = _GLR_LIMIT");
            limit = "max_errors, glr_limit";
        }
        if self.dialects.is_some() {
            ext_param.push_str(", lenient: Level | None = None");
        }
        let lex = if c.tokens_vary { "_lexer(features)" } else { "_LEX" };
        let skipped = if c.kept.is_empty() { "" } else { ", skipped" };
        if !c.lexers.is_empty() {
            let mut params = if has_ext { ", externs: Externs".to_string() } else { String::new() };
            if c.tokens_vary {
                params.push_str(&format!(", *, features: {} = {}()", self.n.features, self.n.features));
            }
            if !c.kept.is_empty() {
                params.push_str(if c.tokens_vary { "" } else { ", *" });
                params.push_str(&text_param);
            }
            self.line(format!("def tokenize(text: str{}) -> _abc.Iterator[Token]:", params));
            if c.kept.is_empty() {
                self.line("    \"\"\"Split the input into tokens. The last token is EOF.\"\"\"");
            } else {
                self.line("    \"\"\"Split the input into tokens. The last token is EOF. `skipped` gets what the skips with names match.\"\"\"");
            }
            self.line(format!("    return _lex({}, text, {}{})", lex, ext_arg, skipped));
            self.line("");
            self.line("");
            all.push("tokenize".into());
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.x.ann(self.x.p.rules[rule]);
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.n.starts[k].base;
            // `#[check(f)]`: run `f` on the value
            let check = r.check.map(|f| self.n.funs[f].clone());
            let call = |tokens: &str| {
                let check = match &check {
                    Some(f) => format!(", {}, {}, {}, reports", f, ext_arg, level_of),
                    None => String::new(),
                };
                format!("    return _t.cast({}, _result({}({}, {}, {}, {}, max_depth, {}){}))", py_str(&ret), run, tables, state, if fx { format!("lambda: {}", tokens) } else { tokens.to_string() }, limit, host, check)
            };
            if !c.lexers.is_empty() {
                self.line(format!("def parse_{}(text: str{}{}) -> {}:", base, ext_param, text_param, ret));
                self.line(format!("    \"\"\"Parse the whole input as `{}`. Raises ParseError if it has errors.\"\"\"", r.name));
                if self.dialects.is_some() {
                    self.line("    # If the text is of another dialect, the errors say what it requires. With `lenient`, a level, it is");
                    self.line("    # parsed as that dialect, and `reports` gets, at this level, what the features do not have");
                    let check = check.as_ref().map_or("None, None, None".to_string(), |f| format!("{}, {}, {}", f, ext_arg, level_of));
                    let l = if c.tokens_vary { "_config_lexer(c)" } else { "_LEX" };
                    let tokens = format!("{}_lex({}, text, {}{})", if fx { "lambda: " } else { "" }, l, ext_arg, skipped);
                    self.line("    r, why = _run_dialects(");
                    self.line(format!("        lambda c: {}(_config_tables(c), {}, {}, {}, max_depth, {}),", run, state, tokens, limit, host));
                    self.line(format!("        _DIALECTS, _config(features), {}, text, max_errors, ({}, max_depth), {}{}, lenient,", state, if c.glr { "glr_limit" } else { "0" }, if fx { "lambda: " } else { "" }, host));
                    self.line("    )");
                    self.line(format!("    return _t.cast({}, _result(r, {}, reports, why))", py_str(&ret), check));
                } else {
                    self.line(call(&format!("_lex({}, text, {}{})", lex, ext_arg, skipped)));
                }
                self.line("");
                self.line("");
                all.push(format!("parse_{}", base));
            }
            self.line(format!("def parse_{}_tokens(tokens: _abc.Iterable[Token]{}) -> {}:", base, ext_param, ret));
            self.line("    \"\"\"Parse a token sequence produced by an external lexer. It may leave out EOF (kind 0) at the end.\"\"\"");
            if fx {
                self.line("    seen = list(_ended(tokens))");
                self.line(call("seen"));
            } else {
                self.line(call("_ended(tokens)"));
            }
            self.line("");
            self.line("");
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
                self.line(format!("    return _start({}, {}, {})", tables, state, host));
                self.line("");
                self.line("");
                all.push(format!("start_{}", base));
            }
        }
        if self.x.has_some {
            all.push("Some".into());
        }
        for (i, d) in c.types.decls.iter().enumerate() {
            if matches!(d.kind, TypeKind::Pending) || self.x.hosts.get(i).is_some() {
                continue;
            }
            all.push(self.n.types[i].name.clone());
        }
        let mut ctors: Vec<&String> = self.x.types().defs.iter().zip(&self.n.types).enumerate().filter(|(i, (d, _))| !d.is_enum && self.x.hosts.get(*i).is_none()).flat_map(|(_, (_, t))| t.ctors.iter().map(|c| &c.name)).collect();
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
    let mut out: Vec<String> = ["LOCALES", "_LOCALES", "_array", "_binascii", "_importlib", "_os", "_sys", "_warnings", "_zlib"].iter().map(|s| s.to_string()).collect();
    // (`emit::names` reserves those of the kept skips where there are some)
    for l in RUNTIME.lines().chain(SOME.lines()).chain(STRINGS.lines()).filter(|l| !l.starts_with("class Skipped")) {
        let l = l.strip_prefix("def ").or_else(|| l.strip_prefix("class ")).unwrap_or(l);
        let end = l.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(l.len());
        if end > 0 && !l.starts_with(|c: char| c.is_ascii_digit()) && l[end..].trim_start().starts_with(['(', ':', '=']) {
            out.push(l[..end].to_string());
        }
    }
    out
}

fn py_bool(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

fn tuple_body(parts: &[String]) -> String {
    match parts.len() {
        0 => String::new(),
        1 => format!("{},", parts[0]),
        _ => parts.join(", "),
    }
}
