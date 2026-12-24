//! Coverage-guided fuzzing of the generated C and C++ parsers, with AddressSanitizer and
//! UndefinedBehaviorSanitizer: the text and token entry points, recovery, repairs, GLR, checkpoints
//! (also resumed twice, and inspected on the way), copies, and one arena that is reset between inputs. The
//! harness (tests/fuzz/fuzz.c, fuzz.cpp) also checks that the ways to parse an input agree. The engine
//! (tests/fuzz/engine.c) needs only `-fsanitize-coverage=trace-pc`, so gcc will do.
//!
//! By default a fixed number of inputs per parser, always the same ones. For a longer run:
//!
//!     POLYPACT_FUZZ=600 POLYPACT_FUZZ_SEED=7 cargo test --release --test fuzz -- --nocapture
//!
//! which gives each parser 600 s of CPU time, and fuzzes `examples/c/c.polypact` too. `POLYPACT_FUZZ_SEED`
//! selects other inputs. What is found is printed, and kept in the file `finding` in the directory named: `./fuzz
//! finding` tries it again.

use polypact::generate::{Generator, Options};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

mod common;
use common::{build, cxx, have, Run as _, SANITIZE};

#[derive(Default)]
struct Target {
    spec: &'static str,
    /// What the configurations are, as settings (`name=value`): `selector` counts through them
    configs: &'static [&'static [&'static str]],
    /// In C and in C++: definitions, the statements that set `F` and `options` from `selector`, and the
    /// extra arguments of the parse functions, `start_...` and `tokenize`
    c: [&'static str; 5],
    cpp: [&'static str; 5],
    /// Inputs of the default run, in C and C++, and the length of the longest (10 times that in a longer
    /// run, but for GLR)
    runs: [usize; 2],
    max_len: usize,
}

const TARGETS: &[Target] = &[
    Target { spec: "examples/calc/calc.polypact", runs: [4000, 2000], max_len: 400, c: NONE, cpp: NONE, configs: &[] },
    Target { spec: "tests/python/recover.polypact", runs: [2000, 1000], max_len: 400, c: NONE, cpp: NONE, configs: &[] },
    Target { spec: "tests/cross/repair.polypact", runs: [1000, 400], max_len: 300, c: NONE, cpp: NONE, configs: &[] },
    Target { spec: "tests/cross/repair_fails.polypact", runs: [1500, 600], max_len: 300, c: NONE, cpp: NONE, configs: &[] },
    // Guarded terminals
    Target { spec: "tests/cross/guards.polypact", runs: [1500, 600], max_len: 400, c: NONE, cpp: NONE, configs: &[] },
    // Lexical contexts with repairs, kept skips
    Target { spec: "tests/cross/nesting.polypact", runs: [1500, 600], max_len: 400, c: NONE, cpp: NONE, configs: &[] },
    Target { spec: "tests/cross/kept.polypact", runs: [2000, 800], max_len: 400, c: ["", "(void)selector;", "", "", ", NULL"], cpp: NONE, configs: &[] },
    Target { spec: "tests/cross/glr.polypact", runs: [4000, 1500], max_len: 400, c: NONE, cpp: NONE, configs: &[] },
    Target { spec: "tests/cross/glr_recover.polypact", runs: [2000, 800], max_len: 300, c: NONE, cpp: NONE, configs: &[] },
    Target { spec: "tests/cross/glr_repair.polypact", runs: [1000, 400], max_len: 300, c: NONE, cpp: NONE, configs: &[] },
    Target { spec: "tests/cross/maps.polypact", runs: [5000, 2000], max_len: 400, c: NONE, cpp: NONE, configs: &[] },
    Target {
        spec: "tests/cross/strs.polypact",
        runs: [2000, 1000],
        max_len: 400,
        c: [
            r#"
/* The string without its quotes and backslashes; `q` is an error */
static const char *unquote(void *ctx, StrsArena *a, strs_str s, strs_str *out) {
    char *b = strs_arena_alloc(a, s.len + 1), *p = b;
    (void)ctx;
    for (size_t i = 0; i < s.len; i++) {
        if (s.ptr[i] == 'q') return "no q";
        if (s.ptr[i] != '"' && s.ptr[i] != '\\') *p++ = s.ptr[i];
    }
    *out = (strs_str){b, (size_t)(p - b)};
    return NULL;
}
static const StrsExterns X = {NULL, unquote};
"#,
            "(void)selector;",
            ", &X",
            ", &X",
            ", &X",
        ],
        cpp: [
            r#"
struct Ext : strs::Externs {
    strs::Result<std::string_view, std::string> unquote(strs::Arena& a, std::string_view s) const override {
        std::string b;
        for (char c : s) {
            if (c == 'q') return strs::err("no q");
            if (c != '"' && c != '\\') b += c;
        }
        return a.str(b);
    }
};
static const Ext X;
"#,
            "(void)selector;",
            ", X",
            ", X",
            ", X",
        ],
        configs: &[],
    },
    Target {
        spec: "tests/cross/dialects.polypact",
        configs: &[&["ext=false", "level=basic"], &["ext=true", "level=basic"], &["ext=false", "level=middle"], &["ext=true", "level=middle"], &["ext=false", "level=full"], &["ext=true", "level=full"]],
        runs: [4000, 2000],
        max_len: 400,
        c: ["", "DialectsFeatures F = {selector % 2, (DialectsLevel_)(selector / 2 % 3)}; options.features = F;", "", ", F", ""],
        cpp: ["", "m::Features F; F.set(\"ext\", selector % 2 ? \"true\" : \"false\"); F.set(\"level\", std::array{\"basic\", \"middle\", \"full\"}[selector / 2 % 3]); options.features = F;", "", ", F", ""],
    },
    Target { spec: "tests/cross/pact.polypact", runs: [1500, 600], max_len: 400, c: ["", "(void)selector;", "", "", ""], cpp: NONE, configs: &[] },
];

/// Only in a longer run, for its size
const LONG: &[Target] = &[Target {
    spec: "examples/c/c.polypact",
    configs: &[&["std=c89", "gnu=true"], &["std=c99", "gnu=true"], &["std=c11", "gnu=true"], &["std=c17", "gnu=true"], &["std=c23", "gnu=true"]],
    runs: [2000, 2000],
    max_len: 4000,
    c: ["", "CFeatures F = {(CStd)(selector % 5), true}; options.features = F;", "", ", F, NULL", ", F"],
    cpp: ["", "m::Features F; F.set(\"std\", std::array{\"c89\", \"c99\", \"c11\", \"c17\", \"c23\"}[selector % 5]); F.set(\"gnu\", \"true\"); options.features = F;", "", ", F", ", F"],
}];

const NONE: [&str; 5] = ["", "(void)selector;", "", "", ""];

/// Texts to insert, besides the words of the inputs: what lexers, conversions and strings may get wrong
const WORDS: &[&[u8]] = &[
    b"\0", b"\xff", b"\xc3", b"\xe2\x82", b"\xf0\x9f\x98", b"\xf4\x8f\xbf\xbf", b"\xf4\x90\x80\x80", b"\xc0\x80", b"\xed\xa0\x80", b"\xef\xbb\xbf",
    b"\xe2\x80\xa8", b"9223372036854775807", b"9223372036854775808", b"-9223372036854775808", b"99999999999999999999999", b"1e999", b"\"", b"\\", b"'",
    b"\r", b"\n", b"\t", b"/*", b"//", b"%s%n",
];

fn var(name: &str) -> Option<u64> {
    std::env::var(name).ok().map(|v| v.parse().unwrap_or_else(|_| panic!("{} takes a number, not `{}`", name, v)))
}

/// Records for the engine
fn records<'a>(items: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    items.into_iter().flat_map(|i| [&(i.len() as u32).to_le_bytes()[..], i].concat()).collect()
}

/// Inputs to start from: the cases of tests/cross and generated sentences, each after the byte that
/// selects the start rule and the configuration
fn seeds(t: &Target, src: &str, starts: &[String]) -> Vec<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stem = Path::new(t.spec).file_stem().unwrap().to_str().unwrap();
    let mut out = Vec::new();
    let mut add = |config: usize, start: &str, text: &str| {
        let k = starts.iter().position(|s| s == start).unwrap() + starts.len() * config;
        out.push([&[k as u8], text.as_bytes()].concat());
    };
    let inputs = std::fs::read_to_string(root.join("tests/cross").join(format!("{}.inputs", stem))).unwrap();
    for (i, line) in inputs.lines().filter(|l| !l.is_empty() && !l.starts_with("//")).enumerate() {
        let (start, text) = line.split_once('\t').unwrap_or((&starts[0], line));
        add(i % t.configs.len().max(1), start, &text.replace("\\n", "\n"));
    }
    let checked = polypact::check(t.spec, src);
    let (c, (_, v)) = (checked.checked.unwrap(), checked.grammar.unwrap());
    let none: &[&[&str]] = &[&[]];
    for (k, settings) in if t.configs.is_empty() { none } else { t.configs }.iter().enumerate() {
        let settings: Vec<String> = settings.iter().map(|s| s.to_string()).collect();
        let config = polypact::interp::config(&c, &settings).unwrap();
        for start in starts {
            let mut gen = Generator::new(&c, &v, config, start, Options::default()).unwrap();
            for s in gen.cover() {
                add(k, start, &s.text);
            }
        }
    }
    out
}

fn fuzz(t: &Target, cpp: bool) {
    if !have(if cpp { "cpp-sanitizers" } else { "c-sanitizers" }) {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(root.join(t.spec)).unwrap();
    let files = if cpp { polypact::compile_cpp(t.spec, &src) } else { polypact::compile_c(t.spec, &src) }.unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let (header, source) = (&files[0], &files[1]);
    let module = header.path.split('.').next().unwrap();
    let starts: Vec<String> = src.lines().filter_map(|l| l.strip_prefix("start ")).map(|s| s.trim().to_string()).collect();
    let camel = polypact::backend::camel_case;
    let [defs, config, parse, checkpoint, tokens] = if cpp { t.cpp } else { t.c };
    let names = if cpp {
        format!("namespace m = {module};\n")
    } else {
        format!("#define P(x) {module}_##x\n#define T(x) {}##x\n#define K(x) {}_##x\n", camel(module), module.to_ascii_uppercase())
    };
    let config = format!(
        "#include <array>\n#include \"{}\"\n{names}{defs}\n#define STARTS(F) {}\n#define PARSE_ARGS {parse}\n#define CHECKPOINT_ARGS {checkpoint}\n#define TOKEN_ARGS {tokens}\n\
         #define CONFIG {config}\n#define CHECKPOINTS {}\n#define REPAIRS {}\n#define CHECKED {}\n",
        header.path,
        starts.iter().map(|s| format!("F({}, {})", s, if cpp { camel(s) } else { common::c_value_type(&header.contents, &format!("bool {module}_parse_{s}(")) })).collect::<Vec<_>>().join(" "),
        !src.contains("#[glr]") as u8,
        src.contains("#[repair]") as u8,
        src.contains("#[check") as u8,
    );
    let config = if cpp { config } else { config.replacen("#include <array>\n", "", 1) };
    // The parser alone counts for the coverage; the engine is not checked, for its speed
    let compiler = cxx();
    let (compiler, std, harness, config_h) = if cpp { (compiler.as_str(), "-std=c++17", "fuzz.cpp", "config.hpp") } else { ("gcc", "-std=c11", "fuzz.c", "config.h") };
    let flags = [compiler, std, "-O1", "-g1", SANITIZE[0], SANITIZE[1]];
    let fixture = |name: &str| std::fs::read_to_string(root.join("tests/fuzz").join(name)).unwrap();
    let mut c = vec!["gcc", "-O2", "-Wall", "-Wextra", "-Werror", "-c", "engine.c"];
    c.push(SANITIZE[0].split(',').next().unwrap()); // for __sanitizer_set_death_callback
    let dir = build(
        &format!("fuzz-{}-{}", module, if cpp { "cpp" } else { "c" }),
        &[(&header.path, &header.contents), (&source.path, &source.contents), (config_h, &config), (harness, &fixture(harness)), ("engine.c", &fixture("engine.c")), ("engine.h", &fixture("engine.h"))],
        &[
            c,
            [&flags[..], &["-fsanitize-coverage=trace-pc", "-c", &source.path, "-o", "parser.o"]].concat(),
            [&flags[..], &["-Wall", "-Wextra", "-Werror", harness, "parser.o", "engine.o", "-lm", "-o", "fuzz"]].concat(),
        ],
    );
    let seeds = seeds(t, &src, &starts);
    let words: BTreeSet<&[u8]> = seeds.iter().flat_map(|s| s[1..].split(|b| b.is_ascii_whitespace())).filter(|w| !w.is_empty() && w.len() < 60).collect();
    let run = std::env::temp_dir().join(format!("polypact-fuzz-{}-{}-{}", std::process::id(), module, if cpp { "cpp" } else { "c" }));
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("seeds"), records(seeds.iter().map(|s| &s[..]))).unwrap();
    // (Half of the insertions are of words that the grammar knows)
    let unusual = WORDS.iter().copied().cycle().take(words.len().max(WORDS.len()));
    std::fs::write(run.join("words"), records(words.iter().copied().chain(unusual))).unwrap();
    let (runs, seconds) = (t.runs[cpp as usize].to_string(), var("POLYPACT_FUZZ").unwrap_or(0).to_string());
    let max_len = if seconds == "0" { t.max_len } else { 10 * t.max_len };
    let r = Command::new(dir.join("fuzz"))
        .args(["seeds", "words", &runs, &seconds, &var("POLYPACT_FUZZ_SEED").unwrap_or(1).to_string(), &max_len.to_string()])
        .env("ASAN_OPTIONS", "hard_rss_limit_mb=2000:quarantine_size_mb=16:detect_stack_use_after_return=0")
        .env("UBSAN_OPTIONS", "print_stacktrace=1")
        .current_dir(&run)
        .run();
    let (out, err) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    assert!(r.status.success(), "{}: {}/fuzz {}/finding\n{}{}", t.spec, dir.display(), run.display(), out, err);
    common::say(&format!("fuzz {} {}: {}", module, if cpp { "C++" } else { "C" }, out.trim()));
    let _ = std::fs::remove_dir_all(&run);
}

/// The longer run only if it was asked for
fn targets() -> impl Iterator<Item = &'static Target> {
    TARGETS.iter().chain(var("POLYPACT_FUZZ").map_or(&[][..], |_| LONG))
}

fn all(cpp: bool) {
    let failures: Vec<String> = std::thread::scope(|s| {
        let threads: Vec<_> = targets().map(|t| s.spawn(move || fuzz(t, cpp))).collect();
        threads.into_iter().filter_map(|t| t.join().err()).map(|e| e.downcast_ref::<String>().cloned().unwrap_or_default()).collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn fuzz_c() {
    all(false);
}

#[test]
fn fuzz_cpp() {
    all(true);
}
