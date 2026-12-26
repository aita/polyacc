//! `--opt style=plain`: a module for compilers of a typed subset of Python (docs/DESIGN.md §6.3). It has
//! the parsing loop and nothing else, and no `Any`: the values on the stack are in a class for each type,
//! and where the lowered code knows that a value is of a constructor, a function checks it. What the
//! runtime (`plain.py`) has only for some specs is between the marks of `backend::select`.
//!
//! Types and actions are printed by `types.rs` and `body.rs`, as for the full module.

use super::types::{beside, Cx};
use super::{program, py_str, style, tuple_body, Emitter, BUILTINS, RUNTIME, STRINGS};
use crate::backend::{action_code, error_info, layout, runtime_for, select, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::{GSym, Grammar, Variants, FIRST_TOKEN};
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const PLAIN: &str = include_str!("plain.py");

/// What of the runtime of the full module a plain one has too: for its actions, and for the lexer
const SHARED: &[&str] = &[
    "_PLACE", "_fill_in", "_quote", "_text", "_msg", "_i64", "_int_div", "_int_rem", "_int_shl", "_int_shr", "_char_code", "_char_of", "_INT_RE", "_FLOAT_RE", "_py_repr", "_int_of_string",
    "_float_of_string", "_covered", "_range_loc",
];
const SHARED_LEXING: &[&str] = &["_encode", "_bad_char"];

/// The state of printing a plain module: which helpers the code needs. Types are given by their indexes
pub struct Plain {
    /// A name for each type
    ids: Vec<String>,
    /// The functions that an action can call
    pub called: Vec<bool>,
    /// The types of values that are on the stack, and those of options that are looked into
    wrapped: RefCell<BTreeSet<usize>>,
    somes: RefCell<BTreeSet<usize>>,
    narrowed: RefCell<BTreeSet<(usize, usize)>>,
    /// The externs (`x_...`) and functions whose errors get a location at the call
    pub located: RefCell<BTreeSet<String>>,
    pub with_loc: RefCell<BTreeSet<usize>>,
    pub loc_of: RefCell<BTreeSet<usize>>,
}

impl Plain {
    fn new(p: &Program) -> Plain {
        let types = &p.code.types;
        let mut ids: Vec<String> = vec![];
        for t in &types.all {
            let mut id = name(p, t);
            while ids.contains(&id) {
                id.push('_');
            }
            ids.push(id);
        }
        Plain {
            ids,
            called: called(&p.code, true),
            wrapped: Default::default(),
            somes: Default::default(),
            narrowed: Default::default(),
            located: Default::default(),
            with_loc: Default::default(),
            loc_of: Default::default(),
        }
    }

    pub fn id(&self, t: TyId) -> &str {
        &self.ids[t.index()]
    }

    /// The value of a type in a wrapper, and in the other direction
    pub fn get(&self, t: TyId, x: &str) -> String {
        self.wrapped.borrow_mut().insert(t.index());
        format!("_p_get_{}({})", self.id(t), x)
    }

    pub fn wrap(&self, t: TyId, x: &str) -> String {
        self.wrapped.borrow_mut().insert(t.index());
        format!("V_{}({})", self.id(t), x)
    }

    /// What is in an option, which is not None
    pub fn some(&self, option: TyId, x: &str) -> String {
        self.somes.borrow_mut().insert(option.index());
        format!("_p_some_{}({})", self.id(option), x)
    }

    /// A value as one of its constructor
    pub fn narrow(&self, x: &Cx, ctor: (usize, usize), s: &str) -> String {
        self.narrowed.borrow_mut().insert(ctor);
        format!("_p_as_{}({})", x.p.names.types[ctor.0].ctors[ctor.1].name, s)
    }
}

/// A name for a type: `list_Expr`
fn name(p: &Program, t: &Type) -> String {
    let of = |t: &TyId| name(p, p.code.types.get(*t));
    match t {
        Type::Int => "int".into(),
        Type::Float => "float".into(),
        Type::Bool => "bool".into(),
        Type::Str => "str".into(),
        Type::Loc => "Loc".into(),
        Type::Unit => "unit".into(),
        Type::Named(d) => p.names.types[*d].name.clone(),
        Type::List(x) => format!("list_{}", of(x)),
        Type::Map(k, v) => format!("map_{}_{}", of(k), of(v)),
        Type::Option(x) => format!("opt_{}", of(x)),
        Type::Tuple(ts) => format!("tuple{}_{}", ts.len(), ts.iter().map(of).collect::<Vec<_>>().join("_")),
    }
}

/// Which functions the actions, the guards and the values of tokens call, also through others, and with
/// `checks` those of `#[check]`
fn called(code: &Code, checks: bool) -> Vec<bool> {
    struct Calls(Vec<usize>);
    impl Visit for Calls {
        fn stmt(&mut self, s: &Stmt) {
            if let Some(Op::Call { fun, .. }) = s.op() {
                self.0.push(fun.index());
            }
        }
    }
    let mut out = vec![false; code.funs.len()];
    let mut todo: Vec<usize> = code.actions.iter().filter_map(|a| if let ProdAction::Run(f) = a { Some(f.index()) } else { None }).chain(code.tokens.iter().chain(&code.guards).map(|f| f.index()))
        .chain(code.handlers.iter().map(|h| h.init.index()))
        .chain(code.checks.iter().flatten().filter(|_| checks).map(|f| f.index()))
        .collect();
    while let Some(f) = todo.pop() {
        if !std::mem::replace(&mut out[f], true) {
            let mut calls = Calls(vec![]);
            code.funs[f].body.visit(&mut calls);
            todo.extend(calls.0);
        }
    }
    out
}

/// What a plain module does not have
pub fn unsupported(c: &Checked, g: &Grammar) -> Vec<String> {
    let mut out = super::unsupported(c, g);
    if !out.is_empty() {
        return out;
    }
    let p = program(c, g);
    let special = !c.lexers.is_empty() && !layout::lex_layout(c, None).special.is_empty();
    let mut refuse = |x: bool, what: &str| {
        if x {
            out.push(format!("{} not supported by the Python backend with `--opt style=plain`", what));
        }
    };
    refuse(c.glr, "`#[glr]` is");
    refuse(c.uses_contexts() || special, "lexical contexts are");
    refuse(!c.kept.is_empty(), "skips with a name are");
    refuse(!c.locales.is_empty(), "locales are");
    refuse(super::types::has_some(&p), "options in options are");
    let called = called(&p.code, false);
    refuse(p.code.funs.iter().zip(called).any(|(f, called)| called && f.flags.reports), "reports in actions are");
    out
}

/// The definitions of these names in the runtime of the full module, with the comments right above them
fn shared(c: &Checked, names: &[&str]) -> String {
    let runtime = runtime_for(RUNTIME, c, false);
    let lines: Vec<&str> = runtime.lines().collect();
    let mut out = String::new();
    for name in names {
        let defines = |l: &&str| l.strip_prefix("def ").unwrap_or(l).strip_prefix(name).is_some_and(|r| r.starts_with('(') || r.starts_with(" ="));
        let at = lines.iter().position(&defines).unwrap_or_else(|| panic!("the runtime has no {}", name));
        let from = lines[..at].iter().rposition(|l| !l.starts_with('#')).map_or(0, |k| k + 1);
        let more = lines[at + 1..].iter().position(|l| !l.is_empty() && !l.starts_with([' ', ')'])).unwrap_or(0);
        let text = lines[from..at + 1 + more].join("\n");
        out += &format!("\n\n{}\n", text.trim_end());
    }
    out
}

/// A list as a literal, in lines indented by `ind`
fn list(xs: impl IntoIterator<Item = String>, ind: &str) -> String {
    let mut out = String::from("[");
    let mut width = usize::MAX;
    for x in xs {
        if width.saturating_add(x.len()) > 110 {
            out += &format!("\n{}    ", ind);
            width = 0;
        } else {
            out.push(' ');
        }
        width += x.len() + 2;
        out += &x;
        out.push(',');
    }
    if out.len() > 1 {
        out += &format!("\n{}", ind);
    }
    out + "]"
}

fn nums(xs: impl IntoIterator<Item = usize>) -> String {
    list(xs.into_iter().map(|x| x.to_string()), "")
}

/// Numbers each distinct value
fn intern<T: PartialEq + Eq + std::hash::Hash + Clone>(xs: impl IntoIterator<Item = T>) -> (Vec<T>, Vec<usize>) {
    let (mut index, mut all) = (HashMap::new(), vec![]);
    let ids = xs
        .into_iter()
        .map(|x| {
            *index.entry(x).or_insert_with_key(|x| {
                all.push(x.clone());
                all.len() - 1
            })
        })
        .collect();
    (all, ids)
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let mut p = Program::new(c, g, &style::PythonStyle { some: false, plain: true });
    let tokens: Vec<TyId> = c.tokens.iter().map(|t| p.code.types.of(&t.ty)).collect();
    let plain = Plain::new(&p);
    let mut x = Cx::new(&p);
    x.plain = Some(plain);
    let mut e = Emitter { c, g, v, x: &x, n: &p.names, out: String::new(), strs: Vec::new(), str_index: HashMap::new(), dialects: None };
    e.plain(&tokens);
    OutputFile { path: format!("{}.py", super::module(c)), contents: e.out }
}

/// Whether the tables are in the form for many configurations: rows without the most frequent reduction, and
/// a `_Tables` for each configuration
fn compact(c: &Checked) -> bool {
    !c.features.is_empty() || c.has_effects()
}

/// The row of a lexer state: where most classes lead, and the others
fn sparse(row: &[u64]) -> (u64, Vec<(usize, i64)>) {
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    row.iter().for_each(|&s| *counts.entry(s).or_default() += 1);
    let most = counts.iter().rev().max_by_key(|x| x.1).map_or(0, |x| *x.0);
    (most, row.iter().enumerate().filter(|x| *x.1 != most).map(|(k, &s)| (k, s as i64)).collect())
}

/// The text with other words for these
fn rename(text: &str, names: &[(&str, String)]) -> String {
    let words = text.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_');
    let mut out = String::new();
    for w in words {
        let word = w.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
        out += names.iter().find(|n| n.0 == word).map_or(word, |n| &n.1);
        out += &w[word.len()..];
    }
    out
}

fn dict(row: &[(usize, i64)]) -> String {
    format!("{{{}}}", row.iter().map(|(k, x)| format!("{}: {}", k, x)).collect::<Vec<_>>().join(", "))
}

impl Emitter<'_> {
    /// The whole file
    fn plain(&mut self, tokens: &[TyId]) {
        let c = self.c;
        self.line(crate::emit::line_header(&c.name, "# "));
        self.line(format!("\"\"\"The {} parser.\"\"\"\n\nfrom __future__ import annotations\n", c.name));
        if self.hides(BUILTINS) || self.hides(&["list"]) {
            self.line("import builtins as _builtins");
        }
        self.line("import collections.abc as _abc\nimport dataclasses as _dc\nimport enum as _enum\nimport re as _re\n\n");
        let compact = compact(c);
        let on: Vec<&str> = [("compact", compact), ("fx", c.has_effects()), ("plain-tokens", compact && !c.has_effects())].iter().filter(|x| x.1).map(|x| x.0).collect();
        let runtime = select(PLAIN, &on);
        let mut parts = runtime.split("\n#@@SHARED@@\n#@@PARSER@@\n");
        let (head, rest) = (parts.next().unwrap(), parts.next().expect("the parts of plain.py"));
        let (lexer, rest) = rest.split_once("#@@PARSER@@\n").expect("the parts of plain.py");
        let (parser, map) = rest.split_once("#@@MAP@@\n").expect("the parts of plain.py");
        self.out.push_str(head);
        // A class for each type of a map: compilers know its values better than those of a generic one
        for (i, t) in self.x.p.code.types.all.iter().enumerate() {
            if let Type::Map(k, v) = t {
                let names = [("_SPEC", self.x.p.code.types.show(TyId(i as u32))), ("_Map", self.x.ann(TyId(i as u32))), ("_K", self.x.ann(*k)), ("_V", self.x.ann(*v))];
                self.line(format!("\n\n{}", rename(map.trim_end(), &names)));
            }
        }
        self.out.push_str(&shared(c, SHARED));
        let lexes = !c.lexers.is_empty();
        if lexes {
            self.out.push_str(&shared(c, SHARED_LEXING));
        }
        if self.x.p.code.uses_strings() {
            self.line("\n");
            self.out.push_str(STRINGS);
        }
        self.line("\n\nclass TokenKind:");
        for (i, name) in self.n.terminals.iter().enumerate() {
            self.line(format!("    {} = {}  # {}", name, i, self.g.terminals[i].name));
        }
        self.line("\n");
        self.types();
        self.plain_externs();
        self.plain_features();
        self.plain_reports();
        self.plain_states();
        // The actions tell which wrappers and helpers there have to be
        let (x, pl) = (self.x, self.x.plain.as_ref().expect("a plain module"));
        let mut code = String::new();
        super::body::functions(x, &mut code);
        super::body::tokens(x, &mut code);
        let actions = super::body::plain_actions(x, pl, &mut code);
        if c.has_effects() {
            super::body::guards(x, &mut code);
        }
        if lexes {
            code += &self.plain_convert(tokens);
        }
        code += &self.plain_api();
        self.plain_helpers(pl);
        self.out.push_str(&code);
        if self.out.contains("raise _Unreachable()") {
            let at = self.out.find("\n\nclass TokenKind:").expect("the terminals");
            self.out.insert_str(at, "\n\nclass _Unreachable(Exception):\n    \"\"\"What a match does not have.\"\"\"\n");
        }
        self.plain_tables(&actions);
        if lexes {
            self.plain_lexer();
            self.out.push_str(lexer);
        }
        self.out.push_str(parser);
    }

    fn plain_externs(&mut self) {
        self.line("class Externs:");
        self.line("    \"\"\"The spec's `extern` declarations. A subclass implements them, and is passed to the parser.\"\"\"");
        let names = &self.n.externs;
        for (x, name) in self.x.p.code.externs.iter().zip(names) {
            let params: String = x.params.iter().enumerate().map(|(i, p)| format!(", a{}: {}", i, self.x.ann_beside(*p, names))).collect();
            self.line(format!("\n    def {}(self{}) -> {}:\n        raise NotImplementedError()", name, params, self.x.ann_beside(x.ret, names)));
        }
        self.line("\n");
    }

    /// `Features`, the settings of the spec's `feature` declarations
    fn plain_features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        for (f, x) in c.features.iter().zip(&self.n.feature).filter(|(f, _)| !f.is_bool()) {
            self.line(format!("class {}(_enum.Enum):\n    \"\"\"Values of feature `{}`, the default first.\"\"\"\n", x.ty, f.name));
            for (i, v) in x.values.iter().enumerate() {
                self.line(format!("    {} = {}", v, i));
            }
            self.line("\n");
        }
        let fields: Vec<String> = self.n.feature.iter().map(|x| x.field.clone()).collect();
        self.line(format!("@_dc.dataclass\nclass {}:\n    \"\"\"Which grammar the parser accepts: the spec's `feature` declarations.\"\"\"\n", self.n.features));
        let mut number = vec![];
        for ((f, x), s) in c.features.iter().zip(&self.n.feature).zip(crate::backend::feature_strides(c)) {
            if f.is_bool() {
                self.line(format!("    {}: {} = False", x.field, beside("bool", &fields)));
                number.push(format!("({} if features.{} else 0)", s, x.field));
            } else {
                self.line(format!("    {}: {} = {}.{}", x.field, x.ty, x.ty, x.values[0]));
                let arms: Vec<String> = x.values.iter().enumerate().skip(1).map(|(i, v)| format!("{} if features.{} is {}.{} else ", i * s, x.field, x.ty, v)).collect();
                number.push(format!("({}0)", arms.concat()));
            }
        }
        self.line(format!("\n\ndef _config(features: {} | None) -> int:\n    \"\"\"The number of a configuration.\"\"\"\n    if features is None:\n        return 0\n    return {}\n\n", self.n.features, number.join(" + ")));
    }

    /// What a `#[check]` function reports, and the levels of the spec's `diagnostic` declarations
    fn plain_reports(&mut self) {
        let c = self.c;
        if c.rules.iter().all(|r| r.check.is_none()) {
            return;
        }
        let diagnostics = c.diagnostic_type.map(|t| &self.n.types[t.0 as usize]);
        let any = diagnostics.map_or("None".into(), |t| format!("{} | None", t.name));
        self.line("class Level(_enum.Enum):\n    \"\"\"The level of a report of a `#[check]` function.\"\"\"\n\n    NONE = \"none\"\n    WARNING = \"warning\"\n    ERROR = \"error\"\n\n");
        self.line("@_dc.dataclass\nclass Report:\n    \"\"\"What a `#[check]` function reported: the level (never `Level.NONE`), the diagnostic if one was given, the\n    message and where.\"\"\"\n");
        self.line(format!("    level: Level\n    diagnostic: {}\n    message: str\n    loc: Loc\n\n", any));
        if let Some(t) = diagnostics {
            self.line("@_dc.dataclass\nclass DiagnosticInfo:\n    \"\"\"A `diagnostic` declaration: its code (None if it has none) and its name in kebab-case.\"\"\"\n\n    code: str | None\n    name: str\n\n");
            let all = c.diagnostics.iter().map(|d| format!("DiagnosticInfo({}, {})", d.code.as_deref().map_or("None".into(), py_str), py_str(&d.kebab())));
            self.line(format!("DIAGNOSTICS: list[DiagnosticInfo] = {}\n\n", list(all, "")));
            self.line(format!("def _diagnostic_index(d: {}) -> int:", t.name));
            for (i, d) in c.diagnostics.iter().enumerate() {
                self.line(format!("    if isinstance(d, {}):\n        return {}", t.ctors[d.ctor].name, i));
            }
            self.line("    raise TypeError(\"not a diagnostic of the grammar\")\n\n");
            self.line(format!("def diagnostic_info(d: {}) -> DiagnosticInfo:\n    \"\"\"The declaration of a diagnostic: its code and name.\"\"\"\n    return DIAGNOSTICS[_diagnostic_index(d)]\n\n", t.name));
            let fields = self.n.level_fields.clone();
            self.line(format!("@_dc.dataclass\nclass {}:\n    \"\"\"The level each diagnostic is reported at. None (the default) keeps the level the check function reports it\n    at; `Level.NONE` drops it.\"\"\"\n", self.n.levels));
            for f in &fields {
                self.line(format!("    {}: Level | None = None", f));
            }
            self.line(beside("\n    def get(self, index: int) -> Level | None:", &fields));
            self.line("        \"\"\"The level of the diagnostic with this index in DIAGNOSTICS, if it is set.\"\"\"");
            self.line(beside("        levels: list[Level | None] = ", &fields) + &list(fields.iter().map(|f| format!("self.{}", f)), "        "));
            self.line("        return levels[index]");
            self.line(beside("\n    def set(self, name_or_code: str, level: Level) -> bool:", &fields));
            self.line("        \"\"\"Set the level of the diagnostic with this name or code; False if there is none.\"\"\"");
            for (d, f) in c.diagnostics.iter().zip(&fields) {
                let code = d.code.as_ref().map_or(String::new(), |x| format!(" or name_or_code == {}", py_str(x)));
                self.line(format!("        if name_or_code == {}{}:\n            self.{} = level\n            return True", py_str(&d.kebab()), code, f));
            }
            self.line("        return False\n\n");
        }
        let levels = if diagnostics.is_some() { format!("{} | None", self.n.levels) } else { "None".into() };
        self.line(format!("class _Reporter:\n    \"\"\"The collector of the reports of a check function.\"\"\"\n\n    def __init__(self, levels: {}, out: list[Report]) -> None:\n        self.levels = levels\n        self.out = out\n", levels));
        self.line(format!("    def level(self, level: Level, d: {}) -> Level:\n        \"\"\"The level of a report of d: the one that is set for it, if any.\"\"\"", any));
        if diagnostics.is_some() {
            self.line("        if d is None or self.levels is None:\n            return level\n        chosen = self.levels.get(_diagnostic_index(d))\n        return level if chosen is None else chosen\n");
        } else {
            self.line("        return level\n");
        }
        self.line(format!("    def add(self, level: Level, d: {}, message: str, loc: Loc) -> None:\n        self.out.append(Report(level, d, message, loc))\n\n", any));
    }

    /// The states of the handlers, and what actions and guards get
    fn plain_states(&mut self) {
        let (c, x, n) = (self.c, self.x, self.n);
        if !c.has_effects() {
            return;
        }
        let handlers = &x.p.code.handlers;
        if !handlers.is_empty() {
            self.line(format!("@_dc.dataclass\nclass {}:\n    \"\"\"The states of the handlers. initial_states gives those that the spec starts with.\"\"\"\n", n.states));
            for (h, f) in handlers.iter().zip(&n.state) {
                self.line(format!("    # The state of handler `{}`\n    {}: {}", h.name, f, x.ann_beside(h.state, &n.state)));
            }
            let ext = !c.externs.is_empty();
            let (param, arg) = if ext { ("externs: Externs", "externs") } else { ("", "Externs()") };
            self.line(format!("\n\ndef initial_states({}) -> {}:\n    \"\"\"The states of the handlers that the spec starts with.\"\"\"", param, n.states));
            let all: Vec<String> = handlers.iter().map(|h| {
                let s = super::body::shape(x, h.init);
                format!("{}({})", x.fun(h.init), [s.externs.then_some(arg), s.loc.then_some("NO_LOC")].into_iter().flatten().collect::<Vec<_>>().join(", "))
            }).collect();
            let value = format!("return {}({})", n.states, all.join(", "));
            if handlers.iter().any(|h| x.p.code.fun(h.init).flags.fails != When::Never || super::body::shape(x, h.init).externs) {
                self.line(format!("    try:\n        {}\n    except ActionError as e:\n        raise ParseError(SyntaxErrorInfo(NO_LOC, e.message, [], \"\")) from None\n    except _ActionError as e:\n        raise ParseError(SyntaxErrorInfo(e.loc, e.message, [], \"\")) from None\n\n", value));
            } else {
                self.line(format!("    {}\n\n", value));
            }
        }
        self.line("@_dc.dataclass\nclass _Host:\n    \"\"\"What actions and guards get.\"\"\"\n\n    externs: Externs");
        if !handlers.is_empty() {
            self.line(format!("    states: {}", n.states));
        }
        self.line("\n");
    }

    /// The value of a token, by its kind
    fn plain_convert(&self, tokens: &[TyId]) -> String {
        let pl = self.x.plain.as_ref().unwrap();
        let mut out = String::from("def _convert(kind: int, text: str, loc: Loc, externs: Externs) -> Value:\n");
        for (k, (tok, ty)) in self.c.tokens.iter().zip(tokens).enumerate() {
            let value = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "text".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "_int_of_string(text, loc)".into(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "_float_of_string(text, loc)".into(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(k)) => format!("_k{}(text, loc, externs)", self.x.p.code.tokens[k].0),
                Some(Convert::Extern(i)) => format!("externs.{}(text)", self.n.externs[i]),
            };
            out += &format!("    if kind == {}:  # {}\n        return {}\n", k + FIRST_TOKEN, tok.display(), pl.wrap(*ty, &value));
        }
        out + "    return Value()\n\n\n"
    }

    /// The wrappers, and the functions that check what a value is
    fn plain_helpers(&mut self, pl: &Plain) {
        let x = self.x;
        let ann = |t: usize| x.ann(TyId(t as u32));
        for &t in pl.wrapped.borrow().iter() {
            let (id, ann) = (&pl.ids[t], ann(t));
            if id != "SyntaxErrorInfo" {
                self.line(format!("@_dc.dataclass\nclass V_{}(Value):\n    v: {}\n\n", id, ann));
            }
            self.line(format!("def _p_get_{0}(x: Value) -> {1}:\n    assert isinstance(x, V_{0})\n    return x.v\n\n", id, ann));
        }
        for &t in pl.somes.borrow().iter() {
            let id = &pl.ids[t];
            self.line(format!("def _p_some_{}(x: {}) -> {}:\n    assert x is not None\n    return x\n\n", id, ann(t), x.ann(x.elem(TyId(t as u32)))));
        }
        for &(def, k) in pl.narrowed.borrow().iter() {
            let t = &self.n.types[def];
            self.line(format!("def _p_as_{0}(x: {1}) -> {0}:\n    assert isinstance(x, {0})\n    return x\n\n", t.ctors[k].name, t.name));
        }
        // `at` and `loc_of`: the location is the automatic field, or the constructor's own
        for (ts, at) in [(&pl.with_loc, true), (&pl.loc_of, false)] {
            for &t in ts.borrow().iter() {
                let Type::Named(def) = x.types().all[t] else { unreachable!("only variants have a location") };
                let (id, names) = (&pl.ids[t], &self.n.types[def]);
                self.line(match at {
                    true => format!("def _p_at_{}(loc: Loc, x: {1}) -> {1}:", id, names.name),
                    false => format!("def _p_loc_{}(x: {}) -> Loc:", id, names.name),
                });
                for ctor in &names.ctors {
                    let lf = ctor.auto_loc.as_deref().unwrap_or("loc");
                    let fields: Vec<String> = ctor.fields.iter().chain(&ctor.auto_loc).map(|f| if f == lf { "loc".into() } else { format!("x.{}", f) }).collect();
                    let value = if at { format!("{}({})", ctor.name, fields.join(", ")) } else { format!("x.{}", lf) };
                    self.line(format!("    if isinstance(x, {}):\n        return {}", ctor.name, value));
                }
                self.line("    raise TypeError(\"not a value of the grammar\")\n\n");
            }
        }
        for name in pl.located.borrow().iter() {
            // An error of an extern in the action of an inlined rule is at that rule
            let ext = name.strip_prefix("x_").and_then(|n| self.n.externs.iter().position(|x| x == n));
            let (params, ret, call) = match ext {
                Some(i) => {
                    let e = &x.p.code.externs[i];
                    let params: Vec<String> = e.params.iter().enumerate().map(|(k, t)| format!("a{}: {}", k, x.ann(*t))).collect();
                    let args: Vec<String> = (0..params.len()).map(|k| format!("a{}", k)).collect();
                    ([vec!["externs: Externs".to_string()], params].concat(), e.ret, format!("externs.{}({})", self.n.externs[i], args.join(", ")))
                }
                None => {
                    let i = self.n.funs.iter().position(|f| f.trim_start_matches('_') == name).expect("a function");
                    let f = &x.p.code.funs[i];
                    let s = super::body::shape(x, FunId(i as u32));
                    let mut params: Vec<String> = [(s.externs, "externs: Externs"), (s.loc, "at: Loc"), (s.reports, "reporter: _Reporter")].iter().filter(|p| p.0).map(|p| p.1.to_string()).collect();
                    params.extend(f.params.iter().enumerate().map(|(k, p)| format!("a{}: {}", k, x.ann(f.vars[p.var.index()].ty))));
                    let args: Vec<&str> = params.iter().map(|p| p.split(':').next().unwrap()).collect();
                    let call = format!("{}({})", self.n.funs[i], args.join(", "));
                    (params, f.ret, call)
                }
            };
            self.line(format!("def _p_located_{}(loc: Loc, {}) -> {}:", name, params.join(", "), x.ann(ret)));
            self.line(format!("    try:\n        return {}\n    except ActionError as e:\n        raise _ActionError(e.message, loc) from None\n\n", call));
        }
    }

    fn plain_tables(&mut self, actions: &[String]) {
        let (c, g) = (self.c, self.g);
        let t = &self.v.tables[0].1;
        let names = (0..g.terminals.len()).map(|i| if i == 0 { py_str("end of input") } else { py_str(g.terminals[i].shown()) });
        self.line(format!("_TERM_NAMES: list[str] = {}", list(names, "")));
        self.line(format!("# Of each production: the nonterminal, the length, the action\n_PROD_LHS: list[int] = {}", nums(g.prods.iter().map(|p| p.lhs))));
        self.line(format!("_PROD_LEN: list[int] = {}", nums(g.prods.iter().map(|p| p.rhs.len()))));
        self.line("# How deep its value is nested: these levels more than the deepest of these symbols (-1: the last one)");
        let nesting: Vec<(usize, Vec<i64>)> = g.prods.iter().zip(&self.x.p.nesting).map(|(p, d)| match d {
            Some(d) => (usize::from(d.adds), d.of.iter().map(|&j| j as i64 - p.rhs.len() as i64).collect()),
            None => (0, if p.rhs.len() == 1 { vec![-1] } else { vec![] }),
        }).collect();
        self.line(format!("_PROD_LEVELS: list[int] = {}", nums(nesting.iter().map(|d| d.0))));
        let of = nesting.iter().map(|d| format!("[{}]", d.1.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(", ")));
        self.line(format!("_PROD_NESTED: list[list[int]] = {}", list(of, "")));
        self.line("# Whether it is that of its only symbol, with the same depth");
        let same = g.prods.iter().zip(&nesting).zip(actions).map(|((p, d), a)| if p.rhs.len() == 1 && a == "_p_pick_0" && d.0 == 0 && d.1 == [-1] { "True" } else { "False" });
        self.line(format!("_PROD_SAME: list[bool] = {}", list(same.map(String::from), "")));
        let host = if c.has_effects() { "_Host" } else { "Externs" };
        self.line(format!("_ACTION_FNS: list[_abc.Callable[[list[Value], list[Loc], Loc, {}], Value]] = {}", host, list(actions.iter().cloned(), "")));
        if compact(c) {
            return self.plain_configs();
        }
        self.line("# The distinct rows of the tables, and the row of each state. Actions: >= 0 shift, -1 accept, <= -2 reduce\n# (production = -code - 2)\n_NO_ACTION = -1000000000");
        let (rows, ids) = intern(t.action.iter().map(|r| r.iter().map(|(&k, a)| (k, action_code(a))).collect::<Vec<_>>()));
        self.line(format!("_ACTIONS: list[dict[int, int]] = {}", list(rows.iter().map(|r| dict(r)), "")));
        self.line(format!("_ACTION_ROW: list[int] = {}", nums(ids)));
        let (rows, ids) = intern(t.goto.iter().map(|r| r.iter().map(|(&k, &s)| (k, s as i64)).collect::<Vec<_>>()));
        self.line(format!("_GOTOS: list[dict[int, int]] = {}", list(rows.iter().map(|r| dict(r)), "")));
        self.line(format!("_GOTO_ROW: list[int] = {}", nums(ids)));
        let l = &layout::parse_layout(c, g, self.v).configs[0];
        self.line("# The states from this one on only reduce, by these productions, whatever the next token is");
        self.line(format!("_REDUCING = {}", l.reducing));
        self.line(format!("_REDUCE: list[int] = {}", nums(l.act_default.values[l.reducing..].iter().map(|&p| p as usize))));
        // What messages need
        let e = error_info(c, g, t);
        self.line("# For messages. Categories: a name for the terminals that something can start with. Of each kind of state: the\n# categories that it expects, what was just read, +close / -close for a bracket");
        let cats = e.categories.iter().map(|x| format!("({}, [{}])", py_str(&x.name), x.terminals.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(", ")));
        self.line(format!("_CATEGORIES: list[tuple[str, list[int]]] = {}", list(cats, "")));
        let (rows, ids) = intern((0..t.states.len()).map(|s| (e.expects[s].clone(), e.ctx[s].clone(), e.bracket[s])));
        self.line(format!("_EXPECTS: list[list[int]] = {}", list(rows.iter().map(|r| format!("[{}]", r.0.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(", "))), "")));
        self.line(format!("_CONTEXTS: list[str] = {}", list(rows.iter().map(|r| py_str(&r.1)), "")));
        self.line(format!("_BRACKETS: list[int] = {}", list(rows.iter().map(|r| r.2.to_string()), "")));
        self.line(format!("_ERROR_ROW: list[int] = {}", nums(ids)));
        // The symbol that a state is entered on
        let symbol = |s: usize| t.states[s].kernel.iter().find(|i| i.1 > 0).map_or("", |&(p, dot)| g.sym_name(g.prods[p].rhs[dot - 1]));
        let opening = (0..t.states.len()).filter(|&s| e.bracket[s] > 0).map(|s| format!("{}: {}", s, py_str(symbol(s))));
        self.line(format!("_OPENING: dict[int, str] = {{{}}}\n\n", opening.collect::<Vec<_>>().join(", ")));
        debug_assert!(g.prods.iter().all(|p| p.rhs.iter().all(|x| matches!(x, GSym::T(_) | GSym::N(_)))));
    }

    /// The tables of all configurations
    fn plain_configs(&mut self) {
        let (c, g) = (self.c, self.g);
        let l = layout::parse_layout(c, g, self.v);
        let show = |xs: &[usize]| xs.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(", ");
        self.line("# The distinct rows of the tables. Actions: >= 0 shift, -1 accept, <= -2 reduce (production = -code - 2).\n# A state has a row with its most frequent reduction left out, and the terminals that cause that\n_NO_ACTION = -1000000000");
        let (act, act_rows) = l.act_rows(g);
        let count = act.ptr.len() - 1;
        let cells = |r: usize| (act.ptr[r]..act.ptr[r + 1]).map(|i| (act.columns[i], act.codes[i])).collect::<Vec<_>>();
        let (rows, row_ids) = intern((0..count).map(cells));
        let (sets, set_ids) = intern((0..count).map(|r| act.defaults[act.default_ptr[r]..act.default_ptr[r + 1]].to_vec()));
        self.line(format!("_ACTIONS: list[dict[int, int]] = {}", list(rows.iter().map(|r| dict(r)), "")));
        self.line(format!("_REDUCED_ON: list[set[int]] = {}", list(sets.iter().map(|s| if s.is_empty() { "set()".into() } else { format!("{{{}}}", show(s)) }), "")));
        let (goto, goto_rows) = l.goto_rows(g);
        self.line(format!("_GOTOS: list[dict[int, int]] = {}", list((0..goto.ptr.len() - 1).map(|r| dict(&(goto.ptr[r]..goto.ptr[r + 1]).map(|i| (goto.columns[i], goto.codes[i])).collect::<Vec<_>>())), "")));
        // What messages need
        let cats: Vec<usize> = l.cats.values.iter().map(|&x| x as usize).collect();
        let (starts, lists) = intern(l.errors.iter().flat_map(|e| cats[e.expects + 1..e.expects + 1 + cats[e.expects]].to_vec()));
        let mut at = 0;
        let expects: Vec<String> = l.errors.iter().map(|e| {
            let n = cats[e.expects];
            at += n;
            format!("[{}]", show(&lists[at - n..at]))
        }).collect();
        self.line("# For messages. Categories: a name for the terminals that something can start with. Of each kind of state: the\n# categories that it expects, what was just read, +close / -close for a bracket");
        self.line(format!("_CATEGORIES: list[tuple[str, list[int]]] = {}", list(starts.iter().map(|&s| format!("({}, [{}])", py_str(&l.cat_names[cats[s]]), show(&cats[s + 2..s + 2 + cats[s + 1]]))), "")));
        self.line(format!("_EXPECTS: list[list[int]] = {}", list(expects, "")));
        self.line(format!("_CONTEXTS: list[str] = {}", list(l.errors.iter().map(|e| py_str(&e.ctx)), "")));
        self.line(format!("_BRACKETS: list[int] = {}", list(l.errors.iter().map(|e| e.bracket.to_string()), "")));
        let fx = c.has_effects();
        if fx {
            let k = &l.classify;
            let pairs = |xs: Vec<(usize, usize)>| dict(&xs.into_iter().map(|(a, b)| (a, b as i64)).collect::<Vec<_>>());
            self.line("# How a token is read. The column of each terminal that has guarded occurrences; the steps: a 0 and the production\n# of a reduction, or the number of guards to try and for each twice the terminal that stands for the guarded\n# occurrence, plus 1 if it must be shown first that the stack can take it; and the terminal of its token");
            self.line(format!("_BASES: dict[int, int] = {}", pairs(k.bases.iter().enumerate().filter(|x| *x.1 > 0).map(|(t, b)| (t, b - 1)).collect())));
            self.line(format!("_STEPS: list[int] = {}", nums(if k.steps.values.is_empty() { vec![0] } else { k.steps.values.iter().map(|&x| x as usize).collect() })));
            self.line(format!("_HIDDEN: dict[int, int] = {}", pairs(k.hidden.clone())));
        }
        self.line("\n\n@_dc.dataclass\nclass _Tables:\n    \"\"\"The tables of a configuration.\"\"\"\n");
        self.line("    # The states from this one on only reduce, whatever the next token is\n    reducing: int");
        self.line("    # Of each state: its rows in _ACTIONS and _REDUCED_ON, its most frequent reduction, its row in _GOTOS, its kind for\n    # messages\n    actions: list[int]\n    reduced_on: list[int]\n    reduce: list[int]\n    gotos: list[int]\n    errors: list[int]");
        self.line("    # The bracket that a state is entered on\n    opening: dict[int, str]");
        if fx {
            self.line("    # Of each state and column of _BASES: where the step starts in _STEPS, or 0\n    reads: list[int]");
        }
        self.line("\n\n_TABLES: list[_Tables] = [");
        for (i, (s, (_, t))) in l.configs.iter().zip(&self.v.tables).enumerate() {
            let of = |x: &layout::Nums| x.values.iter().map(|&x| x as usize).collect::<Vec<_>>();
            let rows = of(&act_rows[i]);
            let errors = of(&s.error);
            let symbol = |s: usize| t.states[s].kernel.iter().find(|i| i.1 > 0).map_or("", |&(p, dot)| g.sym_name(g.prods[p].rhs[dot - 1]));
            let opening: Vec<String> = (0..t.states.len()).filter(|&s| l.errors[errors[s]].bracket > 0).map(|s| format!("{}: {}", s, py_str(symbol(s)))).collect();
            let numbers = |xs: Vec<usize>| list(xs.into_iter().map(|x| x.to_string()), "        ");
            let mut parts = vec![s.reducing.to_string(), numbers(rows.iter().map(|&r| row_ids[r]).collect()), numbers(rows.iter().map(|&r| set_ids[r]).collect()), numbers(of(&s.act_default)), numbers(of(&goto_rows[i])), numbers(errors)];
            parts.push(format!("{{{}}}", opening.join(", ")));
            if fx {
                parts.push(numbers(of(&l.classify.rows[i])));
            }
            self.line(format!("    _Tables(\n        {},\n    ),", parts.join(",\n        ")));
        }
        self.line("]");
        if !c.features.is_empty() {
            self.line(format!("# By the number of the configuration\n_BY_CONFIG: list[int] = {}", nums(self.v.by_config.iter().copied())));
        }
        self.line("\n");
    }

    fn plain_lexer(&mut self) {
        let l = layout::lex_layout(self.c, None);
        let num = |xs: &[u64]| xs.iter().map(|&x| x as usize).collect::<Vec<_>>();
        self.line("# The class of each byte; of each state, the next state by class (0: none), and 1 (skip), a terminal or 0");
        self.line(format!("_LEX_CLASS: list[int] = {}", nums(num(&l.class.values))));
        if compact(self.c) {
            let (other, rows): (Vec<_>, Vec<_>) = l.trans.values.chunks(l.num_classes).map(sparse).unzip();
            self.line("# (The state that most classes lead to is apart)");
            self.line(format!("_LEX_TRANS: list[dict[int, int]] = {}", list(rows.iter().map(|r| dict(r)), "")));
            self.line(format!("_LEX_OTHER: list[int] = {}", nums(num(&other))));
        } else {
            let rows = l.trans.values.chunks(l.num_classes).map(|r| format!("[{}]", tuple_body(&r.iter().map(|x| x.to_string()).collect::<Vec<_>>()).trim_end_matches(',')));
            self.line(format!("_LEX_TRANS: list[list[int]] = {}", list(rows, "")));
        }
        self.line(format!("_LEX_ACCEPT: list[int] = {}", nums(num(&l.accept.values))));
        if self.c.tokens_vary {
            self.line(format!("# By the number of the configuration\n_LEX_STARTS: list[int] = {}\n\n", nums(self.c.lexer_by_config.iter().map(|&k| l.starts[k]))));
        } else {
            self.line(format!("_LEX_START = {}\n\n", l.starts[0]));
        }
    }

    fn plain_api(&self) -> String {
        let (c, pl, n) = (self.c, self.x.plain.as_ref().unwrap(), self.n);
        let (param, arg) = if c.externs.is_empty() { ("", "Externs()") } else { (", externs: Externs", "externs") };
        let multi = !c.features.is_empty();
        let mut out = String::new();
        // The start state of the lexer
        let first = match (compact(c), c.tokens_vary) {
            (false, _) => "",
            (_, false) => ", _LEX_START",
            _ => ", _LEX_STARTS[_config(features)]",
        };
        let features = if multi { format!(", features: {} | None = None", n.features) } else { String::new() };
        if !c.lexers.is_empty() {
            let features = if c.tokens_vary { &features } else { "" };
            out += &format!("def tokenize(text: str{}{}) -> list[Token]:\n    \"\"\"Split the input into tokens. The last token is EOF.\"\"\"\n    return _lex(text, {}{})\n\n\n", param, features, arg, first);
        }
        // What the parse functions take besides the externs, and what is said about it
        let (mut params, mut doc) = (features, String::new());
        if !n.states.is_empty() {
            params += &format!(", states: {} | None = None", n.states);
            doc += "\n    The handlers start with `states`, which does not change.";
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let (r, ty) = (&c.rules[rule], self.x.p.rules[rule]);
            let (base, ret) = (&n.starts[k].base, self.x.ann(ty));
            let state = self.v.tables[0].1.start_states[k];
            let check = r.check.is_some().then(|| self.x.p.code.checks[k]).flatten();
            let doc = match check {
                Some(_) => format!("{}\n    `reports` gets what the check function reports. Without it, a report of an error is a ParseError too.", doc),
                None => doc.clone(),
            };
            let mut params = params.clone();
            if check.is_some() {
                if !n.levels.is_empty() {
                    params += &format!(", levels: {} | None = None", n.levels);
                }
                params += ", reports: list[Report] | None = None";
            }
            let end = if doc.is_empty() { "" } else { "\n    " };
            let body = |tokens: &str| {
                if !compact(c) {
                    let value = pl.get(ty, &format!("_parse({}, {}, max_depth, {})", tokens, state, arg));
                    return match check {
                        None => format!("    return {}\n", value),
                        Some(_) => format!("    value = {}\n", value),
                    };
                }
                let tables = if multi { "_TABLES[_BY_CONFIG[_config(features)]]" } else { "_TABLES[0]" };
                let mut s = String::new();
                let mut host = arg.to_string();
                if c.has_effects() {
                    host = format!("_Host({}", arg);
                    if !n.states.is_empty() {
                        s += &format!("    s = initial_states({}) if states is None else states\n", if c.externs.is_empty() { "" } else { "externs" });
                        host += &format!(", {}({})", n.states, n.state.iter().map(|f| format!("s.{}", f)).collect::<Vec<_>>().join(", "));
                    }
                    host += ")";
                }
                let value = pl.get(ty, &format!("_parse({}, {}, {}, max_depth, {})", tables, tokens, state, host));
                s + &format!("    {} {}\n", if check.is_some() { "value =" } else { "return" }, value)
            };
            let checking = check.map_or(String::new(), |_| format!("    _check_{}(value, {}, {}, reports)\n    return value\n", base, arg, if n.levels.is_empty() { "None" } else { "levels" }));
            if let Some(f) = check {
                let levels = if n.levels.is_empty() { "None".into() } else { format!("{} | None", n.levels) };
                out += &format!("def _check_{}(value: {}, externs: Externs, levels: {}, reports: list[Report] | None) -> None:\n", base, ret, levels);
                out += "    r = _Reporter(levels, [] if reports is None else reports)\n    try:\n";
                out += &format!("        {}(externs, NO_LOC, r, value)\n", self.x.fun(f));
                out += "    except ActionError as e:\n        r.add(Level.ERROR, None, e.message, NO_LOC)\n    except _ActionError as e:\n        r.add(Level.ERROR, None, e.message, e.loc)\n";
                out += "    if reports is None:\n        for report in r.out:\n            if report.level is Level.ERROR:\n                raise ParseError(SyntaxErrorInfo(report.loc, report.message, [], \"\"))\n\n\n";
            }
            if !c.lexers.is_empty() {
                out += &format!("def parse_{}(text: str{}{}, max_depth: int = 1000) -> {}:\n    \"\"\"Parse the whole input as `{}`. Raises ParseError at the first error.{}{}\"\"\"\n{}{}\n\n", base, param, params, ret, r.name, doc, end, body(&format!("_lex(text, {}{})", arg, first)), checking);
            }
            out += &format!("def parse_{}_tokens(tokens: list[Token]{}{}, max_depth: int = 1000) -> {}:\n    \"\"\"Parse the tokens of an external lexer. EOF (kind 0) may be left out at the end.\"\"\"\n{}{}\n\n", base, param, params, ret, body("tokens"), checking);
        }
        out
    }
}
