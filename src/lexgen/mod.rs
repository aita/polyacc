//! Lexer generation: regex -> NFA (Thompson) -> DFA (subset construction) -> minimization.
//!
//! The resulting DFA is a language-independent table that each backend emits as is.
//! `Dfa::longest_match` is the reference implementation, used by `polypact lex` and as the baseline for cross-language tests.

pub mod regex;
pub mod unicode;

use regex::{ByteSet, Re};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// One DFA accepting pattern (a token or a skip).
#[derive(Clone, Debug)]
pub struct PatternSpec {
    pub re: Re,
    /// Lower wins (tie-breaker for equal-length matches).
    pub priority: u32,
    /// Identifier used by the caller (e.g. token number).
    pub id: usize,
}

// ---------------- UTF-8 ----------------
//
// The DFA reads bytes, and a token must not start or end inside a character of valid UTF-8: the
// runtimes cut the input there, which some languages answer with a panic. So the construction
// follows the decoding of the input while it follows the patterns. A byte that is not part of a
// valid character is a *stray*, and counts as the character U+FFFD (as in the text that Python
// reads with `errors="surrogateescape"`, or a browser). A leading byte is a stray only if the
// bytes after it do not complete a character, which is not known when it is read. So a DFA state
// keeps the two readings apart until it is:
//
// - `chars`: inside the character, or, if none is open, at a boundary;
// - `strays`: some of the open bytes are strays, matched by a pattern as U+FFFD;
// - `raw`: the open bytes were matched by name (`\xHH`), whatever they are part of.
//
// When the character is complete, `strays` is dropped; when it turns out not to be one, `chars`
// is. `[^"]*` matches every string of bytes without a `"` in this reading too, so its DFA is still
// one state with a loop; in general, the minimal DFA pays for the decoding only where a pattern
// tells characters apart.
//
// A state with an open character accepts only if every way to complete the character leads to a
// state that accepts too: then the longest match never ends inside a character. `[^ ]` can accept
// after a leading byte that turns out to be a stray, since it accepts the whole character
// otherwise. If that fails, a stray at the end of a token is not matched (it is an error of the
// lexer), and a pattern of named bytes is an error (`LexerBuild::splits`).

/// How far a character is read, by what may follow
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Open {
    /// At a boundary
    None,
    /// One more continuation byte
    One,
    /// Two more
    Two,
    // Three or two more, of which the first is restricted (no overlong forms, no surrogates, at
    // most U+10FFFF)
    E0,
    Ed,
    F0,
    F1,
    F4,
}

/// The ranges of leading bytes and what they open
const LEADS: [(u8, u8, Open); 8] = [
    (0xC2, 0xDF, Open::One),
    (0xE0, 0xE0, Open::E0),
    (0xE1, 0xEC, Open::Two),
    (0xED, 0xED, Open::Ed),
    (0xEE, 0xEF, Open::Two),
    (0xF0, 0xF0, Open::F0),
    (0xF1, 0xF3, Open::F1),
    (0xF4, 0xF4, Open::F4),
];

impl Open {
    /// The continuation bytes that go on with the character, and what is open after them
    fn next(self) -> Option<(u8, u8, Open)> {
        Some(match self {
            Open::None => return None,
            Open::One => (0x80, 0xBF, Open::None),
            Open::Two => (0x80, 0xBF, Open::One),
            Open::E0 => (0xA0, 0xBF, Open::One),
            Open::Ed => (0x80, 0x9F, Open::One),
            Open::F0 => (0x90, 0xBF, Open::Two),
            Open::F1 => (0x80, 0xBF, Open::Two),
            Open::F4 => (0x80, 0x8F, Open::Two),
        })
    }

    /// What a byte opens at a boundary
    fn lead(b: u8) -> Open {
        LEADS.iter().find(|&&(lo, hi, _)| lo <= b && b <= hi).map_or(Open::None, |l| l.2)
    }
}

/// The byte sets that `Open` tells apart
fn utf8_sets() -> Vec<ByteSet> {
    let mut v: Vec<ByteSet> = LEADS.iter().map(|&(lo, hi, _)| ByteSet::range(lo, hi)).collect();
    v.extend([ByteSet::range(0x80, 0x8F), ByteSet::range(0x90, 0x9F), ByteSet::range(0xA0, 0xBF)]);
    v
}

// ---------------- NFA ----------------

/// How an edge reads its byte
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    /// As a character, or as the next byte of one
    Char,
    /// As a stray, for a pattern that matches U+FFFD
    Stray,
    /// By name, wherever it is
    Raw,
}

#[derive(Default)]
struct Nfa {
    eps: Vec<Vec<u32>>,
    edges: Vec<Vec<(ByteSet, Reads, u32)>>,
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

    /// Edges from `s` to `e` for byte-range sequences sharing equal leading ranges. `seqs` is in
    /// order, as `CharSet::utf8` makes them.
    fn sequences(&mut self, seqs: &[&[(u8, u8)]], s: u32, e: u32) {
        let mut i = 0;
        while i < seqs.len() {
            let head = seqs[i][0];
            let n = seqs[i..].iter().take_while(|q| q[0] == head).count();
            let rests: Vec<&[(u8, u8)]> = seqs[i..i + n].iter().map(|q| &q[1..]).filter(|q| !q.is_empty()).collect();
            let t = if rests.is_empty() { e } else { self.new_state() };
            self.edges[s as usize].push((ByteSet::range(head.0, head.1), Reads::Char, t));
            self.sequences(&rests, t, e);
            i += n;
        }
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
                let ascii = set.0[2] | set.0[3] == 0;
                self.edges[s as usize].push((*set, if ascii { Reads::Char } else { Reads::Raw }, e));
                (s, e)
            }
            Re::Chars(set) => {
                let s = self.new_state();
                let e = self.new_state();
                let seqs = set.utf8();
                self.sequences(&seqs.iter().map(|q| &q[..]).collect::<Vec<_>>(), s, e);
                if set.contains(0xFFFD) {
                    self.edges[s as usize].push((ByteSet::range(0x80, 0xFF), Reads::Stray, e));
                }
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
    /// Patterns of bytes named by `\xHH` whose matches may end inside a character
    pub splits: Vec<usize>,
}

/// The lexer would have more than `MAX_STATES` states, or take too much memory to build
#[derive(Debug)]
pub struct TooLarge;

/// Limits on the automata, far above what lexers need (the C grammar's has about 1200 states) and
/// low enough to stay within a few hundred megabytes: `(a|b)*a(a|b){30}` has 2^31 states.
pub const MAX_STATES: usize = 50_000;
/// On the NFA states of one pattern, with its repetitions written out (`Re::size`)
pub const MAX_PATTERN: u64 = 200_000;
/// On the NFA states in the sets that the DFA states stand for, in all
const MAX_SET_ELEMENTS: usize = 40_000_000;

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

/// The sets of NFA states a DFA state stands for, sorted, by how the open bytes were read, and
/// what is open (see "UTF-8" above). `strays` and `raw` are empty if nothing is open.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Config {
    chars: Vec<u32>,
    strays: Vec<u32>,
    raw: Vec<u32>,
    open: Open,
}

impl Config {
    fn len(&self) -> usize {
        self.chars.len() + self.strays.len() + self.raw.len()
    }
}

struct Subsets<'a> {
    nfa: &'a Nfa,
    /// The classes each distinct byte set covers
    classes_of: HashMap<ByteSet, Vec<usize>>,
    /// Representative byte of each class
    rep: &'a [u8],
    /// Marks for `closure`
    seen: Vec<u32>,
    mark: u32,
}

impl Subsets<'_> {
    /// The targets, by class, of the edges from `from` that read as one of `reads`
    fn targets(&self, from: &[&[u32]], reads: &[Reads]) -> Vec<Vec<u32>> {
        let mut by_class = vec![Vec::new(); self.rep.len()];
        for &s in from.iter().copied().flatten() {
            for (set, r, t) in &self.nfa.edges[s as usize] {
                if reads.contains(r) {
                    for &c in &self.classes_of[set] {
                        by_class[c].push(*t);
                    }
                }
            }
        }
        by_class
    }

    fn closure(&mut self, mut stack: Vec<u32>) -> Vec<u32> {
        self.mark += 1;
        let mut out = Vec::new();
        while let Some(s) = stack.pop() {
            if std::mem::replace(&mut self.seen[s as usize], self.mark) != self.mark {
                out.push(s);
                stack.extend(&self.nfa.eps[s as usize]);
            }
        }
        out.sort_unstable();
        out
    }

    /// What follows `c`, by class
    fn next(&mut self, c: &Config) -> Vec<Config> {
        use Reads::*;
        // Going on with the open character
        let (go, go_strays, go_raw) = if c.open == Open::None {
            (vec![], vec![], vec![])
        } else {
            let mut strays = self.targets(&[&c.strays], &[Stray, Raw]);
            for (x, y) in strays.iter_mut().zip(self.targets(&[&c.raw], &[Stray])) {
                x.extend(y);
            }
            (self.targets(&[&c.chars], &[Char]), strays, self.targets(&[&c.raw], &[Raw]))
        };
        // At a boundary, or if what was open turns out to be no character. (The states in `chars`
        // are inside it then, and have no edge for the byte.)
        let from: &[&[u32]] = if c.open == Open::None { &[&c.chars] } else { &[&c.strays, &c.raw] };
        let (new, new_strays, new_raw) = (self.targets(from, &[Char]), self.targets(from, &[Stray]), self.targets(from, &[Raw]));
        (0..self.rep.len())
            .map(|k| {
                let b = self.rep[k];
                let (chars, strays, raw, open) = match c.open.next() {
                    // Complete: its bytes were no strays
                    Some((lo, hi, Open::None)) if (lo..=hi).contains(&b) => ([&go[k][..], &go_raw[k]].concat(), vec![], vec![], Open::None),
                    Some((lo, hi, open)) if (lo..=hi).contains(&b) => (go[k].clone(), go_strays[k].clone(), go_raw[k].clone(), open),
                    _ => match Open::lead(b) {
                        Open::None => ([&new[k][..], &new_strays[k], &new_raw[k]].concat(), vec![], vec![], Open::None),
                        open => (new[k].clone(), new_strays[k].clone(), new_raw[k].clone(), open),
                    },
                };
                // If only the reading as a character is left, its own edges say what may follow
                let open = if strays.is_empty() && raw.is_empty() { Open::None } else { open };
                Config { chars: self.closure(chars), strays: self.closure(strays), raw: self.closure(raw), open }
            })
            .collect()
    }
}

pub fn build(patterns: &[PatternSpec]) -> Result<LexerBuild, TooLarge> {
    let mut nfa = Nfa::default();
    let start = nfa.new_state();
    for (i, p) in patterns.iter().enumerate() {
        let (s, e) = nfa.build(&p.re);
        nfa.eps[start as usize].push(s);
        nfa.accept[e as usize] = Some(i);
    }

    let all_sets: Vec<ByteSet> = {
        let mut v: Vec<ByteSet> = nfa.edges.iter().flatten().map(|(s, _, _)| *s).chain(utf8_sets()).collect();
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
    let classes_of = all_sets.iter().map(|set| (*set, (0..num_classes).filter(|&c| set.contains(rep[c])).collect())).collect();
    let mut index: HashMap<Rc<Config>, u32> = HashMap::new();
    let mut sets: Vec<Rc<Config>> = Vec::new();
    let mut trans: Vec<Vec<Option<u32>>> = Vec::new();
    let mut elements = 0;
    let mut subsets = Subsets { nfa: &nfa, classes_of, rep: &rep, seen: vec![0; nfa.eps.len()], mark: 0 };
    let s0 = Rc::new(Config { chars: subsets.closure(vec![start]), strays: vec![], raw: vec![], open: Open::None });
    index.insert(s0.clone(), 0);
    sets.push(s0);
    let mut d = 0;
    while d < sets.len() {
        let from = sets[d].clone();
        let mut row = Vec::with_capacity(num_classes);
        for to in subsets.next(&from) {
            if to.len() == 0 {
                row.push(None);
                continue;
            }
            row.push(Some(match index.get(&to) {
                Some(&id) => id,
                None => {
                    let id = sets.len() as u32;
                    elements += to.len();
                    if sets.len() >= MAX_STATES || elements > MAX_SET_ELEMENTS {
                        return Err(TooLarge);
                    }
                    let to = Rc::new(to);
                    index.insert(to.clone(), id);
                    sets.push(to);
                    id
                }
            }));
        }
        trans.push(row);
        d += 1;
    }
    drop(index);

    // Decide accepting patterns and record patterns that lost
    let mut accept = Vec::with_capacity(sets.len());
    let mut ever_won = vec![false; patterns.len()];
    let mut loses_to: Vec<Option<usize>> = vec![None; patterns.len()];
    let accepted: Vec<Vec<usize>> = sets
        .iter()
        .map(|set| set.chars.iter().chain(&set.strays).chain(&set.raw).filter_map(|&s| nfa.accept[s as usize]).collect())
        .collect();
    // Whether every way to complete the open character leads to an accepting state
    fn completes(state: usize, open: Open, trans: &[Vec<Option<u32>>], accepted: &[Vec<usize>], class: &[u16]) -> bool {
        let Some((lo, hi, next)) = open.next() else { return !accepted[state].is_empty() };
        let mut last = None;
        (lo..=hi).all(|b| {
            let c = class[b as usize];
            last.replace(c) == Some(c) || trans[state][c as usize].is_some_and(|t| completes(t as usize, next, trans, accepted, class))
        })
    }
    let mut splits = BTreeSet::new();
    for (s, set) in sets.iter().enumerate() {
        let mut accs = &accepted[s][..];
        if !accs.is_empty() && !completes(s, set.open, &trans, &accepted, &byte_class) {
            splits.extend(accs.iter().copied().filter(|&a| patterns[a].re.has_raw_bytes()));
            accs = &[];
        }
        let winner = accs.iter().copied().reduce(|a, b| if better(a, b) { a } else { b });
        if let Some(w) = winner {
            ever_won[w] = true;
            for &a in accs {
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

    let mut dfa = minimize(&Dfa { byte_class, num_classes, trans, accept }, &[0]).0;
    dfa.join_classes();
    Ok(LexerBuild { dfa, shadowed, splits: splits.into_iter().collect() })
}

/// One minimal DFA for several, and in it their states `roots` (DFA, state), from which it starts.
/// The accepted patterns must mean the same in all of them.
pub fn merge(dfas: &[Dfa], roots: &[(usize, usize)]) -> (Dfa, Vec<usize>) {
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
    let (mut trans, mut accept, mut firsts) = (Vec::new(), Vec::new(), Vec::new());
    for d in dfas {
        let first = trans.len() as u32;
        firsts.push(first as usize);
        trans.extend(d.trans.iter().map(|row| rep.iter().map(|&b| row[d.byte_class[b] as usize].map(|t| t + first)).collect::<Vec<_>>()));
        accept.extend_from_slice(&d.accept);
    }
    let (mut dfa, starts) = minimize(&Dfa { byte_class, num_classes: rep.len(), trans, accept }, &roots.iter().map(|&(d, s)| firsts[d] + s).collect::<Vec<_>>());
    dfa.join_classes();
    (dfa, starts)
}

/// Minimization by Hopcroft's partition refinement, without the states that lead nowhere. Also
/// returns the new numbers of the start states.
fn minimize(dfa: &Dfa, starts: &[usize]) -> (Dfa, Vec<usize>) {
    let n = dfa.trans.len();
    // A dead end is a state of its own, `n`
    let target = |s: usize, c: usize| if s == n { n } else { dfa.trans[s][c].map_or(n, |t| t as usize) };
    // The predecessors of each state by class, packed: those of `t` by `c` are
    // `preds[at[c * (n + 1) + t]..at[c * (n + 1) + t + 1]]`
    let m = n + 1;
    let mut at = vec![0u32; dfa.num_classes * m + 1];
    for c in 0..dfa.num_classes {
        for s in 0..m {
            at[c * m + target(s, c) + 1] += 1;
        }
    }
    for i in 1..at.len() {
        at[i] += at[i - 1];
    }
    let mut fill = at.clone();
    let mut preds = vec![0u32; dfa.num_classes * m];
    for c in 0..dfa.num_classes {
        for s in 0..m {
            let k = &mut fill[c * m + target(s, c)];
            preds[*k as usize] = s as u32;
            *k += 1;
        }
    }
    drop(fill);
    // Blocks are ranges of `order`. Initially: the states with the same accepting pattern, and
    // the dead end with those that accept nothing
    let key = |s: usize| if s == n { None } else { dfa.accept[s] };
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by_key(|&s| key(s));
    let mut place = vec![0; m];
    let mut block = vec![0usize; m];
    let mut range: Vec<(usize, usize)> = Vec::new();
    for (i, &s) in order.iter().enumerate() {
        place[s] = i;
        if i == 0 || key(order[i - 1]) != key(s) {
            range.push((i, i));
        }
        block[s] = range.len() - 1;
        range.last_mut().unwrap().1 = i + 1;
    }
    // Blocks to split the others by
    let mut work: Vec<usize> = (0..range.len()).collect();
    let mut queued = vec![true; range.len()];
    // The number of states moved to the front of each block in this round
    let mut moved = vec![0usize; range.len()];
    while let Some(w) = work.pop() {
        queued[w] = false;
        let splitter: Vec<usize> = order[range[w].0..range[w].1].to_vec();
        for c in 0..dfa.num_classes {
            let mut touched = Vec::new();
            for &t in &splitter {
                for &s in &preds[at[c * m + t] as usize..at[c * m + t + 1] as usize] {
                    let s = s as usize;
                    let b = block[s];
                    if moved[b] == 0 {
                        touched.push(b);
                    }
                    let (i, j) = (place[s], range[b].0 + moved[b]);
                    order.swap(i, j);
                    place[order[i]] = i;
                    place[s] = j;
                    moved[b] += 1;
                }
            }
            for b in touched {
                let k = std::mem::take(&mut moved[b]);
                let (lo, hi) = range[b];
                if lo + k == hi {
                    continue;
                }
                // The smaller part becomes the new block, so that each state is renamed rarely
                let new = range.len();
                let part = if k <= hi - lo - k { (lo, lo + k) } else { (lo + k, hi) };
                range[b] = if part.0 == lo { (lo + k, hi) } else { (lo, lo + k) };
                range.push(part);
                moved.push(0);
                queued.push(true);
                work.push(new);
                for &s in &order[part.0..part.1] {
                    block[s] = new;
                }
            }
        }
    }
    // Renumber blocks so the start state's block is 0 (in order of appearance)
    let mut renum: HashMap<usize, u32> = HashMap::new();
    let mut order = Vec::new();
    let dead = block[n];
    for (s, &b) in block.iter().enumerate().take(n) {
        if b == dead && !starts.contains(&s) {
            continue;
        }
        if let std::collections::hash_map::Entry::Vacant(e) = renum.entry(b) {
            e.insert(order.len() as u32);
            order.push(s);
        }
    }
    let trans = order
        .iter()
        .map(|&s| dfa.trans[s].iter().map(|t| t.map(|t| block[t as usize]).filter(|&b| b != dead).map(|b| renum[&b])).collect())
        .collect();
    let accept = order.iter().map(|&s| dfa.accept[s]).collect();
    let starts = starts.iter().map(|&s| renum[&block[s]] as usize).collect();
    (Dfa { byte_class: dfa.byte_class.clone(), num_classes: dfa.num_classes, trans, accept }, starts)
}

impl Dfa {
    pub fn num_states(&self) -> usize {
        self.trans.len()
    }

    /// Make one class of the bytes that no transition tells apart (building tells more apart than
    /// the result).
    fn join_classes(&mut self) {
        let mut columns: HashMap<Vec<Option<u32>>, u16> = HashMap::new();
        let mut keep = Vec::new();
        let new_class: Vec<u16> = (0..self.num_classes)
            .map(|c| {
                let next = columns.len() as u16;
                let k = *columns.entry(self.trans.iter().map(|row| row[c]).collect()).or_insert(next);
                if k == next {
                    keep.push(c);
                }
                k
            })
            .collect();
        for row in &mut self.trans {
            *row = keep.iter().map(|&c| row[c]).collect();
        }
        for c in &mut self.byte_class {
            *c = new_class[*c as usize];
        }
        self.num_classes = keep.len();
    }

    /// A character that is no match on its own, if there is one: at the end of the input, or before
    /// some text, nothing matches there. A printable one if possible
    pub fn unmatched_char(&self) -> Option<char> {
        let alone = |c: char| {
            let mut buf = [0; 4];
            let s = c.encode_utf8(&mut buf).as_bytes();
            self.longest_match(s, 0).is_some_and(|m| m.0 == s.len())
        };
        let ascii = (0x21..0x7Fu8).chain(0..0x21).chain([0x7F]).map(char::from);
        // Of the others, the first of each range that the DFA may tell from the one before
        let mut lasts: Vec<u8> = (0x80..=0xBF).filter(|&b| b == 0x80 || self.byte_class[b as usize] != self.byte_class[b as usize - 1]).collect();
        lasts.extend([0x90, 0xA0]);
        let mut others = Vec::new();
        for lead in 0xC2..=0xF4u8 {
            if ![0xC2, 0xE0, 0xF0].contains(&lead) && self.byte_class[lead as usize] == self.byte_class[lead as usize - 1] {
                continue;
            }
            let mut seqs = vec![vec![lead]];
            for _ in 1..(if lead < 0xE0 { 2 } else if lead < 0xF0 { 3 } else { 4 }) {
                seqs = seqs.iter().flat_map(|s| lasts.iter().map(move |&b| [&s[..], &[b]].concat())).collect();
            }
            others.extend(seqs.iter().filter_map(|s| std::str::from_utf8(s).ok()?.chars().next()));
        }
        ascii.chain(others).find(|&c| !alone(c))
    }

    /// Longest match of `input[pos..]`. Returns (length, pattern).
    pub fn longest_match(&self, input: &[u8], pos: usize) -> Option<(usize, usize)> {
        self.longest_match_from(0, input, pos)
    }

    /// The same from another start state, that of a lexical context
    pub fn longest_match_from(&self, start: usize, input: &[u8], pos: usize) -> Option<(usize, usize)> {
        let mut state = start as u32;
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
        let b = build(&p).unwrap();
        assert!(b.shadowed.is_empty());
        assert_eq!(b.dfa.longest_match(b"let", 0), Some((3, 1)));
        assert_eq!(b.dfa.longest_match(b"letx", 0), Some((4, 0)));
        assert_eq!(b.dfa.longest_match(b"12a", 0), Some((2, 2)));
        assert_eq!(b.dfa.longest_match(b"+", 0), None);
    }

    #[test]
    fn detects_shadowing() {
        let p = pats(&[("[a-z]+", false), ("[a-c]+", false)]);
        let b = build(&p).unwrap();
        assert_eq!(b.shadowed, vec![(1, 0)]);
    }

    #[test]
    fn minimizes() {
        // the minimal DFA for (a|b)*abb has 4 states
        let p = pats(&[("(a|b)*abb", false)]);
        let b = build(&p).unwrap();
        assert_eq!(b.dfa.num_states(), 4);
    }

    /// Whether the DFA of `pattern` matches exactly the UTF-8 encodings of the members of `set`,
    /// checked on the first 2048 code points, every 61st, and around the boundaries of
    /// \p{L}'s ranges and of the UTF-8 encoding lengths
    fn matches_exactly(pattern: &str, set: impl Fn(u32) -> bool) {
        let b = build(&pats(&[(pattern, false)])).unwrap();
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
        let b = build(&pats(&[(r"[\p{XID_Start}_]\p{XID_Continue}*", false)])).unwrap();
        assert_eq!(b.dfa.longest_match("変数_1x+".as_bytes(), 0), Some((9, 0)));
        assert_eq!(b.dfa.longest_match("1x".as_bytes(), 0), None);
        matches_exactly("[^a]", |c| c != 0x61);
        matches_exactly(".", |c| c != 0x0A);
        matches_exactly(r"\W", |c| !char::from_u32(c).unwrap().is_ascii_alphanumeric() && c != 0x5F);
        matches_exactly(r"\p{sc=Hira}", |c| regex::CharSet::property("Script=Hiragana").unwrap().contains(c));
    }

    fn matches(pattern: &str, input: &[u8]) -> Option<usize> {
        build(&pats(&[(pattern, false)])).unwrap().dfa.longest_match(input, 0).map(|m| m.0)
    }

    /// A byte that belongs to no character counts as U+FFFD
    #[test]
    fn invalid_utf8() {
        assert_eq!(matches("[^ ]", b"\xE9 "), Some(1));
        assert_eq!(matches("[^ ]", b"\x80\x80"), Some(1));
        assert_eq!(matches(r"\p{L}", b"\xE9 "), None);
        assert_eq!(matches(r"\u{FFFD}+", b"\xE9\xFF\xEF\xBF\xBD"), Some(5));
        // A Latin-1 comment, one that ends with such a byte, and a truncated character
        assert_eq!(matches(r"\/\/[^\n]*", b"// caf\xE9 au\n"), Some(10));
        assert_eq!(matches(r"\/\/[^\n]*", b"// caf\xE9\n"), Some(7));
        assert_eq!(matches(r"'\\.'", b"'\\\xE9'"), Some(4));
        assert_eq!(matches(r"'\\.'", "'\\é'".as_bytes()), Some(5));
        assert_eq!(matches(".{3}x", b"\xE3\x81yx"), Some(4));
        assert_eq!(matches(".{3}x", "\u{3042}yx".as_bytes()), None);
        assert_eq!(matches(".{3}x", b"\xED\xA0\x80x"), Some(4));
        // At the end of a token, a byte that may start a character is not matched where the
        // character would not be
        assert_eq!(matches("[^é]", b"\xC3x"), None);
        assert_eq!(matches(".{2}", "\u{3042}".as_bytes()), None);
        assert_eq!(matches(".{2}", "\u{3042}\u{3042}x".as_bytes()), Some(6));
        // The decoding costs nothing where any character will do
        assert_eq!(build(&pats(&[("[^x]*", false)])).unwrap().dfa.num_states(), 1);
        assert_eq!(build(&pats(&[("[^x]*", false)])).unwrap().dfa.num_classes, 2);
    }

    #[test]
    fn named_bytes() {
        assert_eq!(matches(r"\xEF\xBB\xBF", "\u{FEFF}".as_bytes()), Some(3));
        assert_eq!(matches(r"[\x80-\xFF]+", "éあ".as_bytes()), Some(5));
        assert_eq!(matches(r"\xE3.x", b"\xE3\x81x"), Some(3));
        assert_eq!(matches(r"\xC3.", "éx".as_bytes()), None);
        let splits = |p| build(&pats(&[(p, false)])).unwrap().splits;
        assert!(splits(r"\xEF\xBB\xBF").is_empty());
        assert!(splits(r"[\x80-\xFF]+").is_empty());
        assert!(splits(r"[\x80-\xBF]").is_empty());
        assert_eq!(splits(r"[\x80-\xFF]"), vec![0]);
        assert_eq!(splits(r"\xC3"), vec![0]);
    }

    /// Against the definition: decode the input (a stray byte is U+FFFD), and match characters.
    /// On valid UTF-8 the longest match must be the same; no match may end inside a character.
    #[test]
    fn matches_whole_characters() {
        // Patterns, and as a reference the same ones with every character that is not ASCII or `é`
        // written as one ASCII letter
        let alphabet: [&[u8]; 9] = [b"a", b"'", "é".as_bytes(), "あ".as_bytes(), "\u{10FFFF}".as_bytes(), b"\xE3\x81", b"\x81", b"\xF4\x8F", b"\xFF"];
        let patterns: [(&str, &str); 7] = [
            ("[^a]", "[^a]"),
            (".{2}", ".{2}"),
            ("'.*'", "'.*'"),
            ("([^a']a)*[^é]", "([^a']a)*[^e]"),
            (".{1,3}a", ".{1,3}a"),
            ("[^é]*é", "[^e]*e"),
            (r"\W+a.|'", r"[^a]+a.|'"),
        ];
        for (p, q) in patterns {
            let (d, r) = (build(&pats(&[(p, false)])).unwrap().dfa, build(&pats(&[(q, false)])).unwrap().dfa);
            for n in 0..alphabet.len().pow(4) {
                let mut input = Vec::new();
                let mut k = n;
                for _ in 0..4 {
                    input.extend_from_slice(alphabet[k % alphabet.len()]);
                    k /= alphabet.len();
                }
                // The characters as ASCII, and where each ends
                let (mut ascii, mut ends) = (Vec::new(), vec![0]);
                for chunk in input.utf8_chunks() {
                    for c in chunk.valid().chars() {
                        ascii.push(if c.is_ascii() { c as u8 } else if c == 'é' { b'e' } else { b'z' });
                        ends.push(ends.last().unwrap() + c.len_utf8());
                    }
                    for _ in chunk.invalid() {
                        ascii.push(b'z');
                        ends.push(ends.last().unwrap() + 1);
                    }
                }
                let got = d.longest_match(&input, 0).map(|m| m.0);
                let want = r.longest_match(&ascii, 0).map(|m| ends[m.0]);
                if std::str::from_utf8(&input).is_ok() {
                    assert_eq!(got, want, "{} on {:X?}", p, input);
                } else if got != want {
                    // Only a stray at the end may be left out
                    let end = got.unwrap_or(0);
                    assert!(ends.contains(&end) && end < want.unwrap(), "{} on {:X?}: {:?}, not {:?}", p, input, got, want);
                }
            }
        }
    }

    #[test]
    fn too_large() {
        assert!(build(&pats(&[("(a|b)*a(a|b){22}", false)])).is_err());
        assert!(regex::parse("((a{1000}){1000}){1000}").unwrap().size() > MAX_PATTERN);
        // The DFA of a long chain takes no quadratic time to minimize
        assert_eq!(build(&pats(&[("(a{1000}){40}", false)])).unwrap().dfa.num_states(), 40_001);
    }

    #[test]
    fn repeat_bounds() {
        let p = pats(&[("a{2,3}", false)]);
        let b = build(&p).unwrap();
        assert_eq!(b.dfa.longest_match(b"a", 0), None);
        assert_eq!(b.dfa.longest_match(b"aaaa", 0), Some((3, 0)));
    }
}
