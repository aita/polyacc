//! Lexer generation: regex -> NFA (Thompson) -> DFA (subset construction) -> minimization.
//!
//! The resulting DFA is a language-independent table that each backend emits as is.
//! `Dfa::longest_match` is the reference implementation, used by `polyacc lex` and as the baseline for cross-language tests.

pub mod regex;

use regex::{ByteSet, Re};
use std::collections::{BTreeSet, HashMap, VecDeque};

/// One DFA accepting pattern (a token or a skip).
#[derive(Clone, Debug)]
pub struct PatternSpec {
    pub re: Re,
    /// Lower wins (tie-breaker for equal-length matches).
    pub priority: u32,
    /// Identifier used by the caller (e.g. token number).
    pub id: usize,
}

// ---------------- NFA ----------------

#[derive(Default)]
struct Nfa {
    eps: Vec<Vec<u32>>,
    edges: Vec<Vec<(ByteSet, u32)>>,
    /// Accepting state -> pattern index
    accept: Vec<Option<usize>>,
}

impl Nfa {
    fn new_state(&mut self) -> u32 {
        self.eps.push(vec![]);
        self.edges.push(vec![]);
        self.accept.push(None);
        (self.eps.len() - 1) as u32
    }

    /// Build `re` as an (entry, exit) fragment.
    fn build(&mut self, re: &Re) -> (u32, u32) {
        match re {
            Re::Epsilon => {
                let s = self.new_state();
                (s, s)
            }
            Re::Set(set) => {
                let s = self.new_state();
                let e = self.new_state();
                self.edges[s as usize].push((*set, e));
                (s, e)
            }
            Re::Concat(v) => {
                let (s, mut e) = self.build(&v[0]);
                for r in &v[1..] {
                    let (s2, e2) = self.build(r);
                    self.eps[e as usize].push(s2);
                    e = e2;
                }
                (s, e)
            }
            Re::Alt(v) => {
                let s = self.new_state();
                let e = self.new_state();
                for r in v {
                    let (s2, e2) = self.build(r);
                    self.eps[s as usize].push(s2);
                    self.eps[e2 as usize].push(e);
                }
                (s, e)
            }
            Re::Star(r) => {
                let s = self.new_state();
                let (s2, e2) = self.build(r);
                self.eps[s as usize].push(s2);
                self.eps[e2 as usize].push(s);
                (s, s)
            }
            Re::Plus(r) => {
                let (s2, e2) = self.build(r);
                let e = self.new_state();
                self.eps[e2 as usize].push(s2);
                self.eps[e2 as usize].push(e);
                (s2, e)
            }
            Re::Opt(r) => {
                let s = self.new_state();
                let (s2, e2) = self.build(r);
                self.eps[s as usize].push(s2);
                self.eps[s as usize].push(e2);
                (s, e2)
            }
            Re::Repeat(r, min, max) => {
                let mut parts: Vec<Re> = Vec::new();
                for _ in 0..*min {
                    parts.push((**r).clone());
                }
                match max {
                    None => parts.push(Re::Star(r.clone())),
                    Some(m) => {
                        for _ in *min..*m {
                            parts.push(Re::Opt(r.clone()));
                        }
                    }
                }
                if parts.is_empty() {
                    self.build(&Re::Epsilon)
                } else {
                    self.build(&Re::Concat(parts))
                }
            }
        }
    }

    fn closure(&self, states: impl IntoIterator<Item = u32>) -> BTreeSet<u32> {
        let mut set = BTreeSet::new();
        let mut stack: Vec<u32> = states.into_iter().collect();
        while let Some(s) = stack.pop() {
            if set.insert(s) {
                stack.extend(self.eps[s as usize].iter().copied());
            }
        }
        set
    }
}

// ---------------- DFA ----------------

/// Minimized DFA. State 0 is the start state.
#[derive(Clone, Debug)]
pub struct Dfa {
    /// Byte -> character class number
    pub byte_class: Vec<u16>,
    pub num_classes: usize,
    /// `trans[state][class]` = target state (`None` is a dead end)
    pub trans: Vec<Vec<Option<u32>>>,
    /// State -> accepted pattern (index into `patterns`)
    pub accept: Vec<Option<usize>>,
}

/// Result of `build`.
pub struct LexerBuild {
    pub dfa: Dfa,
    /// Patterns that never win on any input: (losing pattern, winning pattern)
    pub shadowed: Vec<(usize, usize)>,
}

/// Partition all bytes into classes that no transition distinguishes.
fn byte_classes(sets: &[ByteSet]) -> (Vec<u16>, usize) {
    let mut class = vec![0u16; 256];
    let mut n = 1usize;
    for set in sets {
        let mut remap: HashMap<(u16, bool), u16> = HashMap::new();
        let mut next = 0u16;
        for b in 0..256usize {
            let key = (class[b], set.contains(b as u8));
            let c = *remap.entry(key).or_insert_with(|| {
                next += 1;
                next - 1
            });
            class[b] = c;
        }
        n = next as usize;
    }
    (class, n)
}

pub fn build(patterns: &[PatternSpec]) -> LexerBuild {
    let mut nfa = Nfa::default();
    let start = nfa.new_state();
    for (i, p) in patterns.iter().enumerate() {
        let (s, e) = nfa.build(&p.re);
        nfa.eps[start as usize].push(s);
        nfa.accept[e as usize] = Some(i);
    }

    let all_sets: Vec<ByteSet> = {
        let mut v: Vec<ByteSet> = nfa.edges.iter().flatten().map(|(s, _)| *s).collect();
        v.sort_by_key(|s| s.0);
        v.dedup();
        v
    };
    let (byte_class, num_classes) = byte_classes(&all_sets);
    // Representative byte of each class
    let mut rep = vec![0u8; num_classes];
    for b in (0..256usize).rev() {
        rep[byte_class[b] as usize] = b as u8;
    }

    let better = |a: usize, b: usize| (patterns[a].priority, a) < (patterns[b].priority, b);

    // Subset construction
    let mut index: HashMap<BTreeSet<u32>, u32> = HashMap::new();
    let mut sets: Vec<BTreeSet<u32>> = Vec::new();
    let mut trans: Vec<Vec<Option<u32>>> = Vec::new();
    let mut queue = VecDeque::new();
    let s0 = nfa.closure([start]);
    index.insert(s0.clone(), 0);
    sets.push(s0);
    trans.push(vec![None; num_classes]);
    queue.push_back(0u32);
    while let Some(d) = queue.pop_front() {
        for c in 0..num_classes {
            let b = rep[c];
            let mut targets = Vec::new();
            for &s in &sets[d as usize] {
                for (set, t) in &nfa.edges[s as usize] {
                    if set.contains(b) {
                        targets.push(*t);
                    }
                }
            }
            if targets.is_empty() {
                continue;
            }
            let cl = nfa.closure(targets);
            let id = match index.get(&cl) {
                Some(&id) => id,
                None => {
                    let id = sets.len() as u32;
                    index.insert(cl.clone(), id);
                    sets.push(cl);
                    trans.push(vec![None; num_classes]);
                    queue.push_back(id);
                    id
                }
            };
            trans[d as usize][c] = Some(id);
        }
    }

    // Decide accepting patterns and record patterns that lost
    let mut accept = Vec::with_capacity(sets.len());
    let mut ever_won = vec![false; patterns.len()];
    let mut loses_to: Vec<Option<usize>> = vec![None; patterns.len()];
    for set in &sets {
        let accs: Vec<usize> = set.iter().filter_map(|&s| nfa.accept[s as usize]).collect();
        let winner = accs.iter().copied().reduce(|a, b| if better(a, b) { a } else { b });
        if let Some(w) = winner {
            ever_won[w] = true;
            for &a in &accs {
                if a != w && loses_to[a].is_none() {
                    loses_to[a] = Some(w);
                }
            }
        }
        accept.push(winner);
    }
    let shadowed = (0..patterns.len())
        .filter(|&i| !ever_won[i])
        .filter_map(|i| loses_to[i].map(|w| (i, w)))
        .collect();

    let dfa = minimize(Dfa { byte_class, num_classes, trans, accept });
    LexerBuild { dfa, shadowed }
}

/// Minimization by Moore's partition refinement.
fn minimize(dfa: Dfa) -> Dfa {
    let n = dfa.trans.len();
    // Initial partition: states with the same accepting pattern
    let mut block: Vec<u32> = {
        let mut m: HashMap<Option<usize>, u32> = HashMap::new();
        dfa.accept
            .iter()
            .map(|a| {
                let len = m.len() as u32;
                *m.entry(*a).or_insert(len)
            })
            .collect()
    };
    loop {
        let mut m: HashMap<(u32, Vec<Option<u32>>), u32> = HashMap::new();
        let next: Vec<u32> = (0..n)
            .map(|s| {
                let sig = (block[s], dfa.trans[s].iter().map(|t| t.map(|t| block[t as usize])).collect());
                let len = m.len() as u32;
                *m.entry(sig).or_insert(len)
            })
            .collect();
        let changed = m.len() != block.iter().collect::<BTreeSet<_>>().len();
        block = next;
        if !changed {
            break;
        }
    }
    // Renumber blocks so the start state's block is 0 (in order of appearance)
    let mut renum: HashMap<u32, u32> = HashMap::new();
    let mut order = Vec::new();
    for s in 0..n {
        if !renum.contains_key(&block[s]) {
            renum.insert(block[s], order.len() as u32);
            order.push(s);
        }
    }
    let trans = order
        .iter()
        .map(|&s| dfa.trans[s].iter().map(|t| t.map(|t| renum[&block[t as usize]])).collect())
        .collect();
    let accept = order.iter().map(|&s| dfa.accept[s]).collect();
    Dfa { byte_class: dfa.byte_class, num_classes: dfa.num_classes, trans, accept }
}

impl Dfa {
    pub fn num_states(&self) -> usize {
        self.trans.len()
    }

    /// Longest match of `input[pos..]`. Returns (length, pattern).
    pub fn longest_match(&self, input: &[u8], pos: usize) -> Option<(usize, usize)> {
        let mut state = 0u32;
        let mut last = None;
        let mut i = pos;
        loop {
            if let Some(p) = self.accept[state as usize] {
                if i > pos {
                    last = Some((i - pos, p));
                }
            }
            if i >= input.len() {
                break;
            }
            match self.trans[state as usize][self.byte_class[input[i] as usize] as usize] {
                Some(t) => {
                    state = t;
                    i += 1;
                }
                None => break,
            }
        }
        last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pats(specs: &[(&str, bool)]) -> Vec<PatternSpec> {
        // (pattern, is literal). Literals take priority.
        specs
            .iter()
            .enumerate()
            .map(|(i, (s, lit))| PatternSpec {
                re: if *lit { Re::literal(s) } else { regex::parse(s).unwrap() },
                priority: if *lit { 0 } else { 1 },
                id: i,
            })
            .collect()
    }

    #[test]
    fn keywords_beat_identifiers() {
        let p = pats(&[("[a-z]+", false), ("let", true), ("[0-9]+", false)]);
        let b = build(&p);
        assert!(b.shadowed.is_empty());
        assert_eq!(b.dfa.longest_match(b"let", 0), Some((3, 1)));
        assert_eq!(b.dfa.longest_match(b"letx", 0), Some((4, 0)));
        assert_eq!(b.dfa.longest_match(b"12a", 0), Some((2, 2)));
        assert_eq!(b.dfa.longest_match(b"+", 0), None);
    }

    #[test]
    fn detects_shadowing() {
        let p = pats(&[("[a-z]+", false), ("[a-c]+", false)]);
        let b = build(&p);
        assert_eq!(b.shadowed, vec![(1, 0)]);
    }

    #[test]
    fn minimizes() {
        // the minimal DFA for (a|b)*abb has 4 states
        let p = pats(&[("(a|b)*abb", false)]);
        let b = build(&p);
        assert_eq!(b.dfa.num_states(), 4);
    }

    #[test]
    fn repeat_bounds() {
        let p = pats(&[("a{2,3}", false)]);
        let b = build(&p);
        assert_eq!(b.dfa.longest_match(b"a", 0), None);
        assert_eq!(b.dfa.longest_match(b"aaaa", 0), Some((3, 0)));
    }
}
