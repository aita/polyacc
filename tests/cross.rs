//! Cross-language conformance tests: the same inputs are parsed by the generated Python, Go, Rust, C and TypeScript parsers,
//! and the outputs (S-expressions of the results, error lists, and first-error messages) must be identical.
//!
//! Inputs are the hand-written cases in `tests/cross/<spec>.inputs` plus random token sequences.
//! The shared output must also match `tests/cross/<spec>.expected`, so a change that alters every
//! language the same way is caught too. To update it, run `BLESS=1 cargo test --test cross`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

fn has(cmd: &str, arg: &str) -> bool {
    Command::new(cmd).arg(arg).output().map(|o| o.status.success()).unwrap_or(false)
}

/// Deterministic pseudo-random numbers (no external crates).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct Spec {
    path: &'static str,
    /// Start symbols as (rule name, Go function suffix)
    starts: &'static [(&'static str, &'static str)],
    /// Vocabulary for random inputs
    vocab: &'static [&'static str],
    py_externs: &'static str,
    go_externs: &'static str,
    rs_externs: &'static str,
    c_externs: &'static str,
    /// OCaml: definitions before the driver's code, ending with `let x : externs = ...` if the
    /// spec has externs
    ml_externs: &'static str,
    /// OCaml: each configuration of `features` as a value of the generated `features` type
    ml_features: &'static [&'static str],
    /// For a spec with features: each configuration to test, as a value of the generated `Features`
    /// type in (Python, Go, Rust, C). Every case runs in every configuration.
    features: &'static [[&'static str; 4]],
}

const PY_DRIVER: &str = r##"
import json, sys
import MODULE as m

EXTERNS

FEATS

def emit(start: str, src: str) -> None:
    out = []
    start, _, k = start.partition("@")
    kw = {"features": FEATURES[int(k)]} if k else {}
    r = getattr(m, "try_parse_" + start)(src, *X, **kw)
    out.append("accepted" if r.accepted else "rejected")
    if r.accepted:
        out.append("value " + m.to_sexp(r.value))
    for e in r.errors:
        out.append("error " + m.to_sexp(e))
    for d in r.diagnostics:
        ds = "-" if d.diagnostic is None else m.to_sexp(d.diagnostic)
        out.append(f"report {d.level} {d.loc.start} {ds} {d.message}")
    try:
        v = getattr(m, "parse_" + start)(src, *X, **kw)
        out.append("strict ok " + m.to_sexp(v))
    except m.ParseError as e:
        out.append("strict error " + str(e))
    toks = [f"{t.kind}:{t.loc}" for t in m.tokenize(src, *X, **(kw if TOKENS_VARY else {}))]
    out.append("tokens " + " ".join(toks))
    print("\n".join(out))

for i, line in enumerate(open(sys.argv[1], encoding="utf-8")):
    start, src = json.loads(line)
    print(f"# {i}")
    emit(start, src)
"##;

const GO_DRIVER: &str = r##"package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"strings"

	m "gotest/PKG"
)

EXTERNS

FEATS

func emit(start, src string) {
FEATSETUP
	var out []string
	var accepted bool
	var value any
	var errs []*m.SyntaxError
	var diags []m.Report
	var sv any
	var serr error
	switch start {
CASES
	default:
		panic("unknown start " + start)
	}
	if accepted {
		out = append(out, "accepted", "value "+m.ToSexp(value))
	} else {
		out = append(out, "rejected")
	}
	for _, e := range errs {
		out = append(out, "error "+m.ToSexp(e))
	}
	for _, d := range diags {
		ds := "-"
		if d.Diagnostic != nil {
			ds = m.ToSexp(d.Diagnostic)
		}
		out = append(out, fmt.Sprintf("report %s %s %s %s", d.Level, d.Loc.Start, ds, d.Message))
	}
	if serr != nil {
		out = append(out, "strict error "+serr.Error())
	} else {
		out = append(out, "strict ok "+m.ToSexp(sv))
	}
	var toks []string
	for _, t := range m.Tokenize(src TXARG) {
		toks = append(toks, fmt.Sprintf("%d:%s", t.Kind, t.Loc))
	}
	out = append(out, "tokens "+strings.Join(toks, " "))
	fmt.Println(strings.Join(out, "\n"))
}

func main() {
	f, err := os.Open(os.Args[1])
	if err != nil {
		panic(err)
	}
	sc := bufio.NewScanner(f)
	sc.Buffer(make([]byte, 1<<20), 1<<20)
	i := 0
	for sc.Scan() {
		var c [2]string
		if err := json.Unmarshal(sc.Bytes(), &c); err != nil {
			panic(err)
		}
		fmt.Printf("# %d\n", i)
		emit(c[0], c[1])
		i++
	}
}
"##;

const RS_DRIVER: &str = r##"mod MODULE;
use MODULE as m;

EXTERNS

/// Parse one JSON line of the form ["start", "input"].
fn json_pair(line: &str) -> (String, String) {
    let mut out = Vec::new();
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        loop {
            match it.next().unwrap() {
                '"' => break,
                '\\' => match it.next().unwrap() {
                    'n' => s.push('\n'),
                    't' => s.push('\t'),
                    'r' => s.push('\r'),
                    'u' => {
                        let h: String = (0..4).map(|_| it.next().unwrap()).collect();
                        s.push(char::from_u32(u32::from_str_radix(&h, 16).unwrap()).unwrap());
                    }
                    c => s.push(c),
                },
                c => s.push(c),
            }
        }
        out.push(s);
    }
    (out[0].clone(), out[1].clone())
}

FEATS

fn emit(start: &str, src: &str) {
FEATSETUP
    let mut out: Vec<String> = Vec::new();
    let (accepted, value, errs, diags, strict): (bool, Option<String>, Vec<String>, Vec<String>, String) = match start {
CASES
        _ => panic!("unknown start {}", start),
    };
    if accepted {
        out.push("accepted".into());
        out.push(format!("value {}", value.unwrap()));
    } else {
        out.push("rejected".into());
    }
    for e in errs {
        out.push(format!("error {}", e));
    }
    for d in diags {
        out.push(d);
    }
    out.push(strict);
    let toks: Vec<String> = m::tokenize(src TXARG).iter().map(|t| format!("{}:{}", t.kind, t.loc)).collect();
    let arena = m::Arena::new();
    let toks_in: Vec<String> = m::tokenize_in(&arena, src TXARG).iter().map(|t| format!("{}:{}", t.kind, t.loc)).collect();
    if toks_in != toks {
        out.push(format!("ARENA MISMATCH tokens {}", toks_in.join(" ")));
    }
    out.push(format!("tokens {}", toks.join(" ")));
    println!("{}", out.join("\n"));
}

fn main() {
    let path = std::env::args().nth(1).unwrap();
    for (i, line) in std::fs::read_to_string(path).unwrap().lines().enumerate() {
        let (start, src) = json_pair(line);
        println!("# {}", i);
        emit(&start, &src);
    }
}
"##;

const C_DRIVER: &str = r##"#include "MODULE.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

EXTERNS

/* Parse a JSON string starting at *p (just after the opening quote) into buf. */
static char *json_str(const char **p) {
    const char *s = *p;
    char *out = malloc(strlen(s) * 3 + 1);
    size_t n = 0;
    while (*s != '"') {
        if (*s != '\\') {
            out[n++] = *s++;
            continue;
        }
        s++;
        switch (*s++) {
        case 'n': out[n++] = '\n'; break;
        case 't': out[n++] = '\t'; break;
        case 'r': out[n++] = '\r'; break;
        case 'u': {
            unsigned c = (unsigned)strtoul((char[]){s[0], s[1], s[2], s[3], 0}, NULL, 16);
            s += 4;
            if (c < 0x80) {
                out[n++] = (char)c;
            } else if (c < 0x800) {
                out[n++] = (char)(0xC0 | (c >> 6));
                out[n++] = (char)(0x80 | (c & 0x3F));
            } else {
                out[n++] = (char)(0xE0 | (c >> 12));
                out[n++] = (char)(0x80 | ((c >> 6) & 0x3F));
                out[n++] = (char)(0x80 | (c & 0x3F));
            }
            break;
        }
        default: out[n++] = s[-1]; break;
        }
    }
    out[n] = 0;
    *p = s + 1;
    return out;
}

FEATS

static void emit(const char *start, const char *src) {
FEATSETUP
    PArena *a = P_arena_new();
    size_t len = strlen(src);
    if (0) {
    }
CASES
    else {
        abort();
    }
    PTokens toks = P_tokenize(a, src, len TXARG);
    printf("tokens");
    for (size_t i = 0; i < toks.len; i++) {
        printf("%s%d:%s", i ? " " : " ", toks.items[i].kind, P_loc_string(a, toks.items[i].loc));
    }
    printf("\n");
    P_arena_free(a);
}

int main(int argc, char **argv) {
    (void)argc;
    FILE *f = fopen(argv[1], "rb");
    fseek(f, 0, SEEK_END);
    long size = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *data = malloc((size_t)size + 1);
    if (fread(data, 1, (size_t)size, f) != (size_t)size) abort();
    data[size] = 0;
    fclose(f);
    int i = 0;
    for (char *line = data; *line; i++) {
        char *nl = strchr(line, '\n');
        *nl = 0;
        const char *p = strchr(line, '"') + 1;
        char *start = json_str(&p);
        p = strchr(p, '"') + 1;
        char *src = json_str(&p);
        printf("# %d\n", i);
        emit(start, src);
        free(start);
        free(src);
        line = nl + 1;
    }
    free(data);
    return 0;
}
"##;

const ML_DRIVER: &str = r##"open MODULE

EXTERNS

FEATS

(* Parse one JSON line of the form ["start", "input"] *)
let json_pair (line : string) : string * string =
  let out = ref [] and i = ref 0 and n = String.length line in
  while !i < n do
    if line.[!i] <> '"' then incr i
    else begin
      incr i;
      let b = Buffer.create 64 in
      while line.[!i] <> '"' do
        (if line.[!i] <> '\\' then Buffer.add_char b line.[!i]
         else begin
           incr i;
           match line.[!i] with
           | 'n' -> Buffer.add_char b '\n'
           | 't' -> Buffer.add_char b '\t'
           | 'r' -> Buffer.add_char b '\r'
           | 'u' ->
               Buffer.add_utf_8_uchar b (Uchar.of_int (int_of_string ("0x" ^ String.sub line (!i + 1) 4)));
               i := !i + 4
           | c -> Buffer.add_char b c
         end);
        incr i
      done;
      incr i;
      out := Buffer.contents b :: !out
    end
  done;
  match List.rev !out with [ a; b ] -> (a, b) | _ -> failwith "bad input line"

let emit (start : string) (src : string) =
FEATSETUP
  let out = Buffer.create 256 in
  let add s = Buffer.add_string out s; Buffer.add_char out '\n' in
  (match start with
CASES
  | _ -> failwith ("unknown start " ^ start));
  let toks = List.map (fun (t : token) -> string_of_int t.kind ^ ":" ^ string_of_loc t.loc) (tokenize TXARG src) in
  add ("tokens " ^ String.concat " " toks);
  print_string (Buffer.contents out)

let () =
  let ic = open_in_bin Sys.argv.(1) in
  let i = ref 0 in
  (try
     while true do
       let line = input_line ic in
       let start, src = json_pair line in
       Printf.printf "# %d\n" !i;
       emit start src;
       incr i
     done
   with End_of_file -> ());
  close_in ic
"##;

const TS_DRIVER: &str = r##"import * as m from "./MODULE.ts";
import { readFileSync } from "node:fs";

EXTERNS

FEATS

function emit(start: string, src: string): string {
FEATSETUP
  const out: string[] = [];
  let accepted: boolean;
  let value: string;
  let errors: readonly m.SyntaxErrorInfo[];
  let diags: readonly m.Report[];
  let strict: string;
  switch (start) {
CASES
    default:
      throw new Error("unknown start " + start);
  }
  if (accepted) {
    out.push("accepted", "value " + value);
  } else {
    out.push("rejected");
  }
  for (const e of errors) out.push("error " + m.toSexp(e));
  for (const d of diags) {
    const ds = d.diagnostic === null ? "-" : m.toSexp(d.diagnostic);
    out.push(`report ${d.level} ${d.loc.start} ${ds} ${d.message}`);
  }
  out.push(strict);
  out.push("tokens " + m.tokenize(src TXARG).map((t) => `${t.kind}:${t.loc}`).join(" "));
  return out.join("\n");
}

const lines = readFileSync(process.argv[2]!, "utf8").split("\n");
const outs: string[] = [];
for (let i = 0; i < lines.length; i++) {
  if (lines[i] === "") continue;
  const [start, src] = JSON.parse(lines[i]!) as [string, string];
  outs.push(`# ${i}`, emit(start, src));
}
process.stdout.write(outs.join("\n") + "\n");
"##;

/// What the TypeScript drivers need of Node, which has no type declarations without @types/node
const TS_NODE_DECLS: &str = r#"declare module "node:fs" {
  export function readFileSync(path: string, encoding: "utf8"): string;
}
declare const process: { readonly argv: readonly string[]; readonly stdout: { write(s: string): boolean } };
"#;

/// Type-check generated TypeScript (and a driver) with tsc: strict, no unchecked indexing, erasable
/// syntax only (so Node runs it with --experimental-strip-types), against the ES2022 library alone.
fn tsc(dir: &Path, files: &[&str]) {
    let mut args = vec![
        "--strict", "--noUncheckedIndexedAccess", "--erasableSyntaxOnly", "--noEmit", "--allowImportingTsExtensions", "--target", "es2022",
        "--module", "nodenext", "--lib", "es2022",
    ];
    args.extend(files);
    let r = Command::new("tsc").args(&args).current_dir(dir).output().unwrap();
    assert!(r.status.success(), "tsc failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// Run a TypeScript file with Node (type annotations stripped)
fn node_ts(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("node").args(["--experimental-strip-types", "--no-warnings"]).args(args).current_dir(dir).output().unwrap()
}

/// The TypeScript externs of the specs that have some, as in the other drivers' EXTERNS
fn ts_externs(name: &str) -> &'static str {
    match name {
        "feat" => {
            r#"const X: m.Externs = {
  hex(a0: string): bigint {
    return BigInt.asIntN(64, BigInt(a0));
  },
  mk(a0: string, a1: bigint): m.V {
    return m.P(m.S(a0), m.I(a1));
  },
};"#
        }
        "strs" => {
            r#"const X: m.Externs = {
  unescape(a0: string): string {
    let out = "";
    for (let i = 1; i < a0.length - 1; i++) {
      const c = a0[i]!;
      if (c !== "\\") {
        out += c;
        continue;
      }
      const d = a0[++i]!;
      if (d === "n") out += "\n";
      else if (d === "t") out += "\t";
      else if (d === "r") out += "\r";
      else if (d === '"' || d === "\\") out += d;
      else throw new m.ActionError("invalid escape sequence");
    }
    return out;
  },
};"#
        }
        _ => "",
    }
}

/// A TypeScript `Features` value from the settings of a Rust one (`std=c17`, `gnu=true`)
fn ts_features(f: &str) -> String {
    let parts: Vec<String> = rust_features(f)
        .iter()
        .map(|s| {
            let (k, v) = s.split_once('=').unwrap();
            if v == "true" || v == "false" {
                format!("{}: {}", k, v)
            } else {
                format!("{}: {:?}", k, v)
            }
        })
        .collect();
    format!("{{ {} }}", parts.join(", "))
}

const JAVA_DRIVER: &str = r##"import PKG.CLASS;
import PKG.CLASS.*;

import java.io.BufferedOutputStream;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

public class Main {
EXTERNS

FEATS

    static PrintStream out;

    static void emit(String start, String src) {
FEATSETUP
        List<String> lines = new ArrayList<>();
        boolean accepted;
        Object value;
        List<SyntaxError> errs;
        List<Report> diags;
        String strict;
        switch (start) {
CASES
            default -> throw new RuntimeException("unknown start " + start);
        }
        if (accepted) {
            lines.add("accepted");
            lines.add("value " + CLASS.toSexp(value));
        } else {
            lines.add("rejected");
        }
        for (SyntaxError e : errs) {
            lines.add("error " + CLASS.toSexp(e));
        }
        for (Report d : diags) {
            String ds = d.diagnostic().map(CLASS::toSexp).orElse("-");
            lines.add("report " + d.level() + " " + d.loc().start() + " " + ds + " " + d.message());
        }
        lines.add(strict);
        StringBuilder toks = new StringBuilder("tokens");
        for (Token t : CLASS.tokenize(src TXARG)) {
            toks.append(' ').append(t.kind()).append(':').append(t.loc());
        }
        lines.add(toks.toString());
        out.println(String.join("\n", lines));
    }

    /** Parse one JSON line of the form ["start", "input"]. */
    static String[] jsonPair(String line) {
        List<String> parts = new ArrayList<>();
        int i = 0;
        while (i < line.length()) {
            if (line.charAt(i++) != '"') {
                continue;
            }
            StringBuilder b = new StringBuilder();
            while (true) {
                char c = line.charAt(i++);
                if (c == '"') {
                    break;
                }
                if (c != '\\') {
                    b.append(c);
                    continue;
                }
                char d = line.charAt(i++);
                switch (d) {
                    case 'n' -> b.append('\n');
                    case 't' -> b.append('\t');
                    case 'r' -> b.append('\r');
                    case 'u' -> {
                        b.append((char) Integer.parseInt(line.substring(i, i + 4), 16));
                        i += 4;
                    }
                    default -> b.append(d);
                }
            }
            parts.add(b.toString());
        }
        return parts.toArray(new String[0]);
    }

    public static void main(String[] args) throws Exception {
        out = new PrintStream(new BufferedOutputStream(new FileOutputStream(FileDescriptor.out), 1 << 16), false, StandardCharsets.UTF_8);
        int i = 0;
        for (String line : Files.readAllLines(Path.of(args[0]), StandardCharsets.UTF_8)) {
            String[] c = jsonPair(line);
            out.println("# " + i++);
            emit(c[0], c[1]);
        }
        out.flush();
    }
}
"##;

/// The members of the Java driver class for the specs that have externs: the externs as `X`
fn java_externs(name: &str) -> &'static str {
    match name {
        "feat" => {
            r#"
    static final Externs X = new Externs() {
        public long hex(String a0) {
            return Long.parseLong(a0.substring(2), 16);
        }

        public V mk(String a0, long a1) {
            return new V.P(new V.S(a0), new V.I(a1));
        }
    };
"#
        }
        "strs" => {
            r#"
    static final Externs X = a0 -> {
        StringBuilder b = new StringBuilder();
        for (int i = 1; i < a0.length() - 1; i++) {
            char c = a0.charAt(i);
            if (c != '\\') {
                b.append(c);
                continue;
            }
            switch (a0.charAt(++i)) {
                case 'n' -> b.append('\n');
                case 't' -> b.append('\t');
                case 'r' -> b.append('\r');
                case '"', '\\' -> b.append(a0.charAt(i));
                default -> throw new ActionError("invalid escape sequence");
            }
        }
        return b.toString();
    };
"#
        }
        _ => "",
    }
}

/// A Java `Features` value from the settings of a Rust one (`std=c17`, `gnu=true`)
fn java_features(f: &str) -> String {
    let mut out = "new Features()".to_string();
    for s in rust_features(f) {
        let (k, v) = s.split_once('=').unwrap();
        let _ = write!(out, ".with({:?}, {:?})", k, v);
    }
    out
}

const CPP_DRIVER: &str = r##"#include "MODULE.hpp"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

namespace m = NAMESPACE;

EXTERNS

// Parse a JSON string starting at *p (just after the opening quote).
static std::string json_str(const char** p) {
    const char* s = *p;
    std::string out;
    while (*s != '"') {
        if (*s != '\\') {
            out += *s++;
            continue;
        }
        s++;
        switch (*s++) {
        case 'n': out += '\n'; break;
        case 't': out += '\t'; break;
        case 'r': out += '\r'; break;
        case 'u': {
            unsigned c = (unsigned)std::stoul(std::string(s, 4), nullptr, 16);
            s += 4;
            if (c < 0x80) {
                out += (char)c;
            } else if (c < 0x800) {
                out += (char)(0xC0 | (c >> 6));
                out += (char)(0x80 | (c & 0x3F));
            } else {
                out += (char)(0xE0 | (c >> 12));
                out += (char)(0x80 | ((c >> 6) & 0x3F));
                out += (char)(0x80 | (c & 0x3F));
            }
            break;
        }
        default: out += s[-1]; break;
        }
    }
    *p = s + 1;
    return out;
}

FEATS

// The owned copy prints the same once the arena it came from is gone
static m::Arena arena;

template <class T>
static void owned_check(const m::Owned<T>& o, const std::string& sx) {
    m::Arena scratch;
    std::swap(arena, scratch);
    scratch.reset();
    if (m::to_sexp(o.get()) != sx) {
        std::cerr << "to_owned differs: " << m::to_sexp(o.get()) << " vs " << sx << "\n";
        std::abort();
    }
}

static void emit(std::string start, const std::string& src) {
    arena.reset();
FEATSETUP
    if (false) {
    }
CASES
    else {
        std::abort();
    }
    std::vector<m::Token> toks = m::tokenize(arena, src TXARG);
    std::cout << "tokens";
    for (const m::Token& t : toks) std::cout << " " << t.kind << ":" << t.loc;
    std::cout << "\n";
}

int main(int argc, char** argv) {
    (void)argc;
    std::ifstream f(argv[1], std::ios::binary);
    std::stringstream ss;
    ss << f.rdbuf();
    std::string data = ss.str();
    int i = 0;
    size_t pos = 0;
    while (pos < data.size()) {
        size_t nl = data.find('\n', pos);
        std::string line = data.substr(pos, nl - pos);
        pos = nl + 1;
        const char* p = std::strchr(line.c_str(), '"') + 1;
        std::string start = json_str(&p);
        p = std::strchr(p, '"') + 1;
        std::string src = json_str(&p);
        std::cout << "# " << i++ << "\n";
        emit(start, src);
    }
    return 0;
}
"##;

/// The C++ externs of the specs that have some, as in the other drivers' EXTERNS (`X`)
fn cpp_externs(name: &str) -> &'static str {
    match name {
        "feat" => {
            r#"
struct Ext : m::Externs {
    m::Result<int64_t, std::string> hex(m::Arena&, std::string_view a0) const override {
        return (int64_t)std::strtoll(std::string(a0.substr(2)).c_str(), nullptr, 16);
    }

    m::Result<m::V, std::string> mk(m::Arena& a, std::string_view a0, int64_t a1) const override {
        return m::V(a, m::V::P{m::V(a, m::V::S{a0}), m::V(a, m::V::I{a1})});
    }
};

static const Ext X;
"#
        }
        "strs" => {
            r#"
struct Ext : m::Externs {
    m::Result<std::string_view, std::string> unescape(m::Arena& a, std::string_view a0) const override {
        std::string out;
        for (size_t i = 1; i + 1 < a0.size(); i++) {
            char c = a0[i];
            if (c != '\\') {
                out += c;
                continue;
            }
            switch (a0[++i]) {
            case 'n': out += '\n'; break;
            case 't': out += '\t'; break;
            case 'r': out += '\r'; break;
            case '"': case '\\': out += a0[i]; break;
            default: return m::err("invalid escape sequence");
            }
        }
        return a.str(out);
    }
};

static const Ext X;
"#
        }
        _ => "",
    }
}

/// A C++ `Features` value from the settings of a Rust one (`std=c17`, `gnu=true`), set by name
fn cpp_features(f: &str) -> String {
    let mut out = "[] {\n        m::Features f;\n".to_string();
    for s in rust_features(f) {
        let (k, v) = s.split_once('=').unwrap();
        let _ = writeln!(out, "        if (!f.set({:?}, {:?})) std::abort();", k, v);
    }
    out.push_str("        return f;\n    }()");
    out
}

/// Compare another language's output with Python's.
fn compare(name: &str, lang: &str, cases: &[(String, String)], py_out: &str, other: &str) {
    if py_out == other {
        return;
    }
    let (pl, gl): (Vec<&str>, Vec<&str>) = (py_out.lines().collect(), other.lines().collect());
    let i = pl.iter().zip(&gl).position(|(a, b)| a != b).unwrap_or(pl.len().min(gl.len()));
    let case = pl[..i].iter().rev().find(|l| l.starts_with("# ")).copied().unwrap_or("?");
    let idx: usize = case.trim_start_matches("# ").parse().unwrap_or(0);
    panic!(
        "{}: Python and {} disagree on case {} {:?}\n  python: {}\n  {}: {}",
        name,
        lang,
        case,
        cases.get(idx),
        pl.get(i).unwrap_or(&"<end>"),
        lang,
        gl.get(i).unwrap_or(&"<end>")
    );
}

/// Whether `text` mentions an integer outside OCaml's 63-bit `int` range [-2^62, 2^62): a maximal
/// run of ASCII digits, with the `-` right before it if there is one, whose value is beyond it.
fn mentions_wide_int(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let neg = start > 0 && b[start - 1] == b'-';
        let digits = text[start..i].trim_start_matches('0');
        let wide = match digits.parse::<u128>() {
            Ok(v) => if neg { v > 1 << 62 } else { v >= 1 << 62 },
            Err(_) => !digits.is_empty(),
        };
        if wide {
            return true;
        }
    }
    false
}

/// Compare the output of OCaml with the default 63-bit `int` with Python's, case by case. A case
/// must be identical, with two exceptions where the 64-bit targets compute with a value that
/// OCaml's `int` cannot hold, so OCaml reports an error instead:
/// 1. The case's input or Python output mentions an integer outside [-2^62, 2^62)
///    (`mentions_wide_int`), and OCaml's output for the case contains "integer overflow" or
///    "integer out of range" (from an operator or parse_int).
/// 2. The outputs are identical once "integer overflow in division" is read as "integer
///    overflow": the 64-bit targets' error for `min / -1` where OCaml found the overflow already
///    in computing the 64-bit minimum (`-9223372036854775807 - 1` in tests/cross/funs.polyacc).
///
/// Other intermediate results beyond 63 bits that are never printed are not covered; the cross
/// specs compute none.
fn compare_native(name: &str, cases: &[(String, String)], py_out: &str, other: &str) {
    fn split(out: &str) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for l in out.lines() {
            if l.starts_with("# ") || v.is_empty() {
                v.push(String::new());
            }
            let last = v.last_mut().unwrap();
            last.push_str(l);
            last.push('\n');
        }
        v
    }
    let (p, o) = (split(py_out), split(other));
    assert_eq!(p.len(), o.len(), "{}: Python and OCaml (int) print different numbers of cases", name);
    let mut wide = 0;
    for (i, (a, b)) in p.iter().zip(&o).enumerate() {
        if a == b {
            continue;
        }
        // The blocks start with `# <index>`
        let idx: usize = a.lines().next().and_then(|l| l.strip_prefix("# ")).and_then(|n| n.parse().ok()).unwrap_or(i);
        let input = cases.get(idx).map(|c| c.1.as_str()).unwrap_or("");
        let norm = |t: &str| t.replace("integer overflow in division", "integer overflow");
        let excused = norm(a) == norm(b)
            || (mentions_wide_int(input) || mentions_wide_int(a)) && (b.contains("integer overflow") || b.contains("integer out of range"));
        assert!(excused, "{}: Python and OCaml (int) disagree on case {:?}\n--- python\n{}--- ocaml\n{}", name, cases.get(idx), a, b);
        wide += 1;
    }
    if wide > 0 {
        eprintln!("{}: OCaml (int) reports an integer overflow in {} case(s) beyond 63 bits", name, wide);
    }
}

/// The settings (`name=value`) of a Rust `Features` value such as
/// `m::Features { std: m::Std::C17, gnu: true }` or `m::Features { ext: true, ..Default::default() }`.
fn rust_features(f: &str) -> Vec<String> {
    let Some(body) = f.split_once('{').map(|(_, b)| b.trim_end_matches('}')) else { return vec![] };
    body.split(',')
        .filter_map(|part| {
            if part.trim().starts_with("..") {
                return None;
            }
            let (k, v) = part.split_once(':')?;
            let v = v.trim();
            let v = match v.rsplit_once("::") {
                Some((_, variant)) => polyacc::backend::snake_case(variant),
                None => v.to_string(),
            };
            Some(format!("{}={}", k.trim(), v))
        })
        .collect()
}

/// Run the cases with the interpreter and compare with the generated parsers.
fn interp_check(spec: &Spec, name: &str, src: &str, messages: Option<&str>, cases: &[(String, String)], py_out: &str) {
    use polyacc::interp::{Interp, Val};
    use std::rc::Rc;
    let out = polyacc::check(spec.path, src);
    let (c, (g, mut v)) = (out.checked.unwrap(), out.grammar.unwrap());
    if let Some(m) = messages {
        let (_, errors) = polyacc::apply_messages(&c, &g, &mut v, "messages", m);
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }
    if c.lexers.is_empty() {
        return;
    }
    let it = Interp::new(c, g, v);
    // The externs of the specs that have some, as in the drivers' EXTERNS
    let s = |v: &Val| match v {
        Val::Str(s) => s.to_string(),
        _ => panic!("expected a string"),
    };
    match name {
        "strs" => it.set_extern(
            "unescape",
            Box::new(move |a: &[Val]| {
                let a0 = s(&a[0]);
                let mut out = String::new();
                let mut chars = a0[1..a0.len() - 1].chars();
                while let Some(c) = chars.next() {
                    if c != '\\' {
                        out.push(c);
                        continue;
                    }
                    match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('r') => out.push('\r'),
                        Some(d @ ('"' | '\\')) => out.push(d),
                        _ => return Err("invalid escape sequence".to_string()),
                    }
                }
                Ok(Val::Str(Rc::from(out.as_str())))
            }),
        ),
        "feat" => {
            it.set_extern("hex", Box::new(move |a: &[Val]| i64::from_str_radix(&s(&a[0])[2..], 16).map(Val::Int).map_err(|e| e.to_string())));
            let [vs, vi, vp] = ["S", "I", "P"].map(|n| it.ctor(n).unwrap());
            let node = |(ty, ctor): (polyacc::elab::types::TypeId, usize), args: Vec<Val>| Val::Ctor { ty, ctor, args: Rc::from(args), loc: polyacc::interp::NO_LOC };
            it.set_extern(
                "mk",
                Box::new(move |a: &[Val]| Ok(node(vp, vec![node(vs, vec![a[0].clone()]), node(vi, vec![a[1].clone()])]))),
            );
        }
        _ => {}
    }
    let configs: Vec<usize> = spec.features.iter().map(|f| it.config(&rust_features(f[2])).unwrap()).collect();
    let config_of = |st: &str| match st.split_once('@') {
        Some((st, k)) => (st.to_string(), configs[k.parse::<usize>().unwrap()]),
        None => (st.to_string(), 0),
    };
    let out = polyacc::interp::cross_output(&it, &config_of, cases);
    compare(name, "polyacc run", cases, py_out, &out);
}

/// Inputs too long for the `.inputs` files, which every language must agree on. tail: self tail calls
/// on 200000 numbers (the targets run them with the default stack). c: nested blocks, whose empty
/// rules make the parser's stack grow at a reduction. stacks: lists of 100000 elements of every kind,
/// built by prepending one element at a time.
fn long_cases(name: &str) -> Vec<(String, String)> {
    if name == "c" {
        return vec![("translation_unit".to_string(), format!("void f(void) {{{}int a;{}}}", "{".repeat(200), "}".repeat(200)))];
    }
    if name == "stacks" {
        let nums = |n: u64| (0..n).map(|i| format!(" {}", i * 7919 % 97)).collect::<String>();
        return ["many", "walk", "deep"].iter().zip([2000, 2000, 100_000]).map(|(c, n)| ("main".to_string(), format!("{}{}", c, nums(n)))).collect();
    }
    if name != "tail" {
        return vec![];
    }
    let mut text = "long".to_string();
    for i in 0..200_000u64 {
        // From 1 to 60 without 13, which `count` fails on, some of them twice, and at the end big ones
        let n = if i % 100 == 99 { i - 1 } else { i };
        let n = if i < 199_990 { n * 7919 % 60 + 1 } else { 1001 + i % 2 };
        let _ = write!(text, " {}", if n == 13 { 14 } else { n });
    }
    vec![("main".to_string(), text)]
}

fn run_spec(spec: &Spec) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spec_path = root.join(spec.path);
    let name = spec_path.file_stem().unwrap().to_string_lossy().to_string();
    let dir: PathBuf = std::env::temp_dir().join(format!("polyacc-cross-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(&spec_path).unwrap();

    // Inputs: hand-written cases, then random token sequences
    let mut cases: Vec<(String, String)> = Vec::new();
    let inputs = std::fs::read_to_string(root.join("tests/cross").join(format!("{}.inputs", name))).unwrap();
    for line in inputs.lines() {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let (start, text) = line.split_once('\t').unwrap_or((spec.starts[0].0, line));
        cases.push((start.to_string(), text.replace("\\n", "\n")));
    }
    let mut rng = Lcg(0x7979_6163_6321);
    for _ in 0..400 {
        let start = spec.starts[rng.next(spec.starts.len())].0;
        let n = rng.next(16);
        let words: Vec<&str> = (0..n).map(|_| spec.vocab[rng.next(spec.vocab.len())]).collect();
        cases.push((start.to_string(), words.join(" ")));
    }
    // The cases that are not in the expected output come last
    let n_expected = cases.len() * spec.features.len().max(1);
    cases.extend(long_cases(&name));
    if !spec.features.is_empty() {
        cases = cases.iter().flat_map(|(s, t)| (0..spec.features.len()).map(move |k| (format!("{}@{}", s, k), t.clone()))).collect();
    }
    let multi = !spec.features.is_empty();
    // A spec with `diagnostic` declarations: its parse functions take the levels too
    let diags = src.lines().any(|l| l.starts_with("diagnostic"));
    // Hand-written syntax error messages, if the spec has a .messages file
    let messages_path = root.join(spec.path).with_extension("messages");
    let messages = std::fs::read_to_string(&messages_path).ok();
    let gen = |target: &str| -> Vec<polyacc::backend::OutputFile> {
        let (files, warnings) = polyacc::compile_with_messages(target, spec.path, &src, messages.as_deref().map(|m| ("messages", m)))
            .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        assert!(warnings.is_empty(), "{}", warnings.join("\n"));
        files
    };
    // Whether `tokenize` takes the features too
    let vary = polyacc::check(spec.path, &src).checked.is_some_and(|c| c.tokens_vary);
    let feats = |lang: usize| -> Vec<&str> { spec.features.iter().map(|f| f[lang]).collect() };
    let mut lines = String::new();
    for (s, t) in &cases {
        let _ = writeln!(lines, "[{}, {}]", json_str(s), json_str(t));
    }
    std::fs::write(dir.join("inputs.jsonl"), &lines).unwrap();
    // The interpreter copies the list at each `[x, ..xs]`: not for the case with 100000 of them
    let n_short = if name == "stacks" { cases.len() - 1 } else { cases.len() };

    // Python
    let py = gen("python").pop().unwrap();
    std::fs::write(dir.join(&py.path), &py.contents).unwrap();
    let module = py.path.trim_end_matches(".py");
    let driver = PY_DRIVER
        .replace("MODULE", module)
        .replace("EXTERNS", spec.py_externs)
        .replace("FEATS", &format!("FEATURES: list[object] = [{}]\nTOKENS_VARY = {}", feats(0).join(", "), if vary { "True" } else { "False" }));
    std::fs::write(dir.join("driver.py"), driver).unwrap();
    let r = Command::new("python3").args(["driver.py", "inputs.jsonl"]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "python driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let py_out = String::from_utf8(r.stdout).unwrap();
    let expected_path = root.join("tests/cross").join(format!("{}.expected", name));
    let short_out = match py_out.find(&format!("\n# {}\n", n_expected)) {
        Some(i) => &py_out[..i + 1],
        None => &py_out[..],
    };
    if std::env::var("BLESS").is_ok() {
        std::fs::write(&expected_path, short_out).unwrap();
    } else {
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_else(|_| panic!("{} is missing; run with BLESS=1", expected_path.display()));
        compare(&name, "the expected output", &cases, short_out, &expected);
    }
    let py_short = py_out.find(&format!("\n# {}\n", n_short)).map_or(&py_out[..], |i| &py_out[..i + 1]);
    // The interpreter (`polyacc run`), with the Rust backend's runtime and evaluated actions
    // (on a thread with a stack as large as `polyacc`'s, for functions that recurse deeply)
    std::thread::scope(|s| {
        let t = std::thread::Builder::new().stack_size(1 << 30);
        t.spawn_scoped(s, || interp_check(spec, &name, &src, messages.as_deref(), &cases[..n_short], py_short)).unwrap().join().unwrap();
    });

    // Python again, with the extension built by Cython
    if common::install_extension(&spec_path, module, &dir) {
        let r = Command::new("python3").args(["driver.py", "inputs.jsonl"]).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "python driver with the extension failed:\n{}", String::from_utf8_lossy(&r.stderr));
        compare(&name, "Python with Cython", &cases, &py_out, &String::from_utf8(r.stdout).unwrap());
    }

    // Go
    let go = gen("go").pop().unwrap();
    let pkg = go.path.trim_end_matches(".go").to_string();
    let gdir = dir.join("go");
    std::fs::create_dir_all(gdir.join(&pkg)).unwrap();
    std::fs::write(gdir.join("go.mod"), "module gotest\n\ngo 1.21\n").unwrap();
    std::fs::write(gdir.join(&pkg).join(&go.path), &go.contents).unwrap();
    let has_ext = !spec.go_externs.is_empty();
    let xarg = if has_ext { ", X" } else { "" };
    let fxarg = format!("{}{}{}", xarg, if multi { ", F" } else { "" }, if diags { ", nil" } else { "" });
    let mut cases_go = String::new();
    for (rule, gname) in spec.starts {
        let _ = writeln!(cases_go, "\tcase {:?}:", rule);
        let _ = writeln!(cases_go, "\t\tr := m.TryParse{}(src{})", gname, fxarg);
        let _ = writeln!(cases_go, "\t\taccepted, value, errs, diags = r.Accepted, r.Value, r.Errors, r.Diagnostics");
        let _ = writeln!(cases_go, "\t\tsv, serr = m.Parse{}(src{})", gname, fxarg);
    }
    let (fdecl, fsetup) = if multi {
        (
            format!("var feats = []m.Features{{{}}}", feats(1).join(", ")),
            "\tstart, kk, _ := strings.Cut(start, \"@\")\n\tvar k int\n\tfmt.Sscan(kk, &k)\n\tF := feats[k]".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let driver = GO_DRIVER
        .replace("FEATSETUP", &fsetup)
        .replace("FEATS", &fdecl)
        .replace("PKG", &pkg)
        .replace("EXTERNS", spec.go_externs)
        .replace("CASES\n", &cases_go)
        .replace(" TXARG", &format!("{}{}", xarg, if vary { ", F" } else { "" }))
        .replace(" XARG", xarg);
    std::fs::write(gdir.join("main.go"), driver).unwrap();
    let r = Command::new("go").args(["vet", "./..."]).current_dir(&gdir).output().unwrap();
    assert!(r.status.success(), "go vet failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new("go").args(["run", ".", "../inputs.jsonl"]).current_dir(&gdir).output().unwrap();
    assert!(r.status.success(), "go driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let go_out = String::from_utf8(r.stdout).unwrap();

    compare(&name, "Go", &cases, &py_out, &go_out);

    // Rust
    let rs = gen("rust").pop().unwrap();
    let module = rs.path.trim_end_matches(".rs").to_string();
    let rdir = dir.join("rust");
    std::fs::create_dir_all(&rdir).unwrap();
    std::fs::write(rdir.join(&rs.path), &rs.contents).unwrap();
    let has_ext = !spec.rs_externs.is_empty();
    let xarg = if has_ext { ", &Ext" } else { "" };
    let fxarg = format!("{}{}{}", xarg, if multi { ", f" } else { "" }, if diags { ", &m::Levels::default()" } else { "" });
    let ds = if diags { "d.diagnostic.as_ref().map_or(\"-\".to_string(), |x| m::to_sexp(x))" } else { "\"-\".to_string()" };
    let mut cases_rs = String::new();
    for (rule, _) in spec.starts {
        let _ = writeln!(cases_rs, "        {:?} => {{", rule);
        let _ = writeln!(cases_rs, "            let r = m::try_parse_{}(src{});", rule, fxarg);
        let _ = writeln!(
            cases_rs,
            "            let strict = match m::parse_{}(src{}) {{ Ok(v) => format!(\"strict ok {{}}\", m::to_sexp(&v)), Err(e) => format!(\"strict error {{}}\", e) }};",
            rule, fxarg
        );
        let _ = writeln!(
            cases_rs,
            "            let res: (bool, Option<String>, Vec<String>, Vec<String>, String) = (r.accepted, r.value.as_ref().map(|v| m::to_sexp(v)), r.errors.iter().map(|e| m::to_sexp(e)).collect(), r.diagnostics.iter().map(|d| format!(\"report {{}} {{}} {{}} {{}}\", d.level, d.loc.start, {}, d.message)).collect(), strict);",
            ds
        );
        // The arena tier must give the same results: its values, and their owned copies
        let _ = writeln!(cases_rs, "            let arena = m::Arena::new();");
        let _ = writeln!(cases_rs, "            let ra = m::try_parse_{}_in(&arena, src{});", rule, fxarg);
        let _ = writeln!(
            cases_rs,
            "            let sa = match m::parse_{}_in(&arena, src{}) {{ Ok(v) => format!(\"strict ok {{}}\", m::to_sexp(&v)), Err(e) => format!(\"strict error {{}}\", e) }};",
            rule, fxarg
        );
        let _ = writeln!(cases_rs, "            let va = ra.value.as_ref().map(|v| m::to_sexp(v));");
        let _ = writeln!(cases_rs, "            let vo = ra.value.as_ref().map(|v| m::to_sexp(&m::ToOwnedValue::to_owned_value(v)));");
        let _ = writeln!(cases_rs, "            let ea: Vec<String> = ra.errors.iter().map(|e| m::to_sexp(e)).collect();");
        let _ = writeln!(
            cases_rs,
            "            let da: Vec<String> = ra.diagnostics.iter().map(|d| format!(\"report {{}} {{}} {{}} {{}}\", d.level, d.loc.start, {}, d.message)).collect();",
            ds
        );
        let _ = writeln!(cases_rs, "            if (ra.accepted, &va, &ea, &da, &sa) != (res.0, &res.1, &res.2, &res.3, &res.4) || vo != va {{");
        let _ = writeln!(cases_rs, "                println!(\"ARENA MISMATCH {{:?}} {{:?}} {{:?}} {{}}\", va, vo, ea, sa);");
        let _ = writeln!(cases_rs, "            }}");
        let _ = writeln!(cases_rs, "            res");
        let _ = writeln!(cases_rs, "        }}");
    }
    let (fdecl, fsetup) = if multi {
        (
            format!("fn feats() -> Vec<m::Features> {{\n    vec![{}]\n}}", feats(2).join(", ")),
            "    let (start, k) = start.split_once('@').unwrap();\n    let f = feats()[k.parse::<usize>().unwrap()];".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let driver = RS_DRIVER
        .replace("FEATSETUP", &fsetup)
        .replace("FEATS", &fdecl)
        .replace("MODULE", &module)
        .replace("EXTERNS", spec.rs_externs)
        .replace("CASES\n", &cases_rs)
        .replace(" TXARG", &format!("{}{}", xarg, if vary { ", f" } else { "" }))
        .replace(" XARG", xarg);
    std::fs::write(rdir.join("main.rs"), driver).unwrap();
    let r = Command::new("rustc")
        // Debug assertions check the types of the values on the stack
        .args(["--edition", "2021", "-D", "warnings", "-O", "-C", "debug-assertions", "-C", "overflow-checks=off", "main.rs", "-o", "driver"])
        .current_dir(&rdir)
        .output()
        .unwrap();
    assert!(r.status.success(), "rustc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(rdir.join("driver")).arg("../inputs.jsonl").current_dir(&rdir).output().unwrap();
    assert!(r.status.success(), "rust driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let rs_out = String::from_utf8(r.stdout).unwrap();
    compare(&name, "Rust", &cases, &py_out, &rs_out);

    // C
    if has("gcc", "--version") {
        let files = gen("c");
        let cdir = dir.join("c");
        std::fs::create_dir_all(&cdir).unwrap();
        for f in &files {
            std::fs::write(cdir.join(&f.path), &f.contents).unwrap();
        }
        let module = files[0].path.trim_end_matches(".h").to_string();
        let lower = format!("{}_", module);
        // The C backend's prefix: c_pp -> CPp
        let camel: String = module.split('_').map(|w| format!("{}{}", w[..1].to_ascii_uppercase(), &w[1..])).collect();
        let has_ext = !spec.c_externs.is_empty();
        let xarg = if has_ext { ", &X" } else { "" };
        let fxarg = format!("{}{}{}", xarg, if multi { ", F" } else { "" }, if diags { ", NULL" } else { "" });
        let ds = if diags { format!("d->diagnostic ? {}sexp_diagnostic(a, d->diagnostic) : \"-\"", lower) } else { "\"-\"".to_string() };
        let mut cases_c = String::new();
        for (rule, _) in spec.starts {
            // The C backend's CamelCase of the rule name: translation_unit -> TranslationUnit
            let gname: String = rule.split('_').map(|w| format!("{}{}", w[..1].to_ascii_uppercase(), &w[1..])).collect();
            let _ = writeln!(cases_c, "    else if (strcmp(start, {:?}) == 0) {{", rule);
            let _ = writeln!(cases_c, "        {}{}Result r = {}try_parse_{}(a, src, len{});", camel, gname, lower, rule, fxarg);
            let _ = writeln!(cases_c, "        if (r.accepted) printf(\"accepted\\nvalue %s\\n\", {}sexp_start_{}(a, r.value));", lower, rule);
            let _ = writeln!(cases_c, "        else printf(\"rejected\\n\");");
            let _ = writeln!(cases_c, "        for (size_t i = 0; i < r.errors.len; i++) printf(\"error %s\\n\", {}sexp_syntax_error(a, r.errors.items[i]));", lower);
            let _ = writeln!(cases_c, "        for (size_t i = 0; i < r.diagnostics.len; i++) {{");
            let _ = writeln!(cases_c, "            const {}Report *d = &r.diagnostics.items[i];", camel);
            let _ = writeln!(
                cases_c,
                "            printf(\"report %s %d:%d %s %s\\n\", {}level_name(d->level), (int)d->loc.start.line, (int)d->loc.start.col, {}, d->message);",
                lower, ds
            );
            let _ = writeln!(cases_c, "        }}");
            let _ = writeln!(cases_c, "        {}{}Result s;", camel, gname);
            let _ = writeln!(cases_c, "        {}SyntaxError *e = NULL;", camel);
            let _ = writeln!(cases_c, "        if ({}parse_{}(a, src, len{}, &s.value, &e)) printf(\"strict ok %s\\n\", {}sexp_start_{}(a, s.value));", lower, rule, fxarg, lower, rule);
            let _ = writeln!(cases_c, "        else printf(\"strict error %s\\n\", {}error_string(a, e));", lower);
            let _ = writeln!(cases_c, "    }}");
        }
        let (fdecl, fsetup) = if multi {
            (
                format!("static const PFeatures feats[] = {{{}}};", feats(3).join(", ")),
                "    char name[64];\n    const char *at = strchr(start, '@');\n    memcpy(name, start, (size_t)(at - start));\n    name[at - start] = 0;\n    PFeatures F = feats[atoi(at + 1)];\n    start = name;".to_string(),
            )
        } else {
            (String::new(), String::new())
        };
        let driver = C_DRIVER
            .replace("FEATSETUP", &fsetup)
            .replace("FEATS", &fdecl)
            .replace("PFeatures", &format!("{}Features", camel))
            .replace("MODULE", &module)
            .replace("EXTERNS", spec.c_externs)
            .replace("CASES\n", &cases_c)
            .replace(" TXARG", &format!("{}{}", xarg, if vary { ", F" } else { "" }))
            .replace(" XARG", xarg)
            .replace("PArena", &format!("{}Arena", camel))
            .replace("PTokens", &format!("{}Tokens", camel))
            .replace("P_", &lower);
        std::fs::write(cdir.join("main.c"), driver).unwrap();
        let gcc = |more: &[&str]| {
            let base = ["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "main.c", &files[1].path, "-o", "driver"];
            Command::new("gcc").args(base).args(more).current_dir(&cdir).output().unwrap()
        };
        // With the sanitizers if they are available. The one that reads long inputs is built as users
        // build it: the test is about the stack
        let sanitized = long_cases(&name).is_empty().then(|| gcc(&["-O1", "-fsanitize=address,undefined", "-fno-sanitize-recover=all"]));
        let r = sanitized.filter(|r| r.status.success()).unwrap_or_else(|| gcc(&["-O2"]));
        assert!(r.status.success(), "gcc failed:\n{}", String::from_utf8_lossy(&r.stderr));
        let r = Command::new(cdir.join("driver")).arg("../inputs.jsonl").current_dir(&cdir).output().unwrap();
        assert!(r.status.success(), "C driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
        let c_out = String::from_utf8(r.stdout).unwrap();
        compare(&name, "C", &cases, &py_out, &c_out);
    } else {
        eprintln!("gcc not found; skipping C");
    }

    // OCaml, twice: with `int64` (bit-identical) and with the default 63-bit `int` (see
    // `compare_native`)
    for int64 in [true, false] {
        if !has("ocamlopt", "-version") {
            eprintln!("ocamlopt not found; skipping OCaml");
            break;
        }
        let opts = polyacc::backend::ocaml::OcamlOptions { int64 };
        let (ml, warnings) = polyacc::compile_ocaml_with_messages(spec.path, &src, messages.as_deref().map(|m| ("messages", m)), opts)
            .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        assert!(warnings.is_empty(), "{}", warnings.join("\n"));
        let module = ml.path.trim_end_matches(".ml").to_string();
        let mdir = dir.join(if int64 { "ocaml-int64" } else { "ocaml" });
        std::fs::create_dir_all(&mdir).unwrap();
        std::fs::write(mdir.join(&ml.path), &ml.contents).unwrap();
        let has_ext = !spec.ml_externs.is_empty();
        let xarg = if has_ext { " ~externs:x" } else { "" };
        let fxarg = format!("{}{}", xarg, if multi { " ~features:f" } else { "" });
        let ds = if diags { "(match d.diagnostic with None -> \"-\" | Some x -> sexp_diagnostic x)" } else { "\"-\"" };
        let mut cases_ml = String::new();
        for (rule, _) in spec.starts {
            let _ = writeln!(cases_ml, "  | {:?} ->", rule);
            let _ = writeln!(cases_ml, "      let r = try_parse_{}{} src in", rule, fxarg);
            let _ = writeln!(cases_ml, "      (match r.value with Some v when r.accepted -> add \"accepted\"; add (\"value \" ^ to_sexp_{} v) | _ -> add \"rejected\");", rule);
            let _ = writeln!(cases_ml, "      List.iter (fun e -> add (\"error \" ^ sexp_syntax_error e)) r.errors;");
            let _ = writeln!(
                cases_ml,
                "      List.iter (fun (d : _ report) -> add (Printf.sprintf \"report %s %s %s %s\" (Level.name d.level) (string_of_pos d.loc.start) {} d.message)) r.diagnostics;",
                ds
            );
            let _ = writeln!(
                cases_ml,
                "      (match parse_{}{} src with v -> add (\"strict ok \" ^ to_sexp_{} v) | exception Parse_error e -> add (\"strict error \" ^ string_of_syntax_error e))",
                rule, fxarg, rule
            );
        }
        let module_cap = format!("{}{}", module[..1].to_ascii_uppercase(), &module[1..]);
        let (fdecl, fsetup) = if multi {
            (
                format!("let feats : features array = [|\n  {};\n|]", spec.ml_features.join(";\n  ")),
                "  let start, f = match String.index_opt start '@' with\n    | Some k -> (String.sub start 0 k, feats.(int_of_string (String.sub start (k + 1) (String.length start - k - 1))))\n    | None -> (start, default_features) in".to_string(),
            )
        } else {
            (String::new(), String::new())
        };
        let driver = ML_DRIVER
            .replace("FEATSETUP", &fsetup)
            .replace("FEATS", &fdecl)
            .replace("MODULE", &module_cap)
            .replace("EXTERNS", &spec.ml_externs.replace("INT_OF_STRING", if int64 { "Int64.of_string" } else { "int_of_string" }))
            .replace("CASES\n", &cases_ml)
            .replace(" TXARG", &format!("{}{}", xarg, if vary { " ~features:f" } else { "" }));
        std::fs::write(mdir.join("main.ml"), driver).unwrap();
        let r = Command::new("ocamlopt")
            .args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "-O3", &ml.path, "main.ml", "-o", "driver"])
            .current_dir(&mdir)
            .output()
            .unwrap();
        assert!(r.status.success(), "ocamlopt failed:\n{}", String::from_utf8_lossy(&r.stderr));
        let r = Command::new(mdir.join("driver")).arg("../inputs.jsonl").current_dir(&mdir).output().unwrap();
        assert!(r.status.success(), "OCaml driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
        let out = String::from_utf8(r.stdout).unwrap();
        if int64 {
            compare(&name, "OCaml (int64)", &cases, &py_out, &out);
        } else {
            compare_native(&name, &cases, &py_out, &out);
        }
    }
    // TypeScript
    if has("node", "--version") && has("tsc", "--version") {
        let ts = gen("ts").pop().unwrap();
        let module = ts.path.trim_end_matches(".ts").to_string();
        let tdir = dir.join("ts");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join(&ts.path), &ts.contents).unwrap();
        std::fs::write(tdir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
        std::fs::write(tdir.join("node.d.ts"), TS_NODE_DECLS).unwrap();
        let externs = ts_externs(&name);
        let xarg = if externs.is_empty() { "" } else { ", X" };
        let fxarg = format!("{}{}", xarg, if multi { ", { features: F }" } else { "" });
        let mut cases_ts = String::new();
        for (rule, _) in spec.starts {
            let gname: String = rule.split('_').map(|w| format!("{}{}", w[..1].to_ascii_uppercase(), &w[1..])).collect();
            let _ = writeln!(cases_ts, "    case {:?}: {{", rule);
            let _ = writeln!(cases_ts, "      const res = m.tryParse{}(src{});", gname, fxarg);
            let _ = writeln!(cases_ts, "      accepted = res.accepted;");
            let _ = writeln!(cases_ts, "      value = res.accepted ? m.toSexp{0}(res.value as Parameters<typeof m.toSexp{0}>[0]) : \"\";", gname);
            let _ = writeln!(cases_ts, "      errors = res.errors;");
            let _ = writeln!(cases_ts, "      diags = res.diagnostics;");
            let _ = writeln!(cases_ts, "      try {{");
            let _ = writeln!(cases_ts, "        strict = \"strict ok \" + m.toSexp{}(m.parse{}(src{}));", gname, gname, fxarg);
            let _ = writeln!(cases_ts, "      }} catch (e) {{");
            let _ = writeln!(cases_ts, "        if (!(e instanceof m.ParseError)) throw e;");
            let _ = writeln!(cases_ts, "        strict = \"strict error \" + e.message;");
            let _ = writeln!(cases_ts, "      }}");
            let _ = writeln!(cases_ts, "      break;");
            let _ = writeln!(cases_ts, "    }}");
        }
        let (fdecl, fsetup) = if multi {
            let fs: Vec<String> = spec.features.iter().map(|f| ts_features(f[2])).collect();
            (
                format!("const FEATS: readonly m.Features[] = [{}];", fs.join(", ")),
                "  const at = start.indexOf(\"@\");\n  const F = FEATS[Number(start.slice(at + 1))]!;\n  start = start.slice(0, at);".to_string(),
            )
        } else {
            (String::new(), String::new())
        };
        let driver = TS_DRIVER
            .replace("FEATSETUP", &fsetup)
            .replace("FEATS\n", &format!("{}\n", fdecl))
            .replace("MODULE", &module)
            .replace("EXTERNS", externs)
            .replace("CASES\n", &cases_ts)
            .replace(" TXARG", &format!("{}{}", xarg, if vary { ", { features: F }" } else { "" }));
        std::fs::write(tdir.join("driver.ts"), driver).unwrap();
        tsc(&tdir, &["driver.ts", "node.d.ts"]);
        let r = node_ts(&tdir, &["driver.ts", "../inputs.jsonl"]);
        assert!(r.status.success(), "TypeScript driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
        compare(&name, "TypeScript", &cases, &py_out, &String::from_utf8(r.stdout).unwrap());
    } else {
        eprintln!("node or tsc not found; skipping TypeScript");
    }

    // Java
    if has("javac", "-version") && has("java", "-version") {
        let jf = gen("java").pop().unwrap();
        let jdir = dir.join("java");
        let (pkg, file) = jf.path.split_once('/').unwrap();
        let class = file.trim_end_matches(".java");
        std::fs::create_dir_all(jdir.join(pkg)).unwrap();
        std::fs::write(jdir.join(&jf.path), &jf.contents).unwrap();
        let java_x = java_externs(&name);
        let has_ext = !java_x.is_empty();
        let xarg = if has_ext { ", X" } else { "" };
        let fxarg = format!("{}{}{}", xarg, if multi { ", F" } else { "" }, if diags { ", null" } else { "" });
        let mut cases_java = String::new();
        for (rule, _) in spec.starts {
            let base = polyacc::backend::camel_case(rule);
            let _ = writeln!(cases_java, "            case {:?} -> {{", rule);
            let _ = writeln!(cases_java, "                var r = CLASS.tryParse{}(src{});", base, fxarg);
            let _ = writeln!(cases_java, "                accepted = r.accepted();");
            let _ = writeln!(cases_java, "                value = r.value().orElse(null);");
            let _ = writeln!(cases_java, "                errs = r.errors();");
            let _ = writeln!(cases_java, "                diags = r.diagnostics();");
            let _ = writeln!(cases_java, "                String s;");
            let _ = writeln!(cases_java, "                try {{");
            let _ = writeln!(cases_java, "                    s = \"strict ok \" + CLASS.toSexp(CLASS.parse{}(src{}));", base, fxarg);
            let _ = writeln!(cases_java, "                }} catch (ParseError e) {{");
            let _ = writeln!(cases_java, "                    s = \"strict error \" + e.getMessage();");
            let _ = writeln!(cases_java, "                }}");
            let _ = writeln!(cases_java, "                strict = s;");
            let _ = writeln!(cases_java, "            }}");
        }
        let (fdecl, fsetup) = if multi {
            (
                format!("    static final Features[] FEATURES = {{{}}};", spec.features.iter().map(|f| java_features(f[2])).collect::<Vec<_>>().join(", ")),
                "        int at = start.indexOf('@');\n        Features F = FEATURES[Integer.parseInt(start.substring(at + 1))];\n        start = start.substring(0, at);".to_string(),
            )
        } else {
            (String::new(), String::new())
        };
        let driver = JAVA_DRIVER
            .replace("FEATSETUP", &fsetup)
            .replace("FEATS", &fdecl)
            .replace("EXTERNS", java_x)
            .replace("CASES\n", &cases_java)
            .replace(" TXARG", &format!("{}{}", xarg, if vary { ", F" } else { "" }))
            .replace("PKG", pkg)
            .replace("CLASS", class);
        std::fs::write(jdir.join("Main.java"), driver).unwrap();
        let r = Command::new("javac").args(["-Xlint:all", "-Werror", "-encoding", "UTF-8", "-d", "classes", "Main.java", &jf.path]).current_dir(&jdir).output().unwrap();
        assert!(r.status.success(), "javac failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
        let r = Command::new("java").args(["-cp", "classes", "Main", "../inputs.jsonl"]).current_dir(&jdir).output().unwrap();
        assert!(r.status.success(), "java driver failed:\n{}", java_stderr(&r.stderr));
        compare(&name, "Java", &cases, &py_out, &String::from_utf8(r.stdout).unwrap());
    } else {
        eprintln!("javac or java not found; skipping Java");
    }

    // C++, with the sanitizers (CXX selects the compiler; g++ by default)
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".to_string());
    if has(&cxx, "--version") {
        let files = gen("cpp");
        let pdir = dir.join("cpp");
        std::fs::create_dir_all(&pdir).unwrap();
        for f in &files {
            std::fs::write(pdir.join(&f.path), &f.contents).unwrap();
        }
        let module = files[0].path.trim_end_matches(".hpp").to_string();
        let cpp_x = cpp_externs(&name);
        let has_ext = !cpp_x.is_empty();
        let xarg = if has_ext { ", X" } else { "" };
        let fxarg = format!("{}{}{}", xarg, if multi { ", F" } else { "" }, if diags { ", m::Levels()" } else { "" });
        let ds = if diags { "(d.diagnostic ? m::to_sexp(*d.diagnostic) : std::string(\"-\"))" } else { "\"-\"" };
        let mut cases_cpp = String::new();
        for (rule, _) in spec.starts {
            let _ = writeln!(cases_cpp, "    else if (start == {:?}) {{", rule);
            let _ = writeln!(cases_cpp, "        auto r = m::try_parse_{}(arena, src{});", rule, fxarg);
            let _ = writeln!(cases_cpp, "        std::string sx;");
            let _ = writeln!(cases_cpp, "        if (r.accepted) {{");
            let _ = writeln!(cases_cpp, "            sx = m::to_sexp(*r.value);");
            let _ = writeln!(cases_cpp, "            std::cout << \"accepted\\nvalue \" << sx << \"\\n\";");
            let _ = writeln!(cases_cpp, "        }}");
            let _ = writeln!(cases_cpp, "        else std::cout << \"rejected\\n\";");
            let _ = writeln!(cases_cpp, "        for (const auto& e : r.errors) std::cout << \"error \" << m::to_sexp(e) << \"\\n\";");
            let _ = writeln!(
                cases_cpp,
                "        for (const auto& d : r.diagnostics) std::cout << \"report \" << d.level << \" \" << d.loc.start << \" \" << {} << \" \" << d.message << \"\\n\";",
                ds
            );
            // The owned tier: a copy that outlives the arena prints the same
            let _ = writeln!(cases_cpp, "        if (r.accepted) owned_check(m::to_owned(*r.value), sx);");
            let _ = writeln!(cases_cpp, "        auto s = m::parse_{}(arena, src{});", rule, fxarg);
            let _ = writeln!(cases_cpp, "        if (s) std::cout << \"strict ok \" << m::to_sexp(*s) << \"\\n\";");
            let _ = writeln!(cases_cpp, "        else std::cout << \"strict error \" << s.error().to_string() << \"\\n\";");
            let _ = writeln!(cases_cpp, "    }}");
        }
        let (fdecl, fsetup) = if multi {
            (
                format!("static std::vector<m::Features> feats() {{\n    return {{{}}};\n}}", spec.features.iter().map(|f| cpp_features(f[2])).collect::<Vec<_>>().join(", ")),
                "    size_t at = start.find('@');\n    m::Features F = feats()[(size_t)std::stoi(start.substr(at + 1))];\n    start = start.substr(0, at);".to_string(),
            )
        } else {
            (String::new(), String::new())
        };
        let driver = CPP_DRIVER
            .replace("FEATSETUP", &fsetup)
            .replace("FEATS", &fdecl)
            .replace("MODULE", &module)
            .replace("NAMESPACE", &module)
            .replace("EXTERNS", cpp_x)
            .replace("CASES\n", &cases_cpp)
            .replace(" TXARG", &format!("{}{}", xarg, if vary { ", F" } else { "" }));
        std::fs::write(pdir.join("main.cpp"), driver).unwrap();
        let r = Command::new(&cxx)
            .args(["-std=c++17", "-Wall", "-Wextra", "-Werror", "-O1", "-g"])
            .args(cxx_sanitizers(&cxx))
            .args(["main.cpp", &files[1].path, "-o", "driver"])
            .current_dir(&pdir)
            .output()
            .unwrap();
        assert!(r.status.success(), "{} failed:\n{}", cxx, String::from_utf8_lossy(&r.stderr));
        let r = Command::new(pdir.join("driver")).arg("../inputs.jsonl").current_dir(&pdir).output().unwrap();
        assert!(r.status.success(), "C++ driver failed:\n{}", String::from_utf8_lossy(&r.stderr));
        let cpp_out = String::from_utf8(r.stdout).unwrap();
        compare(&name, "C++", &cases, &py_out, &cpp_out);
    } else {
        eprintln!("{} not found; skipping C++", cxx);
    }

    let n = py_out.lines().filter(|l| l.starts_with("# ")).count();
    assert_eq!(n, cases.len());
    eprintln!("{}: {} cases agree", name, n);
}

#[test]
fn cross_glr() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/glr.polyacc",
        starts: &[("program", "Program")],
        vocab: &["T", "x", "f", "1", "0", "(", ")", ";", ",", "+", "-", "*", "{", "}", ":", "<", ">", "check"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_dialects() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/dialects.polyacc",
        starts: &[("prog", "Prog")],
        vocab: &["1", "x", "f", "+", "-", "%", "*", "**", "(", ")", ",", "?", ":", ";"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[
            "default_features",
            "{ default_features with level = `Middle }",
            "{ default_features with level = `Full }",
            "{ default_features with ext = true }",
            "{ ext = true; level = `Full }",
        ],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(level=m.Level_.MIDDLE)", "m.Features{Level: m.Level_Middle}", "m::Features { ext: false, level: m::Level_::Middle }", "{.level = DIALECTS_LEVEL_MIDDLE}"],
            ["m.Features(level=m.Level_.FULL)", "m.Features{Level: m.Level_Full}", "m::Features { ext: false, level: m::Level_::Full }", "{.level = DIALECTS_LEVEL_FULL}"],
            ["m.Features(ext=True)", "m.Features{Ext: true}", "m::Features { ext: true, ..Default::default() }", "{.ext = true}"],
            ["m.Features(ext=True, level=m.Level_.FULL)", "m.Features{Ext: true, Level: m.Level_Full}", "m::Features { ext: true, level: m::Level_::Full }", "{.ext = true, .level = DIALECTS_LEVEL_FULL}"],
        ],
    });
}

/// The JVM's standard error without the line it prints when JAVA_TOOL_OPTIONS is set.
fn java_stderr(err: &[u8]) -> String {
    String::from_utf8_lossy(err).lines().filter(|l| !l.starts_with("Picked up ")).collect::<Vec<_>>().join("\n")
}


fn available() -> bool {
    if !has("python3", "--version") || !has("go", "version") {
        eprintln!("python3 or go not found; skipping");
        return false;
    }
    true
}

#[test]
fn cross_calc() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "examples/calc.polyacc",
        starts: &[("program", "Program")],
        vocab: &["1", "x", "f", "+", "-", "*", "/", "(", ")", ",", "=", "let", "in", "if", "then", "else", "def", ";", "@", "99999999999999999999"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_feat() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/python/feat.polyacc",
        starts: &[("top", "Top"), ("one", "One")],
        vocab: &[
            "1", "0x1f", "1.5", "yes", "no", "abc", ",", "(", ")", "[", "]", "!", "?", "#", "@", "~", "pair", "opt", "count", "rev",
            "info", "boom", "eq", "big", "drop", "0", "99999999999999999999", "$",
        ],
        py_externs: r#"
class Ext:
    def hex(self, a0: str) -> int:
        return int(a0, 16)

    def mk(self, a0: str, a1: int) -> m.V:
        return m.P(m.S(a0), m.I(a1))

X = (Ext(),)
"#,
        go_externs: r#"
type ext struct{}

func (ext) Hex(a0 string) int64 {
	var n int64
	fmt.Sscanf(a0, "0x%x", &n)
	return n
}

func (ext) Mk(a0 string, a1 int64) m.V { return &m.P{F0: &m.S{F0: a0}, F1: &m.I{F0: a1}} }

var X ext
"#,
        rs_externs: r#"
struct Ext;

impl m::Externs for Ext {
    fn hex(&self, a0: String) -> Result<i64, String> {
        i64::from_str_radix(&a0[2..], 16).map_err(|e| e.to_string())
    }

    fn mk(&self, a0: String, a1: i64) -> Result<m::V, String> {
        let s = m::V::new(m::VKind::S(a0), m::NO_LOC);
        let i = m::V::new(m::VKind::I(a1), m::NO_LOC);
        Ok(m::V::new(m::VKind::P(s, i), m::NO_LOC))
    }
}
"#,
        c_externs: r#"
static const char *ext_hex(void *ctx, FeatArena *arena, const char *a0, int64_t *out) {
    (void)ctx, (void)arena;
    *out = (int64_t)strtoll(a0 + 2, NULL, 16);
    return NULL;
}

static const char *ext_mk(void *ctx, FeatArena *arena, const char *a0, int64_t a1, FeatV **out) {
    FeatLoc z = {{0, 1, 1}, {0, 1, 1}};
    (void)ctx;
    *out = feat_v_p(arena, z, feat_v_s(arena, z, a0), feat_v_i(arena, z, a1));
    return NULL;
}

static const FeatExterns X = {NULL, ext_hex, ext_mk};
"#,
        ml_externs: r#"
let x : externs = {
  hex = (fun a0 -> INT_OF_STRING a0);
  mk = (fun a0 a1 -> ({ kind = P (({ kind = S a0; loc = no_loc } : v), ({ kind = I a1; loc = no_loc } : v)); loc = no_loc } : v));
}
"#,
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_recover() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/python/recover.polyacc",
        starts: &[("prog", "Prog")],
        vocab: &["print", "x", "=", "1", "+", "(", ")", ";", ";", "check", "0", "5", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_shapes() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/shapes.polyacc",
        starts: &[("shape", "Shape"), ("pair", "Pair"), ("opt", "Opt"), ("pos", "Pos_")],
        vocab: &["dot", "box", "tag", "if", "pos", "?", "(", ")", ",", "1", "0", "22", "ab", "yes", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_c() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "examples/c.polyacc",
        starts: &[("translation_unit", "TranslationUnit")],
        vocab: &[
            "int", "char", "x", "y", "f", "1", "2.5", "'c'", "\"s\"", "*", "+", "-", "&", "=", "+=", "==", "<", "?", ":", ",", ";",
            "(", ")", "[", "]", "{", "}", ".", "->", "++", "struct", "enum", "union", "typedef", "static", "const", "_Atomic",
            "sizeof", "if", "else", "while", "for", "return", "break", "case", "default", "switch", "...", "_Generic", "auto",
            "[[", "::", "__attribute__", "asm", "typeof", "constexpr", "#if 1", "$",
        ],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[
            "default_features",
            "{ default_features with std = `C17 }",
            "{ std = `C23; gnu = true }",
        ],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(std=m.Std.C17)", "m.Features{Std: m.StdC17}", "m::Features { std: m::Std::C17, gnu: false }", "{.std = C_STD_C17}"],
            [
                "m.Features(std=m.Std.C23, gnu=True)",
                "m.Features{Std: m.StdC23, Gnu: true}",
                "m::Features { std: m::Std::C23, gnu: true }",
                "{.std = C_STD_C23, .gnu = true}",
            ],
        ],
    });
}

#[test]
fn cross_c_pp() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "examples/c_pp.polyacc",
        starts: &[("source", "Source"), ("if_expression", "IfExpression")],
        vocab: &[
            "#if", "#ifdef", "#elif", "#else", "#endif", "#define", "#include", "#", "##", "\n", "x", "F", "(", " (", ")", ",",
            "...", "<", ">", "\"h.h\"", "1", "+", "!", "&&", "?", ":", "defined", "__has_include", "$",
        ],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_cpp17() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "examples/cpp17.polyacc",
        starts: &[("translation_unit", "TranslationUnit")],
        vocab: &[
            "int", "auto", "T", "x", "f", "1", "\"s\"", "*", "&", "&&", "+", "-", "=", "<", ">", ">>", "::", ",", ";", ":", "(", ")",
            "[", "]", "{", "}", ".", "->", "...", "~", "struct", "class", "enum", "template", "typename", "using", "namespace",
            "const", "static", "virtual", "operator", "sizeof", "new", "delete", "if", "else", "for", "return", "throw", "try",
            "catch", "[[", "]]", "final",
        ],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_floats() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/floats.polyacc",
        starts: &[("main", "Main")],
        vocab: &["1.5", "-0.0", "1e309", "5e-324", "0.1", "=", "lit", "(", ")", ",", "'a\\\"'", "'x'"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_maps() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/maps.polyacc",
        starts: &[("main", "Main")],
        vocab: &["set", "del", "get", "peek", "undo", "paint", "red", "green", "blue", "a", "b", "1", "2"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_locs() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/locs.polyacc",
        starts: &[("main", "Main")],
        vocab: &["1", "(", ")", "-", ";", "[", "]", "?", "é", "~", "<", ">", "\n"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_unicode() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/unicode.polyacc",
        starts: &[("main", "Main")],
        vocab: &["αβ", "x1", "٣", "１", "→", "+", "«a»", "\"é\"", "(", ")", ",", "😀", "é", "\u{301}", "\u{3000}"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_lexdialects() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/lexdialects.polyacc",
        starts: &[("prog", "Prog")],
        vocab: &["1", "x", "lambda", "*", "**", "+", "(", ")", ":", ";", "#", "#c\n"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[
            "default_features",
            "{ default_features with ext = true }",
            "{ default_features with level = `Full }",
            "{ ext = true; level = `Full }",
        ],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(ext=True)", "m.Features{Ext: true}", "m::Features { ext: true, ..Default::default() }", "{.ext = true}"],
            ["m.Features(level=m.Level_.FULL)", "m.Features{Level: m.Level_Full}", "m::Features { ext: false, level: m::Level_::Full }", "{.level = LEXDIALECTS_LEVEL_FULL}"],
            ["m.Features(ext=True, level=m.Level_.FULL)", "m.Features{Ext: true, Level: m.Level_Full}", "m::Features { ext: true, level: m::Level_::Full }", "{.ext = true, .level = LEXDIALECTS_LEVEL_FULL}"],
        ],
    });
}

#[test]
fn cross_params() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/params.polyacc",
        starts: &[("main", "Main")],
        vocab: &["1", "x", "(", ")", "[", "]", "{", "}", ",", ";", ":", "=", "pair", "tag"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// A grammar whose tables need split states (LR(1), not LALR(1))
#[test]
fn cross_lr1() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/lr1.polyacc",
        starts: &[("main", "Main"), ("other", "Other")],
        vocab: &["1", "x", "(", ")", "[", "]", "<", ">", "-", "!", ".", ";", ":", "~"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_repair() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/repair.polyacc",
        starts: &[("prog", "Prog")],
        vocab: &["let", "print", "x", "f", "1", "=", ";", ",", "(", ")", "{", "}", "+", "*"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_funs() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/funs.polyacc",
        starts: &[("prog", "Prog")],
        vocab: &[
            "tree", "mirror", "evens", "rev", "pt", "num", "check", "cls", "x", "name", "tag", "swap", "<", ">", "(", ")", ",", ";", "1", "3",
            "7", "a", "bad", "skip", "zero", "one",
        ],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_tail() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/tail.polyacc",
        starts: &[("main", "Main")],
        vocab: &[
            "swap", "rotate", "last", "count", "dot", "all", "any", "order", "best", "parity", "sums", "traced", "moved", "numbers", "lint",
            "long", "(", ")", "0", "1", "1", "3", "5", "7", "13", "20", "20", "65", "66", "101", "666", "1001", "2000", "4711",
        ],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_stacks() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/stacks.polyacc",
        starts: &[("main", "Main")],
        vocab: &[
            "ints", "texts", "recs", "opts", "lists", "pairs", "trees", "bools", "floats", "units", "walk", "many", "deep", "0", "0", "1", "2",
            "3", "4", "5", "6", "7", "8", "9", "10", "12", "15", "20", "33", "64",
        ],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_strs() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/strs.polyacc",
        starts: &[("items", "Items")],
        vocab: &["k", "v", ":", ";", "\"s\"", "\"a\\tb\"", "\"\\q\"", "\"x", "$"],
        py_externs: r#"
class Ext:
    def unescape(self, a0: str) -> str:
        out = []
        i = 1
        while i < len(a0) - 1:
            c = a0[i]
            if c == "\\":
                d = a0[i + 1]
                i += 2
                if d == "n":
                    out.append("\n")
                elif d == "t":
                    out.append("\t")
                elif d == "r":
                    out.append("\r")
                elif d == '"' or d == "\\":
                    out.append(d)
                else:
                    raise m.ActionError("invalid escape sequence")
            else:
                out.append(c)
                i += 1
        return "".join(out)

X = (Ext(),)
"#,
        go_externs: r#"
type ext struct{}

func (ext) Unescape(a0 string) string {
	var b strings.Builder
	for i := 1; i < len(a0)-1; i++ {
		c := a0[i]
		if c != '\\' {
			b.WriteByte(c)
			continue
		}
		i++
		switch a0[i] {
		case 'n':
			b.WriteByte('\n')
		case 't':
			b.WriteByte('\t')
		case 'r':
			b.WriteByte('\r')
		case '"', '\\':
			b.WriteByte(a0[i])
		default:
			panic(&m.ActionError{Message: "invalid escape sequence"})
		}
	}
	return b.String()
}

var X ext
"#,
        rs_externs: r#"
struct Ext;

impl m::Externs for Ext {
    fn unescape(&self, a0: String) -> Result<String, String> {
        let mut out = String::new();
        let mut it = a0[1..a0.len() - 1].chars();
        while let Some(c) = it.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(d @ ('"' | '\\')) => out.push(d),
                _ => return Err("invalid escape sequence".to_string()),
            }
        }
        Ok(out)
    }
}
"#,
        c_externs: r#"
static const char *ext_unescape(void *ctx, StrsArena *arena, const char *a0, const char **out) {
    size_t n = strlen(a0);
    char *b = strs_arena_alloc(arena, n);
    size_t k = 0;
    (void)ctx;
    for (size_t i = 1; i + 1 < n; i++) {
        char c = a0[i];
        if (c != '\\') {
            b[k++] = c;
            continue;
        }
        switch (a0[++i]) {
        case 'n': b[k++] = '\n'; break;
        case 't': b[k++] = '\t'; break;
        case 'r': b[k++] = '\r'; break;
        case '"': case '\\': b[k++] = a0[i]; break;
        default: return "invalid escape sequence";
        }
    }
    b[k] = 0;
    *out = b;
    return NULL;
}

static const StrsExterns X = {NULL, ext_unescape};
"#,
        ml_externs: r#"
let x : externs = {
  unescape = (fun a0 ->
    let b = Buffer.create (String.length a0) in
    let i = ref 1 in
    while !i < String.length a0 - 1 do
      let c = a0.[!i] in
      if c <> '\\' then Buffer.add_char b c
      else begin
        incr i;
        match a0.[!i] with
        | 'n' -> Buffer.add_char b '\n'
        | 't' -> Buffer.add_char b '\t'
        | 'r' -> Buffer.add_char b '\r'
        | ('"' | '\\') as d -> Buffer.add_char b d
        | _ -> raise (Action_error "invalid escape sequence")
      end;
      incr i
    done;
    Buffer.contents b);
}
"#,
        ml_features: &[],
        features: &[],
    });
}

/// Go-specific API tests (`go test`) against the generated calc package.
#[test]
fn go_calc_api() {
    if !has("go", "version") {
        eprintln!("go not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-go-{}-calc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("calc")).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc.polyacc")).unwrap();
    let go = polyacc::compile_go("examples/calc.polyacc", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join("go.mod"), "module gotest\n\ngo 1.21\n").unwrap();
    std::fs::write(dir.join("calc").join(&go.path), &go.contents).unwrap();
    std::fs::copy(root.join("tests/go/calc_test.go"), dir.join("calc/calc_test.go")).unwrap();
    let r = Command::new("go").args(["test", "./..."]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "go test failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// Rust-specific API tests (`rustc --test`) against the generated calc module.
#[test]
fn rust_calc_api() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-rs-{}-calc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc.polyacc")).unwrap();
    let rs = polyacc::compile_rust("examples/calc.polyacc", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&rs.path), &rs.contents).unwrap();
    std::fs::copy(root.join("tests/rust/calc_api.rs"), dir.join("main.rs")).unwrap();
    let r = Command::new("rustc").args(["--edition", "2021", "-D", "warnings", "--test", "main.rs", "-o", "t"]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "rustc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "rust API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// OCaml-specific API tests against the generated calc module (tests/ocaml/calc_api.ml).
#[test]
fn ocaml_calc_api() {
    if !has("ocamlopt", "-version") {
        eprintln!("ocamlopt not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-ml-{}-calc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc.polyacc")).unwrap();
    let ml = polyacc::compile_ocaml("examples/calc.polyacc", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&ml.path), &ml.contents).unwrap();
    std::fs::copy(root.join("tests/ocaml/calc_api.ml"), dir.join("main.ml")).unwrap();
    let r = Command::new("ocamlopt")
        .args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "calc.ml", "main.ml", "-o", "t"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(r.status.success(), "ocamlopt failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "OCaml API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// TypeScript-specific API tests (tests/ts/calc_api.ts) against the generated calc module.
#[test]
fn ts_calc_api() {
    if !has("node", "--version") || !has("tsc", "--version") {
        eprintln!("node or tsc not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-ts-{}-calc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc.polyacc")).unwrap();
    let ts = polyacc::compile_ts("examples/calc.polyacc", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&ts.path), &ts.contents).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
    std::fs::write(dir.join("node.d.ts"), TS_NODE_DECLS).unwrap();
    std::fs::copy(root.join("tests/ts/calc_api.ts"), dir.join("main.ts")).unwrap();
    tsc(&dir, &["main.ts", "node.d.ts"]);
    let r = node_ts(&dir, &["main.ts"]);
    assert!(r.status.success(), "TypeScript API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// TypeScript maps whose values are options, key order and persistence (tests/ts/map_options.ts).
#[test]
fn ts_map_options() {
    if !has("node", "--version") || !has("tsc", "--version") {
        eprintln!("node or tsc not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-ts-{}-maps", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = "tests/ts/map_options.polyacc";
    let src = std::fs::read_to_string(root.join(path)).unwrap();
    let ts = polyacc::compile_ts(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&ts.path), &ts.contents).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
    std::fs::write(dir.join("node.d.ts"), TS_NODE_DECLS).unwrap();
    std::fs::copy(root.join("tests/ts/map_options.ts"), dir.join("main.ts")).unwrap();
    tsc(&dir, &["main.ts", "node.d.ts"]);
    let r = node_ts(&dir, &["main.ts"]);
    assert!(r.status.success(), "TypeScript map tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// OCaml's integer modes (tests/ocaml/ints.polyacc): with the default 63-bit `int`, parse_int and
/// every operator report a result that does not fit as an error; with `int=int64` the values are
/// the 64-bit ones of the other targets.
#[test]
fn ocaml_ints() {
    if !has("ocamlopt", "-version") {
        eprintln!("ocamlopt not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(root.join("tests/ocaml/ints.polyacc")).unwrap();
    for (mode, int64) in [("int", false), ("int64", true)] {
        let dir = std::env::temp_dir().join(format!("polyacc-ml-{}-ints-{}", std::process::id(), mode));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ml = polyacc::compile_ocaml_with("tests/ocaml/ints.polyacc", &src, polyacc::backend::ocaml::OcamlOptions { int64 })
            .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        std::fs::write(dir.join(&ml.path), &ml.contents).unwrap();
        std::fs::copy(root.join("tests/ocaml/ints_test.ml"), dir.join("main.ml")).unwrap();
        let r = Command::new("ocamlopt")
            .args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "ints.ml", "main.ml", "-o", "t"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(r.status.success(), "ocamlopt failed:\n{}", String::from_utf8_lossy(&r.stderr));
        let r = Command::new(dir.join("t")).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let expected = std::fs::read_to_string(root.join(format!("tests/ocaml/ints.{}.expected", mode))).unwrap();
        assert_eq!(String::from_utf8(r.stdout).unwrap(), expected, "OCaml ints, int={}", mode);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Compile the C files and run the program in `dir`, with sanitizers when available.
fn run_c(dir: &Path, files: &[&str]) {
    let base = ["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-g", "-o", "t"];
    let gcc = |more: &[&str]| Command::new("gcc").args(base).args(more).args(files).args(["-lm"]).current_dir(dir).output().unwrap();
    let mut r = gcc(&["-fsanitize=address,undefined", "-fno-sanitize-recover=all"]);
    if !r.status.success() {
        // Sanitizers may be unavailable; build without them
        r = gcc(&[]);
    }
    assert!(r.status.success(), "gcc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(dir).output().unwrap();
    assert!(r.status.success(), "C tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// Build the C parser of `spec` in a new directory with `main` as `main.c`, and run it there.
fn c_test(spec: &str, main: &str) {
    if !has("gcc", "--version") {
        eprintln!("gcc not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stem = Path::new(main).file_stem().unwrap().to_str().unwrap();
    let dir = std::env::temp_dir().join(format!("polyacc-c-{}-{}", std::process::id(), stem));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join(spec)).unwrap();
    let files = polyacc::compile_c(spec, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for f in &files {
        std::fs::write(dir.join(&f.path), &f.contents).unwrap();
    }
    let text = std::fs::read_to_string(root.join(main)).unwrap();
    std::fs::write(dir.join("main.c"), &text).unwrap();
    let source = files[1].path.as_str();
    // (A test may include the parser's source to reach its internal functions)
    let included = text.contains(&format!("#include \"{}\"", source));
    let sources = ["main.c", source];
    run_c(&dir, if included { &sources[..1] } else { &sources });
    let _ = std::fs::remove_dir_all(&dir);
}

/// C-specific API tests against the generated calc parser.
#[test]
fn c_calc_api() {
    c_test("examples/calc.polyacc", "tests/c/calc_api.c");
}

/// `[x, ..xs]` in C: what shares a buffer does not change, and memory stays linear.
#[test]
fn c_prepend() {
    c_test("tests/c/prepend.polyacc", "tests/c/prepend.c");
}

#[test]
fn cross_pact() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/pact.polyacc",
        starts: &[("prog", "Prog"), ("top", "Top"), ("opt", "Opt"), ("optt", "Optt")],
        vocab: &["n", "g", "u", "f", "l", "e", "i", "v", "8", "9", "(", ")", ",", ";", "1", "2", "0", "13", "99", "a", "b", "chk", "x"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        features: &[],
        ml_features: &[],
    });
}

#[test]
fn cross_pact_glr() {
    if !available() {
        return;
    }
    run_spec(&Spec {
        path: "tests/cross/pact_glr.polyacc",
        starts: &[("prog", "Prog")],
        vocab: &["a", "bad", "boom", "(", ")", ";", "!"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(ext=True)", "m.Features{Ext: true}", "m::Features { ext: true }", "{.ext = true}"],
        ],
        ml_features: &["default_features", "{ ext = true }"],
    });
}

/// Java-specific API tests (tests/java/CalcApi.java) against the generated calc parser.
#[test]
fn java_calc_api() {
    if !has("javac", "-version") || !has("java", "-version") {
        eprintln!("javac or java not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-java-{}-calc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("calc")).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc.polyacc")).unwrap();
    let jf = polyacc::compile_java("examples/calc.polyacc", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&jf.path), &jf.contents).unwrap();
    std::fs::copy(root.join("tests/java/CalcApi.java"), dir.join("CalcApi.java")).unwrap();
    let r = Command::new("javac").args(["-Xlint:all", "-Werror", "-d", "classes", "CalcApi.java", &jf.path]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "javac failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
    let r = Command::new("java").args(["-cp", "classes", "CalcApi"]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "Java API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}


/// The sanitizer flags for a C++ compiler, if it can link with them (clang may lack the runtimes).
fn cxx_sanitizers(cxx: &str) -> Vec<&'static str> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let flags = vec!["-fsanitize=address,undefined", "-fno-sanitize-recover=all"];
    let mut cache = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
    let ok = *cache.entry(cxx.to_string()).or_insert_with(|| {
        let dir = std::env::temp_dir().join(format!("polyacc-cxxprobe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("p.cpp"), "int main() { return 0; }\n").unwrap();
        let ok = Command::new(cxx).args(&flags).args(["p.cpp", "-o", "p"]).current_dir(&dir).output().map(|o| o.status.success()).unwrap_or(false);
        let _ = std::fs::remove_dir_all(&dir);
        if !ok {
            eprintln!("{} cannot link with the sanitizers; building C++ without them", cxx);
        }
        ok
    });
    if ok {
        flags
    } else {
        vec![]
    }
}

/// C++-specific API tests against the generated calc parser, built with the sanitizers.
#[test]
fn cpp_calc_api() {
    if !has("g++", "--version") {
        eprintln!("g++ not found; skipping");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-cpp-{}-calc", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc.polyacc")).unwrap();
    let files = polyacc::compile_cpp("examples/calc.polyacc", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for f in &files {
        std::fs::write(dir.join(&f.path), &f.contents).unwrap();
    }
    std::fs::copy(root.join("tests/cpp/calc_api.cpp"), dir.join("main.cpp")).unwrap();
    let flags = ["-std=c++17", "-Wall", "-Wextra", "-Werror", "-g"];
    let r = Command::new("g++").args(flags).args(cxx_sanitizers("g++")).args(["main.cpp", "calc.cpp", "-o", "t"]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "g++ failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "C++ API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    // Without exceptions, the parse functions still work (the throwing variants are left out)
    let r = Command::new("g++").args(["-std=c++17", "-Wall", "-Wextra", "-Werror", "-fno-exceptions", "-c", "calc.cpp", "-o", "calc.o"]).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "g++ -fno-exceptions failed:\n{}", String::from_utf8_lossy(&r.stderr));
    // The lifetime rule: AddressSanitizer reports a value read after its arena was reset or
    // destroyed (tests/cpp/calc_misuse.cpp)
    let san = cxx_sanitizers("g++");
    if san.iter().any(|f| f.contains("address")) {
        std::fs::copy(root.join("tests/cpp/calc_misuse.cpp"), dir.join("misuse.cpp")).unwrap();
        let r = Command::new("g++").args(flags).args(&san).args(["misuse.cpp", "calc.cpp", "-o", "misuse"]).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "g++ failed:\n{}", String::from_utf8_lossy(&r.stderr));
        for how in ["reset", "destroy"] {
            let r = Command::new(dir.join("misuse")).arg(how).current_dir(&dir).output().unwrap();
            let err = String::from_utf8_lossy(&r.stderr);
            assert!(!r.status.success() && err.contains("ERROR: AddressSanitizer"), "use after {} not caught:\n{}", how, err);
            assert!(err.contains(if how == "reset" { "use-after-poison" } else { "use-after-free" }), "use after {}:\n{}", how, err);
        }
    } else {
        eprintln!("no AddressSanitizer; skipping the lifetime misuse test");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `check_<rule>` (`Check<Rule>`, `<prefix>check_<rule>`, ...): a start rule's `#[check]` function
/// on a value, with the declared levels and with others (`Levels`, set by code and by name), the
/// table of the diagnostics, and a strict parse with those levels, in every language
/// (tests/cross/funs.polyacc).
#[test]
fn check_api() {
    if !available() {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polyacc-api-{}-funs", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = "tests/cross/funs.polyacc";
    let src = std::fs::read_to_string(root.join(path)).unwrap();
    let input = "mirror <13 7>; mirror <0 2>";
    // Lines: level, position, code, name, message. Then with FN01 a warning, lucky dropped and zero
    // an error, which fails the strict parse.
    let expected = "\
warning 1:12 - lucky lucky leaf 7
error 1:9 FN01 unlucky unlucky leaf
warning 1:1 - - tree at an odd position
warning 1:9 FN01 unlucky unlucky leaf
warning 1:1 - - tree at an odd position
error 1:24 FN02 zero zero leaf
strict 1:24: zero leaf
";
    let run = |cmd: &mut Command, what: &str| -> String {
        let r = cmd.output().unwrap();
        assert!(r.status.success(), "{} failed:\n{}{}", what, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).unwrap()
    };

    let py = polyacc::compile_python(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&py.path), &py.contents).unwrap();
    let driver = format!(
        r#"import funs as m
INPUT = {:?}
def show(rs):
    for r in rs:
        code = name = "-"
        if r.diagnostic is not None:
            info = m.diagnostic_info(r.diagnostic)
            code, name = info.code or "-", info.name
        print(r.level, r.loc.start, code, name, r.message)
v = m.try_parse_prog(INPUT).value
show(m.check_prog(v))
lv = m.Levels()
assert lv.set("FN01", m.Level.WARNING) and lv.set("lucky", m.Level.NONE) and lv.set("zero", m.Level.ERROR)
assert not lv.set("FN09", m.Level.NONE) and len(m.DIAGNOSTICS) == 3
show(m.check_prog(v, levels=lv))
try:
    m.parse_prog(INPUT, levels=lv)
except m.ParseError as e:
    print("strict", e)
"#,
        input
    );
    std::fs::write(dir.join("api.py"), driver).unwrap();
    assert_eq!(run(Command::new("python3").arg("api.py").current_dir(&dir), "python"), expected, "Python");
    if common::install_extension(Path::new(path), "funs", &dir) {
        assert_eq!(run(Command::new("python3").arg("api.py").current_dir(&dir), "python"), expected, "Python with Cython");
    }

    let go = polyacc::compile_go(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::create_dir_all(dir.join("go/funs")).unwrap();
    std::fs::write(dir.join("go/go.mod"), "module gotest\n\ngo 1.21\n").unwrap();
    std::fs::write(dir.join("go/funs").join(&go.path), &go.contents).unwrap();
    let driver = format!(
        r#"package main

import (
	"fmt"

	m "gotest/funs"
)

func show(rs []m.Report) {{
	for _, r := range rs {{
		code, name := "-", "-"
		if d, ok := r.Diagnostic.(m.Diagnostic); ok {{
			info := m.DiagnosticInfoOf(d)
			name = info.Name
			if info.Code != "" {{
				code = info.Code
			}}
		}}
		fmt.Println(r.Level, r.Loc.Start, code, name, r.Message)
	}}
}}

func main() {{
	input := {:?}
	v := m.TryParseProg(input, nil).Value
	show(m.CheckProg(v, nil))
	lv := &m.Levels{{}}
	if !lv.Set("FN01", m.LevelWarning) || !lv.Set("lucky", m.LevelNone) || !lv.Set("zero", m.LevelError) || lv.Set("FN09", m.LevelNone) || len(m.Diagnostics) != 3 {{
		panic("Levels.Set")
	}}
	show(m.CheckProg(v, lv))
	if _, err := m.ParseProg(input, lv); err != nil {{
		fmt.Println("strict", err)
	}}
}}
"#,
        input
    );
    std::fs::write(dir.join("go/main.go"), driver).unwrap();
    assert_eq!(run(Command::new("go").args(["run", "."]).current_dir(dir.join("go")), "go"), expected, "Go");

    let rs = polyacc::compile_rust(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&rs.path), &rs.contents).unwrap();
    let driver = format!(
        r#"mod funs;
fn show(rs: &[funs::Report<funs::Diagnostic>]) {{
    for r in rs {{
        let (code, name) = match &r.diagnostic {{
            Some(d) => (if d.code().is_empty() {{ "-" }} else {{ d.code() }}, d.name()),
            None => ("-", "-"),
        }};
        println!("{{}} {{}} {{}} {{}} {{}}", r.level, r.loc.start, code, name, r.message);
    }}
}}
fn main() {{
    let input = {:?};
    let v = funs::try_parse_prog(input, &funs::Levels::default()).value.unwrap();
    show(&funs::check_prog(&v, &funs::Levels::default()));
    let mut lv = funs::Levels::default();
    assert!(lv.set("FN01", funs::Level::Warning) && lv.set("lucky", funs::Level::None) && lv.set("zero", funs::Level::Error));
    assert!(!lv.set("FN09", funs::Level::None) && funs::DIAGNOSTICS.len() == 3);
    show(&funs::check_prog(&v, &lv));
    if let Err(e) = funs::parse_prog(input, &lv) {{
        println!("strict {{}}", e);
    }}
}}
"#,
        input
    );
    std::fs::write(dir.join("main.rs"), driver).unwrap();
    run(Command::new("rustc").args(["--edition", "2021", "-D", "warnings", "main.rs", "-o", "rs_api"]).current_dir(&dir), "rustc");
    assert_eq!(run(&mut Command::new(dir.join("rs_api")), "rust"), expected, "Rust");

    if has("gcc", "--version") {
        let files = polyacc::compile_c(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        for f in &files {
            std::fs::write(dir.join(&f.path), &f.contents).unwrap();
        }
        let driver = format!(
            r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "funs.h"

static void show(FunsReports rs) {{
    for (size_t i = 0; i < rs.len; i++) {{
        const FunsReport *r = &rs.items[i];
        const char *code = "-", *name = "-";
        if (r->diagnostic) {{
            const FunsDiagnosticInfo *info = funs_diagnostic_info(r->diagnostic);
            name = info->name;
            if (*info->code) code = info->code;
        }}
        printf("%s %d:%d %s %s %s\n", funs_level_name(r->level), (int)r->loc.start.line, (int)r->loc.start.col, code, name, r->message);
    }}
}}

int main(void) {{
    FunsArena *a = funs_arena_new();
    const char *src = {:?};
    FunsProgResult r = funs_try_parse_prog(a, src, strlen(src), NULL);
    show(funs_check_prog(a, r.value, NULL));
    FunsLevels lv = {{0}};
    if (!funs_levels_set(&lv, "FN01", FUNS_LEVEL_WARNING) || !funs_levels_set(&lv, "lucky", FUNS_LEVEL_NONE) || !funs_levels_set(&lv, "zero", FUNS_LEVEL_ERROR) || funs_levels_set(&lv, "FN09", FUNS_LEVEL_NONE)) abort();
    if (sizeof funs_diagnostics / sizeof funs_diagnostics[0] != 3) abort();
    show(funs_check_prog(a, r.value, &lv));
    FunsProgResult s;
    FunsSyntaxError *e = NULL;
    if (!funs_parse_prog(a, src, strlen(src), &lv, &s.value, &e)) printf("strict %s\n", funs_error_string(a, e));
    funs_arena_free(a);
    return 0;
}}
"#,
            input
        );
        std::fs::write(dir.join("main.c"), driver).unwrap();
        run(Command::new("gcc").args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "main.c", "funs.c", "-o", "c_api"]).current_dir(&dir), "gcc");
        assert_eq!(run(&mut Command::new(dir.join("c_api")), "c"), expected, "C");
    }
    if has("ocamlopt", "-version") {
        let ml = polyacc::compile_ocaml(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        std::fs::create_dir_all(dir.join("ocaml")).unwrap();
        std::fs::write(dir.join("ocaml").join(&ml.path), &ml.contents).unwrap();
        let driver = format!(
            r#"open Funs
let show rs =
  List.iter
    (fun (r : diagnostic report) ->
      let code, name =
        match r.diagnostic with
        | Some d -> let i = diagnostic_info d in ((if i.code = "" then "-" else i.code), i.name)
        | None -> ("-", "-")
      in
      Printf.printf "%s %s %s %s %s\n" (Level.name r.level) (string_of_pos r.loc.start) code name r.message)
    rs
let () =
  let input = {:?} in
  let v = Option.get (try_parse_prog input).value in
  show (check_prog v);
  let set n l lv = match levels_set n l lv with Some lv -> lv | None -> failwith "levels_set" in
  let lv = default_levels |> set "FN01" Level.Warning |> set "lucky" Level.None |> set "zero" Level.Error in
  assert (levels_set "FN09" Level.None lv = None && Array.length diagnostics = 3);
  show (check_prog ~levels:lv v);
  match parse_prog ~levels:lv input with
  | _ -> ()
  | exception Parse_error e -> print_endline ("strict " ^ string_of_syntax_error e)
"#,
            input
        );
        std::fs::write(dir.join("ocaml/main.ml"), driver).unwrap();
        run(Command::new("ocamlopt").args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "funs.ml", "main.ml", "-o", "ml_api"]).current_dir(dir.join("ocaml")), "ocamlopt");
        assert_eq!(run(&mut Command::new(dir.join("ocaml/ml_api")), "ocaml"), expected, "OCaml");
    }
    if has("node", "--version") && has("tsc", "--version") {
        let ts = polyacc::compile_ts(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let tdir = dir.join("ts");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join(&ts.path), &ts.contents).unwrap();
        std::fs::write(tdir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
        std::fs::write(tdir.join("node.d.ts"), TS_NODE_DECLS).unwrap();
        let driver = format!(
            r#"import * as m from "./funs.ts";

function show(rs: readonly m.Report<m.Diagnostic>[]): void {{
  for (const r of rs) {{
    let code = "-";
    let name = "-";
    if (r.diagnostic !== null) {{
      const info = m.diagnosticInfo(r.diagnostic);
      code = info.code ?? "-";
      name = info.name;
    }}
    process.stdout.write(`${{r.level}} ${{r.loc.start}} ${{code}} ${{name}} ${{r.message}}\n`);
  }}
}}

const input = {:?};
const v = m.tryParseProg(input).value!;
show(m.checkProg(v));
const lv = new m.Levels();
if (!lv.set("FN01", "warning") || !lv.set("lucky", "none") || !lv.set("zero", "error") || lv.set("FN09", "none") || m.DIAGNOSTICS.length !== 3) {{
  throw new Error("Levels.set");
}}
show(m.checkProg(v, lv));
try {{
  m.parseProg(input, {{ levels: lv }});
}} catch (e) {{
  if (!(e instanceof m.ParseError)) throw e;
  process.stdout.write(`strict ${{e.message}}\n`);
}}
"#,
            input
        );
        std::fs::write(tdir.join("api.ts"), driver).unwrap();
        tsc(&tdir, &["api.ts", "node.d.ts"]);
        assert_eq!(run(Command::new("node").args(["--experimental-strip-types", "--no-warnings", "api.ts"]).current_dir(&tdir), "node"), expected, "TypeScript");
    }
    if has("javac", "-version") && has("java", "-version") {
        let jf = polyacc::compile_java(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        std::fs::create_dir_all(dir.join("java/funs")).unwrap();
        std::fs::write(dir.join("java").join(&jf.path), &jf.contents).unwrap();
        let driver = format!(
            r#"import funs.Funs;
import funs.Funs.*;
import java.util.List;

public class Api {{
    static void show(List<Report> rs) {{
        for (Report r : rs) {{
            String code = "-", name = "-";
            if (r.diagnostic().isPresent()) {{
                DiagnosticInfo info = Funs.diagnosticInfo(r.diagnostic().get());
                name = info.name();
                if (!info.code().isEmpty()) {{
                    code = info.code();
                }}
            }}
            System.out.println(r.level() + " " + r.loc().start() + " " + code + " " + name + " " + r.message());
        }}
    }}

    public static void main(String[] args) {{
        String input = {:?};
        List<Out> v = Funs.tryParseProg(input).value().get();
        show(Funs.checkProg(v));
        Levels lv = new Levels();
        if (!lv.set("FN01", Level.WARNING) || !lv.set("lucky", Level.NONE) || !lv.set("zero", Level.ERROR) || lv.set("FN09", Level.NONE) || Funs.DIAGNOSTICS.size() != 3) {{
            throw new AssertionError("Levels.set");
        }}
        show(Funs.checkProg(v, lv));
        try {{
            Funs.parseProg(input, lv);
        }} catch (ParseError e) {{
            System.out.println("strict " + e.getMessage());
        }}
    }}
}}
"#,
            input
        );
        std::fs::write(dir.join("java/Api.java"), driver).unwrap();
        let jdir = dir.join("java");
        let r = Command::new("javac").args(["-Xlint:all", "-Werror", "-d", "classes", "Api.java", &jf.path]).current_dir(&jdir).output().unwrap();
        assert!(r.status.success(), "javac failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
        assert_eq!(run(Command::new("java").args(["-cp", "classes", "Api"]).current_dir(&jdir), "java"), expected, "Java");
    }
    if has("g++", "--version") {
        let files = polyacc::compile_cpp(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        for f in &files {
            std::fs::write(dir.join(&f.path), &f.contents).unwrap();
        }
        let driver = format!(
            r#"#include <cstdlib>
#include <iostream>
#include "funs.hpp"

static void show(const std::vector<funs::Report<funs::Diagnostic>>& rs) {{
    for (const auto& r : rs) {{
        std::string code = "-", name = "-";
        if (r.diagnostic) {{
            const funs::DiagnosticInfo& info = funs::diagnostic_info(*r.diagnostic);
            name = info.name;
            if (*info.code) code = info.code;
        }}
        std::cout << r.level << " " << r.loc.start << " " << code << " " << name << " " << r.message << "\n";
    }}
}}

int main() {{
    std::string src = {:?};
    funs::Arena arena;
    auto r = funs::try_parse_prog(arena, src);
    show(funs::check_prog(arena, *r.value));
    funs::Levels lv;
    if (!lv.set("FN01", funs::Level::Warning) || !lv.set("lucky", funs::Level::None) || !lv.set("zero", funs::Level::Error) || lv.set("FN09", funs::Level::None)) std::abort();
    if (sizeof funs::DIAGNOSTICS / sizeof funs::DIAGNOSTICS[0] != 3) std::abort();
    show(funs::check_prog(arena, *r.value, lv));
    auto s = funs::parse_prog(arena, src, lv);
    if (!s) std::cout << "strict " << s.error() << "\n";
    return 0;
}}
"#,
            input
        );
        std::fs::write(dir.join("main.cpp"), driver).unwrap();
        run(
            Command::new("g++").args(["-std=c++17", "-Wall", "-Wextra", "-Werror"]).args(cxx_sanitizers("g++")).args(["main.cpp", "funs.cpp", "-o", "cpp_api"]).current_dir(&dir),
            "g++",
        );
        assert_eq!(run(&mut Command::new(dir.join("cpp_api")), "c++"), expected, "C++");
    }
    // The interpreter, as `polyacc run` uses it
    {
        use polyacc::interp::{Interp, Level};
        let out = polyacc::check(path, &src);
        let (g, v) = out.grammar.unwrap();
        let it = Interp::new(out.checked.unwrap(), g, v);
        let show = |rs: &[polyacc::interp::Report], out: &mut String| {
            for r in rs {
                let code = it.code(r).unwrap_or("-");
                let _ = writeln!(out, "{} {} {}", r.level, r.loc.start, code);
            }
        };
        let v = it.try_parse(0, "prog", input).unwrap().value.unwrap();
        let mut got = String::new();
        show(&it.check("prog", &v), &mut got);
        it.set_level("FN01", Level::Warning).unwrap();
        it.set_level("lucky", Level::None).unwrap();
        it.set_level("zero", Level::Error).unwrap();
        assert!(it.set_level("FN09", Level::None).is_err());
        show(&it.check("prog", &v), &mut got);
        let want: String = expected.lines().filter(|l| !l.starts_with("strict")).map(|l| l.split(' ').take(3).collect::<Vec<_>>().join(" ") + "\n").collect();
        assert_eq!(got, want, "interpreter");
        let e = it.parse(0, "prog", input).unwrap().unwrap_err();
        assert_eq!(format!("strict {}: {}\n", e.loc.start, e.message), expected.lines().last().unwrap().to_string() + "\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The C parsing loop grows its stack when an empty production is reduced on a full stack (it
/// wrote past the end): nested parentheses, each with an empty rule after `(`, built with sanitizers
/// when available.
#[test]
fn c_empty_reduction_on_full_stack() {
    if !has("gcc", "--version") {
        eprintln!("gcc not found; skipping");
        return;
    }
    let dir = std::env::temp_dir().join(format!("polyacc-c-{}-nest", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = "grammar Nest\n\ntoken \"(\" \")\" \"x\"\n\nstart e\n\nrule e =\n  | \"(\" mark inner=e \")\" { inner + 1 }\n  | \"x\" { 0 }\n\nrule mark =\n  | { 0 }\n";
    let files = polyacc::compile_c("nest.polyacc", src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for f in &files {
        std::fs::write(dir.join(&f.path), &f.contents).unwrap();
    }
    let main = r#"#include "nest.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(void) {
    for (size_t depth = 100; depth <= 5000; depth += 37) {
        char *s = malloc(2 * depth + 2);
        memset(s, '(', depth);
        s[depth] = 'x';
        memset(s + depth + 1, ')', depth);
        s[2 * depth + 1] = 0;
        NestArena *a = nest_arena_new();
        int64_t v = 0;
        NestSyntaxError *err = NULL;
        if (!nest_parse_e(a, s, 2 * depth + 1, &v, &err) || v != (int64_t)depth) {
            fprintf(stderr, "depth %zu: %lld\n", depth, (long long)v);
            return 1;
        }
        nest_arena_free(a);
        free(s);
    }
    return 0;
}
"#;
    std::fs::write(dir.join("main.c"), main).unwrap();
    let base = ["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-g", "main.c", "nest.c", "-o", "t"];
    let mut args: Vec<&str> = base.to_vec();
    args.push("-fsanitize=address,undefined");
    let mut r = Command::new("gcc").args(&args).current_dir(&dir).output().unwrap();
    if !r.status.success() {
        r = Command::new("gcc").args(base).current_dir(&dir).output().unwrap();
    }
    assert!(r.status.success(), "gcc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).output().unwrap();
    assert!(r.status.success(), "nested parse failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}
