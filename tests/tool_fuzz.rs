//! Fuzzing of polypact itself: the specs of the repository with tokens left out, repeated, swapped and taken from
//! other specs, lines moved, and characters changed. Whatever comes of that, checking and formatting end soon and
//! without a panic, the output of the formatter means the same as its input, and the backends take what the checks let pass.
//!
//!     POLYPACT_TOOL_FUZZ=600 POLYPACT_TOOL_FUZZ_SEED=7 cargo test --release --test tool_fuzz
//!
//! runs for 600 s. A failure names the file with the spec.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod common;
use common::{ast, Rng};

const TARGETS: &[&str] = &["python", "go", "rust", "c", "cpp", "ocaml", "ts", "java"];

/// Text for places where a token was, or for the characters of one
const PIECES: &[&str] = &[
    "0", "9223372036854775807", "9223372036854775808", "99999999999999999999999", "1e999", "\"", "'", "/", "\\", "/*", "*/", "//", "\0", "\u{feff}", "\t",
    "\r", "\n", "\n  ", "\n| ", "é", "\u{2028}", "\u{10ffff}", "$", "#", "#[", "]", "(", ")", "{", "}", "[", "?", "*", "+", "|", "->", "=", "..", "\\u{110000}",
    "\\x", "\"\\", "/(/", "/[z-a]/", "/[^]/", "/a{3,2}/", "/a{1000}{1000}/", "/(?i)a/", "/\\p{L}*/", "/()*/", "/(a|)*b{0}/", "/[\\x00-\\u{10ffff}]/", "error",
    "option(", "List<", "match", "let", "if", "\"\"", "_", "fail(\"\")", "$loc", "$text", "$error", "#[inline]", "#[glr]", "#[repair]", "extern", "import \"x\"",
];

fn var(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|s| s.parse().ok())
}

/// The tokens of a spec, each with the space before it
fn tokens(src: &str) -> Vec<String> {
    let toks = polypact::lexer::lex(src, &mut polypact::diag::Diagnostics::new());
    let mut out = Vec::new();
    let mut from = 0;
    for t in &toks {
        let to = t.span.hi as usize;
        out.push(src[from..to].to_string());
        from = to;
    }
    out.push(src[from..].to_string());
    out
}

fn mutate(corpus: &[Vec<String>], which: usize, rng: &mut Rng) -> String {
    let mut t = corpus[which].clone();
    for _ in 0..1 + rng.below(4) {
        let n = t.len();
        let i = rng.below(n);
        let some = |rng: &mut Rng| i..(i + 1 + rng.below(6)).min(n);
        match rng.below(12) {
            0 => drop(t.drain(some(rng))),
            1 => {
                let part = t[some(rng)].to_vec();
                t.splice(i..i, part);
            }
            // Many times (the parse tables grow with the cube of some repetitions)
            2 => {
                let part = t[some(rng)].concat();
                let times = [10, 100, 300][rng.below(3)].min(30_000 / part.len().max(1));
                t.insert(i, part.repeat(times));
            }
            3 => t.swap(i, rng.below(n)),
            // From another place, or another spec
            4 | 5 => {
                let from = if rng.chance(50) { &corpus[which] } else { &corpus[rng.below(corpus.len())] };
                let k = rng.below(from.len());
                let part = from[k..(k + 1 + rng.below(12)).min(from.len())].to_vec();
                t.splice(some(rng), part);
            }
            6 | 7 => t[i] = format!(" {}", PIECES[rng.below(PIECES.len())]),
            // In a token: strings and regular expressions have syntax of their own
            8 | 9 => {
                let mut c: Vec<char> = t[i].chars().collect();
                let k = rng.below(c.len() + 1);
                if rng.chance(50) && k < c.len() {
                    c.remove(k);
                } else {
                    c.splice(k..k, PIECES[rng.below(PIECES.len())].chars());
                }
                t[i] = c.into_iter().collect();
            }
            // The layout
            10 => t[i] = format!("\n{}{}", " ".repeat(rng.below(12)), t[i].trim_start()),
            _ => t[i] = format!(" {}", t[i].trim_start()),
        }
        if t.is_empty() {
            break;
        }
    }
    t.concat()
}

/// What is wrong with what polypact does with the spec
fn problem(src: &str, target: &str, width: usize) -> Result<(), String> {
    let caught = |what: &str, f: &mut dyn FnMut() -> Result<(), String>| catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(format!("panic: {what}")));
    let mut ok = false;
    caught("check", &mut || {
        let out = polypact::check("tests/cross/fuzz.polypact", src);
        ok = out.checked.is_some();
        for d in &out.diags.items {
            if d.span.lo > d.span.hi {
                return Err(format!("a diagnostic at {:?}: {}", d.span, d.message));
            }
            polypact::diag::render(&out.file, d);
        }
        Ok(())
    })?;
    if ok {
        caught(target, &mut || match polypact::compile_target(target, "tests/cross/fuzz.polypact", src) {
            Err(e) if !e.iter().all(|e| e.contains("not supported by the")) => Err(format!("{target}: {}", e.join("\n"))),
            _ => Ok(()),
        })?;
    }
    caught("fmt", &mut || {
        let Some(before) = ast(src) else { return Ok(()) };
        let out = polypact::fmt::format(src, width).map_err(|d| format!("not formatted: {:?}", d.items.first().map(|d| &d.message)))?;
        match ast(&out) {
            None => Err(format!("the output of fmt at width {width} does not parse")),
            Some(after) if after != before => Err(format!("fmt at width {width} changes the meaning")),
            _ if polypact::fmt::format(&out, width).ok().as_ref() != Some(&out) => Err(format!("fmt at width {width} is not idempotent")),
            _ => Ok(()),
        }
    })
}

#[test]
fn mutated_specs() {
    let mut corpus = Vec::new();
    for p in common::specs(&["tests/cross", "tests/ui", "tests/run", "tests/fmt", "tests/python", "examples/calc"]) {
        let src = std::fs::read_to_string(p).unwrap();
        if src.len() < 12_000 {
            corpus.push(tokens(&src));
        }
    }
    let seconds = var("POLYPACT_TOOL_FUZZ");
    let seed = var("POLYPACT_TOOL_FUZZ_SEED").unwrap_or(1);
    let begin = Instant::now();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    // What each thread is at, and since when
    let threads = 3;
    let current: Vec<Mutex<Option<(Instant, String)>>> = (0..threads).map(|_| Mutex::new(None)).collect();
    let failures = Mutex::new(Vec::new());
    let done = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for (k, now) in current.iter().enumerate() {
            let (corpus, failures, done) = (&corpus, &failures, &done);
            let work = move || {
                for n in 0u64.. {
                    if seconds.map_or(n >= 700, |s| begin.elapsed() > Duration::from_secs(s)) {
                        break;
                    }
                    let id = (seed * 1_000_000 + n) * 8 + k as u64;
                    let mut rng = Rng(id.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
                    let src = mutate(corpus, rng.below(corpus.len()), &mut rng);
                    let (target, width) = (TARGETS[rng.below(TARGETS.len())], 20 + rng.below(120));
                    // Also there if the process dies
                    let path = dir.join(format!("tool-fuzz-{k}.polypact"));
                    std::fs::write(&path, &src).unwrap();
                    *now.lock().unwrap() = Some((Instant::now(), format!("{}, {target}, width {width}", path.display())));
                    if let Err(e) = problem(&src, target, width) {
                        let path = dir.join(format!("tool-fuzz-{id}.polypact"));
                        std::fs::write(&path, &src).unwrap();
                        failures.lock().unwrap().push(format!("{}: {e}", path.display()));
                    }
                    *now.lock().unwrap() = None;
                    done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                *now.lock().unwrap() = Some((Instant::now() + Duration::from_secs(1 << 30), String::new()));
            };
            std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(s, work).unwrap();
        }
        // An endless loop cannot be stopped but with the process
        loop {
            std::thread::sleep(Duration::from_millis(200));
            let states: Vec<_> = current.iter().map(|c| c.lock().unwrap().clone()).collect();
            if let Some((_, what)) = states.iter().flatten().find(|c| c.0.elapsed() > Duration::from_secs(60)) {
                eprintln!("this takes more than 60 s: {what}");
                std::process::exit(1);
            }
            if states.iter().all(|c| c.as_ref().is_some_and(|c| c.1.is_empty())) {
                break;
            }
        }
    });
    let failures = failures.into_inner().unwrap();
    common::say(&format!("tool_fuzz: {} specs, {:.1} s", done.into_inner(), begin.elapsed().as_secs_f64()));
    assert!(failures.is_empty(), "{} failure(s):\n{}", failures.len(), failures.join("\n"));
}
