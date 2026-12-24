//! `--opt style=plain`: a module for compilers of a typed subset of Python (docs/DESIGN.md §6.3). It has
//! the parsing loop and nothing else, and no `Any`: the values on the stack are in a class for each type,
//! and where the lowered code knows that a value is of a constructor, a function checks it.
//!
//! Types and actions are printed by `types.rs` and `body.rs`, as for the full module.

use super::types::Cx;
use super::{program, py_str, style, tuple_body, Emitter, BUILTINS, RUNTIME, STRINGS};
use crate::backend::{action_code, error_info, layout, runtime_for, snake_case, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::{GSym, Grammar, Variants, FIRST_TOKEN};
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

const PLAIN: &str = include_str!("plain.py");

/// What of the runtime of the full module a plain one has too: for its actions, and for the lexer
const SHARED: &[&str] = &[
    "_PLACE", "_fill_in", "_quote", "_text", "_msg", "_i64", "_int_div", "_int_rem", "_int_shl", "_int_shr", "_char_code", "_char_of", "_INT_RE", "_FLOAT_RE", "_py_repr", "_int_of_string",
    "_float_of_string", "_range_loc",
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
            called: called(&p.code),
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

/// Which functions the actions and the values of tokens call, also through others
fn called(code: &Code) -> Vec<bool> {
    struct Calls(Vec<usize>);
    impl Visit for Calls {
        fn stmt(&mut self, s: &Stmt) {
            if let Some(Op::Call { fun, .. }) = s.op() {
                self.0.push(fun.index());
            }
        }
    }
    let mut out = vec![false; code.funs.len()];
    let mut todo: Vec<usize> = code.actions.iter().filter_map(|a| if let ProdAction::Run(f) = a { Some(f.index()) } else { None }).chain(code.tokens.iter().map(|f| f.index())).collect();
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
    refuse(!c.effects.is_empty(), "effects are");
    refuse(!c.guards.is_empty(), "guarded terminals are");
    refuse(c.uses_contexts() || special, "lexical contexts are");
    refuse(!c.kept.is_empty(), "skips with a name are");
    refuse(!c.locales.is_empty(), "locales are");
    refuse(!c.features.is_empty(), "features are");
    refuse(c.rules.iter().any(|r| r.check.is_some()), "`#[check]` is");
    refuse(p.code.types.all.iter().any(|t| matches!(t, Type::Map(..))), "maps are");
    refuse(super::types::has_some(&p), "options in options are");
    let called = called(&p.code);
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
    OutputFile { path: format!("{}.py", snake_case(&c.name)), contents: e.out }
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
        let mut parts = PLAIN.split("\n#@@SHARED@@\n#@@PARSER@@\n");
        let (head, rest) = (parts.next().unwrap(), parts.next().expect("the parts of plain.py"));
        let (lexer, parser) = rest.split_once("#@@PARSER@@\n").expect("the parts of plain.py");
        self.out.push_str(head);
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
        // The actions tell which wrappers and helpers there have to be
        let (x, pl) = (self.x, self.x.plain.as_ref().expect("a plain module"));
        let mut code = String::new();
        super::body::functions(x, &mut code);
        super::body::tokens(x, &mut code);
        let actions = super::body::plain_actions(x, pl, &mut code);
        if lexes {
            code += &self.plain_convert(tokens);
        }
        code += &self.plain_api();
        self.plain_helpers(pl);
        self.out.push_str(&code);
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
                    let mut params: Vec<String> = [(s.externs, "externs: Externs"), (s.loc, "at: Loc")].iter().filter(|p| p.0).map(|p| p.1.to_string()).collect();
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
        self.line(format!("_ACTION_FNS: list[_abc.Callable[[list[Value], list[Loc], Loc, Externs], Value]] = {}", list(actions.iter().cloned(), "")));
        self.line("# The distinct rows of the tables, and the row of each state. Actions: >= 0 shift, -1 accept, <= -2 reduce\n# (production = -code - 2)\n_NO_ACTION = -1000000000");
        let dict = |row: Vec<(usize, i64)>| format!("{{{}}}", row.iter().map(|(k, x)| format!("{}: {}", k, x)).collect::<Vec<_>>().join(", "));
        let (rows, ids) = intern(t.action.iter().map(|r| r.iter().map(|(&k, a)| (k, action_code(a))).collect::<Vec<_>>()));
        self.line(format!("_ACTIONS: list[dict[int, int]] = {}", list(rows.into_iter().map(dict), "")));
        self.line(format!("_ACTION_ROW: list[int] = {}", nums(ids)));
        let (rows, ids) = intern(t.goto.iter().map(|r| r.iter().map(|(&k, &s)| (k, s as i64)).collect::<Vec<_>>()));
        self.line(format!("_GOTOS: list[dict[int, int]] = {}", list(rows.into_iter().map(dict), "")));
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

    fn plain_lexer(&mut self) {
        let l = layout::lex_layout(self.c, None);
        let num = |xs: &[u64]| xs.iter().map(|&x| x as usize).collect::<Vec<_>>();
        self.line("# The class of each byte; of each state, the next state by class (0: none), and 1 (skip), a terminal or 0");
        self.line(format!("_LEX_CLASS: list[int] = {}", nums(num(&l.class.values))));
        let rows = l.trans.values.chunks(l.num_classes).map(|r| format!("[{}]", tuple_body(&r.iter().map(|x| x.to_string()).collect::<Vec<_>>()).trim_end_matches(',')));
        self.line(format!("_LEX_TRANS: list[list[int]] = {}", list(rows, "")));
        self.line(format!("_LEX_ACCEPT: list[int] = {}", nums(num(&l.accept.values))));
        self.line(format!("_LEX_START = {}\n\n", l.starts[0]));
    }

    fn plain_api(&self) -> String {
        let (c, pl) = (self.c, self.x.plain.as_ref().unwrap());
        let (param, arg) = if c.externs.is_empty() { ("", "Externs()") } else { (", externs: Externs", "externs") };
        let mut out = String::new();
        if !c.lexers.is_empty() {
            out += &format!("def tokenize(text: str{}) -> list[Token]:\n    \"\"\"Split the input into tokens. The last token is EOF.\"\"\"\n    return _lex(text, {})\n\n\n", param, arg);
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let (r, ty) = (&c.rules[rule], self.x.p.rules[rule]);
            let (base, ret) = (&self.n.starts[k].base, self.x.ann(ty));
            let call = |tokens: &str| pl.get(ty, &format!("_parse({}, {}, max_depth, {})", tokens, self.v.tables[0].1.start_states[k], arg));
            if !c.lexers.is_empty() {
                out += &format!("def parse_{}(text: str{}, max_depth: int = 1000) -> {}:\n    \"\"\"Parse the whole input as `{}`. Raises ParseError at the first error.\"\"\"\n    return {}\n\n\n", base, param, ret, r.name, call(&format!("_lex(text, {})", arg)));
            }
            out += &format!("def parse_{}_tokens(tokens: list[Token]{}, max_depth: int = 1000) -> {}:\n    \"\"\"Parse the tokens of an external lexer. EOF (kind 0) may be left out at the end.\"\"\"\n    return {}\n\n\n", base, param, ret, call("tokens"));
        }
        out
    }
}
