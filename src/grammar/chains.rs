//! Folded chains of reductions, for a parsing loop that shows nobody its steps.
//!
//! An expression grammar passes a value up through a chain of productions of one symbol (`test: or_test`, `or_test:
//! and_test`, ...), a reduction and a goto for each. After a reduction by A -> α on a token, the parser is in goto(p, A) for
//! one of the states p that can be below α. If all of these states reduce on that token by a production of one symbol that
//! passes its value on, and all to the same nonterminal B, the parser can go to goto(p, B) at once: the reduction by A -> α
//! is made as if it were B -> α. The value, its location, and the state in which an error is found stay the same.
//!
//! How far a chain goes often depends on p: `x` in `not x` is no `test`. So a state is split by what the chains from
//! it do for the states before it: these go to copies of the state, each with reductions of its own.

use super::lalr::{Action, Tables};
use super::Grammar;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The folded reductions of the tables of a spec, as productions of their own, numbered after those of the grammar
#[derive(Clone, Debug, Default)]
pub struct Folded {
    /// (the production, the nonterminal it is reduced to)
    pub prods: Vec<(usize, usize)>,
    /// How many of these do not only pass a value on. They come first. All others of the tables' reductions that do are
    /// here, folded or not
    pub working: usize,
    numbers: HashMap<(usize, usize), usize>,
}

impl Folded {
    /// Number the productions that only pass a value on last. Returns the new numbers
    pub fn order(&mut self, g: &Grammar, passes: &dyn Fn(usize) -> bool) -> Vec<usize> {
        let (work, pass): (Vec<usize>, Vec<usize>) = (0..self.prods.len()).partition(|&i| !passes(self.prods[i].0));
        self.working = work.len();
        let mut new: Vec<usize> = (0..g.prods.len() + self.prods.len()).collect();
        let order: Vec<usize> = work.into_iter().chain(pass).collect();
        for (to, &from) in order.iter().enumerate() {
            new[g.prods.len() + from] = g.prods.len() + to;
        }
        self.prods = order.iter().map(|&i| self.prods[i]).collect();
        new
    }

    /// The production of the grammar that `p` is
    pub fn original(&self, g: &Grammar, p: usize) -> usize {
        p.checked_sub(g.prods.len()).map_or(p, |i| self.prods[i].0)
    }
}

/// `Tables::action` and `Tables::goto` with folded reductions. The states after those of the tables are copies
#[derive(Clone)]
pub struct Rows {
    pub action: Vec<BTreeMap<usize, Action>>,
    pub goto: Vec<BTreeMap<usize, usize>>,
    /// The state that each copy is of
    pub copies: Vec<usize>,
}

/// `passes`: whether a production has one symbol and only passes its value on
pub fn fold(g: &Grammar, t: &Tables, passes: &dyn Fn(usize) -> bool, folded: &mut Folded) -> Rows {
    let n = t.states.len();
    let mut before: Vec<Vec<usize>> = vec![vec![]; n];
    for (s, st) in t.states.iter().enumerate() {
        for &to in st.trans.values() {
            before[to].push(s);
        }
    }
    // What the parser does in a state at a token, or before it reads one
    let reduction = |s: usize, token: Option<usize>| {
        let a = if s >= t.reducing { t.action[s].values().next() } else { t.action[s].get(&token?) };
        match a {
            Some(&Action::Reduce(p)) => Some(p),
            _ => None,
        }
    };
    // The nonterminal at the end of the chain after a reduction to `lhs`, on the states `below`
    let end = |below: &BTreeSet<usize>, mut lhs: usize, token: Option<usize>| {
        // (A cycle has conflicts, but may be left after they are resolved)
        for _ in 0..g.nonterms.len() {
            let mut next = below.iter().map(|s| {
                let q = reduction(*t.goto[*s].get(&lhs)?, token)?;
                passes(q).then(|| g.prods[q].lhs)
            });
            match next.next().flatten() {
                Some(first) if next.all(|x| x == Some(first)) => lhs = first,
                _ => break,
            }
        }
        lhs
    };
    // The states before a state that go to the state itself, then those that go to each copy
    let mut groups: Vec<Vec<BTreeSet<usize>>> = Vec::new();
    for (s, before) in before.iter().enumerate() {
        let mut by_ends: Vec<(Vec<usize>, BTreeSet<usize>)> = vec![];
        for &p in before {
            // (There is no token to tell the chains apart where the parser only reduces)
            let chains = t.action[s].iter().filter(|_| s < t.reducing).filter_map(|(&token, a)| match *a {
                Action::Reduce(q) if g.prods[q].rhs.len() == 1 => Some(end(&BTreeSet::from([p]), g.prods[q].lhs, Some(token))),
                _ => None,
            });
            let chains: Vec<usize> = chains.collect();
            match by_ends.iter_mut().find(|x| x.0 == chains) {
                Some(x) => {
                    x.1.insert(p);
                }
                None => by_ends.push((chains, BTreeSet::from([p]))),
            }
        }
        groups.push(if by_ends.is_empty() { vec![BTreeSet::new()] } else { by_ends.into_iter().map(|x| x.1).collect() });
    }
    // More would make the tables larger than it is worth
    if groups.iter().map(|x| x.len() - 1).sum::<usize>() > n {
        groups = before.iter().map(|b| vec![b.iter().copied().collect()]).collect();
    }
    let mut first = Vec::new();
    let mut copies = Vec::new();
    for (s, x) in groups.iter().enumerate() {
        first.push(n + copies.len());
        copies.extend(vec![s; x.len() - 1]);
    }
    let target = |from: usize, to: usize| match groups[to].iter().position(|x| x.contains(&from)) {
        None | Some(0) => to,
        Some(i) => first[to] + i - 1,
    };
    let mut row = |s: usize, group: &BTreeSet<usize>| {
        let mut below: HashMap<usize, BTreeSet<usize>> = HashMap::new();
        let action = t.action[s].iter().map(|(&token, &a)| match a {
            Action::Shift(to) => (token, Action::Shift(target(s, to))),
            Action::Accept => (token, a),
            Action::Reduce(p) => {
                let below = below.entry(p).or_insert_with(|| match g.prods[p].rhs.len() {
                    0 => BTreeSet::from([s]),
                    len => (1..len).fold(group.clone(), |at, _| at.iter().flat_map(|&s| before[s].iter().copied()).collect()),
                });
                let lhs = end(below, g.prods[p].lhs, (s < t.reducing).then_some(token));
                if lhs == g.prods[p].lhs && !passes(p) {
                    return (token, a);
                }
                let number = *folded.numbers.entry((p, lhs)).or_insert_with(|| {
                    folded.prods.push((p, lhs));
                    g.prods.len() + folded.prods.len() - 1
                });
                (token, Action::Reduce(number))
            }
        });
        action.collect::<BTreeMap<_, _>>()
    };
    let mut action: Vec<_> = groups.iter().enumerate().map(|(s, x)| row(s, &x[0])).collect();
    let more: Vec<_> = groups.iter().enumerate().flat_map(|(s, x)| x[1..].iter().map(move |group| (s, group))).collect();
    action.extend(more.into_iter().map(|(s, group)| row(s, group)));
    let goto = (0..n).chain(copies.iter().copied()).map(|s| t.goto[s].iter().map(|(&nt, &to)| (nt, target(s, to))).collect());
    Rows { action, goto: goto.collect(), copies }
}
