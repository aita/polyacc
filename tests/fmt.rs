//! `polyacc fmt`: on every spec of the repository, formatting keeps the comments and the meaning,
//! and is idempotent.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.polyacc` file of the repository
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
            } else if name.ends_with(".polyacc") {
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

/// Debug output without the spans
fn strip_spans(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("Span { lo: ") {
        out.push_str(&rest[..i]);
        let j = rest[i..].find('}').unwrap();
        out.push('_');
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out
}

fn ast(src: &str) -> Option<String> {
    let mut diags = polyacc::diag::Diagnostics::new();
    let toks = polyacc::lexer::lex(src, &mut diags);
    let spec = polyacc::parser::parse(toks, &mut diags)?;
    if diags.has_errors() {
        return None;
    }
    Some(strip_spans(&format!("{:?}", spec)))
}

/// The diagnostics' messages (without locations) and `polyacc dump` of the spec
fn elaborated(src: &str, tag: &str) -> String {
    let out = polyacc::check("spec.polyacc", src);
    let mut s = String::new();
    for d in &out.diags.items {
        s.push_str(&format!("{:?}: {} {:?}\n", d.severity, d.message, d.notes));
    }
    if out.checked.is_some() {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fmt-{}-{}.polyacc", std::process::id(), tag));
        std::fs::write(&path, src).unwrap();
        let dump = std::process::Command::new(env!("CARGO_BIN_EXE_polyacc")).arg("dump").arg(&path).output().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(dump.status.success());
        s.push_str(&String::from_utf8_lossy(&dump.stdout));
    }
    s
}

/// The comments' texts, sorted, each line without trailing spaces
fn comments(src: &str) -> Vec<String> {
    let mut diags = polyacc::diag::Diagnostics::new();
    let toks = polyacc::lexer::lex(src, &mut diags);
    let mut cs: Vec<String> = polyacc::fmt::comments::collect(src, &toks).into_iter().map(|c| c.text).collect();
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
        let lo = s.floor_char_boundary(i.saturating_sub(300));
        let hi = s.ceil_char_boundary((i + 300).min(s.len()));
        s[lo..hi].to_string()
    };
    panic!("{}:\n--- before:\n{}\n--- after:\n{}", what, ctx(a), ctx(b));
}

#[test]
fn formatting_keeps_comments_and_meaning_and_is_idempotent() {
    let mut checked = 0;
    for p in specs() {
        let name = p.display().to_string();
        let src = std::fs::read_to_string(&p).unwrap();
        let Ok(once) = polyacc::fmt::format(&src, polyacc::fmt::DEFAULT_WIDTH) else {
            // A spec with syntax errors (a UI test) is not formatted
            assert!(is_ui(&p), "{}: syntax errors", name);
            continue;
        };
        checked += 1;
        assert_eq!(comments(&src), comments(&once), "{}: the comments changed", name);
        same(&ast(&src).unwrap(), &ast(&once).unwrap(), format!("{}: the AST changed", name));
        same(&elaborated(&src, "a"), &elaborated(&once, "b"), format!("{}: the elaborated spec changed", name));
        let twice = polyacc::fmt::format(&once, polyacc::fmt::DEFAULT_WIDTH).unwrap();
        same(&once, &twice, format!("{}: formatting twice changes the output", name));
        for (i, l) in once.lines().enumerate() {
            assert!(!l.ends_with(' ') && !l.ends_with('\t'), "{}:{}: trailing whitespace", name, i + 1);
        }
        assert!(!once.contains("\n\n\n"), "{}: two blank lines in a row", name);
        // Narrow widths too: still the same meaning, and idempotent
        for w in [40, 60] {
            let narrow = polyacc::fmt::format(&src, w).unwrap();
            assert_eq!(comments(&src), comments(&narrow), "{} (width {}): the comments changed", name, w);
            same(&ast(&src).unwrap(), &ast(&narrow).unwrap(), format!("{} (width {}): the AST changed", name, w));
            same(&narrow, &polyacc::fmt::format(&narrow, w).unwrap(), format!("{} (width {}): not idempotent", name, w));
        }
    }
    assert!(checked > 20);
}
