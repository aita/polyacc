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

#[test]
fn typescript() {
    if !have("ts") {
        return;
    }
    let files = &[("host_ast.ts", "host_ast.ts"), ("host_stmts.ts", "host_stmts.ts"), ("host_test.ts", "host_test.ts")];
    let commands = &[
        "tsc --strict --noUncheckedIndexedAccess --erasableSyntaxOnly --noEmit --allowImportingTsExtensions --target es2022 --module nodenext --lib es2022 host_test.ts",
        "node --experimental-strip-types --no-warnings host_test.ts",
    ];
    let dir = run("ts", &Build { target: "ts", files, commands });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn java() {
    if !have("java") {
        return;
    }
    let files = &[
        ("HostAst.java", "com/example/Ast.java"),
        ("HostStmt.java", "com/example/stmts/Stmt.java"),
        ("HostSign.java", "com/example/stmts/Sign.java"),
        ("HostTest.java", "HostTest.java"),
    ];
    let commands = &[
        "javac -Xlint:all -Werror -d classes HostTest.java com/example/Ast.java com/example/stmts/Stmt.java com/example/stmts/Sign.java host/Host.java",
        "java -cp classes HostTest",
    ];
    let dir = run("java", &Build { target: "java", files, commands });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn go() {
    if !have("go") {
        return;
    }
    let files = &[
        ("host.mod", "go.mod"),
        ("host_ast.go", "ast/ast.go"),
        ("host_sign.go", "ast/sign/sign.go"),
        ("host_stmt.go", "host/stmt.go"),
        ("host_main.go", "main.go"),
    ];
    let commands = &["mv host.go host", "go vet ./...", "go run ."];
    let dir = run("go", &Build { target: "go", files, commands });
    let _ = std::fs::remove_dir_all(&dir);
}
