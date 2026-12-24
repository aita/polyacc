//! Helpers shared by the integration tests: which tools there are, running and building programs
//! side by side within limits, and the Python extensions.

// Each test program uses some of these
#![allow(dead_code)]

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// The specs in these directories of the repository, sorted. A file without a `start` is a part that
/// others import, such as examples/c/c_checks.polypact
pub fn specs(dirs: &[&str]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(d)).unwrap().map(|e| e.unwrap().path()))
        .filter(|p| p.extension().is_some_and(|e| e == "polypact"))
        .filter(|p| std::fs::read_to_string(p).unwrap().lines().any(|l| l.starts_with("start ")))
        .collect();
    out.sort();
    out
}

// ---------------- Tools ----------------

/// What some tests need, by the name that `POLYPACT_REQUIRE` takes, and what is lost without it
pub const TOOLS: &[(&str, &str)] = &[
    ("python", "the Python parsers"),
    ("cython", "the Python parsers with their compiled extension"),
    ("mypy", "type-checking the Python parsers"),
    ("go", "the Go parsers"),
    ("rust", "the Rust parsers"),
    ("c", "the C parsers"),
    ("c-sanitizers", "memory-safety checks of the C parsers (they run without)"),
    ("cpp", "the C++ parsers"),
    ("cpp-sanitizers", "memory-safety checks of the C++ parsers (they run without)"),
    ("ocaml", "the OCaml parsers"),
    ("ts", "the TypeScript parsers"),
    ("java", "the Java parsers"),
    ("lean", "the proofs about Pact, and polypact against their model"),
];

pub const SANITIZE: [&str; 2] = ["-fsanitize=address,undefined", "-fno-sanitize-recover=all"];

/// The C++ compiler: `CXX`, or g++
pub fn cxx() -> String {
    std::env::var("CXX").unwrap_or_else(|_| "g++".to_string())
}

/// The output of a command that says its version; None if it does not run
fn version(cmd: &str) -> Option<String> {
    static FOUND: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let mut found = FOUND.get_or_init(Default::default).lock().unwrap();
    found
        .entry(cmd.to_string())
        .or_insert_with(|| {
            let arg = match cmd {
                "go" => "version",
                "ocamlopt" | "java" | "javac" => "-version",
                _ => "--version",
            };
            let o = Command::new(cmd).arg(arg).output().ok().filter(|o| o.status.success())?;
            Some(format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
        })
        .clone()
}

/// Whether the compiler can link and run a program with the sanitizers (clang may lack the runtimes)
fn sanitizers(compiler: &str) -> bool {
    let dir = std::env::temp_dir().join(format!("polypact-sanitizers-{}-{}", std::process::id(), compiler.replace('/', "_")));
    let _ = std::fs::create_dir_all(&dir);
    let ok = |c: &mut Command| c.current_dir(&dir).output().is_ok_and(|o| o.status.success());
    std::fs::write(dir.join("p.c"), "int main(void) { return 0; }\n").unwrap();
    let r = ok(Command::new(compiler).args(SANITIZE).args(["-x", if compiler == "gcc" { "c" } else { "c++" }, "p.c", "-o", "p"])) && ok(&mut Command::new(dir.join("p")));
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// What is missing for `tool`, if anything
pub fn missing(tool: &str) -> Option<String> {
    let lacks = |cmds: &[&str]| cmds.iter().find(|c| version(c).is_none()).map(|c| format!("{} not found", c));
    match tool {
        "python" => lacks(&["python3"]),
        "cython" => lacks(&["python3", "cc"]).or_else(|| cython().is_none().then(|| "Cython or setuptools not found".to_string())),
        "mypy" => lacks(&["python3", "mypy"]),
        "go" => lacks(&["go"]),
        "rust" => lacks(&["rustc"]),
        "c" => lacks(&["gcc"]),
        "cpp" => lacks(&[&cxx()]),
        "c-sanitizers" => lacks(&["gcc"]).or_else(|| (!sanitizers("gcc")).then(|| "gcc cannot build with the sanitizers".to_string())),
        "cpp-sanitizers" => lacks(&[&cxx()]).or_else(|| (!sanitizers(&cxx())).then(|| format!("{} cannot build with the sanitizers", cxx()))),
        "ocaml" => lacks(&["ocamlopt"]),
        "ts" => lacks(&["node", "tsc"]),
        "java" => lacks(&["javac", "java"]),
        "lean" => lacks(&["lake"]),
        _ => panic!("no such tool: {}", tool),
    }
}

/// Whether `POLYPACT_REQUIRE` (`all`, or names from `TOOLS` separated by commas) lists `tool`
pub fn required(tool: &str) -> bool {
    let Ok(list) = std::env::var("POLYPACT_REQUIRE") else { return false };
    let names: Vec<&str> = list.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
    for n in &names {
        let known = TOOLS.iter().map(|t| t.0).collect::<Vec<_>>();
        assert!(*n == "all" || known.contains(n), "POLYPACT_REQUIRE: unknown name `{}` (all, {})", n, known.join(", "));
    }
    names.iter().any(|n| *n == "all" || *n == tool)
}

/// The type of the values of a start rule in C, as a generated header has it: from the declaration of the
/// function that starts so, `bool calc_parse_program(`, which has the parameter `T *value`
pub fn c_value_type(header: &str, function: &str) -> String {
    let decl = header.lines().find(|l| l.starts_with(function)).unwrap_or_else(|| panic!("no `{}`", function));
    decl.split("*opts, ").nth(1).unwrap().split("value,").next().unwrap().strip_suffix('*').unwrap().trim_end().to_string()
}

/// Whether the tests can use `tool` (a name in `TOOLS`). If not, what needs it is to be skipped,
/// which standard error says once; or the test fails here, if `POLYPACT_REQUIRE` lists it.
pub fn have(tool: &str) -> bool {
    // `POLYPACT_ONLY=rust,go`: just these, for work on one backend
    if std::env::var("POLYPACT_ONLY").is_ok_and(|only| !only.split(',').any(|t| t == tool)) {
        return false;
    }
    static KNOWN: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let lost = {
        // (a panic in here must not poison the lock for the other tests)
        let mut known = KNOWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        known
            .entry(tool.to_string())
            .or_insert_with(|| {
                let lost = missing(tool);
                if let Some(why) = &lost {
                    say(&format!("skipping {}: {}", describe(tool), why));
                }
                lost
            })
            .clone()
    };
    if let Some(why) = &lost {
        assert!(!required(tool), "{}, and POLYPACT_REQUIRE lists `{}`", why, tool);
    }
    lost.is_none()
}

pub fn describe(tool: &str) -> &'static str {
    TOOLS.iter().find(|t| t.0 == tool).unwrap().1
}

/// Print to standard error even while the test harness captures the output of the tests.
pub fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "\npolypact tests: {}", line);
}

// ---------------- Running programs ----------------

/// Places among the programs (compilers, mostly) run at a time: at most 4, and no more than there
/// are CPUs, however many tests run in parallel
pub struct Slot(usize);

struct Slots {
    free: usize,
    /// Waiting programs are served in order, so one that needs several places gets its turn
    next: u64,
    serving: u64,
}

static SLOTS: Mutex<Option<Slots>> = Mutex::new(None);
static FREED: Condvar = Condvar::new();

fn places() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).min(4)
}

/// Wait for `n` places. Hold one `Slot` at a time.
fn slot(n: usize) -> Slot {
    let n = n.min(places());
    let mut slots = SLOTS.lock().unwrap();
    let s = slots.get_or_insert_with(|| Slots { free: places(), next: 0, serving: 0 });
    let ticket = s.next;
    s.next += 1;
    loop {
        let s = slots.as_mut().unwrap();
        if s.serving == ticket && s.free >= n {
            s.serving += 1;
            s.free -= n;
            FREED.notify_all();
            return Slot(n);
        }
        slots = FREED.wait(slots).unwrap();
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(s) = SLOTS.lock().unwrap().as_mut() {
            s.free += self.0;
        }
        FREED.notify_all();
    }
}

pub trait Run {
    /// `output()` in a slot, panicking if the program does not start. With `POLYPACT_TIMES` set, the time
    /// goes to standard error.
    fn run(&mut self) -> Output {
        self.run_as(1)
    }

    /// The same for a program that needs the memory of n (a place is about 1.5 GB)
    fn run_as(&mut self, n: usize) -> Output;
}

impl Run for Command {
    fn run_as(&mut self, n: usize) -> Output {
        let _slot = slot(n);
        let t = std::time::Instant::now();
        let r = self.output().unwrap_or_else(|e| panic!("cannot run {:?}: {}", self.get_program(), e));
        if std::env::var_os("POLYPACT_TIMES").is_some() {
            let dir = self.get_current_dir().and_then(|d| d.file_name()).unwrap_or_default();
            let args: Vec<_> = self.get_args().map(|a| a.to_string_lossy()).collect();
            let line: String = args.join(" ").chars().take(60).collect();
            say(&format!("time {:.1} {} {} {}", t.elapsed().as_secs_f64(), dir.to_string_lossy(), Path::new(self.get_program()).file_name().unwrap().to_string_lossy(), line));
        }
        r
    }
}

/// A directory with `files` (path, contents), in which `commands` have run successfully. It is kept in
/// the target directory for as long as the files, the commands and the versions of the programs stay
/// the same, so a test that did not change does not compile its programs again. `name` is that of the
/// test: the directory replaces its former ones.
pub fn build(name: &str, files: &[(&str, &str)], commands: &[Vec<&str>]) -> PathBuf {
    let mut h = DefaultHasher::new();
    let versions: Vec<_> = commands.iter().map(|c| version(c[0])).collect();
    (files, commands, versions).hash(&mut h);
    let all = Path::new(env!("CARGO_TARGET_TMPDIR")).join("built");
    let dir = all.join(format!("{}-{:016x}", name, h.finish()));
    if dir.exists() {
        return dir;
    }
    std::fs::create_dir_all(&all).unwrap();
    for e in std::fs::read_dir(&all).unwrap().flatten() {
        let old = e.file_name().to_string_lossy().strip_prefix(&format!("{}-", name)).is_some_and(|x| x.len() == 16);
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    // Built elsewhere and moved into place, so that what is there is complete
    let tmp = all.join(format!("{}-tmp{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    for (path, text) in files {
        let path = tmp.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    // C++ with the sanitizers takes the most memory: 2 GB for the C grammar, whose source has 2.8 MB
    let size: usize = files.iter().map(|f| f.1.len()).sum();
    for c in commands {
        let places = if c.contains(&SANITIZE[0]) && files.iter().any(|f| f.0.ends_with(".cpp")) { size.div_ceil(2_000_000) } else { 1 };
        let r = Command::new(c[0]).args(&c[1..]).current_dir(&tmp).run_as(places);
        assert!(r.status.success(), "{}: {} failed:\n{}{}", name, c[0], String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
    }
    if std::fs::rename(&tmp, &dir).is_err() {
        // Another test program was faster
        let _ = std::fs::remove_dir_all(&tmp);
    }
    dir
}

/// The JVM's standard error without the line it prints when JAVA_TOOL_OPTIONS is set (anything
/// else is unchanged)
pub fn java_stderr(err: &[u8]) -> String {
    String::from_utf8_lossy(err).lines().filter(|l| !l.starts_with("Picked up ")).collect::<Vec<_>>().join("\n")
}

// ---------------- Python extensions ----------------

/// The versions of Python and Cython, or None if Cython or setuptools is missing
fn cython() -> Option<&'static str> {
    static FOUND: OnceLock<Option<String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let r = Command::new("python3").args(["-c", "import Cython, Cython.Build.Cythonize, setuptools, sys; print(sys.version, Cython.__version__)"]).output();
            r.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        })
        .as_deref()
}

/// The extension module of a spec (`polypact build --cython`), built with Cython: the path of the built
/// file, or None if a tool is missing. A build takes seconds (half a minute for the C and C++ grammars), so it
/// is kept in the target directory and shared by the tests, for as long as the generated source and the
/// tools are the same.
pub fn extension(spec: &Path) -> Option<PathBuf> {
    static BUILT: OnceLock<Mutex<HashMap<PathBuf, Arc<OnceLock<PathBuf>>>>> = OnceLock::new();
    if !have("cython") {
        return None;
    }
    let tools = cython();
    let src = std::fs::read_to_string(spec).unwrap();
    let pyx = polypact::compile_python_cython(&spec.to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let mut h = DefaultHasher::new();
    (tools, &pyx.contents).hash(&mut h);
    let module = pyx.path.trim_end_matches(".pyx").to_string();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{:016x}", module, h.finish()));
    let cell = BUILT.get_or_init(Default::default).lock().unwrap().entry(dir.clone()).or_default().clone();
    let find = |dir: &Path| {
        std::fs::read_dir(dir).ok()?.map(|e| e.unwrap().path()).find(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.starts_with(&format!("{}.", module)) && (name.ends_with(".so") || name.ends_with(".pyd"))
        })
    };
    let built = cell.get_or_init(|| {
        if let Some(so) = find(&dir) {
            return so;
        }
        // Drop the builds of older versions
        for e in std::fs::read_dir(env!("CARGO_TARGET_TMPDIR")).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if name.strip_prefix(&format!("{}-", module)).is_some_and(|x| x.len() == 16) {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
        // Built elsewhere and moved into place: another test program may be building the same
        let tmp = dir.with_extension(std::process::id().to_string());
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join(&pyx.path), &pyx.contents).unwrap();
        let r = Command::new("python3").args(["-m", "Cython.Build.Cythonize", "-i", "-3", "-q", &pyx.path]).env("CFLAGS", "-O1 -g0").current_dir(&tmp).run();
        assert!(r.status.success(), "cythonize {}:\n{}{}", pyx.path, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        let _ = std::fs::rename(&tmp, &dir);
        let _ = std::fs::remove_dir_all(&tmp);
        find(&dir).expect("cythonize wrote no extension module")
    });
    Some(built.clone())
}

/// Put the extension of `spec` beside the module in `dir`, check that the module uses it, and compare
/// the API of its classes with that of the dataclasses (tests/python/test_typed.py). False if it cannot be built.
pub fn install_extension(spec: &Path, module: &str, dir: &Path) -> bool {
    let Some(so) = extension(spec) else { return false };
    std::fs::copy(&so, dir.join(so.file_name().unwrap())).unwrap();
    let check = format!("import {} as m; assert m._SPEEDUPS is not None, 'the extension is not loaded'", module);
    let r = Command::new("python3").args(["-W", "error", "-c", &check]).current_dir(dir).run();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/test_typed.py");
    let r = Command::new("python3").arg(api).arg(module).env("PYTHONPATH", dir).current_dir(dir).run();
    assert!(r.status.success(), "the compiled classes of {} differ from the dataclasses:\n{}{}", module, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    true
}

/// The seeds of the generated sentences: 1, or those that `POLYPACT_SEEDS` gives, as `20` (from 1)
/// or `21..40`, for a longer run
pub fn seeds() -> std::ops::RangeInclusive<u64> {
    let Ok(s) = std::env::var("POLYPACT_SEEDS") else { return 1..=1 };
    let (a, b) = s.split_once("..").unwrap_or(("1", &s));
    match (a.trim().parse(), b.trim().parse()) {
        (Ok(a), Ok(b)) if a <= b => a..=b,
        _ => panic!("POLYPACT_SEEDS takes a number of seeds or a range of them (`21..40`), not `{}`", s),
    }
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

/// The syntax tree of a spec without locations, if it has no syntax errors
pub fn ast(src: &str) -> Option<String> {
    let mut diags = polypact::diag::Diagnostics::new();
    let toks = polypact::lexer::lex(src, &mut diags);
    let spec = polypact::parser::parse_part(toks, &mut diags)?;
    if diags.has_errors() {
        return None;
    }
    Some(strip_spans(&format!("{:?}", spec)))
}

/// A small deterministic generator (xorshift64*)
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}
