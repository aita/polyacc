//! Parallel assignment: the assignments of an `Again`, which all read the old values, as single ones.

use super::nest::Plan;
use crate::ir::code::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    /// Assign the value to the parameter
    Set(usize, Atom),
    /// Keep the value for this parameter in a temporary, since others still need the old one
    Hold(usize, Atom),
    /// Assign what is kept for the parameter
    Take(usize),
}

/// The assignments one after the other. What an operand printed in place reads (see `Plan`) counts
/// too.
pub fn moves(f: &Fun, plan: &Plan, again: &[(usize, Atom)]) -> Vec<Move> {
    let mut left: Vec<(usize, &Atom, Vec<VarId>)> = again.iter().map(|(i, a)| (*i, a, plan.reads(a))).collect();
    let (mut out, mut held) = (vec![], vec![]);
    while !left.is_empty() {
        // Whether a value other than this one and `but` still reads the parameter
        let needed = |k: usize, but: Option<usize>| {
            left.iter().enumerate().any(|(j, (_, _, reads))| j != k && Some(j) != but && reads.contains(&f.params[left[k].0].var))
        };
        if let Some(k) = (0..left.len()).find(|&k| !needed(k, None)) {
            let (i, a, _) = left.remove(k);
            out.push(Move::Set(i, a.clone()));
            continue;
        }
        // One that, once it is computed, lets another be assigned
        let frees = |k: usize| (0..left.len()).any(|j| j != k && !needed(j, Some(k)));
        let k = (0..left.len()).find(|&k| frees(k)).unwrap_or(0);
        let (i, a, _) = left.remove(k);
        out.push(Move::Hold(i, a.clone()));
        held.push(i);
    }
    out.extend(held.into_iter().map(Move::Take));
    out
}
