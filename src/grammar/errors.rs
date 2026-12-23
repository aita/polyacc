//! Syntax error messages computed from the LR automaton at generation time.
//!
//! For each state the generated parser may detect an error in, this computes:
//!
//! - `desc`: what the state expects, with tokens grouped into grammar categories. When the
//!   expected tokens include FIRST(N) of a rule N that the state is about to parse, they are
//!   shown as "an initializer" rather than listed one by one. Empty if the description would be
//!   too long to help.
//! - `single`: `desc` is exactly one category (nothing else is expected). The runtime then
//!   prefers it to a missing-token guess.
//! - `ctx`: what was just read, from the state's kernel item, e.g. " after `if (...)`".
//! - `bracket`: whether the state's accessing symbol is an opening (+close terminal) or a
//!   closing (-close terminal) bracket, so the runtime can find an unclosed one on the stack.
//!   Bracket pairs are inferred from the grammar (see `bracket_pairs`), not from token text.
//!
//! The runtimes combine these with two things only known at parse time: whether inserting a
//! single token would let the parser go on, and where an unclosed bracket was opened.

use super::lalr::Tables;
use super::{GSym, Grammar, NontermKind, T_ERROR};

/// Error-message data of every state, indexed by state number.
pub struct ErrorInfo {
    pub desc: Vec<String>,
    pub single: Vec<bool>,
    pub ctx: Vec<String>,
    pub bracket: Vec<i64>,
    /// Hand-written message of each state, which replaces the computed one (empty: none)
    pub message: Vec<String>,
}

/// More alternatives than this and the description is left out.
const MAX_ALTERNATIVES: usize = 8;

/// `rule_name(i)` gives the display name of user rule `i` (e.g. "an initializer"), or None if
/// messages show what is in it instead;
/// `literals[t]` is the text of terminal `t` if it is a literal token (named or not).
pub fn compute(g: &Grammar, t: &Tables, performs: &dyn Fn(usize) -> bool, rule_name: &dyn Fn(usize) -> Option<String>, literals: &[Option<String>]) -> ErrorInfo {
    let first = first_sets(g);
    let pairs = bracket_pairs(g);
    let marker = markers(g, performs);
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

    let mut info = ErrorInfo { desc: vec![], single: vec![], ctx: vec![], bracket: vec![], message: t.messages.clone() };
    for (s, st) in t.states.iter().enumerate() {
        let expected: Vec<usize> = t.action[s].keys().copied().filter(|&k| k != T_ERROR).collect();
        // A hidden terminal adds nothing to its token
        let covered = |x: &usize| g.terminals[*x].guarded.is_some_and(|(base, _)| expected.contains(&base));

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
        let mut names: Vec<String> = Vec::new();
        for &n in &chosen {
            let name = category[n].clone().unwrap();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let rest: Vec<usize> = expected.iter().copied().filter(|x| !covered(x) && !chosen.iter().any(|&c| first[c].contains(x))).collect();
        let single = names.len() == 1 && rest.is_empty();
        names.extend(rest.iter().map(|&x| if x == 0 { "end of input".to_string() } else { g.terminals[x].shown().to_string() }));
        let desc = if names.is_empty() || names.len() > MAX_ALTERNATIVES { String::new() } else { join_or(&names) };

        info.desc.push(desc);
        info.single.push(single);
        info.ctx.push(context(g, st.kernel.as_slice(), &marker, literals));
        info.bracket.push(bracket(g, st.kernel.as_slice(), &pairs));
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

/// "a", "a or b", "a, b or c"
fn join_or(xs: &[String]) -> String {
    match xs {
        [] => String::new(),
        [x] => x.clone(),
        [init @ .., last] => format!("{} or {}", init.join(", "), last),
    }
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
    format!(" after `{}`", out)
}

/// Bracket pairs (open, close) inferred from the grammar: terminals that nest like brackets
/// in every production containing either of them (as many closes as opens, and no close
/// before its open). Each terminal takes one role at most, and wider pairs win, so in
/// `( a , b )` the pair is `(` `)` and in `if ... then ... else` it is `if` `else`.
pub fn bracket_pairs(g: &Grammar) -> Vec<(usize, usize)> {
    let n = g.terminals.len();
    let mut cands: Vec<(usize, usize, usize)> = Vec::new(); // (distance, open, close)
    for a in 2..n {
        let with_a: Vec<&Vec<GSym>> = g.prods.iter().map(|p| &p.rhs).filter(|r| r.contains(&GSym::T(a))).collect();
        if with_a.is_empty() {
            continue;
        }
        'close: for b in 2..n {
            if b == a {
                continue;
            }
            let mut dist = usize::MAX;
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
                    }
                }
                if seen && depth != 0 {
                    continue 'close;
                }
            }
            if dist != usize::MAX {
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

/// Default display name of a rule: `assignment_expression` -> "an assignment expression".
pub fn humanize(rule: &str) -> String {
    let words = rule.trim_matches('_').replace('_', " ");
    let article = match words.chars().next() {
        Some(c) if "aeiouAEIOU".contains(c) => "an",
        _ => "a",
    };
    format!("{} {}", article, words)
}
