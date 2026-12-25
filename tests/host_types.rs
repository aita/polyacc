//! Parsers that make values of types that the program has already (`polypact build --types`): that of
//! tests/ocaml/host.polypact in each language, with types and a table written by hand. The programs print the same as
//! that of OCaml (`ocaml_host_types` in tests/cross.rs).

mod common;

use common::{have, Run as _};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Build {
    target: &'static str,
    /// Copied from tests/<language>: from, to
    files: &'static [(&'static str, &'static str)],
    commands: &'static [&'static str],
}

/// What the last command prints is that of the OCaml program
fn run(lang: &str, b: &Build) -> PathBuf {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let dir = polypact::files::temp_dir(&format!("polypact-host-{}-{}", lang, std::process::id())).unwrap();
    let r = Command::new(env!("CARGO_BIN_EXE_polypact"))
        .args(["build", "ocaml/host.polypact", "--target", b.target, "--types", &format!("{}/host.types", lang), "-o"])
        .arg(&dir)
        .current_dir(&tests)
        .run();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    for (from, to) in b.files {
        let to = dir.join(to);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(tests.join(lang).join(from), to).unwrap();
    }
    let mut out = String::new();
    for c in b.commands {
        let a: Vec<&str> = c.split(' ').collect();
        let r = Command::new(a[0]).args(&a[1..]).current_dir(&dir).run();
        out = String::from_utf8(r.stdout).unwrap();
        assert!(r.status.success(), "{}: {}\n{}{}", dir.display(), c, out, String::from_utf8_lossy(&r.stderr));
    }
    assert_eq!(out, std::fs::read_to_string(tests.join("ocaml/host.expected")).unwrap());
    dir
}

#[test]
fn python() {
    if !have("python") {
        return;
    }
    let files = &[("host_ast.py", "host_ast.py"), ("host_stmts.py", "host_stmts.py"), ("test_host.py", "test_host.py")];
    let dir = run("python", &Build { target: "python", files, commands: &["python3 test_host.py"] });
    if have("mypy") {
        let r = Command::new("mypy").args(["--strict", "--no-incremental", "host.py", "test_host.py"]).current_dir(&dir).run();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stdout));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Classes that do not fit the table are reported when the parser is imported, all of them
#[test]
fn python_checks_the_classes() {
    if !have("python") {
        return;
    }
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let dir = polypact::files::temp_dir(&format!("polypact-host-python-check-{}", std::process::id())).unwrap();
    let build = ["build", "ocaml/host.polypact", "--target", "python", "--types", "python/host.types", "-o"];
    let r = Command::new(env!("CARGO_BIN_EXE_polypact")).args(build).arg(&dir).current_dir(&tests).run();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let copy = |name: &str, changes: &[(&str, &str)]| {
        let mut s = std::fs::read_to_string(tests.join("python").join(name)).unwrap();
        for (a, b) in changes {
            assert!(s.contains(a), "{}", a);
            s = s.replace(a, b);
        }
        std::fs::write(dir.join(name), s).unwrap();
    };
    // A field that is missing, one too many, one with a default value, a class and a member that are missing
    copy(
        "host_ast.py",
        &[
            ("class StrLit:\n    value: str\n", "class StrLit:\n    text: str\n"),
            ("    value: Literal\n    span: Span\n", "    value: Literal\n    span: Span\n    type: str\n"),
            ("    args: Sequence[Arg]\n    span: Span\n", "    args: Sequence[Arg]\n    span: Span\n    type: str = \"\"\n"),
            ("class Arg(", "class Argument("),
        ],
    );
    copy("host_stmts.py", &[("    MINUS = \"-\"\n", "")]);
    let r = Command::new("python3").args(["-c", "import host"]).current_dir(&dir).run();
    let err = String::from_utf8(r.stderr).unwrap();
    assert!(!r.status.success());
    let want = "TypeError: the types are not those of the table (polypact build --types):
  host_ast.StrLit(value): missing a required argument: 'text'
  host_stmts has no Sign.MINUS
  host_ast.Const(value, span): missing a required argument: 'type'
  host_ast has no Arg
";
    assert!(err.ends_with(want), "{}", err);
    let _ = std::fs::remove_dir_all(&dir);
}
