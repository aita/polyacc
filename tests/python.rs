//! Python backend integration tests: generate .py from specs, run it with python3, and check it with mypy --strict.

use std::path::{Path, PathBuf};
use std::process::Command;

mod common;
use common::{extension, have, install_extension, Run as _};

/// Generate the parser of `spec` and run `script` on it. With `cython`, the parser uses its compiled
/// extension (the test is skipped without Cython), whose classes are compared with the dataclasses; without,
/// it is also checked with mypy --strict.
fn run_case(spec: &Path, script: &str, cython: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir: PathBuf = polypact::files::temp_dir(&format!("polypact-py-{}-{}{}", std::process::id(), script, if cython { "-cython" } else { "" })).unwrap();
    let src = std::fs::read_to_string(spec).unwrap();
    let out = polypact::compile_python(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&out.path), &out.contents).unwrap();
    std::fs::copy(root.join("tests/python").join(script), dir.join(script)).unwrap();
    let module = out.path.trim_end_matches(".py");
    if cython && !install_extension(spec, module, &dir) {
        return;
    }

    let r = Command::new("python3").arg(script).env("POLYPACT_ROOT", root).current_dir(&dir).run();
    assert!(r.status.success(), "{} failed:\n{}{}", script, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    if cython {
        return;
    }

    if have("mypy") {
        let r = Command::new("mypy").args(["--strict", "--no-incremental", &out.path]).current_dir(&dir).run();
        assert!(r.status.success(), "mypy --strict {}:\n{}", out.path, String::from_utf8_lossy(&r.stdout));
    }
}

#[test]
fn python_calc() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/calc/calc.polypact"), "test_calc.py", false);
}

#[test]
fn python_calc_cython() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/calc/calc.polypact"), "test_calc.py", true);
}

#[test]
fn python_features() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/feat.polypact"), "test_feat.py", false);
}

#[test]
fn python_features_cython() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/feat.polypact"), "test_feat.py", true);
}

#[test]
fn python_recover() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/recover.polypact"), "test_recover.py", false);
}

#[test]
fn python_recover_cython() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/recover.polypact"), "test_recover.py", true);
}

/// What the compiled parsing loop hides from the garbage collector
#[test]
fn python_gc() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/gc.polypact"), "test_gc.py", false);
}

#[test]
fn python_gc_cython() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/gc.polypact"), "test_gc.py", true);
}

#[test]
fn python_polycparser() {
    run_polycparser(false);
}

#[test]
fn python_polycparser_cython() {
    run_polycparser(true);
}

/// The polycparser package (python/polycparser): the parsers generated from examples/c/c.polypact
/// and examples/c/c_pp.polypact go into a copy of the package, whose tests then run (and mypy --strict
/// checks the package). With `cython`, the parsers use their compiled extensions.
fn run_polycparser(cython: bool) {
    if !have("python") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pkg_src = root.join("python/polycparser/src/polycparser");
    let dir: PathBuf =
        polypact::files::temp_dir(&format!("polypact-py-{}-polycparser{}", std::process::id(), if cython { "-cython" } else { "" })).unwrap();
    let pkg = dir.join("polycparser");
    std::fs::create_dir_all(&pkg).unwrap();
    for entry in std::fs::read_dir(&pkg_src).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        // Generated and built modules of a development checkout are made afresh below
        if path.extension().is_some_and(|e| e == "py") && name != "c.py" && name != "c_pp.py" || name == "py.typed" {
            std::fs::copy(&path, pkg.join(&name)).unwrap();
        }
    }
    for g in ["c.polypact", "c_pp.polypact"] {
        let spec = root.join("examples/c").join(g);
        let src = std::fs::read_to_string(&spec).unwrap();
        let out = polypact::compile_python(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        std::fs::write(pkg.join(&out.path), &out.contents).unwrap();
        if cython {
            let Some(so) = extension(&spec) else { return };
            std::fs::copy(&so, pkg.join(so.file_name().unwrap())).unwrap();
        }
    }
    if cython {
        let check = "import polycparser.c as c, polycparser.c_pp as p; assert c._SPEEDUPS is not None and p._SPEEDUPS is not None";
        let r = Command::new("python3").args(["-W", "error", "-c", check]).current_dir(&dir).run();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    }
    let tests = root.join("python/polycparser/tests");
    let mut names: Vec<_> = std::fs::read_dir(&tests).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    for t in names.iter().filter(|p| p.extension().is_some_and(|e| e == "py")) {
        let r = Command::new("python3").arg(t).env("PYTHONPATH", &dir).current_dir(&dir).run();
        assert!(r.status.success(), "{} failed:\n{}{}", t.display(), String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    }
    if cython {
        std::fs::remove_dir_all(&dir).ok();
        return;
    }
    if have("mypy") {
        let r = Command::new("mypy").args(["--strict", "--no-incremental", "polycparser"]).current_dir(&dir).run();
        assert!(r.status.success(), "mypy --strict polycparser:\n{}", String::from_utf8_lossy(&r.stdout));
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn python_c_pp() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/c/c_pp.polypact"), "test_c_pp.py", false);
}

#[test]
fn python_c_pp_cython() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/c/c_pp.polypact"), "test_c_pp.py", true);
}

#[test]
fn python_cpp17() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp17/cpp17.polypact"), "test_cpp17.py", false);
}

#[test]
fn python_cpp17_cython() {
    if !have("python") {
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp17/cpp17.polypact"), "test_cpp17.py", true);
}

/// mypy --strict on the parser of a spec that has no Python test script.
#[test]
fn python_pact_types() {
    if !have("mypy") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spec = root.join("tests/cross/pact.polypact");
    let dir: PathBuf = polypact::files::temp_dir(&format!("polypact-py-{}-pact", std::process::id())).unwrap();
    let out = polypact::compile_python(&spec.to_string_lossy(), &std::fs::read_to_string(&spec).unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&out.path), &out.contents).unwrap();
    let r = Command::new("mypy").args(["--strict", "--no-incremental", &out.path]).current_dir(&dir).run();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.status.success(), "mypy --strict {}:\n{}", out.path, String::from_utf8_lossy(&r.stdout));
}

/// Options of options (tests/python/test_options.py)
#[test]
fn python_nested_options() {
    if !have("python") {
        return;
    }
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/options.polypact");
    run_case(&spec, "test_options.py", false);
    run_case(&spec, "test_options.py", true);
}

/// Without them, the module has no class `Some`, and a type of the spec may have the name
#[test]
fn python_type_some() {
    let head = "grammar Opt\ntype Some = Is(Option<int>) | Not\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\nstart top\n";
    let plain = format!("{}rule top = | n=NUM -> Is(Some(n))\n", head);
    let nested = format!("{}rule top = | n=NUM -> (Is(None), Some(Some(n)))\n", head);
    for (src, class) in [(plain, "\nclass Some:"), (nested, "\nclass Some_:")] {
        let out = polypact::compile_python("opt.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n"))).contents;
        assert!(out.contains(class), "no {:?}", class);
        assert_eq!(out.matches("\nclass Some").count(), if class.contains('_') { 2 } else { 1 });
        if have("mypy") {
            let dir: PathBuf = polypact::files::temp_dir(&format!("polypact-py-{}-some", std::process::id())).unwrap();
            std::fs::write(dir.join("opt.py"), &out).unwrap();
            let r = Command::new("mypy").args(["--strict", "--no-incremental", "opt.py"]).current_dir(&dir).run();
            assert!(r.status.success(), "mypy --strict:\n{}", String::from_utf8_lossy(&r.stdout));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// Wrong arguments: an exception, but no crash (tests/python/test_hostile.py)
#[test]
fn python_hostile() {
    if !have("python") {
        return;
    }
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/calc/calc.polypact");
    run_case(&spec, "test_hostile.py", false);
    run_case(&spec, "test_hostile.py", true);
}

/// Externs that return values of wrong types: an exception, but no crash (tests/python/test_externs.py)
#[test]
fn python_wrong_externs() {
    if !have("python") {
        return;
    }
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/externs.polypact");
    run_case(&spec, "test_externs.py", false);
    run_case(&spec, "test_externs.py", true);
}

/// `--opt style=plain` (tests/python/test_plain.py). Most of its tests are in tests/cross.rs
#[test]
fn python_plain() {
    if !have("python") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (spec, script) = (root.join("tests/python/plain.polypact"), "test_plain.py");
    let dir: PathBuf = polypact::files::temp_dir(&format!("polypact-py-{}-plain", std::process::id())).unwrap();
    let src = std::fs::read_to_string(&spec).unwrap();
    std::fs::create_dir_all(dir.join("plain")).unwrap();
    for (generate, at) in [(polypact::compile_python as fn(&str, &str) -> _, dir.clone()), (polypact::compile_python_plain, dir.join("plain"))] {
        let out = generate(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        std::fs::write(at.join(&out.path), &out.contents).unwrap();
    }
    std::fs::copy(root.join("tests/python").join(script), dir.join(script)).unwrap();
    let r = Command::new("python3").arg(script).current_dir(&dir).run();
    assert!(r.status.success(), "{} failed:\n{}", script, String::from_utf8_lossy(&r.stderr));
    if have("mypy") {
        let r = Command::new("mypy").args(["--strict", "--no-incremental", "plain/plain_test.py"]).current_dir(&dir).run();
        assert!(r.status.success(), "mypy --strict:\n{}", String::from_utf8_lossy(&r.stdout));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Tokens of kinds that the grammar has not, from a lexer of the user's own: an error like one of the
/// lexer, at the token (tests/python/test_kinds.py)
#[test]
fn python_token_kinds() {
    if !have("python") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for spec in ["kinds.polypact", "kinds_glr.polypact"] {
        for cython in [false, true] {
            run_case(&root.join("tests/python").join(spec), "test_kinds.py", cython);
        }
    }
}
