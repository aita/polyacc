//! `polypact fmt`: on every spec of the repository, formatting keeps the comments and the meaning,
//! and is idempotent.

use polypact::lexer::Tok;
use std::path::{Path, PathBuf};

mod common;
use common::{ast, Rng};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.polypact` file of the repository
fn specs() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() {
                if name != "target" && !name.starts_with('.') && name != "node_modules" {
                    walk(&p, out);
                }
            } else if name.ends_with(".polypact") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root(), &mut out);
    out.sort();
    assert!(out.len() > 20, "found only {} specs", out.len());
    out
}

/// UI test specs keep their layout: their expected diagnostics give lines and columns
fn is_ui(p: &Path) -> bool {
    p.strip_prefix(root()).unwrap().starts_with("tests/ui")
}

/// The diagnostics' messages (without locations) and `polypact dump` of the spec
fn elaborated(path: &Path, src: &str, tag: &str) -> String {
    let out = polypact::check(&path.display().to_string(), src);
    let mut s = String::new();
    for d in &out.diags.items {
        s.push_str(&format!("{:?}: {} {:?}\n", d.severity, d.message, d.notes));
    }
    // The copy could not find what the spec imports
    if out.checked.is_some() && !src.contains("\nimport \"") {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fmt-{}-{}.polypact", std::process::id(), tag));
        std::fs::write(&path, src).unwrap();
        let dump = std::process::Command::new(env!("CARGO_BIN_EXE_polypact")).arg("dump").arg(&path).output().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(dump.status.success());
        s.push_str(&String::from_utf8_lossy(&dump.stdout));
    }
    s
}

/// The comments' texts, sorted, each line without trailing spaces
fn comments(src: &str) -> Vec<String> {
    let mut diags = polypact::diag::Diagnostics::new();
    let toks = polypact::lexer::lex(src, &mut diags);
    let mut cs: Vec<String> = polypact::fmt::comments::collect(src, &toks).into_iter().map(|c| c.text).collect();
    cs.sort();
    cs
}

/// Like `assert_eq!`, showing only where the two texts start to differ
fn same(a: &str, b: &str, what: String) {
    if a == b {
        return;
    }
    let i = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let ctx = |s: &str| {
        let lo = (0..=i.saturating_sub(300)).rfind(|k| s.is_char_boundary(*k)).unwrap();
        let hi = ((i + 300).min(s.len())..=s.len()).find(|k| s.is_char_boundary(*k)).unwrap();
        s[lo..hi].to_string()
    };
    panic!("{}:\n--- before:\n{}\n--- after:\n{}", what, ctx(a), ctx(b));
}

/// `l` without the arguments of generic types (`Map<...>`: a `<` right after a name; the
/// operators are printed with spaces around them)
fn strip_type_args(l: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    let mut prev = ' ';
    for c in l.chars() {
        if c == '<' && (depth > 0 || prev.is_alphanumeric()) {
            depth += 1;
        } else if c == '>' && depth > 0 {
            depth -= 1;
        } else if depth == 0 {
            out.push(c);
        }
        prev = c;
    }
    out
}

/// The lines longer than `width` that could be shorter. Allowed: comments, lines with a string
/// or a regex, lines of one item that cannot break (a symbol with its guard, a field and its type), and types
/// (which do not break).
fn overlong(out: &str, width: usize) -> Vec<String> {
    let mut v = Vec::new();
    let mut depth = 0i32;
    for l in out.lines() {
        let in_comment = depth > 0;
        depth += l.matches("/*").count() as i32 - l.matches("*/").count() as i32;
        if l.chars().count() <= width || in_comment || l.contains("//") || l.contains("/*") || l.contains('"') {
            continue;
        }
        let t = l.trim().trim_start_matches("| ").trim_end_matches(" ->").trim_end_matches(',');
        // Types do not break: the result type of a broken `fn` or `extern` head, and the
        // arguments of a generic type
        let without_type_args = strip_type_args(l);
        if t.starts_with(") -> ") || without_type_args.chars().count() <= width {
            continue;
        }
        // Nor does the head of a diagnostic (`diagnostic(PC0101) Name(`), and code nested deeper
        // than half the width (examples/c/c.polypact's checks at width 40) cannot move left
        let indent = l.chars().count() - l.trim_start().chars().count();
        if t.starts_with("diagnostic(") || indent > width / 2 {
            continue;
        }
        let t = match t.split_once(": ") {
            Some((f, ty)) if f.chars().all(|c| c.is_alphanumeric() || c == '_') => ty,
            _ => t,
        };
        // Nor does a guarded terminal, `n=IDENT if is_typedef(n)`
        if t.split_once(" if ").is_some_and(|(sym, _)| sym.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '=')) {
            continue;
        }
        // Nor does the one symbol of a line before its arrow, `xs=pair(A, B) ->`
        if l.ends_with(" ->") && t.ends_with(')') && !t.split('(').next().unwrap().contains(' ') {
            continue;
        }
        // Nor does an attribute
        if t.starts_with("#[") && t.ends_with(']') {
            continue;
        }
        // A regex: after `=` or `skip`, or on a line of its own
        let regex = t.starts_with('/') || t.contains("= /") || t.contains("skip /");
        if t.contains(' ') && !regex {
            v.push(l.to_string());
        }
    }
    v
}

/// Nested specs take more than a thread's 2 MB to parse in a build without optimizations
fn on_big_stack(work: fn()) {
    let t = std::thread::Builder::new().stack_size(64 << 20).spawn(work).unwrap();
    t.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
}

#[test]
fn formatting_keeps_comments_and_meaning_and_is_idempotent() {
    on_big_stack(every_spec);
}

fn every_spec() {
    let mut checked = 0;
    for p in specs() {
        let name = p.display().to_string();
        let src = std::fs::read_to_string(&p).unwrap();
        let Ok(once) = polypact::fmt::format(&src, polypact::fmt::DEFAULT_WIDTH) else {
            // A spec with syntax errors (a UI test) is not formatted
            assert!(is_ui(&p), "{}: syntax errors", name);
            continue;
        };
        checked += 1;
        let (src_ast, src_elab) = (ast(&src).unwrap(), elaborated(&p, &src, "a"));
        // At every width: the same comments and meaning, idempotent, clean lines
        for w in [polypact::fmt::DEFAULT_WIDTH, 60, 40] {
            let out = if w == polypact::fmt::DEFAULT_WIDTH { once.clone() } else { polypact::fmt::format(&src, w).unwrap() };
            let name = format!("{} (width {})", name, w);
            assert_eq!(comments(&src), comments(&out), "{}: the comments changed", name);
            same(&src_ast, &ast(&out).unwrap(), format!("{}: the AST changed", name));
            same(&src_elab, &elaborated(&p, &out, "b"), format!("{}: the elaborated spec changed", name));
            same(&out, &polypact::fmt::format(&out, w).unwrap(), format!("{}: formatting twice changes the output", name));
            for (i, l) in out.lines().enumerate() {
                assert!(!l.ends_with(' ') && !l.ends_with('\t'), "{}:{}: trailing whitespace", name, i + 1);
            }
            assert!(!out.contains("\n\n\n"), "{}: two blank lines in a row", name);
            let long = overlong(&out, w);
            assert!(long.is_empty(), "{}: lines longer than the width:\n{}", name, long.join("\n"));
        }
    }
    assert!(checked > 20);
}

// ---------- Fuzzing ----------

/// `src` with comments inserted between tokens (with probability `comment` %) and the
/// whitespace between tokens changed (with probability `space` %; to a single space if `flat`).
/// The layout has a meaning, so each declaration is changed on its own, and one that does not
/// parse then is tried with less, down to its original text. Gaps that hold comments are kept.
/// Also the number of changed declarations, and of all.
fn mutate(src: &str, rng: &mut Rng, comment: usize, space: usize, flat: bool) -> (String, usize, usize) {
    let mut diags = polypact::diag::Diagnostics::new();
    let starts: Vec<(usize, bool)> = polypact::lexer::lex(src, &mut diags)
        .iter()
        .map(|t| (t.span.lo as usize, matches!(t.tok, Tok::Hash)))
        .filter(|(lo, _)| (*lo == 0 || src.as_bytes()[lo - 1] == b'\n') && !src[*lo..].starts_with(['}', ')', ']']))
        .collect();
    let (mut out, mut changed, mut all) = (String::new(), 0, 0);
    let mut lo = 0;
    for (k, (start, hash)) in starts.iter().enumerate() {
        // The end of the declaration that starts here; attributes are part of what they precede
        let attributes = *hash && src[*start..].lines().next().unwrap().trim_end().ends_with(']');
        let hi = starts.get(k + 1).map_or(src.len(), |s| s.0);
        if attributes && hi < src.len() {
            continue;
        }
        let decl = &src[lo..hi];
        lo = hi;
        all += 1;
        let tried = [(comment, space), (comment / 4, space / 4), (comment / 10, space / 10)].into_iter().map(|(c, s)| mutate_decl(decl, rng, c, s, flat)).find(|m| ast(m).is_some());
        changed += tried.is_some() as usize;
        out.push_str(tried.as_deref().unwrap_or(decl));
    }
    (out, changed, all)
}

fn mutate_decl(src: &str, rng: &mut Rng, comment: usize, space: usize, flat: bool) -> String {
    let mut diags = polypact::diag::Diagnostics::new();
    let toks = polypact::lexer::lex(src, &mut diags);
    let mut out = String::new();
    let mut lo = 0;
    let mut n = 0;
    for t in &toks {
        let hi = t.span.lo as usize;
        let gap = &src[lo..hi];
        // A suffix stays with its symbol
        if gap.is_empty() && matches!(t.tok, Tok::Question | Tok::Star | Tok::Plus) {
            out.push_str(&src[hi..t.span.hi as usize]);
            lo = t.span.hi as usize;
            continue;
        }
        // The next token stays in its column if it starts a line, and is far to the right on a
        // line that is new
        let last = gap.rsplit_once('\n').map(|(_, l)| l);
        let far = " ".repeat(20 + rng.below(40));
        let indent = if last.is_some() || lo == 0 { last.unwrap_or("") } else { &far };
        let has_comment = gap.contains("//") || gap.contains("/*");
        if !has_comment && !gap.is_empty() && rng.chance(space) {
            match (flat, last) {
                (true, _) => out.push(' '),
                (false, Some(l)) => out.push_str(&format!("{}{}", ["\n", "\n\n", " \n  \n\n"][rng.below(3)], l)),
                (false, None) => out.push_str(&[" ".to_string(), "   ".to_string(), format!("\n{}", far)][rng.below(3)]),
            }
        } else {
            out.push_str(gap);
        }
        if rng.chance(comment) {
            n += 1;
            let c = match rng.below(7) {
                0 => format!(" // c{}\n{}", n, indent),
                1 => format!("\n// c{} line\n{}", n, indent),
                2 => format!(" /* b{} */ ", n),
                3 => format!("/* b{} */", n),
                4 => format!("\n/* m{}\n   second line */\n{}", n, indent),
                5 => format!(" // ü日本語 c{} \"str\" /* x */\n{}", n, indent),
                _ => format!("\n\n// c{} after a blank line\n\n{}", n, indent),
            };
            out.push_str(&c);
        }
        out.push_str(&src[hi..t.span.hi as usize]);
        lo = t.span.hi as usize;
    }
    out.push_str(&src[lo..]);
    out
}

/// The diagnostics' messages of the checked spec, without locations
fn messages(src: &str) -> Vec<String> {
    // Where the imports of tests/cross are found
    let out = polypact::check(&root().join("tests/cross/spec.polypact").display().to_string(), src);
    let mut v: Vec<String> = out.diags.items.iter().map(|d| format!("{:?}: {} {:?}", d.severity, d.message, d.notes)).collect();
    v.sort();
    v
}

/// The invariants of formatting `src` at `width`; an error message if one does not hold
fn check_invariants(src: &str, width: usize) -> Result<(), String> {
    let Some(src_ast) = ast(src) else { return Ok(()) };
    let out = std::panic::catch_unwind(|| polypact::fmt::format(src, width)).map_err(|_| "panic".to_string())?;
    let out = out.map_err(|d| format!("not formatted: {:?}", d.items.first().map(|d| &d.message)))?;
    let Some(out_ast) = ast(&out) else { return Err(format!("the output does not parse:\n{}", out)) };
    if out_ast != src_ast {
        return Err(format!("the AST changed:\n{}", out));
    }
    if comments(src) != comments(&out) {
        return Err(format!("the comments changed:\n{}", out));
    }
    if messages(src) != messages(&out) {
        return Err(format!("the diagnostics changed: {:?} -> {:?}\n{}", messages(src), messages(&out), out));
    }
    let twice = std::panic::catch_unwind(|| polypact::fmt::format(&out, width)).map_err(|_| "panic on the output".to_string())?;
    if twice.as_deref().ok() != Some(out.as_str()) {
        let twice = twice.unwrap_or_default();
        let i = out.lines().zip(twice.lines()).take_while(|(a, b)| a == b).count();
        return Err(format!(
            "not idempotent, at line {}:\n{}\n--- formatted again:\n{}",
            i + 1,
            out.lines().skip(i.saturating_sub(3)).take(8).collect::<Vec<_>>().join("\n"),
            twice.lines().skip(i.saturating_sub(3)).take(8).collect::<Vec<_>>().join("\n")
        ));
    }
    let tabs = |s: &str| comments(s).iter().map(|c| c.matches('\t').count()).sum::<usize>();
    if out.matches('\t').count() > tabs(src) {
        return Err(format!("tabs introduced:\n{}", out));
    }
    for (i, l) in out.lines().enumerate() {
        if l.ends_with(' ') || l.ends_with('\t') {
            return Err(format!("trailing whitespace on line {}:\n{}", i + 1, out));
        }
    }
    // Below 50 columns, attributes and rule heads alone may not fit
    let long = if width >= 50 { overlong(&out, width) } else { Vec::new() };
    if !long.is_empty() {
        return Err(format!("lines longer than the width:\n{}", long.join("\n")));
    }
    if !out.ends_with('\n') || out.contains("\n\n\n") || out.starts_with('\n') {
        return Err(format!("blank lines at the start or end, or two in a row:\n{}", out));
    }
    Ok(())
}

/// What the layout ends in the source needs another line or parentheses in the output
#[test]
fn ends_of_blocks_and_groups() {
    let group = "grammar T\ntoken A(string) = /a/\ntoken \"*\" \"::\"\nstart e\nrule e = | xs=(A | \"*\" -> \"all\" | \"::\" x=A -> \"::\" ++ x)+ -> xs\n";
    let nested = "grammar T\ntoken A B C\nstart e\nrule e = | A (A B -> 1 | B (C B -> 1 | A B C -> 2 | C B A -> 3) C -> 2 | A B C C -> 3) C B A -> 5\n";
    let ends = |e: &str| format!("grammar T\ntype R = {{ x: int }}\nfn f(o: bool, r: R) -> int =\n{}\n", e);
    let specs = [
        group.to_string(),
        nested.to_string(),
        ends("  if o then 3 else\n          1\n      + 2"),
        ends("  1 * match o with\n    | true -> 1\n    | _ ->\n          1\n   + 2 * 3"),
        ends("  1 + if o then 3 else\n          -if o then 2 else\n                1\n             + 2\n      + 3"),
        ends("  max(match o with\n    | true -> 1\n    | _ -> 1, // c\n    3)"),
        ends("  max(\n    1\n    , 2\n    )"),
        ends("  if o then r else\n          r\n      .x"),
    ];
    for spec in specs {
        assert!(ast(&spec).is_some(), "{}", spec);
        for width in 20..100 {
            check_invariants(&spec, width).unwrap_or_else(|e| panic!("width {}: {}", width, e));
        }
    }
}

/// Mutated specs: comments between the tokens, other whitespace (or everything on one line),
/// widths from 20 to 200.
/// `POLYPACT_FMT_FUZZ=<n>` runs n rounds (default 1) with seeds from `POLYPACT_FMT_FUZZ_SEED`.
#[test]
fn fuzz_formatting_mutated_specs() {
    on_big_stack(fuzz);
}

fn fuzz() {
    let rounds: u64 = std::env::var("POLYPACT_FMT_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let seed0: u64 = std::env::var("POLYPACT_FMT_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut corpus: Vec<(String, String)> = Vec::new();
    for p in specs() {
        let src = std::fs::read_to_string(&p).unwrap();
        // The big grammars only in longer runs: they take seconds each
        if ast(&src).is_some() && (src.len() < 20_000 || rounds > 1) {
            corpus.push((p.strip_prefix(root()).unwrap().display().to_string(), src));
        }
    }
    let mut failures = Vec::new();
    let mut total = (0, 0);
    for round in 0..rounds {
        for (k, (name, src)) in corpus.iter().enumerate() {
            let seed = (seed0 + round) * 1_000_003 + k as u64 + 1;
            let mut rng = Rng(seed);
            let (comment, space, flat) = [(0, 0, false), (5, 20, false), (30, 50, false), (100, 100, false), (15, 0, false), (3, 100, true)][rng.below(6)];
            let (m, changed, all) = mutate(src, &mut rng, comment, space, flat);
            (total.0, total.1) = (total.0 + changed, total.1 + all);
            let width = 20 + rng.below(181);
            if let Err(e) = check_invariants(&m, width) {
                let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fmt-fuzz-{}.polypact", seed));
                std::fs::write(&path, &m).unwrap();
                let e: String = e.chars().take(3000).collect();
                failures.push(format!("{} (seed {}, width {}, input {}): {}", name, seed, width, path.display(), e));
            }
        }
    }
    assert!(failures.is_empty(), "{} failure(s):\n\n{}", failures.len(), failures.join("\n\n"));
    assert!(total.0 * 4 > total.1 * 3, "only {} of {} declarations were changed", total.0, total.1);
}

/// `polypact fmt` on files and standard input: exit codes, `--check`, files left untouched
#[test]
fn cli() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fmt-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, src: &str| {
        let p = dir.join(name);
        std::fs::write(&p, src).unwrap();
        p
    };
    let ok = file("ok.polypact", "grammar G\nstart s\n");
    let changed = file("changed.polypact", "grammar  G\nstart s");
    let bad = file("bad.polypact", "grammar G\nrule = \n");
    let missing = dir.join("missing.polypact");
    let run = |args: &[&str], stdin: &str| {
        use std::io::Write;
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_polypact"))
            .arg("fmt")
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // The process may exit before reading (bad options)
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).ok();
        let out = child.wait_with_output().unwrap();
        (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
    };
    let s = |p: &Path| p.to_str().unwrap().to_string();
    // --check: 0 if formatted, else 1 and the files that would change; nothing written
    assert_eq!(run(&["--check", &s(&ok)], "").0, 0);
    let (code, out, _) = run(&["--check", &s(&ok), &s(&changed)], "");
    assert_eq!((code, out), (1, format!("{}\n", s(&changed))));
    assert_eq!(std::fs::read_to_string(&changed).unwrap(), "grammar  G\nstart s");
    // Syntax errors and unreadable files: 2, the others are still formatted, the bad one is
    // left as it is
    let (code, _, err) = run(&[&s(&changed), &s(&bad), &s(&missing)], "");
    assert_eq!(code, 2);
    assert!(err.contains("not formatted: 1 error(s)") && err.contains("cannot read"), "{}", err);
    assert_eq!(std::fs::read_to_string(&changed).unwrap(), "grammar G\nstart s\n");
    assert_eq!(std::fs::read_to_string(&bad).unwrap(), "grammar G\nrule = \n");
    // Standard input to standard output
    assert_eq!(run(&["-"], "grammar  G"), (0, "grammar G\n".to_string(), String::new()));
    assert_eq!(run(&["--check", "-"], "grammar  G").0, 1);
    assert_eq!(run(&["-"], "grammar").0, 2);
    // Widths
    assert_eq!(run(&["--width", "30", "-"], "grammar G").0, 0);
    for w in ["0", "-1", "x", "99999999999999999999999"] {
        assert_eq!(run(&["--width", w, "-"], "grammar G").0, 2, "--width {}", w);
    }
    assert_eq!(run(&["-"], "grammar G\r\nstart s").1, "grammar G\nstart s\n");
    std::fs::remove_dir_all(&dir).ok();
}

/// The specs of the repository are formatted (except the UI tests')
#[test]
fn repository_is_formatted() {
    let specs: Vec<PathBuf> = specs().into_iter().filter(|p| !is_ui(p)).collect();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_polypact")).args(["fmt", "--check"]).args(&specs).output().unwrap();
    let files = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "run `polypact fmt` on:\n{}{}", files, String::from_utf8_lossy(&out.stderr));
}
