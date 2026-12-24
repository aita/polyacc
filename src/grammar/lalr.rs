//! Construction of the parse tables: the LR(0) automaton, its LALR(1) lookaheads (DeRemer–Pennello),
//! the split of the states that LALR merges wrongly (`ielr`), and conflict resolution.

use super::classify::Step;
use super::{GSym, Grammar, Prec, ProdAction, Winner, T_EOF, T_ERROR};
use crate::diag::Diagnostic;
use crate::grammar::ielr::Keep;
use crate::span::Span;
use std::collections::{BTreeMap, HashMap, VecDeque};

// ---------------- Bit sets ----------------

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct BitSet(Vec<u64>);

impl BitSet {
    pub fn new(n: usize) -> Self {
        BitSet(vec![0; n.div_ceil(64)])
    }
    /// Whether it is new
    pub fn insert(&mut self, i: usize) -> bool {
        let old = self.0[i / 64];
        self.0[i / 64] |= 1 << (i % 64);
        old != self.0[i / 64]
    }
    pub fn remove(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }
    pub fn contains(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
    /// Whether anything is new
    pub fn union_with(&mut self, o: &BitSet) -> bool {
        let mut new = 0;
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            new |= *b & !*a;
            *a |= *b;
        }
        new != 0
    }
    pub fn intersect_with(&mut self, o: &BitSet) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a &= *b;
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&w| w == 0)
    }
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(k, &w)| {
            let mut w = w;
            std::iter::from_fn(move || {
                let i = w.trailing_zeros() as usize;
                w &= w.wrapping_sub(1);
                (i < 64).then_some(k * 64 + i)
            })
        })
    }
}

// ---------------- Table ----------------

/// LR(0) item (production, dot position)
pub type Item = (usize, usize);

#[derive(Clone, Debug, Default)]
pub struct State {
    pub kernel: Vec<Item>,
    pub items: Vec<Item>,
    pub trans: BTreeMap<GSym, usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Shift(usize),
    Reduce(usize),
    Accept,
}

#[derive(Clone, Debug)]
pub enum ConflictKind {
    ShiftReduce { prod: usize },
    ReduceReduce { chosen: usize, other: usize },
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub state: usize,
    pub terminal: usize,
    pub kind: ConflictKind,
}

#[derive(Debug)]
pub struct Tables {
    pub states: Vec<State>,
    /// `action[state][terminal]`
    pub action: Vec<BTreeMap<usize, Action>>,
    /// `goto[state][nonterminal]`
    pub goto: Vec<BTreeMap<usize, usize>>,
    /// Start state for each start symbol (same order as `Grammar::starts`)
    pub start_states: Vec<usize>,
    /// The first of the states that only reduce (by a production that is not `idle`), which come
    /// last: whatever the next token is, the parser reduces by the one production of the state's
    /// row there, and so it does before it reads the token (docs/DESIGN.md §6.7)
    pub reducing: usize,
    pub conflicts: Vec<Conflict>,
    /// Actions that lost an unresolved conflict, by (state, terminal), in the order found.
    /// A GLR parser performs them as well as the one in `action`.
    pub extra: BTreeMap<(usize, usize), Vec<Action>>,
    /// What to do first with a token that has guarded occurrences, by state and token
    pub steps: Vec<BTreeMap<usize, super::classify::Step>>,
}

impl Tables {
    /// Number the states anew: `order` has the old numbers. (Not for `steps`.)
    fn reorder(&mut self, order: &[usize]) {
        let mut new = vec![0; order.len()];
        for (s, &old) in order.iter().enumerate() {
            new[old] = s;
        }
        fn moved<T: Default>(xs: &mut [T], order: &[usize]) -> Vec<T> {
            order.iter().map(|&s| std::mem::take(&mut xs[s])).collect()
        }
        self.states = moved(&mut self.states, order);
        self.action = moved(&mut self.action, order);
        self.goto = moved(&mut self.goto, order);
        for a in self.action.iter_mut().flat_map(|row| row.values_mut()) {
            if let Action::Shift(to) = a {
                *to = new[*to];
            }
        }
        for to in self.states.iter_mut().flat_map(|st| st.trans.values_mut()).chain(self.goto.iter_mut().flat_map(|row| row.values_mut())) {
            *to = new[*to];
        }
        for c in &mut self.conflicts {
            c.state = new[c.state];
        }
        self.conflicts.sort_by_key(|c| c.state);
        self.extra = std::mem::take(&mut self.extra).into_iter().map(|((s, t), a)| ((new[s], t), a)).collect();
    }

    /// For each state, the first state with the same items: itself, unless `ielr` split a state
    /// that LALR(1) tables would have only once.
    pub fn originals(&self) -> Vec<usize> {
        let mut first: HashMap<&[Item], usize> = HashMap::new();
        self.states.iter().enumerate().map(|(s, st)| *first.entry(&st.kernel).or_insert(s)).collect()
    }
}

/// The tables of an LR parser: they do what canonical LR(1) tables do, after the conflicts are
/// resolved.
pub fn build(g: &Grammar) -> Tables {
    build_as(g, Some(Keep::Action))
}

/// The tables with the states split to `keep` what the canonical LR(1) states do; without it, the
/// LALR(1) tables.
pub fn build_as(g: &Grammar, keep: Option<Keep>) -> Tables {
    let mut states = lr0(g);
    let mut la = Lookaheads::new(g, &states);
    if let Some(split) = keep.and_then(|k| super::ielr::split(g, &states, &la, k)) {
        states = split;
        la = Lookaheads::new(g, &states);
    }
    resolved(g, states, &la)
}

/// An action to choose from: the shift of the token, or a reduction by a production
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Shift,
    Reduce(usize),
}

/// What conflict resolution makes of the actions possible in a state on a token
#[derive(Debug, Default)]
pub struct Resolution {
    /// None if `nonassoc` makes the token an error
    pub action: Option<Choice>,
    /// The reductions that lost without a precedence to decide it
    pub extra: Vec<usize>,
    /// The conflicts, each with the reduction that caused it
    pub conflicts: Vec<(usize, ConflictKind)>,
}

/// Choose between the shift of token t, if there is one, and the reductions by `prods`, taken in
/// this order (that of the state's items).
pub fn resolve(g: &Grammar, t: usize, shift: bool, prods: &[usize]) -> Resolution {
    let mut r = Resolution { action: shift.then_some(Choice::Shift), ..Default::default() };
    for &p in prods {
        match r.action {
            None => r.action = Some(Choice::Reduce(p)),
            Some(Choice::Shift) => match Prec::winner(g.prods[p].prec, g.terminals[t].prec) {
                Some(Winner::Reduce) => r.action = Some(Choice::Reduce(p)),
                Some(Winner::Shift) => {}
                Some(Winner::Neither) => {
                    r.action = None;
                    break;
                }
                None => {
                    r.conflicts.push((p, ConflictKind::ShiftReduce { prod: p }));
                    r.extra.push(p);
                }
            },
            Some(Choice::Reduce(q)) => {
                let (chosen, other) = (p.min(q), p.max(q));
                r.action = Some(Choice::Reduce(chosen));
                r.extra.push(other);
                r.conflicts.push((p, ConflictKind::ReduceReduce { chosen, other }));
            }
        }
    }
    r
}

/// The tables of an automaton
fn resolved(g: &Grammar, states: Vec<State>, la: &Lookaheads) -> Tables {
    let mut action: Vec<BTreeMap<usize, Action>> = vec![BTreeMap::new(); states.len()];
    let mut goto: Vec<BTreeMap<usize, usize>> = vec![BTreeMap::new(); states.len()];
    let mut conflicts = Vec::new();
    let mut extra: BTreeMap<(usize, usize), Vec<Action>> = BTreeMap::new();
    // States where `nonassoc` makes a token an error
    let mut refuses = vec![false; states.len()];

    for (s, st) in states.iter().enumerate() {
        // Reductions possible on each token, in the order of the items
        let reductions = la.reductions(g, st);
        let mut on: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &p in &reductions {
            for t in la.of(s, p).iter() {
                on.entry(t).or_default().push(p);
            }
        }
        for (sym, &to) in &st.trans {
            match *sym {
                GSym::T(t) => {
                    let accept = t == T_EOF && st.kernel.iter().any(|&(p, d)| g.prods[p].action == ProdAction::Accept && d == 1);
                    action[s].insert(t, if accept { Action::Accept } else { Action::Shift(to) });
                }
                GSym::N(n) => {
                    goto[s].insert(n, to);
                }
            }
        }
        let mut found: Vec<(usize, usize, ConflictKind)> = Vec::new();
        for (t, prods) in on {
            let r = resolve(g, t, action[s].contains_key(&t), &prods);
            match r.action {
                None => {
                    action[s].remove(&t);
                    refuses[s] = true;
                }
                Some(Choice::Shift) => {}
                Some(Choice::Reduce(p)) => {
                    action[s].insert(t, Action::Reduce(p));
                }
            }
            if !r.extra.is_empty() {
                extra.insert((s, t), r.extra.into_iter().map(Action::Reduce).collect());
            }
            found.extend(r.conflicts.into_iter().map(|(p, kind)| (p, t, kind)));
        }
        // In the order of the items, then of the tokens
        found.sort_by_key(|&(p, t, _)| (reductions.iter().position(|&q| q == p), t));
        conflicts.extend(found.into_iter().map(|(_, terminal, kind)| Conflict { state: s, terminal, kind }));
    }
    let mut t = Tables { states, action, goto, start_states: (0..g.starts.len()).collect(), reducing: 0, conflicts, extra, steps: vec![] };
    let only = |s: usize| {
        let mut row = t.action[s].values();
        let first = row.next();
        // The parser would find after the reduction that a token does not fit, but not that
        // `nonassoc` refuses it: there may be an action for it by then. An idle production, such as
        // the empty start of a list, is not worth it: nobody sees when it is reduced, and an error
        // found before it can say better what is expected, and after what.
        let worth = matches!(first, Some(&Action::Reduce(p)) if !g.prods[p].idle);
        worth && !refuses[s] && row.all(|a| Some(a) == first)
    };
    // A parser starts by asking for a token
    let (last, order): (Vec<usize>, Vec<usize>) = (0..t.states.len()).partition(|&s| s >= g.starts.len() && only(s));
    t.reducing = order.len();
    t.reorder(&[order, last].concat());
    t.steps = super::classify::steps(g, &t.action);
    t
}

/// LR(0) automaton. State i (< number of start symbols) is the start state of the i-th start symbol.
fn lr0(g: &Grammar) -> Vec<State> {
    let mut states: Vec<State> = Vec::new();
    let mut index: HashMap<Vec<Item>, usize> = HashMap::new();
    let mut queue = VecDeque::new();
    for &(_, start_nt) in &g.starts {
        let k = vec![(g.prods_of[start_nt][0], 0)];
        index.insert(k.clone(), states.len());
        queue.push_back(states.len());
        states.push(State { kernel: k, items: vec![], trans: BTreeMap::new() });
    }
    while let Some(s) = queue.pop_front() {
        let items = closure(g, &states[s].kernel);
        let mut next: BTreeMap<GSym, Vec<Item>> = BTreeMap::new();
        for &(p, d) in &items {
            if let Some(&x) = g.prods[p].rhs.get(d) {
                next.entry(x).or_default().push((p, d + 1));
            }
        }
        let mut trans = BTreeMap::new();
        for (x, mut k) in next {
            k.sort();
            k.dedup();
            let id = match index.get(&k) {
                Some(&id) => id,
                None => {
                    let id = states.len();
                    index.insert(k.clone(), id);
                    states.push(State { kernel: k, items: vec![], trans: BTreeMap::new() });
                    queue.push_back(id);
                    id
                }
            };
            trans.insert(x, id);
        }
        states[s].items = items;
        states[s].trans = trans;
    }
    states
}

fn closure(g: &Grammar, kernel: &[Item]) -> Vec<Item> {
    let mut items: Vec<Item> = kernel.to_vec();
    let mut added = vec![false; g.nonterms.len()];
    let mut i = 0;
    while i < items.len() {
        let (p, d) = items[i];
        if let Some(GSym::N(n)) = g.prods[p].rhs.get(d) {
            if !added[*n] {
                added[*n] = true;
                for &q in &g.prods_of[*n] {
                    items.push((q, 0));
                }
            }
        }
        i += 1;
    }
    items
}

pub fn nullable(g: &Grammar) -> Vec<bool> {
    let mut nul = vec![false; g.nonterms.len()];
    loop {
        let mut changed = false;
        for p in g.live_prods().map(|p| &g.prods[p]) {
            if !nul[p.lhs] && p.rhs.iter().all(|s| matches!(s, GSym::N(n) if nul[*n])) {
                nul[p.lhs] = true;
                changed = true;
            }
        }
        if !changed {
            return nul;
        }
    }
}

/// LALR(1) lookaheads of an automaton whose states are LR(0) cores (DeRemer–Pennello): for each
/// state, the union of those of the canonical LR(1) states that it stands for
pub struct Lookaheads {
    /// Nonterminal transitions (state, nonterminal), and what can follow the nonterminal there
    xs: Vec<(usize, usize)>,
    follow: Vec<BitSet>,
    /// (state, completed production) -> lookahead set
    la: HashMap<(usize, usize), BitSet>,
}

impl Lookaheads {
    fn new(g: &Grammar, states: &[State]) -> Lookaheads {
        let nt = g.terminals.len();
        let nul = nullable(g);
        // Number the nonterminal transitions (p, A)
        let mut xs: Vec<(usize, usize)> = Vec::new();
        let mut xid: HashMap<(usize, usize), usize> = HashMap::new();
        for (s, st) in states.iter().enumerate() {
            for sym in st.trans.keys() {
                if let GSym::N(a) = sym {
                    xid.insert((s, *a), xs.len());
                    xs.push((s, *a));
                }
            }
        }
        // DR and reads
        let mut dr = vec![BitSet::new(nt); xs.len()];
        let mut reads = vec![vec![]; xs.len()];
        for (i, &(p, a)) in xs.iter().enumerate() {
            let r = states[p].trans[&GSym::N(a)];
            for sym in states[r].trans.keys() {
                match sym {
                    GSym::T(t) => {
                        dr[i].insert(*t);
                    }
                    GSym::N(c) if nul[*c] => reads[i].push(xid[&(r, *c)]),
                    _ => {}
                }
            }
        }
        let read = digraph(&reads, dr);
        // includes and lookback
        let mut includes = vec![vec![]; xs.len()];
        let mut lookback: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (i, &(p, b)) in xs.iter().enumerate() {
            for &prod in &g.prods_of[b] {
                let rhs = &g.prods[prod].rhs;
                let mut s = p;
                for (k, sym) in rhs.iter().enumerate() {
                    if let GSym::N(a) = sym {
                        if rhs[k + 1..].iter().all(|x| matches!(x, GSym::N(n) if nul[*n])) {
                            includes[xid[&(s, *a)]].push(i);
                        }
                    }
                    s = states[s].trans[sym];
                }
                lookback.entry((s, prod)).or_default().push(i);
            }
        }
        let follow = digraph(&includes, read);
        let mut la = HashMap::new();
        for (key, from) in lookback {
            let mut set = BitSet::new(nt);
            for x in from {
                set.union_with(&follow[x]);
            }
            la.insert(key, set);
        }
        Lookaheads { xs, follow, la }
    }

    /// The reductions of a state, in the order of its items
    pub fn reductions(&self, g: &Grammar, st: &State) -> Vec<usize> {
        st.items.iter().filter(|&&(p, d)| d == g.prods[p].rhs.len() && g.prods[p].action != ProdAction::Accept).map(|&(p, _)| p).collect()
    }

    /// The lookaheads of a reduction of state s
    pub fn of(&self, s: usize, p: usize) -> &BitSet {
        &self.la[&(s, p)]
    }

    /// The lookaheads of the kernel items of every state
    pub fn kernels(&self, g: &Grammar, states: &[State]) -> Vec<Vec<BitSet>> {
        let mut out: Vec<Vec<BitSet>> = states.iter().map(|st| vec![BitSet::new(g.terminals.len()); st.kernel.len()]).collect();
        for (&(from, b), follow) in self.xs.iter().zip(&self.follow) {
            for &p in &g.prods_of[b] {
                let mut s = from;
                for (d, sym) in g.prods[p].rhs.iter().enumerate() {
                    s = states[s].trans[sym];
                    let i = states[s].kernel.iter().position(|&k| k == (p, d + 1)).unwrap();
                    out[s][i].union_with(follow);
                }
            }
        }
        out
    }
}

/// DeRemer–Pennello digraph algorithm: F(x) = init(x) ∪ ⋃{F(y) | x R y}
/// F is equal within each strongly connected component. Uses an explicit stack instead of recursion.
fn digraph(edges: &[Vec<usize>], init: Vec<BitSet>) -> Vec<BitSet> {
    let n = edges.len();
    let mut f = init;
    let mut depth = vec![0usize; n];
    let mut stack: Vec<usize> = Vec::new();
    for root in 0..n {
        if depth[root] != 0 {
            continue;
        }
        // (node, next edge to visit, depth when pushed)
        let mut work: Vec<(usize, usize, usize)> = Vec::new();
        stack.push(root);
        depth[root] = stack.len();
        work.push((root, 0, stack.len()));
        while let Some(top) = work.len().checked_sub(1) {
            let (x, ei, d) = work[top];
            if ei < edges[x].len() {
                work[top].1 += 1;
                let y = edges[x][ei];
                if depth[y] == 0 {
                    stack.push(y);
                    depth[y] = stack.len();
                    work.push((y, 0, stack.len()));
                } else {
                    depth[x] = depth[x].min(depth[y]);
                    let fy = f[y].clone();
                    f[x].union_with(&fy);
                }
                continue;
            }
            work.pop();
            if depth[x] == d {
                loop {
                    let t = stack.pop().unwrap();
                    depth[t] = usize::MAX;
                    if t == x {
                        break;
                    }
                    f[t] = f[x].clone();
                }
            }
            if let Some(&(parent, _, _)) = work.last() {
                depth[parent] = depth[parent].min(depth[x]);
                let fx = f[x].clone();
                f[parent].union_with(&fx);
            }
        }
    }
    f
}

// ---------------- Reporting ----------------

/// Shortest symbol sequence reaching a state (BFS from the start state).
pub fn path_to(g: &Grammar, t: &Tables, target: usize) -> Vec<String> {
    let mut prev: Vec<Option<(usize, GSym)>> = vec![None; t.states.len()];
    let mut seen = vec![false; t.states.len()];
    let mut q = VecDeque::new();
    for &s in &t.start_states {
        seen[s] = true;
        q.push_back(s);
    }
    while let Some(s) = q.pop_front() {
        if s == target {
            break;
        }
        for (&sym, &to) in &t.states[s].trans {
            if !seen[to] {
                seen[to] = true;
                prev[to] = Some((s, sym));
                q.push_back(to);
            }
        }
    }
    let mut out = Vec::new();
    let mut cur = target;
    while let Some((p, sym)) = prev[cur] {
        out.push(g.sym_name(sym).to_string());
        cur = p;
    }
    out.reverse();
    out
}

/// Location of a production. For a production created by expansion, points to the user alternative that uses the symbol.
fn prod_span(g: &Grammar, p: usize, fallback: Span) -> Span {
    let mut lhs = g.prods[p].lhs;
    let mut sp = g.prods[p].span;
    let mut guard = 0;
    while sp == Span::default() && guard < g.prods.len() {
        guard += 1;
        match g.prods.iter().find(|q| q.lhs != lhs && q.rhs.contains(&GSym::N(lhs))) {
            Some(q) => {
                sp = q.span;
                lhs = q.lhs;
            }
            None => break,
        }
    }
    if sp == Span::default() {
        fallback
    } else {
        sp
    }
}

/// Turn conflicts into diagnostics. Conflicts involving the same productions in the same state, or in
/// states with the same items (`Tables::originals`), are one conflict and get one diagnostic, whose
/// example leads to the first of the states. With `glr` the conflicts are kept in the table (a GLR
/// parser tries every action), so all of them are warnings; otherwise shift/reduce conflicts are
/// resolved as shift (a warning) and reduce/reduce conflicts are errors.
pub fn conflict_diagnostics(g: &Grammar, t: &Tables, fallback: Span, glr: bool, examples: bool) -> Vec<Diagnostic> {
    // (original state, shift/reduce?, production, other production) -> the first state, terminals
    type Key = (usize, bool, usize, usize);
    let originals = t.originals();
    let mut groups: Vec<(Key, usize, Vec<usize>)> = Vec::new();
    for c in &t.conflicts {
        let original = originals[c.state];
        let key = match c.kind {
            ConflictKind::ShiftReduce { prod } => (original, true, prod, 0),
            ConflictKind::ReduceReduce { chosen, other } => (original, false, chosen, other),
        };
        match groups.iter_mut().find(|(k, ..)| *k == key) {
            Some((_, _, ts)) if ts.contains(&c.terminal) => {}
            Some((_, _, ts)) => ts.push(c.terminal),
            None => groups.push((key, c.state, vec![c.terminal])),
        }
    }
    let tok_name = |t: usize| if t == T_EOF { "end of input".to_string() } else { format!("`{}`", g.terminals[t].name) };
    let finder = super::counterexample::Finder::new(g, t);
    let mut out = Vec::new();
    for ((_, is_sr, p1, p2), state, mut terms) in groups {
        // A conflict of `state`, which another state with the same items may not have
        let example = terms[0];
        terms.sort_unstable();
        let toks: Vec<String> = terms.iter().map(|&t| tok_name(t)).collect();
        let mut path = path_to(g, t, state);
        path.push(".".into());
        path.push(g.terminals[example].name.clone());
        let complete = |p: usize| g.show_prod(p, Some(g.prods[p].rhs.len()));
        let d = if is_sr {
            let mut d = Diagnostic::warning(prod_span(g, p1, fallback), format!("shift/reduce conflict on {} ({})", toks.join(", "), if glr { "the GLR parser tries both" } else { "resolved as shift" }))
                .note(format!("reduce: {}", complete(p1)));
            let mut shown = Vec::new();
            for &(p, dot) in &t.states[state].items {
                if let Some(GSym::T(x)) = g.prods[p].rhs.get(dot) {
                    if terms.contains(x) {
                        let s = g.show_prod(p, Some(dot));
                        if !shown.contains(&s) {
                            shown.push(s);
                        }
                    }
                }
            }
            let mut shift_item = None;
            for &(p, dot) in &t.states[state].items {
                if matches!(g.prods[p].rhs.get(dot), Some(GSym::T(x)) if terms.contains(x)) {
                    shift_item.get_or_insert((p, dot));
                    let s = g.show_prod(p, Some(dot));
                    if !shown.contains(&s) {
                        shown.push(s);
                    }
                }
            }
            for s in shown {
                d = d.note(format!("shift:  {}", s));
            }
            let mut d = if examples {
                let reduce = finder.find(state, p1, g.prods[p1].rhs.len(), Some(example));
                let shift = shift_item.and_then(|(p, dot)| finder.find(state, p, dot, None));
                counterexample(g, d, [("reduce", reduce), ("shift", shift)], &path)
            } else {
                // Tells conflicts in different states apart when they are counted
                d.note(format!("example: {}", path.join(" ")))
            };
            let separate = |t: usize| matches!((g.prods[p1].prec, g.terminals[t].prec), (Some(a), Some(b)) if a.group != b.group);
            if terms.iter().any(|&t| separate(t)) {
                let place = |p: super::Prec| g.prec_levels[p.level].1.as_ref().map_or("another `precedence`".into(), |n| format!("`{}`", n));
                let (a, t) = (g.prods[p1].prec.unwrap(), terms.iter().copied().find(|&t| separate(t)).unwrap());
                let tp = g.terminals[t].prec.unwrap();
                d = d.label(g.prec_levels[a.level].0, "the precedence of the alternative").label(g.prec_levels[tp.level].0, format!("that of {} is in {}", g.terminals[t].name, place(tp)));
                d = d.note("levels of different `precedence` declarations are not compared");
            }
            if !terms.iter().all(|&t| separate(t)) {
                d = d.note("declare precedences with `precedence = left ...  right ...` (and `#[prec(...)]`) to resolve it");
            }
            d
        } else {
            let msg = format!("reduce/reduce conflict on {}", toks.join(", "));
            let d = if glr { Diagnostic::warning(prod_span(g, p2, fallback), msg + " (the GLR parser tries both)") } else { Diagnostic::error(prod_span(g, p2, fallback), msg) };
            let d = d.label(prod_span(g, p1, fallback), if glr { "conflicts with this alternative" } else { "conflicts with this alternative (chosen)" })
                .note(format!("reduce: {}", complete(p1)))
                .note(format!("reduce: {}", complete(p2)));
            if examples {
                let r1 = finder.find(state, p1, g.prods[p1].rhs.len(), Some(example));
                let r2 = finder.find(state, p2, g.prods[p2].rhs.len(), Some(example));
                let to = |p: usize| format!("reduce to {}", g.nonterms[g.prods[p].lhs].name);
                counterexample(g, d, [(&to(p1), r1), (&to(p2), r2)], &path)
            } else {
                d.note(format!("example: {}", path.join(" ")))
            }
        };
        out.push(d);
    }
    let _ = T_ERROR;
    out
}

/// Notes showing the two readings of a conflict. If both derivations have the same symbols, the
/// grammar is ambiguous and the note says so; otherwise each reading gets an example, and an
/// example that has two parse trees anyway is pointed out.
fn counterexample(g: &Grammar, d: Diagnostic, readings: [(&str, Option<super::counterexample::Derivation>); 2], path: &[String]) -> Diagnostic {
    use super::counterexample::ambiguous;
    let [(k1, Some(a)), (k2, Some(b))] = readings else {
        return d.note(format!("example: {}", path.join(" ")));
    };
    let (fa, _) = a.form(g);
    let (fb, _) = b.form(g);
    let nul = nullable(g);
    let words = |f: &[GSym]| {
        f.iter().filter(|&&x| !super::counterexample::hidden(g, &nul, x)).map(|&x| g.sym_name(x).to_string()).collect::<Vec<_>>().join(" ")
    };
    let start = g.prods[a.frames[0].0].rhs[0];
    let GSym::N(start) = start else { unreachable!() };
    let same_start = b.frames[0].0 == a.frames[0].0;
    if fa == fb && same_start {
        return d.note(format!("ambiguous: `{}` is both `{}` ({}) and `{}` ({})", words(&fa), a.bracketed(g, false), k1, b.bracketed(g, false), k2));
    }
    let mut d = d.note(format!("example ({}): `{}`", k1, a.bracketed(g, true))).note(format!("example ({}): `{}`", k2, b.bracketed(g, true)));
    for f in [&fa, &fb] {
        if ambiguous(g, start, f) {
            d = d.note(format!("`{}` is ambiguous", words(f)));
            break;
        }
    }
    d
}

/// Output for `polypact states`.
pub fn describe(g: &Grammar, t: &Tables) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let originals = t.originals();
    for (i, st) in t.states.iter().enumerate() {
        let _ = match originals[i] {
            o if o == i => writeln!(s, "state {}", i),
            o => writeln!(s, "state {} (split from state {}: the same items, other lookaheads)", i, o),
        };
        for &(p, d) in &st.items {
            let mark = if st.kernel.contains(&(p, d)) { " " } else { "+" };
            let _ = writeln!(s, "  {} {}", mark, g.show_prod(p, Some(d)));
        }
        for (term, a) in &t.action[i] {
            let a = match a {
                Action::Shift(to) => format!("shift {}", to),
                Action::Reduce(p) => format!("reduce {}", g.show_prod(*p, None)),
                Action::Accept => "accept".into(),
            };
            let _ = writeln!(s, "    on {:<12} {}", g.terminals[*term].name, a);
        }
        for (term, step) in &t.steps[i] {
            let step = match step {
                Step::Reduce(p) => format!("reduce first {}", g.show_prod(*p, None)),
                Step::Guards(ts) => format!("guards {}", ts.iter().map(|y| g.terminals[y.terminal].name.clone()).collect::<Vec<_>>().join(", ")),
            };
            let _ = writeln!(s, "    take {:<10} {}", g.terminals[*term].name, step);
        }
        for (n, to) in &t.goto[i] {
            let _ = writeln!(s, "    goto {:<10} {}", g.nonterms[*n].name, to);
        }
        s.push('\n');
    }
    s
}
