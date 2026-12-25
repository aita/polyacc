//! `--opt module=...`, `package=...` and the like: the names of the output.

mod common;

use common::{have, Run as _};
use std::path::Path;
use std::process::Command;

/// `--opt` can name the output in every target, and the code works under that name.
#[test]
fn names_of_the_output() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-names-{}", std::process::id())).unwrap();
    let bin = env!("CARGO_BIN_EXE_polypact");
    let build = |target: &str, opts: &[&str]| {
        let mut c = Command::new(bin);
        c.args(["build", "examples/calc/calc.polypact", "--target", target, "-o"]).arg(dir.join(target)).current_dir(root);
        for o in opts {
            c.args(["--opt", o]);
        }
        c.output().unwrap()
    };
    let run = |target: &str, cmds: &[&str]| {
        for c in cmds {
            let a: Vec<&str> = c.split(' ').collect();
            let r = Command::new(a[0]).args(&a[1..]).current_dir(dir.join(target)).run();
            assert!(r.status.success(), "{}: {}\n{}{}", target, c, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        }
    };
    let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
    // (target, tool, options, a program that uses the names, commands)
    type Use<'a> = (&'a str, &'a str, &'a [&'a str], &'a str, &'a str, &'a [&'a str]);
    let uses: &[Use] = &[
        ("python", "python", &["module=my_calc"], "main.py", "import my_calc\nassert my_calc.parse_program_tokens and my_calc.parse_program\n", &["python3 main.py"]),
        ("rust", "rust", &["module=arith"], "main.rs", "#![allow(dead_code)]\nmod arith;\nfn main() { let _: Option<arith::Loc> = None; }\n", &["rustc --edition 2021 -A warnings --emit=metadata main.rs"]),
        ("ocaml", "ocaml", &["module=arith"], "main.ml", "let _ = Arith.parse_program\n", &["ocamlc -w -a -c arith.ml", "ocamlc -c main.ml"]),
        ("ts", "ts", &["module=my-calc"], "main.ts", "import * as c from './my-calc.ts';\nif (!c.parseProgram) throw 1;\n", &["node --experimental-strip-types --no-warnings main.ts"]),
        ("c", "c", &["module=arith", "prefix=acme_ar"], "main.c", "#include \"arith.h\"\nvoid *f(void) { AcmeArArena *a = 0; (void)a; return (void *)acme_ar_parse_program; }\n", &["gcc -std=c11 -Wall -Werror -fsyntax-only main.c", "gcc -std=c11 -c arith.c"]),
        ("cpp", "cpp", &["module=arith", "namespace=acme::ar"], "main.cpp", "#include \"arith.hpp\"\nauto f(acme::ar::Arena *a) { return a; }\n", &["g++ -std=c++17 -Wall -Werror -c main.cpp", "g++ -std=c++17 -c arith.cpp"]),
        ("java", "java", &["package=com.example.ar", "class=Arith"], "Main.java", "import com.example.ar.Arith;\nclass Main { Arith a; }\n", &["javac -d out com/example/ar/Arith.java Main.java"]),
        ("go", "go", &["package=arith"], "go.mod", "module arith\n\ngo 1.21\n", &["go vet ./..."]),
    ];
    for (target, tool, opts, file, text, cmds) in uses {
        let r = build(target, opts);
        assert!(r.status.success(), "{}: {}", target, String::from_utf8_lossy(&r.stderr));
        if have(tool) {
            write(&format!("{}/{}", target, file), text);
            run(target, cmds);
        }
    }
    let bad = [
        ("python", "module=class"), ("python", "module=../x"), ("go", "package=func"), ("java", "package=java.x"), ("java", "package=a..b"), ("java", "class=String"),
        ("rust", "module=mod"), ("ocaml", "module=List"), ("ts", "module=../x"), ("c", "prefix=A_"), ("cpp", "namespace=std::x"), ("cpp", "namespace=random"), ("cpp", "namespace=time::x"), ("python", "module=re"), ("cpp", "module=a/b"), ("go", "module=x"),
    ];
    for (target, opt) in bad {
        let r = build(target, &[opt]);
        assert_eq!(r.status.code(), Some(2), "{} {}", target, opt);
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// `-o` with the ending of the target is a file
#[test]
fn the_file_of_the_output() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-out-file-{}", std::process::id())).unwrap();
    std::fs::create_dir(dir.join("dir.py")).unwrap();
    let build = |target: &str, out: &str, opts: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_polypact"));
        c.args(["build"]).arg(root.join("examples/calc/calc.polypact")).args(["--target", target, "-o", out]).args(opts).current_dir(&dir);
        let r = c.output().unwrap();
        let err = String::from_utf8(r.stderr).unwrap();
        let wrote = err.lines().filter_map(|l| l.strip_prefix("wrote ")?.split(" (").next().map(|s| s.replace('\\', "/"))).collect::<Vec<_>>().join(" ");
        (r.status.code(), if wrote.is_empty() { err } else { wrote })
    };
    for (target, out, opts, files) in [
        ("python", "a/b/my_calc.py", &[][..], "a/b/my_calc.py"),
        ("python", "x.py", &["--opt", "module=x"], "./x.py"),
        ("python", "cy/x.py", &["--cython"], "cy/x.py cy/_polypact_x.pyx"),
        ("rs", "arith.rs", &[], "./arith.rs"),
        ("ocaml", "o/arith.ml", &[], "o/arith.ml"),
        ("ts", "my-calc.ts", &[], "./my-calc.ts"),
        ("c", "c/arith.c", &[], "c/arith.h c/arith.c"),
        ("c", "c/arith.h", &["--opt", "prefix=acme"], "c/arith.h c/arith.c"),
        ("c++", "cpp/arith.hpp", &[], "cpp/arith.hpp cpp/arith.cpp"),
        ("go", "g/parser.go", &["--opt", "package=calc2"], "g/parser.go"),
        // Directories
        ("python", "dir.py", &[], "dir.py/calc.py"),
        ("python", "new.py/", &[], "new.py/calc.py"),
        ("python", "v1.2", &[], "v1.2/calc.py"),
        ("java", "src", &[], "src/calc/Calc.java"),
    ] {
        assert_eq!(build(target, out, opts), (Some(0), files.to_string()), "{} {}", target, out);
    }
    assert!(std::fs::read_to_string(dir.join("g/parser.go")).unwrap().contains("\npackage calc2\n"));
    assert!(std::fs::read_to_string(dir.join("c/arith.h")).unwrap().contains("acme_parse_program"));
    for (target, out, opts, want) in [
        ("python", "x.go", &[][..], "error: -o x.go: the files of --target python end in `.py` (a directory of this name: `x.go/`)\n"),
        ("cpp", "x.cc", &[], "error: -o x.cc: the files of --target cpp end in `.hpp` and `.cpp` (a directory of this name: `x.cc/`)\n"),
        ("python", "x.py", &["--opt", "module=y"], "error: -o names the file `x`, and --opt module `y`\n"),
        ("python", "a/re.py", &[], "error: -o: `re` must be a Python name that is no keyword nor a module that Python itself needs\n"),
        ("go", "x_test.go", &[], "error: -o x_test.go: Go does not take a file of this name as a part of the package\n"),
        (
            "java",
            "X.java",
            &[],
            "error: -o X.java: Java takes a directory here. The names of the package and the class, --opt package=.. and --opt class=.., are those of the file in it\n",
        ),
    ] {
        assert_eq!(build(target, out, opts), (Some(2), want.to_string()));
    }
    std::fs::remove_dir_all(&dir).ok();
}
