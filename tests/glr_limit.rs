//! The limit of the work of a GLR parser (DESIGN.md section 6.8): the default, another one, none, and one
//! that is too large to multiply, given as each target takes it. That the default ends a parse at the same
//! token everywhere, `tests/cross/glr.inputs` checks too.

use std::path::{Path, PathBuf};
use std::process::Command;

mod common;
use common::{build, cxx, have, Run as _};

const SPEC: &str = r#"
#[glr]
#[expect(1)]
grammar Limits

feature wide

token NUM(int) = /[0-9]+/
token "+" "-"

start sum

rule sum =
  | n=NUM                             -> n
  | a=sum "+" b=sum                   -> a + b
  | #[when(wide)] a=NUM "-" b=NUM     -> a - b
"#;

/// How many numbers to add, and the limit (`-`: the default); then the errors, or the value
const CASES: &[(&str, &str, &str)] = &[
    ("2", "-", "2"),
    ("113", "-", "1:1: ambiguous input: 112 ways to read this as a sum"),
    ("114", "-", "1:228: too ambiguous: gave up after 245600 reductions"),
    ("150", "-", "1:228: too ambiguous: gave up after 245600 reductions"),
    ("150", "0", "1:1: ambiguous input: 149 ways to read this as a sum"),
    ("150", "9223372036854775807", "1:1: ambiguous input: 149 ways to read this as a sum"),
    ("150", "2147483647", "1:1: ambiguous input: 149 ways to read this as a sum"),
    ("150", "1", "1:38: too ambiguous: gave up after 1038 reductions"),
    ("2", "1", "2"),
];

const C: &str = r#"
#include "limits.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char **argv) {
    for (int i = 1; i + 1 < argc; i += 2) {
        static char s[1000];
        s[0] = 0;
        for (int k = atoi(argv[i]); k > 0; k--) strcat(s, k > 1 ? "1+" : "1");
        LimitsArena *a = limits_arena_new();
        if (argv[i + 1][0] != '-') limits_arena_set_glr_limit(a, strtoull(argv[i + 1], NULL, 10));
        int64_t v;
        LimitsSyntaxError *e;
        LimitsFeatures f = {.wide = true};
        limits_arena_reset(a);
        bool ok = limits_parse_sum(a, s, strlen(s), f, &v, &e);
        if (ok) printf("%d\n", (int)v);
        else printf("%s\n", limits_error_string(a, e));
        if (limits_try_parse_sum(a, s, strlen(s), f).accepted != ok) return 1;
        limits_arena_free(a);
    }
    return 0;
}
"#;

const CPP: &str = r#"
#include "limits.hpp"
#include <iostream>
int main(int argc, char** argv) {
    for (int i = 1; i + 1 < argc; i += 2) {
        std::string s = "1";
        for (int k = std::stoi(argv[i]); k > 1; k--) s += "+1";
        limits::Arena b;
        if (argv[i + 1][0] != '-') b.set_glr_limit(std::stoull(argv[i + 1]));
        limits::Arena a = std::move(b);
        a.reset();
        auto r = limits::parse_sum(a, s, limits::Features().with_wide(true));
        if (r) std::cout << *r << "\n";
        else std::cout << r.error().loc.start.line << ":" << r.error().loc.start.col << ": " << r.error().message << "\n";
        if (limits::try_parse_sum(a, s).accepted != bool(r)) return 1;
    }
}
"#;

const RUST: &str = r#"
mod limits;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    for c in args.chunks(2) {
        let s = vec!["1"; c[0].parse().unwrap()].join("+");
        let mut a = limits::Arena::new();
        if c[1] != "-" {
            a.set_glr_limit(c[1].parse().unwrap());
        }
        a.reset();
        let r = limits::parse_sum(&a, &s, limits::Features { wide: true });
        assert_eq!(limits::try_parse_sum(&a, &s, limits::Features::default()).accepted, r.is_ok());
        match r {
            Ok(v) => println!("{}", v),
            Err(e) => println!("{}", e),
        }
    }
}
"#;

const GO: &str = r#"
package main

import (
	"fmt"
	"os"
	"strconv"
	"strings"

	"limitstest/limits"
)

func main() {
	for i := 1; i < len(os.Args); i += 2 {
		n, _ := strconv.Atoi(os.Args[i])
		s := strings.Repeat("1+", n-1) + "1"
		var limit []int
		if l, err := strconv.Atoi(os.Args[i+1]); err == nil {
			limit = []int{l}
		}
		v, err := limits.ParseSum(s, limits.Features{Wide: true}, limit...)
		if limits.TryParseSum(s, limits.Features{}, limit...).Accepted != (err == nil) {
			panic("not the same")
		}
		if err != nil {
			fmt.Println(err)
		} else {
			fmt.Println(v)
		}
	}
	// (Nothing given, and a constant)
	limits.ParseSum("1", limits.Features{})
	limits.ParseSum("1", limits.Features{}, 5)
}
"#;

// (int is 63 bits wide)
const OCAML: &str = r#"
let () =
  for i = 0 to ((Array.length Sys.argv - 1) / 2) - 1 do
    let s = String.concat "+" (List.init (int_of_string Sys.argv.((2 * i) + 1)) (fun _ -> "1")) in
    let glr_limit = match Sys.argv.((2 * i) + 2) with "-" -> None | l -> Some (Option.value (int_of_string_opt l) ~default:max_int) in
    let features = { Limits.default_features with wide = true } in
    let ok = (Limits.try_parse_sum ?glr_limit s).accepted in
    match Limits.parse_sum ~features ?glr_limit s with
    | v -> assert ok; Printf.printf "%d\n" v
    | exception Limits.Parse_error e -> assert (not ok); Printf.printf "%d:%d: %s\n" e.loc.start.line e.loc.start.col e.message
  done
"#;

const TS: &str = r#"
import { ParseError, parseSum, tryParseSum } from "./limits.ts";
const args = process.argv.slice(2);
for (let i = 0; i < args.length; i += 2) {
  const s = Array(Number(args[i])).fill("1").join("+");
  const options = args[i + 1] === "-" ? {} : { glrLimit: Number(args[i + 1]) };
  let out;
  try {
    out = String(parseSum(s, { features: { wide: true }, ...options }));
  } catch (e) {
    if (!(e instanceof ParseError)) throw e;
    out = e.message;
  }
  if (tryParseSum(s, options).accepted !== !out.includes(":")) throw new Error("not the same");
  console.log(out);
}
"#;

// (The limit is an int)
const JAVA: &str = r#"
import limits.Limits;

public class Main {
    public static void main(String[] args) {
        for (int i = 0; i < args.length; i += 2) {
            String s = "1" + "+1".repeat(Integer.parseInt(args[i]) - 1);
            var f = new Limits.Features().withWide(true);
            String l = args[i + 1];
            int limit = l.equals("-") ? 0 : (int) Math.min(Long.parseLong(l), Integer.MAX_VALUE);
            var r = l.equals("-") ? Limits.tryParseSum(s) : Limits.tryParseSum(s, new Limits.Features(), limit);
            var out = "";
            try {
                out += l.equals("-") ? Limits.parseSum(s, f) : Limits.parseSum(s, f, limit);
            } catch (Limits.ParseError e) {
                out += e.getMessage();
            }
            if (r.accepted() == out.contains(":")) throw new AssertionError(out);
            System.out.println(out);
        }
    }
}
"#;

const PYTHON: &str = r#"
import sys
import limits

args = sys.argv[1:]
for n, l in zip(args[::2], args[1::2]):
    s = "+".join(["1"] * int(n))
    options = {} if l == "-" else {"glr_limit": int(l)}
    r = limits.try_parse_sum(s, **options)
    try:
        out = str(limits.parse_sum(s, features=limits.Features(wide=True), **options))
    except limits.ParseError as e:
        out = str(e)
    assert r.accepted == (":" not in out)
    print(out)
"#;

fn compile(target: &str) -> Vec<(String, String)> {
    let files = polypact::compile_target(target, "limits.polypact", SPEC).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    files.into_iter().map(|f| (f.path, f.contents)).collect()
}

fn check(tool: &str, target: &str, driver: (&str, &str), commands: &[Vec<&str>], run: &dyn Fn(&Path) -> Command) {
    if !have(tool) {
        return;
    }
    let mut files = compile(target);
    if target == "go" {
        files[0].0 = "limits/limits.go".into();
        files.push(("go.mod".into(), "module limitstest\n\ngo 1.21\n".into()));
    }
    files.push((driver.0.into(), driver.1.into()));
    let files: Vec<(&str, &str)> = files.iter().map(|(p, c)| (p.as_str(), c.as_str())).collect();
    let dir: PathBuf = build(&format!("glr-limit-{}", tool), &files, commands);
    let mut c = run(&dir);
    CASES.iter().for_each(|(n, limit, _)| {
        c.args([n, limit]);
    });
    let r = c.current_dir(&dir).run();
    let (out, err) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    assert!(r.status.success(), "{}: {}{}", tool, out, err);
    let want: String = CASES.iter().map(|c| format!("{}\n", c.2)).collect();
    assert_eq!(out, want, "{}", tool);
}

fn program(dir: &Path) -> Command {
    Command::new(dir.join("driver"))
}

#[test]
fn limit_c() {
    check("c", "c", ("main.c", C), &[vec!["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "main.c", "limits.c", "-o", "driver"]], &program);
}

#[test]
fn limit_cpp() {
    let cxx = cxx();
    check("cpp", "cpp", ("main.cpp", CPP), &[vec![&cxx, "-std=c++17", "-Wall", "-Wextra", "-Werror", "main.cpp", "limits.cpp", "-o", "driver"]], &program);
}

#[test]
fn limit_rust() {
    check("rust", "rust", ("main.rs", RUST), &[vec!["rustc", "--edition", "2021", "-D", "warnings", "main.rs", "-o", "driver"]], &program);
}

#[test]
fn limit_go() {
    check("go", "go", ("main.go", GO), &[vec!["go", "build", "-o", "driver", "."]], &program);
}

#[test]
fn limit_ocaml() {
    check("ocaml", "ocaml", ("main.ml", OCAML), &[vec!["ocamlopt", "limits.ml", "main.ml", "-o", "driver"]], &program);
}

#[test]
fn limit_ts() {
    check("ts", "ts", ("main.mjs", TS), &[], &|_| {
        let mut c = Command::new("node");
        c.args(["--experimental-strip-types", "--no-warnings", "main.mjs"]);
        c
    });
}

#[test]
fn limit_java() {
    check("java", "java", ("Main.java", JAVA), &[vec!["javac", "-d", "classes", "Main.java", "limits/Limits.java"]], &|_| {
        let mut c = Command::new("java");
        c.args(["-cp", "classes", "Main"]);
        c
    });
}

#[test]
fn limit_python() {
    check("python", "python", ("main.py", PYTHON), &[], &|_| {
        let mut c = Command::new("python3");
        c.arg("main.py");
        c
    });
}

/// `polypact run --glr-limit`
#[test]
fn limit_run() {
    let file = std::env::temp_dir().join(format!("polypact-glr-limit-{}.polypact", std::process::id()));
    std::fs::write(&file, SPEC).unwrap();
    for &(n, limit, want) in CASES {
        let text = vec!["1"; n.parse().unwrap()].join("+");
        let mut c = Command::new(env!("CARGO_BIN_EXE_polypact"));
        c.arg("run").arg(&file).args(["-e", &text]);
        if limit != "-" {
            c.args(["--glr-limit", limit]);
        }
        let r = c.output().unwrap();
        let (out, err) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        assert!(out.trim() == want || err.replace("error: ", "").trim() == format!("<-e>:{}", want), "{} {}: {}{}", n, limit, out, err);
    }
    let _ = std::fs::remove_file(&file);
}
