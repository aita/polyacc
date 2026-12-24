//! Random programs in generated parsers: what their actions compute, report and call is what the
//! interpreter does. For the backends that print the lowered code (`polyacc::emit`), as they print it
//! and with every value in a variable (`POLYACC_NEST=0`).
//!
//! `POLYACC_SEEDS=100` runs more of them (seeds 1 to 100).

use polyacc::interp::{Interp, Level, Val};
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::process::Command;
use std::rc::Rc;

mod common;
use common::{have, Run as _, SANITIZE};
#[path = "../src/lower/random.rs"]
mod random;

/// What a run shows: for each input the calls of the externs, the value, the errors and the reports.
/// None: it is not a right program (patterns that nothing reaches are errors)
fn interpret(src: &str) -> Option<String> {
    let checked = polyacc::check("random.polyacc", src);
    let (Some(c), Some((g, v))) = (checked.checked, checked.grammar) else { return None };
    let it = Interp::new(c, g, v);
    let log = Rc::new(RefCell::new(String::new()));
    let calls = Rc::new(Cell::new(0));
    for name in ["note", "note_int", "note_str", "note_bool"] {
        let (log, calls) = (log.clone(), calls.clone());
        let f = move |a: &[Val]| {
            calls.set(calls.get() + 1);
            let n = calls.get();
            let _ = match &a[0] {
                Val::Str(s) => writeln!(log.borrow_mut(), "{} {}", name, s),
                Val::Int(n) => writeln!(log.borrow_mut(), "{} {}", name, n),
                x => writeln!(log.borrow_mut(), "{} {}", name, matches!(x, Val::Bool(true))),
            };
            if n % 19 == 0 || n > 5000 {
                return Err(format!("note {} fails", n));
            }
            Ok(if name == "note" { Val::Unit } else { a[0].clone() })
        };
        it.set_extern(name, Box::new(f));
    }
    let mut out = String::new();
    for (k, input) in random::INPUTS.iter().enumerate() {
        if k == 8 {
            it.set_level("plain", Level::None).unwrap();
            it.set_level("RN01", Level::Warning).unwrap();
        }
        let r = it.try_parse(0, "main", input).unwrap();
        // The calls first: C prints them at once
        out.push_str(&log.borrow_mut().split_off(0));
        let _ = writeln!(out, "# {}\n{}", input, r.value.map_or("-".into(), |v| it.to_sexp(&v)));
        for e in &r.errors {
            let _ = writeln!(out, "error {}", it.error_sexp(e));
        }
        for d in &r.diagnostics {
            let what = d.diagnostic.as_ref().map_or("-".into(), |d| it.to_sexp(d));
            let _ = writeln!(out, "report {} {}:{} {} {}", d.level, d.loc.start.line, d.loc.start.col, d.message, what);
        }
    }
    Some(out)
}

const C_MAIN: &str = r##"#include "random.h"
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

static int calls;
static char message[64];
static const char *next(void) {
    if (++calls % 19 != 0 && calls <= 5000) return NULL;
    snprintf(message, sizeof message, "note %d fails", calls);
    return message;
}
static const char *note(void *ctx, RandomArena *a, int64_t x, char *out) {
    (void)ctx, (void)a;
    printf("note %" PRId64 "\n", x);
    *out = 0;
    return next();
}
static const char *note_int(void *ctx, RandomArena *a, int64_t x, int64_t *out) {
    (void)ctx, (void)a;
    printf("note_int %" PRId64 "\n", x);
    *out = x;
    return next();
}
static const char *note_str(void *ctx, RandomArena *a, const char *x, const char **out) {
    (void)ctx, (void)a;
    printf("note_str %s\n", x);
    *out = x;
    return next();
}
static const char *note_bool(void *ctx, RandomArena *a, bool x, bool *out) {
    (void)ctx, (void)a;
    printf("note_bool %s\n", x ? "true" : "false");
    *out = x;
    return next();
}

int main(void) {
    static const char *const inputs[] = {INPUTS};
    static const RandomExterns externs = {.note = note, .note_int = note_int, .note_str = note_str, .note_bool = note_bool};
    RandomLevels levels = {0};
    for (size_t k = 0; k < sizeof inputs / sizeof *inputs; k++) {
        if (k == 8) {
            random_levels_set(&levels, "plain", RANDOM_LEVEL_NONE);
            random_levels_set(&levels, "RN01", RANDOM_LEVEL_WARNING);
        }
        RandomArena *a = random_arena_new();
        RandomMainResult r = random_try_parse_main(a, inputs[k], strlen(inputs[k]), &externs, &levels);
        printf("# %s\n%s\n", inputs[k], r.accepted ? random_sexp_start_main(a, r.value) : "-");
        for (size_t i = 0; i < r.errors.len; i++) printf("error %s\n", random_sexp_syntax_error(a, r.errors.items[i]));
        for (size_t i = 0; i < r.diagnostics.len; i++) {
            const RandomReport *d = &r.diagnostics.items[i];
            printf("report %s %d:%d %s %s\n", random_level_name(d->level), (int)d->loc.start.line, (int)d->loc.start.col, d->message,
                   d->diagnostic ? random_sexp_diagnostic(a, d->diagnostic) : "-");
        }
        random_arena_free(a);
    }
    return 0;
}
"##;

#[test]
fn c() {
    if !have("c") {
        return;
    }
    let mut seeds = common::seeds();
    if seeds == (1..=1) {
        seeds = 1..=4;
    }
    let mut good = 0;
    for seed in seeds {
        let src = random::plain_spec(seed);
        // Deep recursion takes the stack of the interpreter
        let want = std::thread::scope(|s| std::thread::Builder::new().stack_size(1 << 28).spawn_scoped(s, || interpret(&src)).unwrap().join().unwrap());
        let Some(want) = want else { continue };
        // Strings in C end at a NUL, and only this gives one
        if src.contains("char_of(") {
            continue;
        }
        good += 1;
        let dir = polyacc::files::temp_dir(&format!("polyacc-random-{}-{}", std::process::id(), seed)).unwrap();
        std::fs::write(dir.join("random.polyacc"), &src).unwrap();
        std::fs::write(dir.join("main.c"), C_MAIN.replace("INPUTS", &random::INPUTS.map(|s| format!("{:?}", s)).join(", "))).unwrap();
        for nest in ["1", "0"] {
            let mut polyacc = Command::new(env!("CARGO_BIN_EXE_polyacc"));
            let r = polyacc.args(["build", "random.polyacc", "--target", "c", "-o", "."]).env("POLYACC_NEST", nest).current_dir(&dir).run();
            assert!(r.status.success(), "seed {}: {}", seed, String::from_utf8_lossy(&r.stderr));
            let mut gcc = Command::new("gcc");
            // (Such programs compare variables with themselves, and more of the kind)
            gcc.args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-Wno-tautological-compare", "-Wno-xor-used-as-pow", "-Wno-type-limits", "-pedantic", "main.c", "random.c", "-o", "random"]);
            if have("c-sanitizers") {
                gcc.args(SANITIZE);
            }
            let r = gcc.current_dir(&dir).run();
            assert!(r.status.success(), "seed {} in {}:\n{}", seed, dir.display(), String::from_utf8_lossy(&r.stderr));
            let r = Command::new(dir.join("random")).current_dir(&dir).run();
            let got = String::from_utf8_lossy(&r.stdout);
            assert!(r.status.success(), "seed {} in {}:\n{}", seed, dir.display(), String::from_utf8_lossy(&r.stderr));
            let k = want.lines().zip(got.lines()).position(|(a, b)| a != b);
            assert!(want == got, "seed {} (POLYACC_NEST={}) in {}: line {:?}", seed, nest, dir.display(), k.map(|k| (want.lines().nth(k), got.lines().nth(k))));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(good > 0, "none of the programs is right");
}
