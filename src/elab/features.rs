//! Features (`feature gnu`, `feature std = | c11 | c17`) and the `#[when(...)]` conditions on rules and alternatives.
//!
//! A configuration gives every feature a value: a boolean feature is 0 (off) or 1 (on), an enumerated feature
//! is the index of its value. Configurations are numbered in mixed radix, the first declared feature most
//! significant, and the generated parsers compute the same number from their `Features` value.

use crate::ast::CondOp;

#[derive(Debug, Clone)]
pub struct FeatureInfo {
    pub name: String,
    /// Values of an enumerated feature, in declaration order; empty for a boolean feature
    pub values: Vec<String>,
}

impl FeatureInfo {
    pub fn is_bool(&self) -> bool {
        self.values.is_empty()
    }
    /// Number of values the feature can take
    pub fn arity(&self) -> usize {
        if self.is_bool() {
            2
        } else {
            self.values.len()
        }
    }
}

/// A resolved `#[when(...)]` condition
#[derive(Debug, Clone, PartialEq)]
pub enum When {
    /// Boolean feature is on
    On(usize),
    /// Enumerated feature compared with the index of one of its values
    Cmp(usize, CondOp, usize),
    All(Vec<When>),
    Any(Vec<When>),
    Not(Box<When>),
}

impl When {
    pub fn eval(&self, config: &[usize]) -> bool {
        match self {
            When::On(f) => config[*f] == 1,
            When::Cmp(f, op, v) => {
                let x = config[*f];
                match op {
                    CondOp::Eq => x == *v,
                    CondOp::Ne => x != *v,
                    CondOp::Lt => x < *v,
                    CondOp::Le => x <= *v,
                    CondOp::Gt => x > *v,
                    CondOp::Ge => x >= *v,
                }
            }
            When::All(xs) => xs.iter().all(|w| w.eval(config)),
            When::Any(xs) => xs.iter().any(|w| w.eval(config)),
            When::Not(w) => !w.eval(config),
        }
    }

    /// Conjunction of two optional conditions
    pub fn and(a: Option<&When>, b: Option<&When>) -> Option<When> {
        match (a, b) {
            (None, None) => None,
            (Some(x), None) | (None, Some(x)) => Some(x.clone()),
            (Some(x), Some(y)) => Some(When::All(vec![x.clone(), y.clone()])),
        }
    }
}

/// Most configurations a spec may have (every one gets its own table)
pub const MAX_CONFIGS: usize = 64;

/// All configurations, in the order of their numbers.
pub fn configs(features: &[FeatureInfo]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![vec![]];
    for f in features {
        let mut next = Vec::with_capacity(out.len() * f.arity());
        for c in &out {
            for v in 0..f.arity() {
                let mut c2 = c.clone();
                c2.push(v);
                next.push(c2);
            }
        }
        out = next;
    }
    out
}

/// A feature assignment for messages: "`gnu` is on", "`std = c17`"
pub fn literal(features: &[FeatureInfo], f: usize, v: usize) -> String {
    let fi = &features[f];
    if fi.is_bool() {
        if v == 1 {
            format!("`{}` is on", fi.name)
        } else {
            format!("`{}` is off", fi.name)
        }
    } else {
        format!("`{} = {}`", fi.name, fi.values[v])
    }
}

/// A feature's value as written in a spec: `gnu`, `!gnu`, `std = c17`
pub fn assignment(features: &[FeatureInfo], f: usize, v: usize) -> String {
    let fi = &features[f];
    if fi.is_bool() {
        if v == 1 {
            fi.name.clone()
        } else {
            format!("!{}", fi.name)
        }
    } else {
        format!("{} = {}", fi.name, fi.values[v])
    }
}

/// Describe a set of configurations (given as a membership vector over `configs`) for a note,
/// or None if it is every configuration.
pub fn describe_set(features: &[FeatureInfo], configs: &[Vec<usize>], member: &[bool]) -> Option<String> {
    if member.iter().all(|&m| m) {
        return None;
    }
    let lits: Vec<(usize, usize)> = (0..features.len()).flat_map(|f| (0..features[f].arity()).map(move |v| (f, v))).collect();
    let matches = |pred: &dyn Fn(&[usize]) -> bool| configs.iter().zip(member).all(|(c, &m)| pred(c) == m);
    // One literal, or a conjunction of two
    for &(f, v) in &lits {
        if matches(&|c| c[f] == v) {
            return Some(format!("only when {}", literal(features, f, v)));
        }
    }
    for (i, &(f, v)) in lits.iter().enumerate() {
        for &(g, w) in &lits[i + 1..] {
            if f != g && matches(&|c| c[f] == v && c[g] == w) {
                return Some(format!("only when {} and {}", literal(features, f, v), literal(features, g, w)));
            }
        }
    }
    let n = member.iter().filter(|&&m| m).count();
    let first = configs.iter().zip(member).find(|(_, &m)| m).map(|(c, _)| c).unwrap();
    let shown: Vec<String> = first.iter().enumerate().map(|(f, &v)| literal(features, f, v)).collect();
    Some(format!("in {} of {} configurations, e.g. when {}", n, configs.len(), shown.join(", ")))
}
