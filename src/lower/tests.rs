//! Every spec of the repository lowers to code that verifies, and the forms that the lowering
//! promises. That the code computes the right values is tested with the interpreter
//! (`interp::oracle`).

use super::*;
use crate::ir::{text, verify::verify};
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()) {
        let (p, t) = (e.path(), e.file_type().unwrap());
        if t.is_dir() && !matches!(e.file_name().to_str(), Some("target" | "node_modules" | ".git")) {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "polypact") {
            out.push(p);
        }
    }
}

/// All specs of the repository, those of tests/ui included
pub fn specs() -> Vec<PathBuf> {
    let mut out = vec![];
    walk(Path::new(env!("CARGO_MANIFEST_DIR")), &mut out);
    out.sort();
    out
}

/// Check a spec, without the tables, which take the most time. Err: the errors
pub fn load(src: &str) -> Result<(Checked, Grammar), String> {
    load_as("t.polypact", src)
}

/// The same for a file, with what it imports
pub fn load_file(path: &Path) -> Result<(Checked, Grammar), String> {
    load_as(path.to_str().unwrap(), &std::fs::read_to_string(path).unwrap())
}

fn load_as(name: &str, src: &str) -> Result<(Checked, Grammar), String> {
    let mut diags = crate::diag::Diagnostics::new();
    let (file, spec) = crate::imports::load(name, src, &crate::imports::Disk::new(name, None), &mut diags);
    let checked = spec.filter(|_| !diags.has_errors()).map(|s| crate::elab::elaborate(&s, &mut diags));
    match checked {
        Some(c) if !diags.has_errors() => {
            let g = crate::grammar::build(&c);
            Ok((c, g))
        }
        _ => Err(diags.items.iter().map(|d| crate::diag::render(&file, d)).collect()),
    }
}

#[test]
fn every_spec_verifies() {
    let mut n = 0;
    for p in specs() {
        let Ok((c, g)) = load_file(&p) else { continue };
        for interpreter in [false, true] {
            let code = lower(&c, &g, interpreter);
            verify(&code).unwrap_or_else(|e| panic!("{}: {}", p.display(), e));
            assert_eq!(code.actions.len(), g.prods.len());
            assert!(!text::code(&code).is_empty());
        }
        n += 1;
    }
    assert!(n > 40, "only {} specs", n);
}

/// The types of literals are in the table, also if no variable or field has them
#[test]
fn types_of_literals() {
    let exprs = [
        "float_to_string(1.5)", "int_to_string(3)", "int_to_float(3)", "1.5 == 2.5", "1 + 2 == 3", "1 < 2", "\"x\" == \"y\"", "!(true && false)",
        "if 1 < 2 then 1.5 else 2.5", "if \"x\" == \"y\" then () else ()", "[int_to_string(1)]", "Some(1 == 2)", "let x = 1 in ()", "(1.5, ())",
        "match 1.5 == 2.5 with | true -> () | _ -> ()", "match Some(1) with | Some(2) -> () | _ -> ()",
    ];
    for e in exprs {
        let (c, g) = load(&format!("grammar T\ntoken \"a\"\nstart s\nrule s =\n  | \"a\" -> {}\n", e)).unwrap_or_else(|m| panic!("{}: {}", e, m));
        for interpreter in [false, true] {
            verify(&lower(&c, &g, interpreter)).unwrap_or_else(|m| panic!("{}: {}", e, m));
        }
    }
}

/// The text of all functions of a spec with these declarations and alternatives of the start rule
fn show(decls: &str, alts: &str) -> String {
    let src = format!("grammar T\n\ntype V = A(int) | B(int) | C(string, V) | D\n\ntoken ID(string) = /[a-z]+/\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\ntoken \"a\" \"b\"\nskip /[ \\n]+/\n\nstart main\n\n{}\n\nrule main =\n{}\n", decls, alts);
    let (c, g) = load(&src).unwrap_or_else(|e| panic!("{}", e));
    let code = lower(&c, &g, false);
    verify(&code).unwrap();
    let text: String = (0..code.funs.len()).map(|k| text::fun(&code, FunId(k as u32))).collect();
    // The flags are tested apart
    text.lines().map(|l| if l.starts_with(' ') { l } else { l.split("   ").next().unwrap() }.to_string() + "\n").collect()
}

fn check(decls: &str, alts: &str, want: &str) {
    let got = show(decls, alts);
    let want = want.trim_start_matches('\n');
    assert!(got.starts_with(want), "{}\ninstead of\n{}", got, want);
}

const NUM: &str = "  | n=NUM -> n";

#[test]
fn alternatives_share_an_arm() {
    check(
        "fn f(v: V) -> int =\n  match v with\n  | A(n) | B(n) -> n\n  | C(_, x) if f(x) == 1 -> 2\n  | _ -> 0",
        NUM,
        "
fn f(v: V) -> int
  match v
  | A(n) or B(n) =>
    yield n
  | C(_, x) =>
    when
      t = call f(x)
      t_2 = eq<int> t, 1
      yield t_2
    then
    yield 2
  | _ =>
    yield 0
",
    );
}

/// The guard is tried on each alternative that matches, so these are two arms
#[test]
fn overlapping_alternatives_with_a_guard() {
    check(
        "fn f(p: (int, int)) -> int =\n  match p with\n  | (n, _) | (_, n) if n > 1 -> n\n  | _ -> 0",
        NUM,
        "
fn f(p: (int, int)) -> int
  match p
  | (n, _) =>
    when
      t = gt n, 1
      yield t
    then
    yield n
  | (_, n_2) =>
    when
      t_2 = gt n_2, 1
      yield t_2
    then
    yield n_2
  | _ =>
    yield 0
",
    );
}

#[test]
fn tuples_are_matched_by_parts() {
    check(
        "fn f(a: V, n: int) -> int =\n  match (a, n + 1) with\n  | (D, 0) -> 0\n  | (A(x), y) -> x - y\n  | (_, y) -> y",
        NUM,
        "
fn f(a: V, n: int) -> int
  y = add n, 1
  match a, y
  | D, 0 =>
    yield 0
  | A(x), _ =>
    t = sub x, y
    yield t
  | _, _ =>
    yield y
",
    );
}

/// A second name for the whole is a use of it as well
#[test]
fn a_tuple_with_two_names_stays_whole() {
    check(
        "fn f(a: int, b: int) -> (int, int) =\n  match (a, b) with\n  | x @ y @ (1, _) -> y\n  | x @ y -> (match (a, b) with (p, _) -> if p == 2 then x else y)",
        NUM,
        "
fn f(a: int, b: int) -> (int, int)
  x = (a, b)
  match x
  | (1, _) =>
    yield x
",
    );
}

#[test]
fn what_nobody_sees_is_left_out() {
    // A division can fail, so it stays; `g` cannot, and is not called
    check(
        "fn g(n: int) -> int = n + 1\nfn f(n: int) -> int =\n  let unused = [g(n), 2] in\n  let _ = 1 / n in\n  let (a, b) = (n, g(n)) in\n  if true && 1 == a || false then a else a",
        NUM,
        "
fn g(n: int) -> int
  t = add n, 1
  yield t
fn f(n: int) -> int
  do div 1, n
  t = eq<int> 1, n
  join t_2
    if t
      yield true
    else
      yield false
  if t_2
    yield n
  else
    yield n
",
    );
}

#[test]
fn strings_are_concatenated_at_once() {
    check(
        "fn f(a: string) -> string =\n  let x = a ++ \"<\" in\n  let y = (\">\" ++ a) ++ \"\" in\n  x ++ \"-\" ++ y ++ y",
        NUM,
        "
fn f(a: string) -> string
  y = concat \">\", a
  t = concat a, \"<-\", y, y
  yield t
",
    );
}

#[test]
fn self_tail_calls_jump() {
    let text = show("fn f(xs: List<int>, acc: int, k: int) -> int =\n  match xs with\n  | [] -> acc\n  | [x, ..r] -> if x == k then f(r, acc, k) else 1 + f(r, acc, k)", NUM);
    assert!(text.contains("again xs = r\n"), "{}", text);
    assert!(text.contains("call f(r, acc, k)"), "{}", text);
}

/// The productions that compute the same run one function; the unused symbols are no parameters
#[test]
fn actions_are_shared() {
    let text = show("", "  | n=NUM \"a\" -> n + 1\n  | n=NUM \"b\" -> n + 1\n  | n=NUM s=ID -> n");
    assert_eq!(text.matches("action").count(), 1, "{}", text);
}

/// `verify` finds what is wrong: code changed by `change` is refused with this message
#[test]
fn wrong_code_is_refused() {
    let src = "grammar T\ntype V = A(int) | C(V, int)\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\nstart main\nfn f(v: V, k: int) -> int =\n  match v with\n  | C(w, n) if n == 1 -> f(w, n)\n  | A(n) | C(_, n) -> n + k\nrule main = | n=NUM m=NUM -> f(A(n), m)\n";
    let (c, g) = load(src).unwrap_or_else(|e| panic!("{}", e));
    let good = lower(&c, &g, false);
    fn arms(c: &mut Code) -> &mut Vec<Arm> {
        match &mut c.funs[0].body.end {
            End::Match(m) => &mut m.arms,
            e => panic!("{:?}", e),
        }
    }
    let refused = |change: &dyn Fn(&mut Code), message: &str| {
        let mut bad = good.clone();
        change(&mut bad);
        let e = verify(&bad).expect_err(message);
        assert!(e.contains(message), "{}\ninstead of {}", e, message);
    };
    refused(&|c| drop(arms(c).pop()), "the last arm has a guard");
    refused(&|c| drop(arms(c)[1].alts.pop()), "a match misses");
    refused(&|c| arms(c)[1].alts[1] = vec![Pat::Any], "bind different variables");
    refused(&|c| drop(arms(c)[1].body.stmts.pop()), "is not defined here");
    refused(&|c| arms(c)[0].body.end = End::Yield(vec![]), "0 values instead of 1");
    refused(&|c| arms(c)[0].body.end = End::Yield(vec![Atom::Lit(Lit::Bool(true))]), "operand");
    refused(&|c| arms(c)[0].body.stmts.push(Stmt::Do(Op::Some(Atom::Here))), "nothing needs");
    refused(&|c| c.funs[0].flags.recursion = Recursion::None, "the flags are");
    refused(&|c| c.funs[0].params[1].assigned = false, "cannot be assigned");
    refused(&|c| c.funs[0].loops = false, "`loops` is wrong");
    refused(&|c| c.funs[0].vars[1].name = "v".into(), "two variables are called v");
    refused(&|c| c.actions[1] = ProdAction::Run(FunId(0)), "of another kind");
}
