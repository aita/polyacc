//! `polypact run`: the interpreter from the command line. Its output for every cross-language
//! test case is checked against the generated parsers in `tests/cross.rs`.

use std::process::Command;

/// Run polypact with `args`: (exit code, stdout, stderr)
fn polypact(args: &[&str], stdin: Option<&str>) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_polypact"));
    cmd.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    {
        use std::io::Write;
        let mut input = child.stdin.take().unwrap();
        input.write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn prints_the_value() {
    let (code, out, err) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1 + 2 * x", "--compact"], None);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Binop :op Mul :lhs (Num 2) :rhs (Var \"x\")))}\n");
}

#[test]
fn breaks_long_values() {
    let (code, out, _) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1 + 2 * (3 - x)"], None);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "{Program\n  :defs []\n  :main (Binop\n          :op Add\n          :lhs (Num 1)\n          :rhs (Binop :op Mul :lhs (Num 2) :rhs (Binop :op Sub :lhs (Num 3) :rhs (Var \"x\"))))}\n"
    );
}

#[test]
fn reports_errors_and_recovers() {
    let (code, out, err) = polypact(&["run", "tests/python/recover.polypact", "-e", "print 1 +; x = 2;", "--compact"], None);
    assert_eq!(code, 1);
    assert_eq!(err, "<-e>:1:10: error: expected an expr after `+`, found \";\"\n");
    assert!(out.starts_with("[(Bad :msg "), "{}", out);
    assert!(out.ends_with(" (Assign \"x\" (Num 2))]\n"), "{}", out);
}

#[test]
fn strict_mode_and_stdin() {
    let (code, out, err) = polypact(&["run", "examples/calc/calc.polypact", "--max-errors", "1"], Some("1 +\n"));
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(err, "<stdin>:2:1: error: expected an expression after `+`, found end of input\n");
}

#[test]
fn tokens() {
    // A list of tokens as S-expressions, laid out as values are
    let (code, out, _) = polypact(&["run", "examples/calc/calc.polypact", "--tokens", "-e", "1 + x"], None);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "[{Token :kind \"NUM\" :text \"1\" :value 1 :loc @1:1-1:2}\n  {Token :kind \"\\\"+\\\"\" :text \"+\" :loc @1:3-1:4}\n  \
         {Token :kind \"IDENT\" :text \"x\" :value \"x\" :loc @1:5-1:6}\n  {Token :kind \"end of input\" :text \"\" :loc @1:6-1:6}]\n"
    );
    let (code, out, _) = polypact(&["run", "examples/calc/calc.polypact", "--tokens", "-e", "1$", "--compact", "--no-locs"], None);
    assert_eq!(code, 1); // a lexical error
    assert_eq!(
        out,
        "[{Token :kind \"NUM\" :text \"1\" :value 1} {Token :kind \"error\" :text \"$\" :value {SyntaxError :loc @1:2-1:3 \
         :message \"unexpected character '$'\" :expected [] :found \"'$'\"}} {Token :kind \"end of input\" :text \"\"}]\n"
    );
    // The tab-separated listing
    let (code, out, _) = polypact(&["run", "examples/calc/calc.polypact", "--tokens", "--table", "-e", "1 + x"], None);
    assert_eq!(code, 0);
    assert_eq!(out, "1:1-1:2\tNUM\t\"1\"\n1:3-1:4\t\"+\"\t\"+\"\n1:5-1:6\tIDENT\t\"x\"\n1:6-1:6\tend of input\t\"\"\n");
}

/// The elements of a JSON array of objects, each as its list of keys (a tiny reader for the
/// output of `--tokens --json`)
fn json_objects_keys(json: &str) -> Vec<Vec<String>> {
    let cs: Vec<char> = json.chars().collect();
    let (mut depth, mut out, mut i) = (0, Vec::new(), 0);
    let mut expect_key = false;
    while i < cs.len() {
        match cs[i] {
            '[' => depth += 1,
            ']' => depth -= 1,
            '{' => {
                depth += 1;
                if depth == 2 {
                    out.push(Vec::new());
                    expect_key = true;
                }
            }
            '}' => depth -= 1,
            ',' if depth == 2 => expect_key = true,
            '"' => {
                let start = i + 1;
                i += 1;
                while cs[i] != '"' {
                    if cs[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if depth == 2 && expect_key {
                    out.last_mut().unwrap().push(cs[start..i].iter().collect());
                    expect_key = false;
                }
            }
            c if depth == 1 && !c.is_whitespace() && c != ',' => panic!("an element that is not an object: {:?}", c),
            _ => {}
        }
        i += 1;
    }
    out
}

#[test]
fn tokens_json_are_objects() {
    // Every token is an object {kind, text, value?, loc}, whatever the layout
    for extra in [&[][..], &["--compact"][..], &["--width", "20"][..], &["--width", "200", "--indent", "4"][..]] {
        let args = [&["run", "examples/calc/calc.polypact", "--tokens", "--json", "-e", "1 + x $"][..], extra].concat();
        let (code, out, _) = polypact(&args, None);
        assert_eq!(code, 1);
        let objs = json_objects_keys(&out);
        assert_eq!(objs.len(), 5, "{}", out);
        for (k, keys) in objs.iter().enumerate() {
            let want: &[&str] = if k == 1 || k == 4 { &["kind", "text", "loc"] } else { &["kind", "text", "value", "loc"] };
            assert_eq!(keys, want, "token {} of {}", k, out);
        }
    }
    // The default layout: one token per line when the array does not fit
    let (_, out, _) = polypact(&["run", "examples/calc/calc.polypact", "--tokens", "--json", "--no-locs", "-e", "1 + x"], None);
    assert_eq!(out, "[\n  {\"kind\": \"NUM\", \"text\": \"1\", \"value\": 1},\n  {\"kind\": \"\\\"+\\\"\", \"text\": \"+\"},\n  \
         {\"kind\": \"IDENT\", \"text\": \"x\", \"value\": \"x\"},\n  {\"kind\": \"end of input\", \"text\": \"\"}\n]\n");
}

#[test]
fn widths_and_indents() {
    let run = |extra: &[&str]| {
        let (code, out, _) = polypact(&[&["run", "examples/calc/calc.polypact", "-e", "1 + 2 * x"][..], extra].concat(), None);
        assert_eq!(code, 0);
        out
    };
    assert_eq!(
        run(&["--width", "20"]),
        "{Program\n  :defs []\n  :main (Binop\n          :op Add\n          :lhs (Num\n                 1)\n          :rhs (Binop\n                 :op Mul\n                 \
         :lhs (Num\n                        2)\n                 :rhs (Var\n                        \"x\")))}\n"
    );
    assert_eq!(
        run(&["--width", "40"]),
        "{Program\n  :defs []\n  :main (Binop\n          :op Add\n          :lhs (Num 1)\n          :rhs (Binop\n                 :op Mul\n                 \
         :lhs (Num 2)\n                 :rhs (Var \"x\")))}\n"
    );
    assert_eq!(run(&["--width", "100"]), "{Program\n  :defs []\n  :main (Binop :op Add :lhs (Num 1) :rhs (Binop :op Mul :lhs (Num 2) :rhs (Var \"x\")))}\n");
    assert_eq!(run(&[]), run(&["--width", "100", "--indent", "2"]));
    assert_eq!(
        run(&["--width", "40", "--indent", "4"]),
        "{Program\n    :defs []\n    :main (Binop\n              :op Add\n              :lhs (Num 1)\n              :rhs (Binop\n                       \
         :op Mul\n                       :lhs (Num 2)\n                       :rhs (Var \"x\")))}\n"
    );
    // Indent 0 is --compact
    assert_eq!(run(&["--indent", "0"]), run(&["--compact"]));
    // JSON: an object or array stays on one line if it fits from where it starts
    let json = |extra: &[&str]| run(&[&["--json", "--no-locs"][..], extra].concat());
    let one = "{\"defs\": [], \"main\": {\"ctor\": \"Binop\", \"fields\": {\"op\": \"Add\", \"lhs\": {\"ctor\": \"Num\", \"args\": [1]}, \
               \"rhs\": {\"ctor\": \"Binop\", \"fields\": {\"op\": \"Mul\", \"lhs\": {\"ctor\": \"Num\", \"args\": [2]}, \"rhs\": {\"ctor\": \"Var\", \"args\": [\"x\"]}}}}}}\n";
    assert_eq!(json(&["--width", "250"]), one);
    assert_eq!(
        json(&["--width", "100"]),
        "{\n  \"defs\": [],\n  \"main\": {\n    \"ctor\": \"Binop\",\n    \"fields\": {\n      \"op\": \"Add\",\n      \"lhs\": {\"ctor\": \"Num\", \"args\": [1]},\n      \
         \"rhs\": {\n        \"ctor\": \"Binop\",\n        \"fields\": {\n          \"op\": \"Mul\",\n          \"lhs\": {\"ctor\": \"Num\", \"args\": [2]},\n          \
         \"rhs\": {\"ctor\": \"Var\", \"args\": [\"x\"]}\n        }\n      }\n    }\n  }\n}\n"
    );
    for (width, indent) in [(20, 2), (40, 2), (40, 4), (100, 4)] {
        let out = json(&["--width", &width.to_string(), "--indent", &indent.to_string()]);
        // Within the width, except an atom that cannot be broken
        assert!(out.lines().all(|l| l.chars().count() <= width + 1 || !l.contains(['{', '['])), "{}", out);
        assert!(out.contains(&format!("\n{}\"main\": {{\n", " ".repeat(indent))), "{}", out);
    }
    let j40 = json(&["--width", "40", "--indent", "4"]);
    assert!(j40.contains("\n            \"lhs\": {\n                \"ctor\": \"Num\",\n                \"args\": [1]\n            },\n"), "{}", j40);
    let j20 = json(&["--width", "20"]);
    assert!(j20.contains("\n            \"args\": [\n              2\n            ]\n"), "{}", j20);
    assert_eq!(json(&["--indent", "0"]), json(&["--compact"]));
}

#[test]
fn lex_prints_tokens() {
    let dir = polypact::files::temp_dir(&format!("polypact-run-lex-{}", std::process::id())).unwrap();
    let input = dir.join("in.txt");
    std::fs::write(&input, "1 + $").unwrap();
    let path = input.to_str().unwrap();
    let (code, out, err) = polypact(&["lex", "examples/calc/calc.polypact", path, "--table"], None);
    assert_eq!(code, 1);
    assert_eq!(out, "1:1-1:2\tNUM\t\"1\"\n1:3-1:4\t\"+\"\t\"+\"\n1:5-1:6\terror\t\"$\"\n1:6-1:6\tend of input\t\"\"\n");
    assert_eq!(err, format!("{}:1:5: error: unexpected character '$'\n", path));
    let (_, out, _) = polypact(&["lex", "examples/calc/calc.polypact", path, "--compact", "--no-locs"], None);
    assert!(out.starts_with("[{Token :kind \"NUM\" :text \"1\" :value 1} "), "{}", out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn trace() {
    let (code, out, _) = polypact(&["run", "examples/calc/calc.polypact", "--trace", "-e", "1+2"], None);
    assert_eq!(code, 0);
    for line in [
        "read    NUM \"1\" at 1:1-1:2",
        "shift   NUM",
        "reduce  expr -> NUM  => (Num 1)",
        "reduce  expr -> expr \"+\" expr  => (Binop :op Add :lhs (Num 1) :rhs (Num 2))",
        "accept  {Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}",
    ] {
        assert!(out.lines().any(|l| l == line), "missing {:?} in\n{}", line, out);
    }
    let (_, out, _) = polypact(&["run", "examples/calc/calc.polypact", "--trace-items", "-e", "1"], None);
    assert!(out.contains("\n    expr -> NUM .\n"), "{}", out);
}

#[test]
fn features_and_start_rules() {
    let (code, _, err) = polypact(&["run", "tests/cross/dialects.polypact", "-e", "x", "-F", "nope"], None);
    assert_eq!((code, err.as_str()), (2, "error: unknown feature `nope` (features: ext, level)\n"));
    let (code, _, err) = polypact(&["run", "tests/cross/dialects.polypact", "-e", "x", "-F", "level=huge"], None);
    assert_eq!((code, err.as_str()), (2, "error: feature `level` has no value `huge` (values: basic | middle | full)\n"));
    let (code, _, err) = polypact(&["run", "examples/c/c_pp.polypact", "-e", "1", "--start", "nope"], None);
    assert_eq!(code, 2);
    assert!(err.starts_with("error: `nope` is not a start rule (start rules: "), "{}", err);
}

#[test]
fn externs_are_unavailable() {
    let (code, _, err) = polypact(&["run", "tests/cross/strs.polypact", "-e", "\"a\";", "--max-errors", "1"], None);
    assert_eq!(code, 1);
    assert_eq!(err, "<-e>:1:1: error: extern `unquote` is not available in `polypact run`\n");
}

#[test]
fn specs_whose_tests_pass() {
    for name in ["list_guards", "match_layout", "token_values"] {
        let (code, out, err) = polypact(&["test", &format!("tests/run/{}.polypact", name)], None);
        assert_eq!((code, err.as_str()), (0, ""), "{}: {}", name, out);
        assert!(out.contains(" passed; 0 failed\n") && !out.contains("\n0 passed"), "{}: {}", name, out);
    }
}

#[test]
fn spec_tests() {
    let (code, out, _) = polypact(&["test", "examples/calc/calc.polypact"], None);
    assert_eq!(code, 0, "{}", out);
    assert!(out.ends_with("5 passed; 0 failed\n"), "{}", out);
    let (code, out, _) = polypact(&["test", "tests/run/tests.polypact"], None);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "tests/run/tests.polypact:18:1: test e \"1\" ... ok
tests/run/tests.polypact:19:1: test e \"1\" ... FAILED
  expected: (N 2)
     found: (N 1)
tests/run/tests.polypact:20:1: test e \"1 + 2\" ... ok
tests/run/tests.polypact:21:1: test e \"1 + 2\" ... ok
tests/run/tests.polypact:23:1: test e \"1 + 2\" ... FAILED
  expected an error, but the input was accepted: (P (N 1) (N 2))
tests/run/tests.polypact:25:1: test e \"1\" ... FAILED
  expected an error, but the input was accepted: (N 1)
3 passed; 3 failed
"
    );
}

/// The widest tuple type has 12 elements, too (tests/ui/tuple_size.polypact has the expression)
#[test]
fn tuple_types() {
    let check = |n: usize| polypact::check("t.polypact", &format!("grammar T\ntype T = C(({}))\nstart a\nrule a = -> 1\n", vec!["int"; n].join(", ")));
    assert!(!check(12).diags.has_errors());
    assert!(check(13).diags.items[0].message.contains("at most 12 elements, this one has 13"));
}

/// Tests do not compare locations, not those that are values either
#[test]
fn tests_and_locations() {
    let (code, out, _) = polypact(&["test", "tests/run/test_locs.polypact"], None);
    assert_eq!(code, 1);
    let results: Vec<bool> = out.lines().filter(|l| l.contains(": test ")).map(|l| l.ends_with(" ok")).collect();
    assert_eq!(results, [true, false, true], "{}", out);
}

/// The lexical contexts in `graph --lexer` and `dump`
#[test]
fn lexical_contexts() {
    let (code, out, _) = polypact(&["graph", "tests/cross/nesting.polypact", "--lexer"], None);
    assert_eq!(code, 0);
    assert!(out.contains("  q0 [label=\"0\\nmain\", style=bold];\n"), "{}", out);
    for text in ["\\nstring\", style=bold]", "\\ncomment\", style=bold]", "> string\"]", "(skip) > comment\"]", "(skip) <\"]"] {
        assert!(out.contains(text), "no {:?} in {}", text, out);
    }
    let (code, out, _) = polypact(&["dump", "tests/cross/kept.polypact"], None);
    assert_eq!(code, 0);
    assert!(out.contains("\n# lexical contexts\n  main\n    NAME\n"), "{}", out);
    assert!(out.contains("\n    LINE (skip)\n"), "{}", out);
}

#[test]
fn graphviz() {
    let (code, out, _) = polypact(&["graph", "examples/calc/calc.polypact", "--state", "10", "--depth", "1"], None);
    assert_eq!(code, 0);
    assert!(out.starts_with("digraph lr {\n"), "{}", out);
    assert!(out.contains("  s10 [label=\"state 10\\lprogram -> list(def) expr .\\l"), "{}", out);
    assert!(out.contains("  s2 -> s10 [label=\"expr\", style=dashed];\n"), "{}", out);
    assert!(out.contains("  s10 -> s16 [label=\"\\\"+\\\"\"];\n"), "{}", out);
    // Only the neighbours of state 10
    assert_eq!(out.matches(" [label=\"state ").count(), 6, "{}", out);
    let (code, out, _) = polypact(&["graph", "examples/calc/calc.polypact", "--lexer"], None);
    assert_eq!(code, 0);
    assert!(out.contains("shape=doublecircle, label=\""), "{}", out);
    assert!(out.contains("[label=\"0-9\"]"), "{}", out);
    // The chosen state is filled; a start state stays bold (one `style` attribute)
    let (code, out, _) = polypact(&["graph", "examples/calc/calc.polypact", "--state", "0", "--depth", "0"], None);
    assert_eq!(code, 0);
    assert!(out.contains("\\l\", style=\"bold,filled\", fillcolor=lightyellow];\n"), "{}", out);
    assert_eq!(out.matches("style=").count(), 1, "{}", out);
    // The rules: groups and standard rules are not in the drawing, what they refer to is
    let (code, out, _) = polypact(&["graph", "tests/cross/sugar.polypact", "--rules"], None);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "digraph rules {
  rankdir=LR;
  node [shape=box, fontname=\"monospace\", fontsize=10];
  r0 [label=\"name\"];
  r1 [label=\"main\", style=bold];
  r2 [label=\"item\"];
  r3 [label=\"expr\"];
  r4 [label=\"atom\"];
  r5 [label=\"param\"];
  r17 [label=\"pair(NUM, IDENT)\"];
  r1 -> r2;
  r2 -> r3;
  r2 -> r4;
  r2 -> r17;
  r3 -> r0;
  r3 -> r3;
  r3 -> r4;
  r3 -> r5;
  r4 -> r3;
}
"
    );
    let (code, _, err) = polypact(&["graph", "examples/calc/calc.polypact", "--state", "9999"], None);
    assert_eq!(code, 2);
    assert!(err.starts_with("error: the automaton has "), "{}", err);
}

#[test]
fn trace_glr() {
    let dir = polypact::files::temp_dir(&format!("polypact-run-trace-glr-{}", std::process::id())).unwrap();
    let spec = dir.join("sums.polypact");
    let src = "#[glr]\n#[expect(1)]\ngrammar Sums\ntoken N(int) = /[0-9]+/ -> parse_int($text)\ntoken \"-\"\nskip / /\nstart e\n\
               rule e = | n=N -> trace(n) | a=e \"-\" b=e -> a - b\n";
    std::fs::write(&spec, src).unwrap();
    let run = |input: &str, more: &[&str]| polypact(&[&["run", spec.to_str().unwrap(), "-e", input][..], more].concat(), None);
    let (code, out, err) = run("3 - 2 - 1", &["--trace"]);
    assert_eq!((code, err.as_str()), (1, ""));
    let tail = "tie     e at 1:1-1:10\n  * e@1:1-1:6 \"-\" e@1:9-1:10\n  * e@1:1-1:2 \"-\" e@1:5-1:10\n\
                error   1:1: ambiguous input: 2 ways to read this as an e\nreject  1:1: ambiguous input: 2 ways to read this as an e\n";
    assert!(out.ends_with(tail), "{}", out);
    // Values and `trace` come at the end, and the items after their state
    let (code, out, _) = run("3 - 2", &["--trace-items"]);
    assert_eq!(code, 0);
    assert!(out.contains("\nshift   \"-\"  #1\n  #1 state ") && out.contains("\n    e -> e \"-\" . e\n"), "{}", out);
    assert!(out.ends_with("\ntrace   1:1-1:2: 3\ntrace   1:5-1:6: 2\naccept  1\n"), "{}", out);
    let (_, out, _) = run("3 - $ -", &["--trace", "--max-errors=1"]);
    assert!(out.ends_with("\nerror   1:5: unexpected character '$'\nstop    after 1 error\n"), "{}", out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn trace_builtin() {
    let (code, out, err) = polypact(&["run", "tests/run/trace.polypact", "-e", "1 + 2", "--compact"], None);
    assert_eq!(code, 0);
    assert_eq!(out, "(Add (N 1) (N 2))\n");
    assert_eq!(err, "trace 1:1-1:2: (N 1)\ntrace 1:5-1:6: (N 2)\ntrace 1:1-1:6: (N 2)\n");
    let (_, out, err) = polypact(&["run", "tests/run/trace.polypact", "-e", "1 + 2", "--trace"], None);
    assert_eq!(err, "");
    assert!(out.contains("trace   1:5-1:6: (N 2)\nreduce  e -> NUM  => (N 2)\n"), "{}", out);
}

#[test]
fn json_output() {
    let (code, out, err) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1 + 2", "--json", "--compact", "--no-locs"], None);
    assert_eq!(code, 0);
    assert_eq!(err, "");
    assert_eq!(
        out,
        "{\"defs\":[],\"main\":{\"ctor\":\"Binop\",\"fields\":{\"op\":\"Add\",\"lhs\":{\"ctor\":\"Num\",\"args\":[1]},\"rhs\":{\"ctor\":\"Num\",\"args\":[2]}}}}\n"
    );
    let (code, out, _) = polypact(&["run", "tests/run/trace.polypact", "-e", "1", "--json", "--compact"], None);
    assert_eq!(code, 0);
    assert_eq!(out, "{\"ctor\":\"N\",\"args\":[1],\"loc\":{\"start\":{\"line\":1,\"col\":1,\"offset\":0},\"end\":{\"line\":1,\"col\":2,\"offset\":1}}}\n");
    // Errors go to stderr as without --json
    let (code, out, err) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1 +", "--json", "--max-errors", "1"], None);
    assert_eq!(code, 1);
    assert_eq!(out, "");
    assert!(err.contains("error: expected an expression after `+`, found end of input"), "{}", err);
    let (code, _, err) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1", "--json", "--trace"], None);
    assert_eq!(code, 2);
    assert!(err.contains("--json cannot be used with --trace"), "{}", err);
    // Tokens
    let (code, out, _) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1+$", "--tokens", "--json", "--compact", "--no-locs"], None);
    // A lexical error fails the run, as with `polypact lex`
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "[{\"kind\":\"NUM\",\"text\":\"1\",\"value\":1},{\"kind\":\"\\\"+\\\"\",\"text\":\"+\"},\
         {\"kind\":\"error\",\"text\":\"$\",\"value\":{\"loc\":{\"start\":{\"line\":1,\"col\":3,\"offset\":2},\"end\":{\"line\":1,\"col\":4,\"offset\":3}},\
         \"message\":\"unexpected character '$'\",\"expected\":[],\"found\":\"'$'\"}},{\"kind\":\"end of input\",\"text\":\"\"}]\n"
    );
}

#[test]
fn deep_recursion_in_functions() {
    // A function walking a tree nested 8000 deep recurses past the 8 MiB stack of a main thread
    let input = format!("e {}1{}", "(1, ".repeat(8000), ")".repeat(8000));
    let (code, out, err) = polypact(&["run", "tests/cross/pact.polypact", "--compact", "--max-depth", "1000000"], Some(&input));
    assert_eq!((code, err.as_str(), out.as_str()), (0, "", "[(I 8001)]\n"));
}

#[test]
fn list_tails_are_shared() {
    // Matching `[x, ..rest]` down a list copies no tail: 100000 elements (a copy per step would
    // take 40 GB, as all the tails stay alive in the recursion)
    // A debug build's stack frames are too large for that depth
    let n = if cfg!(debug_assertions) { 20000 } else { 100000 };
    let input = format!("i {}", "0 ".repeat(n));
    let (code, out, err) = polypact(&["run", "tests/cross/pact.polypact", "--compact"], Some(&input));
    assert_eq!((code, err.as_str(), out.as_str()), (0, "", "[(I 0)]\n"));
}

#[test]
fn reports_and_levels() {
    // The reports of `#[check]` go to stderr, with their code if they have one; only errors
    // change the exit code. -W sets a diagnostic's level (by name or code), --werror makes
    // warnings errors. tests/cross/funs.polypact: a leaf 13 in a mirrored tree is an error FN01,
    // a leaf 7 a warning `lucky` (no code), a leaf 0 FN02 at level none, a leaf 5 a warning
    // without a diagnostic
    let args = ["run", "tests/cross/funs.polypact", "-e", "mirror <7 0>; rev a; mirror 5", "--compact"];
    let (code, out, err) = polypact(&args, None);
    assert_eq!((code, err.as_str()), (0, "<-e>:1:9: warning: lucky leaf 7\n<-e>:1:29: warning: five\n"));
    assert_eq!(out, "[(Tr (Node (Leaf 0) (Leaf 7))) (Text \"a\") (Tr (Leaf 5))]\n");
    let (code, _, err) = polypact(&[&args[..], &["--json"]].concat(), None);
    assert_eq!((code, err.as_str()), (0, "<-e>:1:9: warning: lucky leaf 7\n<-e>:1:29: warning: five\n"));
    let (code, _, err) = polypact(&[&args[..], &["--werror"]].concat(), None);
    assert_eq!((code, err.as_str()), (1, "<-e>:1:9: error: lucky leaf 7\n<-e>:1:29: error: five\n"));
    let (code, _, err) = polypact(&[&args[..], &["-W", "FN02=warning", "-W", "lucky=none"]].concat(), None);
    assert_eq!((code, err.as_str()), (0, "<-e>:1:11: warning[FN02]: zero leaf\n<-e>:1:29: warning: five\n"));
    // The limit is on the syntax errors: all reports are given
    let (code, out, err) = polypact(&[&args[..], &["--max-errors", "1", "-W", "zero=error"]].concat(), None);
    assert_eq!((code, out.as_str(), err.as_str()), (1, "[(Tr (Node (Leaf 0) (Leaf 7))) (Text \"a\") (Tr (Leaf 5))]\n", "<-e>:1:11: error[FN02]: zero leaf\n<-e>:1:9: warning: lucky leaf 7\n<-e>:1:29: warning: five\n"));
    let (code, _, err) = polypact(&[&args[..], &["-W", "FN09=none"]].concat(), None);
    assert_eq!(code, 2);
    assert!(err.contains("unknown diagnostic `FN09`"), "{}", err);
    let (code, _, err) = polypact(&[&args[..], &["-W", "zero=loud"]].concat(), None);
    assert_eq!(code, 2);
    assert!(err.contains("unknown level `loud`"), "{}", err);
}

#[test]
fn trace_runs_check() {
    // `#[check]` runs after a traced parse as after `polypact run`: its errors are shown and fail it
    let (code, out, err) = polypact(&["run", "tests/cross/funs.polypact", "-e", "mirror <13 2>", "--trace"], None);
    assert_eq!((code, err.as_str()), (1, ""));
    assert!(out.ends_with("accept  [(Tr (Node (Leaf 2) (Leaf 13)))]\nerror[FN01] 1:9: unlucky leaf\n"), "{}", out);
    let (code, _, _) = polypact(&["run", "tests/cross/funs.polypact", "-e", "mirror <13 2>"], None);
    assert_eq!(code, 1);
    let (code, _, _) = polypact(&["run", "tests/cross/funs.polypact", "-e", "mirror <12 2>", "--trace"], None);
    assert_eq!(code, 0);
}

#[test]
fn deeply_nested_values() {
    // 200000 nested `Neg`: printing, JSON and dropping the value recurse, which overflowed the
    // main thread's stack
    let n = 200_000;
    let input = format!("{}1", "-".repeat(n));
    let (code, out, err) = polypact(&["run", "examples/calc/calc.polypact", "--compact", "--max-depth", "1000000"], Some(&input));
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out.len(), "{Program :defs [] :main }\n".len() + n * "(Neg )".len() + "(Num 1)".len());
    let (code, out, _) = polypact(&["run", "examples/calc/calc.polypact", "--compact", "--json", "--no-locs", "--max-depth", "1000000"], Some(&input));
    assert_eq!(code, 0);
    assert!(out.ends_with(&format!("{{\"ctor\":\"Num\",\"args\":[1]}}{}}}\n", "]}".repeat(n))), "{}", &out[out.len() - 100..]);
}

#[test]
fn trace_shows_every_error() {
    // A lexer error is reported when its token is read (it was "not reported: too close to the
    // previous error", and missing from the trace)
    let (code, out, _) = polypact(&["run", "tests/python/recover.polypact", "-e", "print 1 $ 2;", "--trace"], None);
    assert_eq!(code, 1);
    assert!(out.contains("read    error \"$\" at 1:9-1:10\nerror   1:9: unexpected character '$'\nrecover\n"), "{}", out);
    assert!(!out.contains("error   1:9: unexpected character '$'\nerror"), "{}", out);
    let (_, out, _) = polypact(&["run", "examples/calc/calc.polypact", "-e", "x ↑", "--trace"], None);
    assert!(out.contains("read    error \"↑\" at 1:3-1:4\nerror   1:3: unexpected character '↑'\nskip    error\nread    end of input"), "{}", out);
    assert!(out.ends_with("\nreject  1:3: unexpected character '↑'\n"), "{}", out);
    // Repairs, `--max-errors`, and tokens made up only to go on
    let run = |spec: &str, input: &str, more: &[&str]| polypact(&[&["run", spec, "-e", input, "--trace"][..], more].concat(), None).1;
    let out = run("tests/cross/repair.polypact", "let x = 1 2;", &["--max-errors=1"]);
    assert!(out.contains("\nerror   ") && out.ends_with("\nstop    after 1 error\n") && !out.contains("repair "), "{}", out);
    let out = run("tests/cross/repair.polypact", "let x = 1 2;", &[]);
    assert!(out.contains("\nrepair  inserting \"+\"\ninsert  \"+\"\nshift") && out.contains("\naccept  "), "{}", out);
    let out = run("examples/calc/calc.polypact", "(1 + ) * 2", &[]);
    assert!(out.contains(", to find more errors\ninsert  ") && out.contains("  (no value)\n") && out.contains("\nreject  1:6: "), "{}", out);
    // An action error comes before one at the next token
    let input = "check 0 ; ( ;";
    let (_, _, err) = polypact(&["run", "tests/python/recover.polypact", "-e", input], None);
    assert_eq!(err, "<-e>:1:1: error: check failed\n");
    // One raised by a default reduction during recovery, as `polypact run` reports it. Only
    // `nonassoc` leaves such a reduction to the recovery.
    let dir = polypact::files::temp_dir(&format!("polypact-run-trace-{}", std::process::id())).unwrap();
    let spec = dir.join("less.polypact");
    let src = "grammar Less\ntoken N(int) = /[0-9]+/ -> parse_int($text)\ntoken \"<\" \";\"\nskip / /\nprecedence = nonassoc \"<\"\nstart s\n\
               rule s = | e=e \";\" -> e | error \";\" -> 0\nrule e = | n=N -> n | e \"<\" e -> if true then fail(\"no\") else 1\n";
    std::fs::write(&spec, src).unwrap();
    let (_, _, err) = polypact(&["run", spec.to_str().unwrap(), "-e", "1 < 2 < 3;"], None);
    let (_, out, _) = polypact(&["run", spec.to_str().unwrap(), "-e", "1 < 2 < 3;", "--trace"], None);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(err, "<-e>:1:7: error: expected \";\" after `< ...`, found \"<\"\n<-e>:1:1: error: no\n");
    assert!(out.contains("recover\nerror   1:1: no\nshift   error\n"), "{}", out);
}

#[test]
fn tokens_exit_code() {
    // `run --tokens` exits with 1 when the input has a lexical error, in every output form
    for extra in [&[][..], &["--json"][..]] {
        let (code, _, _) = polypact(&[&["run", "examples/calc/calc.polypact", "-e", "1+$", "--tokens"][..], extra].concat(), None);
        assert_eq!(code, 1);
        let (code, _, _) = polypact(&[&["run", "examples/calc/calc.polypact", "-e", "1+2", "--tokens"][..], extra].concat(), None);
        assert_eq!(code, 0);
    }
}

#[test]
fn fails_test_with_missing_extern() {
    // `polypact test` has no implementation of an extern: a `fails` test whose actions call one
    // fails instead of counting "not available" as the expected error
    let (code, out, _) = polypact(&["test", "tests/run/extern_test.polypact"], None);
    assert_eq!(code, 1);
    assert_eq!(out.matches("cannot run: the actions call extern `twice`").count(), 2, "{}", out);
    assert!(out.ends_with("0 passed; 2 failed\n"), "{}", out);
}

#[test]
fn option_values_are_taken_verbatim() {
    // An option's value is the next argument, even if it looks like a flag
    let (code, out, err) = polypact(&["run", "examples/calc/calc.polypact", "-e", "--json", "--compact"], None);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, "{Program :defs [] :main (Neg (Neg (Var \"json\")))}\n");
    // -e and an input file together, and an option without its value, are usage errors
    let (code, _, err) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1", "examples/calc/calc.polypact"], None);
    assert_eq!(code, 2);
    assert!(err.contains("either with -e or as a file"), "{}", err);
    let (code, _, err) = polypact(&["run", "examples/calc/calc.polypact", "-e"], None);
    assert_eq!(code, 2);
    assert!(err.starts_with("error: `-e` needs a value"), "{}", err);
}

#[cfg(unix)]
/// An option that has one value is not given twice: the last one won, and the others were not mentioned
#[test]
fn options_given_twice() {
    let calc = "examples/calc/calc.polypact";
    let cases: [(&[&str], &str); 8] = [
        (&["build", calc, "-t", "c", "-t", "cpp"], "--target"),
        (&["build", calc, "-t", "c", "--target", "c"], "--target"),
        (&["build", calc, "-t", "c", "-o", "a", "-o", "b"], "-o"),
        (&["build", calc, "-t", "ocaml", "--opt", "int=int", "--opt", "int=int64"], "--opt int"),
        (&["run", calc, "-e", "1", "-e", "2"], "-e"),
        (&["run", calc, "-F", "x=a", "-F", "x=b", "-e", "1"], "-F x"),
        (&["fmt", "--check", "--width", "80", calc, "--width", "100"], "--width"),
        (&["conformance", "--target", "interp", "-t", "interp"], "--target"),
    ];
    for (args, name) in cases {
        let (code, out, err) = polypact(args, None);
        assert_eq!((code, out.as_str()), (2, ""), "{:?}", args);
        assert!(err.starts_with(&format!("error: `{}` is given twice", name)), "{:?}: {}", args, err);
    }
    // Those that add up
    let (code, _, err) = polypact(&["run", "tests/cross/funs.polypact", "-W", "error", "-W", "error", "-e", ""], None);
    assert!(!err.contains("twice"), "{} {}", code, err);
}

#[test]
fn closed_output_pipe_is_quiet() {
    // `polypact ir ... | head -1`: more output than a pipe holds, and a reader that leaves
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_polypact"));
    cmd.args(["ir", "examples/calc/calc.polypact"]).current_dir(env!("CARGO_MANIFEST_DIR"));
    cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "");
    assert!(!out.status.success());

    // The other commands, and the messages on standard error. A panic would exit with 101
    let calc = "examples/calc/calc.polypact";
    for (args, stderr) in [(&["dump", calc][..], false), (&["graph", calc], false), (&["check", "no-such.polypact"], true)] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_polypact"));
        cmd.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
        cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        // The reader has left before the command starts, which could be done with its output otherwise
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        if stderr { cmd.stderr(writer) } else { cmd.stdout(writer) };
        let out = cmd.spawn().unwrap().wait_with_output().unwrap();
        assert_eq!(String::from_utf8(out.stderr).unwrap(), "", "{:?}", args);
        assert!(!out.status.success() && out.status.code() != Some(101), "{:?}: {}", args, out.status);
    }
}

/// Control and bidirectional characters of an input or a spec do not reach the terminal: they are
/// escaped, in the message and in the line shown, with the caret under the right column.
#[test]
fn messages_are_escaped() {
    let (code, _, err) = polypact(&["run", "examples/calc/calc.polypact", "-e", "1 + \u{1b}"], None);
    assert_eq!(code, 1);
    assert!(!err.contains('\u{1b}'), "{:?}", err);
    let dir = polypact::files::temp_dir("polypact-escape-test").unwrap();
    let spec = dir.join("s.polypact");
    std::fs::write(&spec, "grammar G\nrule s = | \"\u{1b}[2J\u{202e}あ\" oops -> 1\nstart s\n").unwrap();
    let (code, out, err) = polypact(&["check", spec.to_str().unwrap()], None);
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(!err.contains(['\u{1b}', '\u{202e}']), "{:?}", err);
    let line = "2 | rule s = | \"\\x1b[2J\\u{202e}あ\" oops -> 1\n";
    assert!(err.contains(line), "{}", err);
    let caret = err.lines().rfind(|l| l.contains('^')).unwrap();
    // `あ` is two columns wide
    assert_eq!(caret.find('^').unwrap(), line.split("oops").next().unwrap().chars().count() + 1, "{}", err);
    // JSON keeps the text, escaped as JSON
    std::fs::write(&spec, "grammar G\ntoken A(string) = /[^x]+/\nrule s = | a=A -> a\nstart s\n").unwrap();
    let (code, out, _) = polypact(&["run", spec.to_str().unwrap(), "--json", "-e", "\u{1b}[2J\u{85}"], None);
    assert_eq!((code, out.as_str()), (0, "\"\\u001b[2J\u{85}\"\n"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A symbolic link in the output directory is replaced by the generated file, not followed.
#[cfg(unix)]
#[test]
fn output_does_not_follow_links() {
    let dir = polypact::files::temp_dir("polypact-link-test").unwrap();
    let (victim, out) = (dir.join("victim"), dir.join("out"));
    std::fs::write(&victim, "keep").unwrap();
    std::fs::create_dir(&out).unwrap();
    std::os::unix::fs::symlink(&victim, out.join("calc.ts")).unwrap();
    let (code, _, err) = polypact(&["build", "examples/calc/calc.polypact", "-t", "ts", "-o", out.to_str().unwrap()], None);
    assert_eq!(code, 0, "{}", err);
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    assert!(!std::fs::symlink_metadata(out.join("calc.ts")).unwrap().is_symlink());
    // Nothing else is left there
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `--cst`: the alternatives and tokens the input was read as
#[test]
fn concrete_syntax_tree() {
    let run = |spec: &str, args: &[&str], text: &str| polypact(&[&["run", spec, "--cst", "--compact", "-e", text][..], args].concat(), None);
    let calc = "examples/calc/calc.polypact";
    let (code, out, err) = run(calc, &[], "def f(x, y) = -x; f(1, 2 * 3)");
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        "(program 1 [(def 1 \"def\" (IDENT \"f\") \"(\" [(IDENT \"x\") \",\" (IDENT \"y\")] \")\" \"=\" (expr 5 \"-\" (expr 2 (IDENT \"x\"))) \";\")] \
         (expr 3 (IDENT \"f\") \"(\" [(expr 1 (NUM \"1\")) \",\" (expr 4 (expr 1 (NUM \"2\")) (binop 3 \"*\") (expr 1 (NUM \"3\")))] \")\"))\n"
    );
    assert_eq!(
        run(calc, &["--json", "--no-locs"], "-1").1,
        "{\"rule\":\"program\",\"alternative\":1,\"children\":[[],{\"rule\":\"expr\",\"alternative\":5,\"children\":[{\"kind\":\"\\\"-\\\"\",\"text\":\"-\"},\
         {\"rule\":\"expr\",\"alternative\":1,\"children\":[{\"kind\":\"NUM\",\"text\":\"1\"}]}]}]}\n"
    );
    let loc = "\"loc\":{\"start\":{\"line\":1,\"col\":2,\"offset\":1},\"end\":{\"line\":1,\"col\":3,\"offset\":2}}";
    assert!(run(calc, &["--json"], "-1").1.contains(&format!("{{\"kind\":\"NUM\",\"text\":\"1\",{}}}", loc)));
    // Groups and standard rules: what they read; a skipped part is an `error` token
    let (code, out, _) = run("tests/cross/sugar.polypact", &[], "use a *; use +; map {a: 1,}; opt; -!1;");
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "(main 1 [(item 2 \"use\" [(IDENT \"a\") \"*\"]) \";\" (error \"use +\") \";\" \
         (item 5 \"map\" \"{\" [(IDENT \"a\") \":\" (expr 1 (NUM \"1\")) \",\"] \"}\") \";\" (item 7 \"opt\" [] []) \";\" \
         (item 12 (expr 5 \"-\" \"!\" (atom 1 (NUM \"1\")))) \";\"])\n"
    );
    // GLR: the reading that wins; repairs: what they put in; effects
    assert_eq!(run("tests/cross/glr.polypact", &[], "T(x);").1, "(program 1 [(stmt 1 (decl 2 (IDENT \"T\") \"(\" (ptr 1) (IDENT \"x\") \")\") \";\" (semis 1 []))])\n");
    assert_eq!(run("tests/cross/repair.polypact", &[], "let = 3; let x = 1").1, "(prog 1 [(stmt 1 \"let\" (missing IDENT) \"=\" (expr 3 (NUM \"3\")) \";\") (stmt 1 \"let\" (IDENT \"x\") \"=\" (expr 3 (NUM \"1\")) (\";\" \"\"))])\n");
    let (code, out, _) = run("examples/c/c.polypact", &[], "typedef int T; T x;");
    assert_eq!(code, 0);
    assert!(out.contains("(typedef_name 1 (IDENT \"T\"))"), "{}", out);
    // No tree without a value
    let (code, out, _) = run(calc, &[], "1 +");
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(run(calc, &["--tokens"], "1").0, 2);
}

/// Imports are found next to the file they are in, and only under the main file's directory or
/// `--import-root`
#[test]
fn imports_and_their_root() {
    let dir = polypact::files::temp_dir("polypact-import-cli-test").unwrap();
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    let main = dir.join("a/b/main.polypact");
    std::fs::write(&main, "grammar G\nimport \"../lex.polypact\"\nstart s\nrule s = | n=N+ -> n\n").unwrap();
    std::fs::write(dir.join("a/lex.polypact"), "import \"b/skip.polypact\"\ntoken N(int) = /[0-9]+/ -> parse_int($text)\n").unwrap();
    std::fs::write(dir.join("a/b/skip.polypact"), "skip / /\n").unwrap();
    let (main, a) = (main.to_str().unwrap(), dir.join("a"));
    let (code, _, err) = polypact(&["run", main, "-e", "1 2"], None);
    assert_eq!(code, 1);
    assert!(err.contains("cannot import \"../lex.polypact\"") && err.contains("--import-root"), "{}", err);
    let (code, out, err) = polypact(&["run", main, "-e", "1 2", "--import-root", a.to_str().unwrap()], None);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "[1 2]\n", ""));
    // An error in an imported file is shown in it, and says which
    std::fs::write(dir.join("a/lex.polypact"), "import \"b/skip.polypact\"\n\ntoken N(oops) = /[0-9]+/\n").unwrap();
    let (code, _, err) = polypact(&["check", main, "--import-root", a.to_str().unwrap()], None);
    assert_eq!(code, 1);
    assert!(err.contains("lex.polypact:3:9\n") && err.contains("3 | token N(oops) = /[0-9]+/\n"), "{}", err);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The library reads files as the program does, from another source, or not at all.
#[test]
fn library_imports() {
    use polypact::imports::{File, Files, NoFiles};
    struct Map;
    impl Files for Map {
        fn read(&self, from: &str, path: &str) -> Result<File, String> {
            assert_eq!(from, "main");
            match path {
                "lex" => Ok(File { name: "lex".into(), id: "lex".into(), src: "token N(int) = /[0-9]+/ -> parse_int($text)".into() }),
                _ => Err("no such file".into()),
            }
        }
    }
    let src = "grammar G\nimport \"lex\"\nstart s\nrule s = | n=N -> n\n";
    let out = polypact::check_with("main", src, &Map);
    assert!(out.checked.is_some() && out.diags.items.is_empty());
    let messages = |src: &str, files: &dyn Files| polypact::check_with("main", src, files).diags.items.iter().map(|d| d.message.clone()).collect::<Vec<_>>();
    assert_eq!(messages(&src.replace("lex", "x"), &Map)[0], "cannot import \"x\": no such file");
    assert_eq!(messages(src, &NoFiles)[0], "cannot import \"lex\": imports are not available here");
}

/// The code for a list pattern grows with its length, not twofold with each element.
#[test]
fn long_list_patterns_stay_small() {
    let dir = polypact::files::temp_dir("polypact-pattern-test").unwrap();
    let spec = dir.join("s.polypact");
    let size = |n: usize, target: &str| {
        let src = format!("grammar G\ntoken N(int) = /[0-9]/ -> parse_int($text)\nstart s\nrule s = | xs=list(N) -> match xs with [{}, ..r] -> len(r) | _ -> 0\n", vec!["1"; n].join(", "));
        std::fs::write(&spec, src).unwrap();
        let out = dir.join(format!("{}{}", target, n));
        let (code, _, err) = polypact(&["build", spec.to_str().unwrap(), "-t", target, "-o", out.to_str().unwrap()], None);
        assert_eq!(code, 0, "{}", err);
        std::fs::read_dir(out).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum::<u64>()
    };
    for target in ["c", "cpp", "rust", "go", "ocaml", "ts", "java", "python"] {
        let (short, long) = (size(1, target), size(41, target));
        assert!(long < short + 40 * 400, "{}: {} bytes, {} with 40 more elements", target, short, long);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every file of every target begins with the header, and Go's with the line its tools look for
#[test]
fn generated_files_have_the_header() {
    let spec = "grammar Head\ntoken \"x\"\nstart s\nrule s = | \"x\" -> 1\n";
    let mut files = Vec::new();
    for t in ["python", "go", "rust", "c", "cpp", "ocaml", "ts", "java"] {
        files.extend(polypact::compile_target(t, "head", spec).unwrap());
    }
    files.push(polypact::compile_python_cython("head", spec).unwrap());
    assert_eq!(files.len(), 11);
    for f in files {
        let top: Vec<&str> = f.contents.lines().take(4).collect();
        let first = if f.path.ends_with(".go") { "// Code generated by polypact from Head. DO NOT EDIT." } else { "Generated by polypact from Head. Do not edit." };
        assert!(top[0].ends_with(first), "{}: {:?}", f.path, top);
        assert!(top.iter().any(|l| l.contains("may be used without restriction")) && top.iter().any(|l| l.contains("LICENSE-GENERATED.md")), "{}: {:?}", f.path, top);
    }
}

/// Options that a command does not have are errors, and not ignored
#[test]
fn command_line_mistakes() {
    let spec = "examples/calc/calc.polypact";
    let tests: &[(&[&str], i32, &str)] = &[
        (&["run", spec, "--foo", "-e", "1"], 2, "error: unknown option `--foo`"),
        (&["run", spec, "--maxerrors=3", "-e", "1"], 2, "error: unknown option `--maxerrors=3`"),
        (&["check", spec, "-F", "x"], 2, "error: `-F` is not an option of `polypact check`"),
        (&["test", spec, "--werror"], 2, "error: `--werror` is not an option of `polypact test`"),
        (&["run", spec, "--table", "-e", "1"], 2, "error: `--table` needs `--tokens`"),
        (&["run", spec, "a", "b"], 2, "error: `polypact run` takes a spec, and a file to read at most"),
        (&["run", spec, "-e"], 2, "error: `-e` needs a value"),
        (&["check"], 2, "error: `polypact check` takes one spec"),
        (&["chekc", spec], 2, "error: unknown command `chekc`"),
        (&["build", spec], 2, "error: `polypact build` needs `--target`"),
        (&["types", spec], 2, "error: `polypact types` needs --target"),
        (&["types", spec, "--target", "zig", "--module", "m"], 2, "error: `polypact types` is not for --target zig yet"),
        (&["types", spec, "--target", "ocaml"], 2, "error: `polypact types` needs --module"),
        (&["types", spec, "--update", "Cargo.toml"], 2, "error: Cargo.toml is not a table of types"),
        (&["types", spec, "--update", "x", "-o", "y"], 2, "error: `--update` changes the table in place, without `-o`"),
        (&["types", spec, "--target", "ocaml", "--module", "M", "-o", "Cargo.toml"], 2, "error: Cargo.toml exists already"),
        (&["build", spec, "--target", "python", "--cython", "--types", "tests/none.types"], 2, "error: --types is not for --cython"),
        (&["build", spec, "--target", "ocaml", "--types", "tests/none.types"], 2, "error: cannot read tests/none.types"),
        (&["run", spec, "--max-errors=1", "-e", "+ 1; + 2"], 1, "<-e>:1:1: error: "),
        (&["check", "tests/ui/grammar_warnings.polypact", "--short", "--werror"], 1, "tests/ui/grammar_warnings.polypact:"),
        (&["check", spec, "--werror"], 0, "examples/calc/calc.polypact: ok"),
    ];
    for (args, want, text) in tests {
        let (code, out, err) = polypact(args, None);
        assert_eq!(code, *want, "{:?}: {}", args, err);
        assert!(err.starts_with(text) && out.is_empty() && err.lines().count() < 20, "{:?}: {}{}", args, out, err);
    }
    let (code, out, _) = polypact(&["--version"], None);
    assert_eq!((code, out), (0, format!("polypact {}\n", env!("CARGO_PKG_VERSION"))));
    assert_eq!(polypact(&["run", "--help"], None).0, 0);
}

/// A table of types that the host has is changed in place, and only if the spec did
#[test]
fn types_of_the_host() {
    let dir = polypact::files::temp_dir(&format!("polypact-types-{}", std::process::id())).unwrap();
    let path = dir.join("host.types");
    let (file, spec) = (path.to_str().unwrap(), "tests/ocaml/host.polypact");
    let table = std::fs::read_to_string("tests/ocaml/host.types").unwrap();
    std::fs::write(&path, &table).unwrap();
    assert_eq!(polypact(&["fmt", "--check", file], None).0, 0, "tests/ocaml/host.types is not formatted");
    // (The spec has warnings)
    let update = || {
        let (code, out, _) = polypact(&["types", spec, "--update", file], None);
        assert_eq!(code, 0);
        out
    };
    assert_eq!(update(), format!("{} is up to date\nnot in the table, so generated: Part\n", file));
    std::fs::write(&path, table.replace("Ident\n", "Ident | Old\n").replace("as where", "as where, older")).unwrap();
    assert_eq!(update(), "removed the constructor `Old` from `Expr`\nremoved the field `older` from `Arg`\nnot in the table, so generated: Part\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), table);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `polypact locale` lists the messages of the spec also if it has no locale yet
#[test]
fn locale_of_a_spec_without_one() {
    let (code, out, _) = polypact(&["locale", "examples/c/c.polypact", "ja"], None);
    assert_eq!(code, 0);
    assert!(out.starts_with("locale ja =\n") && out.contains("expected {0}") && out.lines().any(|l| l.contains("redefinition") || l.contains("duplicate")), "{}", out);
}
