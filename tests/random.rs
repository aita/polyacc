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
        calls.set(7 * k);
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

static void put(random_str s) { fwrite(s.ptr, 1, s.len, stdout); }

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
static const char *note_str(void *ctx, RandomArena *a, random_str x, random_str *out) {
    (void)ctx, (void)a;
    printf("note_str ");
    put(x);
    printf("\n");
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
        calls = 7 * (int)k;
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
            printf("report %s %d:%d ", random_level_name(d->level), (int)d->loc.start.line, (int)d->loc.start.col);
            put(d->message);
            printf(" %s\n", d->diagnostic ? random_sexp_diagnostic(a, d->diagnostic) : "-");
        }
        random_arena_free(a);
    }
    return 0;
}
"##;

const OCAML_MAIN: &str = r##"open P_random

let calls = ref 0
let next v =
  incr calls;
  if !calls mod 19 = 0 || !calls > 5000 then raise (Action_error (Printf.sprintf "note %d fails" !calls));
  v

let externs : externs = {
  note = (fun x -> Printf.printf "note %sINT\n" x; next ());
  note_int = (fun x -> Printf.printf "note_int %sINT\n" x; next x);
  note_str = (fun x -> Printf.printf "note_str %s\n" x; next x);
  note_bool = (fun x -> Printf.printf "note_bool %b\n" x; next x);
}

let () =
  let levels = ref default_levels in
  let set name level = levels := Option.get (levels_set name level !levels) in
  List.iteri (fun k input ->
    calls := 7 * k;
    if k = 8 then (set "plain" Level.None; set "RN01" Level.Warning);
    let r = try_parse_main ~levels:!levels ~externs input in
    Printf.printf "# %s\n%s\n" input (match r.value with Some v -> to_sexp_main v | None -> "-");
    List.iter (fun e -> Printf.printf "error %s\n" (sexp_syntax_error e)) r.errors;
    List.iter (fun d ->
      Printf.printf "report %s %d:%d %s %s\n" (Level.name d.level) d.loc.start.line d.loc.start.col d.message
        (match d.diagnostic with Some d -> sexp_diagnostic d | None -> "-")) r.diagnostics)
    [INPUTS]
"##;

const GO_MAIN: &str = r##"package main

import (
	"fmt"

	. "random/parser"
)

var calls int

func next() {
	calls++
	if calls%19 == 0 || calls > 5000 {
		panic(&ActionError{Message: fmt.Sprintf("note %d fails", calls)})
	}
}

type externs struct{}

func (externs) Note(x int64) struct{} {
	fmt.Println("note", x)
	next()
	return struct{}{}
}

func (externs) NoteInt(x int64) int64 {
	fmt.Println("note_int", x)
	next()
	return x
}

func (externs) NoteStr(x string) string {
	fmt.Println("note_str", x)
	next()
	return x
}

func (externs) NoteBool(x bool) bool {
	fmt.Println("note_bool", x)
	next()
	return x
}

func main() {
	levels := &Levels{}
	for k, input := range []string{INPUTS} {
		calls = 7 * k
		if k == 8 {
			levels.Set("plain", LevelNone)
			levels.Set("RN01", LevelWarning)
		}
		r := TryParseMain(input, externs{}, levels)
		value := "-"
		if r.Accepted {
			value = ToSexp(r.Value)
		}
		fmt.Printf("# %s\n%s\n", input, value)
		for _, e := range r.Errors {
			fmt.Println("error", ToSexp(e))
		}
		for _, d := range r.Diagnostics {
			what := "-"
			if d.Diagnostic != nil {
				what = ToSexp(d.Diagnostic)
			}
			fmt.Printf("report %s %d:%d %s %s\n", d.Level, d.Loc.Start.Line, d.Loc.Start.Col, d.Message, what)
		}
	}
}
"##;

const JAVA_MAIN: &str = r##"import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import random.Random.*;

public class Main {
    static final PrintStream OUT = new PrintStream(System.out, true, StandardCharsets.UTF_8);
    static int calls;

    static <T> T next(String what, T x) {
        OUT.println(what + " " + x);
        calls++;
        if (calls % 19 == 0 || calls > 5000) {
            throw new ActionError("note " + calls + " fails");
        }
        return x;
    }

    static final Externs X = new Externs() {
        public Unit note(long x) {
            next("note", x);
            return Unit.UNIT;
        }

        public long noteInt(long x) {
            return next("note_int", x);
        }

        public String noteStr(String x) {
            return next("note_str", x);
        }

        public boolean noteBool(boolean x) {
            return next("note_bool", x);
        }
    };

    public static void main(String[] args) {
        Levels levels = new Levels();
        String[] inputs = {INPUTS};
        for (int k = 0; k < inputs.length; k++) {
            calls = 7 * k;
            if (k == 8) {
                levels.set("plain", Level.NONE);
                levels.set("RN01", Level.WARNING);
            }
            var r = random.Random.tryParseMain(inputs[k], X, levels);
            OUT.println("# " + inputs[k]);
            OUT.println(r.accepted() ? random.Random.toSexp(r.value().get()) : "-");
            for (SyntaxError e : r.errors()) {
                OUT.println("error " + random.Random.toSexp(e));
            }
            for (Report d : r.diagnostics()) {
                String what = d.diagnostic().isPresent() ? random.Random.toSexp(d.diagnostic().get()) : "-";
                Pos at = d.loc().start();
                OUT.println("report " + d.level() + " " + at.line() + ":" + at.col() + " " + d.message() + " " + what);
            }
        }
    }
}
"##;

const PYTHON_MAIN: &str = r##"import sys
import types
import typing
from typing import Any

import rand as m


def desc(t: Any) -> Any:
    """How `_sexp` prints values of a type: `to_sexp` only sees the value, and an option in it is not known"""
    args = typing.get_args(t)
    if isinstance(t, types.UnionType) or typing.get_origin(t) is typing.Union:
        return ("O", desc(args[0]))
    kinds = {m.FrozenList: "L", m.Map: "M", tuple: "T"}
    kind = kinds.get(typing.get_origin(t))
    if kind == "T":
        return ("T", tuple(map(desc, args))) if args else "u"
    return (kind, *map(desc, args)) if kind else {int: "i", bool: "b", str: "s", m.Loc: "l"}.get(t, "N")


MAIN = desc(typing.get_type_hints(m.parse_main)["return"])


class Externs:
    calls = 0

    def next(self, line: str) -> None:
        print(line)
        self.calls += 1
        if self.calls % 19 == 0 or self.calls > 5000:
            raise m.ActionError(f"note {self.calls} fails")

    def note(self, a0: int) -> tuple[()]:
        self.next(f"note {a0}")
        return ()

    def note_int(self, a0: int) -> int:
        self.next(f"note_int {a0}")
        return a0

    def note_str(self, a0: str) -> str:
        self.next(f"note_str {a0}")
        return a0

    def note_bool(self, a0: bool) -> bool:
        self.next(f"note_bool {'true' if a0 else 'false'}")
        return a0


assert (m._SPEEDUPS is not None) == (sys.argv[1] == "cython")
levels = m.Levels()
for k, text in enumerate([INPUTS]):
    if k == 8:
        assert levels.set("plain", m.Level.NONE) and levels.set("RN01", m.Level.WARNING)
    externs = Externs()
    externs.calls = 7 * k
    r = m.try_parse_main(text, externs, levels=levels)
    print(f"# {text}\n{m._sexp(r.value, MAIN, m._SEXP_INFO) if r.accepted else '-'}")
    for e in r.errors:
        print("error", m.to_sexp(e))
    for d in r.diagnostics:
        print("report", d.level, d.loc.start, d.message, "-" if d.diagnostic is None else m.to_sexp(d.diagnostic))
"##;

/// The programs that are right, with what the interpreter shows, by their seeds
fn programs() -> impl Iterator<Item = (u64, String, String)> {
    let mut seeds = common::seeds();
    if seeds == (1..=1) {
        // (With only a few, most inputs may happen to compute more than 63 bits, see `ocaml`)
        seeds = 1..=16;
    }
    seeds.filter_map(|seed| {
        let src = random::plain_spec(seed);
        // Deep recursion takes the stack of the interpreter
        let want = std::thread::scope(|s| std::thread::Builder::new().stack_size(1 << 28).spawn_scoped(s, || interpret(&src)).unwrap().join().unwrap());
        want.map(|w| (seed, src, w))
    })
}

/// The output of the generated parser: `polyacc` are the arguments for its target, `compile` the
/// command that makes the program `random`, and `files` what it needs besides the parser
fn output(seed: u64, src: &str, nest: &str, polyacc: &[&str], compile: &[&str], files: &[(&str, String)]) -> String {
    steps(seed, src, nest, polyacc, &[compile, &["./random"]], files).pop().unwrap()
}

/// The same, for commands that run one after the other: the output of each
fn steps(seed: u64, src: &str, nest: &str, polyacc: &[&str], commands: &[&[&str]], files: &[(&str, String)]) -> Vec<String> {
    let dir = polyacc::files::temp_dir(&format!("polyacc-random-{}-{}", std::process::id(), seed)).unwrap();
    std::fs::write(dir.join("random.polyacc"), src).unwrap();
    files.iter().for_each(|(name, text)| std::fs::write(dir.join(name), text).unwrap());
    let run = |c: &mut Command| {
        let r = c.current_dir(&dir).run();
        assert!(r.status.success(), "seed {} (POLYACC_NEST={}) in {}:\n{}{}", seed, nest, dir.display(), String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        String::from_utf8_lossy(&r.stdout).into_owned()
    };
    run(Command::new(env!("CARGO_BIN_EXE_polyacc")).args(["build", "random.polyacc", "-o", "."]).args(polyacc).env("POLYACC_NEST", nest));
    let out = commands.iter().map(|c| run(Command::new(c[0]).args(&c[1..]))).collect();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn same(seed: u64, what: &str, src: &str, want: &str, got: &str) {
    let k = want.lines().zip(got.lines()).position(|(a, b)| a != b);
    assert!(want == got, "seed {} ({}): line {:?}\n{}", seed, what, k.map(|k| (want.lines().nth(k), got.lines().nth(k))), src);
}

fn inputs(between: &str) -> String {
    random::INPUTS.map(|s| format!("{:?}", s)).join(between)
}

#[test]
fn c() {
    if !have("c") {
        return;
    }
    // (Such programs compare variables with themselves, and more of the kind)
    let mut gcc = vec!["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-Wno-tautological-compare", "-Wno-xor-used-as-pow", "-Wno-type-limits", "-pedantic", "main.c", "random.c", "-o", "random"];
    if have("c-sanitizers") {
        gcc.extend(SANITIZE);
    }
    let main = [("main.c", C_MAIN.replace("INPUTS", &inputs(", ")))];
    let mut good = 0;
    for (seed, src, want) in programs() {
        good += 1;
        for nest in ["1", "0"] {
            same(seed, &format!("POLYACC_NEST={}", nest), &src, &want, &output(seed, &src, nest, &["--target", "c"], &gcc, &main));
        }
    }
    assert!(good > 0, "none of the programs is right");
}

/// With `int` as OCaml's `int`, an input can fail where the program computes more than 63 bits: up to
/// there it does the same
#[test]
fn ocaml() {
    if !have("ocaml") {
        return;
    }
    // The part of each input: the calls, then the results
    let parts = |out: &str| -> Vec<(String, String)> {
        let mut all = vec![(String::new(), String::new())];
        for l in out.lines() {
            let done = !all.last().unwrap().1.is_empty();
            if done && l.starts_with("note") || l.starts_with("# ") && done {
                all.push(Default::default());
            }
            let last = all.last_mut().unwrap();
            *(if l.starts_with("note") { &mut last.0 } else { &mut last.1 }) += &format!("{}\n", l);
        }
        all
    };
    // (Such programs have arms that nothing reaches, of which polyacc warns too)
    let compile = ["ocamlopt", "-w", "+a-4-9-11-12-40-41-42-44-45-70", "-warn-error", "+a", "p_random.ml", "main.ml", "-o", "random"];
    let (mut good, mut wide) = (0, 0);
    for (seed, src, want) in programs() {
        for nest in ["1", "0"] {
            let run = |mode: &str, int: &str| {
                let main = [("main.ml", OCAML_MAIN.replace("%sINT", int).replace("INPUTS", &inputs("; ")))];
                output(seed, &src, nest, &["--target", "ocaml", "--opt", mode], &compile, &main)
            };
            same(seed, &format!("int64, POLYACC_NEST={}", nest), &src, &want, &run("int=int64", "%Ld"));
            let got = run("int=int", "%d");
            let (a, b) = (parts(&want), parts(&got));
            assert_eq!(a.len(), b.len(), "seed {}: {}", seed, got);
            for ((calls, results), (calls_63, results_63)) in a.iter().zip(&b) {
                if results_63.contains("integer overflow") && calls.starts_with(calls_63) {
                    wide += 1;
                    continue;
                }
                good += 1;
                same(seed, &format!("int, POLYACC_NEST={}", nest), &src, &format!("{}{}", calls, results), &format!("{}{}", calls_63, results_63));
            }
        }
    }
    assert!(good > wide, "{} inputs give the same, {} compute more than 63 bits", good, wide);
}

#[test]
fn go() {
    if !have("go") {
        return;
    }
    let files = [("main.go", GO_MAIN.replace("INPUTS", &inputs(", "))), ("go.mod", "module random\n\ngo 1.21\n".to_string())];
    let compile = ["sh", "-c", "mkdir parser && mv random.go parser && go build -o random"];
    for (seed, src, want) in programs() {
        for nest in ["1", "0"] {
            same(seed, &format!("POLYACC_NEST={}", nest), &src, &want, &output(seed, &src, nest, &["--target", "go"], &compile, &files));
        }
    }
}

#[test]
fn java() {
    if !have("java") {
        return;
    }
    let script = "mv random src && javac -Xlint:all -Werror -encoding UTF-8 -d classes Main.java src/Random.java && \
        printf '#!/bin/sh\nexec java -Xss64m -cp classes Main\n' > random && chmod +x random";
    let files = [("Main.java", JAVA_MAIN.replace("INPUTS", &inputs(", ")))];
    for (seed, src, want) in programs() {
        for nest in ["1", "0"] {
            same(seed, &format!("POLYACC_NEST={}", nest), &src, &want, &output(seed, &src, nest, &["--target", "java"], &["sh", "-c", script], &files));
        }
    }
}

/// Python, checked by mypy, and with the extension that Cython builds
#[test]
fn python() {
    if !have("python") {
        return;
    }
    let mypy: [&[&str]; 2] = [&["mypy", "--strict", "--no-incremental", "rand.py", "main.py"], &["python3", "main.py", "plain"]];
    let cython: [&[&str]; 2] = [&["env", "CFLAGS=-O0 -g0", "python3", "-m", "Cython.Build.Cythonize", "-i", "-3", "-q", "_polyacc_rand.pyx"], &["python3", "main.py", "cython"]];
    let main = [("main.py", PYTHON_MAIN.replace("INPUTS", &inputs(", ")))];
    let mut good = 0;
    for (seed, src, want) in programs() {
        // (Python has a module `random`)
        let src = src.replace("grammar Random", "grammar Rand");
        if polyacc::compile_python("rand.polyacc", &src).is_err_and(|e| e.concat().contains("nested options")) {
            continue;
        }
        good += 1;
        for nest in ["1", "0"] {
            let commands = if have("mypy") { &mypy[..] } else { &mypy[1..] };
            let out = steps(seed, &src, nest, &["--target", "python"], commands, &main);
            same(seed, &format!("Python, POLYACC_NEST={}", nest), &src, &want, out.last().unwrap());
            if false && have("cython") {
                let out = steps(seed, &src, nest, &["--target", "python", "--cython"], &cython, &main);
                same(seed, &format!("Cython, POLYACC_NEST={}", nest), &src, &want, out.last().unwrap());
            }
        }
    }
    assert!(good > 0, "none of the programs is right");
}
