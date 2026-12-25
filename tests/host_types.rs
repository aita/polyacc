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

/// The errors for a table for tests/ocaml/host.polypact, without the file
fn refused(target: &str, table: &str) -> String {
    let dir = polypact::files::temp_dir(&format!("polypact-host-bad-{}-{}", target, std::process::id())).unwrap();
    let file = dir.join("t.types");
    std::fs::write(&file, table).unwrap();
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ocaml/host.polypact");
    let r = Command::new(env!("CARGO_BIN_EXE_polypact")).arg("build").arg(spec).args(["--short", "--target", target, "--types"]).arg(&file).arg("-o").arg(&dir).run();
    assert_eq!(r.status.code(), Some(1), "{}", table);
    std::fs::remove_dir_all(&dir).unwrap();
    let all = String::from_utf8(r.stderr).unwrap();
    all.lines().filter_map(|l| l.split_once("t.types:")).map(|(_, l)| format!("{}\n", l.trim())).collect()
}

#[test]
fn rust() {
    if !have("rust") {
        return;
    }
    let files = &[("host_ast.rs", "host_ast.rs"), ("host_test.rs", "host_test.rs")];
    let dir = run("rust", &Build { target: "rust", files, commands: &["rustc --edition 2021 -A dead_code -D warnings host_test.rs", "./host_test"] });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_mistakes() {
    let all = |module: &str, expr: &str, op: &str| {
        let loc = "type loc = { line, column, end_line, end_column }";
        let types = "type Lit = Int | Str | Null\ntype Arg = { name, value, at }\ntype Stmt by kind at loc = Let | Eval | Block";
        refused("rust", &format!("extern rust \"{}\"\n{}\n{}\ntype Expr{} = Const | Name | Bin | Call\ntype Op{} = Add | Sub\n", module, loc, types, expr, op))
    };
    assert_eq!(all("crate:ast", " by kind at loc", ""), "`crate:ast` is not the path of a Rust module\n");
    assert_eq!(all("crate::ast", " by kind at loc", " as fn"), "`fn` cannot be the name of a type in Rust\n");
    assert_eq!(all("ast", " by kind", " as Lit"), "the actions read the location of a `Expr`, which it does not have in the table: write `type Expr by kind at loc`\n`Lit` and `Op` are the same type in the table, which they cannot be in Rust\n");
    assert!(all("ast", " at loc", "").contains("error: `by` is missing before `at`"));
}

#[test]
fn cpp() {
    if !have("cpp") {
        return;
    }
    let files = &[("host_ast.hpp", "host_ast.hpp"), ("host_stmts.hpp", "host_stmts.hpp"), ("host_test.cpp", "host_test.cpp")];
    let dir = run("cpp", &Build { target: "cpp", files, commands: &["g++ -std=c++17 -Wall -Wextra -Werror -o host_test host_test.cpp host.cpp", "./host_test"] });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cpp_mistakes() {
    let loc = "type loc = { line, column, end_line, end_column }";
    let types = "type Lit = Int | Str | Null\ntype Arg = { name, value, at }\ntype Stmt by kind at loc = Let | Eval | Block";
    let all = |header: &str, expr: &str, op: &str| {
        refused("cpp", &format!("extern cpp {}\n{}\n{}\ntype Expr{} = Const | Name | Bin | Call\ntype Op{} = Add | Sub\n", header, loc, types, expr, op))
    };
    assert_eq!(all("\"ast.hpp\" as int", " by kind at loc", " as \"A::B\""), "`int` cannot be the name of a namespace in C++\n");
    assert_eq!(all("\"\"", " by kind", " as int"), "the actions read the location of a `Expr`, which it does not have in the table: write `type Expr by kind at loc`\n`` is not the name of a header\n`int` cannot be the name of a type in C++\n");
}

#[test]
fn c() {
    if !have("c") {
        return;
    }
    let files = &[("host_ast.h", "host_ast.h"), ("host_stmts.h", "host_stmts.h"), ("host_test.c", "host_test.c")];
    let dir = run("c", &Build { target: "c", files, commands: &["gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -o host_test host_test.c host.c", "./host_test"] });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c_mistakes() {
    let all = |header: &str, expr: &str, op: &str| refused("c", &format!("extern c {}\ntype loc type Lit by kind type Arg type Stmt by kind at loc\ntype Expr{}\ntype Op{}\n", header, expr, op));
    assert_eq!(all("\"ast.h\" prefix int", " by kind at loc", " as \"struct op\""), "`int` cannot be the prefix of names in C\n");
    assert_eq!(all("\"a\"", " as \"A::B\" by kind in union at loc", " = Add as ADD"), "`A::B` cannot be the name of a type in C\n`union` cannot be the name of a field in C\n");
    assert_eq!(all("\"a\"", " by kind", ""), "the actions read the location of a `Expr`, which it does not have in the table: write `type Expr by kind at loc`\n");
}

/// Names that the target cannot have, after `by` and `at` too
#[test]
fn names_that_are_keywords() {
    let dir = polypact::files::temp_dir(&format!("polypact-host-keywords-{}", std::process::id())).unwrap();
    for (target, module, clauses, bad) in [
        ("rust", "crate::a", "by type at loc", "type"),
        ("rust", "crate::a", "by kind at type", "type"),
        ("rust", "crate::a", "by kind: type at loc", "type"),
        ("cpp", "a.hpp", "by class at loc", "class"),
        ("c", "a.h", "by int in u at loc", "int"),
        ("c", "a.h", "by kind in union at loc", "union"),
        ("ocaml", "A", "by type at loc", "type"),
        ("python", "a", "at class", "class"),
        ("java", "a", "at class", "class"),
        ("go", "a", "at type", "type"),
        ("ts", "./a.ts", "by __proto__ at loc", "__proto__"),
    ] {
        let table = dir.join("a.types");
        std::fs::write(&table, format!("extern {} \"{}\"\ntype loc\ntype Lit {}\n", target, module, clauses)).unwrap();
        let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ocaml/host.polypact");
        let r = Command::new(env!("CARGO_BIN_EXE_polypact")).arg("build").arg(spec).args(["--target", target, "--types"]).arg(&table).arg("-o").arg(&dir).run();
        let err = String::from_utf8(r.stderr).unwrap();
        assert!(!r.status.success() && err.contains(&format!("`{}` cannot be the name of", bad)), "{} {}: {}", target, clauses, err);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
