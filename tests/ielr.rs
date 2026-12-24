//! The parse tables (`grammar::ielr`) against canonical LR(1) tables, built here in the plainest way.
//!
//! [`check`] walks both automata together. For every state of the canonical one and the states that
//! stand for it, each token must have the same action, but for tokens that are an error in the
//! canonical state: there the other may still reduce, never shift. So the parsers make the same
//! reductions on every input they accept, and accept the same ones, however long. Running both on
//! all the short words checks the walk itself.

use polyacc::ast::Assoc;
use polyacc::grammar::ielr::Keep;
use polyacc::grammar::lalr::{build, build_as, conflict_diagnostics, describe, Action, ConflictKind, Tables};
use polyacc::grammar::{GSym, Grammar, ProdAction, FIRST_TOKEN, T_EOF};
use polyacc::span::Span;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

type Prec = Option<(usize, Assoc)>;
/// `Err(t)`: terminal t, `Ok(n)`: nonterminal n; and the production's precedence
type Alternative = (Vec<Result<usize, usize>>, Prec);

// ---------------- Grammars ----------------

/// A grammar with terminals 0.. (their precedences) and nonterminals 0.. (their alternatives). The
/// first `starts` nonterminals are start symbols. The parts are copied from a real grammar's.
fn grammar(terms: &[Prec], rules: &[Vec<Alternative>], starts: usize) -> Grammar {
    let out = polyacc::check("g.polyacc", "grammar G\ntoken \"a\"\nstart s\nrule s = \"a\" { () }\n");
    let (mut g, _) = out.grammar.unwrap_or_else(|| panic!("{:?}", out.diags.items));
    let term = g.terminals.pop().unwrap();
    for (i, prec) in terms.iter().enumerate() {
        let mut t = term.clone();
        t.name = ((b'a' + i as u8) as char).to_string();
        t.prec = *prec;
        g.terminals.push(t);
    }
    let aug = g.starts[0].1;
    let (start_nt, start_prod) = (g.nonterms[aug].clone(), g.prods[g.prods_of[aug][0]].clone());
    let (nt, prod) = (g.nonterms[1 - aug].clone(), g.prods[g.prods_of[1 - aug][0]].clone());
    (g.nonterms, g.prods, g.starts) = (vec![], vec![], vec![]);
    for i in 0..rules.len() {
        let mut n = nt.clone();
        n.name = ((b'A' + i as u8) as char).to_string();
        g.nonterms.push(n);
    }
    for i in 0..starts {
        let mut n = start_nt.clone();
        n.name = format!("{}'", g.nonterms[i].name);
        let mut p = start_prod.clone();
        (p.lhs, p.rhs) = (rules.len() + i, vec![GSym::N(i), GSym::T(T_EOF)]);
        g.starts.push((0, rules.len() + i));
        g.nonterms.push(n);
        g.prods.push(p);
    }
    for (i, alts) in rules.iter().enumerate() {
        for (rhs, prec) in alts {
            let mut p = prod.clone();
            p.lhs = i;
            p.rhs = rhs.iter().map(|x| x.map_or_else(|t| GSym::T(FIRST_TOKEN + t), GSym::N)).collect();
            p.prec = *prec;
            g.prods.push(p);
        }
    }
    g.prods_of = vec![vec![]; g.nonterms.len()];
    for (i, p) in g.prods.iter().enumerate() {
        g.prods_of[p.lhs].push(i);
    }
    g.restrict(&[])
}

/// From text: rules `A = a B c | ;`, one letter per symbol, capitals for nonterminals, in order from
/// A. Precedence levels, lowest first, as `(associativity, terminals)`; a production has that of its
/// last terminal that has one.
fn parse_grammar(text: &str, levels: &[(Assoc, &str)], starts: usize) -> Grammar {
    let level = |c: char| levels.iter().position(|l| l.1.contains(c)).map(|i| (i, levels[i].0));
    let last = text.chars().filter(|c| c.is_ascii_lowercase()).max().unwrap();
    let terms: Vec<Prec> = ('a'..=last).map(level).collect();
    let rules: Vec<_> = text
        .split(';')
        .enumerate()
        .map(|(i, r)| {
            let (lhs, alts) = r.split_once('=').unwrap();
            assert_eq!(lhs.trim(), ((b'A' + i as u8) as char).to_string());
            alts.split('|')
                .map(|alt| {
                    let cs: Vec<char> = alt.chars().filter(|c| !c.is_whitespace()).collect();
                    let sym = |c: &char| if c.is_ascii_uppercase() { Ok((*c as u8 - b'A') as usize) } else { Err((*c as u8 - b'a') as usize) };
                    (cs.iter().map(sym).collect(), cs.iter().rev().filter(|c| c.is_ascii_lowercase()).find_map(|&c| level(c)))
                })
                .collect()
        })
        .collect();
    grammar(&terms, &rules, starts)
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 16) % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

fn random(r: &mut Rng, with_prec: bool) -> Grammar {
    let (nt, nn) = (2 + r.below(4), 2 + r.below(4));
    let levels: Vec<Assoc> = (0..3).map(|_| [Assoc::Left, Assoc::Right, Assoc::Nonassoc][r.below(3)]).collect();
    let prec = |r: &mut Rng| {
        (with_prec && r.chance(65)).then(|| {
            let l = r.below(3);
            (l, levels[l])
        })
    };
    let terms: Vec<Prec> = (0..nt).map(|_| prec(r)).collect();
    let empty = [0, 5, 25][r.below(3)];
    let rules: Vec<Vec<_>> = (0..nn)
        .map(|i| {
            // Half of the grammars have a first rule that uses the others in several contexts
            let wide = i == 0 && r.chance(50);
            let mut alts: Vec<Alternative> = Vec::new();
            for _ in 0..if wide { 3 + r.below(3) } else { 1 + r.below(3) } {
                let rhs: Vec<_> = if wide {
                    vec![Err(r.below(nt)), Ok(1 + r.below(nn - 1)), Err(r.below(nt))]
                } else {
                    let len = if r.chance(empty) { 0 } else { 1 + r.below(3) };
                    (0..len).map(|_| if r.chance(45) { Ok(r.below(nn)) } else { Err(r.below(nt)) }).collect()
                };
                if !alts.iter().any(|a| a.0 == rhs) {
                    let own = rhs.iter().rev().find_map(|x| x.err()).and_then(|t| terms[t]);
                    let p = if r.chance(20) { prec(r) } else { own };
                    alts.push((rhs, p));
                }
            }
            alts
        })
        .collect();
    grammar(&terms, &rules, 1 + r.below(2).min(nn - 2))
}

// ---------------- Canonical LR(1) ----------------

type Item = (usize, usize);

/// What a state does on a token: whether it shifts, and its reductions
#[derive(Debug, Default, Clone, PartialEq)]
struct Todo {
    shift: bool,
    reduce: Vec<usize>,
}

struct Canonical {
    /// Kernel items with their lookaheads
    kernels: Vec<BTreeMap<Item, BTreeSet<usize>>>,
    trans: Vec<BTreeMap<GSym, usize>>,
    /// By token; the reductions in the order the generator takes them
    todo: Vec<BTreeMap<usize, Todo>>,
}

/// Whether the symbols can be empty, and the tokens they can start with
fn first(g: &Grammar, syms: &[GSym]) -> (bool, BTreeSet<usize>) {
    // Straight from the definition: expand the first symbol until nothing is new
    let mut empty: BTreeSet<usize> = BTreeSet::new();
    loop {
        let more: BTreeSet<usize> = g.live_prods().filter(|&p| g.prods[p].rhs.iter().all(|x| matches!(x, GSym::N(n) if empty.contains(n)))).map(|p| g.prods[p].lhs).collect();
        if more == empty {
            break;
        }
        empty = more;
    }
    let (mut out, mut seen, mut todo) = (BTreeSet::new(), HashSet::new(), vec![syms.to_vec()]);
    let mut nothing = false;
    while let Some(w) = todo.pop() {
        let Some(&x) = w.first() else {
            nothing = true;
            continue;
        };
        match x {
            GSym::T(t) => {
                out.insert(t);
            }
            GSym::N(n) => {
                if empty.contains(&n) {
                    todo.push(w[1..].to_vec());
                }
                if seen.insert(n) {
                    // (what follows does not matter: that is the case above)
                    todo.extend(g.prods_of[n].iter().filter(|&&p| !g.prods[p].rhs.is_empty()).map(|&p| {
                        let mut v = g.prods[p].rhs.clone();
                        v.push(GSym::T(usize::MAX));
                        v
                    }));
                }
            }
        }
    }
    out.remove(&usize::MAX);
    (nothing, out)
}

/// None if there are more than `max` states
fn canonical(g: &Grammar, max: usize) -> Option<Canonical> {
    let mut firsts: HashMap<Item, (bool, BTreeSet<usize>)> = HashMap::new();
    let mut c = Canonical { kernels: vec![], trans: vec![], todo: vec![] };
    let mut ids: HashMap<BTreeMap<Item, BTreeSet<usize>>, usize> = HashMap::new();
    for &(_, s) in &g.starts {
        let k = BTreeMap::from([((g.prods_of[s][0], 0), BTreeSet::new())]);
        ids.insert(k.clone(), c.kernels.len());
        c.kernels.push(k);
    }
    let mut i = 0;
    while i < c.kernels.len() {
        if c.kernels.len() > max {
            return None;
        }
        // Closure; the order of the items is that of the generator: kernel, then breadth-first
        let mut order: Vec<Item> = c.kernels[i].keys().copied().collect();
        let mut j = 0;
        while j < order.len() {
            let (p, d) = order[j];
            if let Some(GSym::N(n)) = g.prods[p].rhs.get(d) {
                let new: Vec<Item> = g.prods_of[*n].iter().map(|&q| (q, 0)).filter(|x| !order.contains(x)).collect();
                order.extend(new);
            }
            j += 1;
        }
        let mut items = c.kernels[i].clone();
        loop {
            let mut changed = false;
            for &(p, d) in &order {
                let Some(&GSym::N(n)) = g.prods[p].rhs.get(d) else { continue };
                let (empty, mut la) = firsts.entry((p, d + 1)).or_insert_with(|| first(g, &g.prods[p].rhs[d + 1..])).clone();
                if empty {
                    la.extend(items.get(&(p, d)).into_iter().flatten());
                }
                for &q in &g.prods_of[n] {
                    let set = items.entry((q, 0)).or_default();
                    let before = set.len();
                    set.extend(&la);
                    changed |= set.len() != before;
                }
            }
            if !changed {
                break;
            }
        }
        let mut next: BTreeMap<GSym, BTreeMap<Item, BTreeSet<usize>>> = BTreeMap::new();
        let mut todo: BTreeMap<usize, Todo> = BTreeMap::new();
        for &(p, d) in &order {
            match g.prods[p].rhs.get(d) {
                Some(&x) => {
                    next.entry(x).or_default().insert((p, d + 1), items[&(p, d)].clone());
                    if let GSym::T(t) = x {
                        todo.entry(t).or_default().shift = true;
                    }
                }
                None if g.prods[p].action == ProdAction::Accept => {}
                None => {
                    for &t in &items[&(p, d)] {
                        todo.entry(t).or_default().reduce.push(p);
                    }
                }
            }
        }
        let mut trans = BTreeMap::new();
        for (x, k) in next {
            let id = *ids.entry(k.clone()).or_insert_with(|| {
                c.kernels.push(k);
                c.kernels.len() - 1
            });
            trans.insert(x, id);
        }
        c.trans.push(trans);
        c.todo.push(todo);
        i += 1;
    }
    Some(c)
}

/// What a table does on a token. The shift is `usize::MAX` among the losers and conflicts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Done {
    /// None: an error
    action: Option<usize>,
    /// What a GLR parser performs as well
    extra: BTreeSet<usize>,
    /// Pairs of actions that no precedence decided between, with the smaller first
    conflicts: BTreeSet<(usize, usize)>,
}

const SHIFT: usize = usize::MAX;

/// The rules of yacc for conflicts, as DESIGN.md §4.1 has them
fn decide(g: &Grammar, t: usize, todo: &Todo) -> Done {
    let mut d = Done { action: todo.shift.then_some(SHIFT), ..Default::default() };
    for &p in &todo.reduce {
        match d.action {
            None => d.action = Some(p),
            Some(SHIFT) => match (g.prods[p].prec, g.terminals[t].prec) {
                (Some((a, _)), Some((b, _))) if a < b => {}
                (Some((a, _)), Some((b, _))) if a > b => d.action = Some(p),
                (Some(_), Some((_, Assoc::Left))) => d.action = Some(p),
                (Some(_), Some((_, Assoc::Right))) => {}
                (Some(_), Some((_, Assoc::Nonassoc))) => {
                    d.action = None;
                    return d;
                }
                _ => {
                    d.extra.insert(p);
                    d.conflicts.insert((p, SHIFT));
                }
            },
            Some(q) => {
                d.action = Some(p.min(q));
                d.extra.insert(p.max(q));
                d.conflicts.insert((p.min(q), p.max(q)));
            }
        }
    }
    d
}

/// The same, read from the generator's tables
fn done(t: &Tables, conflicts: &HashMap<(usize, usize), BTreeSet<(usize, usize)>>, s: usize, k: usize) -> Done {
    let code = |a: &Action| if let Action::Reduce(p) = a { *p } else { SHIFT };
    Done {
        action: t.action[s].get(&k).map(code),
        extra: t.extra.get(&(s, k)).into_iter().flatten().map(code).collect(),
        conflicts: conflicts.get(&(s, k)).cloned().unwrap_or_default(),
    }
}

fn conflicts(t: &Tables) -> HashMap<(usize, usize), BTreeSet<(usize, usize)>> {
    let mut out: HashMap<_, BTreeSet<_>> = HashMap::new();
    for c in &t.conflicts {
        out.entry((c.state, c.terminal)).or_default().insert(match c.kind {
            ConflictKind::ShiftReduce { prod } => (prod, SHIFT),
            ConflictKind::ReduceReduce { chosen, other } => (chosen, other),
        });
    }
    out
}

/// Whether `t` does what canonical LR(1) tables do. Returns the first difference.
fn check(g: &Grammar, c: &Canonical, t: &Tables, keep: Keep) -> Result<(), String> {
    let found = conflicts(t);
    // For each state of `t` and token: the conflicts of the canonical states that it stands for
    let mut real: HashMap<(usize, usize), BTreeSet<(usize, usize)>> = HashMap::new();
    // Tokens where a canonical state has a reduce/reduce conflict
    let mut reduce_reduce: HashSet<(usize, usize)> = HashSet::new();
    let mut seen: HashSet<(usize, usize)> = (0..g.starts.len()).map(|i| (i, t.start_states[i])).collect();
    let mut todo: Vec<(usize, usize)> = seen.iter().copied().collect();
    let mut reached: HashSet<usize> = HashSet::new();
    while let Some((a, b)) = todo.pop() {
        reached.insert(b);
        if !c.kernels[a].keys().eq(t.states[b].kernel.iter()) {
            return Err(format!("state {} has other items than {:?}", b, c.kernels[a]));
        }
        if !c.trans[a].keys().eq(t.states[b].trans.keys()) {
            return Err(format!("state {} has other transitions", b));
        }
        for k in 0..g.terminals.len() {
            let got = done(t, &found, b, k);
            let Some(x) = c.todo[a].get(&k) else {
                if got.action == Some(SHIFT) {
                    return Err(format!("state {} shifts {}, an error", b, k));
                }
                continue;
            };
            let want = decide(g, k, x);
            let same = match keep {
                Keep::Action => got.action == want.action,
                // The same of its own actions; those it does not have die
                Keep::Survivors => x.reduce.iter().copied().chain(x.shift.then_some(SHIFT)).all(|p| {
                    let lives = |d: &Done| d.action == Some(p) || d.extra.contains(&p);
                    lives(&got) == lives(&want)
                }),
            };
            if !same {
                return Err(format!("state {} on {}: {:?}, not {:?}", b, k, got, want));
            }
            if want.conflicts.iter().any(|x| x.1 != SHIFT) {
                reduce_reduce.insert((b, k));
            }
            real.entry((b, k)).or_default().extend(want.conflicts);
        }
        for (x, &to) in &c.trans[a] {
            let next = (to, t.states[b].trans[x]);
            if seen.insert(next) {
                todo.push(next);
            }
        }
    }
    if reached.len() != t.states.len() {
        return Err("unreachable states".into());
    }
    if keep == Keep::Action {
        // The conflicts are the canonical ones. (With a reduce/reduce conflict, an error in any
        // case, the losers may be more: they are compared with the winner only.)
        for key in found.keys().chain(real.keys()) {
            let (a, b) = (found.get(key).cloned().unwrap_or_default(), real.get(key).cloned().unwrap_or_default());
            if a != b && !reduce_reduce.contains(key) {
                return Err(format!("state {} on {}: conflicts {:?}, not {:?}", key.0, key.1, a, b));
            }
        }
    }
    Ok(())
}

// ---------------- Parsing ----------------

#[derive(Debug, PartialEq)]
enum Parse {
    /// The reductions
    Accepted(Vec<usize>),
    /// At this token
    Error(usize),
    /// A cycle
    Endless,
}

/// An LR parser on `act(state, token)` (a production, or SHIFT) and `go(state, symbol)`
fn parse(g: &Grammar, start: usize, word: &[usize], act: &dyn Fn(usize, usize) -> Option<usize>, go: &dyn Fn(usize, GSym) -> usize) -> Parse {
    let mut stack = vec![start];
    let mut done = vec![];
    let mut i = 0;
    for _ in 0..500 {
        let s = *stack.last().unwrap();
        let k = *word.get(i).unwrap_or(&T_EOF);
        match act(s, k) {
            None => return Parse::Error(i),
            Some(SHIFT) if k == T_EOF => return Parse::Accepted(done),
            Some(SHIFT) => {
                stack.push(go(s, GSym::T(k)));
                i += 1;
            }
            Some(p) => {
                stack.truncate(stack.len() - g.prods[p].rhs.len());
                stack.push(go(*stack.last().unwrap(), GSym::N(g.prods[p].lhs)));
                done.push(p);
            }
        }
    }
    Parse::Endless
}

/// All the derivations a GLR parser finds: every action on every stack
fn parse_all(g: &Grammar, start: usize, word: &[usize], acts: &dyn Fn(usize, usize) -> Vec<usize>, go: &dyn Fn(usize, GSym) -> usize) -> Option<BTreeSet<Vec<usize>>> {
    let mut out = BTreeSet::new();
    let mut todo = vec![(vec![start], 0, vec![])];
    let mut steps = 0;
    while let Some((stack, i, done)) = todo.pop() {
        steps += 1;
        // Hidden left recursion has no end either
        if steps > 2_000 || stack.len() > 100 {
            return None;
        }
        let s = *stack.last().unwrap();
        let k = *word.get(i).unwrap_or(&T_EOF);
        for a in acts(s, k) {
            let (mut stack, mut done) = (stack.clone(), done.clone());
            if a != SHIFT {
                stack.truncate(stack.len() - g.prods[a].rhs.len());
                stack.push(go(*stack.last().unwrap(), GSym::N(g.prods[a].lhs)));
                done.push(a);
                todo.push((stack, i, done));
            } else if k == T_EOF {
                out.insert(done);
            } else {
                stack.push(go(s, GSym::T(k)));
                todo.push((stack, i + 1, done));
            }
        }
    }
    Some(out)
}

/// Every word of at most `max` tokens, fewer if there would be more than `limit` words
fn words(g: &Grammar, max: usize, limit: usize) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![vec![]];
    let mut from = 0;
    for _ in 0..max {
        let to = out.len();
        if to + (to - from) * (g.terminals.len() - FIRST_TOKEN) > limit {
            break;
        }
        for i in from..to {
            for t in FIRST_TOKEN..g.terminals.len() {
                let mut w = out[i].clone();
                w.push(t);
                out.push(w);
            }
        }
        from = to;
    }
    out
}

/// Parse the words from every start symbol with both tables. Returns how many were accepted.
fn compare_words(g: &Grammar, c: &Canonical, t: &Tables, words: &[Vec<usize>]) -> usize {
    let decided: Vec<BTreeMap<usize, Option<usize>>> = c.todo.iter().map(|r| r.iter().map(|(&k, x)| (k, decide(g, k, x).action)).collect()).collect();
    let mut accepted = 0;
    for start in 0..g.starts.len() {
        for w in words {
            let want = parse(g, start, w, &|s, k| decided[s].get(&k).copied().flatten(), &|s, x| c.trans[s][&x]);
            let act = |s: usize, k: usize| t.action[s].get(&k).map(|a| if let Action::Reduce(p) = a { *p } else { SHIFT });
            let got = parse(g, t.start_states[start], w, &act, &|s, x| t.states[s].trans[&x]);
            assert!(got == want || matches!((&got, &want), (Parse::Endless, Parse::Error(_))), "{}\n{:?}: {:?}, not {:?}", show(g), w, got, want);
            accepted += matches!(got, Parse::Accepted(_)) as usize;
        }
    }
    accepted
}

/// The same for GLR parsers. Also returns how many words had too many stacks to compare.
fn compare_words_glr(g: &Grammar, c: &Canonical, t: &Tables, words: &[Vec<usize>]) -> (usize, usize) {
    let list = |d: Done| -> Vec<usize> { d.action.into_iter().chain(d.extra).collect() };
    let found = conflicts(t);
    let (mut accepted, mut skipped) = (0, 0);
    for start in 0..g.starts.len() {
        for w in words {
            let want = parse_all(g, start, w, &|s, k| c.todo[s].get(&k).map_or(vec![], |x| list(decide(g, k, x))), &|s, x| c.trans[s][&x]);
            let got = parse_all(g, t.start_states[start], w, &|s, k| list(done(t, &found, s, k)), &|s, x| t.states[s].trans[&x]);
            if let (Some(got), Some(want)) = (got, want) {
                assert_eq!(got, want, "{}\n{:?}", show(g), w);
                accepted += !got.is_empty() as usize;
            } else {
                skipped += 1;
            }
        }
    }
    (accepted, skipped)
}

fn show(g: &Grammar) -> String {
    let mut out = String::new();
    for (i, t) in g.terminals.iter().enumerate() {
        out += &format!("{} {} {:?}\n", i, t.name, t.prec);
    }
    for p in g.live_prods() {
        out += &format!("{}: {} {:?}\n", p, g.show_prod(p, None), g.prods[p].prec);
    }
    out
}

fn word(g: &Grammar, w: &str) -> Vec<usize> {
    w.chars().map(|c| g.terminals.iter().position(|t| t.name == c.to_string()).unwrap()).collect()
}

fn accepts(g: &Grammar, t: &Tables, start: usize, w: &str) -> bool {
    let act = |s: usize, k: usize| t.action[s].get(&k).map(|a| if let Action::Reduce(p) = a { *p } else { SHIFT });
    matches!(parse(g, t.start_states[start], &word(g, w), &act, &|s, x| t.states[s].trans[&x]), Parse::Accepted(_))
}

// ---------------- Tests ----------------

/// Random grammars: the tables do what canonical LR(1) tables do, and have the LALR tables' states
/// if those do too.
fn random_grammars(seed: u64, count: usize, with_prec: bool, keep: Keep) {
    let mut r = Rng(seed);
    let mut compared = 0;
    let (mut checked, mut lalr_wrong, mut split, mut accepted, mut starts, mut conflicted, mut nullable, mut smaller) = (0, 0, 0, 0, 0, 0, 0, 0);
    for _ in 0..count * 3 {
        if checked == count {
            break;
        }
        let g = random(&mut r, with_prec);
        if g.starts.iter().any(|&(_, s)| g.prods_of[s].is_empty()) || (keep == Keep::Survivors && !g.cycles().is_empty()) {
            continue;
        }
        let Some(c) = canonical(&g, 400) else { continue };
        checked += 1;
        starts += (g.starts.len() > 1) as usize;
        nullable += g.live_prods().any(|p| g.prods[p].rhs.is_empty()) as usize;
        let t = build_as(&g, Some(keep));
        if let Err(e) = check(&g, &c, &t, keep) {
            panic!("{}{}", show(&g), e);
        }
        conflicted += !t.conflicts.is_empty() as usize;
        assert!(t.states.len() <= c.kernels.len(), "{}", show(&g));
        smaller += (t.states.len() < c.kernels.len()) as usize;
        let lalr = build_as(&g, None);
        if check(&g, &c, &lalr, keep).is_ok() {
            assert_eq!(t.states.len(), lalr.states.len(), "split for nothing:\n{}", show(&g));
        } else {
            lalr_wrong += 1;
            assert!(t.states.len() > lalr.states.len());
        }
        split += (t.states.len() > lalr.states.len()) as usize;
        let words = words(&g, 7, if keep == Keep::Action { 1500 } else { 150 });
        compared += words.len() * g.starts.len();
        accepted += match keep {
            Keep::Action => compare_words(&g, &c, &t, &words),
            Keep::Survivors => {
                let (n, skipped) = compare_words_glr(&g, &c, &t, &words);
                compared -= skipped;
                n
            }
        };
    }
    println!("{checked} grammars: LALR wrong for {lalr_wrong}, {split} split, {smaller} smaller than canonical, {conflicted} with conflicts, {starts} with several starts, {nullable} with empty rules; {accepted} of {compared} words accepted");
    assert_eq!(checked, count);
    assert!(compared > count * 50, "{}", compared);
    // The grammars must be worth checking
    if with_prec || keep == Keep::Action {
        assert!(lalr_wrong > count / 100, "{}", lalr_wrong);
    }
    for (what, n) in [("conflicts", conflicted), ("starts", starts), ("empty rules", nullable), ("smaller", smaller), ("words", accepted)] {
        assert!(n > count / 5, "{}: {}", what, n);
    }
}

#[test]
fn random_without_precedence() {
    random_grammars(0x9E3779B97F4A7C15, 5000, false, Keep::Action);
}

#[test]
fn random_with_precedence() {
    random_grammars(0xD1B54A32D192ED03, 5000, true, Keep::Action);
}

#[test]
fn random_glr() {
    random_grammars(0xA0761D6478BD642F, 1500, true, Keep::Survivors);
}

/// The grammar's LR(1) tables are right, and larger than the LALR tables, which are wrong.
fn needs_split(text: &str, levels: &[(Assoc, &str)], starts: usize) -> (Grammar, Tables, Tables) {
    let g = parse_grammar(text, levels, starts);
    let c = canonical(&g, 10_000).unwrap();
    let (t, lalr) = (build(&g), build_as(&g, None));
    check(&g, &c, &t, Keep::Action).unwrap();
    assert!(check(&g, &c, &lalr, Keep::Action).is_err());
    assert!(lalr.states.len() < t.states.len() && t.states.len() <= c.kernels.len());
    compare_words(&g, &c, &t, &words(&g, 8, 20_000));
    (g, t, lalr)
}

#[test]
fn lr1_but_not_lalr1() {
    // Dragon Book, example 4.58: `d` after `e` (here c) in two contexts
    let (g, t, lalr) = needs_split("A = aBd | bCd | aCe | bBe; B = c; C = c", &[], 1);
    assert!(t.conflicts.is_empty() && !lalr.conflicts.is_empty());
    assert_eq!(t.states.len(), lalr.states.len() + 1);
    for w in ["acd", "bcd", "ace", "bce"] {
        assert!(accepts(&g, &t, 0, w), "{}", w);
    }
    // The difference is found some states later, so those between (after x, y and c) are split too
    let (_, t, lalr) = needs_split("A = aBd | bCd | aCe | bBe; B = xyD; C = xyE; D = c; E = c", &[], 1);
    assert!(t.conflicts.is_empty());
    assert_eq!(t.states.len(), lalr.states.len() + 3);
    // With empty rules: the reductions are of nothing
    let (_, t, _) = needs_split("A = aBd | bCd | aCe | bBe; B = xD; C = xE; D = ; E = ", &[], 1);
    assert!(t.conflicts.is_empty());
    // Two start symbols
    let (g, t, _) = needs_split("A = Cd | De; B = Dd | Ce; C = c; D = c", &[], 2);
    assert!(t.conflicts.is_empty());
    assert!(accepts(&g, &t, 0, "cd") && accepts(&g, &t, 1, "cd") && accepts(&g, &t, 0, "ce") && accepts(&g, &t, 1, "ce"));
}

#[test]
fn precedence_in_one_context() {
    // From the IELR paper: `a` binds to the left where both actions are possible, which they are
    // only between two `a`. LALR also reduces between two `b`, and so does Pager's weak
    // compatibility, which finds no new conflict and merges.
    let (g, t, lalr) = needs_split("A = aBa | bBb; B = a | aa", &[(Assoc::Left, "a")], 1);
    assert!(t.conflicts.is_empty() && lalr.conflicts.is_empty(), "no table reports anything");
    for (w, ours, theirs) in [("aaa", true, true), ("aaaa", false, false), ("bab", true, true), ("baab", true, false)] {
        assert_eq!((accepts(&g, &t, 0, w), accepts(&g, &lalr, 0, w)), (ours, theirs), "{}", w);
    }
    // The same with `nonassoc`: `aaa` and `aaaa` are errors, `baab` is not
    let (g, t, _) = needs_split("A = aBa | bBb; B = a | aa", &[(Assoc::Nonassoc, "a")], 1);
    for (w, ours) in [("aaa", false), ("aaaa", false), ("bab", true), ("baab", true)] {
        assert_eq!(accepts(&g, &t, 0, w), ours, "{}", w);
    }
    // With `right` the shift wins everywhere, so nothing is split
    let g = parse_grammar("A = aBa | bBb; B = a | aa", &[(Assoc::Right, "a")], 1);
    assert_eq!(build(&g).states.len(), build_as(&g, None).states.len());
}

#[test]
fn real_conflicts() {
    // The conflict of example 4.58 with `acd` read in both ways: one conflict, not on `e`
    let g = parse_grammar("A = aBd | aCd | bCd | aCe | bBe; B = c; C = c", &[], 1);
    let c = canonical(&g, 1000).unwrap();
    let t = build(&g);
    check(&g, &c, &t, Keep::Action).unwrap();
    assert_eq!(t.conflicts.len(), 1);
    // A dangling else, and contexts that must be told apart: only the first is a conflict
    let g = parse_grammar("A = aBd | bCd | aCe | bBe; B = xDE; C = xDF; D = iD | iDhD | s; E = ; F = ", &[], 1);
    let c = canonical(&g, 1000).unwrap();
    let t = build(&g);
    check(&g, &c, &t, Keep::Action).unwrap();
    let report = |t: &Tables| conflict_diagnostics(&g, t, Span::default(), false, true);
    assert_eq!(report(&t).len(), 1);
    assert_eq!(report(&build_as(&g, None)).len(), 2);
}

#[test]
fn conflict_of_two_copies_is_reported_once() {
    // The state after c is split for the sake of B and C on d and e; both copies have the conflict
    // on h, between B h and D
    let g = parse_grammar("A = aBd | bCd | aCe | bBe | aBh | bBh | aDg | bDg; B = c; C = c; D = ch", &[], 1);
    let c = canonical(&g, 1000).unwrap();
    let t = build(&g);
    check(&g, &c, &t, Keep::Action).unwrap();
    assert_eq!(t.conflicts.len(), 2);
    assert_ne!(t.conflicts[0].state, t.conflicts[1].state);
    assert_eq!(t.originals()[t.conflicts[1].state], t.conflicts[0].state);
    let mark = format!("state {} (split from state {}", t.conflicts[1].state, t.conflicts[0].state);
    assert!(describe(&g, &t).contains(&mark));
    assert!(polyacc::grammar::dot::lr(&g, &t, None, 0).contains(&mark));
    let report = conflict_diagnostics(&g, &t, Span::default(), false, true);
    assert_eq!(report.len(), 1, "{:?}", report);
    assert!(report[0].message.starts_with("shift/reduce conflict on `h`"), "{:?}", report);
}

#[test]
fn glr_keeps_what_precedence_leaves() {
    // LALR lets `left` remove the shift that `baab` needs, in a GLR parser too
    let g = parse_grammar("A = aBa | bBb; B = a | aa", &[(Assoc::Left, "a")], 1);
    let c = canonical(&g, 1000).unwrap();
    let t = build_as(&g, Some(Keep::Survivors));
    check(&g, &c, &t, Keep::Survivors).unwrap();
    assert!(check(&g, &c, &build_as(&g, None), Keep::Survivors).is_err());
    compare_words_glr(&g, &c, &t, &words(&g, 5, 500));
    // Without precedences nothing is split: both readings are tried, and one dies
    let g = parse_grammar("A = aBd | bCd | aCe | bBe; B = c; C = c", &[], 1);
    let t = build_as(&g, Some(Keep::Survivors));
    assert_eq!(t.states.len(), build_as(&g, None).states.len());
    check(&g, &canonical(&g, 1000).unwrap(), &t, Keep::Survivors).unwrap();
}

/// The tables of the repository's specs against canonical LR(1), up to a number of states (not
/// tests/fmt: its spec has every syntax form, some of which exclude each other)
#[test]
fn specs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut n = 0;
    for dir in ["examples/calc", "examples/c", "examples/cpp17", "tests/cross", "tests/python", "tests/run", "tests/ocaml", "tests/c", "tests/ts"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_none_or(|e| e != "polyacc") {
                continue;
            }
            let out = polyacc::check(&path.to_string_lossy(), &std::fs::read_to_string(&path).unwrap());
            let keep = if out.checked.as_ref().unwrap().glr { Keep::Survivors } else { Keep::Action };
            for (g, t) in &out.grammar.unwrap().1.tables {
                let Some(c) = canonical(g, 1500) else { continue };
                check(g, &c, t, keep).unwrap_or_else(|e| panic!("{}: {}", path.display(), e));
                n += 1;
            }
        }
    }
    assert!(n >= 40, "{}", n);
}
