//! Tests of the parse tables by what they do: the language they accept, the parse trees, the
//! conflicts. They say nothing about the states, so they hold for any construction. What depends on
//! its strength is behind [`LR1`]; for random small grammars, the tables are compared with a plain
//! canonical LR(1) construction and with the grammar itself.

use super::chains;
use super::lalr::{self, Action, ConflictKind, Tables};
use super::{GSym, Grammar, Nonterm, NontermKind, Prec, ProdAction, Production, Terminal, FIRST_TOKEN, T_EOF};
use crate::ast::Assoc;
use crate::elab::types::Ty;
use crate::span::Span;
use std::collections::{BTreeMap, BTreeSet};

/// Whether the construction has the strength of LR(1): no conflicts but those of the canonical
/// tables. An LALR(1) construction has more, from merging states (`lr1_not_lalr`). When the
/// construction is replaced, set this to true: the tests then demand it.
const LR1: bool = true;

/// A grammar from `s -> a s b | ; t -> c`: one letter per symbol, a rule's name on its left, and
/// all else terminals. The first rule is the start. `prec` lists the levels, lowest first, as
/// `(associativity, terminals)`; `%x` at the end of an alternative gives it the precedence of `x`.
fn grammar(text: &str, prec: &[(Assoc, &str)]) -> Grammar {
    let rules: Vec<(char, &str)> = text.split(';').map(|r| r.split_once("->").unwrap()).map(|(l, r)| (l.trim().chars().next().unwrap(), r)).collect();
    let nonterm = |c: char| rules.iter().position(|r| r.0 == c);
    let mut letters: Vec<char> = Vec::new();
    for c in rules.iter().flat_map(|r| r.1.chars()) {
        if !c.is_whitespace() && c != '|' && c != '%' && nonterm(c).is_none() && !letters.contains(&c) {
            letters.push(c);
        }
    }
    let level = |c: char| prec.iter().enumerate().find(|(_, p)| p.1.contains(c)).map(|(i, p)| Prec { group: 0, level: i, assoc: p.0 });
    let term = |name: &str, prec| Terminal { name: name.into(), ty: Ty::Unit, has_value: false, prec, when: None, display: None, guarded: None };
    let mut terminals = vec![term("EOF", None), term("error", None)];
    terminals.extend(letters.iter().map(|&c| term(&c.to_string(), level(c))));
    let mut nonterms = vec![Nonterm { name: format!("{}'", rules[0].0), ty: Ty::Unit, kind: NontermKind::Start(0) }];
    nonterms.extend(rules.iter().enumerate().map(|(i, r)| Nonterm { name: r.0.to_string(), ty: Ty::Unit, kind: NontermKind::Rule(i) }));
    let mut prods = vec![production(0, vec![GSym::N(1), GSym::T(T_EOF)], ProdAction::Accept, None)];
    for (i, (_, alts)) in rules.iter().enumerate() {
        for alt in alts.split('|') {
            let (rhs, explicit) = alt.split_once('%').map_or((alt, None), |(a, p)| (a, p.trim().chars().next()));
            let rhs: Vec<char> = rhs.chars().filter(|c| !c.is_whitespace()).collect();
            let prec = explicit.or_else(|| rhs.iter().rev().copied().find(|&c| nonterm(c).is_none() && level(c).is_some())).and_then(level);
            let sym = |c: &char| match nonterm(*c) {
                Some(n) => GSym::N(n + 1),
                None => GSym::T(FIRST_TOKEN + letters.iter().position(|l| l == c).unwrap()),
            };
            prods.push(production(i + 1, rhs.iter().map(sym).collect(), ProdAction::Identity, prec));
        }
    }
    finish(terminals, nonterms, prods)
}

fn production(lhs: usize, rhs: Vec<GSym>, action: ProdAction, prec: Option<Prec>) -> Production {
    Production { lhs, rhs, action, prec, when: None, construct: None, prefer: false, idle: false, span: Span::default() }
}

fn finish(terminals: Vec<Terminal>, nonterms: Vec<Nonterm>, prods: Vec<Production>) -> Grammar {
    let prods_of = (0..nonterms.len()).map(|n| (0..prods.len()).filter(|&p| prods[p].lhs == n).collect()).collect();
    // (drops what has no finite derivation, as `variants` does)
    Grammar { terminals, nonterms, prods, starts: vec![(0, 0)], prods_of, missing: vec![], prec_levels: vec![] }.restrict(&[])
}

/// The terminals of `word`, one letter each
fn terminals(g: &Grammar, word: &str) -> Vec<usize> {
    word.chars().map(|c| g.terminals.iter().position(|t| t.name == c.to_string()).unwrap()).collect()
}

/// Run the LR parser: the parse tree, as `(a s b)` for the rules' right-hand sides, or None.
fn parse(g: &Grammar, t: &Tables, input: &[usize]) -> Option<String> {
    let mut stack = vec![(t.start_states[0], String::new())];
    let mut i = 0;
    // A cycle whose conflict was resolved the wrong way would never end
    for _ in 0..10_000 {
        let s = stack.last().unwrap().0;
        match *t.action[s].get(input.get(i).unwrap_or(&T_EOF))? {
            Action::Shift(to) => {
                stack.push((to, g.terminals[input[i]].name.clone()));
                i += 1;
            }
            Action::Reduce(p) => {
                let kids: Vec<String> = stack.split_off(stack.len() - g.prods[p].rhs.len()).into_iter().map(|x| x.1).collect();
                let to = t.goto[stack.last().unwrap().0][&g.prods[p].lhs];
                // Unit productions leave no trace: the trees of operators stay readable
                stack.push((to, if kids.len() == 1 { kids[0].clone() } else { format!("({})", kids.concat()) }));
            }
            Action::Accept => return Some(stack.pop().unwrap().1),
        }
    }
    None
}

/// Every word of at most n letters
fn words(g: &Grammar, n: usize) -> Vec<Vec<usize>> {
    let mut out = vec![vec![]];
    let mut from = 0;
    for _ in 0..n {
        let to = out.len();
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

/// Whether the grammar derives the word, straight from its definition: `spans[n]` are the parts
/// of the word nonterminal n derives, grown until nothing is new
fn derives(g: &Grammar, word: &[usize]) -> bool {
    let mut spans: Vec<BTreeSet<(usize, usize)>> = vec![BTreeSet::new(); g.nonterms.len()];
    loop {
        let mut changed = false;
        for p in g.live_prods().filter(|&p| g.prods[p].action != ProdAction::Accept) {
            for i in 0..=word.len() {
                let mut ends = BTreeSet::from([i]);
                for s in &g.prods[p].rhs {
                    ends = match *s {
                        GSym::T(t) => ends.iter().filter(|&&j| word.get(j) == Some(&t)).map(|j| j + 1).collect(),
                        GSym::N(n) => spans[n].iter().filter(|x| ends.contains(&x.0)).map(|x| x.1).collect(),
                    };
                }
                for j in ends {
                    changed |= spans[g.prods[p].lhs].insert((i, j));
                }
            }
        }
        if !changed {
            return spans[1].contains(&(0, word.len()));
        }
    }
}

/// The table accepts exactly the words of the grammar, among those of at most n letters.
fn check_language(g: &Grammar, t: &Tables, n: usize) -> usize {
    let mut accepted = 0;
    for w in words(g, n) {
        let (got, want) = (parse(g, t, &w).is_some(), derives(g, &w));
        let text: String = w.iter().map(|&x| g.terminals[x].name.as_str()).collect();
        assert_eq!(got, want, "{:?} in\n{}", text, show(g));
        accepted += got as usize;
    }
    accepted
}

fn show(g: &Grammar) -> String {
    g.live_prods().map(|p| g.show_prod(p, None) + "\n").collect()
}

// ---------------- The canonical LR(1) construction ----------------

/// (production, dot, lookahead)
type Item1 = (usize, usize, usize);

struct Canonical {
    states: Vec<BTreeSet<Item1>>,
}

fn canonical(g: &Grammar) -> Canonical {
    // FIRST sets; T_EOF never occurs inside a right-hand side but the start's
    let nul = lalr::nullable(g);
    let mut first: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); g.nonterms.len()];
    let of_string = |first: &Vec<BTreeSet<usize>>, syms: &[GSym], then: usize| {
        let mut out = BTreeSet::new();
        for s in syms {
            match *s {
                GSym::T(t) => {
                    out.insert(t);
                    return out;
                }
                GSym::N(n) => {
                    out.extend(&first[n]);
                    if !nul[n] {
                        return out;
                    }
                }
            }
        }
        out.insert(then);
        out
    };
    loop {
        let before: usize = first.iter().map(|f| f.len()).sum();
        for p in g.live_prods() {
            let mut f = of_string(&first, &g.prods[p].rhs, usize::MAX);
            f.remove(&usize::MAX);
            first[g.prods[p].lhs].extend(f);
        }
        if before == first.iter().map(|f| f.len()).sum::<usize>() {
            break;
        }
    }
    let closure = |kernel: BTreeSet<Item1>| {
        let mut todo: Vec<Item1> = kernel.iter().copied().collect();
        let mut set = kernel;
        while let Some((p, d, la)) = todo.pop() {
            let rhs = &g.prods[p].rhs;
            if let Some(GSym::N(n)) = rhs.get(d) {
                for t in of_string(&first, &rhs[d + 1..], la) {
                    for &q in &g.prods_of[*n] {
                        if set.insert((q, 0, t)) {
                            todo.push((q, 0, t));
                        }
                    }
                }
            }
        }
        set
    };
    let mut states = vec![closure(BTreeSet::from([(0, 0, T_EOF)]))];
    let mut i = 0;
    while i < states.len() {
        let mut next: BTreeMap<GSym, BTreeSet<Item1>> = BTreeMap::new();
        for &(p, d, la) in &states[i] {
            // (the end of input is not shifted: `s' -> s . EOF` accepts)
            if let Some(&x) = g.prods[p].rhs.get(d).filter(|x| **x != GSym::T(T_EOF)) {
                next.entry(x).or_default().insert((p, d + 1, la));
            }
        }
        for k in next.into_values() {
            let s = closure(k);
            if !states.contains(&s) {
                states.push(s);
            }
        }
        i += 1;
    }
    Canonical { states }
}

/// The items of a state without lookaheads that are not at the start of a production, the part
/// that states merged by an LALR(1) construction have in common
type Core = Vec<(usize, usize)>;

/// What a state may do on a terminal: None to shift it, else the production to reduce
type Moves = BTreeMap<usize, BTreeSet<Option<usize>>>;

impl Canonical {
    fn moves(&self, g: &Grammar, i: usize) -> Moves {
        let mut out: Moves = BTreeMap::new();
        for &(p, d, la) in &self.states[i] {
            match g.prods[p].rhs.get(d) {
                None => {
                    out.entry(la).or_default().insert(Some(p));
                }
                Some(&GSym::T(t)) => {
                    out.entry(t).or_default().insert(None);
                }
                _ => {}
            }
        }
        out
    }

    fn core(&self, i: usize) -> Core {
        let set: BTreeSet<(usize, usize)> = self.states[i].iter().map(|x| (x.0, x.1)).filter(|&(p, d)| d > 0 || p == 0).collect();
        set.into_iter().collect()
    }

    fn conflicts(&self, g: &Grammar) -> usize {
        (0..self.states.len()).map(|i| self.moves(g, i).values().filter(|m| m.len() > 1).count()).sum()
    }
}

/// The moves of a table's state, with those that lost a conflict (no precedences)
fn table_moves(t: &Tables, s: usize) -> Moves {
    let mut out: Moves = BTreeMap::new();
    let extra = t.extra.iter().filter(|(k, _)| k.0 == s).flat_map(|(k, xs)| xs.iter().map(move |a| (k.1, *a)));
    for (x, a) in t.action[s].iter().map(|(&x, &a)| (x, a)).chain(extra) {
        out.entry(x).or_default().insert(if let Action::Reduce(p) = a { Some(p) } else { None });
    }
    out
}

/// Compare the table with the canonical one. Returns the numbers of conflicts (table, canonical).
fn check_against_canonical(g: &Grammar, t: &Tables) -> (usize, usize) {
    let c = canonical(g);
    // Over all states with the same core, the moves are the same: a merged state has the union of
    // the canonical ones, and one that is split has parts of it
    let mut want: BTreeMap<Core, Moves> = BTreeMap::new();
    for i in 0..c.states.len() {
        let m = want.entry(c.core(i)).or_default();
        for (x, a) in c.moves(g, i) {
            m.entry(x).or_default().extend(a);
        }
    }
    let mut got: BTreeMap<Core, Moves> = BTreeMap::new();
    for (s, st) in t.states.iter().enumerate() {
        let mut core = st.kernel.clone();
        core.sort();
        // The state after the end of input, which no parser enters
        if core.iter().any(|&(p, d)| g.prods[p].action == ProdAction::Accept && d == 2) {
            continue;
        }
        let m = got.entry(core).or_default();
        for (x, a) in table_moves(t, s) {
            m.entry(x).or_default().extend(a);
        }
    }
    assert_eq!(got, want, "in\n{}", show(g));
    let mut found: Vec<(usize, usize)> = t.conflicts.iter().map(|c| (c.state, c.terminal)).collect();
    found.sort();
    found.dedup();
    let several: usize = (0..t.states.len()).map(|s| table_moves(t, s).values().filter(|m| m.len() > 1).count()).sum();
    assert_eq!(found.len(), several, "a conflict per choice in\n{}", show(g));
    let n = c.conflicts(g);
    // Merging states never hides a conflict; LR(1) strength adds none
    assert!(n == 0 || !found.is_empty(), "a conflict is missing in\n{}", show(g));
    assert!(!LR1 || (n == 0) == found.is_empty(), "a conflict that LR(1) does not have in\n{}", show(g));
    (found.len(), n)
}

fn table(text: &str) -> (Grammar, Tables) {
    let g = grammar(text, &[]);
    let t = lalr::build(&g);
    check_against_canonical(&g, &t);
    (g, t)
}

// ---------------- Textbook grammars ----------------

#[test]
fn languages() {
    for text in [
        "s -> cs | ",
        // Aho, Lam, Sethi, Ullman: 4.55 (c*d c*d), 4.48 (not SLR(1), for the lookahead of `r`)
        "s -> kk; k -> ck | d",
        "s -> l=r | r; l -> *r | i; r -> l",
        // Brackets, left and right recursion
        "s -> s(s) | s[s] | ",
        "s -> asb | ab",
        "s -> sa | b",
        "s -> as | b",
        // Lookaheads through empty symbols
        "s -> xyzd; x -> a | ; y -> b | ; z -> c | ",
        "s -> pb | qc; p -> xy; q -> zy; x -> ; y -> ; z -> ",
        "s -> x; x -> y; y -> z; z -> a | (s)",
    ] {
        let (g, t) = table(text);
        assert!(t.conflicts.is_empty(), "{}", text);
        assert!(check_language(&g, &t, 6) > 0, "{}", text);
    }
}

#[test]
fn nullable_chain_lookaheads() {
    // Which empty rule to reduce depends on a letter after a chain of empty symbols
    let (g, t) = table("s -> pnnb | qnnc; p -> ; q -> ; n -> m; m -> ");
    assert!(t.conflicts.is_empty());
    assert_eq!(check_language(&g, &t, 3), 2);
}

#[test]
fn lr1_not_lalr() {
    let (g, t) = table("s -> axd | byd | aye | bxe; x -> c; y -> c");
    let (n, canonical) = check_against_canonical(&g, &t);
    assert_eq!(canonical, 0);
    if LR1 {
        assert_eq!(n, 0);
        assert_eq!(check_language(&g, &t, 4), 4);
    } else {
        // `c` before `d` or `e` is an x or a y; the earlier rule wins
        assert_eq!(n, 2);
        for c in &t.conflicts {
            assert!(matches!(c.kind, ConflictKind::ReduceReduce { chosen, other } if chosen < other && g.prods[chosen].lhs < g.prods[other].lhs));
        }
        assert!(parse(&g, &t, &terminals(&g, "acd")).is_some());
        assert!(parse(&g, &t, &terminals(&g, "bcd")).is_none());
    }
}

#[test]
fn conflicts_of_every_construction() {
    // Not LR(1): two letters of lookahead, a palindrome's middle, ambiguity
    for text in ["s -> xab | yac; x -> d; y -> d", "s -> asa | bsb | a | b", "s -> ss | a", "s -> x | y; x -> a; y -> a"] {
        let (g, t) = table(text);
        assert!(!t.conflicts.is_empty(), "{}", text);
        assert!(canonical(&g).conflicts(&g) > 0, "{}", text);
    }
}

#[test]
fn dangling_else() {
    let (g, t) = table("s -> is | ises | a");
    assert_eq!(t.conflicts.len(), 1);
    let c = &t.conflicts[0];
    assert!(matches!(c.kind, ConflictKind::ShiftReduce { .. }));
    assert_eq!(g.terminals[c.terminal].name, "e");
    // Shifted: the `e` belongs to the inner `i`. The reduction is kept for GLR
    assert_eq!(parse(&g, &t, &terminals(&g, "iiaea")).as_deref(), Some("(i(iaea))"));
    assert!(matches!(t.extra[&(c.state, c.terminal)][..], [Action::Reduce(p)] if g.prods[p].rhs.len() == 2));
    // The language is the grammar's: every reading but one is dropped, no word
    check_language(&g, &t, 6);
}

#[test]
fn reduce_reduce_takes_the_earlier_rule() {
    let (g, t) = table("s -> xa | yb | za; x -> c; y -> c; z -> c");
    assert_eq!(t.conflicts.len(), 1);
    assert_eq!(parse(&g, &t, &terminals(&g, "ca")).as_deref(), Some("(ca)"));
    assert_eq!(parse(&g, &t, &terminals(&g, "cb")).as_deref(), Some("(cb)"));
    let ConflictKind::ReduceReduce { chosen, other } = t.conflicts[0].kind else { panic!() };
    assert_eq!((g.nonterms[g.prods[chosen].lhs].name.as_str(), g.nonterms[g.prods[other].lhs].name.as_str()), ("x", "z"));
}

#[test]
fn precedences() {
    let prec = [(Assoc::Nonassoc, "<"), (Assoc::Left, "+-"), (Assoc::Left, "*"), (Assoc::Right, "~"), (Assoc::Right, "^")];
    let g = grammar("e -> e<e | e+e | e-e | e*e | e^e | -e %~ | (e) | n", &prec);
    let t = lalr::build(&g);
    assert!(t.conflicts.is_empty() && t.extra.is_empty());
    for (word, tree) in [
        ("n+n+n", "((n+n)+n)"),
        ("n-n+n", "((n-n)+n)"),
        ("n+n*n", "(n+(n*n))"),
        ("n*n+n", "((n*n)+n)"),
        ("n^n^n", "(n^(n^n))"),
        ("-n*n", "((-n)*n)"),
        ("-n^n", "(-(n^n))"),
        ("n*-n+n", "((n*(-n))+n)"),
        ("n<n+n", "(n<(n+n))"),
        ("(n<n)<n", "((((n<n)))<n)"),
    ] {
        assert_eq!(parse(&g, &t, &terminals(&g, word)).as_deref(), Some(tree), "{}", word);
    }
    // Nonassociative: an error, not a conflict
    assert_eq!(parse(&g, &t, &terminals(&g, "n<n<n")), None);
    assert_eq!(parse(&g, &t, &terminals(&g, "n<n+n<n")), None);
    // Without a precedence on one side there is nothing to compare: a conflict
    let g = grammar("e -> e+e | e?e | n", &[(Assoc::Left, "+")]);
    let t = lalr::build(&g);
    let mut on: Vec<&str> = t.conflicts.iter().map(|c| g.terminals[c.terminal].name.as_str()).collect();
    on.sort();
    assert_eq!(on, ["+", "?", "?"]);
}

#[test]
fn start_symbols_are_independent() {
    // Two starts of one grammar: `e` accepts what `s` has between brackets
    let mut g = grammar("s -> [e]; e -> e,a | a", &[]);
    g.nonterms.push(Nonterm { name: "e'".into(), ty: Ty::Unit, kind: NontermKind::Start(1) });
    let n = g.nonterms.len() - 1;
    g.prods.push(production(n, vec![GSym::N(2), GSym::T(T_EOF)], ProdAction::Accept, None));
    g.prods_of.push(vec![g.prods.len() - 1]);
    g.starts.push((1, n));
    let mut t = lalr::build(&g);
    assert!(t.conflicts.is_empty());
    let run = |t: &Tables, w: &str| parse(&g, t, &terminals(&g, w)).is_some();
    assert!(run(&t, "[a,a]") && !run(&t, "a,a"));
    t.start_states.reverse();
    assert!(run(&t, "a,a") && !run(&t, "[a,a]") && !run(&t, "a]"));
}

// ---------------- Random grammars ----------------

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

fn random_grammar(rng: &mut Rng) -> Grammar {
    let (nts, ts) = (1 + rng.below(4), 2 + rng.below(2));
    let term = |name: &str| Terminal { name: name.into(), ty: Ty::Unit, has_value: false, prec: None, when: None, display: None, guarded: None };
    let terms = ["EOF", "error", "a", "b", "c"][..FIRST_TOKEN + ts].iter().map(|n| term(n)).collect();
    let nonterm = |i: usize| Nonterm { name: ["S'", "S", "T", "U", "V"][i].into(), ty: Ty::Unit, kind: if i == 0 { NontermKind::Start(0) } else { NontermKind::Rule(i - 1) } };
    let mut prods = vec![production(0, vec![GSym::N(1), GSym::T(T_EOF)], ProdAction::Accept, None)];
    for n in 1..=nts {
        for _ in 0..1 + rng.below(3) {
            let len = [0, 1, 1, 2, 2, 3, 3, 4][rng.below(8)];
            let rhs: Vec<GSym> = (0..len).map(|_| if rng.below(5) < 2 { GSym::N(1 + rng.below(nts)) } else { GSym::T(FIRST_TOKEN + rng.below(ts)) }).collect();
            if !prods.iter().any(|p: &Production| p.lhs == n && p.rhs == rhs) {
                prods.push(production(n, rhs, ProdAction::Identity, None));
            }
        }
    }
    finish(terms, (0..=nts).map(nonterm).collect(), prods)
}

/// The shape of `lr1_not_lalr`, which chance rarely makes: rules that end alike, in contexts that
/// tell them apart or not
fn contexts(rng: &mut Rng) -> Grammar {
    let mut letter = |of: &str| of.chars().nth(rng.below(of.len())).unwrap();
    let alts: Vec<String> = (0..4).map(|_| format!("{}{}{}", letter("ab"), letter("xy"), letter("ab"))).collect();
    let end = letter("abc");
    grammar(&format!("s -> {}; x -> {}{}; y -> {}{}", alts.join("|"), letter("cs"), end, letter("cs"), end), &[])
}

#[test]
fn random_grammars() {
    let mut rng = Rng(20);
    let (mut clean, mut conflicting, mut merged) = (0, 0, 0);
    let mut words = 0;
    for i in 0..12_000 {
        let g = if i % 6 == 0 { contexts(&mut rng) } else { random_grammar(&mut rng) };
        if g.prods_of[1].is_empty() {
            continue; // no finite derivation
        }
        let t = lalr::build(&g);
        match check_against_canonical(&g, &t) {
            (0, _) => {
                clean += 1;
                words += check_language(&g, &t, if g.terminals.len() == FIRST_TOKEN + 2 { 6 } else { 4 });
            }
            (_, 0) => merged += 1,
            _ => conflicting += 1,
        }
    }
    // Enough of each kind for the test to say something
    println!("{} grammars without conflicts ({} words), {} with, {} that only LR(1) can do", clean, words, conflicting, merged);
    assert!(clean > 3000 && conflicting > 3000 && words > 5000);
    assert_eq!(merged > 0, !LR1, "is the construction of LR(1) strength now? Then set LR1");
}

/// The states that only reduce come last. A start state is not one, nor is a state where
/// `nonassoc` refuses a token, or one that reduces an idle production.
#[test]
fn states_that_only_reduce() {
    // (the items of these states, a dot being the end of a production)
    let reducing = |g: &Grammar, t: &Tables| -> Vec<String> {
        for s in 0..t.states.len() {
            let mut row = t.action[s].values().collect::<Vec<_>>();
            row.dedup();
            assert!(s < t.reducing || matches!(row[..], [Action::Reduce(_)]), "{} in {}", s, show(g));
        }
        assert!(t.start_states.iter().all(|&s| s < t.reducing));
        let name = |&(p, dot): &(usize, usize)| {
            let sym = |s: &GSym| match *s {
                GSym::T(t) => g.terminals[t].name.clone(),
                GSym::N(n) => g.nonterms[n].name.clone(),
            };
            let p = &g.prods[p];
            format!("{}->{}.{}", g.nonterms[p.lhs].name, p.rhs[..dot].iter().map(sym).collect::<String>(), p.rhs[dot..].iter().map(sym).collect::<String>())
        };
        let mut found: Vec<String> = t.states[t.reducing..].iter().map(|st| st.kernel.iter().map(name).collect::<Vec<_>>().join(" ")).collect();
        found.sort();
        found
    };
    let (g, t) = table("s -> a s b | c");
    assert_eq!(reducing(&g, &t), ["s->asb.", "s->c."]);
    // `e + e .` reads on, or fails, at a `+`
    let (g, t) = table("e -> e + e | x");
    assert_eq!(reducing(&g, &t), ["e->x."]);
    // With `left` the row has nothing but the reduction, but the state has another item; what
    // counts is the row. With `nonassoc` the `+` is an error, which only this state can find.
    let g = grammar("e -> e + e | x", &[(Assoc::Left, "+")]);
    assert_eq!(reducing(&g, &lalr::build(&g)), ["e->e.+e e->e+e.", "e->x."]);
    let g = grammar("e -> e + e | x", &[(Assoc::Nonassoc, "+")]);
    assert_eq!(reducing(&g, &lalr::build(&g)), ["e->x."]);
    // An empty production, in the state after `a`
    let mut g = grammar("s -> a m b ; m -> ", &[]);
    assert_eq!(reducing(&g, &lalr::build(&g)), ["s->a.mb", "s->amb."]);
    let p = g.prods.iter().position(|p| p.rhs.is_empty()).unwrap();
    g.prods[p].idle = true;
    assert_eq!(reducing(&g, &lalr::build(&g)), ["s->amb."]);
    // In a start state, and where a token is shifted instead
    let (g, t) = table("s -> m b | m b c ; m -> ");
    assert_eq!(reducing(&g, &t), ["s->mbc."]);
}

/// Tables with folded chains of reductions make the same reductions, but for those that are folded
#[test]
fn folded_chains() {
    // The reductions of a word: the productions with the nonterminals reduced to, and whether it is accepted
    type Steps = Vec<(usize, usize)>;
    let run = |rows: &chains::Rows, folded: &chains::Folded, g: &Grammar, t: &Tables, input: &[usize]| -> (Steps, bool) {
        let (mut stack, mut steps, mut i) = (vec![t.start_states[0]], vec![], 0);
        while steps.len() < 1000 {
            let s = *stack.last().unwrap();
            let row = &rows.action[s];
            let only = (t.reducing..t.states.len()).contains(&s);
            match if only { row.values().next() } else { row.get(input.get(i).unwrap_or(&T_EOF)) } {
                Some(&Action::Shift(to)) => {
                    stack.push(to);
                    i += 1;
                }
                Some(&Action::Reduce(p)) => {
                    let (p, lhs) = p.checked_sub(g.prods.len()).map_or((p, g.prods[p.min(g.prods.len() - 1)].lhs), |i| folded.prods[i]);
                    stack.truncate(stack.len() - g.prods[p].rhs.len());
                    stack.push(rows.goto[*stack.last().unwrap()][&lhs]);
                    steps.push((p, lhs));
                }
                Some(Action::Accept) => return (steps, true),
                None => return (steps, false),
            }
        }
        (steps, false)
    };
    let check = |g: &Grammar| {
        let t = lalr::build(g);
        let passes = |p: usize| g.prods[p].action == ProdAction::Identity && matches!(g.prods[p].rhs[..], [GSym::N(_)]);
        let mut folded = chains::Folded::default();
        let rows = chains::fold(g, &t, &passes, &mut folded);
        let plain = chains::Rows { action: t.action.clone(), goto: t.goto.clone(), copies: vec![] };
        for word in words(g, 5) {
            let (all, accepts) = run(&plain, &chains::Folded::default(), g, &t, &word);
            if all.len() == 1000 {
                continue; // a cycle whose conflict was resolved the wrong way
            }
            let (few, same) = run(&rows, &folded, g, &t, &word);
            let working = |steps: &Steps| steps.iter().map(|x| x.0).filter(|&p| !passes(p)).collect::<Vec<_>>();
            assert_eq!((working(&all), accepts), (working(&few), same), "{:?} in {}", word, show(g));
            assert!(few.len() <= all.len());
        }
        (rows, folded)
    };
    // `x` is an `s` after 4 steps, except after `n`, where it goes on from `n b`
    let g = grammar("s -> a | s o a; a -> b; b -> c | c i c | n b; c -> x | p s q", &[]);
    let (rows, folded) = check(&g);
    assert!(!rows.copies.is_empty() && !folded.prods.is_empty());
    let mut rng = Rng(7);
    for _ in 0..3000 {
        let g = random_grammar(&mut rng);
        if !g.prods_of[1].is_empty() {
            check(&g);
        }
    }
}
