//! The expected tokens of syntax errors against brute force: a parser that gets each terminal at the
//! place of the error takes exactly those that it named. An LR parser may miss some, since the
//! reductions of the wrong token have been done, but it names none that it would not take.

use super::*;
use crate::lower::random::Rng;

const EOF: usize = 0;

/// Terminal `k` at place `i` of the input
fn token(k: usize, i: usize) -> Token<'static> {
    let at = |offset| Pos { offset, line: 1, col: offset + 1 };
    Token { kind: k, value: ty_unit(), loc: Loc { start: at(i), end: at(i + 1) }, text: "" }
}

struct Parser {
    t: ParseTables,
    glr: bool,
    state: usize,
}

impl Parser {
    /// The place of the first syntax error of the input
    fn error(&self, kinds: &[usize]) -> Option<(usize, SyntaxError)> {
        let end = (kinds.last() != Some(&EOF)).then_some(EOF);
        let tokens = kinds.iter().copied().chain(end).enumerate().map(|(i, k)| token(k, i)).collect();
        let (_, errors) = run(self.t, self.glr.then_some(usize::MAX), self.state, tokens, 1, 0, unit());
        errors.into_iter().find(|e| !e.message.starts_with("ambiguous input")).map(|e| (e.loc.start.offset, e))
    }

    /// The terminals that can follow what has been read
    fn possible(&self, read: &[usize]) -> Vec<usize> {
        let goes_on = |k: &usize| self.error(&[read, &[*k]].concat()).is_none_or(|(at, _)| at > read.len());
        (0..self.t.0.term_names.len()).filter(|&k| k != 1).filter(goes_on).collect()
    }

    /// The terminals in the row of the state that an LR parser finds the error in
    fn row(&self, kinds: &[usize]) -> usize {
        let mut tokens = kinds.iter().enumerate().map(|(i, &k)| token(k, i));
        let mut cp = start(self.t, self.state, unit());
        let h = loop {
            cp = match &cp {
                Checkpoint::InputNeeded(_) => cp.offer(tokens.next().expect("an error")),
                Checkpoint::HandlingError(h) => break h.clone(),
                _ => cp.resume(),
            };
        };
        self.t.0.actions(h.env.state()).filter(|x| x.0 != 1).count()
    }
}

/// Errors, those whose set has too few terminals, and those in whose row are too many
fn compare(name: &str, inputs: usize) -> (usize, usize, usize) {
    let path = format!("{}/{}", env!("CARGO_MANIFEST_DIR"), name);
    let out = crate::check(name, &std::fs::read_to_string(path).unwrap());
    let (c, (g, v)) = (out.checked.unwrap(), out.grammar.unwrap());
    let host = Host::new(std::cell::RefCell::new(unit()));
    let action = |_: &[Value], _: &[Loc], _: Loc| Ok(unit());
    let shared = shared(&c, &g, &v, g.prods.iter().map(|_| Box::new(action) as ActionImpl).collect(), &vec![None; g.prods.len()], Box::new(|_, _, _| Ok(false)), host);
    let mut rng = Rng(7);
    let (mut errors, mut fewer, mut more) = (0, 0, 0);
    for n in 0..inputs {
        let i = n % v.tables.len();
        let starts = &v.tables[i].1.start_states;
        let p = Parser { t: parse_tables(&c, i, &v.tables[i].1, &shared), glr: c.glr, state: starts[rng.below(starts.len())] };
        let mut read: Vec<usize> = Vec::new();
        for _ in 0..20 {
            let possible = p.possible(&read);
            let wrong: Vec<usize> = (2..g.terminals.len()).chain([EOF]).filter(|k| !possible.contains(k)).collect();
            for _ in 0..3.min(wrong.len()) {
                read.push(wrong[rng.below(wrong.len())]);
                let (at, e) = p.error(&read).unwrap();
                assert_eq!(at, read.len() - 1);
                // (A hidden terminal is not named beside its token)
                let want: Vec<&str> = ty_named(p.t.0, &possible).iter().map(|&k| p.t.0.term_names[k]).collect();
                let not = e.expected.iter().find(|x| !want.contains(&x.as_str()));
                assert!(not.is_none(), "{}: {:?} cannot take {:?}", name, read, not);
                errors += 1;
                fewer += (e.expected.len() < want.len()) as usize;
                more += (!c.glr && p.row(&read) > e.expected.len()) as usize;
                read.pop();
            }
            match possible.iter().filter(|&&k| k != EOF).nth(rng.below(possible.len().max(1))) {
                Some(&k) => read.push(k),
                None => break,
            }
        }
    }
    (errors, fewer, more)
}

#[test]
fn expected_tokens() {
    let show = std::env::var_os("POLYPACT_SHOW").is_some();
    // How many of 1000 sets may have too few terminals
    let specs = [
        ("examples/calc/calc.polypact", 60, 60),
        ("examples/c/c.polypact", 60, 40),
        ("examples/c/c_pp.polypact", 60, 15),
        ("tests/cross/dialects.polypact", 60, 90),
        ("tests/cross/params.polypact", 60, 5),
        ("tests/python/recover.polypact", 60, 90),
        ("tests/cross/pact.polypact", 60, 5),
        ("tests/cross/glr.polypact", 60, 0),
        ("tests/cross/pact_glr.polypact", 60, 0),
        ("examples/cpp17/cpp17.polypact", 20, 0),
    ];
    std::thread::scope(|s| {
        for (name, inputs, most) in specs {
            s.spawn(move || {
                let (errors, fewer, more) = compare(name, inputs);
                assert!(errors > inputs, "{}: only {} errors", name, errors);
                if show {
                    println!("{}: {} errors, too few expected in {:.1} %, too many in the row in {:.1} %", name, errors, 100.0 * fewer as f64 / errors as f64, 100.0 * more as f64 / errors as f64);
                }
                assert!(fewer * 1000 <= most * errors, "{}: too few expected tokens in {} of {} errors", name, fewer, errors);
            });
        }
    });
}
