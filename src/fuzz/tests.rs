use super::*;
use crate::generate::Options;

const LETS: &str = r#"grammar Lets
type Expr = Num(int) | Var(string) | Add(Expr, Expr) | Let(string, Expr, Expr) | Many(List<Expr>)
token NUM(int) = /[0-9]+/ -> parse_int($text)
token LET = "let"
token IN = "in"
token NAME(string) = /[a-z]+/
token "+" "=" "(" ")" "[" "]" ","
skip /[ \n]+/
skip /#[^\n]*\n/
start expr
rule expr =
  | a=expr "+" b=atom -> Add(a, b)
  | LET x=NAME "=" a=expr IN b=expr -> Let(x, a, b)
  | a=atom -> a
rule atom =
  | n=NUM -> Num(n)
  | x=NAME -> Var(x)
  | "(" e=expr ")" -> e
  | "[" es=separated_list(",", expr) "]" -> Many(es)
"#;

/// The interpreter with a mistake: it gives other output for some inputs
struct Wrong<'a>(&'a Interp, &'a dyn Fn(&str, &str) -> Option<String>);

impl Target for Wrong<'_> {
    fn run(&mut self, inputs: &[String]) -> Result<Vec<String>, String> {
        let one = |s: &String| {
            let mut out = String::new();
            cross_case(self.0, 0, "expr", 0, s, &mut out);
            let out = out.split_once('\n').unwrap().1.to_string();
            (self.1)(s, &out).unwrap_or(out)
        };
        Ok(inputs.iter().map(one).collect())
    }
}

fn fuzz(seed: u64, wrong: &dyn Fn(&str, &str) -> Option<String>) -> Report {
    let check = || {
        let o = crate::check("lets.polypact", LETS);
        (o.checked.unwrap(), o.grammar.unwrap())
    };
    let (c, (_, v)) = check();
    let (c2, (g2, v2)) = check();
    let it = Interp::new(c2, g2, v2);
    let mut gen = Generator::new(&c, &v, 0, "expr", Options { seed, ..Default::default() }).unwrap();
    let r = Fuzzer { gen: &mut gen, it: &it, config: 0, start: "expr", seed }.run(&mut Wrong(&it, wrong), 600).unwrap();
    assert_eq!(gen.problems().count(), 0);
    r
}

/// The smallest input of a mistake in what it does with valid inputs
fn smallest(seed: u64, wrong: impl Fn(&str) -> bool) -> String {
    let r = fuzz(seed, &|_, out| (out.starts_with("accepted") && !out.contains("\nerror") && wrong(out)).then(|| out.replacen("value", "value wrong", 1)));
    let m = r.mismatch.expect("a mismatch");
    // (Spaces may be added, to read it more easily)
    let len = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
    assert!(len(&m.input) <= len(&m.original));
    assert!(m.difference.got.starts_with("value wrong"), "{:?}", m);
    m.input
}

#[test]
fn no_mistake() {
    let r = fuzz(1, &|_, _| None);
    assert!(r.mismatch.is_none());
    assert_eq!(r.inputs, 600);
    assert!((300..590).contains(&r.sentences), "{}", r.sentences);
}

#[test]
fn small_inputs() {
    for seed in 1..=8 {
        // A subtree, wherever it is
        let s = smallest(seed, |out| out.contains("(Let "));
        assert_eq!(s.split_whitespace().count(), 6, "{}", s);
        // One that is nested
        let s = smallest(seed, |out| out.contains("(Many [(Many "));
        assert_eq!(s.replace(char::is_whitespace, ""), "[[]]");
        // Two places. (No single step leads from `0 + [ 0 + 0 ]` to `0 + 0 + 0`)
        let s = smallest(seed, |out| out.lines().nth(1).unwrap().matches("(Add ").count() >= 2);
        assert_eq!(s.matches('+').count(), 2, "{}", s);
        assert!(s.split_whitespace().count() <= 7, "{}", s);
        // The text of a token
        let s = smallest(seed, |out| out.lines().nth(1).unwrap().contains("(Num 1"));
        assert_eq!(s, "1");
    }
}

/// Damaged inputs get small too, and a crash is a difference
#[test]
fn small_damaged_inputs() {
    for seed in 1..=4 {
        let r = fuzz(seed, &|s, out| (out.contains("\nerror") && s.contains(']')).then(|| "crash x".into()));
        let m = r.mismatch.expect("a mismatch");
        assert_eq!(m.input, "]");
        assert_eq!(m.difference.got, "crash x");
    }
}

#[test]
fn cases_of_a_driver() {
    assert_eq!(split_cases("# 0\na\n# 5\n# 1\n# 2\nb\n"), ["a\n# 5\n", "", "b\n"]);
}

#[test]
fn long_lines_are_cut() {
    let line = |x: &str| format!("value {}{}{}", "a".repeat(100), x, "b".repeat(100));
    let d = Difference::between(&line("1"), &line("2")).unwrap();
    assert_eq!(d.shown(), (format!("value ...{}1{}...", "a".repeat(60), "b".repeat(59)), format!("value ...{}2{}...", "a".repeat(60), "b".repeat(59))));
    let d = Difference::between("a\nb 1", "a").unwrap();
    assert_eq!(d.shown(), ("b 1".into(), "(nothing more)".into()));
}
