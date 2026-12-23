//! How the parser decides whether a token is a guarded occurrence (DESIGN §3.6).
//!
//! The lexer produces the token `IDENT`; the grammar also has a hidden terminal for each distinct
//! guard on it, such as `IDENT (type_name)`. When a token becomes the lookahead, the parser picks
//! its *reading*, the token itself (the plain reading) or one of its hidden terminals, and from
//! then on parses it as that terminal. This module computes, for each state and token, what to do
//! first, so that the interpreter and the backends only follow the table:
//!
//! - no entry: no guarded occurrence of the token has an action in the state, so it is plain;
//! - [`Step::Reduce`]: every reading that has an action in the state reduces by the same
//!   production, so the reduction comes first, whichever reading it is, and the state after it is
//!   looked up again. The effects of that reduction then happen before any guard is evaluated;
//! - [`Step::Guards`]: the guards to evaluate, in order; the first that is true gives the reading,
//!   and the token is plain if none is.

use super::lalr::Action;
use super::Grammar;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Reduce by this production, then look again
    Reduce(usize),
    /// Hidden terminals whose guards to try, in the order of the spec
    Guards(Vec<Try>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Try {
    pub terminal: usize,
    /// The terminal's action in the state is a reduction. LALR(1) lookaheads are merged, so the
    /// token may turn out not to fit after it: the guard is tried only if feeding the terminal to
    /// the stack's states (reductions, on states only) ends in a shift.
    pub probe: bool,
}

/// The steps of every state, by the terminal of the token the lexer produced
pub fn steps(g: &Grammar, action: &[BTreeMap<usize, Action>]) -> Vec<BTreeMap<usize, Step>> {
    let hidden: Vec<(usize, usize)> = g.terminals.iter().enumerate().filter_map(|(h, t)| t.guarded.map(|(base, _)| (h, base))).collect();
    action
        .iter()
        .map(|row| {
            let mut of: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for &(h, base) in &hidden {
                if row.contains_key(&h) {
                    of.entry(base).or_default().push(h);
                }
            }
            of.into_iter()
                .map(|(base, hs)| {
                    let mut readings = hs.iter().chain(row.contains_key(&base).then_some(&base)).map(|k| row[k]);
                    let first = readings.next().unwrap();
                    let step = match first {
                        Action::Reduce(p) if readings.all(|a| a == first) => Step::Reduce(p),
                        _ => Step::Guards(hs.iter().map(|&h| Try { terminal: h, probe: matches!(row[&h], Action::Reduce(_)) }).collect()),
                    };
                    (base, step)
                })
                .collect()
        })
        .collect()
}

/// Guards that may ask about a state too early: where the readings of a token differ, the guards
/// see the states before the reductions that a reading causes. Pairs of a hidden terminal and a
/// production that some reading reduces by in a state where the guard is tried, such that
/// `clash(terminal, production)`. Only the first reduction of each reading is looked at.
pub fn early<'a>(g: &Grammar, tables: impl Iterator<Item = &'a super::lalr::Tables>, clash: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for t in tables {
        for (row, action) in t.steps.iter().zip(&t.action) {
            for (base, s) in row {
                let Step::Guards(tries) = s else { continue };
                let readings = tries.iter().map(|y| y.terminal).chain([*base]);
                let reduced: Vec<usize> = readings.filter_map(|k| if let Some(Action::Reduce(p)) = action.get(&k) { Some(*p) } else { None }).collect();
                for y in tries {
                    out.extend(reduced.iter().filter(|&&p| clash(y.terminal, p)).map(|&p| (y.terminal, p)));
                }
            }
        }
    }
    out.sort_by_key(|&(h, p)| (g.terminals[h].guarded, p));
    out.dedup();
    out
}

/// The hidden terminals of the grammar whose guards no table ever evaluates: precedences left them
/// without an action, or a guard that is always true comes before them wherever they could be
/// tried (`always[i]`: guard i is `true`).
pub fn untried<'a>(g: &Grammar, tables: impl Iterator<Item = &'a super::lalr::Tables>, always: &[bool]) -> Vec<usize> {
    let mut tried = vec![false; g.terminals.len()];
    for t in tables {
        for row in &t.steps {
            for s in row.values() {
                let Step::Guards(tries) = s else { continue };
                for y in tries {
                    tried[y.terminal] = true;
                    if !y.probe && always[g.terminals[y.terminal].guarded.unwrap().1] {
                        break;
                    }
                }
            }
        }
    }
    let used = |h: usize| g.prods.iter().any(|p| p.rhs.contains(&super::GSym::T(h)));
    (0..g.terminals.len()).filter(|&h| g.terminals[h].guarded.is_some() && !tried[h] && used(h)).collect()
}
