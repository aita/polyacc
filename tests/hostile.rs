//! What a spec says must not get out of the strings and comments of what polypact writes: generated code,
//! Graphviz and JSON. The parsers of such a spec also run (tests/cross/hostile.polypact, and reserved.polypact
//! for the names of a spec); here are what cannot run everywhere, and names that only the program calling
//! the parser sees.

use std::path::Path;
use std::process::Command;

mod common;
use common::{build, have, java_stderr};

const TARGETS: [&str; 8] = ["python", "go", "rust", "c", "cpp", "ocaml", "ts", "java"];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The code without comments, strings and characters, by the rules of each language
fn strip(target: &str, code: &str) -> String {
    let mut out = String::new();
    let mut s = code;
    let nested = matches!(target, "rust" | "ocaml");
    let (open, close) = if target == "ocaml" { ("(*", "*)") } else { ("/*", "*/") };
    // The length of a string from its first quote on
    let quoted = |s: &str, q: &str, escapes: bool| -> usize {
        let mut i = q.len();
        while !s[i..].starts_with(q) {
            let c = s[i..].chars().next().unwrap_or_else(|| panic!("{}: a string is not closed: {:.80}", target, s));
            assert!(q.len() > 1 || c != '\n' || target == "rust" || target == "ocaml" || q == "`", "{}: a string has a line break: {:.80}", target, s);
            i += c.len_utf8();
            if c == '\\' && escapes {
                i += s[i..].chars().next().unwrap().len_utf8();
            }
        }
        i + q.len()
    };
    let line = |s: &str| {
        // JavaScript and C++ see more line breaks than others, which would end a comment
        let more: &[char] = if target == "ts" { &['\u{2028}', '\u{2029}', '\r'] } else { &['\r'] };
        let l = &s[..s.find('\n').unwrap_or(s.len())];
        assert!(!l.contains(more), "{}: a comment has a line break: {}", target, l);
        assert!(!matches!(target, "c" | "cpp") || !l.ends_with(['\\']), "{}: a comment goes on on the next line: {}", target, l);
        l.len()
    };
    while let Some(c) = s.chars().next() {
        let n = if s.starts_with(open) && target != "python" {
            let (mut depth, mut i) = (1, 2);
            while depth > 0 {
                if s[i..].starts_with(close) {
                    depth -= 1;
                    i += 2;
                } else if target == "ocaml" && s[i..].starts_with("'\"'") {
                    i += 3;
                } else if target == "ocaml" && s[i..].starts_with('"') {
                    // (OCaml reads strings in comments)
                    i += quoted(&s[i..], "\"", true);
                } else if nested && s[i..].starts_with(open) {
                    depth += 1;
                    i += 2;
                } else {
                    i += s[i..].chars().next().unwrap_or_else(|| panic!("{}: a comment is not closed", target)).len_utf8();
                }
            }
            i
        } else if (target == "python" && c == '#') || (!matches!(target, "python" | "ocaml") && s.starts_with("//")) {
            line(s)
        } else if target == "python" && (s.starts_with("\"\"\"") || s.starts_with("'''")) {
            quoted(s, &s[..3], true)
        } else if target == "rust" && (s.starts_with("r#") || s.starts_with("r\"")) && !out.ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            let h = s[1..].find('"').filter(|&h| s[1..=h].bytes().all(|b| b == b'#'));
            h.map_or(1, |h| s[h + 2..].find(&format!("\"{}", "#".repeat(h))).unwrap() + 2 * h + 3)
        } else if c == '"' || (c == '`' && target == "ts") {
            quoted(s, &s[..1], true)
        } else if c == '`' && target == "go" {
            quoted(s, "`", false)
        } else if c == '\'' && matches!(target, "rust" | "ocaml") {
            // A character, not a lifetime or a type variable
            let t = &s[1..];
            let i = if t.starts_with('\\') { t[2..].find('\'').map(|i| i + 2) } else { t.chars().next().map(|c| c.len_utf8()).filter(|&i| t[i..].starts_with('\'')) };
            i.map_or(1, |i| i + 2)
        } else if c == '\'' && !out.ends_with(|c: char| c.is_ascii_digit()) {
            quoted(s, "'", true)
        } else {
            out.push(c);
            s = &s[c.len_utf8()..];
            continue;
        };
        out.push(' ');
        s = &s[n..];
    }
    out
}

/// Compile the files of a target, with the warnings that the cross-language tests turn on
fn compile(target: &str, name: &str, files: &[polypact::backend::OutputFile]) {
    let mut fs: Vec<(&str, &str)> = files.iter().map(|f| (f.path.as_str(), f.contents.as_str())).collect();
    let last = files.last().unwrap().path.as_str();
    let (cxx, go);
    let commands: Vec<Vec<&str>> = match target {
        "python" => {
            let mut v = vec![vec!["python3", "-W", "error", "-m", "py_compile", last]];
            if have("mypy") {
                v.push(vec!["mypy", "--strict", "--no-incremental", last]);
            }
            v
        }
        "go" => {
            go = format!("p/{}", last);
            fs = vec![("go.mod", "module hostile\n\ngo 1.21\n"), (&go, fs[0].1)];
            vec![vec!["go", "vet", "./..."]]
        }
        "rust" => vec![vec!["rustc", "--edition", "2021", "-D", "warnings", "--crate-type", "lib", "--emit", "metadata", last]],
        "c" => vec![vec!["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-Wno-unused-function", "-fsyntax-only", last]],
        "cpp" => {
            cxx = common::cxx();
            vec![vec![&cxx, "-std=c++17", "-Wall", "-Wextra", "-Werror", "-fsyntax-only", last]]
        }
        "ocaml" => vec![vec!["ocamlopt", "-c", last]],
        "ts" => vec![vec!["tsc", "--strict", "--noUncheckedIndexedAccess", "--erasableSyntaxOnly", "--noEmit", "--target", "es2022", last]],
        "java" => vec![vec!["javac", "-Xlint:all", "-Werror", "-encoding", "UTF-8", "-d", "classes", last]],
        _ => unreachable!(),
    };
    build(&format!("{}-{}", name, target), &fs, &commands);
}

fn generate(target: &str, path: &str, src: &str) -> Vec<polypact::backend::OutputFile> {
    polypact::compile_target(target, path, src).unwrap_or_else(|e| panic!("{}: {}", target, e.join("\n")))
}

/// The strings and comments of a spec and its file's name stay in strings and comments.
#[test]
fn strings_and_comments() {
    let src = std::fs::read_to_string(root().join("tests/cross/hostile.polypact")).unwrap();
    let path = "dir/x\npwned(9);\r\u{2028}pwned(9);*/ pwned(9); *) pwned(9) \\u000a pwned(9); \"\"\"\\";
    // Its strings say `pwned(` in the code of every target, or this shows nothing
    for target in TARGETS {
        for f in generate(target, path, &src) {
            assert!(f.contents.contains("pwned(") || f.path.ends_with(".h") || f.path.ends_with(".hpp"), "{}: {}", target, f.path);
            let code = strip(target, &f.contents);
            assert!(!code.contains("pwned("), "{}: {}", target, code.lines().find(|l| l.contains("pwned(")).unwrap());
        }
    }
    // The compiled extension of Python
    let f = polypact::compile_python_cython(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let code = strip("python", &f.contents);
    assert!(!code.contains("pwned("), "{}: {}", f.path, code.lines().find(|l| l.contains("pwned(")).unwrap());
}

/// NUL characters in everything a spec says: the code compiles.
#[test]
fn nul_characters() {
    let src = std::fs::read_to_string(root().join("tests/hostile/nul_characters.polypact")).unwrap();
    for target in TARGETS {
        let files = generate(target, "nul_characters.polypact", &src);
        for f in &files {
            assert!(!f.contents.contains('\0'), "{}: {}", target, f.path);
        }
        if have(target) {
            compile(target, "nul_characters", &files);
        }
    }
}

/// Generate a spec in every target and compile it, side by side
fn compile_all(name: &str, src: &str) {
    let failures: Vec<String> = std::thread::scope(|s| {
        let threads = TARGETS.map(|target| {
            s.spawn(move || {
                let files = generate(target, &format!("{}.polypact", name), src);
                if have(target) {
                    compile(target, name, &files);
                }
            })
        });
        threads.into_iter().filter_map(|t| t.join().err()).map(|e| e.downcast_ref::<String>().cloned().unwrap_or_default()).collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Externs and features with the names of tests/cross/reserved.polypact, whose functions become externs here
#[test]
fn names_of_the_interface() {
    let names = std::fs::read_to_string(root().join("tests/cross/reserved.polypact")).unwrap();
    let names: Vec<&str> = names.lines().filter_map(|l| l.strip_prefix("fn ")?.split_once(": int) -> int =")?.0.split('(').next()).collect();
    assert!(names.len() > 300, "{}", names.len());
    let mut src = "grammar Interface\n\nfeature class\nfeature delete = | new | int | __proto__ | none\nfeature with_import\nfeature constructor = | a | b\n\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\nskip /[ \\n]+/\nstart top\n".to_string();
    for (i, n) in names.iter().enumerate() {
        src += &format!("extern {}(int, string) -> int\n", n);
        src += &format!("token \"@{}\"\n", i);
    }
    src += "\nrule top = | xs=list(one) -> xs\nrule one =\n";
    for (i, n) in names.iter().enumerate() {
        src += &format!("  | \"@{}\" n=NUM -> {}(n, \"{}\")\n", i, n, n);
    }
    src += "  | #[when(class)] \"@0\" -> 0\n  | #[when(delete >= int)] \"@1\" -> 1\n  | #[when(constructor >= b)] \"@2\" -> 2\n  | #[when(with_import)] \"@3\" -> 3\n";
    compile_all("interface", &src);
}

/// Externs, features, diagnostics and start rules that some target's renaming makes the same, or turns into
/// what is there already
#[test]
fn same_names_of_the_interface() {
    let src = r#"
grammar Same

diagnostic Set
diagnostic SameAs
diagnostic Same_as
diagnostic Int
diagnostic Bool

feature new
feature new_
feature str
feature a_b = | c_d | cD_ | c_d_ | _x_
feature a_b_ = | new | new_

extern new(int) -> int
extern new_(int) -> int
extern newX(int) -> int
extern new_x(string) -> int
extern new__x(int) -> string
extern __init__(int) -> int
extern __x(int) -> int
extern _0(int) -> int
extern str(int) -> string
extern int(string) -> int

token NUM(int) = /[0-9]+/ -> int($text)
token STR(string) = /[a-z]+/
token "a" "b"
skip / /

start to_p
start toP
start to__p
start top
start top_tokens

rule to_p = | n=NUM -> new(new_(newX(new_x(new__x(n)))))
rule toP = | n=NUM -> __init__(__x(_0(int(str(n)))))
rule to__p = | #[when(new)] NUM -> 1 | #[when(new_)] "a" -> 2 | #[when(str)] "b" -> 3 | s=STR -> int(s)
rule top = | "a" -> 0 | #[when(a_b >= c_d_)] NUM NUM -> 1 | #[when(a_b_ >= new_)] NUM NUM NUM -> 2
#[check(verify)]
rule top_tokens = | n=NUM -> n

fn verify(n: int) -> () =
  (match n with | 0 -> warning(SameAs, "a") | _ -> warning(Same_as, "b"));
  warning(Set, "c");
  warning(Int, "d");
  warning(Bool, "e")
"#;
    compile_all("same", src);
}

/// Types and constructors with the names that the runtimes give to their own
#[test]
fn names_of_the_runtimes() {
    let mut names = std::collections::BTreeSet::new();
    for path in ["tests/growth/growth.polypact", "tests/cross/repair.polypact", "tests/cross/pact_glr.polypact"] {
        let src = std::fs::read_to_string(root().join(path)).unwrap();
        for f in TARGETS.iter().flat_map(|t| generate(t, path, &src)) {
            let words = f.contents.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map(polypact::backend::camel_case);
            names.extend(words.filter(|w| w.strip_prefix("Ty").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_uppercase()))));
        }
    }
    assert!(names.contains("TyStack") && names.len() > 60, "{:?}", names);
    // Each is a variant type with a constructor of the same name, then a record
    for record in [false, true] {
        let mut src = "grammar Runtimes\n\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\nskip / /\nstart top\n".to_string();
        let mut top = String::new();
        for n in &names {
            src += &if record { format!("type {} = {{ n: int, ns: List<{}> }}\n", n, n) } else { format!("type {} = {}(int, List<{}>) | {}No\n", n, n, n, n) };
            top += &format!("  | \"{}\" n=NUM -> let _x = [{}] in n\n", n, if record { format!("{} {{ n, ns: [] }}", n) } else { format!("{}(n, [{}No])", n, n) });
            src += &format!("token \"{}\"\n", n);
        }
        src += &format!("\nrule top =\n{}", top);
        compile_all("runtimes", &src);
    }
}

fn polypact(args: &[&str]) -> String {
    let r = Command::new(env!("CARGO_BIN_EXE_polypact")).args(args).current_dir(root()).output().unwrap();
    assert!(r.stderr.is_empty(), "{:?}: {}", args, java_stderr(&r.stderr));
    String::from_utf8(r.stdout).unwrap()
}

/// `polypact graph` writes well-formed graphs, whatever the literals of the spec are.
#[test]
fn graphviz() {
    let graphs = [&["graph", "tests/cross/hostile.polypact"][..], &["graph", "tests/cross/hostile.polypact", "--lexer"], &["graph", "tests/hostile/nul_characters.polypact"], &["graph", "tests/hostile/nul_characters.polypact", "--lexer"]];
    for args in graphs {
        let g = polypact(args);
        assert!(!g.contains(['\0', '\r']), "{:?}", args);
        // Every line is a statement of its own, with closed strings
        for l in g.lines() {
            let mut quotes = 0;
            let mut cs = l.chars();
            while let Some(c) = cs.next() {
                match c {
                    '\\' => drop(cs.next()),
                    '"' => quotes += 1,
                    _ => {}
                }
            }
            assert!(quotes % 2 == 0, "{:?}: {}", args, l);
            assert!(l.ends_with(['{', '}', ';']), "{:?}: {}", args, l);
        }
        // Graphviz may be missing: it only confirms
        if let Ok(mut dot) = Command::new("dot").arg("-Tcanon").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).spawn() {
            std::io::Write::write_all(&mut dot.stdin.take().unwrap(), g.as_bytes()).unwrap();
            let r = dot.wait_with_output().unwrap();
            assert!(r.status.success() && r.stderr.is_empty(), "{:?}: dot: {}", args, String::from_utf8_lossy(&r.stderr));
        }
    }
}

/// The rest after a JSON value
fn json(s: &str) -> Result<&str, String> {
    let s = s.trim_start_matches([' ', '\n']);
    let err = |s: &str| Err(format!("not JSON: {:.80}", s));
    let close = |s: &str, end: char| s.trim_start_matches([' ', '\n']).strip_prefix(end).map(|r| r.len());
    match s.chars().next() {
        Some('"') => {
            let mut cs = s[1..].chars();
            loop {
                match cs.next() {
                    Some('"') => return Ok(cs.as_str()),
                    Some('\\') => match cs.next() {
                        Some('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') => {}
                        Some('u') if (0..4).all(|_| cs.next().is_some_and(|c| c.is_ascii_hexdigit())) => {}
                        _ => return err(s),
                    },
                    Some(c) if c >= ' ' => {}
                    _ => return err(s),
                }
            }
        }
        Some(open @ ('[' | '{')) => {
            let end = if open == '[' { ']' } else { '}' };
            let mut r = &s[1..];
            if let Some(n) = close(r, end) {
                return Ok(&r[r.len() - n..]);
            }
            loop {
                if open == '{' {
                    if !r.trim_start_matches([' ', '\n']).starts_with('"') {
                        return err(r);
                    }
                    r = json(r)?.trim_start_matches([' ', '\n']).strip_prefix(':').ok_or("no `:`")?;
                }
                r = json(r)?;
                if let Some(n) = close(r, end) {
                    return Ok(&r[r.len() - n..]);
                }
                r = r.trim_start_matches([' ', '\n']).strip_prefix(',').ok_or(format!("no `,`: {:.80}", r))?;
            }
        }
        _ => {
            let n = s.find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c))).unwrap_or(s.len());
            let word = &s[..n];
            if matches!(word, "true" | "false" | "null") || (word.parse::<f64>().is_ok() && word.starts_with(|c: char| c == '-' || c.is_ascii_digit())) {
                Ok(&s[n..])
            } else {
                err(s)
            }
        }
    }
}

/// What `--json` prints is JSON, whatever the literals and the input are.
#[test]
fn json_output() {
    let hostile = "a\npwned(1);# 7; ( b\rpwned(2);# <cr>; e'\"'\"\"\"'''`$(id)`+pwned(5)+' fail; c\u{2028}pwned(3);//\u{202e}\u{2066} 1; \u{1}\u{7f}\u{0085}\u{feff}\\;";
    let nul = "a\0b7";
    let file = std::env::temp_dir().join(format!("polypact-hostile-{}.txt", std::process::id()));
    for (spec, text) in [("tests/cross/hostile.polypact", hostile), ("tests/hostile/nul_characters.polypact", nul)] {
        std::fs::write(&file, text).unwrap();
        let file = file.to_str().unwrap();
        for args in [
            &["run", spec, "--json", file][..],
            &["run", spec, "--tokens", "--json", file],
            &["ir", spec, "--json"],
            &["ir", spec, "--json", "--compact"],
            &["generate", spec, "--json", "--count", "1"],
        ] {
            let r = Command::new(env!("CARGO_BIN_EXE_polypact")).args(args).current_dir(root()).output().unwrap();
            let out = String::from_utf8(r.stdout).unwrap();
            assert!(!out.is_empty(), "{:?}: {}", args, String::from_utf8_lossy(&r.stderr));
            assert_eq!(json(&out).map(str::trim), Ok(""), "{:?}: {:.2000}", args, out);
        }
    }
    let _ = std::fs::remove_file(&file);
}
