//! The time of a parse grows with the length of the input, not faster: lexing, recovery, repairs, maps,
//! lists, strings, deep nesting, S-expressions and GLR, in every language. The driver of each
//! (tests/growth/main.*; driver.rs for Rust, since Cargo takes a main.rs for a test) measures the CPU time of an input that takes at least 5 ms (10 where code is compiled as it runs), and of one 8
//! times as long, which takes about 8 times as long if the time is linear, and 64 times if it is quadratic. What
//! else the machine does may disturb that, so a suspicious result is measured again.
//!
//! What is known to grow faster is marked with the reason. It is measured too, to see that this test
//! notices such growth, but does not fail.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

mod common;
use common::{build, cxx, have, java_stderr, Run as _};

/// More than this for 8 times the input is too much. (Maps that leave the cache get to 24.)
const LIMIT: f64 = 36.0;

struct Kind {
    name: &'static str,
    start: &'static str,
    /// Also print the value and the errors
    show: bool,
    /// The largest n of the first measurement
    cap: usize,
    /// The input: the second and the fourth part n times each, the others once. `~` is a line break,
    /// `@` the number of the repetition.
    text: [&'static str; 5],
}

const fn kind(name: &'static str, start: &'static str, text: [&'static str; 5]) -> Kind {
    Kind { name, start, show: true, cap: 100_000, text }
}

/// Values and stacks that nest: 8 * cap deep, only parsed, since what walks a value recurses
const fn deep(name: &'static str, text: [&'static str; 5]) -> Kind {
    Kind { name, start: "items", show: false, cap: 20_000, text }
}

const KINDS: &[Kind] = &[
    kind("tokens", "items", ["", "x; 12; \"a\"; ", "", "", ""]),
    kind("spaces", "items", ["", " ", "x;", "~", ""]),
    kind("comments", "items", ["", "# comment~", "x;", "/* * */", ""]),
    kind("long name", "items", ["", "x", "", "", ";"]),
    kind("long string", "items", ["\"", "a", "", "\\", "\";"]),
    kind("long number", "items", ["", "9", ";", "", ""]),
    kind("lexical errors", "items", ["", "$", "", "", ""]),
    kind("open string", "items", ["\"", "x ;", "", "", ""]),
    kind("errors", "items", ["x ", "( ; x ; ) x ; ", "", "", ";"]),
    kind("errors without repairs", "items", ["", "x ) ) ) ) ) ; x ; x ; x ; ", "", "", ""]),
    kind("errors without recovery", "items", ["", ") ) ) x ", "", "", ""]),
    // (With repairs, the parser once found the same one for ever)
    kind("errors that a repair leads to", "letters", ["", "!; ", "", "", ""]),
    kind("action errors before a token", "letters", ["", "?!; ", "", "", ""]),
    kind("action errors", "items", ["", "fail; ", "", "", ""]),
    kind("missing tokens", "items", ["", "x~", "", "", ""]),
    kind("extra tokens", "items", ["", "x x; x;; ", "", "", ""]),
    kind("map of strings", "names", ["", "a@ ", "", "", ""]),
    kind("map of one string", "names", ["", "a ", "", "", ""]),
    kind("map of integers", "ints", ["", "@ ", "", "", ""]),
    kind("map of multiples", "ints", ["", "@0000000 ", "", "", ""]),
    kind("prepending", "turned", ["", "a ", "", "", ""]),
    kind("characters", "letters", ["\"", "a", "", "", "\""]),
    kind("replacing, splitting and joining", "letters", ["fail \"", "xa", "", "", "\""]),
    // (Half of the text is looked for in the other)
    kind("search for a long text", "letters", ["? \"", "aa", "", "", "\""]),
    kind("slicing and escapes", "letters", ["* \"", " \\\\n", "", " ", "\""]),
    kind("long number of base 16", "letters", ["/ \"", "0", "7", "", "\""]),
    kind("comprehension", "letters", ["(", "a b ", ")", "", ""]),
    kind("comprehension of two lists", "letters", ["(", "a b ", ";)", "", ""]),
    deep("nesting", ["", "( x; ", "", ") ", ""]),
    deep("open brackets", ["", "( ", "", "", ""]),
    deep("errors in depth", ["", "( ", "", ") ; x ; x ; ", ""]),
    deep("closing brackets", ["", ") ", "", "", ""]),
    // Each `/*` could begin a comment, and each `$` a mark, which is in one of seven states where the next begins
    kind("open comments", "items", ["", "/*a;", "", "", ""]),
    kind("open comments of two kinds", "items", ["", "/*a;<%b;", "", "", ""]),
    kind("open comments and long tokens", "items", ["", "/*aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa a;", "", "", "\""]),
    kind("open marks", "items", ["", "$a", "", "", ""]),
];

/// Of the GLR parser of growth_glr.polypact
const GLR_KINDS: &[Kind] = &[
    kind("statements", "items", ["", "t(x); 1; ", "", "", ""]),
    kind("ambiguous statements", "items", ["", "1+1+1+1+1+1+1+1+1+1; ", "", "", ""]),
    // (Until the limit of the work, which ends the parse. The time to there is the same for every length, but
    // that of the lexer isn't)
    kind("ambiguous sum", "ints", ["1", "+1", "", "", ""]),
    kind("list with an empty end", "names", ["", "x ", "", "", ""]),
    kind("list", "turned", ["", "x; ", "x", "", ""]),
    kind("brackets", "letters", ["", "(", "", ")", ""]),
    kind("errors", "items", ["", "t(x; 1 1; 1; 1; ", "", "", ""]),
    // (Right after an error, others are not reported, so nothing limits their number)
    kind("errors that are not reported", "items", [") ", "; ) ", "", "", ""]),
    kind("dropped tokens", "items", ["", ") ", "", "", ";"]),
    kind("error after a long phrase", "items", ["", "1+1 1", "", "", ";"]),
    kind("lexical errors", "items", ["", "$; ", "", "", ""]),
    kind("lexical errors without recovery", "names", ["", "$x ", "", "", ""]),
    // (The stack gets as deep as the input is long. A token is tried for 1000 reductions at most, so the time
    // for an error grows until then: a repetition is long enough to get there in the first measurement)
    kind("errors without recovery", "names", ["", "x x x x x x x x x x x x ; ", "", "", ""]),
    kind("error in a list", "turned", ["", "x; ", "x x ", "x; ", "x"]),
    kind("error in brackets", "letters", ["", "(", "x", ")", ""]),
];

/// What is known to grow faster: what the name of the driver starts with, the kind, and why
const KNOWN: &[(&str, &str, &str)] = &[
    // DESIGN.md section 6.2
    ("ts", "prepending", "a list that users see is an array, which `[x, ..xs]` copies"),
    // (C++ and Cython too)
    ("c", "search for a long text", "the search compares at each place; in most specs what is looked for is a short literal"),
    ("ocaml", "search for a long text", "as in C"),
    ("java", "search for a long text", "as in C (String.indexOf)"),
    ("ts", "comprehension", "it puts the elements on such a list"),
    ("ts", "comprehension of two lists", "it puts the elements on such a list"),
];

fn known(lang: &str, k: &Kind) -> Option<&'static str> {
    KNOWN.iter().find(|x| lang.starts_with(x.0) && x.1 == k.name).map(|x| x.2)
}

/// The lines of the driver's input: the kinds, and the n to start with
fn input(kinds: &[(&Kind, usize)]) -> String {
    kinds.iter().fold(String::new(), |mut out, (k, first)| {
        let _ = writeln!(out, "{}\t{}\t{}\t{}\t{}\t{}", k.name, k.start, k.show as u8, k.cap, k.text.join("\t"), first);
        out
    })
}

/// Measure with the program that `driver` starts, whose arguments get the file of the kinds first
fn measure(kinds: &'static [Kind], lang: &str, dir: &Path, driver: &dyn Fn(&Path) -> Command) {
    let mut left: Vec<(&Kind, usize)> = kinds
        .iter()
        // (Repairs change nothing without errors)
        .filter(|k| !lang.ends_with("repairs") || ["error", "open", "tokens", "brackets"].iter().any(|w| k.name.contains(w)))
        .map(|k| (k, 100)).collect();
    let mut report = String::new();
    for attempt in 0..5 {
        // (Named after the process: tests of another run may use the same directory)
        let file = dir.join(format!("kinds-{}-{}.txt", std::process::id(), attempt));
        std::fs::write(&file, input(&left)).unwrap();
        let r = driver(&file).current_dir(dir).run();
        let _ = std::fs::remove_file(&file);
        let out = String::from_utf8_lossy(&r.stdout);
        assert!(r.status.success(), "{}: the driver failed after\n{}\n{}", lang, out, java_stderr(&r.stderr));
        let lines: Vec<Vec<&str>> = out.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(lines.len(), left.len(), "{}: {}", lang, out);
        report.clear();
        let mut again = Vec::new();
        for ((k, _), l) in left.iter().zip(&lines) {
            let (n, one, eight): (usize, f64, f64) = (l[1].parse().unwrap(), l[2].parse().unwrap(), l[3].parse().unwrap());
            if std::env::var_os("POLYPACT_TIMES").is_some() {
                common::say(&format!("growth {}, {}: {:.4} s for {}, {:.1} times as much for 8 times that", lang, k.name, one, n, eight / one));
            }
            // (Too little to tell, or not more than what linear growth from 5 or 10 ms would take)
            let fine = eight < LIMIT * one || eight < 0.08;
            match known(lang, k) {
                Some(why) if fine && attempt == 0 => common::say(&format!("growth {}: `{}` is known to grow fast ({}), but did not", lang, k.name, why)),
                None if !fine => {
                    let _ = writeln!(report, "{}, {}: {:.3} s for {}, {:.3} s for 8 times that", lang, k.name, one, n, eight);
                    // (From this n on: a disturbed measurement of a smaller one would hide the growth)
                    again.push((*k, n));
                }
                _ => {}
            }
        }
        left = again;
        if left.is_empty() {
            return;
        }
    }
    panic!("the time grows faster than the input (see tests/growth.rs):\n{}", report);
}

#[derive(Clone, Copy, PartialEq)]
enum Parser {
    Plain,
    Repair,
    Glr,
}

fn spec(parser: Parser) -> String {
    let file = if parser == Parser::Glr { "tests/growth/growth_glr.polypact" } else { "tests/growth/growth.polypact" };
    let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    if parser == Parser::Repair {
        src.replacen("grammar Growth", "#[repair]\ngrammar Growth", 1)
    } else {
        src
    }
}

fn run(tool: &str, parser: Parser) {
    if !have(tool) {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let main = |name: &str| std::fs::read_to_string(root.join("tests/growth").join(name)).unwrap();
    let src = spec(parser);
    let compile = |target: &str| polypact::compile_target(target, "growth.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let (of_name, of_lang) = match parser {
        Parser::Plain => ("", ""),
        Parser::Repair => ("-repair", " with repairs"),
        Parser::Glr => ("-glr", " with GLR"),
    };
    let name = format!("growth{}-{}", of_name, tool);
    let lang = format!("{}{}", tool, of_lang);
    let kinds = if parser == Parser::Glr { GLR_KINDS } else { KINDS };
    let built = |target: &str, extra: &[(&str, &str)], commands: &[Vec<&str>]| {
        let files = compile(target);
        let files: Vec<(&str, &str)> = files.iter().map(|f| (f.path.as_str(), f.contents.as_str())).chain(extra.iter().copied()).collect();
        build(&name, &files, commands)
    };
    // How users build it, without the sanitizers
    match tool {
        "c" => {
            // (The type differs between the specs)
            let items = format!("-DITEMS={}", common::c_value_type(&compile("c")[0].contents, "bool growth_parse_items("));
            let dir = built("c", &[("main.c", &main("main.c"))], &[vec!["gcc", "-std=c11", "-O2", &items, "main.c", "growth.c", "-o", "driver"]]);
            measure(kinds, &lang, &dir, &|f| with(Command::new(dir.join("driver")), f));
        }
        "cpp" => {
            let cxx = cxx();
            let dir = built("cpp", &[("main.cpp", &main("main.cpp"))], &[vec![&cxx, "-std=c++17", "-O2", "main.cpp", "growth.cpp", "-o", "driver"]]);
            measure(kinds, &lang, &dir, &|f| with(Command::new(dir.join("driver")), f));
        }
        "rust" => {
            let dir = built("rust", &[("main.rs", &main("driver.rs"))], &[vec!["rustc", "--edition", "2021", "-O", "main.rs", "-o", "driver"]]);
            measure(kinds, &lang, &dir, &|f| with(Command::new(dir.join("driver")), f));
        }
        "go" => {
            let files = compile("go");
            let files = [("go.mod", "module growthtest\n\ngo 1.21\n"), ("growth/growth.go", &files[0].contents), ("main.go", &main("main.go"))];
            let dir = build(&name, &files, &[vec!["go", "build", "-o", "driver", "."]]);
            measure(kinds, &lang, &dir, &|f| with(Command::new(dir.join("driver")), f));
        }
        "ocaml" => {
            let dir = built("ocaml", &[("main.ml", &main("main.ml"))], &[vec!["ocamlopt", "-O3", "growth.ml", "main.ml", "-o", "driver"]]);
            measure(kinds, &lang, &dir, &|f| with(Command::new(dir.join("driver")), f));
        }
        "ts" => {
            let dir = built("ts", &[("main.mjs", &main("main.mjs")), ("package.json", "{\"type\": \"module\"}\n")], &[]);
            measure(kinds, &lang, &dir, &|f| {
                let mut c = Command::new("node");
                c.args(["--experimental-strip-types", "--no-warnings", "main.mjs"]);
                with(c, f)
            });
        }
        "java" => {
            let dir = built("java", &[("Main.java", &main("Main.java"))], &[vec!["javac", "-d", "classes", "Main.java", "growth/Growth.java"]]);
            measure(kinds, &lang, &dir, &|f| {
                let mut c = Command::new("java");
                c.args(["-Xmx1500m", "-cp", "classes", "Main"]);
                with(c, f)
            });
        }
        "python" | "cython" => {
            // (The extension's builds are kept by the name of the module)
            let module = match parser {
                Parser::Plain => "growth",
                Parser::Repair => "growth_repair",
                Parser::Glr => "growth_glr",
            };
            let dir = std::env::temp_dir().join(format!("polypact-growth-{}-{}", std::process::id(), name));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("{}.polypact", module));
            let src = src.replacen("grammar Growth", &format!("grammar {}", polypact::backend::camel_case(module)), 1);
            std::fs::write(&path, &src).unwrap();
            let py = polypact::compile_python(&path.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
            std::fs::write(dir.join(&py.path), &py.contents).unwrap();
            std::fs::write(dir.join("main.py"), main("main.py")).unwrap();
            if tool == "cython" && !common::install_extension(&path, module, &dir) {
                return;
            }
            measure(kinds, &lang, &dir, &|f| {
                let mut c = Command::new("python3");
                c.arg("main.py").arg(f).arg(module);
                c
            });
            let _ = std::fs::remove_dir_all(&dir);
        }
        _ => unreachable!(),
    }
}

fn with(mut c: Command, file: &Path) -> Command {
    c.arg(file);
    c
}

macro_rules! growth {
    ($($test:ident $tool:literal)*) => { $(
        #[test]
        fn $test() {
            run($tool, Parser::Plain);
            run($tool, Parser::Repair);
            run($tool, Parser::Glr);
        }
    )* };
}

growth! {
    growth_c "c"
    growth_cpp "cpp"
    growth_rust "rust"
    growth_go "go"
    growth_ocaml "ocaml"
    growth_ts "ts"
    growth_java "java"
    growth_python "python"
    growth_cython "cython"
}
