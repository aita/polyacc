//! The lexer of the runtimes, which remembers where it looked ahead for nothing (`TyFar` in
//! `backend/rust/runtime.rs`), finds the tokens that `Dfa::longest_match` does, which remembers nothing.

use super::rt;
use crate::elab::LexTarget;
use crate::grammar::FIRST_TOKEN;
use crate::lower::random::Rng;

/// Patterns, and the pieces to make texts of
const LEXERS: &[(&[&str], &[&str])] = &[
    (&[r"\/", r"\*", "a+", r"\/\*([^*]|\*+[^*\/])*\*+\/"], &["/", "*", "/*", "/*", "*/", "a", "é"]),
    (&["a+", "[^a]", "(a.{4})*a!", "b.{6}(.{7})*!!"], &["a", "b", "!", "!!", "é", "aaaaaaaaaaaa"]),
    (&["a", "(aaa)*b", "(aaaaa)*c", "(aaaaaaa)*d"], &["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "a", "aa", "b", "c", "d"]),
    (&["[ab]", "a[^c]*c", "b[^d]*d(.[^c]*c)?", "ab[^e]*e"], &["a", "b", "ab", "x", "c", "d", "e", "xxxxxxxxx"]),
];

#[test]
fn as_the_longest_match() {
    let mut far = 0;
    for (k, (patterns, pieces)) in LEXERS.iter().enumerate() {
        let tokens: String = patterns.iter().enumerate().map(|(i, p)| format!("token T{} = /{}/\n", i, p)).collect();
        let (c, _) = crate::lower::tests::load(&format!("grammar T\n{}start main\nrule main = | T0 -> ()\n", tokens)).unwrap();
        let convert: &'static rt::ConvertImpl = Box::leak(Box::new(Box::new(|_, _: &str, _| None) as rt::ConvertImpl));
        let table = rt::lex_tables(&c, None, convert).0[0];
        let lexer = &c.lexers[0];
        for seed in 0..400 {
            let mut rng = Rng(1 + seed + 1000 * k as u64);
            let n = 1 + rng.below(400);
            // (Few of the last pieces, which close things, in most texts)
            let few = 1 + rng.below(60);
            let text: String = (0..n).map(|_| pieces[if rng.below(few) == 0 { rng.below(pieces.len()) } else { rng.below(3) }]).collect();
            let mut want = Vec::new();
            let mut at = 0;
            while at < text.len() {
                let (kind, len) = match lexer.dfa.longest_match(text.as_bytes(), at) {
                    Some((len, p)) => match lexer.targets[p] {
                        LexTarget::Token(t) => (t + FIRST_TOKEN, len),
                        LexTarget::Skip(_) => unreachable!(),
                    },
                    None => (1, text[at..].chars().next().unwrap().len_utf8()),
                };
                want.push((kind, at, at + len));
                at += len;
            }
            far += usize::from(want.len() > 200);
            want.push((0, at, at));
            let got: Vec<_> = rt::tokenize(table, &text).0.iter().map(|t| (t.kind, t.loc.start.offset, t.loc.end.offset)).collect();
            assert_eq!(got, want, "{:?} on {}", patterns, text);
        }
    }
    assert!(far > 100, "only {} long texts", far);
}
