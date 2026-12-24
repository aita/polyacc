//! UI tests: check tests/ui/*.polypact and compare diagnostics against *.stderr.
//! To update expectations, run `BLESS=1 cargo test --test ui`.

mod common;

use std::fs;
use std::path::Path;

#[test]
fn ui() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ui");
    // Imports are relative to the spec, which messages call by its file name
    std::env::set_current_dir(&dir).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    let mut failures = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    let mut n = 0;
    for path in entries {
        if path.extension().is_none_or(|e| e != "polypact") {
            continue;
        }
        n += 1;
        let src = fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let out = polypact::check(&name, &src);
        let mut actual: String = out.diags.items.iter().map(|d| polypact::diag::render_short(&out.file, d) + "\n").collect();
        if actual.is_empty() {
            actual = "ok\n".into();
        }
        let expected_path = path.with_extension("stderr");
        if bless {
            fs::write(&expected_path, &actual).unwrap();
            continue;
        }
        let expected = fs::read_to_string(&expected_path).unwrap_or_default();
        if expected != actual {
            failures.push(format!("--- {}\n[expected]\n{}[actual]\n{}", name, expected, actual));
        }
    }
    assert!(n > 0, "no ui tests found");
    assert!(failures.is_empty(), "{} ui test(s) failed:\n{}", failures.len(), failures.join("\n"));
}

/// All specs in the directories of examples/ must pass without errors.
#[test]
fn examples_check() {
    let specs = common::specs(&["examples/calc", "examples/c", "examples/cpp17"]);
    assert!(specs.len() >= 5, "{:?}", specs);
    for path in specs {
        let out = polypact::check(&path.to_string_lossy(), &fs::read_to_string(&path).unwrap());
        // A token without a pattern is intentional where the driver supplies it (TYPE_NAME in examples/c/c.polypact)
        let msgs: Vec<String> = out
            .diags
            .items
            .iter()
            .map(|d| polypact::diag::render_short(&out.file, d))
            .filter(|m| !m.contains("has no pattern, so the generated lexer never produces it"))
            .collect();
        assert!(out.checked.is_some() && msgs.is_empty(), "{}:\n{}", path.display(), msgs.join("\n"));
    }
}
