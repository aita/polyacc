//! Generated sentences (`polyacc generate`, src/generate.rs): every one parses, and together they
//! use every production. tests/cross.rs parses them in every language.

mod common;

use polyacc::generate::{Generator, Options, Unused};
use polyacc::grammar::FIRST_TOKEN;
use polyacc::interp::Interp;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn specs() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = ["examples/calc", "examples/c", "examples/cpp17", "tests/cross", "tests/python"]
        .iter()
        .flat_map(|d| std::fs::read_dir(Path::new(ROOT).join(d)).unwrap().map(|e| e.unwrap().path()))
        .filter(|p| p.extension().is_some_and(|e| e == "polyacc"))
        .collect();
    out.sort();
    out
}

/// What a run over one spec found
#[derive(Default, Debug)]
struct Found {
    sentences: usize,
    /// Rejected by an action, or a token's conversion
    action_errors: usize,
    ambiguous: usize,
}

/// Generate sentences of every start rule in every configuration, as many as use every
/// production, and parse them with the interpreter.
fn check_spec(path: &Path, seed: u64) -> Found {
    let name = path.strip_prefix(ROOT).unwrap().display().to_string();
    let src = std::fs::read_to_string(path).unwrap();
    let load = || {
        let o = polyacc::check(&name, &src);
        (o.checked.unwrap(), o.grammar.unwrap())
    };
    let (c, (g, v)) = load();
    let (ic, (ig, iv)) = load();
    let it = Interp::new(ic, ig, iv);
    polyacc::conformance::set_conformance_externs(&it);
    let mut found = Found::default();
    // One configuration for each table and lexer
    let mut seen = BTreeSet::new();
    for config in 0..v.configs.len() {
        if !seen.insert((v.by_config[config], c.lexer_by_config[config])) {
            continue;
        }
        for start in it.starts() {
            let what = format!("{}, {} in configuration {}, seed {}", name, start, config, seed);
            let mut gen = Generator::new(&c, &v, config, start, Options { seed, ..Default::default() }).unwrap_or_else(|e| panic!("{}: {}", what, e));
            let sentences = gen.cover();
            assert_eq!(gen.problems().collect::<Vec<_>>(), Vec::<&str>::new(), "{}", what);
            for (p, why) in gen.unused() {
                let ok = match why {
                    Unused::Error => true,
                    // Only the tokens without a pattern
                    Unused::Token(t) => c.tokens[t - FIRST_TOKEN].pattern.is_none(),
                    Unused::Resolved => false,
                };
                assert!(ok, "{}: no sentence uses `{}`: {:?}", what, g.show_prod(p, None), why);
            }
            for s in &sentences {
                found.sentences += 1;
                let toks = it.tokenize(config, &s.text).unwrap();
                let bad = toks.iter().any(|t| t.kind == 1);
                if !bad {
                    let kinds: Vec<usize> = toks[..toks.len() - 1].iter().map(|t| t.kind).collect();
                    assert_eq!(kinds, s.tokens, "{}: {:?}", what, s.text);
                }
                if let Err(e) = it.parse_unchecked(config, start, &s.text).unwrap() {
                    if e.message.starts_with("ambiguous input") && c.glr {
                        found.ambiguous += 1;
                    } else {
                        // An error of the grammar names the token it is at; an action's does not
                        assert!(bad || e.found.is_empty(), "{}: does not parse: {:?}: {}", what, s.text, e);
                        found.action_errors += 1;
                    }
                }
            }
        }
    }
    found
}

#[test]
fn every_sentence_parses() {
    let run = || {
        for p in specs() {
            for seed in common::seeds() {
                let f = check_spec(&p, seed);
                println!("{}: seed {}: {:?}", p.file_name().unwrap().to_string_lossy(), seed, f);
            }
        }
    };
    // (values nest as deeply as the sentences)
    std::thread::Builder::new().stack_size(1 << 30).spawn(run).unwrap().join().unwrap();
}

fn polyacc(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_polyacc")).args(args).current_dir(ROOT).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn command() {
    let calc = "examples/calc/calc.polyacc";
    // Without --count, as many as use every production
    let (code, out, err) = polyacc(&["generate", calc]);
    assert_eq!(code, 0, "{}", err);
    assert!(err.ends_with(" input(s) of `program`, using 27 of its 27 productions\n"), "{}", err);
    // The same seed gives the same inputs, another seed others
    assert_eq!(polyacc(&["generate", calc, "--seed", "1"]).1, out);
    assert_ne!(polyacc(&["generate", calc, "--seed", "2"]).1, out);
    // --count, and the inputs parse
    let (_, out, _) = polyacc(&["generate", calc, "--count", "7", "--seed", "3"]);
    assert_eq!(out.lines().count(), 7);
    for line in out.lines() {
        assert_eq!(polyacc(&["run", calc, "-e", line]).0, 0, "{}", line);
    }
    // Shallow ones are short
    let len = |depth: &str| polyacc(&["generate", calc, "--count", "50", "--depth", depth]).1.len();
    assert!(len("0") * 2 < len("8"));
    // JSON strings, start rules and features
    let (code, out, err) = polyacc(&["generate", "examples/c/c_pp.polyacc", "--start", "if_expression", "--json", "--count", "3"]);
    assert_eq!((code, out.lines().count()), (0, 3), "{}", err);
    assert!(out.lines().all(|l| l.starts_with('"') && l.ends_with('"')), "{}", out);
    let count = |args: &[&str]| polyacc(&[&["generate", "tests/cross/pact_glr.polyacc"][..], args].concat()).2;
    assert!(count(&[]).contains("using 8 of its 8"), "{}", count(&[]));
    assert!(count(&["-F", "ext"]).contains("using 9 of its 9"), "{}", count(&["-F", "ext"]));
    // Files
    let dir = std::env::temp_dir().join(format!("polyacc-generate-{}", std::process::id()));
    assert_eq!(polyacc(&["generate", calc, "--count", "2", "-o", dir.to_str().unwrap()]).0, 0);
    let one = std::fs::read_to_string(dir.join("1.txt")).unwrap();
    assert_eq!(Some(one.as_str()), polyacc(&["generate", calc, "--count", "2"]).1.lines().next());
    assert!(dir.join("2.txt").exists() && !dir.join("3.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
    // Mistakes
    for (args, msg) in [
        (&["--start", "nope"][..], "error: `nope` is not a start rule (start rules: program)"),
        (&["--count", "x"], "error: --count takes a number"),
        (&["-F", "gnu"], "error: the spec declares no features"),
    ] {
        let (code, _, err) = polyacc(&[&["generate", calc][..], args].concat());
        assert_eq!((code, err.trim_end()), (2, msg));
    }
}

/// What the generator says it cannot use
#[test]
fn unused_productions() {
    let dir = std::env::temp_dir().join(format!("polyacc-unused-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let spec = dir.join("u.polyacc");
    let src = "grammar U\ntoken \"a\" \"-\" \"<\"\ntoken EXT\nskip / /\nprecedence = | nonassoc \"<\"\nstart s\n\
        rule s = | e { () } | EXT { () } | error { () }\nrule e = | \"a\" { () } | e \"<\" e { () } | t { () }\n\
        rule t = | EXT \"-\" { () }\n";
    std::fs::write(&spec, src).unwrap();
    let (code, out, err) = polyacc(&["generate", spec.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, 0, "{}", err);
    // `a < a < a` is not generated: `<` is nonassociative
    assert!(out.lines().all(|l| l == "a" || l == "a < a"), "{}", out);
    assert!(err.contains("not used, as the lexer never produces EXT:\n  s -> EXT\n  e -> t\n  t -> EXT \"-\"\n"), "{}", err);
}
