//! The limit of the nesting of values (DESIGN.md section 6.7): the default, a lower one, a higher one and none, given
//! as each target takes it, to the parse functions and to the checkpoint API. `tests/cross/deep.polypact` has what
//! the parsers do at the limit.

use std::path::{Path, PathBuf};
use std::process::Command;

mod common;
use common::{build, cxx, have, Run as _};

const SPEC: &str = r#"
grammar Depth

type Expr = Num(int) | Add(Expr, Expr)

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+"

start sum

rule sum =
  | n=NUM             -> Num(n)
  | a=sum "+" n=NUM   -> Add(a, Num(n))
"#;

/// The same with a handler: the parsers have other loops then
fn with_effects() -> String {
    let handler = "effect Count = | tick() -> int\n\nhandler Counter(n: int = 0) : Count =\n  | tick() -> n := n + 1; n\n\nstart sum";
    SPEC.replace("start sum", handler).replace("-> Add(a, Num(n))", "-> let _ = tick() in Add(a, Num(n))")
}

/// How many numbers to add, and the limit (`-`: the default); then the error, or the length of the S-expression
const CASES: &[(&str, &str, &str)] = &[
    ("1001", "-", "14007"),
    ("1002", "-", "1:1: nested too deeply: more than 1000 levels"),
    ("1002", "0", "1:1: nested too deeply: more than 1000 levels"),
    ("1002", "1001", "14021"),
    ("3", "1", "1:1: nested too deeply: more than 1 levels"),
    ("2", "1", "21"),
    ("20000", "2147483647", "279993"),
    ("20000", "4294967296", "279993"),
    ("20000", "9223372036854775807", "279993"),
];

const C: &str = r#"
#include "depth.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char **argv) {
    for (int i = 1; i + 1 < argc; i += 2) {
        static char s[100000];
        size_t n = strtoull(argv[i], NULL, 10) * 2 - 1;
        for (size_t k = 0; k < n; k++) s[k] = k % 2 ? '+' : '1';
        DepthArena *a = depth_arena_new();
        DepthParseOptions o = {0};
        if (argv[i + 1][0] != '-') o.max_depth = strtoull(argv[i + 1], NULL, 10);
        DepthExpr *v;
        DepthParseError e;
        if (depth_parse_sum(a, s, n, &o, &v, &e)) printf("%zu\n", strlen(depth_sexp_expr(a, v)));
        else printf("%s\n", depth_parse_error_string(a, &e));
        DepthCheckpoint cp = depth_start_sum(a);
        if (argv[i + 1][0] != '-') cp = depth_with_max_depth(cp, o.max_depth);
        DepthTokens toks = depth_tokenize(a, s, n);
        for (size_t k = 0; cp.kind != DEPTH_ACCEPTED && cp.kind != DEPTH_REJECTED;)
            cp = cp.kind == DEPTH_INPUT_NEEDED ? depth_offer(cp, toks.items[k++]) : depth_resume(cp);
        if (cp.kind == DEPTH_ACCEPTED) printf("%zu\n", strlen(depth_sexp_expr(a, *(DepthExpr **)cp.value)));
        else printf("1:1: %s\n", cp.error->message.ptr);
        depth_arena_free(a);
    }
    return 0;
}
"#;

const CPP: &str = r#"
#include "depth.hpp"
#include <iostream>
int main(int argc, char** argv) {
    for (int i = 1; i + 1 < argc; i += 2) {
        std::string s = "1";
        for (int k = std::stoi(argv[i]); k > 1; k--) s += "+1";
        depth::Arena a;
        depth::ParseOptions o;
        if (argv[i + 1][0] != '-') o.max_depth = std::stoull(argv[i + 1]);
        auto r = depth::parse_sum(a, s, o).into_result();
        if (r) std::cout << depth::to_sexp(*r).size() << "\n";
        else std::cout << r.error() << "\n";
        depth::Checkpoint cp = depth::start_sum(a);
        if (argv[i + 1][0] != '-') cp = cp.with_max_depth(o.max_depth);
        auto toks = depth::tokenize(a, s);
        size_t k = 0;
        while (!cp.is<depth::Accepted>() && !cp.is<depth::Rejected>()) cp = cp.is<depth::InputNeeded>() ? cp.offer(toks[k++]) : cp.resume();
        if (auto* v = cp.get_if<depth::Accepted>()) std::cout << depth::to_sexp(*depth::value_as<depth::Expr>(v->value)).size() << "\n";
        else std::cout << "1:1: " << cp.get_if<depth::Rejected>()->error.message << "\n";
    }
}
"#;

const RUST: &str = r#"
mod depth;
use depth::Checkpoint;
fn main() {
    // `to_sexp` of the deepest tree takes more stack than the main thread has on Windows (1 MB)
    std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap();
}
fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    for c in args.chunks(2) {
        let s = vec!["1"; c[0].parse().unwrap()].join("+");
        let a = depth::Arena::new();
        let mut o = depth::ParseOptions::default();
        let mut cp = depth::start_sum(&a);
        if c[1] != "-" {
            o.max_depth = c[1].parse().unwrap();
            cp = cp.with_max_depth(o.max_depth);
        }
        match o.parse_sum(&a, &s).into_result() {
            Ok(v) => println!("{}", depth::to_sexp(&v).len()),
            Err(e) => println!("{}", e),
        }
        let mut toks = depth::tokenize(&a, &s).into_iter();
        loop {
            cp = match &cp {
                Checkpoint::InputNeeded(_) => cp.offer(toks.next().unwrap()),
                Checkpoint::Accepted { value, .. } => break println!("{}", depth::to_sexp(&value.get::<depth::Expr>().unwrap()).len()),
                Checkpoint::Rejected { error, .. } => break println!("{}", error),
                _ => cp.resume(),
            };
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

	"depthtest/depth"
)

func main() {
	for i := 1; i < len(os.Args); i += 2 {
		n, _ := strconv.Atoi(os.Args[i])
		s := strings.Repeat("1+", n-1) + "1"
		opts := &depth.ParseOptions{}
		start := depth.StartSum()
		if l, err := strconv.Atoi(os.Args[i+1]); err == nil {
			opts.MaxDepth = l
			start = start.WithMaxDepth(l)
		}
		v, err := depth.ParseSum(s, opts)
		if err != nil {
			fmt.Println(err)
		} else {
			fmt.Println(len(depth.ToSexp(v)))
		}
		toks := depth.Tokenize(s)
		var cp depth.Checkpoint = start
		for k, done := 0, false; !done; {
			switch c := cp.(type) {
			case *depth.InputNeeded:
				cp = c.Offer(toks[k])
				k++
			case *depth.Shifting:
				cp = c.Resume()
			case *depth.AboutToReduce:
				cp = c.Resume()
			case *depth.HandlingError:
				cp = c.Resume()
			case *depth.Accepted:
				fmt.Println(len(depth.ToSexp(c.Value)))
				done = true
			case *depth.Rejected:
				fmt.Println(c.Error)
				done = true
			}
		}
	}
}
"#;

const OCAML: &str = r#"
open Depth
let () =
  for i = 0 to ((Array.length Sys.argv - 1) / 2) - 1 do
    let s = String.concat "+" (List.init (int_of_string Sys.argv.((2 * i) + 1)) (fun _ -> "1")) in
    let max_depth = match Sys.argv.((2 * i) + 2) with "-" -> None | l -> Some (Option.value (int_of_string_opt l) ~default:max_int) in
    (match parse_sum ?max_depth s with
     | v -> Printf.printf "%d\n" (String.length (to_sexp_sum v))
     | exception Parse_error e -> print_endline (string_of_parse_error e));
    let rec go toks cp =
      match cp, toks with
      | InputNeeded _, tok :: toks -> go toks (offer cp tok)
      | Accepted (v, _), _ -> Printf.printf "%d\n" (String.length (to_sexp_sum v))
      | Rejected (e, _), _ -> Printf.printf "1:1: %s\n" e.message
      | _ -> go toks (resume cp)
    in
    let start = start_sum () in
    go (tokenize s) (match max_depth with Some n -> with_max_depth n start | None -> start)
  done
"#;

const TS: &str = r#"
import { ParseError, parseSum, startSum, toSexpSum, tokenize } from "./depth.ts";
const args = process.argv.slice(2);
for (let i = 0; i < args.length; i += 2) {
  const s = Array(Number(args[i])).fill("1").join("+");
  const options = args[i + 1] === "-" ? {} : { maxDepth: Number(args[i + 1]) };
  let out;
  try {
    out = String(toSexpSum(parseSum(s, options)).length);
  } catch (e) {
    if (!(e instanceof ParseError)) throw e;
    out = e.message;
  }
  console.log(out);
  let cp = startSum();
  if (options.maxDepth !== undefined) cp = cp.withMaxDepth(options.maxDepth);
  const toks = tokenize(s);
  let k = 0;
  while (cp.kind !== "Accepted" && cp.kind !== "Rejected") cp = cp.kind === "InputNeeded" ? cp.offer(toks[k++]) : cp.resume();
  console.log(cp.kind === "Accepted" ? String(toSexpSum(cp.value).length) : cp.error.message);
}
"#;

// (The limit is an int)
const JAVA: &str = r#"
import depth.Depth;

public class Main {
    public static void main(String[] args) {
        for (int i = 0; i < args.length; i += 2) {
            String s = "1" + "+1".repeat(Integer.parseInt(args[i]) - 1);
            var options = new Depth.ParseOptions();
            Depth.InputNeeded start = Depth.startSum();
            if (!args[i + 1].equals("-")) {
                int l = (int) Math.min(Long.parseLong(args[i + 1]), Integer.MAX_VALUE);
                options = options.maxDepth(l);
                start = start.withMaxDepth(l);
            }
            try {
                System.out.println(Depth.toSexp(Depth.parseSum(s, options)).length());
            } catch (Depth.ParseError e) {
                System.out.println(e.getMessage());
            }
            var toks = Depth.tokenize(s);
            int k = 0;
            for (Depth.Checkpoint cp = start; cp != null; ) {
                if (cp instanceof Depth.InputNeeded c) {
                    cp = c.offer(toks.get(k++));
                } else if (cp instanceof Depth.Shifting c) {
                    cp = c.resume();
                } else if (cp instanceof Depth.AboutToReduce c) {
                    cp = c.resume();
                } else if (cp instanceof Depth.HandlingError c) {
                    cp = c.resume();
                } else {
                    System.out.println(cp instanceof Depth.Accepted c ? "" + Depth.toSexp(c.value()).length() : "1:1: " + ((Depth.Rejected) cp).error().message());
                    cp = null;
                }
            }
        }
    }
}
"#;

const PYTHON: &str = r#"
import sys
import depth

args = sys.argv[1:]
for n, l in zip(args[::2], args[1::2]):
    s = "+".join(["1"] * int(n))
    options = {} if l == "-" else {"max_depth": int(l)}
    try:
        print(len(depth.to_sexp(depth.parse_sum(s, **options))))
    except depth.ParseError as e:
        print(e)
    cp = depth.start_sum()
    if l != "-":
        cp = cp.with_max_depth(int(l))
    toks = depth.tokenize(s)
    while not isinstance(cp, (depth.Accepted, depth.Rejected)):
        cp = cp.offer(next(toks)) if isinstance(cp, depth.InputNeeded) else cp.resume()
    print(len(depth.to_sexp(cp.value)) if isinstance(cp, depth.Accepted) else cp.error)
"#;

fn compile(spec: &str, target: &str) -> Vec<(String, String)> {
    let files = polypact::compile_target(target, "depth.polypact", spec).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    files.into_iter().map(|f| (f.path, f.contents)).collect()
}

fn check(tool: &str, target: &str, driver: (&str, &str), commands: &[Vec<&str>], run: &dyn Fn(&Path) -> Command) {
    check_spec(SPEC, tool, target, driver, commands, run);
    // (The states of the handlers at the start)
    let main = driver.1.replace("start_sum(a)", if tool == "c" { "start_sum(a, NULL)" } else { "start_sum(a)" });
    let main = main.replace("start_sum(&a)", "start_sum(&a, None)").replace("StartSum()", "StartSum(nil)").replace("Accepted (v, _),", "Accepted (v, _, _),");
    check_spec(&with_effects(), tool, target, (driver.0, &main), commands, run);
}

fn check_spec(spec: &str, tool: &str, target: &str, driver: (&str, &str), commands: &[Vec<&str>], run: &dyn Fn(&Path) -> Command) {
    if !have(tool) {
        return;
    }
    let mut files = compile(spec, target);
    if target == "go" {
        files[0].0 = "depth/depth.go".into();
        files.push(("go.mod".into(), "module depthtest\n\ngo 1.21\n".into()));
    }
    files.push((driver.0.into(), driver.1.into()));
    let files: Vec<(&str, &str)> = files.iter().map(|(p, c)| (p.as_str(), c.as_str())).collect();
    let dir: PathBuf = build(&format!("depth-limit-{}{}", tool, if spec == SPEC { "" } else { "-effects" }), &files, commands);
    let mut c = run(&dir);
    // The drivers print what they parsed, which takes stack for each level: TypeScript and Java have less of it
    let deep = |n: &str| n == "20000" && matches!(target, "ts" | "java");
    let cases: Vec<_> = CASES.iter().filter(|c| !deep(c.0)).collect();
    cases.iter().for_each(|(n, limit, _)| {
        c.args([n, limit]);
    });
    let r = c.current_dir(&dir).run();
    let (out, err) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    assert!(r.status.success(), "{}: {}{}", tool, out, err);
    // From the parse function and from the checkpoints
    let want: String = cases.iter().map(|c| format!("{}\n{}\n", c.2, c.2)).collect();
    assert_eq!(out, want, "{}", tool);
}

fn program(dir: &Path) -> Command {
    Command::new(dir.join("driver"))
}

#[test]
fn limit_c() {
    check("c", "c", ("main.c", C), &[vec!["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "main.c", "depth.c", "-o", "driver"]], &program);
}

#[test]
fn limit_cpp() {
    let cxx = cxx();
    check("cpp", "cpp", ("main.cpp", CPP), &[vec![&cxx, "-std=c++17", "-Wall", "-Wextra", "-Werror", "main.cpp", "depth.cpp", "-o", "driver"]], &program);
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
    check("ocaml", "ocaml", ("main.ml", OCAML), &[vec!["ocamlopt", "depth.ml", "main.ml", "-o", "driver"]], &program);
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
    check("java", "java", ("Main.java", JAVA), &[vec!["javac", "-d", "classes", "Main.java", "depth/Depth.java"]], &|_| {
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

/// `polypact run --max-depth`
#[test]
fn limit_run() {
    let file = std::env::temp_dir().join(format!("polypact-depth-limit-{}.polypact", std::process::id()));
    for spec in [SPEC, &with_effects()] {
        std::fs::write(&file, spec).unwrap();
        for &(n, limit, want) in CASES.iter().filter(|c| c.1 != "0") {
            let text = vec!["1"; n.parse().unwrap()].join("+");
            let mut c = Command::new(env!("CARGO_BIN_EXE_polypact"));
            c.arg("run").arg(&file).args(["--compact", "-e", &text]);
            if limit != "-" {
                c.args(["--max-depth", limit]);
            }
            let r = c.output().unwrap();
            let (out, err) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
            let got = if r.status.success() { out.trim().len().to_string() } else { err.replace("error: ", "").replace("<-e>:", "").trim().to_string() };
            assert_eq!(got, want, "{} {}", n, limit);
        }
    }
    let _ = std::fs::remove_file(&file);
}

/// An S-expression takes memory for its length, not for its length times the depth. (2 GB before)
#[test]
fn sexp_of_a_deep_value() {
    if !have("c") || !cfg!(target_os = "linux") {
        return;
    }
    let spec = "grammar Deep\ntype T = N(string) | G(List<T>)\ntoken A(string) = /[a-z]+/\ntoken \"(\" \")\"\nskip / /\nstart t\nrule t = | a=A -> N(a) | \"(\" xs=t* \")\" -> G(xs)\n";
    let main = r#"
#include "deep.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
int main(void) {
    struct rlimit limit = {400u << 20, 400u << 20};
    setrlimit(RLIMIT_AS, &limit);
    size_t deep = 900, items = 100000, n = 0;
    char *s = malloc(2 * deep + 2 * items);
    while (n < deep) s[n++] = '(';
    for (size_t k = 0; k < items; k++) s[n++] = 'a', s[n++] = ' ';
    while (n < 2 * deep + 2 * items) s[n++] = ')';
    DeepArena *a = deep_arena_new();
    DeepT *v;
    if (!deep_parse_t(a, s, n, NULL, &v, NULL)) return 1;
    printf("%zu\n", strlen(deep_sexp_t(a, v)));
    return 0;
}
"#;
    let files = polypact::compile_target("c", "deep.polypact", spec).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let mut files: Vec<(&str, &str)> = files.iter().map(|f| (f.path.as_str(), f.contents.as_str())).collect();
    files.push(("main.c", main));
    let dir = build("deep-sexp", &files, &[vec!["gcc", "-std=gnu11", "-O1", "main.c", "deep.c", "-o", "driver"]]);
    let r = program(&dir).run();
    // (N "a") for each item, and a space between two; (G [...]) for each level
    assert_eq!(String::from_utf8_lossy(&r.stdout), format!("{}\n", 100_000 * 8 - 1 + 900 * 6), "{}", String::from_utf8_lossy(&r.stderr));
}
