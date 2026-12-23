//! Python backend integration tests: generate .py from specs, run it with python3, and check it with mypy --strict.

use std::path::{Path, PathBuf};
use std::process::Command;

mod common;
use common::speedups;

fn has(cmd: &str) -> bool {
    Command::new(cmd).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

/// Generate the parser of `spec` and run `script` on it. With `cython`, the parser uses the compiled
/// speedups (the test is skipped without Cython); without, it is also checked with mypy --strict.
fn run_case(spec: &Path, script: &str, cython: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let so = if cython {
        match speedups() {
            Some(so) => Some(so),
            None => return,
        }
    } else {
        None
    };
    let dir: PathBuf = std::env::temp_dir().join(format!("polyacc-py-{}-{}{}", std::process::id(), script, if cython { "-cython" } else { "" }));
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(spec).unwrap();
    let out = polyacc::compile_python(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&out.path), &out.contents).unwrap();
    std::fs::copy(root.join("tests/python").join(script), dir.join(script)).unwrap();
    let module = out.path.trim_end_matches(".py");
    if let Some(so) = &so {
        std::fs::copy(so, dir.join(so.file_name().unwrap())).unwrap();
        // The module must pick up the compiled lexer and parsing loop
        let check = format!("import {} as m; assert m._SPEEDUPS is not None, 'speedups not loaded'", module);
        let r = Command::new("python3").args(["-W", "error", "-c", &check]).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    }

    let r = Command::new("python3").arg(script).env("POLYACC_ROOT", root).current_dir(&dir).output().expect("python3");
    assert!(r.status.success(), "{} failed:\n{}{}", script, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    if cython {
        return;
    }

    if has("mypy") {
        let r = Command::new("mypy").args(["--strict", "--no-incremental", &out.path]).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "mypy --strict {}:\n{}", out.path, String::from_utf8_lossy(&r.stdout));
    } else {
        eprintln!("mypy not found; skipping type check of {}", out.path);
    }
}

#[test]
fn python_calc() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/calc.polyacc"), "test_calc.py", false);
}

#[test]
fn python_calc_cython() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/calc.polyacc"), "test_calc.py", true);
}

#[test]
fn python_features() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/feat.polyacc"), "test_feat.py", false);
}

#[test]
fn python_features_cython() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/feat.polyacc"), "test_feat.py", true);
}

#[test]
fn python_recover() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/recover.polyacc"), "test_recover.py", false);
}

#[test]
fn python_recover_cython() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/recover.polyacc"), "test_recover.py", true);
}

#[test]
fn python_polycparser() {
    run_polycparser(false);
}

#[test]
fn python_polycparser_cython() {
    run_polycparser(true);
}

/// The polycparser package (python/polycparser): the parsers generated from examples/c.polyacc
/// and examples/c_pp.polyacc go into a copy of the package, whose tests then run (and mypy --strict
/// checks the package). With `cython`, the parsers use the compiled speedups.
fn run_polycparser(cython: bool) {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    let so = if cython {
        match speedups() {
            Some(so) => Some(so),
            None => return,
        }
    } else {
        None
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pkg_src = root.join("python/polycparser/src/polycparser");
    let dir: PathBuf =
        std::env::temp_dir().join(format!("polyacc-py-{}-polycparser{}", std::process::id(), if cython { "-cython" } else { "" }));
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
    for g in ["c.polyacc", "c_pp.polyacc"] {
        let spec = root.join("examples").join(g);
        let src = std::fs::read_to_string(&spec).unwrap();
        let out = polyacc::compile_python(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        std::fs::write(pkg.join(&out.path), &out.contents).unwrap();
    }
    if let Some(so) = &so {
        std::fs::copy(so, pkg.join(so.file_name().unwrap())).unwrap();
        let check = "import polycparser.c as c, polycparser.c_pp as p; assert c._SPEEDUPS is not None and p._SPEEDUPS is not None";
        let r = Command::new("python3").args(["-W", "error", "-c", check]).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    }
    let tests = root.join("python/polycparser/tests");
    let mut names: Vec<_> = std::fs::read_dir(&tests).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    for t in names.iter().filter(|p| p.extension().is_some_and(|e| e == "py")) {
        let r = Command::new("python3").arg(t).env("PYTHONPATH", &dir).current_dir(&dir).output().expect("python3");
        assert!(r.status.success(), "{} failed:\n{}{}", t.display(), String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    }
    if cython {
        std::fs::remove_dir_all(&dir).ok();
        return;
    }
    if has("mypy") {
        let r = Command::new("mypy").args(["--strict", "--no-incremental", "polycparser"]).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "mypy --strict polycparser:\n{}", String::from_utf8_lossy(&r.stdout));
    } else {
        eprintln!("mypy not found; skipping the type check of polycparser");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn python_c_pp() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/c_pp.polyacc"), "test_c_pp.py", false);
}

#[test]
fn python_c_pp_cython() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/c_pp.polyacc"), "test_c_pp.py", true);
}

#[test]
fn python_cpp17() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp17.polyacc"), "test_cpp17.py", false);
}

#[test]
fn python_cpp17_cython() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp17.polyacc"), "test_cpp17.py", true);
}

/// mypy --strict on the parser of a spec that has no Python test script.
#[test]
fn python_pact_types() {
    if !has("python3") || !has("mypy") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spec = root.join("tests/cross/pact.polyacc");
    let dir: PathBuf = std::env::temp_dir().join(format!("polyacc-py-{}-pact", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = polyacc::compile_python(&spec.to_string_lossy(), &std::fs::read_to_string(&spec).unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&out.path), &out.contents).unwrap();
    let r = Command::new("mypy").args(["--strict", "--no-incremental", &out.path]).current_dir(&dir).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.status.success(), "mypy --strict {}:\n{}", out.path, String::from_utf8_lossy(&r.stdout));
}
