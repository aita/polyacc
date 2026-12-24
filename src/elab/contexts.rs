//! Lexical contexts (`inside template =`, `#[enter(template)]`, `#[leave]`) and kept skips (§3.6):
//! the declarations of tokens and skips as the lexer sees them, their checks, and the lexer DFAs.

use super::features::{configs, describe_set, When};
use super::{Convert, Elab, LexTarget, LexerInfo};
use crate::ast::{self, Annotation, Decl};
use crate::diag::Diagnostic;
use crate::lexgen::{self, regex::Re, PatternSpec};
use crate::span::Span;
use std::collections::HashSet;

/// A lexical context. The first one, `main`, has what is declared outside of any `inside`.
#[derive(Debug, Clone)]
pub struct ContextInfo {
    pub name: String,
    /// `#[name = "a template"]`
    pub display: Option<String>,
    pub when: Option<When>,
    pub span: Span,
}

impl ContextInfo {
    /// What messages call it
    pub fn show(&self) -> String {
        self.display.clone().unwrap_or_else(|| format!("`{}`", self.name))
    }
}

/// What a token or skip does to the stack of contexts
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Stay,
    /// `#[leave]`: back to the context before; nothing if there is none
    Leave,
    /// `#[enter(c)]`: on to a context (index into `Checked::contexts`)
    Enter(usize),
}

/// One declaration of a token with a pattern, or of a skip. A token may have several, in different
/// contexts.
#[derive(Debug, Clone)]
pub struct LexDecl {
    pub target: LexTarget,
    /// Index into `Checked::contexts`
    pub context: usize,
    pub re: Re,
    /// A literal: it wins over patterns
    pub literal: bool,
    /// How a token's value is made
    pub convert: Option<Convert>,
    pub step: Step,
    /// With the condition of the context
    pub when: Option<When>,
    pub span: Span,
}

/// The attributes of a token or skip, read when the features are known: the token, its
/// declaration in `lex` and its context
pub(super) struct LexAttrs<'a> {
    token: Option<usize>,
    decl: Option<usize>,
    context: usize,
    annotations: &'a [Annotation],
}

const NOTE: &str = "tokens and skips take only `#[when(...)]`, `#[enter(...)]` and `#[leave]`";

impl<'d> Elab<'d> {
    /// The contexts, tokens and skips, in the order of their declarations
    pub(super) fn declare_lexical<'a>(&mut self, spec: &'a ast::Spec) -> Vec<LexAttrs<'a>> {
        self.contexts.push(ContextInfo { name: "main".into(), display: None, when: None, span: spec.name.span });
        for d in &spec.decls {
            let Decl::Inside(x) = d else { continue };
            if x.name.node == "main" {
                self.diags.error(x.name.span, "the context `main` has the tokens that are declared outside of any `inside`");
            } else if let Some(prev) = self.contexts.iter().find(|c| c.name == x.name.node) {
                let d = Diagnostic::error(x.name.span, format!("the context `{}` is declared more than once", x.name.node)).label(prev.span, "first declared here");
                self.diags.push(d);
            } else {
                self.contexts.push(ContextInfo { name: x.name.node.clone(), display: None, when: None, span: x.name.span });
            }
        }
        let mut out = Vec::new();
        for (inside, d) in spec.lexical() {
            // (A context that was reported above has none)
            let Some(context) = inside.map_or(Some(0), |x| self.contexts.iter().position(|c| c.span == x.name.span)) else { continue };
            match d {
                Decl::Tokens(ts) => {
                    for t in ts {
                        let before = self.lex.len();
                        let token = self.declare_token(t, context);
                        let decl = (self.lex.len() > before).then_some(before);
                        if token.is_some() || decl.is_some() {
                            out.push(LexAttrs { token, decl, context, annotations: &t.annotations });
                        }
                    }
                }
                Decl::Skip(s) => {
                    let before = self.lex.len();
                    self.declare_skip(s, context);
                    if self.lex.len() > before {
                        out.push(LexAttrs { token: None, decl: Some(before), context, annotations: &s.annotations });
                    }
                }
                _ => unreachable!(),
            }
        }
        out
    }

    fn declare_skip(&mut self, s: &ast::SkipDecl, context: usize) {
        let kept = match &s.name {
            None => None,
            Some(n) => {
                if let Some(&t) = self.token_by_name.get(&n.node) {
                    let d = Diagnostic::error(n.span, format!("`{}` is a token, and a skip cannot have its name", n.node)).label(self.tokens[t].span, "declared here");
                    self.diags.push(d);
                    return;
                }
                match self.kept.iter().position(|k| k.0 == n.node) {
                    Some(k) => {
                        if let Some(prev) = self.lex.iter().find(|d| d.context == context && d.target == LexTarget::Skip(Some(k))) {
                            let d = Diagnostic::error(n.span, format!("skip `{}` is declared more than once", n.node)).label(prev.span, "first declared here");
                            self.diags.push(d);
                            return;
                        }
                        Some(k)
                    }
                    None => {
                        self.kept.push((n.node.clone(), n.span));
                        Some(self.kept.len() - 1)
                    }
                }
            }
        };
        if let Some(re) = self.parse_regex(&s.re.node, s.re.span) {
            self.lex.push(LexDecl { target: LexTarget::Skip(kept), context, re, literal: false, convert: None, step: Step::Stay, when: None, span: s.re.span });
        }
    }

    pub(super) fn lexical_attrs(&mut self, attrs: Vec<LexAttrs>) {
        let spec = self.spec;
        for d in &spec.decls {
            let Decl::Inside(x) = d else { continue };
            let Some(k) = self.contexts.iter().position(|c| c.span == x.name.span) else { continue };
            for a in &x.annotations {
                match a.name.node.as_str() {
                    "when" => {
                        let w = self.when_attr(a, &self.contexts[k].when.clone(), &format!("the context `{}`", x.name.node));
                        self.contexts[k].when = w.or(self.contexts[k].when.take());
                    }
                    "name" if self.contexts[k].display.is_some() => self.diags.error(a.span, format!("the context `{}` already has a `#[name]`", x.name.node)),
                    "name" => match &a.args[..] {
                        [s] if !s.node.trim().is_empty() => self.contexts[k].display = Some(s.node.clone()),
                        _ => self.diags.error(a.span, "`#[name]` takes a text, e.g. `#[name = \"a template string\"]`"),
                    },
                    _ => self.diags.push(
                        Diagnostic::error(a.name.span, format!("unknown attribute `#[{}]` on a lexical context", a.name.node))
                            .note("a context takes only `#[when(...)]` and `#[name = \"...\"]`, which messages call it by"),
                    ),
                }
            }
        }
        // The conditions of each token's declarations: it exists if one of them does
        let mut whens: Vec<Vec<Option<When>>> = vec![vec![]; self.tokens.len()];
        for t in attrs {
            let what = match (t.token, t.decl.map(|d| self.lex[d].target)) {
                (Some(k), _) => format!("token `{}`", self.tokens[k].display()),
                (_, Some(LexTarget::Skip(Some(k)))) => format!("skip `{}`", self.kept[k].0),
                _ => "this `skip`".to_string(),
            };
            let (mut when, mut step) = (None, Step::Stay);
            for a in t.annotations {
                match a.name.node.as_str() {
                    "when" => {
                        let w = self.when_attr(a, &when, &what);
                        when = w.or(when);
                    }
                    "enter" | "leave" if step != Step::Stay => {
                        self.diags.push(
                            Diagnostic::error(a.span, format!("{} has more than one `#[enter]` or `#[leave]`", what)).note("a token or skip enters one context, or leaves the one it is in"),
                        );
                    }
                    "enter" | "leave" if t.decl.is_none() => {
                        self.diags.push(
                            Diagnostic::error(a.span, format!("{} has no pattern, so it cannot enter or leave a context", what)).note("the lexer never produces it"),
                        );
                    }
                    "leave" if !a.args.is_empty() || a.cond.is_some() => self.diags.error(a.span, "`#[leave]` takes nothing: it goes back to the context before"),
                    "leave" => step = Step::Leave,
                    "enter" => {
                        // The parser takes no `#[enter]` without a name
                        let n = &a.args[0];
                        match self.contexts.iter().position(|c| c.name == n.node) {
                            Some(c) => {
                                self.contexts_used[c] = true;
                                step = Step::Enter(c);
                            }
                            None => {
                                let known: Vec<String> = self.contexts.iter().map(|c| format!("`{}`", c.name)).collect();
                                let d = Diagnostic::error(n.span, format!("unknown lexical context `{}`", n.node));
                                self.diags.push(d.note(format!("declare it with `inside {} =`; there is {}", n.node, known.join(", "))));
                            }
                        }
                    }
                    _ => self.diags.push(Diagnostic::error(a.name.span, format!("unknown attribute `#[{}]` on a token or skip", a.name.node)).note(NOTE)),
                }
            }
            let when = When::and(self.contexts[t.context].when.as_ref(), when.as_ref());
            if let Some(k) = t.token {
                whens[k].push(when.clone());
            }
            if let Some(d) = t.decl {
                (self.lex[d].when, self.lex[d].step) = (when, step);
            }
        }
        for (t, mut ws) in self.tokens.iter_mut().zip(whens) {
            t.when = match ws.len() {
                0 | 1 => ws.pop().flatten(),
                _ => ws.into_iter().collect::<Option<Vec<When>>>().map(|mut ws| {
                    // (Declarations in several contexts often have the same)
                    let all = ws.clone();
                    let mut k = 0..;
                    ws.retain(|w| !all[..k.next().unwrap()].contains(w));
                    if ws.len() == 1 { ws.remove(0) } else { When::Any(ws) }
                }),
            };
        }
    }

    fn describe(&self, d: usize) -> String {
        match self.lex[d].target {
            LexTarget::Token(k) => format!("token `{}`", self.tokens[k].display()),
            LexTarget::Skip(Some(k)) => format!("skip `{}`", self.kept[k].0),
            LexTarget::Skip(None) => "this `skip` pattern".to_string(),
        }
    }

    /// The checks of what enters and leaves contexts, in every configuration. False after an error
    fn check_contexts(&mut self, configs: &[Vec<usize>]) -> bool {
        let n = self.contexts.len();
        for c in 1..n {
            if !self.contexts_used[c] && !self.imported(self.contexts[c].span) {
                let d = Diagnostic::warning(self.contexts[c].span, format!("nothing enters the context `{}`", self.contexts[c].name));
                self.diags.push(d.note(format!("a token or skip enters it with `#[enter({})]`", self.contexts[c].name)));
            }
        }
        // By configuration: the declarations that are there
        let on: Vec<Vec<usize>> = configs.iter().map(|cfg| (0..self.lex.len()).filter(|&d| self.lex[d].when.as_ref().is_none_or(|w| w.eval(cfg))).collect()).collect();
        // Reports what holds in some configurations, once
        let mut ok = true;
        let mut report = |s: &mut Self, error: bool, holds: Vec<bool>, d: Diagnostic| {
            if holds.contains(&true) {
                ok &= !error;
                s.diags.push(match describe_set(&s.features, configs, &holds) {
                    Some(when) => d.note(when),
                    None => d,
                });
            }
        };
        let there = |c: usize, cfg: &[usize], s: &Self| s.contexts[c].when.as_ref().is_none_or(|w| w.eval(cfg));
        for d in 0..self.lex.len() {
            let (context, span) = (self.lex[d].context, self.lex[d].span);
            let what = self.describe(d);
            match self.lex[d].step {
                Step::Stay => {}
                Step::Leave if context == 0 => {
                    let holds = on.iter().map(|on| on.contains(&d) && !on.iter().any(|&e| self.lex[e].step == Step::Enter(0))).collect();
                    let e = Diagnostic::error(span, format!("{} leaves the context `main`, which nothing enters", what));
                    report(self, true, holds, e.note("a token of another context enters it with `#[enter(main)]`"));
                }
                Step::Leave => {}
                Step::Enter(c) => {
                    let name = self.contexts[c].name.clone();
                    let holds: Vec<bool> = on.iter().zip(configs).map(|(on, cfg)| on.contains(&d) && !there(c, cfg, self)).collect();
                    let e = Diagnostic::error(span, format!("{} enters the context `{}`, which is not there", what, name));
                    report(self, true, holds.clone(), e.note("give the token the `#[when(...)]` of the context").label(self.contexts[c].span, "declared here"));
                    let leaves = |on: &[usize]| on.iter().any(|&e| self.lex[e].context == c && self.lex[e].step == Step::Leave);
                    let holds = on.iter().zip(holds).map(|(on, reported)| !reported && on.contains(&d) && !leaves(on)).collect();
                    let e = Diagnostic::error(span, format!("{} enters the context `{}`, which nothing leaves", what, name));
                    let e = if c > 0 { e.label(self.contexts[c].span, "declared here") } else { e };
                    report(self, true, holds, e.note(format!("one of the tokens or skips of `{}` needs `#[leave]`", name)));
                }
            }
            // What a kept skip covers with the context it enters is one piece
            if let (LexTarget::Skip(Some(_)), Step::Enter(first)) = (self.lex[d].target, self.lex[d].step) {
                let mut inner = vec![first];
                let mut k = 0;
                while k < inner.len() {
                    let at = inner[k];
                    for e in self.lex.iter().filter(|e| e.context == at) {
                        if let Step::Enter(c) = e.step {
                            if !inner.contains(&c) {
                                inner.push(c);
                            }
                        }
                    }
                    k += 1;
                }
                for e in 0..self.lex.len() {
                    if inner.contains(&self.lex[e].context) && self.lex[e].target != LexTarget::Skip(None) {
                        let holds = on.iter().map(|on| on.contains(&d) && on.contains(&e)).collect();
                        let m = format!("{} is in the context `{}`, which is part of {}", self.describe(e), self.contexts[self.lex[e].context].name, what);
                        let m = Diagnostic::error(self.lex[e].span, m).label(span, "this covers everything up to its `#[leave]` as one piece");
                        report(self, true, holds, m.note("such a context has only skips without names"));
                    }
                }
            }
        }
        // `}` leaves, but `{` does not enter: the first `}` of a pair leaves
        for (open, close) in [("{", "}"), ("(", ")"), ("[", "]")] {
            let of = |s: &Self, text: &str| -> Vec<usize> {
                (0..s.lex.len()).filter(|&d| matches!(s.lex[d].target, LexTarget::Token(k) if s.tokens[k].literal.as_deref() == Some(text)) && s.lex[d].literal).collect()
            };
            for l in of(self, close) {
                for e in of(self, open) {
                    let (a, b) = (&self.lex[e], &self.lex[l]);
                    if (a.step, b.step) != (Step::Stay, Step::Leave) || a.context != b.context {
                        continue;
                    }
                    let holds = on.iter().map(|on| on.contains(&l) && on.contains(&e)).collect();
                    let c = &self.contexts[self.lex[e].context].name;
                    let d = Diagnostic::warning(self.lex[e].span, format!("{} enters no context, but {} leaves one", self.describe(e), self.describe(l)))
                        .label(self.lex[l].span, format!("this leaves `{}` also where it closes a `{}`", c, open))
                        .note(format!("with `#[enter({})]` before `token {:?}`, each goes back to where the other was", c, open));
                    report(self, false, holds, d);
                }
            }
        }
        ok
    }

    /// One lexer for each distinct set of patterns that exist together in some configuration
    pub(super) fn build_lexers(&mut self) -> (Vec<LexerInfo>, Vec<usize>) {
        let configs = configs(&self.features);
        if self.lex.is_empty() || self.diags.has_errors() {
            return (vec![], vec![0; configs.len()]);
        }
        let mut ok = true;
        for d in &self.lex {
            if d.re.nullable() {
                self.diags.error(d.span, "this pattern matches the empty string; the lexer would loop forever");
                ok = false;
            }
        }
        if !ok || !self.check_contexts(&configs) {
            return (vec![], vec![0; configs.len()]);
        }
        let mut lexers: Vec<LexerInfo> = Vec::new();
        let mut by_config = Vec::new();
        // The warnings about a declaration, once
        let mut warned = HashSet::new();
        for cfg in &configs {
            let set: Vec<usize> = (0..self.lex.len()).filter(|&d| self.lex[d].when.as_ref().is_none_or(|w| w.eval(cfg))).collect();
            match lexers.iter().position(|l| l.decls == set) {
                Some(i) => by_config.push(i),
                None => {
                    by_config.push(lexers.len());
                    let Some(l) = self.build_lexer(set, &mut warned) else { return (vec![], vec![0; configs.len()]) };
                    lexers.push(l);
                }
            }
        }
        // Tokens without a pattern are never produced by the generated lexer
        for t in &self.tokens {
            if t.pattern.is_none() && t.guarded.is_none() {
                let d = Diagnostic::warning(t.span, format!("token `{}` has no pattern, so the generated lexer never produces it", t.display()))
                    .note("this is fine only if you feed tokens from an external lexer");
                self.diags.push(d);
            }
        }
        (lexers, by_config)
    }

    /// The lexer of the declarations `set`
    fn build_lexer(&mut self, set: Vec<usize>, warned: &mut HashSet<(usize, usize)>) -> Option<LexerInfo> {
        let mut dfas = Vec::new();
        let mut starts = vec![None; self.contexts.len()];
        for (c, first) in starts.iter_mut().enumerate() {
            // The patterns of the context, as places in `set`
            let own: Vec<usize> = (0..set.len()).filter(|&i| self.lex[set[i]].context == c).collect();
            if own.is_empty() && c > 0 {
                continue;
            }
            // On equal-length matches: literals first, then declaration order
            let specs: Vec<PatternSpec> =
                own.iter().enumerate().map(|(i, &d)| PatternSpec { re: self.lex[set[d]].re.clone(), priority: if self.lex[set[d]].literal { 0 } else { 1 }, id: i }).collect();
            let decl = |p: usize| set[own[p]];
            let b = match lexgen::build(&specs) {
                Ok(b) => b,
                Err(lexgen::TooLarge) => {
                    let spans: Vec<Span> = (0..own.len()).map(|p| self.lex[decl(p)].span).collect();
                    self.lexer_too_large(&spans, &specs);
                    return None;
                }
            };
            for (loser, winner) in b.shadowed {
                let (l, w) = (decl(loser), decl(winner));
                // (Without contexts, each configuration reports its own)
                if self.contexts.len() > 1 && !warned.insert((l, w)) {
                    continue;
                }
                let msg = match self.lex[l].target {
                    LexTarget::Token(_) => format!("{} can never be produced by the lexer", self.describe(l)),
                    LexTarget::Skip(_) => format!("{} never takes effect", self.describe(l)),
                };
                let d = Diagnostic::warning(self.lex[l].span, msg)
                    .label(self.lex[w].span, format!("every input it matches is taken by {}, which has higher priority", self.describe(w)))
                    .note("for the same match length, literal tokens win, then the token declared first");
                self.diags.push(d);
            }
            for p in b.splits {
                self.diags.push(
                    Diagnostic::error(self.lex[decl(p)].span, "a match of this pattern may end inside a UTF-8 character")
                        .note("`\\xHH` above `\\x7F` is one byte of a character; write the character itself, `\\u{...}`, or `[^\\x00-\\x7F]` for any that is not ASCII"),
                );
            }
            // In a context of skips only, every text is meant to be skipped
            if c > 0 && own.iter().all(|&i| matches!(self.lex[set[i]].target, LexTarget::Skip(_))) && warned.insert((usize::MAX, c)) {
                if let Some(ch) = b.dfa.unmatched_char() {
                    let name = &self.contexts[c].name;
                    let d = Diagnostic::warning(self.contexts[c].span, format!("the context `{}` only skips, but nothing in it matches {:?} alone", name, ch.to_string()));
                    self.diags.push(d.note("where nothing matches, there is a lexical error; `skip /./` and `skip /\\n/` match any character").clone());
                }
            }
            *first = Some(dfas.len());
            let mut dfa = b.dfa;
            for a in dfa.accept.iter_mut().flatten() {
                *a = own[*a];
            }
            dfas.push(dfa);
        }
        let dfa = if dfas.len() == 1 {
            starts[0] = Some(0);
            dfas.pop().unwrap()
        } else {
            let (dfa, at) = lexgen::merge(&dfas, &(0..dfas.len()).map(|d| (d, 0)).collect::<Vec<_>>());
            for s in starts.iter_mut().flatten() {
                *s = at[*s];
            }
            dfa
        };
        Some(LexerInfo { dfa, targets: set.iter().map(|&d| self.lex[d].target).collect(), decls: set, starts })
    }

    /// Reports that a lexer has too many states: at a pattern that has too many on its own, or
    /// at the one with which the lexer gets too large.
    fn lexer_too_large(&mut self, spans: &[Span], specs: &[PatternSpec]) {
        let alone = (0..specs.len()).find(|&k| lexgen::build(&specs[k..k + 1]).is_err());
        let k = alone.unwrap_or_else(|| {
            // `build` fails for the first n patterns from some n on
            let (mut ok, mut bad) = (1, specs.len());
            while bad - ok > 1 {
                let mid = (ok + bad) / 2;
                if lexgen::build(&specs[..mid]).is_ok() {
                    ok = mid;
                } else {
                    bad = mid;
                }
            }
            bad - 1
        });
        let what = if alone.is_some() { "this pattern needs" } else { "with this pattern, the lexer needs" };
        self.diags.push(
            Diagnostic::error(spans[k], format!("{} too many states (more than {})", what, lexgen::MAX_STATES))
                .note("a repetition `{n}` after something that may start at many places, as in `(a|b)*a(a|b){20}`, doubles them n times"),
        );
    }
}
