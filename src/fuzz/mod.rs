//! `polypact fuzz`: looks for inputs that a generated parser reads differently than the interpreter, and makes them
//! small.
//!
//! The inputs come from the grammar (`crate::generate`): sentences, sentences with subtrees replaced or repeated, and
//! sentences with damage, for errors and recovery. What a parser gives for an input is compared as text, in
//! the format of the cross-language tests ([`crate::interp::cross_case`]). A sentence is made smaller by
//! replacing subtrees, so that it stays one; damaged text by leaving out pieces.

use crate::elab::Checked;
use crate::generate::{Derivation, Edit, Generator, Rng};
use crate::interp::{cross_case, Interp, Json};
use std::collections::{HashSet, VecDeque};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A parser to compare with the interpreter
pub trait Target {
    /// What it gives for each input, as `cross_case` prints it without the first line
    fn run(&mut self, inputs: &[String]) -> Result<Vec<String>, String>;
}

/// Inputs given to the parser at once
const BATCH: usize = 100;
/// Smaller inputs to try at once, and altogether
const TRY: usize = 50;
const TRIES: usize = 5000;
/// To find a smaller input takes no longer than about this
const SHRINK_TIME: Duration = Duration::from_secs(60);
/// Sentences kept to take subtrees from
const POOL: usize = 200;

#[derive(Clone, Debug)]
enum Input {
    Sentence(Box<Derivation>),
    Damaged(String),
}

impl Input {
    fn text(&self) -> &str {
        match self {
            Input::Sentence(d) => &d.text,
            Input::Damaged(s) => s,
        }
    }
}

/// The first line on which two outputs differ
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    pub want: String,
    pub got: String,
}

impl Difference {
    fn between(want: &str, got: &str) -> Option<Difference> {
        let (mut w, mut g) = (want.lines(), got.lines());
        loop {
            match (w.next(), g.next()) {
                (None, None) => return None,
                (a, b) if a == b => {}
                (a, b) => {
                    let line = |x: Option<&str>| x.unwrap_or("(nothing more)").to_string();
                    return Some(Difference { want: line(a), got: line(b) });
                }
            }
        }
    }

    /// The two lines for people: of long ones only the beginning and what is around the first difference
    pub fn shown(&self) -> (String, String) {
        let same = self.want.chars().zip(self.got.chars()).take_while(|(a, b)| a == b).count();
        let show = |s: &str| {
            let cs: Vec<char> = s.chars().collect();
            let (from, to) = (same.saturating_sub(60), (same + 60).min(cs.len()));
            let kind = cs.iter().position(|&c| c == ' ').map_or(0, |i| i + 1);
            let mut out: String = if from > kind { cs[..kind].iter().chain(&['.'; 3]).chain(&cs[from..to]).collect() } else { cs[..to].iter().collect() };
            if to < cs.len() {
                out.push_str("...");
            }
            crate::diag::visible(&out).into_owned()
        };
        (show(&self.want), show(&self.got))
    }

    /// The kinds of the lines. A smaller input must differ in the same way, or it may show another mistake.
    fn kind(&self) -> (&str, &str) {
        let first = |s: &'_ str| s.find(' ').unwrap_or(s.len());
        (&self.want[..first(&self.want)], &self.got[..first(&self.got)])
    }
}

/// An input that the parser reads differently
#[derive(Clone, Debug)]
pub struct Mismatch {
    /// As small as could be made, and as found
    pub input: String,
    pub original: String,
    /// For `input`
    pub difference: Difference,
}

#[derive(Debug, Default)]
pub struct Report {
    /// Inputs compared, and those of them that are sentences of the grammar
    pub inputs: usize,
    pub sentences: usize,
    pub mismatch: Option<Mismatch>,
}

pub struct Fuzzer<'a, 'g> {
    pub gen: &'a mut Generator<'g>,
    pub it: &'a Interp,
    pub config: usize,
    pub start: &'a str,
    pub seed: u64,
}

impl Fuzzer<'_, '_> {
    /// Compare `count` inputs, or fewer if the grammar has no more, until the first difference
    pub fn run(&mut self, target: &mut dyn Target, count: usize) -> Result<Report, String> {
        let mut rng = Rng::new(self.seed);
        let mut pool: Vec<Derivation> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut report = Report::default();
        // (A small grammar has few sentences, and gives the same ones again and again)
        let mut idle = 0;
        while report.inputs < count && idle < 1000 {
            let mut batch = Vec::new();
            while batch.len() < BATCH.min(count - report.inputs) && idle < 1000 {
                match self.input(&mut rng, &mut pool) {
                    Some(x) if seen.insert(x.text().to_string()) => {
                        idle = 0;
                        batch.push(x);
                    }
                    _ => idle += 1,
                }
            }
            let found = self.first_difference(target, &batch)?;
            let done = found.as_ref().map_or(batch.len(), |(i, _)| i + 1);
            report.inputs += done;
            report.sentences += batch[..done].iter().filter(|x| matches!(x, Input::Sentence(_))).count();
            if let Some((i, d)) = found {
                let original = batch[i].text().to_string();
                let (input, difference) = self.shrink(target, batch.swap_remove(i), d)?;
                report.mismatch = Some(Mismatch { input: input.text().to_string(), original, difference });
                break;
            }
        }
        Ok(report)
    }

    fn input(&mut self, rng: &mut Rng, pool: &mut Vec<Derivation>) -> Option<Input> {
        // At first more new sentences, until they use every production
        let new = pool.len() < 10 || self.gen.incomplete() && rng.below(2) == 0;
        let kind = if new { 0 } else { rng.below(4) };
        let any = |rng: &mut Rng, pool: &[Derivation]| pool[rng.below(pool.len())].clone();
        if kind == 3 {
            let (a, b) = (any(rng, pool), any(rng, pool));
            return Some(Input::Damaged(damage(rng, &a, &b)));
        }
        let d = if kind == 0 {
            self.gen.derivation()
        } else {
            let (a, b) = (any(rng, pool), any(rng, pool));
            self.gen.mutate(&a, &b)
        }?;
        if pool.len() < POOL {
            pool.push(d.clone());
        } else {
            pool[rng.below(POOL)] = d.clone();
        }
        Some(Input::Sentence(Box::new(d)))
    }

    /// What the interpreter gives
    fn expected(&self, text: &str) -> String {
        let mut out = String::new();
        self.it.reset_states();
        if let Err(e) = catch_unwind(AssertUnwindSafe(|| cross_case(self.it, 0, self.start, self.config, text, &mut out))) {
            crate::report!("internal error: the interpreter panics on the input {}", quoted(text));
            resume_unwind(e);
        }
        let c = self.it.checked();
        let errors = out.lines().any(|l| l.starts_with("error "));
        let mut kept = String::new();
        for l in out.lines().skip(1) {
            // (The checkpoint API, which the states come from, makes no repairs)
            if !(l.starts_with("state ") && c.repair && errors) {
                kept.push_str(l);
                kept.push('\n');
            }
        }
        kept
    }

    fn first_difference(&self, target: &mut dyn Target, inputs: &[Input]) -> Result<Option<(usize, Difference)>, String> {
        self.first_like(target, inputs, |_| true)
    }

    fn first_like(&self, target: &mut dyn Target, inputs: &[Input], like: impl Fn(&Difference) -> bool) -> Result<Option<(usize, Difference)>, String> {
        if inputs.is_empty() {
            return Ok(None);
        }
        let texts: Vec<String> = inputs.iter().map(|x| x.text().to_string()).collect();
        let got = target.run(&texts)?;
        if got.len() != texts.len() {
            return Err(format!("the driver gave {} results for {} inputs", got.len(), texts.len()));
        }
        Ok(texts.iter().zip(&got).enumerate().find_map(|(i, (t, g))| Difference::between(&self.expected(t), g).filter(&like).map(|d| (i, d))))
    }

    /// The smallest input found that differs in the same way
    fn shrink(&mut self, target: &mut dyn Target, mut input: Input, mut diff: Difference) -> Result<(Input, Difference), String> {
        let begin = Instant::now();
        let mut tries = 0;
        let mut tried: HashSet<String> = HashSet::from([input.text().to_string()]);
        'smaller: loop {
            let mut todo = self.smaller(&input);
            loop {
                let mut batch = Vec::new();
                while batch.len() < TRY {
                    let Some(x) = todo.pop_front() else { break };
                    let x = match (x, &input) {
                        (Smaller::Text(s), _) => Some(Input::Damaged(s)),
                        (Smaller::Edit(e), Input::Sentence(d)) => self.gen.apply(d, &e).map(|d| Input::Sentence(Box::new(d))),
                        (Smaller::Edit(_), Input::Damaged(_)) => None,
                    };
                    batch.extend(x.filter(|x| tried.insert(x.text().to_string())));
                }
                if batch.is_empty() || tries >= TRIES || begin.elapsed() > SHRINK_TIME {
                    return Ok((input, diff));
                }
                tries += batch.len();
                if let Some((i, d)) = self.first_like(target, &batch, |d| d.kind() == diff.kind())? {
                    input = batch.swap_remove(i);
                    diff = d;
                    continue 'smaller;
                }
            }
        }
    }

    fn smaller(&mut self, input: &Input) -> VecDeque<Smaller> {
        match input {
            Input::Sentence(d) => self.gen.edits(d).into_iter().map(Smaller::Edit).collect(),
            Input::Damaged(s) => without_a_piece(s).into_iter().map(Smaller::Text).collect(),
        }
    }
}

enum Smaller {
    Edit(Edit),
    Text(String),
}

/// The text without each half, each quarter ... each character
fn without_a_piece(s: &str) -> Vec<String> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut n = cs.len();
    while n > 0 {
        for k in (0..cs.len()).step_by(n) {
            out.push(cs[..k].iter().chain(&cs[(k + n).min(cs.len())..]).collect());
        }
        n = if n == 1 { 0 } else { n.div_ceil(2) };
    }
    out
}

/// Texts that lexers, conversions and strings may get wrong
const UNUSUAL: &[&str] = &[
    "\0", "\u{7f}", "\u{85}", "\r", "\r\n", "\n", "\t", "\u{a0}", "\u{2028}", "\u{feff}", "é", "e\u{301}", "\u{ffff}", "😀", "9223372036854775807",
    "9223372036854775808", "99999999999999999999999", "1e999", "\"", "'", "\\", "`", "/*", "*/", "//", "#", "(", ")", "[", "]", "{", "}", "%s", "None",
];

/// The sentence `a` with one to three words or characters changed, with words of `b` too
fn damage(rng: &mut Rng, a: &Derivation, b: &Derivation) -> String {
    let more: Vec<&str> = b.words().collect();
    if rng.below(2) == 0 {
        let mut ws: Vec<&str> = a.words().collect();
        for _ in 0..1 + rng.below(3) {
            let (i, j) = (rng.below(ws.len().max(1)), rng.below(ws.len().max(1)));
            match rng.below(4) {
                0 if !ws.is_empty() => drop(ws.remove(i)),
                1 if !ws.is_empty() => ws.insert(i, ws[j]),
                2 if !ws.is_empty() => ws.swap(i, j),
                _ if !more.is_empty() => ws.insert(i, more[rng.below(more.len())]),
                _ => {}
            }
        }
        return ws.join(" ");
    }
    let mut cs: Vec<char> = a.text.chars().collect();
    for _ in 0..1 + rng.below(3) {
        let i = rng.below(cs.len() + 1);
        let j = (i + rng.below(6)).min(cs.len());
        let new = if rng.below(3) == 0 { "" } else { UNUSUAL[rng.below(UNUSUAL.len())] };
        cs.splice(i..j, new.chars());
    }
    cs.into_iter().collect()
}

/// An input as one line that can be read
pub fn quoted(s: &str) -> String {
    crate::diag::visible(&Json::Str(s.to_string()).compact()).into_owned()
}

// ---------------- Python ----------------

/// The generated Python module, run by `python3` in a temporary directory
pub struct Python {
    dir: PathBuf,
    module: String,
    settings: String,
    /// How long an input may take
    limit: Duration,
}

impl Python {
    pub fn new(c: &Checked, g: &crate::grammar::Grammar, v: &crate::grammar::Variants, config: usize, start: &str) -> Result<Python, String> {
        let dir = crate::files::temp_dir("polypact-fuzz").map_err(|e| format!("cannot create a temporary directory: {}", e))?;
        let file = crate::backend::python::generate(c, g, v);
        let list = |xs: Vec<Json>| Json::Array(xs);
        // The number of each feature's value in the configuration
        let mut rest = config;
        let features = crate::backend::feature_strides(c).into_iter().map(|s| {
            let k = rest / s;
            rest %= s;
            Json::Int(k as i64)
        });
        let settings = Json::Object(vec![
            ("start".into(), Json::Str(start.into())),
            ("features".into(), list(features.collect())),
            ("handlers".into(), list(c.handlers.iter().map(|h| Json::Str(h.name.clone())).collect())),
            ("tokens_vary".into(), Json::Bool(c.tokens_vary)),
            ("locales".into(), Json::Bool(!c.locales.is_empty())),
            ("dialects".into(), Json::Bool(crate::grammar::dialects::dialects(c, g, v).is_some())),
            ("repair".into(), Json::Bool(c.repair)),
            ("kept".into(), Json::Bool(!c.kept.is_empty())),
        ]);
        let p = Python { module: file.path.clone(), settings: settings.compact(), limit: Duration::from_secs(20), dir };
        p.write(&file.path, &file.contents)?;
        p.write("polypact_fuzz_driver.py", include_str!("driver.py"))?;
        Ok(p)
    }

    fn write(&self, name: &str, contents: &str) -> Result<(), String> {
        let path = self.dir.join(name);
        crate::files::write(&path, contents).map_err(|e| format!("cannot write {}: {}", path.display(), e))
    }

    /// Run the driver once: what it printed, and why it ended early, if it did
    fn drive(&self, inputs: &[String]) -> Result<(String, Option<String>), String> {
        let lines: String = inputs.iter().map(|s| Json::Str(s.clone()).compact() + "\n").collect();
        self.write("inputs.jsonl", &lines)?;
        let file = |name: &str| std::fs::File::create(self.dir.join(name)).map_err(|e| format!("cannot write {}: {}", name, e));
        // (-I: nothing in the directory, such as a module `json` from a grammar `Json`, hides one of Python)
        let mut child = Command::new("python3")
            .args(["-I", "polypact_fuzz_driver.py", &self.module, "inputs.jsonl", &self.settings])
            .env("POLYPACT_NO_SPEEDUPS", "1")
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(file("out")?)
            .stderr(file("err")?)
            .spawn()
            .map_err(|e| format!("cannot run python3: {}", e))?;
        // It is stuck if it prints nothing for long
        let size = || std::fs::metadata(self.dir.join("out")).map_or(0, |m| m.len());
        let (mut last, mut since) = (0, Instant::now());
        let end = loop {
            if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
                break (!s.success()).then(|| s.to_string());
            }
            if size() != last {
                (last, since) = (size(), Instant::now());
            } else if since.elapsed() > self.limit {
                let _ = child.kill();
                let _ = child.wait();
                break Some(format!("no result after {} s", self.limit.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let read = |name: &str| std::fs::read(Path::new(&self.dir).join(name)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let end = end.map(|why| match read("err").trim_end().lines().last() {
            Some(l) => format!("{}: {}", why, l),
            None => why,
        });
        Ok((read("out"), end))
    }
}

impl Target for Python {
    fn run(&mut self, inputs: &[String]) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = Vec::new();
        while out.len() < inputs.len() {
            let (text, end) = self.drive(&inputs[out.len()..])?;
            let mut cases = split_cases(&text);
            if let Some(why) = end {
                // The input it was at is to blame; go on after it
                let Some(last) = cases.last_mut() else { return Err(format!("the generated parser does not run: {}", why)) };
                *last = format!("crash {}\n", why);
            } else if out.len() + cases.len() != inputs.len() {
                return Err("the driver did not print a result for each input".into());
            }
            out.extend(cases);
        }
        Ok(out)
    }
}

impl Drop for Python {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The output of a driver at its lines `# 0`, `# 1` ...
fn split_cases(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        if l.strip_prefix("# ").is_some_and(|n| n == out.len().to_string()) {
            out.push(String::new());
        } else if let Some(c) = out.last_mut() {
            c.push_str(l);
            c.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests;
