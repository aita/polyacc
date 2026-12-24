//! Specs made to take long: whatever is in a file of a few hundred kilobytes, `polypact check` and `polypact fmt` end soon, and
//! print no more than some times its size. (What grows faster by nature, the parse tables, is only limited from
//! outside: SECURITY.md.) Time and memory of the generated parsers: tests/growth.rs.

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HEAD: &str = "grammar G\ntoken A = /a/\nskip / /\nstart s\n";
const RULE: &str = "rule s = | A -> ()\n";

fn each(n: usize, f: impl Fn(usize) -> String) -> String {
    (0..n).fold(String::new(), |mut s, i| {
        let _ = write!(s, "{}", f(i));
        s
    })
}

fn specs() -> Vec<(&'static str, String)> {
    let one = |e: String| format!("{HEAD}rule s = | A -> {e}\n");
    vec![
        ("lexical errors in one line", format!("{HEAD}{}", "$a".repeat(100_000))),
        ("control characters", "\u{feff}\0".repeat(100_000)),
        ("syntax errors", format!("{HEAD}{}", "rule rule\n".repeat(50_000))),
        ("unknown types", format!("{HEAD}{}{RULE}", each(40_000, |i| format!("type T{i} = C{i}(Nope{i})\n")))),
        ("constructors in one line", format!("{HEAD}type T = {}\n{RULE}", each(80_000, |i| format!("{}C{i}", if i > 0 { " | " } else { "" })))),
        ("a chain of functions", format!("{HEAD}{}fn f8000(x: int) -> int = x\n{RULE}", each(8_000, |i| format!("fn f{i}(x: int) -> int = f{}(x)\n", i + 1)))),
        ("a cycle of functions", format!("{HEAD}{}{RULE}", each(2_000, |i| format!("fn f{i}(xs: List<int>) -> int = match xs with [] -> 0 | [_, ..r] -> f{}(r)\n", (i + 1) % 2_000)))),
        ("nested comments", format!("{HEAD}{}{}\n{RULE}", "/*".repeat(100_000), "*/".repeat(100_000))),
        ("open comments", format!("{HEAD}{}", "/*".repeat(100_000))),
        ("parentheses", one(format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000)))),
        ("a long sum", one(["1"; 100_000].join("+"))),
        ("a long list", one(format!("[{}]", ["1"; 100_000].join(",")))),
        ("a long name", format!("{HEAD}rule s = | {} -> ()\n", "x".repeat(1_000_000))),
        ("types in types", format!("{HEAD}type T = {}int{}\n{RULE}", "List<".repeat(50_000), ">".repeat(50_000))),
        ("a regex with exponentially many states", "grammar G\ntoken A = /(a|b)*a(a|b){30}/\nstart s\nrule s = | A -> ()\n".into()),
        ("repetitions of repetitions", "grammar G\ntoken A = /((a{0,1000}b){0,1000}c){0,1000}/\nstart s\nrule s = | A -> ()\n".into()),
        ("rules that expand", format!("{HEAD}rule s = | r40 -> ()\n#[inline]\nrule r0 = | A -> () | A A -> ()\n{}", each(40, |i| format!("#[inline]\nrule r{} = | r{i} r{i} -> ()\n", i + 1)))),
        ("a rule with endless instances", format!("{HEAD}rule m(X) = | m(option(X)) -> () | A -> ()\nrule s = | m(A) -> ()\n")),
        ("options of 30 tokens", format!("{HEAD}rule s = | {}-> ()\n", each(30, |i| format!("\"o{i}\"? ")))),
        ("a conflict with a long example", format!("{HEAD}token \"g\"\nrule s = | A {}-> () | A {}-> ()\nrule z = | A -> () | A A -> ()\n", "z \"g\" ".repeat(2000), "z \"g\" ".repeat(1999))),
        ("alternatives that conflict", format!("{HEAD}token \"if\" \"then\" \"+\"\nrule s =\n  | A -> ()\n  | s \"+\" s -> ()\n  | \"if\" s \"then\" s -> ()\n{}", "  | \"if\" s\n".repeat(700))),
        ("30 features", format!("grammar G\n{}token A = /a/\nstart s\nrule s =\n{}  | A -> ()\n", each(30, |i| format!("feature f{i}\n")), each(30, |i| format!("  | #[when(f{i})] {}-> ()\n", "A ".repeat(i + 2))))),
    ]
}

#[test]
fn time_and_output() {
    let dir = polypact::files::temp_dir(&format!("polypact-hostile-specs-{}", std::process::id())).unwrap();
    let run = |name: &str, text: &str, args: &[&str]| -> Option<String> {
        let (spec, out) = (dir.join(format!("{}.polypact", name.replace(' ', "_"))), dir.join(format!("{}.{}", name.replace(' ', "_"), args[0])));
        std::fs::write(&spec, text).unwrap();
        let to = |p: &Path| Stdio::from(std::fs::File::create(p).unwrap());
        let begin = Instant::now();
        let mut child = Command::new(env!("CARGO_BIN_EXE_polypact")).args(args).arg(&spec).stdout(to(&out)).stderr(to(&out.with_extension("err"))).spawn().unwrap();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            // (Less than 2 s each in a release build)
            if begin.elapsed() > Duration::from_secs(60) {
                child.kill().unwrap();
                child.wait().unwrap();
                return Some(format!("{}: `polypact {}` takes more than 60 s", name, args.join(" ")));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let size = std::fs::metadata(&out).unwrap().len() + std::fs::metadata(out.with_extension("err")).unwrap().len();
        if !matches!(status.code(), Some(0..=2)) || size > 20 * text.len() as u64 + 5_000_000 {
            return Some(format!("{}: `polypact {}`: {}, {} bytes of output for {}", name, args.join(" "), status, size, text.len()));
        }
        None
    };
    let specs = specs();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures: Vec<String> = std::thread::scope(|s| {
        let work = || {
            let mut out = Vec::new();
            while let Some((name, text)) = specs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                out.extend(run(name, text, &["check"]));
                out.extend(run(name, text, &["fmt", "--check"]));
            }
            out
        };
        let threads: Vec<_> = (0..2).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
