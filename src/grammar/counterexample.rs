//! Counterexamples for LR conflicts: for each action of a conflict, a derivation from a start symbol
//! that reaches the conflicting item with the conflict's lookahead after it.
//!
//! The derivation is found by a breadth-first search backwards over (state, item, lookahead)
//! triples: from an item to the item it was shifted from in a predecessor state, or, for an item
//! with the dot at the start, to the item in the same state that predicted it. The lookahead is
//! the terminal that must follow the item's left-hand side; it is dropped once some symbol after
//! the predicting item's nonterminal can start with it. When both actions of a conflict yield the
//! same symbol sequence, the grammar is ambiguous and the two derivations are its two readings.

use super::lalr::{nullable, Tables};
use super::{GSym, Grammar, NontermKind};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};

/// A derivation: frames from a start symbol's rule down to the conflicting item. Each frame is a
/// production and a position: of the nonterminal descended into (outer frames), or of the dot
/// (the last frame).
pub struct Derivation {
    pub frames: Vec<(usize, usize)>,
}

/// Searching stops after this many (state, item, lookahead) triples.
const LIMIT: usize = 200_000;

/// All searches for one grammar stop after this many steps, a few seconds: the conflicts after that
/// have no example. (The 79 of the C++ grammar in examples/ without `#[glr]` take 240 million.)
const WORK: usize = 400_000_000;
/// Counting the readings of an example stops after this many steps: there may be exponentially many ways to split it
const COUNT: u32 = 300_000;
/// What a triple that is found counts for, compared to an item looked at
const FOUND: usize = 20;

pub struct Finder<'a> {
    g: &'a Grammar,
    t: &'a Tables,
    nul: Vec<bool>,
    first: Vec<Vec<bool>>,
    /// Predecessors of each state: (state, symbol) with a transition on symbol to it
    rev: Vec<Vec<(usize, GSym)>>,
    /// What is left of `WORK`
    left: Cell<usize>,
}

type Node = (usize, usize, usize, Option<usize>);

impl<'a> Finder<'a> {
    pub fn new(g: &'a Grammar, t: &'a Tables) -> Finder<'a> {
        let nul = nullable(g);
        let nt = g.terminals.len();
        let mut first = vec![vec![false; nt]; g.nonterms.len()];
        loop {
            let mut changed = false;
            for p in &g.prods {
                for &x in &p.rhs {
                    match x {
                        GSym::T(a) => {
                            if !first[p.lhs][a] {
                                first[p.lhs][a] = true;
                                changed = true;
                            }
                        }
                        GSym::N(n) => {
                            let from = first[n].clone();
                            for (a, &f) in from.iter().enumerate() {
                                if f && !first[p.lhs][a] {
                                    first[p.lhs][a] = true;
                                    changed = true;
                                }
                            }
                        }
                    }
                    if !matches!(x, GSym::N(n) if nul[n]) {
                        break;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut rev = vec![vec![]; t.states.len()];
        for (s, st) in t.states.iter().enumerate() {
            for (&sym, &to) in &st.trans {
                rev[to].push((s, sym));
            }
        }
        Finder { g, t, nul, first, rev, left: Cell::new(WORK) }
    }

    fn spend(&self, work: usize) {
        self.left.set(self.left.get().saturating_sub(work));
    }

    /// Whether `a` can start `syms`, and whether `syms` can be empty.
    fn starts(&self, syms: &[GSym], a: usize) -> (bool, bool) {
        for &x in syms {
            match x {
                GSym::T(b) => return (b == a, false),
                GSym::N(n) => {
                    if self.first[n][a] {
                        return (true, false);
                    }
                    if !self.nul[n] {
                        return (false, false);
                    }
                }
            }
        }
        (false, true)
    }

    /// A derivation reaching item (prod, dot) in `state` with `la` (if any) right after it.
    pub fn find(&self, state: usize, prod: usize, dot: usize, la: Option<usize>) -> Option<Derivation> {
        let g = self.g;
        let target: Node = (state, prod, dot, la);
        let mut next: HashMap<Node, Option<Node>> = HashMap::new();
        next.insert(target, None);
        // Items at their start: all of a nonterminal, with the same lookahead, come from the same ones
        let mut predicted: HashSet<(usize, usize, Option<usize>)> = HashSet::new();
        let mut q = VecDeque::from([target]);
        let mut root = None;
        while let Some(n @ (s, p, d, la)) = q.pop_front() {
            if d == 0 && matches!(g.nonterms[g.prods[p].lhs].kind, NontermKind::Start(_)) && la.is_none() && self.t.start_states.contains(&s) {
                root = Some(n);
                break;
            }
            if d == 0 && !predicted.insert((s, g.prods[p].lhs, la)) {
                continue;
            }
            self.spend(if d > 0 { self.rev[s].len() } else { self.t.states[s].items.len() });
            if next.len() > LIMIT || self.left.get() == 0 {
                return None;
            }
            let mut push = |m: Node, next: &mut HashMap<Node, Option<Node>>| {
                self.spend(FOUND);
                if let std::collections::hash_map::Entry::Vacant(v) = next.entry(m) {
                    v.insert(Some(n));
                    q.push_back(m);
                }
            };
            if d > 0 {
                let x = g.prods[p].rhs[d - 1];
                for &(s2, y) in &self.rev[s] {
                    if y == x {
                        push((s2, p, d - 1, la), &mut next);
                    }
                }
            } else {
                let b = g.prods[p].lhs;
                for &(q2, e) in &self.t.states[s].items {
                    if g.prods[q2].rhs.get(e) != Some(&GSym::N(b)) {
                        continue;
                    }
                    let la2 = match la {
                        None => None,
                        Some(a) => {
                            let (starts, empty) = self.starts(&g.prods[q2].rhs[e + 1..], a);
                            if starts {
                                None
                            } else if empty {
                                Some(a)
                            } else {
                                continue;
                            }
                        }
                    };
                    push((s, q2, e, la2), &mut next);
                }
            }
        }
        // Walk from the root back to the target, building frames
        let mut cur = root?;
        let mut frames: Vec<(usize, usize)> = vec![(cur.1, cur.2)];
        while let Some(Some(n)) = next.get(&cur) {
            let n = *n;
            if n.1 == cur.1 && n.2 == cur.2 + 1 && frames.last().map(|f| f.0) == Some(n.1) {
                frames.last_mut().unwrap().1 = n.2;
            } else {
                frames.push((n.1, n.2));
            }
            cur = n;
        }
        Some(Derivation { frames })
    }
}

impl Derivation {
    /// The symbols of the sentential form, with the position of the dot.
    pub fn form(&self, g: &Grammar) -> (Vec<GSym>, usize) {
        let mut syms = Vec::new();
        for &(p, d) in &self.frames {
            syms.extend_from_slice(&g.prods[p].rhs[..d]);
        }
        let dot = syms.len();
        let &(p, d) = self.frames.last().unwrap();
        syms.extend_from_slice(&g.prods[p].rhs[d..]);
        for &(p, d) in self.frames[..self.frames.len() - 1].iter().rev() {
            syms.extend_from_slice(&g.prods[p].rhs[d + 1..]);
        }
        // The augmented rule's end of input
        syms.pop();
        (syms, dot)
    }

    /// The form with the derivation's phrases in brackets (frames that add nothing are not shown),
    /// and the dot if `dot`.
    pub fn bracketed(&self, g: &Grammar, dot: bool) -> String {
        let nul = nullable(g);
        let mut parts: Vec<String> = Vec::new();
        let last = self.frames.len() - 1;
        let mut closers: Vec<Vec<String>> = Vec::new();
        let mut outer = false;
        let name = |x: &GSym| if hidden(g, &nul, *x) { String::new() } else { g.sym_name(*x).to_string() };
        for (k, &(p, d)) in self.frames.iter().enumerate() {
            // The augmented rule's end of input is not shown
            let rhs = if k == 0 { &g.prods[p].rhs[..1] } else { &g.prods[p].rhs[..] };
            // A bracket that would hold the whole form, or the same as the one around it, is left out
            let visible = |xs: &[GSym]| xs.iter().any(|&x| !hidden(g, &nul, x));
            let adds = visible(&rhs[..d.min(rhs.len())]) || (d + 1 < rhs.len() && visible(&rhs[d + 1..]));
            let shown = k > 1 && outer && (k == last || adds);
            outer |= k > 0 && adds;
            if shown {
                parts.push("[".into());
            }
            parts.extend(rhs[..d.min(rhs.len())].iter().map(name));
            let mut close = Vec::new();
            if k == last {
                if dot {
                    parts.push(".".into());
                }
                parts.extend(rhs[d.min(rhs.len())..].iter().map(name));
            } else {
                close.extend(rhs[d + 1..].iter().map(name));
            }
            if shown {
                close.push("]".into());
            }
            closers.push(close);
        }
        for c in closers.into_iter().rev() {
            parts.extend(c);
        }
        // Brackets hug their contents
        parts.retain(|w| !w.is_empty());
        let mut s = String::new();
        for (i, w) in parts.iter().enumerate() {
            if i > 0 && w != "]" && parts[i - 1] != "[" {
                s.push(' ');
            }
            s.push_str(w);
        }
        s
    }
}

/// Symbols left out of examples: `list(X)`, `option(X)` and the like where they can be empty
pub fn hidden(g: &Grammar, nul: &[bool], x: GSym) -> bool {
    matches!(x, GSym::N(n) if nul[n] && matches!(g.nonterms[n].kind, NontermKind::Macro(..) | NontermKind::Builder { .. }))
}

/// Whether the sentential form `syms` has two parse trees from nonterminal `start` (nonterminals in
/// `syms` stand for themselves). Derivations through cycles are not counted, and nor are those that
/// are not found within `COUNT` steps.
pub fn ambiguous(g: &Grammar, start: usize, syms: &[GSym]) -> bool {
    let mut memo: HashMap<(GSym, usize, usize), u32> = HashMap::new();
    let mut left = COUNT;
    count(g, GSym::N(start), 0, syms.len(), syms, &mut memo, &mut left) >= 2 && left > 0
}

fn count(g: &Grammar, x: GSym, i: usize, j: usize, syms: &[GSym], memo: &mut HashMap<(GSym, usize, usize), u32>, left: &mut u32) -> u32 {
    *left = left.saturating_sub(1);
    if *left == 0 {
        return 0;
    }
    if let Some(&c) = memo.get(&(x, i, j)) {
        return c;
    }
    memo.insert((x, i, j), 0); // a cycle back to here derives nothing new
    let mut c = if j == i + 1 && syms[i] == x { 1 } else { 0 };
    if let GSym::N(n) = x {
        for &p in &g.prods_of[n] {
            c += count_seq(g, &g.prods[p].rhs, i, j, syms, memo, left);
            if c >= 2 {
                break;
            }
        }
    }
    let c = c.min(2);
    memo.insert((x, i, j), c);
    c
}

fn count_seq(g: &Grammar, rhs: &[GSym], i: usize, j: usize, syms: &[GSym], memo: &mut HashMap<(GSym, usize, usize), u32>, left: &mut u32) -> u32 {
    match rhs.split_first() {
        None => (i == j) as u32,
        Some((&x, rest)) => {
            let mut c = 0;
            for k in i..=j {
                let a = count(g, x, i, k, syms, memo, left);
                if a > 0 {
                    c += a * count_seq(g, rest, k, j, syms, memo, left);
                    if c >= 2 {
                        return 2;
                    }
                }
            }
            c
        }
    }
}
