//! Effects, handlers and guarded terminals (docs/DESIGN.md §3.6, §3.8) in the interpreter.
//! tests/cross/effects.polyacc and effects_repair.polyacc hold the cases that the generated parsers
//! will be compared on; tests/conformance.rs runs them.

use polyacc::interp::{cross_output, Interp};
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn polyacc(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_polyacc")).args(args).current_dir(ROOT).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn read(path: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(ROOT).join(path)).unwrap()
}

fn check(name: &str, src: &str) -> (polyacc::elab::Checked, polyacc::grammar::Grammar, polyacc::grammar::Variants) {
    let out = polyacc::check(name, src);
    let (Some(c), Some((g, v))) = (out.checked, out.grammar) else { panic!("{}: errors", name) };
    (c, g, v)
}

fn interp(name: &str, src: &str, messages: Option<&str>) -> Interp {
    let (c, g, mut v) = check(name, src);
    if let Some(m) = messages {
        let (_, errors) = polyacc::apply_messages(&c, &g, &mut v, "messages", m);
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }
    Interp::new(c, g, v)
}

/// The result of `text`, or the message of the first error
fn parse(it: &Interp, start: &str, text: &str) -> String {
    match it.parse(0, start, text).unwrap() {
        Ok(v) => it.to_sexp(&v),
        Err(e) => format!("{}: {}", e.loc.start, e.message),
    }
}

/// Without typedef names, examples/c_effects.polyacc and c.polyacc give the same results.
/// (tests/cross/c_effects.inputs has the cases with typedef names.)
#[test]
fn c_effects_is_c() {
    let work = || {
        let inputs: Vec<(String, String)> = read("tests/cross/c.inputs")
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .map(|l| ("translation_unit".to_string(), l.replace("\\n", "\n")))
            .collect();
        let its = ["examples/c.polyacc", "examples/c_effects.polyacc"].map(|p| interp(p, &read(p), None));
        for settings in [&[][..], &["std=c17", "gnu=false"][..], &["std=c23", "gnu=true"][..]] {
            let [a, b] = its.each_ref().map(|it| {
                let config = it.config(&settings.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
                let out = cross_output(it, &|s| (s.to_string(), config), &inputs);
                // Token kinds are numbered differently, and TYPE_NAME is called "a name", in another place
let drop = |l: &str| ["\"TYPE_NAME\" ", " \"TYPE_NAME\"", " \"a name\"", "TYPE_NAME, "].iter().fold(l.to_string(), |l, x| l.replace(x, ""));
                out.lines().filter(|l| !l.starts_with("tokens ") && !l.starts_with("state ")).map(drop).collect::<Vec<_>>()
            });
            for (x, y) in a.iter().zip(&b) {
                assert_eq!(x, y, "{:?}", settings);
            }
            assert_eq!(a.len(), b.len());
        }
    };
    std::thread::Builder::new().stack_size(256 << 20).spawn(work).unwrap().join().unwrap();
}

#[test]
fn run_takes_initial_states() {
    let run = |init: &str| polyacc(&["run", "tests/cross/effects.polyacc", "-e", "T a; #;", "--compact", "--init", init]);
    let (code, out, err) = run("Counter = size([map_empty()]) + 4");
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, "[(Var :ty \"T\" :name \"a\" :id 0) (Expr (Fresh 5))]\n");
    for (init, message) in [
        ("Nope=1", "error: --init Nope: unknown handler `Nope` (handlers: Counter, Scopes, Marks)\n"),
        ("Counter", "error: --init takes <handler>=<expression>, not `Counter`\n"),
        ("Counter=\"x\"", "error: --init Counter: type mismatch: expected `int`, found `string`\n"),
        ("Counter=fail(\"no\")", "error: --init Counter: no\n"),
    ] {
        let (code, out, err) = run(init);
        assert_eq!((code, out.as_str(), err.as_str()), (2, "", message), "{}", init);
    }
}

#[test]
fn trace_shows_guards_and_states() {
    let (code, out, _) = polyacc(&["run", "tests/cross/effects.polyacc", "-e", "T a; #;", "--compact", "--trace"]);
    assert_eq!(code, 0);
    let lines: Vec<&str> = out.lines().filter(|l| l.starts_with("guard ") || l.starts_with("effect ") || l.contains("IDENT (")).collect();
    assert_eq!(
        lines,
        [
            "effect  Scopes = {Names :scopes [(Map (\"T\" true))] :asked 1}",
            "guard   IDENT (print) => false",
            "guard   IDENT (ty) => true",
            "shift   IDENT (ty)",
            "reduce  ty -> IDENT (ty)  => \"T\"",
            "effect  Scopes = {Names :scopes [(Map (\"T\" true) (\"a\" false))] :asked 1}",
            "effect  Counter = 2",
        ]
    );
}

#[test]
fn json_output() {
    let (code, out, _) = polyacc(&["run", "examples/c_effects.polyacc", "-e", "typedef int T; T x;", "--json", "--compact"]);
    assert_eq!(code, 0);
    assert!(out.contains("{\"ctor\":\"TypedefName\",\"args\":[\"T\"]"), "{}", out);
}

/// Until the built-in backends support effects and guards, they refuse them and write nothing.
#[test]
fn backends_refuse() {
    let dir = polyacc::files::temp_dir(&format!("polyacc-effects-test-{}", std::process::id())).unwrap();
    let guards = dir.join("g.polyacc");
    let effects = dir.join("e.polyacc");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&guards, "grammar G\ntoken ID(string) = /[a-z]+/\nstart s\nrule s = | x=ID if x == \"a\" { x }\n").unwrap();
    std::fs::write(&effects, "grammar E\neffect N = | next() -> int\nhandler H : N\n  state n: int = 0\n  | next() -> (n, n + 1)\ntoken \"a\"\nstart s\nrule s = | \"a\" { next() }\n").unwrap();
    let out_dir = dir.join("out");
    for (target, name) in [("python", "Python"), ("go", "Go"), ("rust", "Rust"), ("c", "C"), ("cpp", "C++"), ("ocaml", "OCaml"), ("ts", "TypeScript"), ("java", "Java")] {
        for (spec, what) in [("tests/cross/effects.polyacc", "effects and guarded terminals are"), (guards.to_str().unwrap(), "guarded terminals are"), (effects.to_str().unwrap(), "effects are")] {
            let (code, _, err) = polyacc(&["build", spec, "-t", target, "-o", out_dir.to_str().unwrap()]);
            assert_eq!((code, err.as_str()), (1, format!("error: {} not supported by the {} backend yet\n", what, name).as_str()), "{} {}", target, spec);
        }
    }
    let wrote = out_dir.exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!wrote);
}

const TYPES: &str = r#"
grammar T

effect Types = | declare(string) -> () | is_type(string) -> bool
handler Names : Types
  state names: Map<string, bool> = map_set(map_empty(), "T", true)
  | declare(n) -> ((), map_set(names, n, true))
  | is_type(n) -> (match map_get(names, n) with Some(b) -> b | None -> false, names)

token IDENT(string) = /[a-zA-Z]+/
token "*" ";" "type"
skip / /

start prog

type Item = Var(string, string) | Mul(string, string) | Type(string)

rule prog = | xs=list(item) { xs }

rule item =
  | t=IDENT if is_type(t) "*" x=IDENT ";" { Var(t, x) }
  | a=IDENT "*" b=IDENT ";"               { Mul(a, b) }
  | "type" n=IDENT ";"                    { declare(n); Type(n) }

"#;

#[test]
fn test_declarations() {
    let ok = "test prog \"a * b; type a; a * b; T * b;\" = [Mul(\"a\", \"b\"), Type(\"a\"), Var(\"a\", \"b\"), Var(\"T\", \"b\")]\n";
    let it = interp("t.polyacc", &format!("{}{}test prog \"T b;\" fails \"expected \\\"*\\\"\"\ntest prog \"a * b;\" = [Var(\"a\", \"b\")]\n", TYPES, ok), None);
    assert_eq!(it.run_test(0), Ok(()));
    assert_eq!(it.run_test(1), Ok(()));
    assert!(it.run_test(2).unwrap_err().contains("(Mul \"a\" \"b\")"));
}

/// `.messages`: a sentence can take a token through a guarded occurrence, by its shown name
#[test]
fn messages() {
    let messages = "prog: \"goto\" IDENT (label) EOF\nA semicolon must follow the label.\n\nprog: \"typedef\" IDENT\nOnly types stand here.\n";
    let it = interp("effects.polyacc", &read("tests/cross/effects.polyacc"), Some(messages));
    assert_eq!(parse(&it, "prog", "x: goto x x"), "1:11: A semicolon must follow the label.");
    // The message holds for a token whose guard fails
    assert_eq!(parse(&it, "prog", "x: typedef x y;"), "1:12: Only types stand here.");
}

#[test]
fn messages_reject() {
    let src = read("tests/cross/effects.polyacc");
    let (c, g, mut v) = check("effects.polyacc", &src);
    // No token is erroneous as a guarded occurrence: the plain one is
    let (_, errors) = polyacc::apply_messages(&c, &g, &mut v, "messages", "prog: \"typedef\" IDENT (ty)\nNo.\n\nprog: \"goto\" IDENT (nope) EOF\nNo.\n");
    println!("{}", errors.join("\n"));
    assert_eq!(errors.len(), 2, "{}", errors.join("\n"));
}

/// The template of `list-errors` is one that `--messages` reads
#[test]
fn messages_template() {
    let (code, out, _) = polyacc(&["list-errors", "tests/cross/effects.polyacc"]);
    assert_eq!(code, 0);
    assert!(out.contains("\nprog: \"goto\" IDENT (label) EOF\n"), "{}", out);
    interp("effects.polyacc", &read("tests/cross/effects.polyacc"), Some(&out));
}

/// LALR(1) lookaheads are merged: after `b c`, the table offers the reduction to `x` for a guarded
/// `ID` too, which fits only after `a c`. The guard must not be evaluated there.
#[test]
fn guards_only_where_the_token_fits() {
    let src = r#"
grammar P
token ID(string) = /[d-z]+/
token "a" "b" "c" "!"
skip / /
start s
fn special(n: string) -> bool = if n == "stop" then fail("asked") else n == "yes"
rule s =
  | "a" x n=ID if special(n) { "guarded " ++ n }
  | "a" y n=ID               { "plain " ++ n }
  | "b" x "!"                { "none" }
  | "b" y n=ID               { "b " ++ n }
rule x = | "c" { () }
rule y = | "c" { () }
"#;
    let it = interp("p.polyacc", src, None);
    for (text, want) in [("a c yes", "\"guarded yes\""), ("a c no", "\"plain no\""), ("a c stop", "1:5: asked"), ("b c !", "\"none\""), ("b c yes", "\"b yes\""), ("b c stop", "\"b stop\"")] {
        assert_eq!(parse(&it, "s", text), want, "{}", text);
    }
}

/// Recovery that keeps the lookahead classifies it again, with the states it went back to.
#[test]
fn recovery_classifies_again() {
    let src = r#"
grammar R
effect Types = | hide(string) -> () | is_type(string) -> bool
handler Names : Types
  state types: List<string> = ["T"]
  | hide(n)    -> ((), without(types, n))
  | is_type(n) -> (has(types, n), types)
fn has(xs: List<string>, n: string) -> bool = match xs with [] -> false | [x, ..r] -> x == n || has(r, n)
fn without(xs: List<string>, n: string) -> List<string> =
  match xs with [] -> [] | [x, ..r] -> if x == n then without(r, n) else [x, ..without(r, n)]
token ID(string) = /[A-Za-z]+/
token "try" "hide" "{" "}" ";"
skip / /
start s
rule s = | "try" b=body t=ID if is_type(t) { (b, t) }
rule body =
  | "{" xs=list(decl) "}" { xs }
  | error                 { ["error"] }
rule decl =
  | "hide" n=ID ";"           { hide(n); "hide " ++ n }
  | t=ID if is_type(t) x=ID ";" { t ++ " " ++ x }
"#;
    let it = interp("r.polyacc", src, None);
    let run = |text: &str| {
        let r = it.try_parse(0, "s", text).unwrap();
        (r.value.map(|v| it.to_sexp(&v)), r.errors.iter().map(|e| format!("{}: {}", e.loc.start, e.message)).collect::<Vec<_>>(), r.states.iter().map(|s| it.to_sexp(s)).collect::<Vec<_>>())
    };
    assert_eq!(run("try { T a; } T").0.unwrap(), "#([\"T a\"] \"T\")");
    // `T` is no type in the braces, so it is an error; without them it is one again
    let (value, errors, states) = run("try { hide T; T");
    assert_eq!(value.unwrap(), "#([\"error\"] \"T\")");
    assert_eq!(errors.len(), 1, "{:?}", errors);
    assert!(errors[0].starts_with("1:15: ") && errors[0].ends_with("found ID"), "{:?}", errors);
    assert_eq!(states, ["[\"T\"]"]);
}

#[test]
fn groups_run_in_order() {
    let (code, out, _) = polyacc(&["test", "tests/run/group_effects.polyacc"]);
    assert_eq!(code, 0, "{}", out);
}
