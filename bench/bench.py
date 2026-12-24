#!/usr/bin/env python3
"""Parser runtime benchmark: the C parser (examples/c/c.polypact with std = c11) on a generated input,
in every target language.

Usage: python3 bench/bench.py [--size N] [--only python,cython,go,rust,c,cpp,java,ocaml,ts] [--memory]

Builds polypact (release), generates the C parser for each language into a temporary
directory, and prints the best of three wall-clock times for tokenizing and for parsing.
`cython` is the Python parser with its extension module `_polypact_c` (`--cython`).
Rust, C and C++ parse into a new arena each time, which is freed with the result.
Java's times are taken after five warm-up runs of each (the JIT compiles the hot code); its
first, cold parse (class loading, table decoding, interpreted code) is printed after them.

With `--memory` it prints instead the peak resident memory of a process that parses the input once,
and of the same process without the parse (it only reads the input), which is what the language's
runtime and the program take.
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import textwrap
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def make_input(n: int) -> str:
    out = []
    for i in range(n):
        out.append(textwrap.dedent(f"""\
            struct s{i} {{ int a; char *b[4]; unsigned long c; }};
            static int f{i}(int a, int b, struct s{i} *p) {{
                int x = a * 3 + b, y[10] = {{1, 2, 3}};
                for (int i = 0; i < 10; i++) {{
                    x += i * (a - b) / 2 + y[i % 3];
                    if (x > 100 && p->a != 0) x = x % 7; else x = -x;
                }}
                while (x < 0) {{ x = (x << 1) | 1; p->c = sizeof(struct s{i}) + x; }}
                switch (x) {{ case 1: return g(x, a, b + 1); default: break; }}
                return p->b[0][0] ? x : (int)p->c;
            }}
            """))
    return "".join(out)


PY = """
import sys, time
sys.setrecursionlimit(100000)
import c as m
F = m.Features(std=m.Std.C11)
src = open(sys.argv[1]).read()
if sys.argv[-1] in ("once", "none"):
    if sys.argv[-1] == "once":
        m.parse_translation_unit(src, features=F)
    sys.exit()
if (m._SPEEDUPS is not None) != (sys.argv[2] == "cython"):
    sys.exit("the extension module is " + ("not used" if m._SPEEDUPS is None else "used"))
def best(f):
    ts = []
    for _ in range(3):
        t = time.perf_counter(); f(); ts.append(time.perf_counter() - t)
    return min(ts)
print(f"{best(lambda: list(m.tokenize(src, features=F))):.4f} {best(lambda: m.parse_translation_unit(src, features=F)):.4f}")
"""

GO = """package main

import (
	"fmt"
	"os"
	"time"

	c "bench/c"
)

func best(f func()) float64 {
	b := 1e9
	for i := 0; i < 3; i++ {
		t := time.Now()
		f()
		if d := time.Since(t).Seconds(); d < b {
			b = d
		}
	}
	return b
}

func main() {
	data, _ := os.ReadFile(os.Args[1])
	src := string(data)
	if len(os.Args) > 2 {
		if os.Args[2] == "once" {
			if _, err := c.ParseTranslationUnit(src, &c.ParseOptions{Features: c.Features{Std: c.StdC11}}); err != nil {
				panic(err)
			}
		}
		return
	}
	lex := best(func() { c.Tokenize(src, c.Features{Std: c.StdC11}) })
	parse := best(func() {
		if _, err := c.ParseTranslationUnit(src, &c.ParseOptions{Features: c.Features{Std: c.StdC11}}); err != nil {
			panic(err)
		}
	})
	fmt.Printf("%.4f %.4f\\n", lex, parse)
}
"""

RS = """mod c;
use std::time::Instant;

fn best(f: &mut dyn FnMut()) -> f64 {
    let mut b = f64::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        f();
        b = b.min(t.elapsed().as_secs_f64());
    }
    b
}

fn main() {
    let src = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let f = c::Features { std: c::Std::C11, gnu: false };
    let parse = || {
        let a = c::Arena::new();
        std::hint::black_box(c::ParseOptions { features: f, ..Default::default() }.parse_translation_unit(&a, &src).value.unwrap());
    };
    if let Some(mode) = std::env::args().nth(2) {
        if mode == "once" {
            parse();
        }
        return;
    }
    let lex = best(&mut || {
        let a = c::Arena::new();
        std::hint::black_box(c::tokenize(&a, &src, f));
    });
    println!("{:.4} {:.4}", lex, best(&mut || parse()));
}
"""

C = """#define _POSIX_C_SOURCE 199309L
#include "c.h"
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static double now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec * 1e-9;
}

int main(int argc, char **argv) {
    FILE *f = fopen(argv[1], "rb");
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *src = malloc((size_t)n + 1);
    if (fread(src, 1, (size_t)n, f) != (size_t)n) return 1;
    src[n] = 0;
    CFeatures F = {.std = C_STD_C11};
    CParseOptions options = {.features = F};
    if (argc > 2) {
        CArena *a = c_arena_new();
        CTranslationUnit *out;
        bool ok = argv[2][0] == 'n' || c_parse_translation_unit(a, src, (size_t)n, &options, &out, NULL);
        c_arena_free(a);
        return ok ? 0 : 2;
    }
    double lex = 1e9, parse = 1e9;
    for (int i = 0; i < 3; i++) {
        CArena *a = c_arena_new();
        double t = now();
        c_tokenize(a, src, (size_t)n, F);
        double d = now() - t;
        if (d < lex) lex = d;
        c_arena_free(a);
    }
    for (int i = 0; i < 3; i++) {
        CArena *a = c_arena_new();
        CTranslationUnit *out;
        double t = now();
        if (!c_parse_translation_unit(a, src, (size_t)n, &options, &out, NULL)) return 2;
        double d = now() - t;
        if (d < parse) parse = d;
        c_arena_free(a);
    }
    printf("%.4f %.4f\\n", lex, parse);
    return 0;
}
"""

CPP = """#include "c.hpp"
#include <chrono>
#include <cstdio>
#include <fstream>
#include <iterator>
#include <string>

static double now() {
    return std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

int main(int argc, char** argv) {
    std::ifstream f(argv[1], std::ios::binary);
    std::string src((std::istreambuf_iterator<char>(f)), std::istreambuf_iterator<char>());
    c::Features F = c::Features().with_std_(c::Std::C11);
    c::ParseOptions options;
    options.features = F;
    if (argc > 2) {
        c::Arena arena;
        return argv[2][0] == 'n' || c::parse_translation_unit(arena, src, options).ok() ? 0 : 2;
    }
    double lex = 1e9, parse = 1e9;
    for (int i = 0; i < 3; i++) {
        double t = now();
        c::Arena arena;  // timed with its release, like the other languages' drops
        auto toks = c::tokenize(arena, src, F);
        double d = now() - t;
        if (d < lex) lex = d;
    }
    for (int i = 0; i < 3; i++) {
        double t = now();
        bool ok;
        {
            c::Arena arena;
            ok = c::parse_translation_unit(arena, src, options).ok();
        }
        double d = now() - t;
        if (!ok) return 2;
        if (d < parse) parse = d;
    }
    std::printf("%.4f %.4f\\n", lex, parse);
    return 0;
}
"""

JAVA = """import c.C;
import java.nio.file.Files;
import java.nio.file.Path;

public class Bench {
    static final C.Features F = new C.Features().withStd(C.Std.C11);
    static final C.ParseOptions O = new C.ParseOptions().features(F);

    static volatile Object sink; // so that the JIT cannot drop the work

    static double time(java.util.function.Supplier<Object> f) {
        long t = System.nanoTime();
        sink = f.get();
        return (System.nanoTime() - t) / 1e9;
    }

    static double best(java.util.function.Supplier<Object> f) {
        for (int i = 0; i < 5; i++) {
            sink = f.get();
        }
        double b = 1e9;
        for (int i = 0; i < 3; i++) {
            b = Math.min(b, time(f));
        }
        return b;
    }

    public static void main(String[] args) throws Exception {
        String src = Files.readString(Path.of(args[0]));
        if (args.length > 1) {
            if (args[1].equals("once")) sink = C.parseTranslationUnit(src, O);
            return;
        }
        double cold = time(() -> C.parseTranslationUnit(src, O));
        double lex = best(() -> C.tokenize(src, F));
        double parse = best(() -> C.parseTranslationUnit(src, O));
        System.out.printf("%.4f %.4f %.4f%n", lex, parse, cold);
    }
}
"""

OCAML = """let read p = let ic = open_in_bin p in let s = really_input_string ic (in_channel_length ic) in close_in ic; s
let best f =
  let b = ref infinity in
  for _ = 1 to 3 do
    let t = Unix.gettimeofday () in
    f ();
    b := min !b (Unix.gettimeofday () -. t)
  done;
  !b
let () =
  let src = read Sys.argv.(1) in
  let features = { C.default_features with C.std = `C11 } in
  let parse () = ignore (Sys.opaque_identity (C.parse_translation_unit ~features src)) in
  if Array.length Sys.argv > 2 then (if Sys.argv.(2) = "once" then parse ())
  else begin
    let lex = best (fun () -> ignore (Sys.opaque_identity (C.tokenize ~features src))) in
    Printf.printf "%.4f %.4f\\n" lex (best parse)
  end
"""

TS = """import * as m from "./c.ts";
import { readFileSync } from "node:fs";
const src = readFileSync(process.argv[2], "utf8");
const o = { features: { std: "c11" } };
function best(f) {
  let b = Infinity;
  for (let i = 0; i < 3; i++) {
    const t = performance.now();
    f();
    b = Math.min(b, (performance.now() - t) / 1000);
  }
  return b;
}
if (process.argv[3]) {
  if (process.argv[3] === "once") m.parseTranslationUnit(src, o);
} else {
  const lex = best(() => m.tokenize(src, o));
  console.log(lex.toFixed(4), best(() => m.parseTranslationUnit(src, o)).toFixed(4));
}
"""


# Runs its arguments and prints the peak of their resident memory in MB. (A child of this script would
# count the memory of Python itself, which it starts from. 64-bit Linux and macOS only)
PEAK = """
extern "C" {
    fn getrusage(who: i32, r: *mut [i64; 18]) -> i32;
}
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ok = std::process::Command::new(&args[0]).args(&args[1..]).status().unwrap().success();
    let mut r = [0; 18];
    unsafe { getrusage(-1, &mut r) }; // RUSAGE_CHILDREN; ru_maxrss follows two times
    println!("{}", r[4] as f64 * if cfg!(target_os = "macos") { 1.0 } else { 1024.0 } / 1e6);
    std::process::exit(!ok as i32);
}
"""


def run(cmd, cwd):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"{' '.join(cmd)} failed:\n{r.stdout}{r.stderr}")
    return r.stdout.strip()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--size", type=int, default=2000, help="number of generated functions")
    ap.add_argument("--only", default="python,cython,go,rust,c,cpp,java,ocaml,ts")
    ap.add_argument("--rounds", type=int, default=2, help="times to run each language's program")
    ap.add_argument("--jobs", type=int, default=2, help="parsers to build at the same time")
    ap.add_argument("--memory", action="store_true", help="measure peak memory instead of time")
    args = ap.parse_args()
    langs = args.only.split(",")
    run(["cargo", "build", "--release", "-q"], ROOT)
    tmp = tempfile.mkdtemp(prefix="polypact-bench-")
    try:
        src = make_input(args.size)
        inp = os.path.join(tmp, "input.c")
        with open(inp, "w") as f:
            f.write(src)
        print(f"input: {len(src) // 1024} KiB, {src.count(chr(10))} lines", flush=True)
        # Build side by side; then measure one program at a time, in rounds, so that a busy moment
        # of the machine does not hit one language only
        with ThreadPoolExecutor(args.jobs) as pool:
            cmds = dict(zip(langs, pool.map(lambda lang: build(lang, tmp, inp), langs)))
        if args.memory:
            with open(os.path.join(tmp, "peak.rs"), "w") as f:
                f.write(PEAK)
            run(["rustc", "--edition", "2021", "-O", "peak.rs"], tmp)
            peak = os.path.join(tmp, "peak")
            print(f"{'language':<8} {'one parse':>10} {'no parse':>10}  (peak resident memory, MB)")
            for lang in langs:
                once, none = (
                    min(float(run([peak, *cmds[lang], mode], os.path.join(tmp, lang))) for _ in range(args.rounds))
                    for mode in ("once", "none")
                )
                print(f"{lang:<8} {once:>10.1f} {none:>10.1f}")
            return
        times = {lang: [] for lang in langs}
        for _ in range(args.rounds):
            for lang in langs:
                times[lang].append([float(x) for x in run(cmds[lang], os.path.join(tmp, lang)).split()])
        print(f"{'language':<8} {'tokenize':>9} {'parse':>9}  (seconds, parse includes tokenizing)")
        for lang in langs:
            lex, parse, *rest = map(min, zip(*times[lang]))
            note = f"  (first parse, cold: {rest[0]:.3f})" if lang == "java" else ""
            print(f"{lang:<8} {lex:>9.3f} {parse:>9.3f}{note}")
    finally:
        shutil.rmtree(tmp)


def build(lang: str, tmp: str, inp: str) -> list[str]:
    """Generate and compile the parser and its driver in tmp/lang; the command that measures it."""
    d = os.path.join(tmp, lang)
    os.makedirs(d)

    def gen(target, out=d, *flags):
        exe = os.path.join(ROOT, "target", "release", "polypact")
        run([exe, "build", os.path.join(ROOT, "examples", "c", "c.polypact"), "--target", target, "-o", out, *flags], ROOT)

    def write(name, text):
        with open(os.path.join(d, name), "w") as f:
            f.write(text)

    if lang in ("python", "cython"):
        gen("python", d, *["--cython"] * (lang == "cython"))
        if lang == "cython":
            run([sys.executable, "-m", "Cython.Build.Cythonize", "-i", "-3", "_polypact_c.pyx"], d)
        write("bench.py", PY)
        return [sys.executable, "bench.py", inp, lang]
    if lang == "go":
        os.makedirs(os.path.join(d, "c"))
        gen("go", os.path.join(d, "c"))
        write("go.mod", "module bench\n\ngo 1.21\n")
        write("main.go", GO)
        run(["go", "build", "-o", "bench", "."], d)
    elif lang == "rust":
        gen("rust")
        write("main.rs", RS)
        run(["rustc", "--edition", "2021", "-O", "main.rs", "-o", "bench"], d)
    elif lang == "c":
        gen("c")
        write("main.c", C)
        run(["gcc", "-std=c11", "-O2", "main.c", "c.c", "-o", "bench"], d)
    elif lang == "cpp":
        gen("cpp")
        write("main.cpp", CPP)
        run(["g++", "-std=c++17", "-O2", "main.cpp", "c.cpp", "-o", "bench"], d)
    elif lang == "java":
        gen("java")
        write("Bench.java", JAVA)
        run(["javac", "-d", "classes", "Bench.java", "c/C.java"], d)
        return ["java", "-cp", "classes", "Bench", inp]
    elif lang == "ocaml":
        gen("ocaml")
        write("main.ml", OCAML)
        run(["ocamlopt", "-w", "-a", "-I", "+unix", "unix.cmxa", "c.ml", "main.ml", "-o", "bench"], d)
    elif lang == "ts":
        gen("ts")
        write("package.json", '{"type": "module"}\n')
        write("bench.mjs", TS)
        return ["node", "--experimental-strip-types", "--no-warnings", "bench.mjs", inp]
    else:
        sys.exit(f"unknown language {lang}")
    return ["./bench", inp]


if __name__ == "__main__":
    main()
