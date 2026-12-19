//! Cross-language conformance tests: the same inputs are parsed by the generated Python and Go parsers,
//! and the outputs (S-expressions of the results, error lists, and first-error messages) must be identical.
//!
//! Inputs are the hand-written cases in `tests/cross/<spec>.inputs` plus random token sequences.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn has(cmd: &str, arg: &str) -> bool {
    Command::new(cmd).arg(arg).output().map(|o| o.status.success()).unwrap_or(false)
}

/// Deterministic pseudo-random numbers (no external crates).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct Spec {
    path: &'static str,
    /// Start symbols as (rule name, Go name)
    starts: &'static [(&'static str, &'static str)],
    /// Vocabulary for random inputs
    vocab: &'static [&'static str],
    py_externs: &'static str,
    go_externs: &'static str,
}

const PY_DRIVER: &str = r##"
import json, sys
import MODULE as m

EXTERNS

def emit(start: str, src: str) -> None:
    out = []
    r = getattr(m, "try_parse_" + start)(src, *X)
    out.append("accepted" if r.accepted else "rejected")
    if r.accepted:
        out.append("value " + m.to_sexp(r.value))
    for e in r.errors:
        out.append("error " + m.to_sexp(e))
    try:
        v = getattr(m, "parse_" + start)(src, *X)
        out.append("strict ok " + m.to_sexp(v))
    except m.ParseError as e:
        out.append("strict error " + str(e))
    toks = [f"{t.kind}:{t.loc}" for t in m.tokenize(src, *X)]
    out.append("tokens " + " ".join(toks))
    print("\n".join(out))

for i, line in enumerate(open(sys.argv[1], encoding="utf-8")):
    start, src = json.loads(line)
    print(f"# {i}")
    emit(start, src)
"##;

const GO_DRIVER: &str = r##"package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"strings"

	m "gotest/PKG"
)

EXTERNS

func emit(start, src string) {
	var out []string
	var accepted bool
	var value any
	var errs []*m.SyntaxError
	var sv any
	var serr error
	switch start {
CASES
	default:
		panic("unknown start " + start)
	}
	if accepted {
		out = append(out, "accepted", "value "+m.ToSexp(value))
	} else {
		out = append(out, "rejected")
	}
	for _, e := range errs {
		out = append(out, "error "+m.ToSexp(e))
	}
	if serr != nil {
		out = append(out, "strict error "+serr.Error())
	} else {
		out = append(out, "strict ok "+m.ToSexp(sv))
	}
	var toks []string
	for _, t := range m.Tokenize(src XARG) {
		toks = append(toks, fmt.Sprintf("%d:%s", t.Kind, t.Loc))
	}
	out = append(out, "tokens "+strings.Join(toks, " "))
	fmt.Println(strings.Join(out, "\n"))
}

func main() {
	f, err := os.Open(os.Args[1])
	if err != nil {
		panic(err)
	}
	sc := bufio.NewScanner(f)
	sc.Buffer(make([]byte, 1<<20), 1<<20)
	i := 0
	for sc.Scan() {
		var c [2]string
		if err := json.Unmarshal(sc.Bytes(), &c); err != nil {
			panic(err)
		}
		fmt.Printf("# %d\n", i)
		emit(c[0], c[1])
		i++
	}
}
"##;

fn run_spec(spec: &Spec) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spec_path = root.join(spec.path);
    let name = spec_path.file_stem().unwrap().to_string_lossy().to_string();
    let dir: PathBuf = std::env::temp_dir().join(format!("polyacc-cross-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(&spec_path).unwrap();

    // Inputs: hand-written cases, then random token sequences
    let mut cases: Vec<(String, String)> = Vec::new();
    let inputs = std::fs::read_to_string(root.join("tests/cross").join(format!("{}.inputs", name))).unwrap();
    for line in inputs.lines() {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let (start, text) = line.split_once('\t').unwrap_or((spec.starts[0].0, line));
        cases.push((start.to_string(), text.replace("\\n", "\n")));
    }
    let mut rng = Lcg(0x7979_6163_6321);
    for _ in 0..400 {
        let start = spec.starts[rng.next(spec.starts.len())].0;
        let n = rng.next(16);
        let words: Vec<&str> = (0..n).map(|_| spec.vocab[rng.next(spec.vocab.len())]).collect();
        cases.push((start.to_string(), words.join(" ")));
    }
    let mut lines = String::new();
    for (s, t) in &cases {
        let _ = writeln!(lines, "[{}, {}]", json_str(s), json_str(t));
    }
    std::fs::write(dir.join("inputs.jsonl"), lines).unwrap();

    // Python
    let py = polyacc::compile_python(spec.path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&py.path), &py.contents).unwrap();
    let module = py.path.trim_end_matches(".py");
    let driver = PY_DRIVER.replace("MODULE", module).replace("EXTERNS", spec.py_externs);
    std::fs::write(dir.join("driver.py"), driver).unwrap();
    let r = Command::new("python3").args(["driver.py", "inputs.jsonl"]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "python driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let py_out = String::from_utf8(r.stdout).unwrap();

    // Go
    let go = polyacc::compile_go(spec.path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let pkg = go.path.trim_end_matches(".go").to_string();
    let gdir = dir.join("go");
    std::fs::create_dir_all(gdir.join(&pkg)).unwrap();
    std::fs::write(gdir.join("go.mod"), "module gotest\n\ngo 1.21\n").unwrap();
    std::fs::write(gdir.join(&pkg).join(&go.path), &go.contents).unwrap();
    let has_ext = !spec.go_externs.is_empty();
    let xarg = if has_ext { ", X" } else { "" };
    let mut cases_go = String::new();
    for (rule, gname) in spec.starts {
        let _ = writeln!(cases_go, "\tcase {:?}:", rule);
        let _ = writeln!(cases_go, "\t\tr := m.TryParse{}(src{})", gname, xarg);
        let _ = writeln!(cases_go, "\t\taccepted, value, errs = r.Accepted, r.Value, r.Errors");
        let _ = writeln!(cases_go, "\t\tsv, serr = m.Parse{}(src{})", gname, xarg);
    }
    let driver = GO_DRIVER
        .replace("PKG", &pkg)
        .replace("EXTERNS", spec.go_externs)
        .replace("CASES\n", &cases_go)
        .replace(" XARG", xarg);
    std::fs::write(gdir.join("main.go"), driver).unwrap();
    let r = Command::new("go").args(["vet", "./..."]).current_dir(&gdir).output().unwrap();
    assert!(r.status.success(), "go vet failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new("go").args(["run", ".", "../inputs.jsonl"]).current_dir(&gdir).output().unwrap();
    assert!(r.status.success(), "go driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let go_out = String::from_utf8(r.stdout).unwrap();

    if py_out != go_out {
        let (pl, gl): (Vec<&str>, Vec<&str>) = (py_out.lines().collect(), go_out.lines().collect());
        let i = pl.iter().zip(&gl).position(|(a, b)| a != b).unwrap_or(pl.len().min(gl.len()));
        let case = pl[..i].iter().rev().find(|l| l.starts_with("# ")).copied().unwrap_or("?");
        let idx: usize = case.trim_start_matches("# ").parse().unwrap_or(0);
        panic!(
            "{}: Python and Go disagree on case {} {:?}\n  python: {}\n  go:     {}",
            name,
            case,
            cases.get(idx),
            pl.get(i).unwrap_or(&"<end>"),
            gl.get(i).unwrap_or(&"<end>")
        );
    }
    let n = py_out.lines().filter(|l| l.starts_with("# ")).count();
    assert_eq!(n, cases.len());
    eprintln!("{}: {} cases agree", name, n);
}

fn available() -> bool {
    if !has("python3", "--version") || !has("go", "version") {
        eprintln!("python3 or go not found; skipping");
        return false;
    }
    true
}

#[test]
fn cross_calc() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "examples/calc.polyacc",
        starts: &[("program", "Program")],
        vocab: &["1", "x", "f", "+", "-", "*", "/", "(", ")", ",", "=", "let", "in", "if", "then", "else", "def", ";", "@", "99999999999999999999"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
    });
}

#[test]
fn cross_feat() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/python/feat.polyacc",
        starts: &[("top", "Top"), ("one", "One")],
        vocab: &[
            "1", "0x1f", "1.5", "yes", "no", "abc", ",", "(", ")", "[", "]", "!", "?", "#", "@", "~", "pair", "opt", "count", "rev",
            "info", "boom", "eq", "big", "0", "99999999999999999999", "$",
        ],
        py_externs: r#"
class Ext:
    def hex(self, a0: str) -> int:
        return int(a0, 16)

    def mk(self, a0: str, a1: int) -> m.V:
        return m.P(m.S(a0), m.I(a1))

X = (Ext(),)
"#,
        go_externs: r#"
type ext struct{}

func (ext) Hex(a0 string) int64 {
	var n int64
	fmt.Sscanf(a0, "0x%x", &n)
	return n
}

func (ext) Mk(a0 string, a1 int64) m.V { return &m.P{F0: &m.S{F0: a0}, F1: &m.I{F0: a1}} }

var X ext
"#,
    });
}

#[test]
fn cross_recover() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/python/recover.polyacc",
        starts: &[("prog", "Prog")],
        vocab: &["print", "x", "=", "1", "+", "(", ")", ";", ";", "check", "0", "5", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
    });
}

/// Go-specific API tests (`go test`) against the generated calc package.
#[test]
fn go_calc_api() {
    if !has("go", "version") {
        eprintln!("go not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-go-{}-calc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("calc")).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc.polyacc")).unwrap();
    let go = polyacc::compile_go("examples/calc.polyacc", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join("go.mod"), "module gotest\n\ngo 1.21\n").unwrap();
    std::fs::write(dir.join("calc").join(&go.path), &go.contents).unwrap();
    std::fs::copy(root.join("tests/go/calc_test.go"), dir.join("calc/calc_test.go")).unwrap();
    let r = Command::new("go").args(["test", "./..."]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "go test failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}
