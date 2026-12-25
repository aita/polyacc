//! The steps of a GLR parser as text, for `polypact run --trace`.
//!
//! Nodes of the graph are the tops of stacks, which have numbers while they live. What a stack becomes keeps its number: by a
//! shift, or by a reduction if that is all it can do. Where it has more to do, the others get the lowest numbers that are free.

use super::*;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

pub struct GlrTrace {
    items: bool,
    pub out: String,
    /// How many errors are in `out`
    pub errors: usize,
    /// The stacks by node
    ids: HashMap<usize, usize>,
    /// The tops before the last step
    tops: Vec<usize>,
}

impl GlrTrace {
    pub fn new(items: bool) -> Self {
        GlrTrace { items, out: String::new(), errors: 0, ids: HashMap::new(), tops: vec![] }
    }

    fn line(&mut self, what: &str, rest: impl std::fmt::Display) {
        let _ = writeln!(self.out, "{:<7} {}", what, rest);
    }

    fn stacks(&self, ids: impl IntoIterator<Item = usize>) -> String {
        ids.into_iter().map(|i| format!("#{}", i)).collect::<Vec<_>>().join(" ")
    }

    fn state(&mut self, t: &TyParseTables, g: &TyGss<'_>, n: usize) {
        let state = g.nodes[n].state;
        let _ = writeln!(self.out, "  #{} state {}", self.ids[&n], state);
        if self.items {
            for &(p, dot) in t.items(state) {
                let _ = writeln!(self.out, "    {}", LrItem { production: p, dot, lhs: t.prod_lhs[p], rhs: t.prod_rhs[p] });
            }
        }
    }

    fn states(&mut self, t: &TyParseTables, g: &TyGss<'_>) {
        for n in self.tops.clone() {
            self.state(t, g, n);
        }
    }

    /// The lowest number that none of the stacks has
    fn free(&self) -> usize {
        let used: HashSet<usize> = self.tops.iter().filter_map(|n| self.ids.get(n)).copied().collect();
        (1..).find(|i| !used.contains(i)).unwrap()
    }

    pub(super) fn event(&mut self, t: &TyParseTables, g: &TyGss<'_>, frontier: &[usize], e: TyGlrEvent<'_, '_>) {
        match e {
            TyGlrEvent::Start => {
                self.tops = frontier.to_vec();
                self.ids.insert(frontier[0], 1);
                self.states(t, g);
            }
            TyGlrEvent::Read(tok) => self.line("read", format_args!("{} {} at {}", name(t, tok.kind), ty_sexp_str(tok.text), tok.loc)),
            TyGlrEvent::Insert(name) => self.line("insert", name),
            TyGlrEvent::Reduced(kind, made) => self.reduced(t, g, kind, made),
            TyGlrEvent::Pushed(kind) => self.pushed(t, g, frontier, kind),
            TyGlrEvent::Error(Some(e)) => {
                self.errors += 1;
                self.line("error", e);
            }
            TyGlrEvent::Error(None) => self.line("error", "(not reported: too close to the previous error)"),
            TyGlrEvent::Repair(how, keep) => self.line("repair", format_args!("{}{}", translate(how, &[]), if keep { "" } else { ", to find more errors" })),
            TyGlrEvent::Recover => {
                self.out.push_str("recover\n");
                self.tops = frontier.to_vec();
                self.states(t, g);
            }
            TyGlrEvent::Skip => self.line("skip", t.term_names[1]),
            TyGlrEvent::Done(root, first) => self.choices(t, g, root, first),
        }
    }

    fn reduced(&mut self, t: &TyParseTables, g: &TyGss<'_>, kind: usize, made: &[(usize, usize)]) {
        // Those that have become another by a reduction
        let mut moved = HashSet::new();
        for &(e, k) in made {
            let (edge, d) = (&g.edges[e], &g.edges[e].derivs[k]);
            let from = d.kids.last().map_or(edge.to, |&k| g.edges[k].from);
            let id = self.ids[&from];
            let symbol = format!("{} at {}", t.prod_lhs[d.prod], ty_glr_span(g, e));
            self.line("reduce", format_args!("#{} {} -> {}  at {}", id, t.prod_lhs[d.prod], t.prod_rhs[d.prod].join(" "), ty_glr_span(g, e)));
            let only = ty_glr_actions(t, g.nodes[from].state, kind).count() == 1;
            if !self.tops.contains(&edge.from) {
                let new = if only && moved.insert(from) { id } else { self.free() };
                self.ids.insert(edge.from, new);
                self.tops.push(edge.from);
                self.state(t, g, edge.from);
                continue;
            }
            // Another reading of the symbol, or another stack below the same state
            let into = self.ids[&edge.from];
            let both = if id == into { self.stacks([id]) } else { self.stacks([into, id]) };
            if k > 0 {
                self.line("merge", format_args!("{}  {}", both, symbol));
            } else if id != into {
                self.line("join", format_args!("{}  state {}", both, g.nodes[edge.from].state));
            }
        }
    }

    fn pushed(&mut self, t: &TyParseTables, g: &TyGss<'_>, frontier: &[usize], kind: Option<usize>) {
        let mut from: Vec<usize> = frontier.iter().flat_map(|&n| &g.nodes[n].edges).map(|&e| g.edges[e].to).collect();
        from.sort_unstable();
        from.dedup();
        if let Some(kind) = kind {
            let mut ids: Vec<usize> = from.iter().map(|n| self.ids[n]).collect();
            ids.sort_unstable();
            self.line("shift", format_args!("{}  {}", name(t, kind), self.stacks(ids)));
        }
        // The others take the symbol neither now nor after a reduction
        let ends = |n: &usize| match kind {
            Some(kind) => ty_glr_actions(t, g.nodes[*n].state, kind).next().is_none(),
            None => !from.contains(n),
        };
        let mut ends: Vec<usize> = self.tops.iter().filter(|n| ends(n)).map(|n| self.ids[n]).collect();
        if !ends.is_empty() {
            ends.sort_unstable();
            self.line("drop", self.stacks(ends));
        }
        let (mut taken, mut joined) = (vec![], vec![]);
        let mut new = vec![];
        for &n in frontier {
            let own = g.nodes[n].edges.iter().map(|&e| self.ids[&g.edges[e].to]).filter(|i| !taken.contains(i)).min();
            let used: Vec<usize> = self.tops.iter().map(|n| self.ids[n]).chain(taken.iter().copied()).collect();
            let id = own.unwrap_or_else(|| (1..).find(|i| !used.contains(i)).unwrap());
            new.push((n, id));
            taken.push(id);
            let mut all: Vec<usize> = g.nodes[n].edges.iter().map(|&e| self.ids[&g.edges[e].to]).filter(|&i| i != id).collect();
            if !all.is_empty() {
                all.sort_unstable();
                joined.push((id, all, g.nodes[n].state));
            }
        }
        self.ids.extend(new);
        for (id, others, state) in joined {
            self.line("join", format_args!("{}  state {}", self.stacks([id].into_iter().chain(others)), state));
        }
        self.tops = frontier.to_vec();
        self.tops.sort_by_key(|n| self.ids[n]);
        self.states(t, g);
    }

    /// Which readings are chosen, from the whole to its parts. `first`: that of equal ones too
    fn choices(&mut self, t: &TyParseTables, g: &TyGss<'_>, root: usize, first: bool) {
        let (mut todo, mut seen) = (vec![root], HashSet::new());
        while let Some(e) = todo.pop() {
            let edge = &g.edges[e];
            if edge.leaf.is_some() || !seen.insert(e) {
                continue;
            }
            let tie = edge.ties > 1 && !first;
            if edge.derivs.len() > 1 {
                self.line(if tie { "tie" } else { "choose" }, format_args!("{} at {}", t.prod_lhs[edge.derivs[0].prod], ty_glr_span(g, e)));
                for (k, d) in edge.derivs.iter().enumerate() {
                    let score = t.prefer[d.prod] as i64 + d.kids.iter().map(|&k| g.edges[k].score).sum::<i64>();
                    let mark = if k == edge.best || tie && score == edge.score { "*" } else { " " };
                    // Readings by the same production differ in where its symbols are
                    let same = edge.derivs.iter().filter(|x| x.prod == d.prod).count() > 1;
                    let symbol = |(x, &k): (&&str, &usize)| match g.edges[k].leaf {
                        None if same => format!("{}@{}", x, ty_glr_span(g, k)),
                        _ => x.to_string(),
                    };
                    let rhs: Vec<String> = t.prod_rhs[d.prod].iter().zip(&d.kids).map(symbol).collect();
                    let prefer = if score > 0 { format!("  ({} preferred)", score) } else { String::new() };
                    let _ = writeln!(self.out, "  {} {}{}", mark, rhs.join(" "), prefer);
                }
            }
            if !tie {
                todo.extend(edge.derivs[edge.best].kids.iter().rev());
            }
        }
    }
}

/// The name of a terminal, as in the trace of an LR parser
fn name(t: &TyParseTables, kind: usize) -> &'static str {
    if kind == 0 { "end of input" } else { t.term_names[kind] }
}
