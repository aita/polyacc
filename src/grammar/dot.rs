//! Graphviz (DOT) drawings of the LR(1) automaton, of the references between rules and of lexer DFAs (`polypact graph`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write;

use super::lalr::{Action, Tables};
use super::{GSym, Grammar};
use crate::elab::{Checked, Sym};

/// Escape text for a DOT label; `\l` ends a left-aligned line.
fn esc(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

/// States within `depth` transitions of `from`, in either direction (all states without `from`).
fn neighborhood(n: usize, edges: &[(usize, usize)], from: Option<usize>, depth: usize) -> BTreeSet<usize> {
    let Some(from) = from else { return (0..n).collect() };
    let mut adj: Vec<Vec<usize>> = vec![vec![]; n];
    for &(a, b) in edges {
        adj[a].push(b);
        adj[b].push(a);
    }
    let mut seen = BTreeSet::from([from]);
    let mut todo = VecDeque::from([(from, 0)]);
    while let Some((s, d)) = todo.pop_front() {
        if d == depth {
            continue;
        }
        for &t in &adj[s] {
            if seen.insert(t) {
                todo.push_back((t, d + 1));
            }
        }
    }
    seen
}

/// Which rules refer to which: an edge from a rule to each rule in its alternatives, also inside
/// `list(...)` and the like. What groups and standard rules refer to counts for the rule they are
/// written in. Start rules are bold, `#[inline]` rules dashed, and rules that no start rule leads to
/// gray.
pub fn rules(c: &Checked) -> String {
    fn refs(c: &Checked, s: &Sym, out: &mut BTreeSet<usize>, groups: &mut BTreeSet<usize>) {
        match s {
            Sym::Rule(r) if !c.rules[*r].anonymous => {
                out.insert(*r);
            }
            Sym::Rule(r) if groups.insert(*r) => of(c, *r, out, groups),
            Sym::Apply(_, args) => args.iter().for_each(|a| refs(c, a, out, groups)),
            _ => {}
        }
    }
    fn of(c: &Checked, r: usize, out: &mut BTreeSet<usize>, groups: &mut BTreeSet<usize>) {
        for it in c.rules[r].alts.iter().flat_map(|a| &a.items) {
            refs(c, &it.sym, out, groups);
        }
    }
    // `%`: the values of `#[missing]`
    let shown = |r: &usize| !c.rules[*r].anonymous && !c.rules[*r].name.starts_with('%');
    let edges: Vec<BTreeSet<usize>> = (0..c.rules.len())
        .map(|r| {
            let mut out = BTreeSet::new();
            of(c, r, &mut out, &mut BTreeSet::new());
            out
        })
        .collect();
    let mut reached: BTreeSet<usize> = c.starts.iter().copied().collect();
    let mut todo = c.starts.clone();
    while let Some(r) = todo.pop() {
        todo.extend(edges[r].iter().copied().filter(|&t| reached.insert(t)));
    }
    let mut out = String::from("digraph rules {\n  rankdir=LR;\n  node [shape=box, fontname=\"monospace\", fontsize=10];\n");
    for r in (0..c.rules.len()).filter(shown) {
        let style = match (c.starts.contains(&r), c.rules[r].inline) {
            (true, _) => ", style=bold",
            (_, true) => ", style=dashed",
            _ => "",
        };
        let color = if reached.contains(&r) { "" } else { ", color=gray, fontcolor=gray" };
        let _ = writeln!(out, "  r{} [label=\"{}\"{}{}];", r, esc(&c.rules[r].name), style, color);
    }
    for r in (0..c.rules.len()).filter(shown) {
        for t in &edges[r] {
            let _ = writeln!(out, "  r{} -> r{};", r, t);
        }
    }
    out.push_str("}\n");
    out
}

/// The LR automaton: a box per state with its kernel items and reductions; solid edges are
/// shifts (terminals), dashed edges gotos (nonterminals). States with a conflict are red.
/// With `from`, only the states within `depth` transitions of it are drawn.
pub fn lr(g: &Grammar, t: &Tables, from: Option<usize>, depth: usize) -> String {
    let mut edges = Vec::new();
    for (s, st) in t.states.iter().enumerate() {
        for &to in st.trans.values() {
            edges.push((s, to));
        }
    }
    let keep = neighborhood(t.states.len(), &edges, from, depth);
    let conflicted: BTreeSet<usize> = t.conflicts.iter().map(|c| c.state).collect();
    let originals = t.originals();
    let mut out = String::from("digraph lr {\n  rankdir=LR;\n  node [shape=box, fontname=\"monospace\", fontsize=10];\n  edge [fontname=\"monospace\", fontsize=10];\n");
    for &s in &keep {
        let st = &t.states[s];
        let mut label = match originals[s] {
            o if o == s => format!("state {}\\l", s),
            o => format!("state {} (split from state {})\\l", s, o),
        };
        for &(p, d) in &st.kernel {
            let _ = write!(label, "{}\\l", esc(&g.show_prod(p, Some(d))));
        }
        // Reductions, grouped by production
        let mut reds: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
        let mut accept = false;
        for (term, a) in &t.action[s] {
            match a {
                Action::Reduce(p) => reds.entry(*p).or_default().push(if *term == 0 { "$" } else { &g.terminals[*term].name }),
                Action::Accept => accept = true,
                Action::Shift(_) => {}
            }
        }
        for (p, terms) in reds {
            let _ = write!(label, "reduce {} on {}\\l", esc(&g.show_prod(p, None)), esc(&terms.join(" ")));
        }
        if accept {
            label.push_str("accept\\l");
        }
        let mut attrs = String::new();
        if conflicted.contains(&s) {
            attrs.push_str(", color=red, fontcolor=red");
        }
        // One `style` attribute: a second one would replace the first
        match (t.start_states.contains(&s), Some(s) == from) {
            (true, true) => attrs.push_str(", style=\"bold,filled\", fillcolor=lightyellow"),
            (true, false) => attrs.push_str(", style=bold"),
            (false, true) => attrs.push_str(", style=filled, fillcolor=lightyellow"),
            (false, false) => {}
        }
        let _ = writeln!(out, "  s{} [label=\"{}\"{}];", s, label, attrs);
    }
    for &s in &keep {
        for (sym, &to) in &t.states[s].trans {
            if !keep.contains(&to) {
                continue;
            }
            let style = match sym {
                GSym::T(_) => "",
                GSym::N(_) => ", style=dashed",
            };
            let _ = writeln!(out, "  s{} -> s{} [label=\"{}\"{}];", s, to, esc(g.sym_name(*sym)), style);
        }
    }
    out.push_str("}\n");
    out
}

/// A set of bytes as ranges: `a-z 0-9 _`
fn byte_ranges(bytes: &[u8]) -> String {
    let show = |b: u8| match b {
        b' ' => "' '".to_string(),
        b'\n' => "\\n".to_string(),
        b'\t' => "\\t".to_string(),
        b'\r' => "\\r".to_string(),
        0x21..=0x7e => (b as char).to_string(),
        _ => format!("\\x{:02x}", b),
    };
    let mut parts = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let mut j = i;
        while j + 1 < bytes.len() && bytes[j + 1] == bytes[j] + 1 {
            j += 1;
        }
        match j - i {
            0 => parts.push(show(bytes[i])),
            1 => {
                parts.push(show(bytes[i]));
                parts.push(show(bytes[j]));
            }
            _ => parts.push(format!("{}-{}", show(bytes[i]), show(bytes[j]))),
        }
        i = j + 1;
    }
    if parts.len() > 12 {
        let n = parts.len();
        parts.truncate(10);
        parts.push(format!("... ({} ranges)", n));
    }
    parts.join(" ")
}

/// A lexer DFA: accepting states are double circles labeled with what they accept
/// (`accept_name(state)`), start states are bold, with the name of their lexical context if `starts` gives
/// one; edges are labeled with byte ranges.
pub fn dfa(d: &crate::lexgen::Dfa, accept_name: &dyn Fn(usize) -> Option<String>, starts: &[(usize, &str)], from: Option<usize>, depth: usize) -> String {
    let mut by_class: Vec<Vec<u8>> = vec![vec![]; d.num_classes];
    for (b, &c) in d.byte_class.iter().enumerate() {
        by_class[c as usize].push(b as u8);
    }
    let mut edges = Vec::new();
    for (s, row) in d.trans.iter().enumerate() {
        for t in row.iter().flatten() {
            edges.push((s, *t as usize));
        }
    }
    let keep = neighborhood(d.trans.len(), &edges, from, depth);
    let mut out = String::from("digraph lexer {\n  rankdir=LR;\n  node [shape=circle, fontname=\"monospace\", fontsize=10];\n  edge [fontname=\"monospace\", fontsize=10];\n");
    for &s in &keep {
        let contexts: Vec<&str> = starts.iter().filter(|x| x.0 == s).map(|x| x.1).collect();
        if contexts.iter().any(|c| !c.is_empty()) {
            let accepts = accept_name(s).map_or(String::new(), |n| format!("\\n{}", esc(&n)));
            let _ = writeln!(out, "  q{} [label=\"{}\\n{}{}\", style=bold];", s, s, esc(&contexts.join(", ")), accepts);
            continue;
        }
        match accept_name(s) {
            Some(n) => {
                let _ = writeln!(out, "  q{} [shape=doublecircle, label=\"{}\\n{}\"];", s, s, esc(&n));
            }
            None => {
                let _ = writeln!(out, "  q{} [label=\"{}\"{}];", s, s, if s == 0 { ", style=bold" } else { "" });
            }
        }
    }
    for &s in &keep {
        // Merge the classes going to the same state into one edge
        let mut to: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        for (c, t) in d.trans[s].iter().enumerate() {
            if let Some(t) = t {
                to.entry(*t as usize).or_default().extend(&by_class[c]);
            }
        }
        for (t, mut bytes) in to {
            if !keep.contains(&t) {
                continue;
            }
            bytes.sort_unstable();
            let _ = writeln!(out, "  q{} -> q{} [label=\"{}\"];", s, t, esc(&byte_ranges(&bytes)));
        }
    }
    out.push_str("}\n");
    out
}
