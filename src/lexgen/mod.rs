//! Lexer generation: regex -> NFA (Thompson) -> DFA (subset construction) -> minimization.
//!
//! The resulting DFA is a language-independent table that each backend emits as is.
//! `Dfa::longest_match` is the reference implementation, used by `polyacc lex` and as the baseline for cross-language tests.

pub mod regex;
pub mod unicode;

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
        for (b, cl) in class.iter_mut().enumerate() {
            let key = (*cl, set.contains(b as u8));
            let c = *remap.entry(key).or_insert_with(|| {
                next += 1;
                next - 1
            });
            *cl = c;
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
    // The classes each distinct byte set covers
    let classes_of: HashMap<ByteSet, Vec<usize>> = all_sets.iter().map(|set| (*set, (0..num_classes).filter(|&c| set.contains(rep[c])).collect())).collect();
    while let Some(d) = queue.pop_front() {
        let mut by_class: Vec<Vec<u32>> = vec![Vec::new(); num_classes];
        for &s in &sets[d as usize] {
            for (set, t) in &nfa.edges[s as usize] {
                for &c in &classes_of[set] {
                    by_class[c].push(*t);
                }
            }
        }
        for (c, targets) in by_class.into_iter().enumerate() {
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

    let dfa = minimize(&Dfa { byte_class, num_classes, trans, accept }).0;
    LexerBuild { dfa, shadowed }
}

/// One minimal DFA for several: its start state for each of them.
/// The accepted patterns must mean the same in all of them.
pub fn merge(dfas: &[Dfa]) -> (Dfa, Vec<usize>) {
    // Bytes are in one class if they are in every DFA
    let mut classes: HashMap<Vec<u16>, u16> = HashMap::new();
    let mut byte_class = Vec::with_capacity(256);
    // Representative byte of each class
    let mut rep = Vec::new();
    for b in 0..256 {
        let n = classes.len() as u16;
        let c = *classes.entry(dfas.iter().map(|d| d.byte_class[b]).collect()).or_insert(n);
        if c == n {
            rep.push(b);
        }
        byte_class.push(c);
    }
    let (mut trans, mut accept, mut starts) = (Vec::new(), Vec::new(), Vec::new());
    for d in dfas {
        let first = trans.len() as u32;
        starts.push(first as usize);
        trans.extend(d.trans.iter().map(|row| rep.iter().map(|&b| row[d.byte_class[b] as usize].map(|t| t + first)).collect::<Vec<_>>()));
        accept.extend_from_slice(&d.accept);
    }
    let (dfa, state_of) = minimize(&Dfa { byte_class, num_classes: rep.len(), trans, accept });
    (dfa, starts.iter().map(|&s| state_of[s]).collect())
}

/// Minimization by Moore's partition refinement. Also returns the new number of each state.
fn minimize(dfa: &Dfa) -> (Dfa, Vec<usize>) {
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
    for (s, &b) in block.iter().enumerate().take(n) {
        if let std::collections::hash_map::Entry::Vacant(e) = renum.entry(b) {
            e.insert(order.len() as u32);
            order.push(s);
        }
    }
    let trans = order
        .iter()
        .map(|&s| dfa.trans[s].iter().map(|t| t.map(|t| renum[&block[t as usize]])).collect())
        .collect();
    let accept = order.iter().map(|&s| dfa.accept[s]).collect();
    let state_of = block.iter().map(|b| renum[b] as usize).collect();
    (Dfa { byte_class: dfa.byte_class.clone(), num_classes: dfa.num_classes, trans, accept }, state_of)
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

    /// Whether the DFA of `pattern` matches exactly the UTF-8 encodings of the members of `set`,
    /// checked on the first 2048 code points, every 61st, and around the boundaries of
    /// \p{L}'s ranges and of the UTF-8 encoding lengths
    fn matches_exactly(pattern: &str, set: impl Fn(u32) -> bool) {
        let b = build(&pats(&[(pattern, false)]));
        let mut cs: Vec<u32> = (0..0x800).chain((0..=0x10FFFF).step_by(61)).collect();
        for &(lo, hi) in regex::CharSet::property("L").unwrap().ranges().iter().chain(&[(0x800, 0xFFFF), (0x10000, 0x10FFFF), (0xD800, 0xDFFF)]) {
            cs.extend([lo.saturating_sub(1), lo, hi, hi + 1]);
        }
        for c in cs.into_iter().filter_map(char::from_u32) {
            let mut buf = [0u8; 4];
            let enc = c.encode_utf8(&mut buf).as_bytes();
            let m = b.dfa.longest_match(enc, 0);
            assert_eq!(m.is_some(), set(c as u32), "{} on U+{:04X}", pattern, c as u32);
            if let Some((n, _)) = m {
                assert_eq!(n, enc.len(), "{} on U+{:04X}", pattern, c as u32);
            }
        }
    }

    #[test]
    fn unicode_classes() {
        let letter = regex::CharSet::property("L").unwrap();
        matches_exactly(r"\p{L}", |c| letter.contains(c));
        matches_exactly(r"\PL", |c| !letter.contains(c));
        matches_exactly(r"[^\p{L}\d]", |c| !letter.contains(c) && !(0x30..=0x39).contains(&c));
        matches_exactly(r"[\u{3B1}-\u{3C9}a]", |c| (0x3B1..=0x3C9).contains(&c) || c == 0x61);
        matches_exactly("[^α]", |c| c != 0x3B1);
        matches_exactly(r"[\u{7F}-\u{10FFFF}]", |c| c >= 0x7F);
        let b = build(&pats(&[(r"[\p{XID_Start}_]\p{XID_Continue}*", false)]));
        assert_eq!(b.dfa.longest_match("変数_1x+".as_bytes(), 0), Some((9, 0)));
        assert_eq!(b.dfa.longest_match("1x".as_bytes(), 0), None);
        // An ASCII-only class is still a set of bytes
        let b = build(&pats(&[("[^a]", false)]));
        assert_eq!(b.dfa.longest_match("é".as_bytes(), 0), Some((1, 0)));
    }

    #[test]
    fn repeat_bounds() {
        let p = pats(&[("a{2,3}", false)]);
        let b = build(&p);
        assert_eq!(b.dfa.longest_match(b"a", 0), None);
        assert_eq!(b.dfa.longest_match(b"aaaa", 0), Some((3, 0)));
    }
}
