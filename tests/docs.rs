//! The documentation for users tells the truth: every spec, program and command in README.md,
//! docs/tutorial* and docs/reference is taken out of the page and run, in the order of the page.
//!
//! What a fenced block is follows from the words after its opening fence:
//!
//! - `pact file=calc.polypact`: a spec, written to a file of the page's directory. `polypact check`
//!   must accept it without a warning (with `warns`: with warnings; with `error`: not at all), and
//!   it must be formatted as `polypact fmt` does it (with `messy`: only without errors).
//!   With `part`, it is a file for `import`, which is only formatted.
//! - `pact edit=calc.polypact`: declarations that replace those of the same name in that file, or
//!   are added at its end (with `before=rule`, before the first declaration that starts so). The
//!   result is checked in the same way.
//! - `pact`: a part of a spec. The comment `<!-- context ... -->` before it has the rest, with a line
//!   `@@` for the place of the part (the end, if there is none). It must have no errors.
//! - `go file=main.go` (or any other language): a file.
//! - `console`: a session in `sh`. The lines after `$ ` are commands (`> ` continues one), the others what
//!   they print; a line `...` stands for any lines. With `exit=1` the last command fails so.
//!   `BLESS=1` writes what they print into the page. The block is skipped if a program it calls is missing (see tests/common).
//! - `sh install`: how to install polypact, which a test cannot do.
//! - `text`: anything else, such as a grammar.
//!
//! Comments can also set the page's directory up: `<!-- copy docs/tutorial/step1.polypact calc.polypact -->`
//! copies a file of the repository into it, and `<!-- state calc.polypact = docs/tutorial/step1.polypact -->` says that a
//! file there must be equal to one of the repository (`BLESS=1` writes the latter).

mod common;

use common::{have, java_stderr, Run};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The pages, each with a test of its own (so that they run side by side)
macro_rules! pages {
    ($($test:ident $path:literal,)*) => {
        const PAGES: &[&str] = &[$($path),*];
        $(#[test] fn $test() { page($path) })*
    };
}

pages! {
    readme "README.md",
    tutorial "docs/tutorial.md",
    tutorial_c "docs/tutorial/c.md",
    tutorial_cpp "docs/tutorial/cpp.md",
    tutorial_go "docs/tutorial/go.md",
    tutorial_java "docs/tutorial/java.md",
    tutorial_ocaml "docs/tutorial/ocaml.md",
    tutorial_rust "docs/tutorial/rust.md",
    tutorial_typescript "docs/tutorial/typescript.md",
    reference "docs/reference/README.md",
    reference_spec "docs/reference/spec.md",
    reference_rules "docs/reference/rules.md",
    reference_pact "docs/reference/expressions.md",
    reference_effects "docs/reference/effects.md",
    reference_cli "docs/reference/cli.md",
    reference_api "docs/reference/api.md",
    reference_c "docs/reference/c.md",
    reference_cpp "docs/reference/cpp.md",
    reference_go "docs/reference/go.md",
    reference_java "docs/reference/java.md",
    reference_ocaml "docs/reference/ocaml.md",
    reference_python "docs/reference/python.md",
    reference_rust "docs/reference/rust.md",
    reference_typescript "docs/reference/typescript.md",
}

/// Documents for those who work on polypact itself, which are not tested
const INTERNAL: &[&str] = &["docs/DESIGN.md", "docs/IR.md"];

// ---------------- Reading a page ----------------

#[derive(Debug)]
enum Part {
    Block { line: usize, lang: String, opts: Vec<(String, String)>, text: String },
    Comment { line: usize, text: String },
}

/// The fenced blocks and the comments of a page
fn parts(name: &str, src: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut lines = src.lines().enumerate();
    while let Some((i, l)) = lines.next() {
        let line = i + 1;
        if let Some(info) = l.trim_start().strip_prefix("```") {
            assert!(l.starts_with("```"), "{}:{}: an indented block", name, line);
            let mut text = String::new();
            loop {
                let Some((_, l)) = lines.next() else { panic!("{}:{}: the block does not end", name, line) };
                if l == "```" {
                    break;
                }
                text += l;
                text.push('\n');
            }
            let mut words = info.split_whitespace();
            let lang = words.next().unwrap_or_else(|| panic!("{}:{}: a block needs a language (see tests/docs.rs)", name, line)).to_string();
            let opts = words.map(|w| w.split_once('=').unwrap_or((w, ""))).map(|(k, v)| (k.to_string(), v.to_string())).collect();
            out.push(Part::Block { line, lang, opts, text });
        } else if let Some(first) = l.strip_prefix("<!--") {
            let mut text = first.to_string();
            while !text.trim_end().ends_with("-->") {
                let Some((_, l)) = lines.next() else { panic!("{}:{}: the comment does not end", name, line) };
                text.push('\n');
                text += l;
            }
            out.push(Part::Comment { line, text: text.trim_end().trim_end_matches("-->").to_string() });
        }
    }
    out
}

// ---------------- Specs ----------------

/// The declarations of a spec, as pieces of text: they are separated by blank lines, or start
/// with a keyword at the beginning of a line
fn declarations(src: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut fresh = true;
    for l in src.lines() {
        if l.is_empty() {
            fresh = true;
        } else if fresh {
            out.push(format!("{}\n", l));
            fresh = false;
        } else {
            let last = out.last_mut().unwrap();
            last.push_str(l);
            last.push('\n');
        }
    }
    out
}

/// What a declaration is called: its first two words that are not in an attribute or a comment (for
/// a test, all of its first line)
fn key(decl: &str) -> String {
    let l = decl.lines().find(|l| !l.starts_with('#') && !l.starts_with("//")).unwrap_or("");
    if l.starts_with("test ") {
        return l.to_string();
    }
    let words: Vec<&str> = l.split([' ', '(']).filter(|w| !w.is_empty()).take(2).collect();
    words.join(" ")
}

fn edit(spec: &str, change: &str, before: Option<&str>) -> String {
    let mut all = declarations(spec);
    for d in declarations(change) {
        match all.iter().position(|x| key(x) == key(&d)) {
            Some(i) => all[i] = d,
            None => {
                let at = before.map(|b| all.iter().position(|x| key(x).starts_with(b)).unwrap_or_else(|| panic!("no declaration starts with `{}`", b)));
                all.insert(at.unwrap_or(all.len()), d);
            }
        }
    }
    all.join("\n")
}

/// The diagnostics of a spec: errors and warnings
fn check(name: &str, src: &str) -> (Vec<String>, Vec<String>) {
    let out = polypact::check(name, src);
    let (errors, warnings): (Vec<_>, Vec<_>) = out.diags.items.iter().partition(|d| d.severity == polypact::diag::Severity::Error);
    let show = |ds: Vec<&polypact::diag::Diagnostic>| ds.iter().map(|d| polypact::diag::render(&out.file, d)).collect::<Vec<_>>();
    (show(errors), show(warnings))
}

fn check_file(at: &str, path: &Path, src: &str, opts: &dyn Fn(&str) -> Option<String>) {
    let formatted = polypact::fmt::format(src, polypact::fmt::DEFAULT_WIDTH);
    let formatted = || formatted.unwrap_or_else(|_| panic!("{}: cannot be formatted", at));
    if opts("part").is_some() {
        let formatted = formatted();
        assert!(formatted == src, "{}: `polypact fmt` writes it so:\n{}", at, formatted);
        return;
    }
    // (its imports are read relative to the path)
    let (errors, warnings) = check(&path.to_string_lossy(), src);
    if opts("error").is_some() {
        assert!(!errors.is_empty(), "{}: the spec has no errors", at);
        return;
    }
    assert!(errors.is_empty(), "{}: {}\nin\n{}", at, errors.join("\n"), src);
    if opts("messy").is_some() {
        return;
    }
    assert_eq!(!warnings.is_empty(), opts("warns").is_some(), "{}: warnings: {}", at, warnings.join("\n"));
    let formatted = formatted();
    assert!(formatted == src, "{}: `polypact fmt` writes it so:\n{}", at, formatted);
}

// ---------------- Sessions ----------------

/// The commands of a session, each with what it prints
fn commands(at: &str, text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for l in text.lines() {
        match (l.strip_prefix("$ "), l.strip_prefix("> "), out.last_mut()) {
            (Some(c), _, _) => out.push((c.to_string(), vec![])),
            (_, Some(more), Some((c, printed))) if printed.is_empty() => {
                c.push('\n');
                c.push_str(more);
            }
            (_, _, Some((_, printed))) => printed.push(l.to_string()),
            _ => panic!("{}: a session starts with a command, `$ ...`", at),
        }
    }
    out
}

/// The programs of a command that are not part of any system: each with its name in `common::TOOLS`
fn tools(command: &str) -> Vec<(&str, &'static str)> {
    let first = command.split("&&").flat_map(|c| c.split('|')).filter_map(|c| c.split_whitespace().find(|w| !w.contains('=')));
    first
        .filter_map(|w| {
            let tool = match w {
                "python3" => "python",
                "cythonize" => "cython",
                "mypy" => "mypy",
                "go" => "go",
                "rustc" => "rust",
                "gcc" => "c",
                "g++" => "cpp",
                "ocamlopt" => "ocaml",
                "tsc" | "node" => "ts",
                "javac" | "java" => "java",
                _ => return None,
            };
            Some((w, tool))
        })
        .collect()
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).exists()))
}

/// Whether the lines are those expected, where a line `...` stands for any number of them
fn matches(want: &[String], got: &[&str]) -> bool {
    match want.split_first() {
        None => got.is_empty(),
        Some((w, rest)) if w == "..." => (0..=got.len()).any(|k| matches(rest, &got[k..])),
        Some((w, rest)) => got.first().is_some_and(|g| g.trim_end() == w) && matches(rest, &got[1..]),
    }
}

/// Runs a session. With `BLESS=1` its new text is returned if it prints something else than expected.
fn session(at: &str, dir: &Path, text: &str, exit: i32) -> Option<String> {
    let all = commands(at, text);
    // (`have` for each tool, to say what is skipped, or to fail if it is required)
    let mut missing = false;
    for (program, tool) in all.iter().flat_map(|c| tools(&c.0)) {
        if have(tool) && !on_path(program) {
            common::say(&format!("skipping {}: {} not found", at, program));
            missing = true;
        }
        missing |= !have(tool);
    }
    if missing {
        return None;
    }
    let bless = std::env::var_os("BLESS").is_some();
    let mut new = String::new();
    let bin = Path::new(env!("CARGO_BIN_EXE_polypact")).parent().unwrap().to_path_buf();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    for (i, (command, want)) in all.iter().enumerate() {
        let mut c = Command::new("sh");
        c.arg("-c").arg(format!("exec 2>&1\n{}", command)).current_dir(dir).env("PATH", &path);
        // The page's reader has Python write no other files, and Java print no other lines
        c.env("PYTHONDONTWRITEBYTECODE", "1").env_remove("JAVA_TOOL_OPTIONS").stdin(std::process::Stdio::null());
        let r = c.run();
        let printed = java_stderr(&r.stdout);
        let want_exit = if i + 1 == all.len() { exit } else { 0 };
        let same = matches(want, &printed.lines().collect::<Vec<_>>());
        new += &format!("$ {}\n", command.replace('\n', "\n> "));
        new.extend(if same { want.join("\n") } else { printed.clone() }.lines().map(|l| format!("{}\n", l.trim_end())));
        assert!(
            r.status.code() == Some(want_exit) && (same || bless),
            "{}: in {}\n$ {}\nshould exit with {} and print\n{}\nbut exits with {:?} and prints\n{}",
            at,
            dir.display(),
            command,
            want_exit,
            want.join("\n"),
            r.status.code(),
            printed
        );
    }
    (bless && new != text).then_some(new)
}

// ---------------- Pages ----------------

fn page(name: &str) {
    let src = std::fs::read_to_string(root().join(name)).unwrap();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("docs").join(name.trim_end_matches(".md").replace('/', "-"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_else(|e| panic!("{}: {}: {}", name, f, e));
    let write = |f: &str, text: &str| {
        let path = dir.join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let mut context: Option<String> = None;
    let mut blessed = src.clone();
    for p in parts(name, &src) {
        match p {
            Part::Comment { line, text } => {
                let (word, rest) = text.trim_start().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
                match word {
                    "context" => context = Some(rest.trim_start_matches('\n').to_string()),
                    "copy" => {
                        let (from, to) = rest.trim().split_once(' ').unwrap_or_else(|| panic!("{}:{}: copy <from> <to>", name, line));
                        std::fs::copy(root().join(from), dir.join(to)).unwrap_or_else(|e| panic!("{}:{}: {}: {}", name, line, from, e));
                    }
                    "state" => {
                        let (here, there) = rest.split_once('=').unwrap_or_else(|| panic!("{}:{}: state <file> = <file>", name, line));
                        let (here, there) = (read(here.trim()), root().join(there.trim()));
                        if std::env::var_os("BLESS").is_some() {
                            std::fs::write(&there, &here).unwrap();
                        }
                        let want = std::fs::read_to_string(&there).unwrap_or_default();
                        assert!(here == want, "{}:{}: {} should be (BLESS=1 updates it)\n{}", name, line, there.display(), here);
                    }
                    // Places where the documentation follows what is about to change
                    "soon:" => {}
                    _ => panic!("{}:{}: unknown comment `{}` (see tests/docs.rs)", name, line, word),
                }
            }
            Part::Block { line, lang, opts, text } => {
                let at = format!("{}:{}", name, line);
                let opt = |k: &str| opts.iter().find(|o| o.0 == k).map(|o| o.1.clone());
                for (k, _) in &opts {
                    assert!(["file", "edit", "before", "warns", "error", "messy", "part", "exit", "install"].contains(&k.as_str()), "{}: unknown word `{}`", at, k);
                }
                let context = context.take();
                match (lang.as_str(), opt("file"), opt("edit")) {
                    ("pact", Some(f), None) => {
                        write(&f, &text);
                        check_file(&at, &dir.join(&f), &text, &opt);
                    }
                    ("pact", None, Some(f)) => {
                        let new = edit(&read(&f), &text, opt("before").as_deref());
                        write(&f, &new);
                        check_file(&at, &dir.join(&f), &new, &opt);
                    }
                    ("pact", None, None) => {
                        let context = context.unwrap_or_default();
                        let whole = match context.split_once("\n@@\n") {
                            Some((a, b)) => format!("{}\n{}\n{}", a, text, b),
                            None => format!("{}\n{}", context, text),
                        };
                        let (errors, _) = check(&at, &whole);
                        assert_eq!(!errors.is_empty(), opt("error").is_some(), "{}: errors: {}\nin\n{}", at, errors.join("\n"), whole);
                    }
                    ("console", None, None) => {
                        if let Some(new) = session(&at, &dir, &text, opt("exit").map_or(0, |e| e.parse().unwrap())) {
                                            blessed = blessed.replacen(&format!("\n{}```\n", text), &format!("\n{}```\n", new), 1);
                        }
                    }
                    ("sh", None, None) if opt("install").is_some() => {
                        for l in text.lines() {
                            assert!(["git clone ", "cd ", "cargo install "].iter().any(|c| l.starts_with(c)), "{}: `{}` is not tested", at, l);
                        }
                    }
                    ("text", None, None) => {}
                    (_, Some(f), None) => write(&f, &text),
                    _ => panic!("{}: this block is not tested (see tests/docs.rs)", at),
                }
            }
        }
    }
    if blessed != src {
        std::fs::write(root().join(name), blessed).unwrap();
    }
}

// ---------------- All pages together ----------------

fn all_pages() -> BTreeSet<String> {
    fn walk(dir: &Path, out: &mut BTreeSet<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "md") {
                out.insert(p.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = BTreeSet::from(["README.md".to_string()]);
    walk(&root().join("docs"), &mut out);
    out
}

#[test]
fn every_page_is_tested() {
    let known: BTreeSet<String> = PAGES.iter().chain(INTERNAL).map(|p| p.to_string()).collect();
    assert_eq!(all_pages(), known);
}

/// The page without its blocks and comments, whose text has no links
fn prose(src: &str) -> String {
    let (mut fence, mut comment) = (false, false);
    let mut out = String::new();
    for l in src.lines() {
        if l.starts_with("```") {
            fence = !fence;
        } else if !fence {
            comment |= l.starts_with("<!--");
            if !comment {
                out += l;
                out.push('\n');
            }
            comment &= !l.trim_end().ends_with("-->");
        }
    }
    out
}

/// The anchors that GitHub gives the headings of a page
fn anchors(src: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for l in prose(src).lines().filter(|l| l.starts_with('#')) {
        let text = l.trim_start_matches('#').trim().to_lowercase();
        let slug: String = text.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).map(|c| if c == ' ' { '-' } else { c }).collect();
        let copies = (1..).map(|k| format!("{}-{}", slug, k));
        let free = std::iter::once(slug.clone()).chain(copies).find(|s| !out.contains(s)).unwrap();
        out.insert(free);
    }
    out
}

/// Links between the pages, and to other files of the repository, lead somewhere
#[test]
fn links() {
    let mut bad = Vec::new();
    for page in PAGES {
        let path = root().join(page);
        let src = std::fs::read_to_string(&path).unwrap();
        let text = prose(&src);
        for l in text.split("](").skip(1) {
            let target = &l[..l.find(')').unwrap()];
            if target.contains("://") {
                continue;
            }
            let (file, anchor) = target.split_once('#').unwrap_or((target, ""));
            let to: PathBuf = if file.is_empty() { path.clone() } else { path.parent().unwrap().join(file) };
            let ok = to.exists() && (anchor.is_empty() || std::fs::read_to_string(&to).is_ok_and(|s| anchors(&s).contains(anchor)));
            if !ok {
                bad.push(format!("{}: {}", page, target));
            }
        }
    }
    assert!(bad.is_empty(), "links that lead nowhere:\n{}", bad.join("\n"));
}

/// The options and commands of `polypact --help` are in the reference, but for those of
/// other programs
#[test]
fn command_line_is_complete() {
    const LEFT_OUT: &[&str] = &["-Tsvg", "-i"];
    let help = Command::new(env!("CARGO_BIN_EXE_polypact")).arg("--help").output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    let page = std::fs::read_to_string(root().join("docs/reference/cli.md")).unwrap();
    let options = help.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).filter(|w| w.len() > 1 && w.starts_with('-'));
    let commands = help.lines().filter_map(|l| l.strip_prefix("  polypact ")).map(|l| l.split_whitespace().next().unwrap());
    let words: BTreeSet<&str> = options.chain(commands).filter(|w| !LEFT_OUT.contains(w)).collect();
    assert!(words.len() > 30, "{:?}", words);
    let missing: Vec<&&str> = words.iter().filter(|w| !page.contains(&format!("`{}", w)) && !page.contains(&format!("polypact {}", w))).collect();
    assert!(missing.is_empty(), "not in docs/reference/cli.md: {:?}", missing);
}

/// The built-in functions are in the reference
#[test]
fn builtins_are_complete() {
    let page = std::fs::read_to_string(root().join("docs/reference/expressions.md")).unwrap();
    let missing: Vec<&str> = polypact::elab::types::Builtin::ALL.iter().map(|b| b.name()).filter(|b| !page.contains(&format!("| `{}(", b)) && !page.contains(&format!("<br>`{}(", b))).collect();
    assert!(missing.is_empty(), "not in docs/reference/expressions.md: {:?}", missing);
}
