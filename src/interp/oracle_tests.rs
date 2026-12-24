//! The machine and the oracle agree: on random programs, in which externs record their calls, so
//! that a difference in the order of evaluation shows, and on all cases of tests/cross.

use super::machine::nested::POLICIES;
use super::{cross_case, ExternFn, Interp, Json, Val};
use crate::ir::code::IntModel;
use crate::lower::random;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;

/// The seeds, or those that `POLYPACT_SEEDS` gives, as in tests/common
fn seeds(n: u64) -> std::ops::RangeInclusive<u64> {
    let Ok(s) = std::env::var("POLYPACT_SEEDS") else { return 1..=n };
    let (a, b) = s.split_once("..").unwrap_or(("1", &s));
    a.parse().unwrap()..=b.parse().unwrap()
}

/// The oracle takes the stack of the host for each call
fn with_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(1 << 30).spawn(f).unwrap().join().unwrap_or_else(|e| std::panic::resume_unwind(e))
}

/// How to run the actions
#[derive(Clone, Copy)]
enum How {
    Oracle,
    Machine(IntModel),
    /// As `POLICIES[_]` of `machine::nested` prints them
    Nested(usize),
}

const MACHINE: How = How::Machine(IntModel::Wrap64);

fn load(src: &str, how: How) -> Result<Interp, String> {
    load_as("t.polypact", src, how)
}

fn load_as(name: &str, src: &str, how: How) -> Result<Interp, String> {
    let out = crate::check(name, src);
    let (Some(c), Some((g, v))) = (out.checked, out.grammar) else {
        let errors = out.diags.items.iter().filter(|d| d.severity == crate::diag::Severity::Error);
        return Err(errors.map(|d| crate::diag::render(&out.file, d)).collect());
    };
    let it = Interp::new(c, g, v);
    match how {
        How::Oracle => it.use_oracle(),
        How::Machine(int) => it.m.int63.set(int == IntModel::Checked63),
        How::Nested(k) => {
            let policy = &POLICIES[k].1;
            it.m.nested.set(Some(policy));
            it.m.int63.set(policy.int == IntModel::Checked63);
        }
    }
    Ok(it)
}

/// Everything that a run of the program shows: values with their locations, errors, reports,
/// states, and the calls of the externs and `trace` in their order
fn observe(src: &str, how: How) -> Result<String, String> {
    let it = load(src, how)?;
    let log = Rc::new(RefCell::new(String::new()));
    let calls = Rc::new(RefCell::new(0));
    for name in ["note", "note_int", "note_str", "note_bool"] {
        let (log, calls) = (log.clone(), calls.clone());
        let f: ExternFn = Box::new(move |a: &[Val]| {
            let n = { *calls.borrow_mut() += 1; *calls.borrow() };
            let _ = writeln!(log.borrow_mut(), "{} {:?}", name, a[0]);
            if n % 19 == 0 || n > 5000 {
                return Err(format!("note {} fails", n));
            }
            Ok(if name == "note" { Val::Unit } else { a[0].clone() })
        });
        it.set_extern(name, f);
    }
    let mut out = String::new();
    for (k, input) in random::INPUTS.iter().enumerate() {
        if k == 8 {
            it.set_level("plain", super::Level::None).unwrap();
            it.set_level("RN01", super::Level::Warning).unwrap();
        }
        *it.m.log.borrow_mut() = Some(vec![]);
        let r = it.parse(0, "main", input, 0).unwrap();
        let _ = writeln!(out, "# {}\n{}", input, r.value.map_or("-".into(), |v| it.to_json(&v, true).compact()));
        for e in &r.errors {
            let _ = writeln!(out, "error {}", it.error_sexp(e));
        }
        for d in &r.diagnostics {
            let d_ = d.diagnostic.as_ref().map_or(Json::Null, |d| it.to_json(d, true));
            let _ = writeln!(out, "report {} {} {} {}", d.level, d.loc, d.message, d_.compact());
        }
        for s in &r.states {
            let _ = writeln!(out, "state {}", it.to_json(s, true).compact());
        }
        let _ = writeln!(out, "{}{}", log.borrow_mut().split_off(0), it.m.log.borrow_mut().take().unwrap().join("\n"));
    }
    Ok(out)
}

fn difference(a: &str, b: &str) -> String {
    let k = a.lines().zip(b.lines()).position(|(a, b)| a != b).unwrap_or(a.lines().count().min(b.lines().count()));
    let part = |s: &str| s.lines().skip(k.saturating_sub(4)).take(7).collect::<Vec<_>>().join("\n");
    format!("wanted:\n{}\ngot:\n{}", part(a), part(b))
}

#[test]
fn random_programs() {
    with_stack(|| {
        let (mut n, mut good, mut lines) = (0, 0, 0);
        let mut why = String::new();
        for seed in seeds(150) {
            let src = random::spec(seed);
            n += 1;
            match observe(&src, How::Oracle) {
                // Not every program is one: patterns that nothing reaches are errors
                Err(e) => why = format!("seed {}: {}", seed, e),
                Ok(want) => {
                    good += 1;
                    lines += want.lines().count();
                    let got = observe(&src, MACHINE).unwrap();
                    assert!(want == got, "seed {}: {}\n{}", seed, difference(&want, &got), src);
                }
            }
        }
        assert!(good * 10 > n * 7, "only {} of {} programs are right; the last wrong one is\n{}", good, n, why);
        assert!(lines > good * 20, "the programs do not do much: {} lines of {}", lines, good);
    });
}

/// What `crate::emit` makes of the code for each policy does the same, effects in the same order
#[test]
fn nested_random_programs() {
    with_stack(|| {
        for seed in seeds(60) {
            let src = random::spec(seed);
            let Ok(wrap) = observe(&src, MACHINE) else { continue };
            let checked = observe(&src, How::Machine(IntModel::Checked63)).unwrap();
            for (k, (name, policy)) in POLICIES.iter().enumerate() {
                let want = if policy.int == IntModel::Checked63 { &checked } else { &wrap };
                let got = observe(&src, How::Nested(k)).unwrap();
                assert!(*want == got, "seed {}, {}: {}\n{}", seed, name, difference(want, &got), src);
            }
        }
    });
}

/// Every case of the cross-language tests, those with effects included, whatever they expect
#[test]
fn cross_cases() {
    with_stack(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cross");
        let manifest = std::fs::read_to_string(dir.join("conformance.manifest")).unwrap();
        let entries = crate::conformance::read_manifest(&manifest, &dir).unwrap();
        assert!(entries.len() > 20);
        for e in &entries {
            let src = std::fs::read_to_string(&e.path).unwrap();
            let its = [How::Oracle, MACHINE].map(|how| load_as(e.path.to_str().unwrap(), &src, how).unwrap());
            its.iter().for_each(crate::conformance::set_conformance_externs);
            for (i, c) in crate::conformance::cases(e, its[0].checked()).unwrap().iter().enumerate() {
                let [want, got] = its.each_ref().map(|it| {
                    it.reset_states();
                    e.init.iter().filter(|_| c.init).for_each(|s| it.init(s).unwrap());
                    let mut out = String::new();
                    cross_case(it, i, &c.start, c.config, &c.input, &mut out);
                    out
                });
                assert!(want == got, "{} case {}: {:?}\n{}", e.name, i, c.input, difference(&want, &got));
            }
        }
    });
}

/// The recursion of a Pact function takes no stack of the host: 300,000 calls deep in a thread of
/// 512 KiB
#[test]
fn deep_recursion() {
    let src = "grammar T\ntoken W(string) = /[a-z]+/\nstart main\nfn count(xs: List<string>, n: int) -> int = match xs with [] -> n | [_, ..r] -> 1 + count(r, n)\nrule main = | w=W -> count(chars(w), 5)\n";
    let run = move || {
        let it = load(src, MACHINE).unwrap();
        let v = it.parse(0, "main", &"a".repeat(300_000), 1).unwrap().into_result().unwrap();
        assert_eq!(it.to_sexp(&v), "300005");
    };
    std::thread::Builder::new().stack_size(512 << 10).spawn(run).unwrap().join().unwrap();
}
