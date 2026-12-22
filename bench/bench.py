#!/usr/bin/env python3
"""Parser runtime benchmark: the C11 parser on a generated input, in every target language.

Usage: python3 bench/bench.py [--size N] [--only python,go,rust,c]

Builds polyacc (release), generates the C11 parser for each language into a temporary
directory, and prints the best of three wall-clock times for tokenizing and for parsing.
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import textwrap
import time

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
import c11
src = open(sys.argv[1]).read()
def best(f):
    ts = []
    for _ in range(3):
        t = time.perf_counter(); f(); ts.append(time.perf_counter() - t)
    return min(ts)
print(f"{best(lambda: list(c11.tokenize(src))):.4f} {best(lambda: c11.parse_translation_unit(src)):.4f}")
"""

GO = """package main

import (
	"fmt"
	"os"
	"time"

	"bench/c11"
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
	lex := best(func() { c11.Tokenize(src) })
	parse := best(func() {
		if _, err := c11.ParseTranslationUnit(src); err != nil {
			panic(err)
		}
	})
	fmt.Printf("%.4f %.4f\\n", lex, parse)
}
"""

RS = """mod c11;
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
    let lex = best(&mut || { std::hint::black_box(c11::tokenize(&src)); });
    let parse = best(&mut || { c11::parse_translation_unit(&src).unwrap(); });
    println!("{:.4} {:.4}", lex, parse);
}
"""

C = """#define _POSIX_C_SOURCE 199309L
#include "c11.h"
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static double now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec * 1e-9;
}

int main(int argc, char **argv) {
    (void)argc;
    FILE *f = fopen(argv[1], "rb");
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *src = malloc((size_t)n + 1);
    if (fread(src, 1, (size_t)n, f) != (size_t)n) return 1;
    src[n] = 0;
    double lex = 1e9, parse = 1e9;
    for (int i = 0; i < 3; i++) {
        C11Arena *a = c11_arena_new();
        double t = now();
        c11_tokenize(a, src, (size_t)n);
        double d = now() - t;
        if (d < lex) lex = d;
        c11_arena_free(a);
    }
    for (int i = 0; i < 3; i++) {
        C11Arena *a = c11_arena_new();
        C11TranslationUnit *out;
        C11SyntaxError *err = NULL;
        double t = now();
        if (!c11_parse_translation_unit(a, src, (size_t)n, &out, &err)) return 2;
        double d = now() - t;
        if (d < parse) parse = d;
        c11_arena_free(a);
    }
    printf("%.4f %.4f\\n", lex, parse);
    return 0;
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
    ap.add_argument("--only", default="python,go,rust,c")
    args = ap.parse_args()
    langs = args.only.split(",")
    run(["cargo", "build", "--release", "-q"], ROOT)
    exe = os.path.join(ROOT, "target", "release", "polyacc")
    spec = os.path.join(ROOT, "examples", "c11.polyacc")
    tmp = tempfile.mkdtemp(prefix="polyacc-bench-")
    try:
        src = make_input(args.size)
        inp = os.path.join(tmp, "input.c")
        with open(inp, "w") as f:
            f.write(src)
        print(f"input: {len(src) // 1024} KiB, {src.count(chr(10))} lines")
        print(f"{'language':<8} {'tokenize':>9} {'parse':>9}  (seconds, parse includes tokenizing)")
        for lang in langs:
            d = os.path.join(tmp, lang)
            os.makedirs(d)
            if lang == "python":
                run([exe, "build", spec, "--target", "python", "-o", d], ROOT)
                open(os.path.join(d, "bench.py"), "w").write(PY)
                out = run([sys.executable, "bench.py", inp], d)
            elif lang == "go":
                os.makedirs(os.path.join(d, "c11"))
                run([exe, "build", spec, "--target", "go", "-o", os.path.join(d, "c11")], ROOT)
                open(os.path.join(d, "go.mod"), "w").write("module bench\n\ngo 1.21\n")
                open(os.path.join(d, "main.go"), "w").write(GO)
                run(["go", "build", "-o", "bench", "."], d)
                out = run(["./bench", inp], d)
            elif lang == "rust":
                run([exe, "build", spec, "--target", "rust", "-o", d], ROOT)
                open(os.path.join(d, "main.rs"), "w").write(RS)
                run(["rustc", "--edition", "2021", "-O", "main.rs", "-o", "bench"], d)
                out = run(["./bench", inp], d)
            elif lang == "c":
                run([exe, "build", spec, "--target", "c", "-o", d], ROOT)
                open(os.path.join(d, "main.c"), "w").write(C)
                run(["gcc", "-std=c11", "-O2", "main.c", "c11.c", "-o", "bench"], d)
                out = run(["./bench", inp], d)
            else:
                sys.exit(f"unknown language {lang}")
            lex, parse = out.split()
            print(f"{lang:<8} {float(lex):>9.3f} {float(parse):>9.3f}")
    finally:
        shutil.rmtree(tmp)


if __name__ == "__main__":
    main()
