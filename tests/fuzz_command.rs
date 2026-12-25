//! `polypact fuzz`: the generated Python parsers agree with the interpreter, and a parser with a mistake is found out.

mod common;

use std::process::Command;

fn polypact(args: &[&str], path: Option<&str>) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_polypact"));
    cmd.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
    if let Some(p) = path {
        cmd.env("PATH", p);
    }
    let r = cmd.output().unwrap();
    (r.status.code().unwrap_or(-1), String::from_utf8(r.stdout).unwrap(), String::from_utf8(r.stderr).unwrap())
}

/// Specs with features, reports, locales, effects, kept skips, repairs, contexts and GLR
#[test]
fn python_agrees() {
    if !common::have("python") {
        return;
    }
    let specs: &[(&str, &[&str])] = &[
        ("examples/calc/calc.polypact", &[]),
        ("examples/c/c.polypact", &["-F", "std=c23", "-F", "gnu", "--count", "100"]),
        ("tests/cross/dialects.polypact", &["-F", "ext", "-F", "level=full"]),
        ("tests/cross/requires_glr.polypact", &[]),
        ("tests/cross/repair.polypact", &[]),
        ("tests/cross/effects.polypact", &[]),
        ("tests/cross/effects_repair.polypact", &[]),
        ("tests/cross/glr_recover.polypact", &[]),
        ("tests/cross/checkmaps.polypact", &[]),
        ("tests/cross/unicode.polypact", &[]),
        ("tests/cross/optstart.polypact", &[]),
        ("tests/cross/optstart.polypact", &["--start", "deep"]),
    ];
    // Those with something special, whatever they are called
    let kept: Vec<String> = common::specs(&["tests/cross"])
        .iter()
        .filter(|p| {
            let s = std::fs::read_to_string(p).unwrap();
            let line = |start: &str| s.lines().any(|l| l.starts_with(start));
            !line("extern") && (line("locale ") || line("skip ") && s.lines().any(|l| l.starts_with("skip ") && l.as_bytes()[5].is_ascii_alphabetic()))
        })
        .map(|p| p.display().to_string())
        .collect();
    assert!(!kept.is_empty());
    let all: Vec<(&str, &[&str])> = specs.iter().copied().chain(kept.iter().map(|k| (k.as_str(), &[][..]))).collect();
    std::thread::scope(|s| {
        for chunk in all.chunks(all.len().div_ceil(4)) {
            s.spawn(move || {
                for (spec, more) in chunk {
                    let count: &[&str] = if more.contains(&"--count") { &[] } else { &["--count", "300"] };
                    let (code, out, err) = polypact(&[&["fuzz", spec, "-t", "python"], *more, count].concat(), None);
                    assert_eq!((code, out.as_str()), (0, "no difference between python and the interpreter\n"), "{}: {}", spec, err);
                }
            });
        }
    });
}

#[cfg(unix)]
#[test]
fn mistakes_are_found() {
    use std::os::unix::fs::PermissionsExt;
    if !common::have("python") {
        return;
    }
    let real = Command::new("python3").args(["-c", "import sys; print(sys.executable)"]).output().unwrap();
    let real = String::from_utf8(real.stdout).unwrap();
    // A `python3` that adds lines to the generated module, the first time
    let run = |name: &str, line: &str| {
        let dir = std::env::temp_dir().join(format!("polypact-fuzz-command-{}-{}", std::process::id(), name));
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!("#!/bin/sh\n[ -e changed ] || cat >> calc.py <<'END'\n\n{}\nEND\n: > changed\nexec '{}' \"$@\"\n", line, real.trim());
        std::fs::write(dir.join("python3"), script).unwrap();
        std::fs::set_permissions(dir.join("python3"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let r = polypact(&["fuzz", "examples/calc/calc.polypact", "--target", "python", "-o", dir.join("out").to_str().unwrap()], Some(&path));
        let input = std::fs::read_to_string(dir.join("out/input.txt")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        (r, input)
    };
    // A wrong value
    let ((code, out, err), input) = run("value", "_right = to_sexp\ndef to_sexp(v): return _right(v).replace(':op Mul', ':op Add')");
    assert_eq!(code, 1, "{}{}", out, err);
    assert_eq!((input.matches('*').count(), input.split_whitespace().count()), (1, 3), "{}", input);
    assert!(out.starts_with("python and the interpreter differ on this input:\n  \"") && out.contains(":op Add"), "{}", out);
    // An exception, and the end of the process
    for (name, act, want) in [("raise", "raise KeyError('x')", "python:      crash KeyError: 'x'\n"), ("exit", "import os; os._exit(3)", "python:      crash exit status: 3\n")] {
        let ((code, out, err), input) = run(name, &format!("_right = to_sexp\ndef to_sexp(v):\n    if '(Let ' in _right(v): {}\n    return _right(v)", act));
        assert_eq!(code, 1, "{}{}", out, err);
        assert!(out.ends_with(want), "{}", out);
        assert_eq!(input.split_whitespace().count(), 6, "{}", input);
    }
    // A module that does not load
    let ((code, _, err), _) = run("load", "raise ValueError('no')");
    assert_eq!((code, err.contains("the generated parser does not run")), (2, true), "{}", err);
}

#[test]
fn refusals() {
    let calc = "examples/calc/calc.polypact";
    for (args, code, msg) in [
        (&[calc][..], 2, "error: missing `--target` (available: python)"),
        (&[calc, "-t", "go"], 2, "error: `polypact fuzz` cannot run parsers for `go` (available: python)"),
        (&[calc, "-t", "python", "--count", "x"], 2, "error: --count takes a number"),
        (&[calc, "-t", "python", "--start", "nope"], 2, "error: `nope` is not a start rule (start rules: program)"),
        (&["tests/cross/strs.polypact", "-t", "python"], 1, "error: the spec has externs, such as `unquote`, which the interpreter cannot run: there is nothing to compare with"),
    ] {
        let (c, _, err) = polypact(&[&["fuzz"], args].concat(), None);
        assert_eq!((c, err.trim_end()), (code, msg));
    }
}
