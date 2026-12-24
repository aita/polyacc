//! The conformance kit: `polypact conformance --target <backend>` checks that the parsers of an
//! added backend behave exactly like the built-in ones on the cross-language test specs.
//!
//! For each spec, it builds the IR, asks the backend for the parser (`Backend::generate`) and a
//! driver program (`Backend::driver`), runs the driver on the cases of the cross tests (hand-written
//! inputs and random token sequences, in each configuration), and compares what it prints with
//! `tests/cross/<spec>.expected`, or, for a spec without one, with the interpreter's output.
//! The driver protocol is in docs/IR.md ("The conformance kit").

use crate::interp::{Interp, Val};
use crate::plugin::{Backend, NoDriver, Options};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;

/// A spec of the conformance suite (a section of `tests/cross/conformance.manifest`)
#[derive(Clone, Debug, Default)]
pub struct SpecEntry {
    /// The section name, the file stem of the spec (`calc`)
    pub name: String,
    pub path: PathBuf,
    /// Hand-written cases: one per line, `start<TAB>input` or `input` (the first start rule),
    /// `\n` standing for a newline; empty lines and lines starting with `//` are skipped
    pub inputs: Option<PathBuf>,
    /// The output a conforming backend prints; None: compare with the interpreter
    pub expected: Option<PathBuf>,
    /// Start rules for the random cases, in order (empty: all of the spec's)
    pub starts: Vec<String>,
    /// Words of the random cases (empty: no random cases)
    pub vocab: Vec<String>,
    /// Configurations to run every case in, as `-F` settings (empty: only the default one)
    pub configs: Vec<Vec<String>>,
    /// Initial states of handlers, `Handler=<Pact expression>` as for `polypact run --init`. The
    /// hand-written cases whose start rule is written with a `!` (`prog!`) start with these
    pub init: Vec<String>,
}

/// One case: the start rule, the configuration number and the input
#[derive(Clone, Debug)]
pub struct Case {
    pub start: String,
    pub config: usize,
    /// The case as the cross tests name it (`prog` or `prog@1`)
    pub label: String,
    pub input: String,
    /// Start with the manifest's initial states of handlers instead of the declared ones
    pub init: bool,
}

/// Read a manifest. Paths are relative to `dir` (the manifest's directory), or to the directory
/// its top-level `root = <dir>` setting names (itself relative to `dir`).
pub fn read_manifest(text: &str, dir: &Path) -> Result<Vec<SpecEntry>, String> {
    let mut out: Vec<SpecEntry> = Vec::new();
    let mut root = dir.to_path_buf();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let err = |m: &str| format!("manifest line {}: {}", n + 1, m);
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push(SpecEntry { name: name.to_string(), ..Default::default() });
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { return Err(err("expected `key = value`")) };
        let v = v.trim();
        let Some(e) = out.last_mut() else {
            if k.trim() != "root" {
                return Err(err("a setting other than `root` before the first [section]"));
            }
            root = dir.join(v);
            continue;
        };
        match k.trim() {
            "path" => e.path = root.join(v),
            "inputs" => e.inputs = Some(root.join(v)),
            "expected" => e.expected = Some(root.join(v)),
            "starts" => e.starts = strings(&json_value(v).map_err(|m| err(&m))?).ok_or_else(|| err("`starts` takes an array of strings"))?,
            "vocab" => e.vocab = strings(&json_value(v).map_err(|m| err(&m))?).ok_or_else(|| err("`vocab` takes an array of strings"))?,
            "init" => e.init = strings(&json_value(v).map_err(|m| err(&m))?).ok_or_else(|| err("`init` takes an array of strings"))?,
            "configs" => {
                let J::Arr(xs) = json_value(v).map_err(|m| err(&m))? else { return Err(err("`configs` takes an array of arrays")) };
                e.configs = xs.iter().map(strings).collect::<Option<Vec<_>>>().ok_or_else(|| err("`configs` takes an array of arrays of strings"))?;
            }
            other => return Err(err(&format!("unknown key `{}`", other))),
        }
    }
    Ok(out)
}

/// Deterministic pseudo-random numbers, as in tests/cross.rs
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

/// The cases of a spec, exactly as tests/cross.rs makes them.
pub fn cases(e: &SpecEntry, c: &crate::elab::Checked) -> Result<Vec<Case>, String> {
    let starts: Vec<String> = if e.starts.is_empty() { c.starts.iter().map(|&s| c.rules[s].name.clone()).collect() } else { e.starts.clone() };
    let mut raw: Vec<(String, String)> = Vec::new();
    if let Some(p) = &e.inputs {
        let text = std::fs::read_to_string(p).map_err(|err| format!("cannot read {}: {}", p.display(), err))?;
        for line in text.lines() {
            if line.is_empty() || line.starts_with("//") {
                continue;
            }
            let (start, input) = line.split_once('\t').unwrap_or((&starts[0], line));
            raw.push((start.to_string(), input.replace("\\n", "\n").replace("\\0", "\0")));
        }
    }
    if !e.vocab.is_empty() {
        let mut rng = Lcg(0x7979_6163_6321);
        for _ in 0..400 {
            let start = &starts[rng.next(starts.len())];
            let n = rng.next(16);
            let words: Vec<&str> = (0..n).map(|_| e.vocab[rng.next(e.vocab.len())].as_str()).collect();
            raw.push((start.clone(), words.join(" ")));
        }
    }
    let case = |s: &str, k: Option<usize>, config: usize, input: &str| Case {
        start: s.trim_end_matches('!').to_string(),
        config,
        label: k.map_or(s.to_string(), |k| format!("{}@{}", s, k)),
        input: input.to_string(),
        init: s.ends_with('!'),
    };
    if e.configs.is_empty() {
        return Ok(raw.iter().map(|(s, t)| case(s, None, 0, t)).collect());
    }
    let nums = e.configs.iter().map(|f| crate::interp::config(c, f)).collect::<Result<Vec<_>, _>>()?;
    Ok(raw
        .iter()
        .flat_map(|(s, t)| nums.iter().enumerate().map(move |(k, &n)| case(s, Some(k), n, t)))
        .collect())
}

/// The cases file of the driver protocol: one JSON object per line
pub fn cases_jsonl(cases: &[Case]) -> String {
    let mut out = String::new();
    for c in cases {
        let init = if c.init { ", \"init\": true" } else { "" };
        let _ = writeln!(out, "{{\"start\": {}, \"config\": {}, \"input\": {}{}}}", json_str(&c.start), c.config, json_str(&c.input), init);
    }
    out
}

/// An array of strings, as in the manifest
pub fn json_strings(text: &str) -> Option<Vec<String>> {
    strings(&json_value(text).ok()?)
}

fn json_str(s: &str) -> String {
    crate::interp::Json::Str(s.to_string()).compact()
}

/// Give the interpreter the externs of the conformance specs (docs/IR.md lists them).
pub fn set_conformance_externs(it: &Interp) {
    let s = |v: &Val| match v {
        Val::Str(s) => s.to_string(),
        _ => panic!("expected a string"),
    };
    let names: Vec<String> = it.checked().externs.iter().map(|e| e.name.clone()).collect();
    for name in names {
        match name.as_str() {
            "unquote" => it.set_extern(
                "unquote",
                Box::new(move |a: &[Val]| {
                    let a0 = s(&a[0]);
                    let mut out = String::new();
                    let mut chars = a0[1..a0.len() - 1].chars();
                    while let Some(c) = chars.next() {
                        if c != '\\' {
                            out.push(c);
                            continue;
                        }
                        match chars.next() {
                            Some('n') => out.push('\n'),
                            Some('t') => out.push('\t'),
                            Some('r') => out.push('\r'),
                            Some(d @ ('"' | '\\')) => out.push(d),
                            _ => return Err("invalid escape sequence".to_string()),
                        }
                    }
                    Ok(Val::Str(Rc::from(out.as_str())))
                }),
            ),
            "classify" => it.set_extern("classify", Box::new(move |a: &[Val]| if s(&a[0]) == "bad" { Err("a bad kind".to_string()) } else { Ok(Val::Str(Rc::from(format!("kind {}", s(&a[0])).as_str()))) })),
            "hex" => it.set_extern("hex", Box::new(move |a: &[Val]| {
                let a0 = s(&a[0]);
                if a0.len() > 17 {
                    return Err("too many digits".to_string());
                }
                i64::from_str_radix(&a0[2..], 16).map(Val::Int).map_err(|e| e.to_string())
            })),
            "mk" => {
                let (Some(vs), Some(vi), Some(vp)) = (it.ctor("S"), it.ctor("I"), it.ctor("P")) else { continue };
                let node = |(ty, ctor): (crate::elab::types::TypeId, usize), args: Vec<Val>| Val::Ctor { ty, ctor, args: Rc::from(args), loc: crate::interp::NO_LOC };
                it.set_extern("mk", Box::new(move |a: &[Val]| Ok(node(vp, vec![node(vs, vec![a[0].clone()]), node(vi, vec![a[1].clone()])]))));
            }
            _ => {}
        }
    }
}

/// What the interpreter prints for the cases (the reference output of the driver protocol)
pub fn interp_output(it: &Interp, cases: &[Case], init: &[String]) -> Result<String, String> {
    let mut out = String::new();
    for (i, c) in cases.iter().enumerate() {
        it.reset_states();
        for s in init.iter().filter(|_| c.init) {
            it.init(s)?;
        }
        crate::interp::cross_case(it, i, &c.start, c.config, &c.input, &mut out);
    }
    Ok(out)
}

/// The result of one spec
#[derive(Debug)]
pub enum Outcome {
    Pass { cases: usize },
    Fail(String),
    Skip(String),
}

/// The first difference between the reference output and the backend's, with the case
pub fn first_difference(cases: &[Case], want: &str, got: &str) -> Option<String> {
    if want == got {
        return None;
    }
    let (wl, gl): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
    let i = wl.iter().zip(&gl).position(|(a, b)| a != b).unwrap_or(wl.len().min(gl.len()));
    let header = wl[..i].iter().rev().find(|l| l.starts_with("# ")).copied().unwrap_or("# ?");
    let idx: Option<usize> = header.trim_start_matches("# ").parse().ok();
    let case = idx.and_then(|k| cases.get(k)).map_or("?".to_string(), |c| format!("{} {:?} (configuration {})", c.start, c.input, c.config));
    Some(format!(
        "case {}: {}\n    expected: {}\n    got:      {}",
        header.trim_start_matches("# "),
        case,
        wl.get(i).unwrap_or(&"<end of output>"),
        gl.get(i).unwrap_or(&"<end of output>")
    ))
}

/// Which implementation runs the cases
pub enum Target<'a> {
    Backend(&'a dyn Backend),
    /// The interpreter (`polypact run`): checks the manifest against the expected outputs
    Interp,
}

/// Run one spec.
pub fn run_spec(e: &SpecEntry, target: &Target, keep: Option<&Path>) -> Outcome {
    let src = match std::fs::read_to_string(&e.path) {
        Ok(s) => s,
        Err(err) => return Outcome::Fail(format!("cannot read {}: {}", e.path.display(), err)),
    };
    let name = e.path.to_string_lossy().to_string();
    let load = || -> Result<(crate::elab::Checked, crate::grammar::Grammar, crate::grammar::Variants), String> {
        let out = crate::check(&name, &src);
        let (Some(c), Some((g, v))) = (out.checked, out.grammar) else {
            let errs: Vec<String> = out.diags.items.iter().filter(|d| d.severity == crate::diag::Severity::Error).map(|d| crate::diag::render_short(&out.file, d)).collect();
            return Err(format!("the spec has errors:\n{}", errs.join("\n")));
        };
        Ok((c, g, v))
    };
    let (c, g, v) = match load() {
        Ok(x) => x,
        Err(err) => return Outcome::Fail(err),
    };
    if c.lexers.is_empty() {
        return Outcome::Skip("the spec has no lexer (its tokens come from an external lexer)".into());
    }
    let cases = match cases(e, &c) {
        Ok(cs) => cs,
        Err(err) => return Outcome::Fail(err),
    };
    let interp = || {
        let (c, g, v) = load().unwrap();
        let it = Interp::new(c, g, v);
        set_conformance_externs(&it);
        interp_output(&it, &cases, &e.init)
    };
    // The expected output of a spec that the generated parsers do not run yet is the interpreter's
    let bless = matches!(target, Target::Interp) && std::env::var_os("BLESS").is_some() && c.has_effects();
    let want = match &e.expected {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(s) => s,
            Err(_) if bless => String::new(),
            Err(err) => return Outcome::Fail(format!("cannot read {}: {}", p.display(), err)),
        },
        None => match interp() {
            Ok(s) => s,
            Err(err) => return Outcome::Fail(err),
        },
    };
    let got = match target {
        Target::Interp => match interp() {
            Ok(s) => s,
            Err(err) => return Outcome::Fail(err),
        },
        Target::Backend(b) => match run_backend(*b, e, &c, &g, &v, &cases, keep) {
            Ok(s) => s,
            Err(o) => return o,
        },
    };
    if let (true, Some(p)) = (bless && got != want, &e.expected) {
        return match crate::files::write_named(p, &got) {
            Ok(()) => Outcome::Pass { cases: cases.len() },
            Err(err) => Outcome::Fail(format!("cannot write {}: {}", p.display(), err)),
        };
    }
    match first_difference(&cases, &want, &got) {
        None => Outcome::Pass { cases: cases.len() },
        Some(d) => Outcome::Fail(d),
    }
}

fn run_backend(
    b: &dyn Backend,
    e: &SpecEntry,
    c: &crate::elab::Checked,
    g: &crate::grammar::Grammar,
    v: &crate::grammar::Variants,
    cases: &[Case],
    keep: Option<&Path>,
) -> Result<String, Outcome> {
    if let Some(why) = crate::plugin::effects_problem(b, c) {
        return Err(Outcome::Skip(why));
    }
    let ir = crate::ir::build(c, g, v);
    let opts = Options { module: ir.module.clone(), options: vec![] };
    let gen = b.generate(&ir, &opts).map_err(|ps| Outcome::Fail(format!("generate failed: {}", ps.iter().map(|p| p.message.as_str()).collect::<Vec<_>>().join("; "))))?;
    let driver = match b.driver(&ir, &opts, &e.name) {
        Ok(d) => d,
        Err(NoDriver::Skip(why)) => return Err(Outcome::Skip(why)),
        Err(NoDriver::Error(why)) => return Err(Outcome::Fail(why)),
    };
    if driver.run.is_empty() {
        return Err(Outcome::Fail("the driver has no command to run".into()));
    }
    let dir = match keep {
        Some(k) => k.join(&e.name),
        None => crate::files::temp_dir(&format!("polypact-conformance-{}", e.name))
            .map_err(|err| Outcome::Fail(format!("cannot create a temporary directory: {}", err)))?,
    };
    if keep.is_some() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let result = (|| {
        std::fs::create_dir_all(&dir).map_err(|err| format!("cannot create {}: {}", dir.display(), err))?;
        crate::plugin::write_files(&dir, &gen.files)?;
        crate::plugin::write_files(&dir, &driver.files)?;
        crate::files::write(&dir.join("cases.jsonl"), cases_jsonl(cases)).map_err(|err| err.to_string())?;
        let run = |argv: &[String], extra: Option<&str>| -> Result<String, String> {
            let mut cmd = Command::new(&argv[0]);
            cmd.args(&argv[1..]).current_dir(&dir);
            if let Some(x) = extra {
                cmd.arg(x);
            }
            let r = cmd.output().map_err(|err| format!("cannot run `{}`: {}", argv.join(" "), err))?;
            if !r.status.success() {
                let err = String::from_utf8_lossy(&r.stderr);
                let tail: Vec<&str> = err.lines().rev().take(20).collect::<Vec<_>>().into_iter().rev().collect();
                return Err(format!("`{}` failed ({}):\n{}", argv.join(" "), r.status, tail.join("\n")));
            }
            String::from_utf8(r.stdout).map_err(|_| format!("`{}` printed invalid UTF-8", argv.join(" ")))
        };
        for step in &driver.build {
            if !step.is_empty() {
                run(step, None)?;
            }
        }
        run(&driver.run, Some("cases.jsonl"))
    })();
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result.map_err(Outcome::Fail)
}

/// `polypact conformance --target <name> [--spec <file>]... [--manifest <file>] [--keep <dir>]`
pub fn command(args: &[String], backends: &[Box<dyn Backend>]) -> ExitCode {
    let mut target = None;
    let mut specs: Vec<String> = Vec::new();
    let mut manifest = PathBuf::from("tests/cross/conformance.manifest");
    let mut keep = None;
    let mut jobs = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut given: Vec<&str> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let once = match a.as_str() {
            "-t" => "--target",
            "-j" => "--jobs",
            a => a,
        };
        if once != "--spec" && given.contains(&once) {
            crate::report!("error: `{}` is given twice", once);
            return ExitCode::from(2);
        }
        given.push(once);
        let mut val = |what: &str| match it.next() {
            Some(v) => Ok(v.clone()),
            None => Err(format!("{} needs a value", what)),
        };
        let r = match a.as_str() {
            "--target" | "-t" => val(a).map(|v| target = Some(v)),
            "--spec" => val(a).map(|v| specs.push(v)),
            "--manifest" => val(a).map(|v| manifest = PathBuf::from(v)),
            "--keep" => val(a).map(|v| keep = Some(PathBuf::from(v))),
            "--jobs" | "-j" => val(a).and_then(|v| v.parse::<usize>().map(|n| jobs = n.max(1)).map_err(|_| format!("bad --jobs `{}`", v))),
            other => Err(format!("unknown argument `{}` of `polypact conformance`", other)),
        };
        if let Err(e) = r {
            crate::report!("error: {}", e);
            return ExitCode::from(2);
        }
    }
    let names: Vec<&str> = std::iter::once("interp").chain(backends.iter().map(|b| b.name())).collect();
    let target = match target.as_deref() {
        Some("interp") => Target::Interp,
        Some(name) => match backends.iter().find(|b| b.name() == name) {
            Some(b) => Target::Backend(b.as_ref()),
            None => {
                crate::report!("error: no added backend `{}` (targets: {})", name, names.join(", "));
                return ExitCode::from(2);
            }
        },
        None => {
            crate::report!("error: missing `--target` (targets: {})", names.join(", "));
            return ExitCode::from(2);
        }
    };
    let root = manifest.parent().unwrap_or(Path::new(""));
    let entries = match std::fs::read_to_string(&manifest).map_err(|e| format!("cannot read {}: {}", manifest.display(), e)).and_then(|t| read_manifest(&t, root)) {
        Ok(es) => es,
        Err(e) if specs.is_empty() => {
            crate::report!("error: {}", e);
            return ExitCode::from(2);
        }
        Err(_) => vec![],
    };
    // `--spec`: a manifest entry with that path or name, or the spec with its `.inputs` beside it
    let mut chosen: Vec<SpecEntry> = Vec::new();
    if specs.is_empty() {
        chosen = entries;
    } else {
        let canon = |p: &Path| p.canonicalize().ok();
        for s in &specs {
            let p = Path::new(s);
            match entries.iter().find(|e| e.name == *s || canon(&e.path).is_some_and(|x| Some(x) == canon(p))) {
                Some(e) => chosen.push(e.clone()),
                None => {
                    let inputs = p.with_extension("inputs");
                    let name = p.file_stem().map_or(s.clone(), |x| x.to_string_lossy().to_string());
                    chosen.push(SpecEntry { name, path: p.to_path_buf(), inputs: inputs.exists().then_some(inputs), ..Default::default() });
                }
            }
        }
    }
    // The specs run on `jobs` threads (with large stacks, as values nest as deeply as the input);
    // the results are printed in order
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<Outcome>>> = chosen.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(chosen.len()) {
            let work = || loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(e) = chosen.get(k) else { break };
                let r = run_spec(e, &target, keep.as_deref());
                *results[k].lock().unwrap() = Some(r);
            };
            if std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(scope, work).is_err() {
                work();
            }
        }
    });
    let (mut pass, mut fail, mut skip) = (0, 0, 0);
    for (e, r) in chosen.iter().zip(results) {
        let r = r.into_inner().unwrap().unwrap_or(Outcome::Fail("the run panicked".into()));
        match r {
            Outcome::Pass { cases } => {
                pass += 1;
                println!("PASS {} ({} cases)", e.name, cases);
            }
            Outcome::Skip(why) => {
                skip += 1;
                println!("SKIP {}: {}", e.name, why);
            }
            Outcome::Fail(why) => {
                fail += 1;
                println!("FAIL {}: {}", e.name, why);
            }
        }
    }
    println!("{} passed; {} failed; {} skipped", pass, fail, skip);
    if fail > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

// ---------------- A little JSON, for the manifest ----------------

enum J {
    Str(String),
    Arr(Vec<J>),
}

fn strings(j: &J) -> Option<Vec<String>> {
    match j {
        J::Arr(xs) => xs
            .iter()
            .map(|x| match x {
                J::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        J::Str(_) => None,
    }
}

fn json_value(s: &str) -> Result<J, String> {
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    let v = jparse(&cs, &mut i)?;
    while i < cs.len() && cs[i].is_whitespace() {
        i += 1;
    }
    if i < cs.len() {
        return Err("text after the value".into());
    }
    Ok(v)
}

fn jparse(cs: &[char], i: &mut usize) -> Result<J, String> {
    while *i < cs.len() && cs[*i].is_whitespace() {
        *i += 1;
    }
    match cs.get(*i) {
        Some('[') => {
            *i += 1;
            let mut xs = Vec::new();
            loop {
                while *i < cs.len() && (cs[*i].is_whitespace() || cs[*i] == ',') {
                    *i += 1;
                }
                if cs.get(*i) == Some(&']') {
                    *i += 1;
                    return Ok(J::Arr(xs));
                }
                if *i >= cs.len() {
                    return Err("unterminated array".into());
                }
                xs.push(jparse(cs, i)?);
            }
        }
        Some('"') => {
            *i += 1;
            let mut out = String::new();
            loop {
                let Some(&c) = cs.get(*i) else { return Err("unterminated string".into()) };
                *i += 1;
                match c {
                    '"' => return Ok(J::Str(out)),
                    '\\' => {
                        let e = cs.get(*i).copied().ok_or("unterminated string")?;
                        *i += 1;
                        match e {
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'r' => out.push('\r'),
                            'u' => {
                                let h: String = cs.get(*i..*i + 4).ok_or("bad \\u escape")?.iter().collect();
                                *i += 4;
                                out.push(u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).ok_or("bad \\u escape")?);
                            }
                            e => out.push(e),
                        }
                    }
                    c => out.push(c),
                }
            }
        }
        _ => Err("expected a string or an array".into()),
    }
}
