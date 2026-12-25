//! GLR parsers go on after errors as LR parsers do (DESIGN.md §6.8): each spec here has an LR grammar,
//! and is also read as a `#[glr]` one. On wrong inputs both have to find nearly the same errors.

use polypact::conformance::{cases, read_manifest, set_conformance_externs};
use polypact::interp::{Interp, Outcome};
use std::path::Path;

fn interp(name: &str, text: &str) -> Interp {
    let out = polypact::check(name, text);
    let (Some(c), Some((g, v))) = (out.checked, out.grammar) else { panic!("{}: {:?}", name, out.diags.items) };
    let it = Interp::new(c, g, v);
    set_conformance_externs(&it);
    it
}

/// The errors that both parsers find in the wrong inputs of the cross-language test `name`: how many such
/// inputs there are, in how many the errors are at the same places, and all errors of the LR and of the GLR
/// parser. `POLYPACT_SHOW=1` prints the others
fn compare(name: &str) -> (usize, usize, usize, usize) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cross/conformance.manifest");
    let entries = read_manifest(&std::fs::read_to_string(&manifest).unwrap(), manifest.parent().unwrap()).unwrap();
    let e = entries.into_iter().find(|e| e.name == name).unwrap();
    let text = std::fs::read_to_string(&e.path).unwrap();
    let lr = interp(name, &text);
    let glr = interp(name, &text.replacen("\ngrammar ", "\n#[glr]\n#[expect(0)]\ngrammar ", 1));
    assert!(!lr.checked().glr && glr.checked().glr);
    let show = std::env::var_os("POLYPACT_SHOW").is_some();
    let (mut wrong, mut same, mut of_lr, mut of_glr) = (0, 0, 0, 0);
    for case in cases(&e, lr.checked()).unwrap() {
        let [a, b] = [&lr, &glr].map(|it| it.parse(case.config, &case.start, &case.input, 0).unwrap());
        assert_eq!(a.errors.is_empty(), b.errors.is_empty(), "{}: {}", name, case.input);
        if a.errors.is_empty() {
            assert_eq!(a.value.map(|v| lr.to_sexp(&v)), b.value.map(|v| glr.to_sexp(&v)));
            continue;
        }
        // (What actions report comes last in a GLR parser)
        let places = |o: &Outcome| {
            let mut out: Vec<usize> = o.errors.iter().map(|e| e.loc.start.offset).collect();
            out.sort();
            out
        };
        wrong += 1;
        of_lr += a.errors.len();
        of_glr += b.errors.len();
        if places(&a) == places(&b) {
            same += 1;
        } else if show {
            println!("---- {}\nLR  {:?}", case.input, a.value.map(|v| lr.to_sexp(&v)));
            a.errors.iter().for_each(|e| println!("    {}", e));
            println!("GLR {:?}", b.value.map(|v| glr.to_sexp(&v)));
            b.errors.iter().for_each(|e| println!("    {}", e));
        }
    }
    (wrong, same, of_lr, of_glr)
}

/// A traced parse is the same parse, for every GLR parser of the cross-language tests
#[test]
fn traces() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cross/conformance.manifest");
    let entries = read_manifest(&std::fs::read_to_string(&manifest).unwrap(), manifest.parent().unwrap()).unwrap();
    let (mut accepted, mut rejected, mut seen) = (0, 0, std::collections::BTreeSet::new());
    for e in entries {
        let text = std::fs::read_to_string(&e.path).unwrap();
        if !text.contains("\n#[glr]") {
            continue;
        }
        let it = interp(&e.name, &text);
        for case in cases(&e, it.checked()).unwrap() {
            // (Long ones take a while to print)
            if case.input.len() > 2000 {
                continue;
            }
            let p = it.parse(case.config, &case.start, &case.input, 0).unwrap();
            let mut out = String::new();
            let ok = it.trace_errors(case.config, &case.start, &case.input, false, 0, &mut out).unwrap();
            assert_eq!(ok, p.ok(), "{}: {}\n{}", e.name, case.input, out);
            match &p.value {
                Some(v) => assert!(out.contains(&format!("\naccept  {}\n", it.to_sexp(v))), "{}: {}\n{}", e.name, case.input, out),
                None => assert!(out.contains("\nreject  ") || out.contains("\nstop    "), "{}: {}\n{}", e.name, case.input, out),
            }
            seen.extend(out.lines().filter(|l| !l.starts_with(' ')).map(|l| l.split(' ').next().unwrap().to_string()));
            *(if ok { &mut accepted } else { &mut rejected }) += 1;
        }
    }
    println!("{} accepted, {} rejected: {:?}", accepted, rejected, seen);
    assert!(accepted > 50 && rejected > 50);
    for step in ["choose", "drop", "error", "insert", "join", "merge", "recover", "repair", "skip", "tie"] {
        assert!(seen.contains(step), "{}", step);
    }
}

#[test]
fn as_lr() {
    // With `error`, with it and `#[repair]`, with neither. In how many of 100 inputs the errors have to be the
    // same. (repair_fails has many actions that fail. In an LR parser this can lead to `error`.
    // On input of another dialect, a GLR parser reports every production that the features leave out)
    for (name, least) in [("recover", 100), ("repair", 99), ("repair_fails", 85), ("calc", 98), ("c_pp", 98), ("pact", 99), ("dialects", 97), ("params", 99), ("shapes", 99)] {
        let (wrong, same, of_lr, of_glr) = compare(name);
        println!("{}: {} wrong inputs, {} with the same errors, {} errors in LR, {} in GLR", name, wrong, same, of_lr, of_glr);
        assert!(wrong > 100 && same * 100 >= wrong * least, "{}: only {} of {} are the same", name, same, wrong);
        assert!(of_glr * 10 <= of_lr * 11, "{}: {} errors instead of {}", name, of_glr, of_lr);
    }
}
