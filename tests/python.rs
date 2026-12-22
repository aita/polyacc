//! Python backend integration tests: generate .py from specs, run it with python3, and check it with mypy --strict.

use std::path::{Path, PathBuf};
use std::process::Command;

fn has(cmd: &str) -> bool {
    Command::new(cmd).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

fn run_case(spec: &Path, script: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir: PathBuf = std::env::temp_dir().join(format!("polyacc-py-{}-{}", std::process::id(), script));
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(spec).unwrap();
    let out = polyacc::compile_python(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&out.path), &out.contents).unwrap();
    std::fs::copy(root.join("tests/python").join(script), dir.join(script)).unwrap();

    let r = Command::new("python3").arg(script).env("POLYACC_ROOT", root).current_dir(&dir).output().expect("python3");
    assert!(r.status.success(), "{} failed:\n{}{}", script, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));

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
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/calc.polyacc"), "test_calc.py");
}

#[test]
fn python_features() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/feat.polyacc"), "test_feat.py");
}

#[test]
fn python_recover() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/recover.polyacc"), "test_recover.py");
}

#[test]
fn python_c() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/c.polyacc"), "test_c.py");
}

#[test]
fn python_c_pp() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/c_pp.polyacc"), "test_c_pp.py");
}

#[test]
fn python_cpp17() {
    if !has("python3") {
        eprintln!("python3 not found; skipping");
        return;
    }
    run_case(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp17.polyacc"), "test_cpp17.py");
}
