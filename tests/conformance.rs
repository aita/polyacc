//! The IR and the extension API: `polypact ir` dumps, `polypact conformance` against the
//! interpreter, and the reference external backend in `examples/backend-plugin` (target `pyref`).

use polypact::interp::Layout;
use polypact::ir::tree::Tree;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod common;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn run(exe: &Path, args: &[&str], dir: &Path) -> Output {
    Command::new(exe).args(args).current_dir(dir).output().unwrap()
}

fn polypact(args: &[&str]) -> (i32, String, String) {
    let out = run(Path::new(env!("CARGO_BIN_EXE_polypact")), args, Path::new(ROOT));
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

/// Specs with tables, GLR, features and configurations, repairs, functions, effects and externs
const SPECS: &[&str] = &["examples/calc/calc.polypact", "tests/cross/fails.polypact", "tests/cross/early.polypact", "tests/cross/early_repair.polypact", "tests/cross/repair_fails.polypact", "tests/cross/glr.polypact", "tests/cross/dialects.polypact", "tests/cross/repair.polypact", "tests/cross/funs.polypact", "tests/cross/effects.polypact", "tests/python/feat.polypact"];

#[test]
fn ir_dumps_agree() {
    for spec in SPECS {
        let (code, sexp, err) = polypact(&["ir", spec]);
        assert_eq!(code, 0, "{}: {}", spec, err);
        let tree = Tree::parse_sexp(&sexp).unwrap_or_else(|e| panic!("{}: {}", spec, e));
        // The JSON dump is the same tree
        let (code, json, _) = polypact(&["ir", spec, "--json", "--compact"]);
        assert_eq!(code, 0);
        assert_eq!(tree.to_json().compact(), json.trim_end(), "{}", spec);
        // Every layout reads back as the same tree
        for extra in [&["--compact"][..], &["--indent", "0"][..], &["--indent", "4"][..], &["--width", "20"][..], &["--width", "40", "--indent", "4"][..]] {
            let (_, other, _) = polypact(&[&["ir", spec][..], extra].concat());
            assert_eq!(Tree::parse_sexp(&other).as_ref(), Ok(&tree), "{} {:?}", spec, extra);
        }
        let Tree::Record(name, fields) = &tree else { panic!("{}: not a record", spec) };
        assert_eq!(name, "Ir");
        assert_eq!(fields[0], ("version".to_string(), Tree::Int(polypact::ir::IR_VERSION as i64)));
    }
}

#[test]
fn ir_layouts() {
    let lines = |args: &[&str]| polypact(&[&["ir", "examples/calc/calc.polypact"][..], args].concat()).1;
    for args in [&["--compact"][..], &["--json", "--compact"][..]] {
        assert_eq!(lines(args).lines().count(), 1, "{:?}", args);
    }
    assert_eq!(lines(&["--indent", "0"]), lines(&["--compact"]));
    assert_eq!(lines(&["--json", "--indent", "0"]), lines(&["--json", "--compact"]));
    assert_eq!(lines(&[]), lines(&["--width", "100", "--indent", "2"]));
    for json in [false, true] {
        let mut last = 0;
        for (width, indent) in [(200, 2), (100, 2), (100, 4), (40, 4), (20, 2)] {
            let mut args = vec!["--width".to_string(), width.to_string(), "--indent".to_string(), indent.to_string()];
            if json {
                args.push("--json".into());
            }
            let out = lines(&args.iter().map(String::as_str).collect::<Vec<_>>());
            // Nested by `indent` spaces
            let second = out.lines().nth(1).unwrap();
            assert_eq!(second.len() - second.trim_start().len(), indent, "{}", second);
            // Within the width (narrower widths go over only where the indentation is deep)
            if width >= 100 {
                // (not counting the closing brackets of enclosing forms)
                assert!(out.lines().all(|l| l.trim_end_matches([')', ']', '}', ',']).chars().count() <= width), "width {} json {}", width, json);
            }
            // Narrower is longer
            let n = out.lines().count();
            assert!(n >= last, "width {} json {}", width, json);
            last = n;
        }
    }
    // Tables are lists of numbers that fill their lines
    let out = lines(&[]);
    assert!(out.contains(":byte_class [0 0 0"), "{}", &out[..200]);
}

#[test]
fn conformance_of_the_interpreter() {
    let (code, out, err) = polypact(&["conformance", "--target", "interp", "--jobs", "2"]);
    assert_eq!(code, 0, "{}{}", out, err);
    assert!(out.lines().any(|l| l.starts_with("PASS c (")), "{}", out);
    assert!(out.ends_with(" passed; 0 failed; 0 skipped\n"), "{}", out);
}

/// `polypact run --trace` makes the steps of the parse: the value and the errors are the same
#[test]
fn trace_parses_alike() {
    use polypact::conformance as conf;
    let manifest = std::fs::read_to_string(Path::new(ROOT).join("tests/cross/conformance.manifest")).unwrap();
    let specs = conf::read_manifest(&manifest, &Path::new(ROOT).join("tests/cross")).unwrap();
    let [mut values, mut repairs, mut specs_seen] = [0; 3];
    for e in &specs {
        let src = std::fs::read_to_string(&e.path).unwrap();
        let out = polypact::check(e.path.to_str().unwrap(), &src);
        let (Some(c), Some((g, v))) = (out.checked, out.grammar) else { panic!("{}", e.name) };
        if c.glr {
            continue;
        }
        specs_seen += 1;
        let cases = conf::cases(e, &c).unwrap();
        // The errors of an input in another dialect are made after the parse
        let dialects = !c.features.is_empty();
        let it = polypact::interp::Interp::new(c, g, v);
        conf::set_conformance_externs(&it);
        for (i, x) in cases.iter().enumerate() {
            it.reset_states();
            for s in e.init.iter().filter(|_| x.init) {
                it.init(s).unwrap();
            }
            let max = if i % 5 == 0 { 1 + i % 3 } else { 0 };
            let want = it.parse(x.config, &x.start, &x.input, max).unwrap();
            let mut text = String::new();
            let ok = it.trace_errors(x.config, &x.start, &x.input, false, max, &mut text).unwrap();
            let what = || format!("{} {:?}\n{}", x.start, x.input, text);
            assert_eq!(ok, want.ok(), "{}", what());
            let accepted: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("accept  ")).collect();
            assert_eq!(accepted, want.value.iter().map(|v| it.to_sexp(v)).collect::<Vec<_>>(), "{}", what());
            // After `accept` come the reports of the check. An error of the initial states has only `reject`
            let shown: Vec<&str> = text.lines().take_while(|l| !l.starts_with("accept  ")).filter_map(|l| l.strip_prefix("error   ")).filter(|l| !l.starts_with("(not")).collect();
            if !dialects && !text.starts_with("reject") {
                let messages: Vec<String> = want.errors.iter().map(|e| e.to_string()).collect();
                assert_eq!(shown.len(), messages.len(), "{:?}\n{}", messages, what());
                assert!(shown.iter().zip(&messages).all(|(a, b)| b.starts_with(a)), "{:?}\n{}", messages, what());
            }
            values += (!accepted.is_empty() && !want.errors.is_empty()) as usize;
            repairs += text.lines().any(|l| l.starts_with("repair  ")) as usize;
        }
    }
    assert!(specs_seen > 30 && values > 300 && repairs > 1000, "{} {} {}", specs_seen, values, repairs);
}

#[test]
fn conformance_reports_differences() {
    // A spec whose expected output is wrong fails with the first differing case
    let dir = polypact::files::temp_dir(&format!("polypact-conformance-test-{}", std::process::id())).unwrap();
    let expected = std::fs::read_to_string(Path::new(ROOT).join("tests/cross/glr.expected")).unwrap();
    std::fs::write(dir.join("glr.expected"), expected.replacen("accepted", "rejected", 1)).unwrap();
    let manifest = std::fs::read_to_string(Path::new(ROOT).join("tests/cross/conformance.manifest")).unwrap();
    let section: String = manifest.split("\n[").find(|s| s.starts_with("glr]")).map(|s| format!("[{}", s)).unwrap();
    // Paths are relative to `root`
    let section = format!("root = {}\n{}", ROOT, section.replace("tests/cross/glr.expected", dir.join("glr.expected").to_str().unwrap()));
    std::fs::write(dir.join("m.manifest"), section).unwrap();
    let (code, out, _) = polypact(&["conformance", "--target", "interp", "--manifest", dir.join("m.manifest").to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, 1, "{}", out);
    assert!(out.starts_with("FAIL glr: case 0"), "{}", out);
}

/// Build the reference backend (a separate crate with a path dependency on polypact) into its own
/// target directory under this crate's, so that it neither locks nor rebuilds the main target.
fn build_plugin() -> PathBuf {
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("backend-plugin");
    // In the profile of the tests (`cargo test --release` builds it with --release)
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["build", "--quiet", "--manifest-path", "examples/backend-plugin/Cargo.toml", "--target-dir"])
        .arg(&target)
        .args((profile == "release").then_some("--release"))
        .current_dir(ROOT)
        .status()
        .unwrap();
    assert!(status.success(), "cannot build examples/backend-plugin");
    target.join(profile).join(format!("polypact-pyref{}", std::env::consts::EXE_SUFFIX))
}

#[test]
fn reference_backend() {
    if !common::have("python") {
        return;
    }
    let exe = build_plugin();
    let root = Path::new(ROOT);
    // The full command line, with the new target listed
    let out = run(&exe, &["help"], root);
    assert!(String::from_utf8_lossy(&out.stdout).contains("pyref"), "{:?}", out);
    let out = run(&exe, &["conformance", "--target", "pyref", "--jobs", "2"], root);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}{}", text, String::from_utf8_lossy(&out.stderr));
    // It has everything, effects and guarded terminals included
    assert!(text.ends_with(" passed; 0 failed; 0 skipped\n") && text.contains("PASS effects ("), "{}", text);
    // `build -t pyref` writes a module that parses on its own
    let dir = polypact::files::temp_dir(&format!("polypact-pyref-test-{}", std::process::id())).unwrap();
    let out = run(&exe, &["build", "examples/calc/calc.polypact", "-t", "pyref", "-o", dir.to_str().unwrap()], root);
    assert!(out.status.success(), "{:?}", out);
    // --opt: checked by the backend before generating (one mechanism for every target)
    let out = run(&exe, &["build", "examples/calc/calc.polypact", "-t", "pyref", "-o", dir.to_str().unwrap(), "--opt", "module=calc2"], root);
    assert!(out.status.success() && dir.join("calc2.py").exists(), "{:?}", out);
    for (bad, msg) in [("bogus=1", "unknown option `bogus` for --target pyref"), ("module", "--opt takes <key>=<value>, not `module`"), ("module=a-b", "--opt module takes a Python identifier")] {
        let out = run(&exe, &["build", "examples/calc/calc.polypact", "-t", "pyref", "-o", dir.to_str().unwrap(), "--opt", bad], root);
        assert_eq!(out.status.code(), Some(2), "{:?}", out);
        assert!(String::from_utf8_lossy(&out.stderr).contains(msg), "{:?}", out);
    }
    let script = "import calc\nprint(calc.to_sexp(calc.parse('program', '1 + 2 * x')))";
    let out = Command::new("python3").args(["-c", script]).current_dir(&dir).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Binop :op Mul :lhs (Num 2) :rhs (Var \"x\")))}\n", "{:?}", out);
}

#[test]
fn options_of_built_in_targets() {
    // The built-in targets go through the same `--opt` parsing: only OCaml and Python have options
    let dir = polypact::files::temp_dir(&format!("polypact-opt-test-{}", std::process::id())).unwrap();
    let d = dir.to_str().unwrap();
    let (code, _, err) = polypact(&["build", "examples/calc/calc.polypact", "-t", "go", "-o", d, "--opt", "int=int64"]);
    assert_eq!((code, err.trim()), (2, "error: unknown option `int` for --target go"));
    let (code, _, err) = polypact(&["build", "examples/calc/calc.polypact", "-t", "python", "-o", d, "--opt", "style=fast"]);
    assert_eq!((code, err.trim()), (2, "error: unknown value `fast` for the Python option `style` (full or plain)"));
    let (code, _, err) = polypact(&["build", "tests/cross/dialects.polypact", "-t", "python", "-o", d, "--opt", "style=plain"]);
    assert_eq!((code, err.trim()), (1, "error: features are not supported by the Python backend with `--opt style=plain`"));
    let (code, _, err) = polypact(&["build", "examples/calc/calc.polypact", "-t", "ocaml", "-o", d, "--opt", "int"]);
    assert_eq!((code, err.trim()), (2, "error: --opt takes <key>=<value>, not `int`"));
    let (code, _, err) = polypact(&["build", "examples/calc/calc.polypact", "-t", "ocaml", "-o", d, "--opt", "int=int64"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, 0, "{}", err);
}

#[test]
fn layout_of_the_ir_tree() {
    // The shared writers lay out the same tree at any width and indentation
    let t = Tree::parse_sexp("{Ir :xs [1 2 3] :ys [(A :b 1) (B :c [4 5 6])] :s \"x\"}").unwrap();
    let l = |width, indent| Layout { width, indent, fill: false };
    assert_eq!(t.sexp(&l(100, 2)), "{Ir :xs [1 2 3] :ys [(A :b 1) (B :c [4 5 6])] :s \"x\"}");
    assert_eq!(t.sexp(&l(30, 4)), "{Ir\n    :xs [1 2 3]\n    :ys [(A :b 1)\n            (B :c [4 5 6])]\n    :s \"x\"}");
    assert_eq!(t.sexp(&l(20, 2)), "{Ir\n  :xs [1 2 3]\n  :ys [(A :b 1)\n        (B\n          :c [4 5 6])]\n  :s \"x\"}");
    assert_eq!(t.sexp(&l(12, 2)), "{Ir\n  :xs [1\n        2\n        3]\n  :ys [(A\n          :b 1)\n        (B\n          :c [4\n               5\n               6])]\n  :s \"x\"}");
    assert_eq!(t.json(&l(30, 2)), "{\n  \"xs\": [1, 2, 3],\n  \"ys\": [\n    {\"k\": \"A\", \"b\": 1},\n    {\"k\": \"B\", \"c\": [4, 5, 6]}\n  ],\n  \"s\": \"x\"\n}");
    assert_eq!(t.json(&l(100, 0)), t.to_json().compact());
}
