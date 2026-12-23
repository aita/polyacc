//! LALR(1) table construction (LR(0) automaton + DeRemer–Pennello lookahead computation) and conflict resolution.

use super::classify::Step;
use super::{GSym, Grammar, ProdAction, T_EOF, T_ERROR};
use crate::ast::Assoc;
use crate::diag::Diagnostic;
use crate::span::Span;
use std::collections::{BTreeMap, HashMap, VecDeque};

// ---------------- Bit sets ----------------

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BitSet(Vec<u64>);

impl BitSet {
    pub fn new(n: usize) -> Self {
        BitSet(vec![0; n.div_ceil(64)])
    }
    pub fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    pub fn contains(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
    pub fn union_with(&mut self, o: &BitSet) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a |= *b;
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.0.len() * 64).filter(move |&i| self.contains(i))
    }
}

// ---------------- Table ----------------

/// LR(0) item (production, dot position)
pub type Item = (usize, usize);

#[derive(Clone, Debug)]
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
    pub conflicts: Vec<Conflict>,
    /// Actions that lost an unresolved conflict, by (state, terminal), in the order found.
    /// A GLR parser performs them as well as the one in `action`.
    pub extra: BTreeMap<(usize, usize), Vec<Action>>,
    /// What to do first with a token that has guarded occurrences, by state and token
    pub steps: Vec<BTreeMap<usize, super::classify::Step>>,
    /// Hand-written syntax error message of each state (from a `.messages` file; empty: none)
    pub messages: Vec<String>,
}

pub fn build(g: &Grammar) -> Tables {
    let states = lr0(g);
    let la = lookaheads(g, &states);
    let mut action: Vec<BTreeMap<usize, Action>> = vec![BTreeMap::new(); states.len()];
    let mut goto: Vec<BTreeMap<usize, usize>> = vec![BTreeMap::new(); states.len()];
    let mut conflicts = Vec::new();
    let mut extra: BTreeMap<(usize, usize), Vec<Action>> = BTreeMap::new();
    // (state, terminal) pairs removed by `nonassoc`
    let mut removed: std::collections::HashSet<(usize, usize)> = Default::default();

    for (s, st) in states.iter().enumerate() {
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
        for &(p, d) in &st.items {
            if d != g.prods[p].rhs.len() || g.prods[p].action == ProdAction::Accept {
                continue;
            }
            let Some(set) = la.get(&(s, p)) else { continue };
            for t in set.iter() {
                if removed.contains(&(s, t)) {
                    continue;
                }
                match action[s].get(&t).copied() {
                    None => {
                        action[s].insert(t, Action::Reduce(p));
                    }
                    Some(Action::Shift(_)) | Some(Action::Accept) => {
                        let pp = g.prods[p].prec;
                        let tp = g.terminals[t].prec;
                        match (pp, tp) {
                            (Some((pl, _)), Some((tl, ta))) => {
                                if pl > tl {
                                    action[s].insert(t, Action::Reduce(p));
                                } else if pl == tl {
                                    match ta {
                                        Assoc::Left => {
                                            action[s].insert(t, Action::Reduce(p));
                                        }
                                        Assoc::Right => {}
                                        Assoc::Nonassoc => {
                                            action[s].remove(&t);
                                            removed.insert((s, t));
                                        }
                                    }
                                }
                                // if pl < tl, keep the shift
                            }
                            _ => {
                                conflicts.push(Conflict { state: s, terminal: t, kind: ConflictKind::ShiftReduce { prod: p } });
                                extra.entry((s, t)).or_default().push(Action::Reduce(p));
                            }
                        }
                    }
                    Some(Action::Reduce(q)) => {
                        let (chosen, other) = if q < p { (q, p) } else { (p, q) };
                        action[s].insert(t, Action::Reduce(chosen));
                        extra.entry((s, t)).or_default().push(Action::Reduce(other));
                        conflicts.push(Conflict { state: s, terminal: t, kind: ConflictKind::ReduceReduce { chosen, other } });
                    }
                }
            }
        }
    }
    let start_states = (0..g.starts.len()).collect();
    let messages = vec![String::new(); states.len()];
    let steps = super::classify::steps(g, &action);
    Tables { states, action, goto, start_states, conflicts, extra, steps, messages }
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

/// DeRemer–Pennello: (state, completed production) -> lookahead set
fn lookaheads(g: &Grammar, states: &[State]) -> HashMap<(usize, usize), BitSet> {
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
                GSym::T(t) => dr[i].insert(*t),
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
    for (key, xs) in lookback {
        let mut set = BitSet::new(nt);
        for x in xs {
            set.union_with(&follow[x]);
        }
        la.insert(key, set);
    }
    la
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

/// Turn conflicts into diagnostics. Conflicts in the same state involving the same productions are merged into one.
/// One diagnostic per conflict. With `glr` the conflicts are kept in the table (a GLR parser tries
/// every action), so all of them are warnings; otherwise shift/reduce conflicts are resolved as
/// shift (a warning) and reduce/reduce conflicts are errors.
pub fn conflict_diagnostics(g: &Grammar, t: &Tables, fallback: Span, glr: bool, examples: bool) -> Vec<Diagnostic> {
    // (state, shift/reduce?, production, other production) -> terminals
    type Key = (usize, bool, usize, usize);
    let mut groups: Vec<(Key, Vec<usize>)> = Vec::new();
    for c in &t.conflicts {
        let key = match c.kind {
            ConflictKind::ShiftReduce { prod } => (c.state, true, prod, 0),
            ConflictKind::ReduceReduce { chosen, other } => (c.state, false, chosen, other),
        };
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, ts)) => ts.push(c.terminal),
            None => groups.push((key, vec![c.terminal])),
        }
    }
    let tok_name = |t: usize| if t == T_EOF { "end of input".to_string() } else { format!("`{}`", g.terminals[t].name) };
    let finder = super::counterexample::Finder::new(g, t);
    let mut out = Vec::new();
    for ((state, is_sr, p1, p2), terms) in groups {
        let toks: Vec<String> = terms.iter().map(|&t| tok_name(t)).collect();
        let mut path = path_to(g, t, state);
        path.push(".".into());
        path.push(g.terminals[terms[0]].name.clone());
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
            let d = if examples {
                let reduce = finder.find(state, p1, g.prods[p1].rhs.len(), Some(terms[0]));
                let shift = shift_item.and_then(|(p, dot)| finder.find(state, p, dot, None));
                counterexample(g, d, [("reduce", reduce), ("shift", shift)], &path)
            } else {
                // Tells conflicts in different states apart when they are counted
                d.note(format!("example: {}", path.join(" ")))
            };
            d.note("declare precedences with `precedence = | left ... | right ...` (and `#[prec(...)]`) to resolve it")
        } else {
            let msg = format!("reduce/reduce conflict on {}", toks.join(", "));
            let d = if glr { Diagnostic::warning(prod_span(g, p2, fallback), msg + " (the GLR parser tries both)") } else { Diagnostic::error(prod_span(g, p2, fallback), msg) };
            let d = d.label(prod_span(g, p1, fallback), if glr { "conflicts with this alternative" } else { "conflicts with this alternative (chosen)" })
                .note(format!("reduce: {}", complete(p1)))
                .note(format!("reduce: {}", complete(p2)));
            if examples {
                let r1 = finder.find(state, p1, g.prods[p1].rhs.len(), Some(terms[0]));
                let r2 = finder.find(state, p2, g.prods[p2].rhs.len(), Some(terms[0]));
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

/// Output for `polyacc states`.
pub fn describe(g: &Grammar, t: &Tables) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    for (i, st) in t.states.iter().enumerate() {
        let _ = writeln!(s, "state {}", i);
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
