//! Syntax error messages computed from the LR automaton at generation time.
//!
//! For each state the generated parser may detect an error in, this computes:
//!
//! - `expects`: the grammar categories among what the state expects. When the terminals of its row
//!   include FIRST(N) of a rule N that the state is about to parse, they are shown as "an
//!   initializer" rather than listed one by one.
//! - `ctx`: what was just read, from the state's kernel item, e.g. "`if (...)`", or "" if nothing is worth a
//!   word.
//! - `bracket`: whether the state's accessing symbol is an opening (+close terminal) or a
//!   closing (-close terminal) bracket, so the runtime can find an unclosed one on the stack.
//!   Bracket pairs are inferred from the grammar (see `bracket_pairs`), not from token text.
//!
//! The runtimes combine these with three things only known at parse time: which terminals of the row
//! the parser would take with the stack it has, whether inserting a single token would let it go on,
//! and where an unclosed bracket was opened.

use std::collections::BTreeSet;
use super::lalr::Tables;
use super::{GSym, Grammar, NontermKind, T_ERROR};

/// Error-message data of every state, indexed by state number.
pub struct ErrorInfo {
    pub categories: Vec<Category>,
    /// Indices into `categories`, in the order in which a message names them
    pub expects: Vec<Vec<usize>>,
    pub ctx: Vec<String>,
    pub bracket: Vec<i64>,
    /// For a state entered on an opening bracket, the category of the terminals that can come before the
    /// closing one, outside of brackets within these. It has no name, as no message names it. 0 for the
    /// other states, and if no rule has `error`: only recovery needs it.
    pub inside: Vec<usize>,
}

/// A rule as messages call it ("an initializer"), and the terminals it can start with
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Category {
    pub name: String,
    pub terminals: Vec<usize>,
}

/// `rule_name(i)` gives the display name of user rule `i` (e.g. "an initializer"), or None if
/// messages show what is in it instead;
/// `literals[t]` is the text of terminal `t` if it is a literal token (named or not).
pub fn compute(g: &Grammar, t: &Tables, performs: &dyn Fn(usize) -> bool, rule_name: &dyn Fn(usize) -> Option<String>, literals: &[Option<String>]) -> ErrorInfo {
    let first = first_sets(g);
    let pairs = bracket_pairs(g);
    let marker = markers(g, performs);
    let recovers = g.prods.iter().any(|p| p.rhs.contains(&GSym::T(T_ERROR)));
    let outside = if recovers { outside_brackets(g, &pairs) } else { vec![] };
    // Display name of a nonterminal used as a category, if it can be one
    let category: Vec<Option<String>> = g
        .nonterms
        .iter()
        .map(|n| match &n.kind {
            NontermKind::Rule(r) => rule_name(*r),
            // `list(X)`, `option(X)` etc. are described by their element when it is a rule
            NontermKind::Macro(_, args) => match args.last() {
                Some(GSym::N(x)) => match &g.nonterms[*x].kind {
                    NontermKind::Rule(r) => rule_name(*r),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect();

    let mut number: Vec<Option<usize>> = vec![None; g.nonterms.len()];
    let mut info = ErrorInfo { categories: vec![], expects: vec![], ctx: vec![], bracket: vec![], inside: vec![] };
    for (s, st) in t.states.iter().enumerate() {
        let expected: Vec<usize> = t.action[s].keys().copied().filter(|&k| k != T_ERROR).collect();

        // Categories, nearest to the kernel first (closure items are in breadth-first order)
        let mut chosen: Vec<usize> = Vec::new();
        let seen = through_markers(g, &st.items, &marker);
        for &(p, d) in seen.as_deref().unwrap_or(&st.items) {
            let Some(&GSym::N(n)) = g.prods[p].rhs.get(d) else { continue };
            if category[n].is_none() || chosen.contains(&n) || first[n].len() < 2 {
                continue;
            }
            if !first[n].iter().all(|x| expected.contains(x)) {
                continue;
            }
            let covered = |x: &usize| chosen.iter().any(|&c| first[c].contains(x));
            if first[n].iter().all(covered) {
                continue;
            }
            chosen.push(n);
        }
        // Drop categories contained in another chosen one
        let snapshot = chosen.clone();
        chosen.retain(|&n| !snapshot.iter().any(|&m| m != n && first[n].len() < first[m].len() && first[n].iter().all(|x| first[m].contains(x))));
        let expects = chosen.iter().map(|&n| {
            *number[n].get_or_insert_with(|| {
                info.categories.push(Category { name: category[n].clone().unwrap(), terminals: first[n].clone() });
                info.categories.len() - 1
            })
        });
        let expects = expects.collect();
        info.expects.push(expects);
        info.ctx.push(context(g, st.kernel.as_slice(), &marker, literals));
        let b = bracket(g, st.kernel.as_slice(), &pairs);
        info.bracket.push(b);
        info.inside.push(if recovers && b > 0 {
            let terminals = inside_brackets(g, st.kernel.as_slice(), &pairs, &outside).into_iter().collect();
            let c = Category { name: String::new(), terminals };
            info.categories.iter().position(|x| *x == c).unwrap_or_else(|| {
                info.categories.push(c);
                info.categories.len() - 1
            })
        } else {
            0
        });
    }
    info
}

/// The markers: rules that are always empty, written for the effects of their actions (`performs`
/// says whether a rule has any). A message does not see them.
fn markers(g: &Grammar, performs: &dyn Fn(usize) -> bool) -> Vec<bool> {
    let mut m: Vec<bool> = g.nonterms.iter().map(|n| matches!(n.kind, NontermKind::Rule(r) if performs(r))).collect();
    let mut any = vec![false; m.len()];
    for p in g.live_prods().map(|p| &g.prods[p]) {
        any[p.lhs] = true;
        m[p.lhs] &= p.rhs.is_empty();
    }
    m.iter().zip(any).map(|(&m, any)| m && any).collect()
}

/// The items of a state as they are once the markers it is at have been reduced: `"(" . open e` is
/// `"(" open . e`, with the items that e adds. None if the state is at no marker.
fn through_markers(g: &Grammar, items: &[(usize, usize)], marker: &[bool]) -> Option<Vec<(usize, usize)>> {
    let at = |p: usize, d: usize| match g.prods[p].rhs.get(d) {
        Some(&GSym::N(n)) => Some(n),
        _ => None,
    };
    if !items.iter().any(|&(p, d)| at(p, d).is_some_and(|n| marker[n])) {
        return None;
    }
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut todo: std::collections::VecDeque<(usize, usize)> = items.iter().copied().collect();
    while let Some((p, mut d)) = todo.pop_front() {
        while at(p, d).is_some_and(|n| marker[n]) {
            d += 1;
        }
        if out.contains(&(p, d)) {
            continue;
        }
        out.push((p, d));
        if let Some(n) = at(p, d) {
            todo.extend(g.live_prods().filter(|&q| g.prods[q].lhs == n).map(|q| (q, 0)));
        }
    }
    Some(out)
}

/// FIRST set of every nonterminal (terminal numbers, sorted).
fn first_sets(g: &Grammar) -> Vec<Vec<usize>> {
    let nul = super::lalr::nullable(g);
    let mut first: Vec<Vec<usize>> = vec![vec![]; g.nonterms.len()];
    loop {
        let mut changed = false;
        for p in g.live_prods().map(|p| &g.prods[p]) {
            for &x in &p.rhs {
                let add: Vec<usize> = match x {
                    GSym::T(t) => vec![t],
                    GSym::N(n) => first[n].clone(),
                };
                for t in add {
                    if !first[p.lhs].contains(&t) {
                        first[p.lhs].push(t);
                        changed = true;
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
    for f in &mut first {
        f.sort();
    }
    first
}

/// What the parser just read, rendered from the kernel item with the longest prefix:
/// literal tokens as their text, everything else as `...`. " after `if (...)`", or "" if that
/// shows nothing but `...`.
fn context(g: &Grammar, kernel: &[(usize, usize)], marker: &[bool], literals: &[Option<String>]) -> String {
    let Some(&(p, d)) = kernel.iter().filter(|&&(p, _)| matches!(g.nonterms[g.prods[p].lhs].kind, NontermKind::Rule(_) | NontermKind::Macro(..) | NontermKind::Builder { .. })).max_by_key(|&&(_, d)| d) else {
        return String::new();
    };
    let mut words: Vec<String> = Vec::new();
    for &x in &g.prods[p].rhs[..d] {
        if matches!(x, GSym::N(n) if marker[n]) {
            continue;
        }
        let w = match x {
            GSym::T(t) => literals.get(t).cloned().flatten().unwrap_or_else(|| "...".to_string()),
            GSym::N(_) => "...".to_string(),
        };
        if !(w == "..." && words.last().is_some_and(|l| l == "...")) {
            words.push(w);
        }
    }
    while words.first().is_some_and(|w| w == "...") {
        words.remove(0);
    }
    if words.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        let tight = i == 0
            || matches!(words[i - 1].as_str(), "(" | "[")
            || matches!(w.as_str(), ")" | "]" | "," | ";")
            || (w == "..." && matches!(words[i - 1].as_str(), "(" | "["));
        if !tight {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.contains('`') {
        return String::new();
    }
    format!("`{}`", out)
}

/// Bracket pairs (open, close) inferred from the grammar: terminals that nest like brackets
/// in every production containing either of them (as many closes as opens, and no close
/// before its open). Each terminal takes one role at most, and wider pairs win, so in
/// `( a , b )` the pair is `(` `)` and in `if ... then ... else` it is `if` `else`. A token with a
/// value is no bracket, and a word opens only around a phrase: not in `let NAME = e`.
pub fn bracket_pairs(g: &Grammar) -> Vec<(usize, usize)> {
    let n = g.terminals.len();
    let mut cands: Vec<(usize, usize, usize)> = Vec::new(); // (distance, open, close)
    for a in (2..n).filter(|&a| !g.terminals[a].has_value) {
        let word = g.terminals[a].name.trim_matches('"').starts_with(|c: char| c.is_alphanumeric() || c == '_');
        let with_a: Vec<&Vec<GSym>> = g.prods.iter().map(|p| &p.rhs).filter(|r| r.contains(&GSym::T(a))).collect();
        if with_a.is_empty() {
            continue;
        }
        'close: for b in 2..n {
            if b == a || g.terminals[b].has_value {
                continue;
            }
            let mut dist = usize::MAX;
            let mut phrase = !word;
            for p in &g.prods {
                let (mut depth, mut seen) = (0i64, false);
                let mut last_open = 0;
                for (i, x) in p.rhs.iter().enumerate() {
                    if *x == GSym::T(a) {
                        depth += 1;
                        seen = true;
                        last_open = i;
                    } else if *x == GSym::T(b) {
                        depth -= 1;
                        seen = true;
                        if depth < 0 {
                            continue 'close;
                        }
                        dist = dist.min(i - last_open);
                        phrase |= p.rhs[last_open..i].iter().any(|x| matches!(x, GSym::N(_)));
                    }
                }
                if seen && depth != 0 {
                    continue 'close;
                }
            }
            if dist != usize::MAX && phrase {
                cands.push((dist, a, b));
            }
        }
    }
    // Widest first: in `(a, b)` the pair is "(" ")", not "(" ","
    cands.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let mut used = vec![false; n];
    let mut pairs = Vec::new();
    for (_, a, b) in cands {
        if !used[a] && !used[b] {
            used[a] = true;
            used[b] = true;
            pairs.push((a, b));
        }
    }
    pairs
}

/// +close terminal if the state is entered on an opening bracket, -close terminal if on a
/// closing one, 0 otherwise.
fn bracket(g: &Grammar, kernel: &[(usize, usize)], pairs: &[(usize, usize)]) -> i64 {
    let Some(&(p, d)) = kernel.iter().find(|&&(_, d)| d > 0) else { return 0 };
    let GSym::T(t) = g.prods[p].rhs[d - 1] else { return 0 };
    for &(open, close) in pairs {
        if t == open {
            return close as i64;
        }
        if t == close {
            return -(close as i64);
        }
    }
    0
}

/// Add to `out` the terminals that `rhs` can become which are not in brackets, up to a closing bracket
/// that nothing in it opened. Brackets themselves are left out. A guarded terminal counts as its token's.
fn add_outside(g: &Grammar, rhs: &[GSym], pairs: &[(usize, usize)], outside: &[BTreeSet<usize>], out: &mut BTreeSet<usize>) {
    let mut depth = 0;
    for &x in rhs {
        match x {
            GSym::T(t) => {
                if pairs.iter().any(|p| p.0 == t) {
                    depth += 1;
                } else if pairs.iter().any(|p| p.1 == t) {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                } else if depth == 0 && t != T_ERROR {
                    out.insert(g.terminals[t].guarded.map_or(t, |x| x.0));
                }
            }
            GSym::N(n) if depth == 0 => out.extend(&outside[n]),
            GSym::N(_) => {}
        }
    }
}

/// For each nonterminal, the terminals in what it can become that are not in brackets
fn outside_brackets(g: &Grammar, pairs: &[(usize, usize)]) -> Vec<BTreeSet<usize>> {
    let mut sets = vec![BTreeSet::new(); g.nonterms.len()];
    loop {
        let mut changed = false;
        for p in g.live_prods().map(|p| &g.prods[p]) {
            let mut set = std::mem::take(&mut sets[p.lhs]);
            let n = set.len();
            // (what the rule itself adds to it is in it)
            add_outside(g, &p.rhs, pairs, &sets, &mut set);
            changed |= set.len() > n;
            sets[p.lhs] = set;
        }
        if !changed {
            return sets;
        }
    }
}

/// The terminals that can come after the opening bracket that a state is entered on, and before its closing one
fn inside_brackets(g: &Grammar, kernel: &[(usize, usize)], pairs: &[(usize, usize)], outside: &[BTreeSet<usize>]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for &(p, d) in kernel {
        add_outside(g, &g.prods[p].rhs[d..], pairs, outside, &mut out);
    }
    out
}

/// Default display name of a rule: `assignment_expression` -> "an assignment expression".
pub fn humanize(rule: &str) -> String {
    let words = rule.trim_matches('_').replace('_', " ");
    let article = match words.chars().next() {
        Some(c) if "aeiouAEIOU".contains(c) => "an",
        _ => "a",
    };
    format!("{} {}", article, words)
}
