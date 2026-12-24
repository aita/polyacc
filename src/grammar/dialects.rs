//! What tells a parser that an input is of another dialect (docs/DESIGN.md §7.7): the conditions of
//! productions, tokens and skips, and the configurations to try after a syntax error.

use super::{GSym, Grammar, Variants};
use crate::elab::contexts::{LexDecl, Step};
use crate::elab::features::{FeatureInfo, When};
use crate::elab::{Checked, LexTarget};
use std::collections::HashMap;

/// At most this many other configurations are tried
pub const MAX_TRIES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Condition {
    /// What needs it, as messages call it: a token, or a construct with a `#[name]` ("": nothing to say)
    pub what: String,
    /// `std >= c99` ("": the condition of something else is to blame)
    pub text: String,
    /// The configurations where it holds
    pub holds: Vec<bool>,
}

#[derive(Clone, Debug)]
pub struct Dialects {
    /// The first one always holds
    pub conditions: Vec<Condition>,
    /// The condition of each production itself: where it fails, the input needs another dialect, unless
    /// the text can be read as the same symbol in another way
    pub prod_when: Vec<usize>,
    /// Where each production is in the grammar: also those of its symbols are
    pub prod_live: Vec<usize>,
    pub term_when: Vec<usize>,
    /// The condition of each declaration `Checked::lex` that is a skip, else 0
    pub skip_when: Vec<usize>,
    /// For each configuration, the others to try, the nearest first
    pub tries: Vec<Vec<usize>>,
}

/// How far a configuration is from another: features set back (off, or to an earlier value), booleans turned on,
/// and steps to later values
fn distance(fs: &[FeatureInfo], from: &[usize], to: &[usize]) -> (usize, usize, usize) {
    let (mut back, mut on, mut later) = (0, 0, 0);
    for (f, (&a, &b)) in fs.iter().zip(from.iter().zip(to)) {
        if a == b {
            continue;
        }
        if f.is_bool() {
            on += b;
            back += a;
            continue;
        }
        let order = f.declared();
        let at = |v| order.iter().position(|&x| x == v).unwrap();
        if at(b) > at(a) {
            later += at(b) - at(a);
        } else {
            back += 1;
            later += at(a) - at(b);
        }
    }
    (back, on, later)
}

/// None if all configurations have the same language
pub fn dialects(c: &Checked, g: &Grammar, v: &Variants) -> Option<Dialects> {
    let lexer = |k: usize| c.lexer_by_config.get(k).copied().unwrap_or(0);
    let same = |a: usize, b: usize| v.by_config[a] == v.by_config[b] && lexer(a) == lexer(b);
    let n = v.configs.len();
    if c.lexers.is_empty() || (1..n).all(|k| same(0, k)) {
        return None;
    }
    let mut conditions = vec![Condition { what: String::new(), text: String::new(), holds: vec![true; n] }];
    let mut number: HashMap<Condition, usize> = HashMap::new();
    let mut add = |x: Condition| {
        if x.holds.iter().all(|&h| h) {
            return 0;
        }
        *number.entry(x.clone()).or_insert_with(|| {
            conditions.push(x);
            conditions.len() - 1
        })
    };
    let holds = |w: &When| v.configs.iter().map(|cfg| w.eval(cfg)).collect::<Vec<_>>();
    // Of each production, by configuration
    let mut live = vec![vec![false; n]; g.prods.len()];
    for (k, &t) in v.by_config.iter().enumerate() {
        // (A list of what no rule of the configuration uses has productions all the same)
        let (rg, tables) = &v.tables[t];
        let mut used = vec![false; g.nonterms.len()];
        tables.goto.iter().flatten().for_each(|x| used[*x.0] = true);
        for p in rg.live_prods() {
            live[p][k] = used[g.prods[p].lhs];
        }
    }
    let mut twins: HashMap<(usize, &[GSym]), Vec<usize>> = HashMap::new();
    for (p, pr) in g.prods.iter().enumerate() {
        twins.entry((pr.lhs, &pr.rhs)).or_default().push(p);
    }
    let prod_live = live.iter().map(|l| add(Condition { what: String::new(), text: String::new(), holds: l.clone() })).collect();
    let prod_when = g
        .prods
        .iter()
        .map(|pr| {
            let Some(w) = &pr.when else { return 0 };
            // Where another alternative says the same, only the action differs
            let twins = &twins[&(pr.lhs, &pr.rhs[..])];
            let holds = holds(w).iter().enumerate().map(|(k, &h)| h || twins.iter().any(|&q| live[q][k])).collect();
            let what = pr.construct.clone().unwrap_or_default();
            add(Condition { what, text: w.show(&c.features), holds })
        })
        .collect();
    let term_when = g
        .terminals
        .iter()
        .map(|t| t.when.as_ref().map_or(0, |w| add(Condition { what: t.shown().to_string(), text: w.show(&c.features), holds: holds(w) })))
        .collect();
    // Of a skip, what messages call it is its name, or that of the lexical context that it enters
    let skip = |d: &LexDecl| {
        let LexTarget::Skip(kept) = d.target else { return 0 };
        let Some(w) = &d.when else { return 0 };
        let entered = if let Step::Enter(x) = d.step { c.contexts[x].display.clone() } else { None };
        let what = kept.map(|k| c.kept[k].clone()).or(entered).unwrap_or_default();
        add(Condition { what, text: w.show(&c.features), holds: holds(w) })
    };
    let skip_when = c.lex.iter().map(skip).collect();
    let tries = (0..n)
        .map(|k| {
            let mut others: Vec<usize> = (0..n).filter(|&o| !same(k, o)).collect();
            others.sort_by_key(|&o| (distance(&c.features, &v.configs[k], &v.configs[o]), o));
            let mut out: Vec<usize> = Vec::new();
            for o in others {
                if out.len() < MAX_TRIES && !out.iter().any(|&x| same(x, o)) {
                    out.push(o);
                }
            }
            out
        })
        .collect();
    Some(Dialects { conditions, prod_when, prod_live, term_when, skip_when, tries })
}

impl When {
    /// The condition as a spec writes it
    pub fn show(&self, fs: &[FeatureInfo]) -> String {
        let inner = |w: &When, all: bool| match w {
            When::Any(_) if all => format!("({})", w.show(fs)),
            w => w.show(fs),
        };
        match self {
            When::On(f) => fs[*f].name.clone(),
            When::In(_, _, text) => text.clone(),
            When::All(ws) => ws.iter().map(|w| inner(w, true)).collect::<Vec<_>>().join(" && "),
            When::Any(ws) => ws.iter().map(|w| inner(w, false)).collect::<Vec<_>>().join(" || "),
            When::Not(w) => match &**w {
                When::On(_) => format!("!{}", w.show(fs)),
                w => format!("!({})", w.show(fs)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elab::features;

    #[test]
    fn nearest_first() {
        let std = FeatureInfo { name: "std".into(), values: vec!["c17".into(), "c89".into(), "c99".into(), "c23".into()], default: 2 };
        let gnu = FeatureInfo { name: "gnu".into(), values: vec![], default: 0 };
        let fs = [std, gnu];
        let all = features::configs(&fs);
        let mut from_c99 = all.clone();
        from_c99.sort_by_key(|c| distance(&fs, &[2, 0], c));
        let names: Vec<String> = from_c99.iter().map(|c| format!("{}{}", if c[1] == 1 { "gnu " } else { "" }, fs[0].values[c[0]])).collect();
        assert_eq!(names, ["c99", "c17", "c23", "gnu c99", "gnu c17", "gnu c23", "c89", "gnu c89"]);
        let w = When::All(vec![When::Any(vec![When::On(1), When::compare(&fs, 0, crate::ast::CondOp::Ge, 2)]), When::Not(Box::new(When::On(1)))]);
        assert_eq!(w.show(&fs), "(gnu || std >= c99) && !gnu");
    }
}
