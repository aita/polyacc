//! Random programs in generated parsers: what their actions compute, report and call is what the
//! interpreter does. For the backends that print the lowered code (`polypact::emit`), as they print it
//! and with every value in a variable (`POLYPACT_NEST=0`).
//!
//! `POLYPACT_SEEDS=100` runs more of them (seeds 1 to 100).

use polypact::interp::{Interp, Level, Val};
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
    let checked = polypact::check("random.polypact", src);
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
        let r = it.parse(0, "main", input, 0).unwrap();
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
#include "value.h"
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
        RandomParseOptions options = {.levels = levels};
        Value value;
        RandomParseError r;
        random_parse_main(a, inputs[k], strlen(inputs[k]), &externs, &options, &value, &r);
        printf("# %s\n%s\n", inputs[k], r.has_value ? random_sexp_start_main(a, value) : "-");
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

const CPP_MAIN: &str = r##"#include "random_spec.hpp"
#include <iostream>

namespace {

struct Externs : random_spec::Externs {
    mutable int calls = 0;

    template <class T>
    random_spec::Result<T, std::string> next(T x) const {
        if (++calls % 19 != 0 && calls <= 5000) return x;
        return random_spec::err("note " + std::to_string(calls) + " fails");
    }
    random_spec::Result<random_spec::Unit, std::string> note(random_spec::Arena&, int64_t x) const override {
        std::cout << "note " << x << "\n";
        return next(random_spec::Unit{});
    }
    random_spec::Result<int64_t, std::string> note_int(random_spec::Arena&, int64_t x) const override {
        std::cout << "note_int " << x << "\n";
        return next(x);
    }
    random_spec::Result<std::string_view, std::string> note_str(random_spec::Arena&, std::string_view x) const override {
        std::cout << "note_str " << x << "\n";
        return next(x);
    }
    random_spec::Result<bool, std::string> note_bool(random_spec::Arena&, bool x) const override {
        std::cout << "note_bool " << (x ? "true" : "false") << "\n";
        return next(x);
    }
};

} // namespace

int main() {
    const char* const inputs[] = {INPUTS};
    random_spec::ParseOptions options;
    Externs externs;
    int k = 0;
    for (const char* input : inputs) {
        externs.calls = 7 * k;
        if (k++ == 8) {
            options.levels.set("plain", random_spec::Level::None);
            options.levels.set("RN01", random_spec::Level::Warning);
        }
        random_spec::Arena a;
        auto r = random_spec::parse_main(a, input, externs, options);
        std::cout << "# " << input << "\n" << (r.value ? random_spec::to_sexp(*r.value) : "-") << "\n";
        for (const auto& e : r.errors) std::cout << "error " << random_spec::to_sexp(e) << "\n";
        for (const auto& d : r.diagnostics)
            std::cout << "report " << random_spec::level_name(d.level) << " " << d.loc.start.line << ":" << d.loc.start.col << " " << d.message << " "
                      << (d.diagnostic ? random_spec::to_sexp(*d.diagnostic) : "-") << "\n";
    }
}
"##;

const RUST_MAIN: &str = r##"mod random;
use random::*;
use std::cell::Cell;

struct Notes(Cell<i32>);

impl Notes {
    fn next<T>(&self, x: T) -> Result<T, String> {
        self.0.set(self.0.get() + 1);
        let n = self.0.get();
        if n % 19 == 0 || n > 5000 { Err(format!("note {} fails", n)) } else { Ok(x) }
    }
}

impl Externs for Notes {
    fn note<'a>(&self, _: &'a Arena, x: i64) -> Result<(), String> {
        println!("note {}", x);
        self.next(())
    }
    fn note_int<'a>(&self, _: &'a Arena, x: i64) -> Result<i64, String> {
        println!("note_int {}", x);
        self.next(x)
    }
    fn note_str<'a>(&self, _: &'a Arena, x: &'a str) -> Result<&'a str, String> {
        println!("note_str {}", x);
        self.next(x)
    }
    fn note_bool<'a>(&self, _: &'a Arena, x: bool) -> Result<bool, String> {
        println!("note_bool {}", x);
        self.next(x)
    }
}

fn main() {
    let mut levels = Levels::default();
    let notes = Notes(Cell::new(0));
    for (k, input) in [INPUTS].into_iter().enumerate() {
        notes.0.set(7 * k as i32);
        if k == 8 {
            assert!(levels.set("plain", Level::None) && levels.set("RN01", Level::Warning));
        }
        let a = Arena::new();
        let r = ParseOptions { levels, ..Default::default() }.parse_main(&a, input, &notes);
        println!("# {}\n{}", input, r.value.map_or("-".into(), |v| to_sexp(&v)));
        for e in &r.errors {
            println!("error {}", to_sexp(e));
        }
        for d in &r.diagnostics {
            println!("report {} {}:{} {} {}", d.level, d.loc.start.line, d.loc.start.col, d.message, d.diagnostic.as_ref().map_or("-".into(), to_sexp));
        }
    }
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
  (* With an argument, stop at the first error *)
  let max_errors = if Array.length Sys.argv > 1 then 1 else 0 in
  let levels = ref default_levels in
  let set name level = levels := Option.get (levels_set name level !levels) in
  List.iteri (fun k input ->
    calls := 7 * k;
    if k = 8 then (set "plain" Level.None; set "RN01" Level.Warning);
    let reports = ref [] in
    let value, errors =
      match parse_main ~max_errors ~levels:!levels ~reports ~externs input with
      | v -> (Some v, [])
      | exception Parse_error e -> (Option.map (fun (`Main v) -> v) e.value, e.errors)
    in
    Printf.printf "# %s\n%s\n" input (match value with Some v -> to_sexp_main v | None -> "-");
    List.iter (fun e -> Printf.printf "error %s\n" (sexp_syntax_error e)) errors;
    List.iter (fun d ->
      Printf.printf "report %s %d:%d %s %s\n" (Level.name d.level) d.loc.start.line d.loc.start.col d.message
        (match d.diagnostic with Some d -> sexp_diagnostic d | None -> "-")) !reports)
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
	opts := &ParseOptions{}
	for k, input := range []string{INPUTS} {
		calls = 7 * k
		if k == 8 {
			opts.Levels.Set("plain", LevelNone)
			opts.Levels.Set("RN01", LevelWarning)
		}
		var reports []Report
		opts.Reports = &reports
		v, err := ParseMain(input, externs{}, opts)
		failed, _ := err.(*ParseError)
		if failed == nil {
			failed = &ParseError{HasValue: true}
		}
		value := "-"
		if failed.HasValue {
			value = ToSexp(v)
		}
		fmt.Printf("# %s\n%s\n", input, value)
		for _, e := range failed.Errors {
			fmt.Println("error", ToSexp(e))
		}
		for _, d := range reports {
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
            var reports = new java.util.ArrayList<Report>();
            String value;
            java.util.List<SyntaxError> errors = java.util.List.of();
            try {
                value = random.Random.toSexp(random.Random.parseMain(inputs[k], X, new ParseOptions().levels(levels).reports(reports)));
            } catch (ParseError e) {
                value = e.hasValue() ? random.Random.toSexp(e.value()) : "-";
                errors = e.errors();
            }
            OUT.println("# " + inputs[k]);
            OUT.println(value);
            for (SyntaxError e : errors) {
                OUT.println("error " + random.Random.toSexp(e));
            }
            for (Report d : reports) {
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
        some = typing.get_origin(args[0]) is getattr(m, "Some", None) is not None
        return ("S", desc(typing.get_args(args[0])[0])) if some else ("O", desc(args[0]))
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
    reports: list[typing.Any] = []
    rep: typing.Any = {"reports": reports} if "reports" in (m.parse_main.__kwdefaults__ or {}) else {}
    ok, errors = True, m.FrozenList[m.SyntaxErrorInfo]()
    try:
        value = m.parse_main(text, externs, levels=levels, **rep)
    except m.ParseError as error:
        ok, value, errors = error.has_value, error.value, error.errors
    print(f"# {text}\n{m._sexp(value, MAIN, m._SEXP_INFO) if ok else '-'}")
    for e in errors:
        print("error", m.to_sexp(e))
    for d in reports:
        print("report", d.level, d.loc.start, d.message, "-" if d.diagnostic is None else m.to_sexp(d.diagnostic))
"##;

const TS_MAIN: &str = r##"import * as m from "./random.ts";

let out = "";
let calls = 0;

function next<T>(what: string, x: T): T {
  out += `${what} ${x}\n`;
  calls++;
  if (calls % 19 === 0 || calls > 5000) throw new m.ActionError(`note ${calls} fails`);
  return x;
}

const X: m.Externs = {
  note(x: bigint): m.Unit {
    next("note", x);
    return undefined;
  },
  note_int: (x: bigint) => next("note_int", x),
  note_str: (x: string) => next("note_str", x),
  note_bool: (x: boolean) => next("note_bool", x),
};

const levels = new m.Levels();
[INPUTS].forEach((input, k) => {
  calls = 7 * k;
  if (k === 8) {
    levels.set("plain", "none");
    levels.set("RN01", "warning");
  }
  const reports: m.Report<m.Diagnostic>[] = [];
  let value: ReturnType<typeof m.parseMain> | undefined;
  let errors: readonly m.SyntaxErrorInfo[] = [];
  try {
    value = m.parseMain(input, X, { levels, reports });
  } catch (e) {
    if (!(e instanceof m.ParseError)) throw e;
    value = e.value as typeof value;
    errors = e.errors;
  }
  out += `# ${input}\n${value !== undefined ? m.toSexpMain(value) : "-"}\n`;
  for (const e of errors) out += `error ${m.toSexp(e)}\n`;
  for (const d of reports) {
    const at = d.loc.start;
    out += `report ${d.level} ${at.line}:${at.col} ${d.message} ${d.diagnostic === null ? "-" : m.toSexp(d.diagnostic)}\n`;
  }
});
process.stdout.write(out);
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

/// The output of the generated parser: `polypact` are the arguments for its target, `compile` the
/// command that makes the program `random`, and `files` what it needs besides the parser
fn output(seed: u64, src: &str, nest: &str, polypact: &[&str], compile: &[&str], files: &[(&str, String)]) -> String {
    steps(seed, src, nest, polypact, &[compile, &["./random"]], files).pop().unwrap()
}

/// The same, for commands that run one after the other: the output of each
fn steps(seed: u64, src: &str, nest: &str, polypact: &[&str], commands: &[&[&str]], files: &[(&str, String)]) -> Vec<String> {
    let dir = polypact::files::temp_dir(&format!("polypact-random-{}-{}", std::process::id(), seed)).unwrap();
    std::fs::write(dir.join("random.polypact"), src).unwrap();
    files.iter().for_each(|(name, text)| std::fs::write(dir.join(name), text).unwrap());
    let run = |c: &mut Command| {
        let r = c.current_dir(&dir).run();
        assert!(r.status.success(), "seed {} (POLYPACT_NEST={}) in {}:\n{}{}", seed, nest, dir.display(), String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        String::from_utf8_lossy(&r.stdout).into_owned()
    };
    run(Command::new(env!("CARGO_BIN_EXE_polypact")).args(["build", "random.polypact", "-o", "."]).args(polypact).env("POLYPACT_NEST", nest));
    // (The program in C needs the type of the value, which differs)
    if let Ok(header) = std::fs::read_to_string(dir.join("random.h")) {
        std::fs::write(dir.join("value.h"), format!("typedef {} Value;\n", common::c_value_type(&header, "bool random_parse_main("))).unwrap();
    }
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

/// Each program does the same in this target
fn both(target: &str, name: &str, compile: &[&str], files: &[(&str, String)]) {
    let mut good = 0;
    for (seed, src, want) in programs() {
        good += 1;
        let src = src.replacen("grammar Random", &format!("grammar {}", name), 1);
        for nest in ["1", "0"] {
            same(seed, &format!("POLYPACT_NEST={}", nest), &src, &want, &output(seed, &src, nest, &["--target", target], compile, files));
        }
    }
    assert!(good > 0, "none of the programs is right");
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
    both("c", "Random", &gcc, &[("main.c", C_MAIN.replace("INPUTS", &inputs(", ")))]);
}

#[test]
fn cpp() {
    if !have("cpp") {
        return;
    }
    // (`random` is a function of the C library, which no namespace can be named like)
    let cxx = common::cxx();
    let mut args = vec![&cxx[..], "-std=c++17", "-Wall", "-Wextra", "-Werror", "-Wno-tautological-compare", "-Wno-type-limits", "main.cpp", "random_spec.cpp", "-o", "random"];
    if have("cpp-sanitizers") {
        args.extend(SANITIZE);
    }
    both("cpp", "RandomSpec", &args, &[("main.cpp", CPP_MAIN.replace("INPUTS", &inputs(", ")))]);
}

#[test]
fn rust() {
    if !have("rust") {
        return;
    }
    // (Such programs compare with the largest integer)
    let rustc = ["rustc", "--edition", "2021", "-D", "warnings", "-A", "unused-comparisons", "-C", "debug-assertions", "-C", "overflow-checks=off", "main.rs", "-o", "random"];
    both("rust", "Random", &rustc, &[("main.rs", RUST_MAIN.replace("INPUTS", &inputs(", ")))]);
}

/// With `int` as OCaml's `int`, an input can fail where the program computes more than 63 bits: up to
/// there it does the same. What it does after such an error can be anything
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
    // (Such programs have arms that nothing reaches, of which polypact warns too)
    let compile = ["ocamlopt", "-w", "+a-4-9-11-12-40-41-42-44-45-70", "-warn-error", "+a", "p_random.ml", "main.ml", "-o", "random"];
    let (mut good, mut wide) = (0, 0);
    for (seed, src, want) in programs() {
        for nest in ["1", "0"] {
            let run = |mode: &str, int: &str| {
                let main = [("main.ml", OCAML_MAIN.replace("%sINT", int).replace("INPUTS", &inputs("; ")))];
                steps(seed, &src, nest, &["--target", "ocaml", "--opt", mode], &[&compile, &["./random"], &["./random", "1"]], &main)
            };
            same(seed, &format!("int64, POLYPACT_NEST={}", nest), &src, &want, &run("int=int64", "%Ld")[1]);
            let got = run("int=int", "%d");
            let (a, b, first) = (parts(&want), parts(&got[1]), parts(&got[2]));
            assert_eq!((a.len(), a.len()), (b.len(), first.len()), "seed {}: {}", seed, got[1]);
            for (((calls, results), (calls_63, results_63)), (calls_first, _)) in a.iter().zip(&b).zip(&first) {
                if results_63.contains("integer overflow") {
                    assert!(calls.starts_with(calls_first), "seed {} (int, POLYPACT_NEST={}): {:?}, not {:?}\n{}", seed, nest, calls_first, calls, src);
                    wide += 1;
                    continue;
                }
                good += 1;
                same(seed, &format!("int, POLYPACT_NEST={}", nest), &src, &format!("{}{}", calls, results), &format!("{}{}", calls_63, results_63));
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
            same(seed, &format!("POLYPACT_NEST={}", nest), &src, &want, &output(seed, &src, nest, &["--target", "go"], &compile, &files));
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
            same(seed, &format!("POLYPACT_NEST={}", nest), &src, &want, &output(seed, &src, nest, &["--target", "java"], &["sh", "-c", script], &files));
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
    let cython: [&[&str]; 2] = [&["env", "CFLAGS=-O0 -g0", "python3", "-m", "Cython.Build.Cythonize", "-i", "-3", "-q", "_polypact_rand.pyx"], &["python3", "main.py", "cython"]];
    let main = [("main.py", PYTHON_MAIN.replace("INPUTS", &inputs(", ")))];
    let mut good = 0;
    for (seed, src, want) in programs() {
        // (Python has a module `random`)
        let src = src.replace("grammar Random", "grammar Rand");
        good += 1;
        for nest in ["1", "0"] {
            let commands = if have("mypy") { &mypy[..] } else { &mypy[1..] };
            let out = steps(seed, &src, nest, &["--target", "python"], commands, &main);
            same(seed, &format!("Python, POLYPACT_NEST={}", nest), &src, &want, out.last().unwrap());
            if have("cython") {
                let out = steps(seed, &src, nest, &["--target", "python", "--cython"], &cython, &main);
                same(seed, &format!("Cython, POLYPACT_NEST={}", nest), &src, &want, out.last().unwrap());
            }
        }
    }
    assert!(good > 0, "none of the programs is right");
}

#[test]
fn typescript() {
    if !have("ts") {
        return;
    }
    let script = "tsc --strict --noUncheckedIndexedAccess --erasableSyntaxOnly --noEmit --allowImportingTsExtensions --target es2022 --module nodenext \
        --lib es2022 main.ts node.d.ts >&2 && printf '#!/bin/sh\nexec node --stack-size=60000 --experimental-strip-types --no-warnings main.ts\n' > random && chmod +x random";
    let files = [
        ("main.ts", TS_MAIN.replace("INPUTS", &inputs(", "))),
        ("package.json", "{\"type\": \"module\"}\n".into()),
        ("node.d.ts", "declare const process: { readonly stdout: { write(s: string): boolean } };\n".into()),
    ];
    for (seed, src, want) in programs() {
        for nest in ["1", "0"] {
            same(seed, &format!("POLYPACT_NEST={}", nest), &src, &want, &output(seed, &src, nest, &["--target", "ts"], &["sh", "-c", script], &files));
        }
    }
}
