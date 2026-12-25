//! Random valid sentences of a grammar: `polypact generate`, and the valid inputs of the
//! cross-language tests.
//!
//! A sentence starts as a random derivation, whose tokens then get texts from their patterns and
//! whitespace that keeps them apart. The first sentences aim at productions not used yet, so that
//! enough of them use every production ([`Generator::cover`]).
//!
//! A derivation of the grammar need not be a sentence of the parser: precedences and the default
//! resolution of conflicts take actions out of the tables (`a < b < c` with a `nonassoc` `<`). So
//! each derivation is replayed on the parser's table. Where the table has another action than the
//! derivation needs, a precedence or a reported conflict must explain it (else the table is wrong:
//! [`Generator::problems`]), and the sentence is kept only if the table accepts it all the same.
//! The texts are checked by lexing the whole sentence back.
//!
//! What is not promised is that the *actions* accept a sentence: they may call `fail`, a number may
//! be out of range, and a GLR parser may find two readings that no `#[prefer]` tells apart.

use crate::elab::contexts::Step as Move;
use crate::elab::{Checked, LexTarget, LexerInfo};
use crate::grammar::lalr::{Action, ConflictKind, Tables};
use crate::grammar::{GSym, Grammar, NontermKind, Prec, Variants, Winner, FIRST_TOKEN, T_EOF, T_ERROR};
use crate::lexgen::regex::{ByteSet, CharSet, Re};
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, VecDeque};
use std::rc::Rc;

/// How sentences are made. The same options give the same sentences.
#[derive(Clone, Debug)]
pub struct Options {
    pub seed: u64,
    /// Rules nested deeper than this below the part a sentence aims at take their shortest
    /// alternative
    pub depth: usize,
    /// From about this many tokens on, everything takes its shortest alternative
    pub size: usize,
    /// Texts to prefer for the tokens they lex as (names an action knows, say)
    pub words: Vec<String>,
    /// For people to read: printable characters and single spaces where possible. Otherwise
    /// tokens touch where they can, and control characters, comments and the like come up
    pub plain: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { seed: 1, depth: 5, size: 40, words: vec![], plain: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sentence {
    pub text: String,
    /// The tokens, as terminal numbers of the grammar
    pub tokens: Vec<usize>,
}

/// Why a production is in no sentence
#[derive(Clone, Debug, PartialEq)]
pub enum Unused {
    /// It has the `error` symbol, or only occurs with it
    Error,
    /// It needs this terminal, which the lexer never produces (an external lexer's, or hidden by
    /// other patterns), or only occurs with one
    Token(usize),
    /// Every derivation tried with it was resolved in favor of others
    Resolved,
}

/// SplitMix64 (no external crates)
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// True once in n times
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// The text of a token, after what separates it from the one before
#[derive(Clone, Debug, PartialEq)]
struct Word {
    sep: String,
    text: String,
}

/// A sentence with its syntax tree, for `polypact fuzz`: the steps of its parse, a subtree being the steps from its
/// first token to its reduction
#[derive(Clone, Debug, PartialEq)]
pub struct Derivation {
    steps: Vec<Step>,
    words: Vec<Word>,
    pub text: String,
}

impl Derivation {
    /// The texts of the tokens
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.words.iter().map(|w| w.text.as_str())
    }

    /// What a smaller sentence has less of, the most important first
    fn size(&self) -> (usize, usize, usize, usize) {
        let chars = self.words.iter().map(|w| w.text.chars().count()).sum();
        let odd = self.words.iter().enumerate().filter(|(i, w)| w.sep != plain_sep(*i)).map(|(_, w)| 1 + w.sep.chars().count()).sum();
        (self.words.len(), self.steps.len(), chars, odd)
    }
}

/// A way to make a sentence smaller
#[derive(Clone, Debug)]
pub struct Edit {
    /// The tokens and steps it takes away
    saves: (usize, usize),
    kind: EditKind,
}

#[derive(Clone, Debug)]
enum EditKind {
    /// A subtree by one within it, with as little around that as its nonterminal needs
    Inner(Span, Span),
    /// A subtree by the smallest one of its nonterminal
    Smallest(Span),
    /// The text of a token
    Text(usize, String),
    /// What separates a token from the one before
    Sep(usize, &'static str),
}

/// How a nonterminal gets into a derivation of another: productions, each with the position of the one before
/// in it, and the size of all that is around it (tokens, and tokens and productions)
#[derive(Debug, Default)]
struct Way {
    size: (usize, usize),
    path: Vec<(usize, usize)>,
}

/// A subtree: its nonterminal, its steps, and its tokens
#[derive(Clone, Copy, Debug)]
struct Span {
    n: usize,
    steps: (usize, usize),
    words: (usize, usize),
}

/// A step of an LR parser: a derivation is the list of them
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Shift(usize),
    Reduce(usize),
}

/// What is left to derive
enum Todo {
    /// A symbol, how much deeper rules may nest, and its place on the path to the target
    Sym(GSym, usize, Option<usize>),
    Reduce(usize),
}

const NEVER: usize = usize::MAX;

/// Derivations to try with a production before giving up on it
const TRIES: usize = 40;

pub struct Generator<'a> {
    c: &'a Checked,
    g: &'a Grammar,
    t: &'a Tables,
    lexer: &'a LexerInfo,
    opts: Options,
    rng: Rng,
    start_state: usize,
    start: usize,
    /// The productions of each nonterminal that sentences can use
    usable: Vec<Vec<usize>>,
    /// The size (tokens and productions) of the smallest derivation of each nonterminal and
    /// production; NEVER without one
    nt_cost: Vec<usize>,
    prod_cost: Vec<usize>,
    /// The fewest tokens of each nonterminal and production
    nt_len: Vec<usize>,
    prod_len: Vec<usize>,
    /// Productions some sentence can use, and those of them that one uses so far
    targets: Vec<usize>,
    used: Vec<bool>,
    tries: Vec<usize>,
    /// Whitespace and comments the lexer skips
    seps: Vec<String>,
    /// `Options::words`, by terminal
    words: Vec<Vec<String>>,
    /// As `Generator::ways` gives them
    ways: HashMap<usize, Rc<HashMap<usize, Way>>>,
    problems: BTreeSet<String>,
    rejected: usize,
}

/// A token of a text: its terminal, start and end, and the lexical contexts it is read in
type Lexed = (usize, usize, usize, Vec<usize>);

impl<'a> Generator<'a> {
    /// A generator of sentences of the start rule `start` in the configuration `config` (a number,
    /// as [`crate::interp::config`] gives).
    pub fn new(c: &'a Checked, v: &'a Variants, config: usize, start: &str, opts: Options) -> Result<Generator<'a>, String> {
        let (g, t) = &v.tables[v.by_config[config]];
        if c.lexers.is_empty() {
            return Err("the spec has no lexer (its tokens come from an external lexer), so there is no text to generate".into());
        }
        let lexer = &c.lexers[c.lexer_by_config[config]];
        let Some(k) = g.starts.iter().position(|&(r, _)| c.rules[r].name == start) else {
            let names: Vec<&str> = g.starts.iter().map(|&(r, _)| c.rules[r].name.as_str()).collect();
            return Err(format!("`{}` is not a start rule (start rules: {})", start, names.join(", ")));
        };
        let GSym::N(start) = g.prods[g.prods_of[g.starts[k].1][0]].rhs[0] else { unreachable!() };
        let rng = Rng(opts.seed);
        let mut gen = Generator {
            c,
            g,
            t,
            lexer,
            opts,
            rng,
            start_state: t.start_states[k],
            start,
            usable: vec![],
            nt_cost: vec![],
            prod_cost: vec![],
            nt_len: vec![],
            prod_len: vec![],
            targets: vec![],
            used: vec![false; g.prods.len()],
            tries: vec![0; g.prods.len()],
            seps: vec![],
            words: vec![vec![]; g.terminals.len()],
            ways: HashMap::new(),
            problems: BTreeSet::new(),
            rejected: 0,
        };
        // The patterns some DFA state accepts
        let mut on = vec![false; g.terminals.len()];
        for p in lexer.dfa.accept.iter().flatten() {
            if let LexTarget::Token(k) = lexer.targets[*p] {
                on[k + FIRST_TOKEN] = true;
            }
        }
        gen.costs(&on);
        if gen.nt_cost[start] == NEVER {
            return Err(format!("`{}` has no sentence: every derivation needs `error` or a token the lexer never produces", c.rules[g.starts[k].0].name));
        }
        gen.targets = gen.reachable();
        for w in gen.opts.words.clone() {
            if let Some(k) = (0..c.contexts.len()).find_map(|x| gen.single(w.as_bytes(), if x == 0 { &[] } else { std::slice::from_ref(&x) })) {
                gen.words[k].push(w);
            }
        }
        gen.separators();
        Ok(gen)
    }

    /// Which productions can be used with the tokens `on`, and how small their derivations can be
    fn costs(&mut self, on: &[bool]) {
        (self.nt_cost, self.prod_cost) = smallest(self.g, on, 1);
        (self.nt_len, self.prod_len) = smallest(self.g, on, 0);
        self.usable = self.g.prods_of.iter().map(|ps| ps.iter().copied().filter(|&p| self.prod_cost[p] != NEVER).collect()).collect();
    }

    /// The usable productions that the start rule leads to
    fn reachable(&self) -> Vec<usize> {
        let mut seen = vec![false; self.g.nonterms.len()];
        seen[self.start] = true;
        let mut todo = vec![self.start];
        let mut out = Vec::new();
        while let Some(n) = todo.pop() {
            for &p in &self.usable[n] {
                out.push(p);
                for s in &self.g.prods[p].rhs {
                    if let GSym::N(m) = *s {
                        if !std::mem::replace(&mut seen[m], true) {
                            todo.push(m);
                        }
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// A shortest path (one at random) from the start rule to production `target`: productions,
    /// each with the position that the next one expands (the last: 0, unused)
    fn path_to(&mut self, target: usize) -> Vec<(usize, usize)> {
        let mut from: Vec<Option<(usize, usize)>> = vec![None; self.g.nonterms.len()];
        let mut seen = vec![false; self.g.nonterms.len()];
        seen[self.start] = true;
        let mut queue = VecDeque::from([self.start]);
        let goal = self.g.prods[target].lhs;
        while let Some(n) = queue.pop_front() {
            if n == goal {
                break;
            }
            let ps = &self.usable[n];
            let first = self.rng.below(ps.len());
            for k in 0..ps.len() {
                let p = ps[(first + k) % ps.len()];
                for (i, s) in self.g.prods[p].rhs.iter().enumerate() {
                    if let GSym::N(m) = *s {
                        if !std::mem::replace(&mut seen[m], true) {
                            from[m] = Some((p, i));
                            queue.push_back(m);
                        }
                    }
                }
            }
        }
        let mut path = vec![(target, 0)];
        let mut n = goal;
        while let Some((p, i)) = from[n] {
            path.push((p, i));
            n = self.g.prods[p].lhs;
        }
        path.reverse();
        path
    }

    /// A random derivation that uses production `target`
    fn derive(&mut self, target: usize) -> Vec<Step> {
        let path = self.path_to(target);
        self.expand(self.start, self.opts.depth, &path, false)
    }

    /// A random derivation of nonterminal `n`, along `path` if there is one; or one of the smallest
    fn expand(&mut self, n: usize, depth: usize, path: &[(usize, usize)], smallest: bool) -> Vec<Step> {
        let g = self.g;
        let mut out = Vec::new();
        let mut tokens = 0;
        let mut todo = vec![Todo::Sym(GSym::N(n), depth, (!path.is_empty()).then_some(0))];
        while let Some(x) = todo.pop() {
            let (n, depth, on_path) = match x {
                Todo::Reduce(p) => {
                    out.push(Step::Reduce(p));
                    continue;
                }
                Todo::Sym(GSym::T(t), ..) => {
                    out.push(Step::Shift(t));
                    tokens += 1;
                    continue;
                }
                Todo::Sym(GSym::N(n), depth, at) => (n, depth, at),
            };
            let p = match on_path {
                Some(i) => path[i].0,
                None if smallest => self.finish(n, false),
                None if depth > 0 && tokens < self.opts.size => self.choose(n),
                None => self.finish(n, out.len() < 50 * self.opts.size),
            };
            // `list(x)` and the like nest no deeper than what they contain
            let rule = matches!(g.nonterms[n].kind, NontermKind::Rule(_));
            todo.push(Todo::Reduce(p));
            for (i, s) in g.prods[p].rhs.iter().enumerate().rev() {
                let (d, at) = match on_path {
                    // The target and below: the full depth. Beside the path: often short
                    Some(k) if k + 1 == path.len() => (depth, None),
                    Some(k) if path[k].1 == i => (depth, Some(k + 1)),
                    Some(_) => (self.rng.below(depth / 2 + 1), None),
                    None => (depth.saturating_sub(rule as usize), None),
                };
                todo.push(Todo::Sym(*s, d, at));
            }
        }
        out
    }

    /// Any production for nonterminal `n`, preferably one not used yet
    fn choose(&mut self, n: usize) -> usize {
        let new: Vec<usize> = self.usable[n].iter().copied().filter(|&p| !self.used[p]).collect();
        let from = if new.is_empty() || self.rng.one_in(2) { &self.usable[n] } else { &new };
        from[self.rng.below(from.len())]
    }

    /// A production for `n` with as few tokens as possible. `a -> b`, `b -> a` have as many, so in
    /// the end (without `any`) it has to be the smallest derivation.
    fn finish(&mut self, n: usize, any: bool) -> usize {
        let short = |p: usize| if any { self.prod_len[p] == self.nt_len[n] } else { self.prod_cost[p] == self.nt_cost[n] };
        let from: Vec<usize> = self.usable[n].iter().copied().filter(|&p| short(p)).collect();
        from[self.rng.below(from.len())]
    }

    /// Replay a derivation on the table: true if the table has every action (a GLR table: among
    /// others), false if it chose another somewhere and a precedence or a conflict explains it.
    fn follows(&self, steps: &[Step]) -> Result<bool, String> {
        let mut stack = vec![self.start_state];
        // The terminal each step sees: the next one shifted
        let mut next = vec![T_EOF; steps.len()];
        for i in (0..steps.len()).rev() {
            next[i] = match steps[i] {
                Step::Shift(t) => t,
                Step::Reduce(_) => next.get(i + 1).copied().unwrap_or(T_EOF),
            };
        }
        for (step, &la) in steps.iter().zip(&next) {
            let s = *stack.last().unwrap();
            let action = self.t.action[s].get(&la).copied();
            let others = self.t.extra.get(&(s, la)).filter(|_| self.c.glr);
            let has = |f: &dyn Fn(Action) -> bool| action.is_some_and(f) || others.is_some_and(|xs| xs.iter().any(|&a| f(a)));
            let ok = match *step {
                Step::Shift(_) => has(&|a| matches!(a, Action::Shift(_))),
                Step::Reduce(p) => has(&|a| a == Action::Reduce(p)),
            };
            if !ok {
                if self.explained(s, la, *step, action) {
                    return Ok(false);
                }
                let what = match *step {
                    Step::Shift(_) => "shifting it".to_string(),
                    Step::Reduce(p) => format!("reducing `{}`", self.g.show_prod(p, None)),
                };
                return Err(format!("state {} lacks an action on {}: {}", s, self.g.terminals[la].name, what));
            }
            match *step {
                Step::Shift(t) => stack.push(self.t.states[s].trans[&GSym::T(t)]),
                Step::Reduce(p) => {
                    let pr = &self.g.prods[p];
                    stack.truncate(stack.len() - pr.rhs.len());
                    let Some(&to) = self.t.goto[*stack.last().unwrap()].get(&pr.lhs) else {
                        return Err(format!("state {} lacks a goto on {}", stack.last().unwrap(), self.g.nonterms[pr.lhs].name));
                    };
                    stack.push(to);
                }
            }
        }
        match self.t.action[*stack.last().unwrap()].get(&T_EOF) {
            Some(Action::Accept) => Ok(true),
            a => Err(format!("state {} does not accept at the end of input, but has {:?}", stack.last().unwrap(), a)),
        }
    }

    /// Whether a precedence or a reported conflict took `step` out of the table
    fn explained(&self, s: usize, t: usize, step: Step, got: Option<Action>) -> bool {
        let tp = self.g.terminals[t].prec;
        let winner = |p: usize| Prec::winner(self.g.prods[p].prec, tp);
        let complete = || self.t.states[s].items.iter().filter(|&&(p, d)| d == self.g.prods[p].rhs.len()).map(|&(p, _)| p);
        let conflict = |f: &dyn Fn(&ConflictKind) -> bool| self.t.conflicts.iter().any(|c| c.state == s && c.terminal == t && f(&c.kind));
        match (step, got) {
            (_, None) => complete().any(|p| winner(p) == Some(Winner::Neither)),
            (Step::Shift(_), Some(Action::Reduce(_))) => complete().any(|p| winner(p) == Some(Winner::Reduce)),
            (Step::Reduce(p), Some(Action::Reduce(_))) => conflict(&|k| matches!(k, ConflictKind::ReduceReduce { other, .. } if *other == p)),
            (Step::Reduce(p), Some(_)) => matches!(winner(p), Some(Winner::Shift | Winner::Neither)) || conflict(&|k| matches!(k, ConflictKind::ShiftReduce { prod } if *prod == p)),
            _ => false,
        }
    }

    /// The steps of the LR parser on these tokens, or None if it rejects them
    fn parse(&self, tokens: &[usize]) -> Option<Vec<Step>> {
        let mut stack = vec![self.start_state];
        let mut out = Vec::new();
        let mut i = 0;
        loop {
            let s = *stack.last().unwrap();
            match *self.t.action[s].get(tokens.get(i).unwrap_or(&T_EOF))? {
                Action::Shift(to) => {
                    stack.push(to);
                    out.push(Step::Shift(tokens[i]));
                    i += 1;
                }
                Action::Reduce(p) => {
                    // (a cycle `a -> b -> a` whose conflict was resolved the wrong way never ends)
                    if out.len() > 1000 * (tokens.len() + 10) + i {
                        return None;
                    }
                    out.push(Step::Reduce(p));
                    stack.truncate(stack.len() - self.g.prods[p].rhs.len());
                    stack.push(self.t.goto[*stack.last().unwrap()][&self.g.prods[p].lhs]);
                }
                Action::Accept => return Some(out),
            }
        }
    }

    /// The parse of one derivation that uses `target`
    fn attempt(&mut self, target: usize) -> Option<Vec<Step>> {
        let steps = self.derive(target);
        self.accepted(steps)
    }

    /// The parse of the tokens of a derivation, or None if the parser rejects them
    fn accepted(&mut self, steps: Vec<Step>) -> Option<Vec<Step>> {
        match self.follows(&steps) {
            Ok(true) => Some(steps),
            // (a GLR parser may accept some of these; there are enough others)
            Ok(false) if self.c.glr => None,
            Ok(false) => self.parse(&tokens_of(&steps)),
            Err(e) => {
                let words: Vec<&str> = tokens_of(&steps).iter().map(|&t| self.g.terminals[t].name.as_str()).collect();
                self.problems.insert(format!("{} (in the derivation of `{}`)", e, words.join(" ")));
                None
            }
        }
    }

    /// Productions no sentence uses yet, but that one still may
    fn wanted(&self) -> Vec<usize> {
        self.targets.iter().copied().filter(|&p| !self.used[p] && self.tries[p] < TRIES).collect()
    }

    /// Whether there are productions that no sentence uses yet, but one still may
    pub fn incomplete(&self) -> bool {
        !self.wanted().is_empty()
    }

    /// The next sentence. It aims at a production not used yet, or if there is none, at any. None
    /// if attempt after attempt was rejected.
    pub fn sentence(&mut self) -> Option<Sentence> {
        let d = self.derivation()?;
        Some(Sentence { tokens: tokens_of(&d.steps), text: d.text })
    }

    /// As [`Generator::sentence`], with the syntax tree
    pub fn derivation(&mut self) -> Option<Derivation> {
        let mut other = None;
        for _ in 0..1000 {
            let wanted = self.wanted();
            let new = !wanted.is_empty();
            let from = if new { &wanted } else { &self.targets };
            let target = from[self.rng.below(from.len())];
            self.tries[target] += 1;
            let Some(steps) = self.attempt(target) else {
                self.rejected += 1;
                continue;
            };
            let Some((text, words)) = self.spell(&tokens_of(&steps), &[]) else {
                self.rejected += 1;
                continue;
            };
            // Precedences may have made it a sentence without the production it aimed at
            let hit = !new || steps.contains(&Step::Reduce(target));
            other = Some(Derivation { steps, words, text });
            if hit {
                break;
            }
        }
        let d = other?;
        for s in &d.steps {
            if let Step::Reduce(p) = *s {
                self.used[p] = true;
            }
        }
        Some(d)
    }

    /// The subtrees of a derivation
    fn spans(&self, d: &Derivation) -> Vec<Span> {
        let mut out = Vec::new();
        // Where the symbols on the parser's stack start
        let mut stack: Vec<(usize, usize)> = Vec::new();
        let mut words = 0;
        for (i, s) in d.steps.iter().enumerate() {
            match *s {
                Step::Shift(_) => {
                    stack.push((i, words));
                    words += 1;
                }
                Step::Reduce(p) => {
                    let pr = &self.g.prods[p];
                    let k = stack.len() - pr.rhs.len();
                    let from = stack.get(k).copied().unwrap_or((i, words));
                    stack.truncate(k);
                    stack.push(from);
                    out.push(Span { n: pr.lhs, steps: (from.0, i + 1), words: (from.1, words) });
                }
            }
        }
        out
    }

    /// `d` with the subtree at `s` replaced, if the parser accepts that. The tokens keep their texts where they
    /// can; a new one without a word gets any.
    fn replace(&mut self, d: &Derivation, s: Span, steps: &[Step], words: &[Option<Word>]) -> Option<Derivation> {
        let steps = [&d.steps[..s.steps.0], steps, &d.steps[s.steps.1..]].concat();
        let old = |ws: &[Word]| ws.iter().cloned().map(Some).collect::<Vec<_>>();
        let words = [&old(&d.words[..s.words.0])[..], words, &old(&d.words[s.words.1..])].concat();
        self.respell(steps, &words)
    }

    fn respell(&mut self, steps: Vec<Step>, words: &[Option<Word>]) -> Option<Derivation> {
        let steps = self.accepted(steps)?;
        let (text, words) = self.spell(&tokens_of(&steps), words)?;
        Some(Derivation { steps, words, text })
    }

    /// Another sentence made from `d`: a subtree replaced by a new one or by one of `other`, or repeated within
    /// itself, or a token with another text. None if what was tried is no sentence.
    pub fn mutate(&mut self, d: &Derivation, other: &Derivation) -> Option<Derivation> {
        let some = |ws: &[Word]| ws.iter().cloned().map(Some).collect::<Vec<_>>();
        let spans = self.spans(d);
        let s = spans[self.rng.below(spans.len())];
        match self.rng.below(4) {
            0 => {
                let depth = self.rng.below(self.opts.depth + 1);
                let new = self.expand(s.n, depth, &[], false);
                let words = vec![None; tokens_of(&new).len()];
                self.replace(d, s, &new, &words)
            }
            1 => {
                let from: Vec<Span> = self.spans(other).into_iter().filter(|x| x.n == s.n).collect();
                let x = *from.get(self.rng.below(from.len().max(1)))?;
                self.replace(d, s, &other.steps[x.steps.0..x.steps.1], &some(&other.words[x.words.0..x.words.1]))
            }
            2 => {
                // `a( X )b` becomes `a( a( X )b )b`
                let inner: Vec<(Span, Span)> = nested(&spans).filter(|(a, b)| a.words != b.words).collect();
                let (a, b) = *inner.get(self.rng.below(inner.len().max(1)))?;
                let times = 1 + self.rng.below(4);
                let (mut steps, mut words) = (d.steps[b.steps.0..b.steps.1].to_vec(), d.words[b.words.0..b.words.1].to_vec());
                for _ in 0..times {
                    steps = [&d.steps[a.steps.0..b.steps.0], &steps, &d.steps[b.steps.1..a.steps.1]].concat();
                    words = [&d.words[a.words.0..b.words.0], &words, &d.words[b.words.1..a.words.1]].concat();
                }
                // (So that repeated mutation does not grow without end)
                if words.len() > 10 * self.opts.size {
                    return None;
                }
                self.replace(d, b, &steps, &some(&words))
            }
            _ => {
                let mut words = some(&d.words);
                let k = self.rng.below(words.len().max(1));
                *words.get_mut(k)? = None;
                self.respell(d.steps.clone(), &words)
            }
        }
    }

    /// For each nonterminal within derivations of `n`, the smallest way to have it there
    fn ways(&mut self, n: usize) -> Rc<HashMap<usize, Way>> {
        if let Some(w) = self.ways.get(&n) {
            return w.clone();
        }
        let mut out = HashMap::from([(n, Way::default())]);
        let mut queue = BinaryHeap::from([Reverse(((0, 0), n))]);
        while let Some(Reverse((size, m))) = queue.pop() {
            if out[&m].size != size {
                continue;
            }
            for &p in &self.usable[m] {
                for (i, s) in self.g.prods[p].rhs.iter().enumerate() {
                    let GSym::N(k) = *s else { continue };
                    let new = (size.0 + self.prod_len[p] - self.nt_len[k], size.1 + self.prod_cost[p] - self.nt_cost[k]);
                    if out.get(&k).is_none_or(|w| new < w.size) {
                        let path = [&[(p, i)][..], &out[&m].path].concat();
                        out.insert(k, Way { size: new, path });
                        queue.push(Reverse((new, k)));
                    }
                }
            }
        }
        let out = Rc::new(out);
        self.ways.insert(n, out.clone());
        out
    }

    /// The subtree at `b` of `d` with what `way` has around it
    fn within(&mut self, d: &Derivation, b: Span, way: &Way) -> (Vec<Step>, Vec<Option<Word>>) {
        let mut steps = d.steps[b.steps.0..b.steps.1].to_vec();
        let mut words: Vec<Option<Word>> = d.words[b.words.0..b.words.1].iter().cloned().map(Some).collect();
        for &(p, i) in &way.path {
            let rhs = &self.g.prods[p].rhs;
            let [before, after] = [&rhs[..i], &rhs[i + 1..]].map(|syms| {
                let mut out = Vec::new();
                for s in syms {
                    match *s {
                        GSym::T(t) => out.push(Step::Shift(t)),
                        GSym::N(n) => out.extend(self.expand(n, 0, &[], true)),
                    }
                }
                out
            });
            let blank = |steps: &[Step]| vec![None; tokens_of(steps).len()];
            words = [blank(&before), words, blank(&after)].concat();
            steps = [before, steps, after, vec![Step::Reduce(p)]].concat();
        }
        (steps, words)
    }

    /// Ways to make `d` smaller, those that take away most first
    pub fn edits(&mut self, d: &Derivation) -> Vec<Edit> {
        let spans = self.spans(d);
        let len = |s: &Span| (s.words.1 - s.words.0, s.steps.1 - s.steps.0);
        let mut out = Vec::new();
        for s in &spans {
            let (words, steps) = len(s);
            let small = self.expand(s.n, 0, &[], true);
            let to = (tokens_of(&small).len(), small.len());
            if to < (words, steps) {
                out.push(Edit { saves: (words - to.0, steps.saturating_sub(to.1)), kind: EditKind::Smallest(*s) });
            }
        }
        for (i, a) in spans.iter().enumerate() {
            let ways = self.ways(a.n);
            // (Those within `a` come right before it)
            for b in spans[..i].iter().rev().take_while(|b| b.steps.0 >= a.steps.0) {
                let Some(way) = ways.get(&b.n) else { continue };
                let ((aw, ast), (bw, bst)) = (len(a), len(b));
                let new = (bw + way.size.0, bst + way.size.1);
                if new < (aw, ast) {
                    out.push(Edit { saves: (aw - new.0, ast.saturating_sub(new.1)), kind: EditKind::Inner(*a, *b) });
                }
            }
        }
        for (i, w) in d.words.iter().enumerate() {
            let cs: Vec<char> = w.text.chars().collect();
            // Without a piece: long ones first
            let mut n = cs.len();
            while n > 1 {
                n = n.div_ceil(2);
                for k in (0..cs.len()).step_by(n) {
                    let text: String = cs[..k].iter().chain(&cs[(k + n).min(cs.len())..]).collect();
                    if !text.is_empty() {
                        out.push(Edit { saves: (0, 0), kind: EditKind::Text(i, text) });
                    }
                }
            }
            if w.sep != plain_sep(i) {
                out.push(Edit { saves: (0, 0), kind: EditKind::Sep(i, plain_sep(i)) });
            }
        }
        out.sort_by_key(|e| Reverse(e.saves));
        out
    }

    /// The sentence after an edit of `d`, or None if that is no sentence, or not a smaller one
    pub fn apply(&mut self, d: &Derivation, e: &Edit) -> Option<Derivation> {
        let some = |ws: &[Word]| ws.iter().cloned().map(Some).collect::<Vec<_>>();
        let new = match &e.kind {
            EditKind::Inner(a, b) => {
                let ways = self.ways(a.n);
                let (steps, words) = self.within(d, *b, &ways[&b.n]);
                self.replace(d, *a, &steps, &words)
            }
            EditKind::Smallest(s) => {
                let steps = self.expand(s.n, 0, &[], true);
                let words = vec![None; tokens_of(&steps).len()];
                self.replace(d, *s, &steps, &words)
            }
            EditKind::Text(i, text) => {
                let mut words = some(&d.words);
                words[*i] = Some(Word { sep: d.words[*i].sep.clone(), text: text.clone() });
                self.respell(d.steps.clone(), &words)
            }
            EditKind::Sep(i, sep) => {
                let mut words = some(&d.words);
                words[*i] = Some(Word { sep: sep.to_string(), text: d.words[*i].text.clone() });
                self.respell(d.steps.clone(), &words)
            }
        }?;
        (new.size() < d.size()).then_some(new)
    }

    /// Sentences that together use every production that a sentence can use
    pub fn cover(&mut self) -> Vec<Sentence> {
        let mut out = Vec::new();
        while !self.wanted().is_empty() {
            match self.sentence() {
                Some(s) => out.push(s),
                None => break,
            }
        }
        out
    }

    /// (productions used so far, productions of the start rule's grammar)
    pub fn coverage(&self) -> (usize, usize) {
        let unused = self.unused().len();
        let used = self.used.iter().filter(|&&u| u).count();
        (used, used + unused)
    }

    /// The productions no sentence uses so far that no further one is likely to, and why. (While
    /// `cover` is not done, those not tried yet are among them, as `Resolved`.)
    pub fn unused(&self) -> Vec<(usize, Unused)> {
        // Everything the start rule leads to, usable or not
        let mut seen = vec![false; self.g.nonterms.len()];
        seen[self.start] = true;
        let mut todo = vec![self.start];
        let mut out = Vec::new();
        while let Some(n) = todo.pop() {
            for &p in &self.g.prods_of[n] {
                for s in &self.g.prods[p].rhs {
                    if let GSym::N(m) = *s {
                        if !std::mem::replace(&mut seen[m], true) {
                            todo.push(m);
                        }
                    }
                }
                if self.used[p] {
                    continue;
                }
                out.push((p, if self.targets.contains(&p) { Unused::Resolved } else { self.blocked(p, n) }));
            }
        }
        out.sort_by_key(|x| x.0);
        out
    }

    /// Why production p of n is in no derivation of a sentence
    fn blocked(&self, p: usize, n: usize) -> Unused {
        // A symbol below p without a derivation, else one of a production that leads to n
        let mut seen = vec![false; self.g.nonterms.len()];
        let mut todo = vec![p];
        while let Some(q) = todo.pop() {
            if self.prod_cost[q] != NEVER {
                continue;
            }
            for s in &self.g.prods[q].rhs {
                match *s {
                    GSym::T(T_ERROR) => return Unused::Error,
                    GSym::T(t) if t != T_EOF && !self.lexed(t) => return Unused::Token(t),
                    GSym::N(m) if self.nt_cost[m] == NEVER && !std::mem::replace(&mut seen[m], true) => todo.extend(&self.g.prods_of[m]),
                    _ => {}
                }
            }
        }
        let mut above = vec![false; self.g.nonterms.len()];
        above[n] = true;
        let mut ns = vec![n];
        while let Some(m) = ns.pop() {
            for q in self.g.live_prods().filter(|&q| self.g.prods[q].rhs.contains(&GSym::N(m))) {
                if self.prod_cost[q] == NEVER {
                    return self.blocked(q, self.g.prods[q].lhs);
                }
                if !std::mem::replace(&mut above[self.g.prods[q].lhs], true) {
                    ns.push(self.g.prods[q].lhs);
                }
            }
        }
        Unused::Error
    }

    /// Whether the lexer ever produces terminal t
    fn lexed(&self, t: usize) -> bool {
        self.lexer.dfa.accept.iter().flatten().any(|&p| matches!(self.lexer.targets[p], LexTarget::Token(k) if k + FIRST_TOKEN == t))
    }

    /// Derivations dropped so far, because the parser resolves a conflict or a precedence against
    /// them or because their tokens cannot stand side by side
    pub fn rejected(&self) -> usize {
        self.rejected
    }

    /// Derivations the table should follow but does not: mistakes in its construction
    pub fn problems(&self) -> impl Iterator<Item = &str> {
        self.problems.iter().map(|s| s.as_str())
    }

    // ---------------- Texts ----------------

    /// The tokens of a text in the lexical contexts `stack` (the innermost last; `main` if there is
    /// none), which become those at the end of the text: terminal, start, end and the contexts it is
    /// read in. None if it does not lex
    fn lex_in(&self, text: &[u8], stack: &mut Vec<usize>) -> Option<Vec<Lexed>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < text.len() {
            let start = self.lexer.starts[stack.last().copied().unwrap_or(0)]?;
            let (n, p) = self.lexer.dfa.longest_match_from(start, text, i)?;
            if let LexTarget::Token(k) = self.lexer.targets[p] {
                out.push((k + FIRST_TOKEN, i, i + n, stack.clone()));
            }
            match self.c.lex[self.lexer.decls[p]].step {
                Move::Stay => {}
                Move::Leave => {
                    stack.pop();
                }
                Move::Enter(c) => stack.push(c),
            }
            i += n;
        }
        Some(out)
    }

    /// The terminal a text is one token of in the contexts `stack`
    fn single(&self, text: &[u8], stack: &[usize]) -> Option<usize> {
        match self.lex_in(text, &mut stack.to_vec())?[..] {
            [(t, 0, n, _)] if n == text.len() => Some(t),
            _ => None,
        }
    }

    /// Collect texts the lexer skips.
    fn separators(&mut self) {
        let mut seps: Vec<String> = [" ", "\n", "\t"].iter().map(|s| s.to_string()).collect();
        let lex = self.c.lex.clone();
        for sk in lex.iter().filter(|d| matches!(d.target, LexTarget::Skip(_))) {
            for _ in 0..4 {
                let mut b = Vec::new();
                self.sample(&sk.re, &mut b);
                // With a context: something of it, perhaps twice, and out again
                if let Move::Enter(c) = sk.step {
                    let of = |leave: bool| -> Vec<_> { lex.iter().filter(|d| d.context == c && (d.step == Move::Leave) == leave && matches!(d.target, LexTarget::Skip(_))).collect() };
                    let (stay, leave) = (of(false), of(true));
                    if leave.is_empty() {
                        break;
                    }
                    let mut open = 1;
                    if !stay.is_empty() {
                        for _ in 0..self.rng.below(4) {
                            let d = stay[self.rng.below(stay.len())];
                            open += usize::from(d.step == Move::Enter(c));
                            self.sample(&d.re, &mut b);
                        }
                    }
                    for _ in 0..open {
                        let k = self.rng.below(leave.len());
                        self.sample(&leave[k].re, &mut b);
                    }
                }
                seps.extend(String::from_utf8(b));
            }
        }
        // (a skip pattern may be off in this configuration, or lose to a token)
        seps.retain(|s| {
            !s.is_empty()
                && (0..self.c.contexts.len()).any(|c| {
                    let before = if c == 0 { vec![] } else { vec![c] };
                    let mut stack = before.clone();
                    self.lex_in(s.as_bytes(), &mut stack).is_some_and(|ts| ts.is_empty()) && stack == before
                })
        });
        for s in seps {
            if !self.seps.contains(&s) {
                self.seps.push(s);
            }
        }
    }

    /// A random text of the pattern
    fn sample(&mut self, re: &Re, out: &mut Vec<u8>) {
        match re {
            Re::Epsilon => {}
            Re::Set(s) => {
                let b = self.byte(s);
                out.push(b);
            }
            Re::Chars(s) => {
                let c = self.character(s);
                out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            Re::Concat(v) => {
                for r in v {
                    self.sample(r, out);
                }
            }
            Re::Alt(v) => {
                let k = self.rng.below(v.len());
                self.sample(&v[k], out);
            }
            Re::Star(r) => self.repeat(r, 0, None, out),
            Re::Plus(r) => self.repeat(r, 1, None, out),
            Re::Opt(r) => self.repeat(r, 0, Some(1), out),
            Re::Repeat(r, min, max) => self.repeat(r, *min, *max, out),
        }
    }

    fn repeat(&mut self, r: &Re, min: u32, max: Option<u32>, out: &mut Vec<u8>) {
        let mut n = 0;
        while n < min || max.is_none_or(|m| n < m) && n < min + 12 && self.rng.below(5) < 3 {
            // A pattern of bytes that takes any from 0x80 takes the characters made of them
            if max.is_none() && !self.opts.plain && self.rng.one_in(24) && (0x80..=0xFF).all(|b| takes_byte(r, b)) {
                out.extend(["é", "→", "😀"][self.rng.below(3)].as_bytes());
            } else {
                self.sample(r, out);
            }
            n += 1;
        }
    }

    fn byte(&mut self, s: &ByteSet) -> u8 {
        let of = |lo: u8, hi: u8| (lo..=hi).filter(|&b| s.contains(b)).collect::<Vec<u8>>();
        let (print, ascii) = (of(b' ', b'~'), of(1, 0x7F));
        let odd = !self.opts.plain && self.rng.one_in(40);
        let from = if !print.is_empty() && !odd {
            print
        } else if !ascii.is_empty() {
            ascii
        } else {
            of(0, 0xFF)
        };
        match from.len() {
            0 => 0, // an empty class: the text will not lex, and is dropped
            n => from[self.rng.below(n)],
        }
    }

    /// Mostly printable ASCII, if the set has any
    fn character(&mut self, s: &CharSet) -> char {
        let print: Vec<u32> = (0x20..0x7F).filter(|&c| s.contains(c)).collect();
        let odd = !self.opts.plain && self.rng.one_in(24);
        if !print.is_empty() && !odd {
            return char::from_u32(print[self.rng.below(print.len())]).unwrap();
        }
        let known: Vec<char> = "é→😀あ漢".chars().filter(|&c| s.contains(c as u32)).collect();
        if !known.is_empty() && self.rng.one_in(2) {
            return known[self.rng.below(known.len())];
        }
        match s.ranges() {
            // an empty class: the text will not lex, and is dropped
            [] => '\0',
            rs => {
                let (lo, hi) = rs[self.rng.below(rs.len())];
                char::from_u32(lo + self.rng.below((hi - lo + 1) as usize) as u32).unwrap_or('é')
            }
        }
    }

    /// A text of terminal t
    fn text_of(&mut self, t: usize, stack: &[usize]) -> Option<String> {
        if !self.opts.plain {
            return self.any_text(t, stack);
        }
        // The most readable of a few
        let odd = |s: &String| s.chars().filter(|c| !c.is_ascii_alphanumeric()).count();
        (0..12).filter_map(|_| self.any_text(t, stack)).min_by_key(odd)
    }

    fn any_text(&mut self, t: usize, stack: &[usize]) -> Option<String> {
        if !self.words[t].is_empty() && self.rng.one_in(2) {
            let k = self.rng.below(self.words[t].len());
            return Some(self.words[t][k].clone());
        }
        // The pattern it has in this context
        let at = stack.last().copied().unwrap_or(0);
        let own = |d: &&crate::elab::contexts::LexDecl| d.context == at && d.target == LexTarget::Token(t - FIRST_TOKEN);
        let re = self.c.lex.iter().find(own)?.re.clone();
        for _ in 0..50 {
            let mut b = Vec::new();
            self.sample(&re, &mut b);
            if let Ok(s) = String::from_utf8(b) {
                if self.single(s.as_bytes(), stack) == Some(t) {
                    return Some(s);
                }
            }
        }
        self.shortest(t, self.lexer.starts[at]?)
    }

    /// The shortest text of terminal t, from the lexer's DFA: for patterns that nearly always give
    /// another token
    fn shortest(&self, t: usize, start: usize) -> Option<String> {
        let d = &self.lexer.dfa;
        let mut from: Vec<Option<(usize, u8)>> = vec![None; d.trans.len()];
        let mut queue = VecDeque::from([start]);
        while let Some(s) = queue.pop_front() {
            if (s != start || from[start].is_some()) && d.accept[s].is_some_and(|p| matches!(self.lexer.targets[p], LexTarget::Token(k) if k + FIRST_TOKEN == t)) {
                let mut out = Vec::new();
                let mut at = s;
                while let Some((q, b)) = from[at] {
                    out.push(b);
                    at = q;
                    if at == start {
                        break;
                    }
                }
                out.reverse();
                return String::from_utf8(out).ok();
            }
            // Printable characters first
            for b in (b' '..=b'~').chain(0..b' ').chain(0x7F..=0xFF) {
                if let Some(to) = d.trans[s][d.byte_class[b as usize] as usize] {
                    if from[to as usize].is_none() {
                        from[to as usize] = Some((s, b));
                        queue.push_back(to as usize);
                    }
                }
            }
        }
        None
    }

    /// A text that lexes as these tokens, and its words. They are those of `keep` where it has some and they fit
    fn spell(&mut self, tokens: &[usize], keep: &[Option<Word>]) -> Option<(String, Vec<Word>)> {
        let mut text = String::new();
        // Where each token starts, and its text
        let mut at: Vec<usize> = Vec::new();
        let mut words: Vec<String> = Vec::new();
        let mut before: Vec<String> = Vec::new();
        // The lexical contexts at the start of each, and at the end of the text
        let mut stacks: Vec<Vec<usize>> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        for (i, &t) in tokens.iter().enumerate() {
            let mut done = false;
            for k in 0..8 {
                let kept = keep.get(i).and_then(|w| w.as_ref()).filter(|_| k == 0);
                // Often a text the sentence already has: a name used again
                let same: Vec<usize> = (0..i).filter(|&j| tokens[j] == t).collect();
                let word = if let Some(w) = kept {
                    w.text.clone()
                } else if !same.is_empty() && self.rng.one_in(3) { words[same[self.rng.below(same.len())]].clone() } else { self.text_of(t, &stack)? };
                let seps = match kept {
                    Some(w) => [&w.sep].into_iter().chain(&self.seps).cloned().chain([String::new()]).collect(),
                    None => self.sep_order(i == 0),
                };
                for sep in seps {
                    // Lex again from a few tokens back, as this text may change how they end
                    let k = i.saturating_sub(4);
                    let from = at.get(k).copied().unwrap_or(0);
                    let mut tail = text[from..].to_string();
                    tail.push_str(&sep);
                    let start = from + tail.len();
                    tail.push_str(&word);
                    let mut after = stacks.get(k).cloned().unwrap_or_default();
                    let lexed = self.lex_in(tail.as_bytes(), &mut after).filter(|ts| {
                        ts.len() == i + 1 - k
                            && ts.iter().enumerate().all(|(j, &(u, lo, hi, _))| {
                                let (want, len) = if k + j == i { (start, word.len()) } else { (at[k + j], words[k + j].len()) };
                                u == tokens[k + j] && from + lo == want && hi - lo == len
                            })
                    });
                    if let Some(mut ts) = lexed {
                        stack = after;
                        stacks.push(ts.pop().unwrap().3);
                        text.truncate(from);
                        text.push_str(&tail);
                        at.push(start);
                        words.push(word.clone());
                        before.push(sep);
                        done = true;
                        break;
                    }
                }
                if done {
                    break;
                }
            }
            if !done {
                return None;
            }
        }
        // The whole text, as the parser will lex it
        let mut end = Vec::new();
        let ts = self.lex_in(text.as_bytes(), &mut end)?;
        // (The end of the input inside a named context is an error)
        let ok = end.iter().all(|&c| c == 0);
        (ok && ts.len() == tokens.len() && ts.iter().zip(tokens).zip(&at).all(|((x, &t), &a)| x.0 == t && x.1 == a)).then(|| (text, before.into_iter().zip(words).map(|(sep, text)| Word { sep, text }).collect()))
    }

    /// The separators to try before a token, in order
    fn sep_order(&mut self, first: bool) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if first || !self.opts.plain && self.rng.one_in(4) {
            out.push(String::new());
        } else if !self.opts.plain && !self.seps.is_empty() && self.rng.one_in(8) {
            out.push(self.seps[self.rng.below(self.seps.len())].clone());
        }
        for s in self.seps.iter().chain([&String::new()]) {
            if !out.contains(s) {
                out.push(s.clone());
            }
        }
        out
    }
}

/// The simplest thing to have before token `i`: a space is easier to read than nothing
fn plain_sep(i: usize) -> &'static str {
    if i == 0 {
        ""
    } else {
        " "
    }
}

fn tokens_of(steps: &[Step]) -> Vec<usize> {
    steps.iter().filter_map(|s| if let Step::Shift(t) = s { Some(*t) } else { None }).collect()
}

/// The pairs of a subtree and one within it of the same nonterminal. (`spans` has the inner ones first)
fn nested(spans: &[Span]) -> impl Iterator<Item = (Span, Span)> + '_ {
    spans.iter().enumerate().flat_map(move |(i, a)| spans[..i].iter().filter(move |b| b.n == a.n && b.steps.0 >= a.steps.0).map(move |b| (*a, *b)))
}

/// The size of the smallest derivation of each nonterminal and production: its tokens, and `each`
/// for every production in it. NEVER if there is none with the terminals `on`.
fn smallest(g: &Grammar, on: &[bool], each: usize) -> (Vec<usize>, Vec<usize>) {
    let (mut nts, mut prods) = (vec![NEVER; g.nonterms.len()], vec![NEVER; g.prods.len()]);
    loop {
        let mut changed = false;
        for p in g.live_prods() {
            let size = |s: &GSym| match *s {
                GSym::T(T_EOF) => 0,
                GSym::T(t) => if on[t] { 1 } else { NEVER },
                GSym::N(n) => nts[n],
            };
            let cost = g.prods[p].rhs.iter().map(size).fold(each, usize::saturating_add);
            if cost < prods[p] {
                prods[p] = cost;
                nts[g.prods[p].lhs] = nts[g.prods[p].lhs].min(cost);
                changed = true;
            }
        }
        if !changed {
            return (nts, prods);
        }
    }
}

/// Whether the one-byte text `b` matches
fn takes_byte(re: &Re, b: u8) -> bool {
    match re {
        Re::Epsilon => false,
        Re::Set(s) => s.contains(b),
        Re::Chars(s) => b < 0x80 && s.contains(b as u32),
        Re::Alt(v) => v.iter().any(|r| takes_byte(r, b)),
        Re::Star(r) | Re::Plus(r) | Re::Opt(r) => takes_byte(r, b),
        Re::Repeat(r, min, max) => *min <= 1 && *max != Some(0) && takes_byte(r, b),
        Re::Concat(v) => v.len() == 1 && takes_byte(&v[0], b),
    }
}
