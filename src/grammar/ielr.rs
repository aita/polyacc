//! IELR(1): split the states of the LALR(1) automaton whose merged lookaheads change what the parser
//! does, so that it does exactly what the canonical LR(1) parser does, precedences included
//! (after Denny and Malloy, "The IELR(1) algorithm for generating minimal LR(1) parser tables for
//! non-LR(1) grammars with conflict resolution", 2010).
//!
//! A state of the canonical automaton is a core (its LR(0) items) with a lookahead set for each
//! kernel item; the LALR automaton merges all the states with the same core. That can change an
//! action only where a state has several *contributions* on a token (a shift, and the reductions
//! with the token in their lookahead sets): a merged state may have contributions that a canonical
//! state does not, and conflict resolution may then prefer them. (A token with no contribution in
//! the canonical state is an error there; the merged state may reduce first, but it never shifts
//! the token.) The steps:
//!
//! 1. **Requirements.** For every state and token with several contributions, which contributions
//!    does a canonical state with this core have? That depends on the lookaheads of its kernel
//!    items: a reduction contributes if the token follows one of some kernel items ([`Part`]). The
//!    question is then carried back along the transitions: in a predecessor, the same reduction
//!    contributes if the token follows one of other kernel items, or always, when the
//!    predecessor's own items put it there. A requirement whose outcome no longer depends on
//!    lookaheads is *settled* and goes no further, which is what happens to nearly all of them.
//! 2. **Splitting.** The automaton is built again from the start states, with the lookaheads that
//!    the requirements ask about. A state reached with new lookaheads joins one with the same core
//!    if every requirement of the core then has the same outcome for both and for their union
//!    ([`Splitter::compatible`]); otherwise it becomes a state of its own.
//!
//! Without requirements to meet, nothing is split and the LALR automaton stays as it is, state
//! numbers included. The lookaheads of the result are computed as for LALR (`lalr::Lookaheads`
//! works on any automaton whose states are LR(0) cores). DESIGN.md §4.1 has the argument that
//! this gives the behaviour of canonical LR(1).

use super::lalr::{nullable, resolve, BitSet, Choice, Item, Lookaheads, State};
use super::{GSym, Grammar};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;

/// What a merged state must keep of each canonical state it stands for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The action chosen: for an LR parser
    Action,
    /// Which of the canonical state's actions precedence leaves: for a GLR parser, which performs
    /// them all. A reduction from another context may join them, since its stack dies before the
    /// token is shifted.
    Survivors,
}

/// When a reduction contributes, in terms of a state's kernel items
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Part {
    Always,
    /// If the token follows one of these kernel items (by index; none: never)
    If(BitSet),
}

/// Contributions on a token in some state: the token, whether it can be shifted, and the reductions
/// in the order in which conflicts are resolved
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Contest {
    token: usize,
    shift: bool,
    reductions: Vec<usize>,
}

/// The outcome of a contest depends on the lookaheads of a state's kernel items like this
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Requirement {
    contest: usize,
    /// For each reduction of the contest
    parts: Vec<Part>,
}

/// What conflict resolution makes of some of a contest's contributions. None: there are none.
type Outcome = Option<(Option<Choice>, Vec<usize>, bool)>;

/// Lookaheads that a state's closure gives to the productions of a nonterminal: tokens, and kernel
/// items whose lookaheads they get too
struct Given {
    tokens: BitSet,
    from: BitSet,
}

/// Where a kernel item of a successor has its lookaheads from
enum Origin {
    Kernel(usize),
    /// The production is of this nonterminal, predicted in the state
    Closure(usize),
}

struct Splitter<'a> {
    g: &'a Grammar,
    keep: Keep,
    states: &'a [State],
    /// LALR lookaheads of each state's kernel items: more than any canonical state has
    kernel_la: Vec<Vec<BitSet>>,
    /// The index of each kernel item in its state
    kernel_at: Vec<HashMap<Item, usize>>,
    nullable: Vec<bool>,
    first: Vec<BitSet>,
    preds: Vec<Vec<usize>>,
    closures: Vec<Option<Rc<HashMap<usize, Given>>>>,
    /// What `when` says of the predicted items of a state, by nonterminal and token
    predicted: HashMap<(usize, usize, usize), Rc<Part>>,
    contests: Vec<Contest>,
    contest_ids: HashMap<Contest, usize>,
    outcomes: HashMap<(usize, BitSet), Rc<Outcome>>,
    /// The requirements of each state
    required: Vec<Vec<Requirement>>,
}

/// The automaton with the states split as needed, numbered as `lalr::lr0` numbers them; None if no
/// state needs it.
pub fn split(g: &Grammar, states: &[State], la: &Lookaheads, keep: Keep) -> Option<Vec<State>> {
    let contested = contested(g, states, la);
    if contested.is_empty() {
        return None;
    }
    let mut preds = vec![vec![]; states.len()];
    for (s, st) in states.iter().enumerate() {
        for &to in st.trans.values() {
            preds[to].push(s);
        }
    }
    let nullable = nullable(g);
    let mut sp = Splitter {
        g,
        keep,
        states,
        kernel_la: la.kernels(g, states),
        kernel_at: states.iter().map(|s| s.kernel.iter().enumerate().map(|(i, &k)| (k, i)).collect()).collect(),
        first: first(g, &nullable),
        nullable,
        preds,
        closures: states.iter().map(|_| None).collect(),
        predicted: HashMap::new(),
        contests: vec![],
        contest_ids: HashMap::new(),
        outcomes: HashMap::new(),
        required: vec![vec![]; states.len()],
    };
    sp.require(contested);
    if sp.required.iter().all(|r| r.is_empty()) {
        return None;
    }
    let needed = sp.needed();
    sp.build(&needed)
}

/// The states and tokens with several contributions
fn contested(g: &Grammar, states: &[State], la: &Lookaheads) -> Vec<(usize, Contest)> {
    let mut out = Vec::new();
    for (s, st) in states.iter().enumerate() {
        let mut on: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for p in la.reductions(g, st) {
            for t in la.of(s, p).iter() {
                on.entry(t).or_default().push(p);
            }
        }
        for (token, reductions) in on {
            let shift = st.trans.contains_key(&GSym::T(token));
            if shift || reductions.len() > 1 {
                out.push((s, Contest { token, shift, reductions }));
            }
        }
    }
    out
}

/// FIRST set of every nonterminal
fn first(g: &Grammar, nullable: &[bool]) -> Vec<BitSet> {
    let mut first = vec![BitSet::new(g.terminals.len()); g.nonterms.len()];
    loop {
        let mut changed = false;
        for p in g.live_prods().map(|p| &g.prods[p]) {
            for &x in &p.rhs {
                changed |= match x {
                    GSym::T(t) => first[p.lhs].insert(t),
                    GSym::N(n) => {
                        let add = first[n].clone();
                        first[p.lhs].union_with(&add)
                    }
                };
                if !matches!(x, GSym::N(n) if nullable[n]) {
                    break;
                }
            }
        }
        if !changed {
            return first;
        }
    }
}

impl Splitter<'_> {
    // ---------------- Lookaheads within a state ----------------

    /// What state s's closure gives to the productions of each nonterminal it predicts.
    fn closure(&mut self, s: usize) -> Rc<HashMap<usize, Given>> {
        if let Some(c) = &self.closures[s] {
            return c.clone();
        }
        let (g, st) = (self.g, &self.states[s]);
        let (tokens, items) = (g.terminals.len(), st.kernel.len());
        let mut given: HashMap<usize, Given> = HashMap::new();
        // Nonterminals whose productions end with others: what the one is given, the others are
        let mut passes: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, &(p, d)) in st.items.iter().enumerate() {
            let rhs = &g.prods[p].rhs;
            let Some(&GSym::N(n)) = rhs.get(d) else { continue };
            let to = given.entry(n).or_insert_with(|| Given { tokens: BitSet::new(tokens), from: BitSet::new(items) });
            let mut rest = rhs[d + 1..].iter();
            let ends = loop {
                match rest.next() {
                    None => break true,
                    Some(&GSym::T(t)) => {
                        to.tokens.insert(t);
                        break false;
                    }
                    Some(&GSym::N(m)) => {
                        to.tokens.union_with(&self.first[m]);
                        if !self.nullable[m] {
                            break false;
                        }
                    }
                }
            };
            if ends {
                // (`items` starts with the kernel)
                if i < items {
                    to.from.insert(i);
                } else {
                    passes.entry(g.prods[p].lhs).or_default().push(n);
                }
            }
        }
        let mut todo: Vec<usize> = passes.keys().copied().collect();
        while let Some(a) = todo.pop() {
            let Some(to) = passes.get(&a) else { continue };
            let (t, f) = (given[&a].tokens.clone(), given[&a].from.clone());
            for &b in to {
                let x = given.get_mut(&b).unwrap();
                if x.tokens.union_with(&t) | x.from.union_with(&f) {
                    todo.push(b);
                }
            }
        }
        let c = Rc::new(given);
        self.closures[s] = Some(c.clone());
        c
    }

    /// Where item (p, d) of a successor of state s (d > 0), or of s itself with d - 1, comes from
    fn origin(&self, s: usize, (p, d): Item) -> Origin {
        match self.kernel_at[s].get(&(p, d)) {
            Some(&i) => Origin::Kernel(i),
            None => Origin::Closure(self.g.prods[p].lhs),
        }
    }

    /// When `token` follows item (p, d) of state s, which is in its kernel or predicted
    fn when(&mut self, s: usize, item: Item, token: usize) -> Rc<Part> {
        // No canonical state has a lookahead that the LALR state does not have
        let n = match self.origin(s, item) {
            Origin::Kernel(i) => {
                let mut from = BitSet::new(self.states[s].kernel.len());
                if self.kernel_la[s][i].contains(token) {
                    from.insert(i);
                }
                return Rc::new(Part::If(from));
            }
            Origin::Closure(n) => n,
        };
        if let Some(part) = self.predicted.get(&(s, n, token)) {
            return part.clone();
        }
        let c = self.closure(s);
        let part = Rc::new(if c[&n].tokens.contains(token) {
            Part::Always
        } else {
            let mut from = c[&n].from.clone();
            for (i, la) in self.kernel_la[s].iter().enumerate() {
                if !la.contains(token) {
                    from.remove(i);
                }
            }
            Part::If(from)
        });
        self.predicted.insert((s, n, token), part.clone());
        part
    }

    // ---------------- Requirements ----------------

    fn outcome(&mut self, contest: usize, present: &BitSet) -> Rc<Outcome> {
        let key = (contest, present.clone());
        if let Some(o) = self.outcomes.get(&key) {
            return o.clone();
        }
        let c = &self.contests[contest];
        let reductions: Vec<usize> = present.iter().map(|i| c.reductions[i]).collect();
        let o = if reductions.is_empty() && !c.shift {
            None
        } else {
            let r = resolve(self.g, c.token, c.shift, &reductions);
            let mut all = r.extra;
            all.extend(r.action.and_then(|a| if let Choice::Reduce(p) = a { Some(p) } else { None }));
            all.sort_unstable();
            Some((r.action, all, r.action == Some(Choice::Shift)))
        };
        let o = Rc::new(o);
        self.outcomes.insert(key, o.clone());
        o
    }

    /// Whether a state with the contributions `all` does what one with the contributions `some`
    /// (a subset) must do.
    fn keeps(&mut self, contest: usize, some: &BitSet, all: &BitSet) -> bool {
        if some == all {
            return true;
        }
        let (a, b) = (self.outcome(contest, some), self.outcome(contest, all));
        let (Some(a), Some(b)) = (&*a, &*b) else { return true };
        match self.keep {
            Keep::Action => a.0 == b.0,
            Keep::Survivors => {
                let c = &self.contests[contest];
                a.2 == b.2 && some.iter().map(|i| c.reductions[i]).all(|p| a.1.contains(&p) == b.1.contains(&p))
            }
        }
    }

    /// Whether the outcome is as required whatever the lookaheads are
    fn settled(&mut self, r: &Requirement) -> bool {
        // More undecided reductions than this on one token: assume that it is not
        const MAX: usize = 8;
        let n = r.parts.len();
        let mut always = BitSet::new(n);
        let mut open = Vec::new();
        for (i, p) in r.parts.iter().enumerate() {
            match p {
                Part::Always => {
                    always.insert(i);
                }
                Part::If(from) if from.is_empty() => {}
                Part::If(_) => open.push(i),
            }
        }
        if open.len() > MAX {
            return false;
        }
        let with = |bits: usize| {
            let mut x = always.clone();
            for (k, &i) in open.iter().enumerate() {
                if bits >> k & 1 == 1 {
                    x.insert(i);
                }
            }
            x
        };
        let all = with((1 << open.len()) - 1);
        (0..1 << open.len()).all(|bits| self.keeps(r.contest, &with(bits), &all))
    }

    /// Find the requirements of every state, from those of the states where the contests are.
    fn require(&mut self, contested: Vec<(usize, Contest)>) {
        let mut seen: HashSet<(usize, Requirement)> = HashSet::new();
        let mut todo: VecDeque<(usize, usize)> = VecDeque::new();
        let mut add = |sp: &mut Self, todo: &mut VecDeque<(usize, usize)>, s: usize, r: Requirement| {
            if !sp.settled(&r) && seen.insert((s, r.clone())) {
                todo.push_back((s, sp.required[s].len()));
                sp.required[s].push(r);
            }
        };
        for (s, c) in contested {
            let parts = c.reductions.iter().map(|&p| (*self.when(s, (p, self.g.prods[p].rhs.len()), c.token)).clone()).collect();
            let contest = *self.contest_ids.entry(c.clone()).or_insert_with(|| {
                self.contests.push(c);
                self.contests.len() - 1
            });
            add(self, &mut todo, s, Requirement { contest, parts });
        }
        while let Some((s, k)) = todo.pop_front() {
            for q in self.preds[s].clone() {
                let r = self.required[s][k].clone();
                let token = self.contests[r.contest].token;
                let parts = r.parts.iter().map(|p| self.before(s, q, p, token)).collect();
                add(self, &mut todo, q, Requirement { contest: r.contest, parts });
            }
        }
    }

    /// `part` of state s, in terms of the kernel items of its predecessor q
    fn before(&mut self, s: usize, q: usize, part: &Part, token: usize) -> Part {
        let Part::If(items) = part else { return Part::Always };
        let mut from = BitSet::new(self.states[q].kernel.len());
        let mut last = None;
        for i in items.iter() {
            let (p, d) = self.states[s].kernel[i];
            let part = self.when(q, (p, d - 1), token);
            if last.as_ref().is_some_and(|l| Rc::ptr_eq(l, &part)) {
                continue;
            }
            match &*part {
                Part::Always => return Part::Always,
                Part::If(f) => {
                    from.union_with(f);
                }
            }
            last = Some(part);
        }
        Part::If(from)
    }

    /// The lookaheads of each kernel item that the requirements ask about: those they name, and
    /// those from which a successor gets one.
    fn needed(&mut self) -> Vec<Vec<BitSet>> {
        let empty = BitSet::new(self.g.terminals.len());
        let mut needed: Vec<Vec<BitSet>> = self.states.iter().map(|st| vec![empty.clone(); st.kernel.len()]).collect();
        let mut todo: Vec<(usize, usize, usize)> = Vec::new();
        for (s, rs) in self.required.iter().enumerate() {
            for r in rs {
                for p in &r.parts {
                    if let Part::If(items) = p {
                        todo.extend(items.iter().map(|i| (s, i, self.contests[r.contest].token)));
                    }
                }
            }
        }
        while let Some((s, i, token)) = todo.pop() {
            if !needed[s][i].insert(token) {
                continue;
            }
            let (p, d) = self.states[s].kernel[i];
            for q in self.preds[s].clone() {
                if let Part::If(from) = &*self.when(q, (p, d - 1), token) {
                    todo.extend(from.iter().map(|j| (q, j, token)));
                }
            }
        }
        needed
    }

    // ---------------- Splitting ----------------

    /// The contributions to a requirement of a state with these lookaheads
    fn present(&self, r: &Requirement, la: &[BitSet]) -> BitSet {
        let token = self.contests[r.contest].token;
        let mut x = BitSet::new(r.parts.len());
        for (i, p) in r.parts.iter().enumerate() {
            if match p {
                Part::Always => true,
                Part::If(from) => from.iter().any(|k| la[k].contains(token)),
            } {
                x.insert(i);
            }
        }
        x
    }

    /// Whether states with core `s` and these lookaheads can be one state.
    fn compatible(&mut self, s: usize, a: &[BitSet], b: &[BitSet]) -> bool {
        let required = std::mem::take(&mut self.required[s]);
        let ok = required.iter().all(|r| {
            let (x, y) = (self.present(r, a), self.present(r, b));
            let mut all = x.clone();
            all.union_with(&y);
            self.keeps(r.contest, &x, &all) && self.keeps(r.contest, &y, &all)
        });
        self.required[s] = required;
        ok
    }

    /// Build the automaton. Lookaheads that arrive later at a state are passed on to its successors,
    /// and may move its transitions to other states.
    fn build(&mut self, needed: &[Vec<BitSet>]) -> Option<Vec<State>> {
        struct Node {
            core: usize,
            /// Those `needed`, of each kernel item
            la: Vec<BitSet>,
            trans: BTreeMap<GSym, usize>,
            queued: bool,
        }
        let empty = BitSet::new(self.g.terminals.len());
        let mut nodes: Vec<Node> = Vec::new();
        let mut of_core: Vec<Vec<usize>> = vec![vec![]; self.states.len()];
        let mut queue = VecDeque::new();
        let starts = self.g.starts.len();
        for (s, of) in of_core.iter_mut().enumerate().take(starts) {
            of.push(s);
            nodes.push(Node { core: s, la: vec![empty.clone(); self.states[s].kernel.len()], trans: BTreeMap::new(), queued: true });
            queue.push_back(s);
        }
        while let Some(n) = queue.pop_front() {
            nodes[n].queued = false;
            let s = nodes[n].core;
            let states = self.states;
            for (&x, &to) in &states[s].trans {
                let mut la = needed[to].clone();
                for (set, &(p, d)) in la.iter_mut().zip(&states[to].kernel) {
                    if set.is_empty() {
                        continue;
                    }
                    let mut get = empty.clone();
                    match self.origin(s, (p, d - 1)) {
                        Origin::Kernel(i) => {
                            get.union_with(&nodes[n].la[i]);
                        }
                        Origin::Closure(a) => {
                            let c = self.closure(s);
                            get.union_with(&c[&a].tokens);
                            for i in c[&a].from.iter() {
                                get.union_with(&nodes[n].la[i]);
                            }
                        }
                    }
                    set.intersect_with(&get);
                }
                // The state it goes to now, if that is still right, else the oldest that fits
                let now = nodes[n].trans.get(&x).copied();
                let fits = now.into_iter().chain(of_core[to].iter().copied()).find(|&m| self.compatible(to, &nodes[m].la, &la));
                let m = match fits {
                    Some(m) => {
                        let mut grew = false;
                        for (a, b) in nodes[m].la.iter_mut().zip(&la) {
                            grew |= a.union_with(b);
                        }
                        if grew && !nodes[m].queued {
                            nodes[m].queued = true;
                            queue.push_back(m);
                        }
                        m
                    }
                    None => {
                        let m = nodes.len();
                        of_core[to].push(m);
                        nodes.push(Node { core: to, la, trans: BTreeMap::new(), queued: true });
                        queue.push_back(m);
                        m
                    }
                };
                nodes[n].trans.insert(x, m);
            }
        }
        // Number the states that are still reached as `lr0` does: in breadth-first order
        let mut number: Vec<Option<usize>> = vec![None; nodes.len()];
        let mut order: Vec<usize> = (0..starts).collect();
        for &n in &order {
            number[n] = Some(n);
        }
        let mut i = 0;
        while i < order.len() {
            for &m in nodes[order[i]].trans.values() {
                if number[m].is_none() {
                    number[m] = Some(order.len());
                    order.push(m);
                }
            }
            i += 1;
        }
        if order.len() == self.states.len() {
            return None;
        }
        Some(
            order
                .iter()
                .map(|&n| {
                    let core = &self.states[nodes[n].core];
                    State { kernel: core.kernel.clone(), items: core.items.clone(), trans: nodes[n].trans.iter().map(|(&x, &m)| (x, number[m].unwrap())).collect() }
                })
                .collect(),
        )
    }
}
