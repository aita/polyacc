//! `locale` declarations: messages in other languages (docs/DESIGN.md §7.6).
//!
//! In a spec with a locale, what `fail(...)` and the reports of checks say is not the English text
//! but its *source*, a string that keeps the template and the arguments apart:
//!
//! - `\1 t \3` is the message `t`, and `\1 t \2 a \2 b \3` the template `t` with the arguments `a`
//!   and `b`, which are sources too;
//! - what is outside of these is text that no locale translates. In it `\1` to `\4` are written `\4`
//!   and `A` to `D` (`Builtin::Quote`).
//!
//! The runtimes make the English message from it at once, and those of the locales on request. As
//! the source is put together by `++`, the backends print it like any other string.
//!
//! In a template with arguments `{0}` is the first, and `{{0}` stands for the text `{0}`.

use super::texpr::{Callee, TExpr, TExprKind};
use super::types::{Builtin, Ty};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// A `locale`: all declarations of that name together
#[derive(Debug, Clone)]
pub struct LocaleInfo {
    pub name: String,
    /// Sorted by their keys
    pub entries: Vec<LocaleEntry>,
    /// The name in the first declaration
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LocaleEntry {
    pub key: String,
    pub text: String,
    pub key_span: Span,
    pub text_span: Span,
}

/// The templates of the runtimes. The number of arguments is that of the placeholders.
pub mod system {
    /// Of every parser
    pub const SYNTAX: &[&str] = &[
        "expected {0}, found {1}",
        "expected {0} after {1}, found {2}",
        "unexpected {0}",
        "unexpected {0} after {1}",
        "{0}, {1}",
        "{0} or {1}",
        "end of input",
        "{0} (and 1 more error)",
        "{0} (and {1} more errors)",
    ];
    /// Of LR parsers, which look at one stack
    pub const LR: &[&str] = &["expected {0} before {1}", "expected {0} at end of input", "{0}; {1} at {2} has no matching {3}"];
    pub const GLR: &[&str] = &["ambiguous input: {0} ways to read this as {1}", "too ambiguous: gave up after {0} reductions"];
    /// Of values whose types hold themselves
    pub const NESTING: &[&str] = &["nested too deeply: more than {0} levels"];
    pub const LEXER: &[&str] = &["unexpected character {0}"];
    /// Of lexers with contexts
    pub const CONTEXTS: &[&str] = &["end of input inside {0}, which begins at {1}", "lexical contexts are nested too deeply (more than {0})"];
    /// Of parsers with features
    pub const DIALECTS: &[&str] = &["requires {0}", "{0} requires {1}"];
    pub const REPAIR: &[&str] = &["{0} (repaired by {1})", "inserting {0}", "deleting {0}", "replacing {0} with {1}"];
    pub const INT: &[&str] = &["parse_int: invalid integer {0}", "parse_int: integer out of range {0}"];
    pub const FLOAT: &[&str] = &["parse_float: invalid float {0}"];
    /// Of `parse_int` with a base
    pub const BASE: &[&str] = &["parse_int: the base {0} is not between 2 and 36"];
    pub const UNESCAPE: &[&str] = &["unescape: invalid escape {0}"];
    pub const DIV: &[&str] = &["division by zero", "integer overflow in division"];
    /// Of OCaml, with integers of 63 bits
    pub const OVERFLOW: &[&str] = &["integer overflow"];
    pub const SHIFT: &[&str] = &["shift count out of range: {0}"];
    /// Of tokens that a program makes itself
    pub const TOKENS: &[&str] = &["unknown token kind {0}", "invalid token"];
    pub const ALL: &[&[&str]] = &[SYNTAX, LR, GLR, NESTING, LEXER, CONTEXTS, DIALECTS, REPAIR, INT, FLOAT, BASE, UNESCAPE, DIV, OVERFLOW, SHIFT, TOKENS];
}

/// The placeholders of a template
pub fn placeholders(t: &str) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{' {
            let escaped = b.get(i + 1) == Some(&b'{');
            let from = i + 1 + escaped as usize;
            let n = b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
            if n > 0 && b.get(from + n) == Some(&b'}') {
                if let (false, Ok(k)) = (escaped, t[from..from + n].parse()) {
                    out.insert(k);
                }
                i = from + n;
            }
        }
        i += 1;
    }
    out
}

/// Literal text as a part of a template with arguments
fn escape(t: &str) -> String {
    let mut out = String::new();
    for (i, c) in t.char_indices() {
        if c == '{' {
            let digits = t[i + 1..].bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && t[i + 1 + digits..].starts_with('}') {
                out.push('{');
            }
        }
        out.push(c);
    }
    out
}

/// Text as a part of a source
pub fn quote(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars() {
        match c {
            '\u{1}'..='\u{4}' => out.extend(['\u{4}', (c as u8 + 0x40) as char]),
            c => out.push(c),
        }
    }
    out
}

/// The parts of `a ++ b ++ c`, if it is that
fn parts(e: &TExpr) -> Option<Vec<&TExpr>> {
    let TExprKind::Call(Callee::Builtin(Builtin::StringConcat), args) = &e.kind else { return None };
    let TExprKind::List(es) = &args[0].kind else { return None };
    let mut out = Vec::new();
    for e in es {
        match parts(e) {
            Some(ps) => out.extend(ps),
            None => out.push(e),
        }
    }
    Some(out)
}

/// What the messages of a spec are made of
struct Messages<'a> {
    funs: &'a [FunInfo],
    /// Whether the value of a function is a message: it has a text of the spec in it
    speaks: Vec<bool>,
}

impl Messages<'_> {
    /// Whether there is a text of the spec in the value, so that it is a message and not only data
    fn speaks(&self, e: &TExpr) -> bool {
        match &e.kind {
            TExprKind::Str(s) => !s.is_empty(),
            TExprKind::Let(_, _, b) => self.speaks(b),
            TExprKind::If(_, a, b) => self.speaks(a) || self.speaks(b),
            TExprKind::Match(_, arms) => arms.iter().any(|a| self.speaks(&a.body)),
            TExprKind::Call(Callee::Fun(f), _) => self.speaks[*f],
            _ => parts(e).is_some_and(|ps| ps.iter().any(|p| self.speaks(p))),
        }
    }

    /// The templates of a message, with where they are
    fn templates(&self, e: &TExpr, out: &mut Vec<(String, usize, Span)>) {
        match &e.kind {
            TExprKind::Str(s) if !s.is_empty() => out.push((s.clone(), 0, e.span)),
            TExprKind::Let(_, _, b) => self.templates(b, out),
            TExprKind::If(_, a, b) => [a, b].iter().for_each(|x| self.templates(x, out)),
            TExprKind::Match(_, arms) => arms.iter().for_each(|a| self.templates(&a.body, out)),
            _ => {
                if let Some(ps) = parts(e) {
                    let (t, args) = template(&ps);
                    if let Some(t) = t {
                        out.push((t, args.len(), e.span));
                    }
                    args.iter().for_each(|a| self.templates(a, out));
                }
            }
        }
    }

    /// The source of a message; `clone[f]` is the function that gives that of `f`'s value
    fn source(&self, e: &TExpr, clones: &[usize]) -> TExpr {
        let mk = |kind| TExpr { kind, ty: Ty::String, span: e.span };
        let text = |s: &str| mk(TExprKind::Str(s.to_string()));
        let of = |e: &TExpr| Box::new(self.source(e, clones));
        match &e.kind {
            TExprKind::Str(s) if s.is_empty() => e.clone(),
            TExprKind::Str(s) => text(&format!("\u{1}{}\u{3}", quote(s))),
            TExprKind::Let(p, a, b) => mk(TExprKind::Let(p.clone(), a.clone(), of(b))),
            TExprKind::If(c, a, b) => mk(TExprKind::If(c.clone(), of(a), of(b))),
            TExprKind::Match(s, arms) => {
                let arms = arms.iter().map(|a| texpr::TArm { body: self.source(&a.body, clones), ..a.clone() }).collect();
                mk(TExprKind::Match(s.clone(), arms))
            }
            // (It does not return)
            TExprKind::Fail(..) => e.clone(),
            TExprKind::Call(Callee::Fun(f), args) if self.speaks[*f] => mk(TExprKind::Call(Callee::Fun(clones[*f]), args.clone())),
            // Digits need no quoting
            TExprKind::Call(Callee::Builtin(Builtin::StringOfInt), _) => e.clone(),
            _ => match parts(e) {
                Some(ps) => {
                    let (t, args) = template(&ps);
                    let mut es = Vec::new();
                    if let Some(t) = &t {
                        es.push(text(&format!("\u{1}{}", quote(t))));
                    }
                    for a in args {
                        if t.is_some() {
                            es.push(text("\u{2}"));
                        }
                        es.push(self.source(a, clones));
                    }
                    if t.is_some() {
                        es.push(text("\u{3}"));
                    }
                    let list = TExpr { kind: TExprKind::List(es), ty: Ty::list(Ty::String), span: e.span };
                    mk(TExprKind::Call(Callee::Builtin(Builtin::StringConcat), vec![list]))
                }
                None => mk(TExprKind::Call(Callee::Builtin(Builtin::Quote), vec![e.clone()])),
            },
        }
    }
}

/// The template of a chain, unless it has no text, and its arguments
fn template<'e>(parts: &[&'e TExpr]) -> (Option<String>, Vec<&'e TExpr>) {
    let args: Vec<&TExpr> = parts.iter().copied().filter(|p| !matches!(p.kind, TExprKind::Str(_))).collect();
    let mut t = String::new();
    let mut some = false;
    let mut n = 0;
    for p in parts {
        match &p.kind {
            TExprKind::Str(s) => {
                some |= !s.is_empty();
                t.push_str(s);
            }
            _ => {
                t.push('\0');
                n += 1;
            }
        }
    }
    if n > 0 {
        // The texts are escaped as a whole: "{" ++ "0}" is written {0} too
        let texts: Vec<String> = t.split('\0').map(escape).collect();
        t = texts[0].clone();
        for (i, s) in texts[1..].iter().enumerate() {
            t.push_str(&format!("{{{}}}{}", i, s));
        }
    }
    (some.then_some(t), args)
}

/// Every message in an expression: the argument of `fail` and those of reports
fn each_message<'e>(e: &'e TExpr, f: &mut dyn FnMut(&'e TExpr)) {
    match &e.kind {
        TExprKind::Fail(m, _) => f(m),
        TExprKind::Call(Callee::Report(_), args) => f(&args[1]),
        _ => {}
    }
    e.children().into_iter().for_each(|x| each_message(x, f));
}

fn rewrite(e: &mut TExpr, f: &dyn Fn(&TExpr) -> TExpr) {
    e.children_mut().into_iter().for_each(|x| rewrite(x, f));
    match &mut e.kind {
        TExprKind::Fail(m, _) => **m = f(m),
        TExprKind::Call(Callee::Report(_), args) => args[1] = f(&args[1]),
        _ => {}
    }
}

/// A message that a spec can make
#[derive(Debug, Clone)]
pub struct Template {
    pub text: String,
    /// The number of arguments
    pub args: usize,
}

impl Elab<'_> {
    pub(super) fn declare_locales(&mut self, spec: &ast::Spec) {
        for d in &spec.decls {
            let Decl::Locale(l) = d else { continue };
            let k = self.locales.iter().position(|x| x.name == l.name.node).unwrap_or_else(|| {
                self.locales.push(LocaleInfo { name: l.name.node.clone(), entries: vec![], span: l.name.span });
                self.locales.len() - 1
            });
            if l.name.node.is_empty() {
                self.diags.error(l.name.span, "a locale needs a name, such as `ja`");
            }
            for e in &l.entries {
                if let Some(prev) = self.locales[k].entries.iter().find(|x| x.key == e.key.node) {
                    let d = Diagnostic::error(e.key.span, format!("locale `{}` translates {:?} more than once", l.name.node, e.key.node));
                    self.diags.push(d.label(prev.key_span, "first translated here"));
                    continue;
                }
                let entry = LocaleEntry { key: e.key.node.clone(), text: e.text.node.clone(), key_span: e.key.span, text_span: e.text.span };
                self.locales[k].entries.push(entry);
            }
        }
        for l in &mut self.locales {
            l.entries.sort_by(|a, b| a.key.cmp(&b.key));
        }
    }

    /// The expressions that can have messages in them
    fn speaking(&mut self) -> Vec<&mut TExpr> {
        let mut out: Vec<&mut TExpr> = Vec::new();
        out.extend(self.rules.iter_mut().flat_map(|r| &mut r.alts).map(|a| &mut a.action));
        out.extend(self.funs.iter_mut().map(|f| &mut f.body));
        out.extend(self.handlers.iter_mut().flat_map(|h| std::iter::once(&mut h.init).chain(h.clauses.iter_mut().map(|c| &mut c.body))));
        out.extend(self.guards.iter_mut().map(|g| &mut g.expr));
        out.extend(&mut self.token_values);
        out
    }

    /// Collect the templates. With locales, make every message its source too
    pub(super) fn message_sources(&mut self) -> Vec<Template> {
        let funs = self.funs.clone();
        let mut m = Messages { funs: &funs, speaks: vec![false; funs.len()] };
        loop {
            let next: Vec<bool> = m.funs.iter().map(|f| f.ret == Ty::String && m.speaks(&f.body)).collect();
            if next == m.speaks {
                break;
            }
            m.speaks = next;
        }
        // The functions that give a message: those called for one, and by these
        let mut needed: BTreeSet<usize> = BTreeSet::new();
        let mut found: BTreeMap<String, usize> = BTreeMap::new();
        {
            fn calls(m: &Messages, e: &TExpr, out: &mut Vec<usize>) {
                match &e.kind {
                    TExprKind::Call(Callee::Fun(f), _) if m.speaks[*f] => out.push(*f),
                    TExprKind::Let(_, _, b) => calls(m, b, out),
                    TExprKind::If(_, a, b) => [a, b].iter().for_each(|x| calls(m, x, out)),
                    TExprKind::Match(_, arms) => arms.iter().for_each(|a| calls(m, &a.body, out)),
                    _ => parts(e).into_iter().flatten().for_each(|p| calls(m, p, out)),
                }
            }
            let mut todo = Vec::new();
            let mut templates = Vec::new();
            for e in self.speaking() {
                each_message(e, &mut |x| {
                    calls(&m, x, &mut todo);
                    m.templates(x, &mut templates);
                });
            }
            while let Some(f) = todo.pop() {
                if needed.insert(f) {
                    calls(&m, &funs[f].body, &mut todo);
                    m.templates(&funs[f].body, &mut templates);
                }
            }
            for (t, n, _) in templates {
                found.insert(t, n);
            }
        }
        let found = found.into_iter().map(|(text, args)| Template { text, args }).collect();
        if self.locales.is_empty() {
            return found;
        }
        let mut clones = vec![usize::MAX; funs.len()];
        for (k, &f) in needed.iter().enumerate() {
            clones[f] = funs.len() + k;
        }
        for &f in &needed {
            let mut name = format!("{}_message", funs[f].name);
            while self.funs.iter().any(|x| x.name == name) || self.externs.iter().any(|x| x.name == name) || Builtin::from_name(&name).is_some() {
                name.push('_');
            }
            self.funs.push(FunInfo { name, body: m.source(&funs[f].body, &clones), ..funs[f].clone() });
        }
        for e in self.speaking() {
            rewrite(e, &|x| m.source(x, &clones));
        }
        found
    }
}

// ---------------- The messages of a spec ----------------

/// The names in messages, in the order of the grammar: of what is expected, of tokens that have no
/// text of their own, and of lexical contexts
fn names(c: &Checked, g: &crate::grammar::Grammar, v: &crate::grammar::Variants) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |s: &str| {
        if seen.insert(s.to_string()) {
            out.push(s.to_string());
        }
    };
    let mut expected = BTreeSet::new();
    for (g, t) in &v.tables {
        for cat in crate::backend::error_info(c, g, t).categories {
            // (one without a name is for recovery)
            if !cat.name.is_empty() {
                expected.insert(cat.name);
            }
        }
    }
    let nonterms = crate::backend::nonterm_names(c, g);
    let repaired: HashSet<usize> = if c.repair { crate::backend::repair_tables(c, g).nts.iter().map(|x| x.0).collect() } else { HashSet::new() };
    for (n, name) in nonterms.iter().enumerate() {
        // The names in backquotes are symbols, not words; the rules of `#[missing]` are never read
        if expected.remove(name) || (c.glr && !g.nonterms[n].name.starts_with("%missing") || repaired.contains(&n)) && !name.starts_with('`') {
            add(name);
        }
    }
    expected.iter().for_each(|s| add(s));
    for (t, i) in c.tokens.iter().zip(crate::grammar::FIRST_TOKEN..) {
        if t.literal.is_none() {
            add(&g.terminals[i].name);
        }
    }
    if c.uses_contexts() {
        c.contexts.iter().filter_map(|x| x.display.as_deref()).for_each(&mut add);
    }
    out
}

/// The messages that the parser of a spec can give, but for those of externs, with their numbers of
/// arguments: those of the runtime, names, those of the spec
pub fn messages(c: &Checked, g: &crate::grammar::Grammar, v: &crate::grammar::Variants) -> Vec<Template> {
    use system::*;
    let mut sets: Vec<&[&str]> = vec![SYNTAX];
    sets.push(if c.glr { GLR } else { LR });
    if (0..c.types.decls.len()).any(|t| holds_itself(&c.types, TypeId(t as u32))) {
        sets.push(NESTING);
    }
    if !c.lexers.is_empty() {
        sets.push(LEXER);
    }
    if c.uses_contexts() {
        sets.push(CONTEXTS);
    }
    if c.repair {
        sets.push(REPAIR);
    }
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    if dialects.is_some() {
        sets.push(DIALECTS);
    }
    let uses = |f: &dyn Fn(&TExpr) -> bool| {
        fn any(e: &TExpr, f: &dyn Fn(&TExpr) -> bool) -> bool {
            f(e) || e.children().into_iter().any(|x| any(x, f))
        }
        c.rules.iter().flat_map(|r| &r.alts).any(|a| any(&a.action, f))
            || c.funs.iter().any(|x| any(&x.body, f))
            || c.guards.iter().any(|x| any(&x.expr, f))
            || c.token_values.iter().any(|x| any(x, f))
            || c.handlers.iter().any(|h| any(&h.init, f) || h.clauses.iter().any(|x| any(&x.body, f)))
    };
    let calls = |b: Builtin| c.tokens.iter().any(|t| t.convert == Some(Convert::Builtin(b))) || uses(&|e| matches!(&e.kind, TExprKind::Call(Callee::Builtin(x), _) if *x == b));
    let op = |a: ast::BinOp, b: ast::BinOp| uses(&|e| matches!(&e.kind, TExprKind::Binary(x, ..) if *x == a || *x == b));
    if calls(Builtin::IntOfBase) {
        sets.push(BASE);
    }
    if calls(Builtin::Unescape) {
        sets.push(UNESCAPE);
    }
    if calls(Builtin::IntOfString) || calls(Builtin::IntOfBase) {
        sets.push(INT);
    }
    if calls(Builtin::FloatOfString) || calls(Builtin::FloatOfHex) {
        sets.push(FLOAT);
    }
    if op(ast::BinOp::Div, ast::BinOp::Rem) {
        sets.push(DIV);
    }
    if op(ast::BinOp::Shl, ast::BinOp::Shr) {
        sets.push(SHIFT);
    }
    let mut out: Vec<Template> = sets.concat().iter().map(|t| Template { text: t.to_string(), args: placeholders(t).len() }).collect();
    out.extend(names(c, g, v).into_iter().map(|text| Template { text, args: 0 }));
    // The names of constructs, and conditions
    for x in dialects.iter().flat_map(|d| &d.conditions).flat_map(|x| [&x.what, &x.text]) {
        if !x.is_empty() && !x.starts_with('"') && !out.iter().any(|t| t.text == *x) {
            out.push(Template { text: x.clone(), args: 0 });
        }
    }
    for t in &c.templates {
        if !out.iter().any(|x| x.text == t.text) {
            out.push(t.clone());
        }
    }
    out
}

fn holds_itself(types: &TypeTable, t: TypeId) -> bool {
    let mut seen = vec![false; types.decls.len()];
    let mut todo = Ty::Named(t).parts(types);
    while let Some(x) = todo.pop() {
        if let Ty::Named(n) = x {
            if n == t {
                return true;
            }
            if std::mem::replace(&mut seen[n.0 as usize], true) {
                continue;
            }
        }
        todo.extend(x.parts(types));
    }
    false
}

/// The entries that a locale lacks
pub fn missing<'m>(l: &LocaleInfo, all: &'m [Template]) -> Vec<&'m Template> {
    all.iter().filter(|t| l.entries.binary_search_by(|e| e.key.as_str().cmp(&t.text)).is_err()).collect()
}

/// Check the locales against the messages of the spec
pub fn check(c: &Checked, g: &crate::grammar::Grammar, v: &crate::grammar::Variants, diags: &mut Diagnostics) {
    if c.locales.is_empty() {
        return;
    }
    let all = messages(c, g, v);
    let mut known: HashMap<String, usize> = system::ALL.concat().iter().map(|t| (t.to_string(), placeholders(t).len())).collect();
    known.extend(all.iter().map(|t| (t.text.clone(), t.args)));
    for l in &c.locales {
        for e in &l.entries {
            match known.get(&e.key) {
                Some(0) => {
                    // Without arguments the text is taken as it is
                    if let Some(k) = placeholders(&e.text).difference(&placeholders(&e.key)).next() {
                        diags.push(Diagnostic::warning(e.text_span, format!("there is no `{{{}}}` in the message, so this is text", k)));
                    }
                }
                Some(&n) => {
                    let used = placeholders(&e.text);
                    if let Some(k) = used.iter().find(|&&k| k >= n) {
                        let d = Diagnostic::error(e.text_span, format!("there is no `{{{}}}` in the message", k));
                        diags.push(d.label(e.key_span, format!("it has {}", list(0..n))));
                    } else if used.len() < n {
                        let d = Diagnostic::warning(e.text_span, format!("the translation leaves out {}", list((0..n).filter(|k| !used.contains(k)))));
                        diags.push(d);
                    }
                }
                // (An extern makes messages that polypact does not see)
                None if !c.externs.is_empty() => {}
                None => {
                    let mut d = Diagnostic::warning(e.key_span, format!("no message of the parser is {:?}", e.key));
                    let near = known.keys().filter(|k| near(k, &e.key)).min();
                    if let Some(k) = near {
                        d = d.note(format!("did you mean {:?}?", k));
                    }
                    diags.push(d);
                }
            }
        }
        let missing = missing(l, &all);
        if let Some(first) = missing.first() {
            let what = match missing.len() {
                1 => format!("{:?}", first.text),
                n => format!("{} messages, such as {:?}", n, first.text),
            };
            let d = Diagnostic::warning(l.span, format!("locale `{}` does not translate {}", l.name, what));
            diags.push(d.note(format!("`polypact locale <spec> {}` prints what is missing", l.name)));
        }
    }
}

fn list(ks: impl Iterator<Item = usize>) -> String {
    ks.map(|k| format!("`{{{}}}`", k)).collect::<Vec<_>>().join(", ")
}

/// Whether two texts are the same but for a few characters
fn near(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let max = a.len().max(b.len());
    if a.len().abs_diff(b.len()) * 4 > max || max > 200 {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let sub = diag + (x != y) as usize;
            diag = row[j + 1];
            row[j + 1] = sub.min(diag + 1).min(row[j] + 1);
        }
    }
    row[b.len()] * 4 <= max
}

/// `polypact locale SPEC ja`: a declaration of the messages that the locale lacks
pub fn skeleton(c: &Checked, g: &crate::grammar::Grammar, v: &crate::grammar::Variants, name: &str) -> Option<String> {
    let all = messages(c, g, v);
    let missing: Vec<&Template> = match c.locales.iter().find(|l| l.name == name) {
        Some(l) => missing(l, &all),
        None => all.iter().collect(),
    };
    if missing.is_empty() {
        return None;
    }
    let word = name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let name = if word { name.to_string() } else { literal(name) };
    let mut out = format!("locale {} =\n", name);
    for t in missing {
        let key = literal(&t.text);
        out.push_str(&format!("  | {} -> {}\n", key, key));
    }
    Some(out)
}

/// A string literal of Pact
fn literal(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        assert_eq!(placeholders("a {0} {{1} {2} {x} {").into_iter().collect::<Vec<_>>(), [0, 2]);
        assert_eq!(escape("{0} { {a} {12}"), "{{0} { {a} {{12}");
        assert_eq!(quote("a\u{1}\u{4}"), "a\u{4}A\u{4}D");
        assert!(near("expected {0}, found {1}", "expected {0}, fuond {1}"));
        assert!(!near("a", "b"));
    }
}
