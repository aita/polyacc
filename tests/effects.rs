//! Effects, handlers and guarded terminals (docs/DESIGN.md §3.6, §3.8) in the interpreter.
//! tests/cross/effects.polypact and effects_repair.polypact hold the cases that the generated parsers
//! will be compared on; tests/conformance.rs runs them.

use polypact::interp::{cross_output, Interp};
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn polypact(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_polypact")).args(args).current_dir(ROOT).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn read(path: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(ROOT).join(path)).unwrap()
}

fn check(name: &str, src: &str) -> (polypact::elab::Checked, polypact::grammar::Grammar, polypact::grammar::Variants) {
    let out = polypact::check(name, src);
    let (Some(c), Some((g, v))) = (out.checked, out.grammar) else { panic!("{}: errors", name) };
    (c, g, v)
}

fn interp(name: &str, src: &str) -> Interp {
    let (c, g, v) = check(name, src);
    Interp::new(c, g, v)
}

/// The result of `text`, or the message of the first error
fn parse(it: &Interp, start: &str, text: &str) -> String {
    match it.parse(0, start, text, 1).unwrap().into_result() {
        Ok(v) => it.to_sexp(&v),
        Err(e) => format!("{}: {}", e.loc.start, e.message),
    }
}

/// Without typedef names, examples/c/c_effects.polypact and c.polypact give the same results.
/// (tests/cross/c_effects.inputs has the cases with typedef names.)
#[test]
fn c_effects_is_c() {
    let work = || {
        let inputs: Vec<(String, String)> = read("tests/cross/c.inputs")
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .map(|l| ("translation_unit".to_string(), l.replace("\\n", "\n")))
            .collect();
        let its = ["examples/c/c.polypact", "examples/c/c_effects.polypact"].map(|p| interp(p, &read(p)));
        for settings in [&[][..], &["std=c17", "gnu=false"][..], &["std=c23", "gnu=true"][..]] {
            let [a, b] = its.each_ref().map(|it| {
                let config = it.config(&settings.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
                let out = cross_output(it, &|s| (s.to_string(), config), &inputs);
                // Token kinds are numbered differently, and TYPE_NAME is called "a name", in another place
let drop = |l: &str| ["\"TYPE_NAME\" ", " \"TYPE_NAME\"", " \"a name\"", "TYPE_NAME, "].iter().fold(l.to_string(), |l, x| l.replace(x, ""));
                // What is found after an error depends on the token that a repair takes, which may be a TYPE_NAME
                let mut error = false;
                let first = |l: &&str| {
                    let again = error && l.starts_with("error ");
                    error = !l.starts_with("# ") && (error || l.starts_with("error "));
                    !again && !l.starts_with("tokens ") && !l.starts_with("state ")
                };
                out.lines().filter(first).map(drop).collect::<Vec<_>>()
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
    let run = |init: &str| polypact(&["run", "tests/cross/effects.polypact", "-e", "T a; #;", "--compact", "--init", init]);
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
    let (code, out, _) = polypact(&["run", "tests/cross/effects.polypact", "-e", "T a; #;", "--compact", "--trace"]);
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
    let (code, out, _) = polypact(&["run", "examples/c/c_effects.polypact", "-e", "typedef int T; T x;", "--json", "--compact"]);
    assert_eq!(code, 0);
    assert!(out.contains("{\"ctor\":\"TypedefName\",\"args\":[\"T\"]"), "{}", out);
}

/// `fail` with a location in an action, the clause of a handler and a guard
#[test]
fn fail_takes_a_location() {
    let src = r#"
grammar G
type E = Name(string)
effect Names = | add(string, loc) -> () | known(string, loc) -> bool
handler H(names: List<string> = []) : Names =
  | add(n, l)   -> if n == "x" then fail("no x", loc: l) else names := [n, ..names]
  | known(n, l) -> allowed(n, l)
fn allowed(n: string, l: loc) -> bool = if n == "bad" then fail("not " ++ n, loc: l) else n == "ok"
token NAME(string) = /[a-z]+/
token "," "!"
skip / /
start s
rule s = | a=e "," b=e -> fail("bad b", loc: loc_of(b)) | "!" last=NAME n=NAME -> add(n, $loc(n)); ()
rule e = | n=NAME if known(n, $loc(n)) -> Name(n)
"#;
    let it = interp("g.polypact", src);
    for (text, want) in [("ok, ok", "1:5: bad b"), ("ok, bad", "1:5: not bad"), ("! a  x", "1:6: no x"), ("! a b", "()")] {
        assert_eq!(parse(&it, "s", text), want, "{}", text);
    }
}

/// Until the built-in backends support effects and guards, they refuse them and write nothing.
#[test]
fn backends_refuse() {
    let dir = polypact::files::temp_dir(&format!("polypact-effects-test-{}", std::process::id())).unwrap();
    let guards = dir.join("g.polypact");
    let effects = dir.join("e.polypact");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&guards, "grammar G\ntoken ID(string) = /[a-z]+/\nstart s\nrule s = | x=ID if x == \"a\" -> x\n").unwrap();
    std::fs::write(&effects, "grammar E\neffect N = | next() -> int\nhandler H(n: int = 0) : N =\n  | next() -> n := n + 1; n - 1\ntoken \"a\"\nstart s\nrule s = | \"a\" -> next()\n").unwrap();
    let out_dir = dir.join("out");
    for (target, name) in [("python", "Python"), ("go", "Go"), ("rust", "Rust"), ("c", "C"), ("cpp", "C++"), ("ocaml", "OCaml"), ("ts", "TypeScript"), ("java", "Java")] {
        for (spec, what) in [("tests/cross/effects.polypact", "effects and guarded terminals are"), (guards.to_str().unwrap(), "guarded terminals are"), (effects.to_str().unwrap(), "effects are")] {
            let (code, _, err) = polypact(&["build", spec, "-t", target, "-o", out_dir.to_str().unwrap()]);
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
handler Names(names: Map<string, bool> = map_set(map_empty(), "T", true)) : Types =
  | declare(n) -> names := map_set(names, n, true)
  | is_type(n) -> match map_get(names, n) with Some(b) -> b | None -> false

token IDENT(string) = /[a-zA-Z]+/
token "*" ";" "type"
skip / /

start prog

type Item = Var(string, string) | Mul(string, string) | Type(string)

rule prog = | xs=list(item) -> xs

rule item =
  | t=IDENT if is_type(t) "*" x=IDENT ";" -> Var(t, x)
  | a=IDENT "*" b=IDENT ";"               -> Mul(a, b)
  | "type" n=IDENT ";"                    -> declare(n); Type(n)

"#;

#[test]
fn test_declarations() {
    let ok = "test prog \"a * b; type a; a * b; T * b;\" = [Mul(\"a\", \"b\"), Type(\"a\"), Var(\"a\", \"b\"), Var(\"T\", \"b\")]\n";
    let it = interp("t.polypact", &format!("{}{}test prog \"T b;\" fails \"expected \\\"*\\\"\"\ntest prog \"a * b;\" = [Var(\"a\", \"b\")]\n", TYPES, ok));
    assert_eq!(it.run_test(0), Ok(()));
    assert_eq!(it.run_test(1), Ok(()));
    assert!(it.run_test(2).unwrap_err().contains("(Mul \"a\" \"b\")"));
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
  | "a" x n=ID if special(n) -> "guarded " ++ n
  | "a" y n=ID               -> "plain " ++ n
  | "b" x "!"                -> "none"
  | "b" y n=ID               -> "b " ++ n
rule x = | "c" -> ()
rule y = | "c" -> ()
"#;
    let it = interp("p.polypact", src);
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
handler Names(types: List<string> = ["T"]) : Types =
  | hide(n)    -> types := without(types, n)
  | is_type(n) -> has(types, n)
fn has(xs: List<string>, n: string) -> bool = match xs with [] -> false | [x, ..r] -> x == n || has(r, n)
fn without(xs: List<string>, n: string) -> List<string> =
  match xs with [] -> [] | [x, ..r] -> if x == n then without(r, n) else [x, ..without(r, n)]
token ID(string) = /[A-Za-z]+/
token "try" "hide" "{" "}" ";"
skip / /
start s
rule s = | "try" b=body t=ID if is_type(t) -> (b, t)
rule body =
  | "{" xs=list(decl) "}" -> xs
  | error                 -> ["error"]
rule decl =
  | "hide" n=ID ";"           -> hide(n); "hide " ++ n
  | t=ID if is_type(t) x=ID ";" -> t ++ " " ++ x
"#;
    let it = interp("r.polypact", src);
    let run = |text: &str| {
        let r = it.parse(0, "s", text, 0).unwrap();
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
    let (code, out, _) = polypact(&["test", "tests/run/group_effects.polypact"]);
    assert_eq!(code, 0, "{}", out);
}

/// Where the parser can only reduce, the effects of the action come before the next token is read:
/// those of a marker, and those of the end of a statement. An empty rule that only makes a value
/// waits for the token.
#[test]
fn effects_before_the_next_token() {
    let src = r##"
grammar Early
effect Log =
  | note(string) -> ()
handler Seen(names: List<string> = []) : Log =
  | note(n) -> names := [n, ..names]
token NAME(string) = /[a-z]+/
token "{" "}" ";" "#"
skip /[ \n]+/
start prog
rule prog = | xs=list(item) -> xs
rule item =
  | "{" open n=NAME "}" -> n
  | n=NAME ";" -> note(n); n
  | "#" xs=nothing n=NAME -> concat([n, ..xs])
rule open = | -> note("{")
rule nothing = | -> [""]
"##;
    let dir = std::env::temp_dir().join(format!("polypact-early-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("early.polypact");
    std::fs::write(&file, src).unwrap();
    let (code, out, err) = polypact(&["run", file.to_str().unwrap(), "-e", "{ a } b; # c", "--trace"]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(code, 0, "{}", err);
    let steps: Vec<String> = format!("{}{}", out, err).lines().filter(|l| ["read", "effect", "reduce  nothing"].iter().any(|p| l.starts_with(p))).map(|l| l.split(" at ").next().unwrap().to_string()).collect();
    let want = [
        r#"read    "{" "{""#,
        r#"effect  Seen = ["{"]"#,
        r#"read    NAME "a""#,
        r#"read    "}" "}""#,
        r#"read    NAME "b""#,
        r#"read    ";" ";""#,
        r#"effect  Seen = ["b" "{"]"#,
        r##"read    "#" "#""##,
        r#"read    NAME "c""#,
        r#"reduce  nothing ->   => [""]"#,
        r#"read    end of input """#,
    ];
    assert_eq!(steps, want);
}
