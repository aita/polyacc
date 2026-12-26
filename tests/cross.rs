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
use common::{build, cxx, have, java_stderr, Run as _, SANITIZE};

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
import json, re, sys
import MODULE as m

EXTERNS

FEATS

SURROGATES = sys.argv[1].endswith("surrogates.jsonl")

def plain(text: str, escape: str = r"\\") -> str:
    if not SURROGATES:
        return text
    # Texts keep surrogates, messages show them as \\udfff, and char_code gives their numbers (of those
    # of `SURROGATES` in tests/cross.rs)
    text = re.sub(r"\b(55296|57343)\b", "65533", text)
    return re.sub(r"[\ud800-\udfff]|" + escape + "ud[89a-f][0-9a-f]{2}", "\ufffd", text)

def sexp(v: object) -> str:
    # The backslash of a message is escaped here. (Others before it are of the text)
    return plain(m.to_sexp(v), r"\\\\")

def emit(start: str, src: str) -> None:
    out = []
    start, _, k = start.partition("@")
    kw = {"features": FEATURES[int(k)]} if k else {}
    start, on = start.rstrip("!"), start.endswith("!")
    if on:
        kw["states"] = states()
    parse = getattr(m, "parse_" + start)
    reports: list = []
    rep = {"reports": reports} if "reports" in parse.__kwdefaults__ else {}
    errors = ()
    ok = True
    try:
        v = parse(src, *X, **kw, **rep)
    except m.ParseError as e:
        v = e.value
        ok = e.has_value
        errors = e.errors
    out.append("accepted" if ok else "rejected")
    if ok:
        out.append("value " + sexp(v))
    if ok and HANDLERS and (not errors or not REPAIR):
        # The states at the end, from the checkpoint API
        toks = m.tokenize(src, *X, **(kw if TOKENS_VARY else {}))
        cp = getattr(m, "start_" + start)(*X, **kw)
        while not isinstance(cp, m.Accepted):
            cp = cp.offer(next(toks)) if isinstance(cp, m.InputNeeded) else cp.resume()
        for h, s in zip(HANDLERS, cp.states):
            out.append(f"state {h} " + sexp(s))
    for e in errors:
        out.append("error " + sexp(e))
        # #if locale
        out += [f"in {l} {plain(e.message_in(l))}" for l in m.LOCALES]
        # #end
    for d in reports:
        ds = "-" if d.diagnostic is None else sexp(d.diagnostic)
        out.append(f"report {d.level} {d.loc.start} {ds} {plain(d.message)}")
        # #if locale
        out += [f"in {l} {plain(d.message_in(l))}" for l in m.LOCALES]
        # #end
    try:
        v = parse(src, *X, max_errors=1, **kw)
        out.append("strict ok " + sexp(v))
    except m.ParseError as e:
        out.append("strict error " + plain(str(e)))
        # #if locale
        out += [f"in {l} {plain(e.message_in(l))}" for l in m.LOCALES]
        # #end
    # #if dialects
    if errors:
        reports.clear()
        try:
            lenient = "ok " + sexp(parse(src, *X, **rep, lenient=m.Level.WARNING, **kw))
        except m.ParseError as e:
            lenient = "error " + plain(str(e))
        if reports:
            out.append("lenient " + lenient)
        out += [f"note {d.level} {d.loc.start} {plain(d.message)}" for d in reports]
    # #end
    tokens = list(m.tokenize(src, *X, **(kw if TOKENS_VARY else {})SKIPPED))
    toks = [f"{t.kind}:{t.loc}" for t in tokens]
    for t in tokens:
        assert src[t.loc.start.offset : t.loc.end.offset] == t.text, t
    out.append("tokens " + " ".join(toks))
KEPT
    print("\n".join(out))

for i, line in enumerate(open(sys.argv[1], encoding="utf-8")):
    start, src = json.loads(line)
    print(f"# {i}")
    emit(start, src)
"##;

/// For a plain module (`--opt style=plain`), after the functions of `PY_DRIVER`: the first error, or the states at the
/// end and the reports; the result without `reports`; and the tokens. Its values are printed as those of the full module, of which they have
/// the names.
const PY_PLAIN: &str = r##"
import dataclasses, enum, importlib.util, typing

sys.setrecursionlimit(200000)
spec = importlib.util.spec_from_file_location("plain_MODULE", "plain/MODULE.py")
p = importlib.util.module_from_spec(spec)
sys.modules["plain_MODULE"] = p
spec.loader.exec_module(p)

def class_of(v: object, to: object) -> object:
    # (A name that only the plain module has makes one of the spec longer there)
    name = type(v).__name__
    while not hasattr(to, name):
        name = name.removesuffix("_")
    return getattr(to, name)

# The class of the maps of a type in the plain module, from the annotation (a field's, or a result's)
def maps_in(hint: object) -> list:
    if isinstance(hint, type) and hasattr(hint, "_root"):
        return [hint]
    return [x for a in typing.get_args(hint) for x in maps_in(a)]

def convert(v: object, to: object, hint: object = None) -> object:
    if isinstance(v, enum.Enum):
        return class_of(v, to)[v.name]
    if hasattr(v, "_root"):
        [cls] = [m.Map] if to is m else maps_in(hint)
        values = None if to is m else typing.get_type_hints(cls.set)["v"]
        made = cls()
        for k, x in v.items():
            made = made.set(convert(k, to), convert(x, to, values))
        return made
    if isinstance(v, tuple) and hasattr(v, "_fields"):
        cls = class_of(v, to)
        hints = list(typing.get_type_hints(cls).values()) if to is p else [None] * len(v)
        return cls(*(convert(x, to, h) for x, h in zip(v, hints)))
    if isinstance(v, tuple):
        return tuple(convert(x, to, h) for x, h in zip(v, typing.get_args(hint) or [None] * len(v)))
    if isinstance(v, (list, m.FrozenList)):
        return [convert(x, to, hint) for x in v] if to is p else m.FrozenList(convert(x, to) for x in v)
    if dataclasses.is_dataclass(v):
        cls = class_of(v, to)
        hints = typing.get_type_hints(cls) if to is p else {}
        # (`field` is `field_` in the plain module)
        fields = {"field_" if to is p and f.name == "field" else f.name: getattr(v, f.name) for f in dataclasses.fields(v)}
        if to is m and not hasattr(cls, "field_") and "field_" in fields:
            fields["field"] = fields.pop("field_")
        return cls(**{n: convert(x, to, hints.get(n)) for n, x in fields.items()})
    return v

def extern(f: object, hint: object) -> object:
    def call(_self: object, *args: object) -> object:
        try:
            return convert(f(*(convert(a, m) for a in args)), p, hint)
        except m.ActionError as e:
            raise p.ActionError(e.message)
    return call

names = [n for n in vars(p.Externs) if n[:2] != "__"]
Y = tuple(type("E", (p.Externs,), {n: extern(getattr(x, n), typing.get_type_hints(getattr(p.Externs, n)).get("return")) for n in names})() for x in X)

def at(q: object) -> str:
    return f"{q.start.line}:{q.start.col}-{q.end.line}:{q.end.col}"

# What the actions of the last parse got
hosts: list = []
if HANDLERS:
    Host = p._Host
    p._Host = lambda *args: (hosts.append(Host(*args)), hosts[-1])[1]
    fields = [f.name for f in dataclasses.fields(p.States)]

def emit(start: str, src: str) -> None:
    start, _, k = start.partition("@")
    kw = {"features": convert(FEATURES[int(k)], p)} if k else {}
    start, on = start.rstrip("!"), start.endswith("!")
    if on:
        kw["states"] = convert(states(), p)
        given = repr([m.to_sexp(convert(getattr(kw["states"], f), m)) for f in fields])
    parse = getattr(p, "parse_" + start)
    checks = "reports" in parse.__code__.co_varnames
    reports: list = []
    try:
        v = parse(src, *Y, **kw, **({"reports": reports} if checks else {}))
        for h, f in zip(HANDLERS, fields if HANDLERS else []):
            print(f"state {h} " + sexp(convert(getattr(hosts[-1].states, f), m)))
        for d in reports:
            ds = "-" if d.diagnostic is None else sexp(convert(d.diagnostic, m))
            print(f"report {d.level.value} {d.loc.start.line}:{d.loc.start.col} {ds} {plain(d.message)}")
    except p.ParseError as e:
        assert not reports
        print("error " + sexp(convert(e.error, m)))
    try:
        print("strict ok " + sexp(convert(parse(src, *Y, **kw), m)))
    except p.ParseError as e:
        print("strict error " + plain(str(e)))
    if on:
        assert given == repr([m.to_sexp(convert(getattr(kw["states"], f), m)) for f in fields])
    toks = p.tokenize(src, *Y, **(kw if TOKENS_VARY else {}))
    print("tokens " + " ".join(f"{t.kind}:{at(t.loc)}" for t in toks))
    for t in toks:
        assert src[t.loc.start.offset : t.loc.end.offset] == t.text, t
"##;

const GO_DRIVER: &str = r##"package main

import (
	"bufio"
	"fmt"
	"os"
	"slices"
	"strconv"
	"strings"

	m "gotest/PKG"
)

EXTERNS

FEATS

func emit(start, src string) {
KEPT_LIST
FEATSETUP
	var out []string
	var value any
	var err error
	var diags []m.Report
	var sv any
	var serr error
	switch start {
CASES
	default:
		panic("unknown start " + start)
	}
	failed, _ := err.(*m.ParseError)
	var errs []*m.SyntaxError
	if failed != nil {
		errs = failed.Errors
		if !slices.EqualFunc(failed.Diagnostics, diags, func(a, b m.Report) bool { return a.Message == b.Message }) {
			panic("not the same reports")
		}
	}
	if failed == nil || failed.HasValue {
		out = append(out, "accepted", "value "+m.ToSexp(value))
	} else {
		out = append(out, "rejected")
	}
STATES
	for _, e := range errs {
		out = append(out, "error "+m.ToSexp(e))
		// #if locale
		for _, l := range m.Locales {
			out = append(out, "in "+l+" "+e.MessageIn(l))
		}
		// #end
	}
	for _, d := range diags {
		ds := "-"
		if d.Diagnostic != nil {
			ds = m.ToSexp(d.Diagnostic)
		}
		out = append(out, fmt.Sprintf("report %s %s %s %s", d.Level, d.Loc.Start, ds, d.Message))
		// #if locale
		for _, l := range m.Locales {
			out = append(out, "in "+l+" "+d.MessageIn(l))
		}
		// #end
	}
	if serr != nil {
		out = append(out, "strict error "+serr.Error())
		// #if locale
		for _, l := range m.Locales {
			out = append(out, "in "+l+" "+serr.(*m.ParseError).MessageIn(l))
		}
		// #end
	} else {
		out = append(out, "strict ok "+m.ToSexp(sv))
	}
	// #if dialects
	if len(errs) > 0 {
		diags = nil
		switch start {
LENIENT
		}
		if len(diags) == 0 {
			// Of no other dialect
		} else if serr != nil {
			out = append(out, "lenient error "+serr.Error())
		} else {
			out = append(out, "lenient ok "+m.ToSexp(sv))
		}
		for _, d := range diags {
			out = append(out, fmt.Sprintf("note %s %s %s", d.Level, d.Loc.Start, d.Message))
		}
	}
	// #end
	var toks []string
	tokens := m.Tokenize(src TXARG)
	for _, t := range tokens {
		toks = append(toks, fmt.Sprintf("%d:%s", t.Kind, t.Loc))
		// (The texts of tokens have U+FFFD for bytes that are not UTF-8)
		if s := src[t.Loc.Start.Offset:t.Loc.End.Offset]; s != t.Text && string([]rune(s)) != t.Text {
			panic("not the text of the token: " + s)
		}
	}
	out = append(out, "tokens "+strings.Join(toks, " "))
KEPT
	fmt.Println(strings.Join(out, "\n"))
}

// Parse one JSON line of the form ["start", "input"]. (encoding/json replaces bytes that are not UTF-8.)
func jsonPair(line string) []string {
	var out []string
	for i := 0; i < len(line); i++ {
		if line[i] != '"' {
			continue
		}
		var b []byte
		for i++; line[i] != '"'; i++ {
			if line[i] != '\\' {
				b = append(b, line[i])
				continue
			}
			i++
			switch line[i] {
			case 'n':
				b = append(b, '\n')
			case 't':
				b = append(b, '\t')
			case 'r':
				b = append(b, '\r')
			case 'u':
				c, err := strconv.ParseUint(line[i+1:i+5], 16, 32)
				if err != nil {
					panic(err)
				}
				b = append(b, string(rune(c))...)
				i += 4
			default:
				b = append(b, line[i])
			}
		}
		out = append(out, string(b))
	}
	return out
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
		c := jsonPair(sc.Text())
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

/// The result of a parse in an arena of its own, whose value has the type of `_v`
fn owned_like<T: m::Family>(_v: &m::Owned<T>, f: impl for<'a> FnOnce(&'a m::Arena) -> m::Parsed<T::At<'a>, DIAG_A>) -> m::Parsed<m::Owned<T>, m::Owned<DIAG_S>> {
    m::Owned::new_parsed(f)
}

// #if locale
fn locales(message: impl Fn(&str) -> String) -> String {
    m::LOCALES.iter().map(|l| format!("\nin {} {}", l, message(l))).collect()
}
// #end

fn emit(arena: &m::Arena, start: &str, src: &str) {
FEATSETUPEXTSETUP
KEPT_LIST    let mut out: Vec<String> = Vec::new();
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
STATES
    for e in errs {
        out.push(format!("error {}", e));
    }
    for d in diags {
        out.push(d);
    }
    out.push(strict);
    let tokens = m::tokenize(arena, src TXARG);
    for t in tokens.iter() {
        assert_eq!(&src[t.loc.start.offset..t.loc.end.offset], t.text);
    }
    let toks: Vec<String> = tokens.iter().map(|t| format!("{}:{}", t.kind, t.loc)).collect();
    out.push(format!("tokens {}", toks.join(" ")));
KEPT
    println!("{}", out.join("\n"));
}

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let mut arena = m::Arena::new();
    for (i, line) in std::fs::read_to_string(path).unwrap().lines().enumerate() {
        let (start, src) = json_pair(line);
        println!("# {}", i);
        // Every other input uses the memory of the one before again
        if i % 2 == 0 {
            arena = m::Arena::new();
        } else {
            arena.reset();
        }
        emit(&arena, &start, &src);
    }
}
"##;

const C_DRIVER: &str = r##"#include "MODULE.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

EXTERNS

/* Parse a JSON string starting at *p (just after the opening quote) into buf. */
static char *json_str(const char **p, size_t *len) {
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
    *len = n;
    *p = s + 1;
    return out;
}

FEATS

static void emit(const char *start, const char *src, size_t len) {
KEPT_LISTFEATSETUP
    /* An arena that is reset for every other input, and one of its own for the others */
    static PArena *shared;
    static size_t count;
    bool reuse = count++ % 2 == 0;
    if (!shared) shared = P_arena_new();
    if (reuse) P_arena_reset(shared);
    PArena *a = reuse ? shared : P_arena_new();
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
        size_t from = toks.items[i].loc.start.offset, to = toks.items[i].loc.end.offset;
        if (to - from != toks.items[i].text.len || memcmp(src + from, toks.items[i].text.ptr, to - from)) abort();
    }
    printf("\n");
KEPT
    if (!reuse) P_arena_free(a);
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
        size_t len;
        char *start = json_str(&p, &len);
        p = strchr(p, '"') + 1;
        char *src = json_str(&p, &len);
        printf("# %d\n", i);
        emit(start, src, len);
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
KEPT_LISTFEATSETUP
  let out = Buffer.create 256 in
  let add s = Buffer.add_string out s; Buffer.add_char out '\n' in
  (match start with
CASES
  | _ -> failwith ("unknown start " ^ start));
  let show (t : token) =
    let from = t.loc.start.offset in
    if String.sub src from (t.loc.end_.offset - from) <> t.text then failwith ("not the text of the token: " ^ t.text);
    string_of_int t.kind ^ ":" ^ string_of_loc t.loc
  in
  let tokens = tokenize TXARG src in
  add ("tokens " ^ String.concat " " (List.map show tokens));
KEPT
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

/** All that a parse gives. The value is undefined if there is none. */
function outcome<T>(parse: (reports: NonNullable<m.ParseOptions["reports"]>) => T): { value: T | undefined; errors: readonly m.SyntaxErrorInfo[]; diagnostics: readonly m.Report[] } {
  const diagnostics: NonNullable<m.ParseOptions["reports"]> = [];
  try {
    return { value: parse(diagnostics), errors: [], diagnostics };
  } catch (e) {
    if (!(e instanceof m.ParseError)) throw e;
    if (e.diagnostics.length !== diagnostics.length || e.diagnostics.some((d, i) => d !== diagnostics[i])) throw new Error("not the same reports");
    return { value: e.value as T | undefined, errors: e.errors, diagnostics };
  }
}

const SURROGATES = process.argv[2]!.endsWith("surrogates.jsonl");

/** As in the Python driver */
function plain(text: string, escaped = /[\ud800-\udfff]|\\ud[89a-f][0-9a-f]{2}/gu): string {
  return SURROGATES ? text.replace(/\b(55296|57343)\b/g, "65533").replace(escaped, "\ufffd") : text;
}

function sexp(text: string): string {
  return plain(text, /[\ud800-\udfff]|\\\\ud[89a-f][0-9a-f]{2}/gu);
}

function emit(start: string, src: string): string {
KEPT_LISTFEATSETUP
  const out: string[] = [];
  let accepted: boolean;
  let value: string;
  let errors: readonly m.SyntaxErrorInfo[];
  let diags: readonly m.Report[];
  let strict: string | m.ParseError;
  let lenient = "";
  let notes: NonNullable<m.ParseOptions["reports"]> = [];
  switch (start) {
CASES
    default:
      throw new Error("unknown start " + start);
  }
  if (accepted) {
    out.push("accepted", "value " + sexp(value));
  } else {
    out.push("rejected");
  }
  // #if locale
  const locales = (e: m.SyntaxErrorInfo | m.Report | m.ParseError) => m.LOCALES.map((l) => `\nin ${l} ${plain(m.messageIn(e, l))}`).join("");
  // #end
  // #if !locale
  const locales = (_: unknown) => "";
  // #end
STATES
  for (const e of errors) out.push("error " + sexp(m.toSexp(e)) + locales(e));
  for (const d of diags) {
    const ds = d.diagnostic === null ? "-" : sexp(m.toSexp(d.diagnostic));
    out.push(`report ${d.level} ${d.loc.start} ${ds} ${plain(d.message)}${locales(d)}`);
  }
  out.push(strict instanceof m.ParseError ? plain("strict error " + strict.message) + locales(strict) : sexp(strict));
  if (notes.length > 0) out.push(plain(lenient), ...notes.map((d) => `note ${d.level} ${d.loc.start} ${plain(d.message)}`));
  const tokens = m.tokenize(src TXARG);
  for (const t of tokens) {
    if (src.slice(t.loc.start.offset, t.loc.end.offset) !== t.text) throw new Error("not the text of the token: " + t.text);
  }
  out.push("tokens " + tokens.map((t) => `${t.kind}:${t.loc}`).join(" "));
KEPT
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

/// What the drivers print of the skips with names: their texts, how many are before and after each
/// token, and, if there are no errors, that the parse gives them as well
const RS_KEPT: &str = r##"    for s in skipped.iter() {
        out.push(format!("skipped {}:{} {}", s.kind, s.loc, m::to_sexp(&s.text)));
    }
    let around: Vec<String> = tokens.iter().map(|t| format!("{},{}", skipped.before(t.loc).len(), skipped.after(t.loc).len())).collect();
    out.push(format!("around {}", around.join(" ")));
    let kept = match start {
CASES        _ => unreachable!(),
    };
    for t in tokens.iter().filter(|_| kept.errors.is_empty()) {
        assert_eq!(kept.skipped_before(t.loc).len(), skipped.before(t.loc).len());
        assert_eq!(kept.skipped_after(t.loc).len(), skipped.after(t.loc).len());
    }
    out.push(format!("kept {}", if kept.errors.is_empty() { kept.skipped.len().to_string() } else { "-".into() }));
"##;

const GO_KEPT: &str = r##"	for _, s := range skipped.Items {
		out = append(out, fmt.Sprintf("skipped %d:%s %s", s.Kind, s.Loc, m.ToSexp(s.Text)))
	}
	var around []string
	for _, t := range tokens {
		around = append(around, fmt.Sprintf("%d,%d", len(skipped.Before(t.Loc)), len(skipped.After(t.Loc))))
	}
	out = append(out, "around "+strings.Join(around, " "))
	// (What it had is gone)
	kept := skipped
	var kerr error
	switch start {
CASES	}
	if kerr != nil {
		out = append(out, "kept -")
	} else {
		out = append(out, fmt.Sprintf("kept %d", len(kept.Items)))
	}
"##;

const TS_KEPT: &str = r##"  for (const s of skipped) out.push(`skipped ${s.kind}:${s.loc} ${sexp(m.toSexp(s.text))}`);
  out.push("around " + tokens.map((t) => `${skipped.before(t.loc).length},${skipped.after(t.loc).length}`).join(" "));
  // (What it had is gone)
  try {
    switch (start) {
CASES    }
    out.push(`kept ${skipped.items.length}`);
  } catch (e) {
    if (!(e instanceof m.ParseError)) throw e;
    out.push("kept -");
  }
"##;

const PY_KEPT: &str = r##"    for s in skipped:
        out.append(f"skipped {s.kind}:{s.loc} {sexp(s.text)}")
    out.append("around " + " ".join(f"{len(skipped.before(t.loc))},{len(skipped.after(t.loc))}" for t in tokens))
    # (What it had is gone)
    try:
        parse(src, *X, **kw, skipped=skipped)
        out.append(f"kept {len(skipped)}")
    except m.ParseError as e:
        out.append("kept -")
CASES"##;

const C_KEPT: &str = r##"    for (size_t i = 0; i < skipped.len; i++) {
        PSkippedText s = skipped.items[i];
        printf("skipped %d:%s \"", s.kind, P_loc_string(a, s.loc));
        for (size_t k = 0; k < s.text.len; k++) {
            unsigned char c = (unsigned char)s.text.ptr[k];
            if (c == '"' || c == '\\') printf("\\%c", c);
            else if (c == '\n') printf("\\n");
            else if (c == '\t') printf("\\t");
            else if (c == '\r') printf("\\r");
            else if (c < 0x20 || c == 0x7f) printf("\\u{%x}", c);
            else putchar(c);
        }
        printf("\"\n");
    }
    printf("around");
    for (size_t i = 0; i < toks.len; i++) {
        PLoc loc = toks.items[i].loc;
        printf(" %d,%d", (int)P_skipped_before(&skipped, loc).len, (int)P_skipped_after(&skipped, loc).len);
    }
    /* (What it had is gone) */
    bool clean = false;
CASES    if (clean) printf("\nkept %d\n", (int)skipped.len);
    else printf("\nkept -\n");
"##;

const CPP_KEPT: &str = r##"    for (const auto& s : skipped) std::cout << "skipped " << s.kind << ":" << s.loc << " " << m::to_sexp(s.text) << "\n";
    std::cout << "around";
    for (const auto& t : toks) std::cout << " " << skipped.before(t.loc).size() << "," << skipped.after(t.loc).size();
    bool clean = false;
    size_t kept = 0;
CASES    if (clean) std::cout << "\nkept " << kept << "\n";
    else std::cout << "\nkept -\n";
"##;

const ML_KEPT: &str = r##"  List.iter
    (fun s -> add (Printf.sprintf "skipped %d:%s %s" s.skipped_kind (string_of_loc s.skipped_loc) (ty_sexp ty_sexp_str s.skipped_text)))
    (skipped_items skipped);
  let around (t : token) = Printf.sprintf "%d,%d" (List.length (skipped_before skipped t.loc)) (List.length (skipped_after skipped t.loc)) in
  add ("around " ^ String.concat " " (List.map around tokens));
  (* (What it had is gone) *)
  (match
     match start with
CASES     | _ -> assert false
   with
  | () -> add (Printf.sprintf "kept %d" (List.length (skipped_items skipped)))
  | exception Parse_error _ -> add "kept -");
"##;

const JAVA_KEPT: &str = r##"        for (SkippedText s : skipped) {
            lines.add("skipped " + s.kind() + ":" + s.loc() + " " + sexp(CLASS.toSexp(s.text())));
        }
        StringBuilder around = new StringBuilder("around");
        for (Token t : tokens) {
            around.append(' ').append(skipped.before(t.loc()).size()).append(',').append(skipped.after(t.loc()).size());
        }
        lines.add(around.toString());
        // (What it had is gone)
        try {
            switch (start) {
CASES                default -> throw new IllegalStateException();
            }
            lines.add("kept " + skipped.items().size());
        } catch (ParseError e) {
            lines.add("kept -");
        }
"##;

/// `KEPT` in a driver: this if the spec has skips with names, with a line `case` for each start rule
fn kept_code(cx: &Cx, code: &str, case: &str) -> String {
    let cases = |(rule, _): &(&str, &str)| case.replace("RULE", rule).replace("BASE", &polypact::backend::camel_case(rule));
    if cx.kept {
        code.replace("CASES", &cx.spec.starts.iter().map(cases).collect::<String>())
    } else {
        String::new()
    }
}

/// What the TypeScript drivers need of Node, which has no type declarations without @types/node
const TS_NODE_DECLS: &str = r#"declare module "node:fs" {
  export function readFileSync(path: string, encoding: "utf8"): string;
}
declare const process: { readonly argv: readonly string[]; readonly stdout: { write(s: string): boolean } };
"#;

/// Type-check generated TypeScript (and a driver) with tsc: strict, no unchecked indexing, erasable
/// syntax only (so Node runs it with --experimental-strip-types), against the ES2022 library alone.
const TSC: [&str; 12] = [
    "tsc", "--strict", "--noUncheckedIndexedAccess", "--erasableSyntaxOnly", "--noEmit", "--allowImportingTsExtensions", "--target", "es2022",
    "--module", "nodenext", "--lib", "es2022",
];

fn tsc(dir: &Path, files: &[&str]) {
    let r = Command::new(TSC[0]).args(&TSC[1..]).args(files).current_dir(dir).run();
    assert!(r.status.success(), "tsc failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// Run a TypeScript file with Node (type annotations stripped)
fn node_ts(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("node").args(["--experimental-strip-types", "--no-warnings"]).args(args).current_dir(dir).run()
}

/// The TypeScript externs of the specs that have some, as in the other drivers' EXTERNS
fn ts_externs(name: &str) -> &'static str {
    match name {
        "feat" => {
            r#"const X: m.Externs = {
  hex(a0: string): bigint {
    if (a0.length > 17) throw new m.ActionError("too many digits");
    return BigInt(a0);
  },
  mk(a0: string, a1: bigint): m.V {
    return m.P(m.S(a0), m.I(a1));
  },
};"#
        }
        "lexemes" => {
            r#"const X: m.Externs = {
  classify(a0: string): string {
    if (a0 === "bad") throw new m.ActionError("a bad kind");
    return "kind " + a0;
  },
};"#
        }
        "contexts" => {
            r#"const X: m.Externs = {
  hex(a0: string): bigint {
    if (a0.length > 17) throw new m.ActionError("too many digits");
    return BigInt("0x" + a0.slice(2));
  },
};"#
        }
        "strs" | "effects_calls" => {
            r#"const X: m.Externs = {
  unquote(a0: string): string {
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
    static boolean surrogates;

    /** As in the Python driver */
    static String plain(String text, String escaped) {
        if (!surrogates) {
            return text;
        }
        return text.replaceAll("\\b(55296|57343)\\b", "65533").replaceAll("[\\x{d800}-\\x{dfff}]|" + escaped + "ud[89a-f][0-9a-f]{2}", "\ufffd");
    }

    static String plain(String text) {
        return plain(text, "\\\\");
    }

    static String sexp(String text) {
        return plain(text, "\\\\\\\\");
    }

    static void emit(String start, String src) {
KEPT_LISTFEATSETUP
        List<String> lines = new ArrayList<>();
        boolean accepted;
        Object value;
        List<SyntaxError> errs = List.of();
        List<Report> diags = new ArrayList<>();
        String strict;
        switch (start) {
CASES
            default -> throw new RuntimeException("unknown start " + start);
        }
        if (accepted) {
            lines.add("accepted");
            lines.add("value " + sexp(CLASS.toSexp(value)));
        } else {
            lines.add("rejected");
        }
STATES
        for (SyntaxError e : errs) {
            lines.add("error " + sexp(CLASS.toSexp(e)));
            // #if locale
            for (String l : CLASS.LOCALES) {
                lines.add("in " + l + " " + plain(e.messageIn(l)));
            }
            // #end
        }
        for (Report d : diags) {
            String ds = d.diagnostic().map(CLASS::toSexp).orElse("-");
            lines.add("report " + d.level() + " " + d.loc().start() + " " + sexp(ds) + " " + plain(d.message()));
            // #if locale
            for (String l : CLASS.LOCALES) {
                lines.add("in " + l + " " + plain(d.messageIn(l)));
            }
            // #end
        }
        lines.add(strict.startsWith("strict ok") ? sexp(strict) : plain(strict));
        StringBuilder toks = new StringBuilder("tokens");
        List<Token> tokens = CLASS.tokenize(src TXARG);
        for (Token t : tokens) {
            toks.append(' ').append(t.kind()).append(':').append(t.loc());
            if (!src.substring(t.loc().start().offset(), t.loc().end().offset()).equals(t.text())) {
                throw new AssertionError("not the text of the token: " + t.text());
            }
        }
        lines.add(toks.toString());
KEPT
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
        surrogates = args[0].endsWith("surrogates.jsonl");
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
            if (a0.length() > 17) {
                throw new ActionError("too many digits");
            }
            return Long.parseLong(a0.substring(2), 16);
        }

        public V mk(String a0, long a1) {
            return new V.P(new V.S(a0), new V.I(a1));
        }
    };
"#
        }
        "lexemes" => {
            r#"
    static final Externs X = a0 -> {
        if (a0.equals("bad")) {
            throw new ActionError("a bad kind");
        }
        return "kind " + a0;
    };
"#
        }
        "contexts" => {
            r#"
    static final Externs X = a0 -> {
        if (a0.length() > 17) {
            throw new ActionError("too many digits");
        }
        return Long.parseLong(a0.substring(2), 16);
    };
"#
        }
        "strs" | "effects_calls" => {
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
    static size_t count = 0;
    if (count++ % 2) arena = m::Arena();
    else arena.reset();
KEPT_LISTFEATSETUP
    if (false) {
    }
CASES
    else {
        std::abort();
    }
    std::vector<m::Token> toks = m::tokenize(arena, src TXARG);
    std::cout << "tokens";
    for (const m::Token& t : toks) {
        std::cout << " " << t.kind << ":" << t.loc;
        if (src.substr(t.loc.start.offset, t.loc.end.offset - t.loc.start.offset) != t.text) std::abort();
    }
    std::cout << "\n";
KEPT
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
        if (a0.size() > 17) return m::err("too many digits");
        return (int64_t)std::strtoll(std::string(a0.substr(2)).c_str(), nullptr, 16);
    }

    m::Result<m::V, std::string> mk(m::Arena& a, std::string_view a0, int64_t a1) const override {
        return m::V(a, m::V::P{m::V(a, m::V::S{a0}), m::V(a, m::V::I{a1})});
    }
};

static const Ext X;
"#
        }
        "lexemes" => {
            r#"
struct Ext : m::Externs {
    m::Result<std::string_view, std::string> classify(m::Arena& a, std::string_view a0) const override {
        if (a0 == "bad") return m::err("a bad kind");
        return a.str("kind " + std::string(a0));
    }
};

static const Ext X;
"#
        }
        "contexts" => {
            r#"
struct Ext : m::Externs {
    m::Result<int64_t, std::string> hex(m::Arena&, std::string_view a0) const override {
        if (a0.size() > 17) return m::err("too many digits");
        return (int64_t)std::strtoll(std::string(a0.substr(2)).c_str(), nullptr, 16);
    }
};

static const Ext X;
"#
        }
        "strs" | "effects_calls" => {
            r#"
struct Ext : m::Externs {
    m::Result<std::string_view, std::string> unquote(m::Arena& a, std::string_view a0) const override {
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

/// Compare a language's output with the interpreter's.
fn compare(name: &str, lang: &str, cases: &[(String, String)], want: &str, other: &str) {
    if want != other {
        panic!("{}", differ(name, "the interpreter", lang, cases, want, other));
    }
}

/// How two outputs differ
fn differ(name: &str, first: &str, lang: &str, cases: &[(String, String)], want: &str, other: &str) -> String {
    let (pl, gl): (Vec<&str>, Vec<&str>) = (want.lines().collect(), other.lines().collect());
    let i = pl.iter().zip(&gl).position(|(a, b)| a != b).unwrap_or(pl.len().min(gl.len()));
    let case = pl[..i].iter().rev().find(|l| l.starts_with("# ")).copied().unwrap_or("?");
    let idx: usize = case.trim_start_matches("# ").parse().unwrap_or(0);
    format!(
        "{}: {} and {} disagree on case {} {:?}\n  {}: {}\n  {}: {}",
        name,
        first,
        lang,
        case,
        cases.get(idx),
        first,
        pl.get(i).unwrap_or(&"<end>"),
        lang,
        gl.get(i).unwrap_or(&"<end>")
    )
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

/// Compare the output of OCaml with the default 63-bit `int` with the interpreter's, case by case. A case
/// must be identical, with three exceptions where the 64-bit targets compute with a value that
/// OCaml's `int` cannot hold, so OCaml reports an error instead:
/// 1. The case's input or expected output mentions an integer outside [-2^62, 2^62)
///    (`mentions_wide_int`), and OCaml's output for the case contains "integer overflow" or
///    "integer out of range" (from an operator or parse_int), or its tokens have more errors: one soon
///    after another error is not reported.
/// 2. The outputs are identical once "integer overflow in division" is read as "integer
///    overflow": the 64-bit targets' error for `min / -1`, where OCaml cannot compute the minimum.
/// 3. OCaml's output contains "integer overflow", and the spec is known to compute a wide value
///    that is not printed (`hidden`): `ar` of tests/cross/funs.polypact, in the input or added by a
///    repair, computes the 64-bit minimum (`-9223372036854775807 - 1`) whatever its operands are,
///    `shl` of the same spec shifts, whose result an error after it may keep from being printed,
///    and `order` of tests/cross/tail.polypact computes `1 << (x - 1)`.
///
/// Other intermediate results beyond 63 bits that are never printed are not covered.
fn compare_native(name: &str, cases: &[(String, String)], want: &str, other: &str) {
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
    let (p, o) = (split(want), split(other));
    assert_eq!(p.len(), o.len(), "{}: the interpreter and OCaml (int) print different numbers of cases", name);
    let mut wide = 0;
    for (i, (a, b)) in p.iter().zip(&o).enumerate() {
        if a == b {
            continue;
        }
        // The blocks start with `# <index>`
        let idx: usize = a.lines().next().and_then(|l| l.strip_prefix("# ")).and_then(|n| n.parse().ok()).unwrap_or(i);
        let input = cases.get(idx).map(|c| c.1.as_str()).unwrap_or("");
        let word = |w: &str| input.split(|c: char| !c.is_ascii_lowercase()).any(|x| x == w);
        let number = |n: &str| input.split(|c: char| !c.is_ascii_digit()).any(|x| x.trim_start_matches('0') == n);
        let hidden = match name {
            "funs" => word("ar") || word("shl") || repaired_by(a, "\\\"ar\\\""),
            "tail" => number("63") || number("64"),
            // In base 16
            "lexemes" => input.contains("7fffffffffffffff") || input.contains("-#8000000000000000#"),
            _ => false,
        };
        let lexical_errors = |out: &str| out.lines().rfind(|l| l.starts_with("tokens")).unwrap_or("").split(' ').filter(|t| t.starts_with("1:")).count();
        let excused = a.replace("integer overflow in division", "integer overflow") == *b
            || hidden && (b.contains("integer overflow") || b.contains("integer out of range"))
            || mentions_wide_int(input) && lexical_errors(b) > lexical_errors(a)
            || (mentions_wide_int(input) || mentions_wide_int(a)) && (b.contains("integer overflow") || b.contains("integer out of range"));
        assert!(excused, "{}: the interpreter and OCaml (int) disagree on case {:?}\n--- interpreter\n{}--- ocaml\n{}", name, cases.get(idx), a, b);
        wide += 1;
    }
    if wide > 0 {
        eprintln!("{}: OCaml (int) reports an integer overflow in {} case(s) beyond 63 bits", name, wide);
    }
}

/// Whether the output has a repair with the token (as the output spells it)
fn repaired_by(out: &str, token: &str) -> bool {
    out.split("(repaired by ").skip(1).any(|r| r.split(" :expected").next().unwrap().contains(token))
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
                Some((_, variant)) => polypact::backend::snake_case(variant),
                None => v.to_string(),
            };
            Some(format!("{}={}", k.trim(), v))
        })
        .collect()
}

/// Inputs too long for the `.inputs` files, which every language must agree on. tail: self tail calls
/// on 200000 numbers (the targets run them with the default stack). c: nested blocks, whose empty
/// rules make the parser's stack grow at a reduction. stacks: lists of 100000 elements of every kind,
/// built by prepending one element at a time. ints: numbers of 6000 digits. deep: values nested as deep as
/// the limit allows, and deeper, which the drivers print, copy and check with the default stack.
fn long_cases(name: &str) -> Vec<(String, String)> {
    if name == "nesting" {
        return vec![("expr".to_string(), format!("{}a", "(*".repeat(10_001)))];
    }
    if name == "contexts" {
        // As many contexts as there may be, and one more
        let deep = |n: usize| format!("{}{}", "/*".repeat(n), "*/".repeat(n));
        return [deep(10_000), deep(10_001), "`${".repeat(10_001), "{".repeat(10_001)].map(|t| ("exprs".to_string(), t)).to_vec();
    }
    if name == "c" {
        return vec![("translation_unit".to_string(), format!("void f(void) {{{}int a;{}}}", "{".repeat(200), "}".repeat(200)))];
    }
    if name == "ints" {
        // (Python's `int` takes 4300)
        let long = |sign: &str, first: &str, last: &str| format!("{}{}{}", sign, first.repeat(6000), last);
        let nums = [long("", "9", ""), long("-", "9", ""), long("", "0", "42"), long("-", "0", "9223372036854775808"), long("", "0", "9223372036854775808"), long("", "1", "x")];
        return nums.iter().flat_map(|n| [format!("{};", n), format!("'{};", n)]).map(|t| ("items".to_string(), t)).collect();
    }
    if name == "stacks" {
        let nums = |n: u64| (0..n).map(|i| format!(" {}", i * 7919 % 97)).collect::<String>();
        return ["many", "walk", "deep"].iter().zip([2000, 2000, 100_000]).map(|(c, n)| ("main".to_string(), format!("{}{}", c, nums(n)))).collect();
    }
    if name == "deep" {
        // At the limit, which is 1000 levels, and beyond it
        let sum = |n: usize| vec!["1"; n].join("+");
        let around = |a: &str, n: usize, x: &str, b: &str| format!("{}{}{}", a.repeat(n), x, b.repeat(n));
        let mut texts = vec![
            format!("{};", sum(1000)),
            format!("{}; 2+3;", sum(1001)),
            format!("{}; {}; [{}; 4];", sum(5000), sum(5000), sum(3000)),
            format!("{} + ; 5;", sum(3000)),
            format!("{}*{};", around("(", 2000, &sum(600), ")"), sum(600)),
            format!("{};", around("(", 100_000, "1", ")")),
            format!("{};", around("[", 1000, "1", "]")),
            format!("{};", around("[", 1001, "1", "]")),
            format!("{};", around("[", 1002, "1", "]")),
            format!("{};", around("[", 3000, "1 ? 2", "]")),
            format!("[{}];", vec!["1"; 20_000].join(";")),
            format!("{};", around("{", 499, &format!("{};", sum(2)), "}")),
            format!("{};", around("{", 1500, "1;", "}")),
            format!("~({}); -{};", sum(20_000), sum(20_000)),
            format!("{}1;", "-".repeat(999)),
            format!("{}1;", "-".repeat(1000)),
        ];
        texts.push(format!("{};", around("{", 400, &format!("{}; {} ?; 1;", sum(800), sum(601)), "}")));
        return texts.into_iter().map(|t| ("main".to_string(), t)).collect();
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

/// Random sentences of the grammar for one configuration (settings as for `polypact run -F`): of
/// each start rule, for each seed, as many as use every production, and some more. All of them
/// parse (tests/generate.rs checks that too), though actions may fail. A third is added once more
/// with a mistake or two, for errors and recovery deep in the input.
fn sentences(spec: &Spec, settings: &[String], src: &str) -> Vec<(String, String)> {
    use polypact::generate::{Generator, Options};
    let out = polypact::check(spec.path, src);
    let (c, (_, v)) = (out.checked.unwrap(), out.grammar.unwrap());
    let config = polypact::interp::config(&c, settings).unwrap();
    let mut all = Vec::new();
    for seed in common::seeds() {
        for (start, _) in spec.starts {
            let words = spec.vocab.iter().map(|w| w.to_string()).collect();
            let mut gen = Generator::new(&c, &v, config, start, Options { seed, words, depth: [10, 5, 3][seed as usize % 3], ..Default::default() }).unwrap();
            let mut some = gen.cover();
            some.extend((0..SENTENCES / spec.starts.len()).filter_map(|_| gen.sentence()));
            assert_eq!(gen.problems().collect::<Vec<_>>(), Vec::<&str>::new(), "{}", spec.path);
            let broken: Vec<String> = some.iter().step_by(3).enumerate().filter_map(|(i, s)| damage(&s.text, spec.vocab, seed * 1000 + i as u64)).collect();
            all.extend(some.into_iter().map(|s| s.text).chain(broken).map(|text| (start.to_string(), text)));
        }
    }
    all
}

/// The text with one or two of its words deleted, repeated, exchanged or replaced
fn damage(text: &str, vocab: &[&str], seed: u64) -> Option<String> {
    let mut rng = Lcg(seed);
    let mut below = |n: usize| rng.next(n);
    let mut words: Vec<&str> = text.split(' ').collect();
    for _ in 0..1 + below(2) {
        if words.len() < 2 {
            return None;
        }
        let (i, j) = (below(words.len()), below(words.len()));
        match below(4) {
            0 => drop(words.remove(i)),
            1 => words.insert(j, words[i]),
            2 => words.swap(i, j),
            _ => words[i] = vocab[below(vocab.len())],
        }
    }
    Some(words.join(" "))
}

/// Sentences per configuration and seed beyond those that cover the grammar
const SENTENCES: usize = 60;

/// Per seed, inputs with characters changed (`mutants`), and inputs that are not valid Unicode
const MUTANTS: usize = 200;
const INVALID: usize = 60;

/// Texts to insert into inputs: what lexers, conversions, strings and the tables of a language may get wrong
const UNUSUAL: &[&str] = &[
    "\0", "\u{1}", "\u{7f}", "\u{85}", "\r", "\r\n", "\n", "\t", "\u{b}", "\u{a0}", "\u{2028}", "\u{2029}", "\u{feff}", "\u{202e}", "\u{e9}", "e\u{301}",
    "\u{d7ff}", "\u{e000}", "\u{fffd}", "\u{ffff}", "\u{10000}", "\u{1d4b3}", "\u{10ffff}", "9223372036854775807", "9223372036854775808",
    "-9223372036854775808", "00000000000000000000001", "99999999999999999999999", "0x", "1e999", "\"", "'", "\\", "\\\"", "`", "/*", "*/", "//", "(*", "#", "${x}",
    "%s%n", "{}", "\u{661}", "__proto__", "constructor", "toString", "hasOwnProperty", "None", "null", "undefined", "NaN",
];

/// `n` of the cases with one to three pieces of their text inserted, deleted, repeated or replaced, not
/// at the borders of tokens as in `damage`
fn mutants(cases: &[(String, String)], n: usize, seed: u64, insert: &[&str]) -> Vec<(String, String)> {
    let mut rng = Lcg(seed);
    let cases: Vec<_> = cases.iter().filter(|c| c.1.len() < 200).collect();
    (0..n)
        .map(|_| {
            let (start, text) = cases[rng.next(cases.len())];
            let mut text: Vec<char> = text.chars().collect();
            for k in 0..1 + rng.next(3) {
                let i = rng.next(text.len() + 1);
                let j = (i + 1 + rng.next(6)).min(text.len());
                let unusual = |rng: &mut Lcg| insert[rng.next(insert.len())].chars().collect::<Vec<_>>();
                match rng.next(5) {
                    1 if k > 0 => drop(text.splice(i..j, [])),
                    2 if k > 0 => drop(text.splice(i..i, text[i..j].to_vec())),
                    3 => drop(text.splice(i..j, unusual(&mut rng))),
                    _ => drop(text.splice(i..i, unusual(&mut rng))),
                }
            }
            (start.clone(), text.into_iter().collect())
        })
        .collect()
}

/// `INVALID` of the cases with pieces that are no Unicode text, which the generators' `String`s cannot
/// hold: `pieces` has characters for private use instead
fn invalid(cases: &[(String, String)], pieces: &[&str]) -> Vec<(String, String)> {
    common::seeds().flat_map(|seed| mutants(cases, INVALID, seed, pieces)).collect()
}

/// For the languages whose strings are bytes: U+F780 to U+F7FF stand for the bytes 80 to FF
const BYTES: &[&str] = &["\u{f7ff}", "\u{f780}", "\u{f7c3}", "\u{f7e2}\u{f782}", "\u{f7f0}\u{f79f}\u{f798}", "\u{f7c0}\u{f780}", "\u{f7ed}\u{f7a0}\u{f780}", "\u{f7f4}\u{f790}\u{f780}\u{f780}"];

fn with_bytes(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in text.chars() {
        match c as u32 {
            c @ 0xF780..=0xF7FF => out.push(c as u8),
            _ => out.extend(c.encode_utf8(&mut [0; 4]).bytes()),
        }
    }
    out
}

/// For the others: U+E800 to U+EFFF stand for the surrogates, U+D800 to U+DFFF
const SURROGATES: &[&str] = &["\u{e800}", "\u{efff}"];

fn is_surrogate(c: char) -> bool {
    ('\u{e800}'..='\u{efff}').contains(&c)
}

/// JSON with escapes of the surrogates. (Those of one line are the same, so that they make no pairs.)
fn with_surrogates(line: &str) -> String {
    let Some(first) = line.chars().find(|c| is_surrogate(*c)) else { return line.to_string() };
    line.replace(is_surrogate, &format!("\\u{:04x}", first as u32 - 0x1000))
}

/// The states of the handlers that the cases with a `!` start with (`init` in conformance.manifest), as
/// an expression of the language
fn init_states(name: &str, lang: &str) -> &'static str {
    match (name, lang) {
        ("effects", "go") => {
            r#"(func() *m.States {
			s := m.NewStates()
			s.Counter = 100
			var none *m.Map[string, bool]
			s.Scopes = &m.Names{Scopes: []*m.Map[string, bool]{none, none.Set("x", true).Set("T", false)}, Asked: 7}
			return &s
		})()"#
        }
        // (`INT` makes an `int` or an `int64`)
        ("effects", "ocaml") => {
            r#"let x = Pmap.add "T" false (Pmap.add "x" true Pmap.empty) in
      { (initial_states ()) with counter = INT 100; scopes = { scopes = [ Pmap.empty; x ]; asked = INT 7 } }"#
        }
        ("effects_init", "ocaml") => r#"{ seen = Pmap.add "z" true Pmap.empty }"#,
        ("effects", "python") => {
            r#"m.initial_states()._replace(
        counter=100, scopes=m.Names(m.FrozenList([m.Map(), m.Map().set("x", True).set("T", False)]), 7)
    )"#
        }
        ("effects_init", "python") => r#"m.States(seen=m.Map().set("z", True))"#,
        ("effects", "cpp") => {
            r#"options.states = m::initial_states(arena);
        options.states->counter = 100;
        using Scope = m::Map<std::string_view, bool>;
        options.states->scopes = m::Names{m::List<Scope>::of(arena, {Scope(), Scope().set(arena, "x", true).set(arena, "T", false)}), 7};"#
        }
        ("effects_init", "cpp") => r#"options.states = m::States{m::Map<std::string_view, bool>().set(arena, "z", true)};"#,
        ("effects", "c") => {
            r#"static EffectsMap *maps[2];
        maps[1] = effects_map_str_bool_set(a, effects_map_str_bool_set(a, NULL, effects_str_of("x"), true), effects_str_of("T"), false);
        initial = effects_initial_states(a);
        initial.counter = 100;
        EffectsList_map_str_bool scopes = {2, maps};
        initial.scopes = effects_names_new(a, scopes, 7);"#
        }
        ("effects_init", "c") => {
            r#"initial.seen = effects_init_map_str_bool_set(a, NULL, effects_init_str_of("z"), true);
        const bool *z = effects_init_map_str_bool_get(initial.seen, effects_init_str_of("z"));
        if (!z || !*z || effects_init_map_str_bool_get(initial.seen, effects_init_str_of("y")) || effects_init_map_str_bool_get(NULL, effects_init_str_of("z"))) abort();"#
        }
        ("effects_init", "go") => r#"&m.States{Seen: (*m.Map[string, bool])(nil).Set("z", true)}"#,
        ("effects", "java") => {
            r#"new States().withCounter(100).withScopes(new Names(
            List.of(CLASS.Map.<String, Boolean>empty(), CLASS.Map.<String, Boolean>empty().set("x", true).set("T", false)), 7))"#
        }
        ("effects_init", "java") => r#"new States(CLASS.Map.<String, Boolean>empty().set("z", true))"#,
        ("effects", "ts") => {
            r#"{ counter: 100n, scopes: { tag: "Names", scopes: [new m.PersistentMap(), new m.PersistentMap<string, boolean>().set("x", true).set("T", false)], asked: 7n } }"#
        }
        ("effects_init", "ts") => r#"{ seen: new m.PersistentMap<string, boolean>().set("z", true) }"#,
        ("effects_init", "rust") => r#"m::States { seen: m::Map::new().set(arena, "z", true) }"#,
        ("effects", "rust") => {
            r#"m::States {
        counter: 100,
        scopes: m::Names::new(arena, m::NamesData {
            scopes: arena.alloc_slice(&[m::Map::new(), m::Map::new().set(arena, "x", true).set(arena, "T", false)]),
            asked: 7,
        }),
        ..m::States::new(arena)
    }"#
        }
        _ => "",
    }
}

/// The states of the handlers at the end of a parse are read with the checkpoint API, which makes no
/// repairs: without those of the cases that have errors, if the parse functions repair them
fn without_repaired_states(out: &str) -> String {
    let mut kept = String::new();
    for case in out.split_inclusive("\n# ").flat_map(|c| c.strip_suffix("# ").map_or(vec![c], |c| vec![c, "# "])) {
        let errors = case.lines().any(|l| l.starts_with("error "));
        case.split_inclusive('\n').filter(|l| !errors || !l.starts_with("state ")).for_each(|l| kept.push_str(l));
    }
    kept
}

/// What the check of each language needs
struct Cx<'a> {
    spec: &'a Spec,
    name: &'a str,
    src: &'a str,
    cases: &'a [(String, String)],
    /// The file of the cases, for the drivers
    inputs: &'a Path,
    /// What the drivers must print: the interpreter's output
    want: &'a str,
    /// The spec has features: the start rule of a case ends in `@` and a configuration
    multi: bool,
    /// The spec has `diagnostic` declarations: its parse functions take the levels too
    diags: bool,
    /// The spec has `locale` declarations
    locales: bool,
    /// Its parsers try other dialects
    dialects: bool,
    /// `tokenize` takes the features too
    vary: bool,
    /// The handlers of the spec, whose states the drivers print
    handlers: Vec<String>,
    /// The parse functions make repairs
    repair: bool,
    /// A skip has a name
    kept: bool,
    /// Inputs with bytes that are not UTF-8, for C, C++, Go and OCaml, and what the drivers printed
    bytes: &'a Path,
    bytes_out: &'a std::sync::Mutex<Vec<(String, String)>>,
    /// Inputs with surrogates, for Python, TypeScript and Java
    surrogates: &'a Path,
    surrogates_cases: &'a [(String, String)],
}

impl Cx<'_> {
    fn gen(&self, target: &str) -> Vec<polypact::backend::OutputFile> {
        polypact::compile_target(target, self.spec.path, self.src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
    }

    /// The parts of a driver for this spec, as in the runtimes
    fn select(&self, driver: String) -> String {
        polypact::backend::select(&driver, &[("locale", self.locales), ("dialects", self.dialects)].iter().filter(|x| x.1).map(|x| x.0).collect::<Vec<_>>())
    }

    /// The configurations, in one of the languages of `Spec::features`
    fn feats(&self, lang: usize) -> Vec<&str> {
        self.spec.features.iter().map(|f| f[lang]).collect()
    }

    /// Run a driver on the cases.
    fn output(&self, lang: &str, driver: &mut Command) -> String {
        let r = driver.arg(self.inputs).run();
        assert!(r.status.success(), "{}: the {} driver failed:\n{}", self.name, lang, java_stderr(&r.stderr));
        String::from_utf8(r.stdout).unwrap()
    }

    /// Run a driver on the cases and compare what it prints.
    fn check(&self, lang: &str, driver: &mut Command) {
        compare(self.name, lang, self.cases, self.want, &self.output(lang, driver));
    }

    /// Run a driver on the inputs that are not UTF-8. `run_spec` compares what those of all languages print.
    fn check_bytes(&self, lang: &str, driver: &mut Command) {
        let r = driver.arg(self.bytes).run();
        assert!(r.status.success(), "{}: the {} driver failed on bytes that are not UTF-8:\n{}", self.name, lang, String::from_utf8_lossy(&r.stderr));
        self.bytes_out.lock().unwrap().push((lang.to_string(), decode(&r.stdout)));
    }

    /// Run a driver on the inputs with surrogates, which lexers read as U+FFFD
    fn check_surrogates(&self, lang: &str, driver: &mut Command) {
        if self.surrogates_cases.is_empty() {
            return;
        }
        let r = driver.arg(self.surrogates).run();
        assert!(r.status.success(), "{}: the {} driver failed on surrogates:\n{}", self.name, lang, java_stderr(&r.stderr));
        let out = String::from_utf8(r.stdout).unwrap();
        let cases: Vec<_> = self.surrogates_cases.iter().map(|(s, t)| (s.clone(), t.replace(is_surrogate, "\u{fffd}"))).collect();
        let want = big_stack(&|| interpret(self.spec, self.src, &cases));
        let want = if self.repair && !self.handlers.is_empty() { without_repaired_states(&want) } else { want };
        compare(self.name, &format!("{} (surrogates)", lang), &cases, &want, &out);
    }
}

fn run_spec(spec: &Spec) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spec_path = root.join(spec.path);
    let name = spec_path.file_stem().unwrap().to_string_lossy().to_string();
    let dir: PathBuf = polypact::files::temp_dir(&format!("polypact-cross-{}-{}", std::process::id(), name)).unwrap();
    let src = std::fs::read_to_string(&spec_path).unwrap();

    // Inputs: hand-written cases, then random token sequences
    let mut cases: Vec<(String, String)> = Vec::new();
    let inputs = std::fs::read_to_string(root.join("tests/cross").join(format!("{}.inputs", name))).unwrap();
    for line in inputs.lines() {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let (start, text) = line.split_once('\t').unwrap_or((spec.starts[0].0, line));
        cases.push((start.to_string(), text.replace("\\n", "\n").replace("\\0", "\0")));
    }
    let mut rng = Lcg(0x7979_6163_6321);
    for _ in 0..400 {
        let start = spec.starts[rng.next(spec.starts.len())].0;
        let n = rng.next(16);
        let words: Vec<&str> = (0..n).map(|_| spec.vocab[rng.next(spec.vocab.len())]).collect();
        cases.push((start.to_string(), words.join(" ")));
    }
    // The cases that are not in the expected output come last: long ones, and generated sentences
    let n_expected = cases.len() * spec.features.len().max(1);
    cases.extend(long_cases(&name));
    let multi = !spec.features.is_empty();
    if multi {
        cases = cases.iter().flat_map(|(s, t)| (0..spec.features.len()).map(move |k| (format!("{}@{}", s, k), t.clone()))).collect();
        for (k, f) in spec.features.iter().enumerate() {
            cases.extend(sentences(spec, &rust_features(f[2]), &src).into_iter().map(|(s, t)| (format!("{}@{}", s, k), t)));
        }
    } else {
        cases.extend(sentences(spec, &[], &src));
    }
    let known = cases.clone();
    for seed in common::seeds() {
        cases.extend(mutants(&known, MUTANTS, seed, UNUSUAL));
    }
    let miri = std::env::var_os("POLYPACT_MIRI").is_some();
    if miri {
        cases = miri_cases(&known[..n_expected], &cases[known.len()..]);
    }
    let mut lines = String::new();
    for (s, t) in &cases {
        let _ = writeln!(lines, "[{}, {}]", json_str(s), json_str(t));
    }
    let inputs = dir.join("inputs.jsonl");
    std::fs::write(&inputs, lines).unwrap();

    // The interpreter (`polypact run`), with the Rust backend's runtime and evaluated actions, on a
    // thread with a stack as large as `polypact`'s, for functions that recurse deeply. It needs no
    // tools, so its output is what the languages are compared with
    let want = big_stack(&|| interpret(spec, &src, &cases));
    let n = want.lines().filter(|l| l.starts_with("# ")).count();
    assert_eq!(n, cases.len());
    let out = polypact::check(spec.path, &src);
    let dialects = matches!((&out.checked, &out.grammar), (Some(c), Some((g, v))) if polypact::grammar::dialects::dialects(c, g, v).is_some());
    let checked = out.checked.unwrap();
    let (diags, locales, vary, repair) = (!checked.diagnostics.is_empty(), !checked.locales.is_empty(), checked.tokens_vary, checked.repair);
    let kept = !checked.kept.is_empty();
    let handlers: Vec<String> = checked.handlers.iter().map(|h| h.name.clone()).collect();
    // Inputs that are not Unicode text
    let line = |(start, text): &(String, String)| format!("[{}, {}]\n", json_str(start), json_str(text));
    let bytes = dir.join("bytes.jsonl");
    let cases_b = invalid(&known, BYTES);
    std::fs::write(&bytes, with_bytes(&cases_b.iter().map(line).collect::<String>())).unwrap();
    let cases_s = invalid(&known, SURROGATES);
    let surrogates = dir.join("surrogates.jsonl");
    std::fs::write(&surrogates, cases_s.iter().map(|c| with_surrogates(&line(c))).collect::<String>()).unwrap();
    let expected_path = root.join("tests/cross").join(format!("{}.expected", name));
    let short = match want.find(&format!("\n# {}\n", n_expected)) {
        Some(i) => &want[..i + 1],
        None => &want[..],
    };
    if miri {
        // (Other cases)
    } else if std::env::var("BLESS").is_ok() {
        std::fs::write(&expected_path, short).unwrap();
    } else {
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_else(|_| panic!("{} is missing; run with BLESS=1", expected_path.display()));
        compare(&name, "the expected output", &cases, short, &expected);
    }

    let want = if repair && !handlers.is_empty() { without_repaired_states(&want) } else { want };

    // Each language on a thread of its own (`Run` limits how many programs run at a time)
    let bytes_out = std::sync::Mutex::new(Vec::new());
    let cx = Cx { spec, name: &name, src: &src, cases: &cases, inputs: &inputs, want: &want, multi, diags, locales, dialects, vary, kept, handlers, repair, bytes: &bytes, bytes_out: &bytes_out, surrogates: &surrogates, surrogates_cases: &cases_s };
    if miri {
        check_miri(&cx);
        eprintln!("{}: {} cases pass under Miri", name, n);
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    type Check = fn(&Cx);
    let checks: [(&str, Check); 9] = [
        ("cpp", check_cpp),
        ("rust", check_rust),
        ("c", check_c),
        ("python", check_python),
        ("java", check_java),
        ("ts", check_ts),
        ("ocaml", |cx| check_ocaml(cx, true)),
        ("ocaml", |cx| check_ocaml(cx, false)),
        ("go", check_go),
    ];
    let mut ran = 0;
    let failures: Vec<String> = std::thread::scope(|s| {
        let threads: Vec<_> = checks
            .iter()
            .map(|(tool, check)| {
                let cx = &cx;
                // (Without `py_externs` the spec is not for Python)
                let skip = *tool == "python" && cx.spec.py_externs.is_empty();
                s.spawn(move || (!skip && have(tool)).then(|| check(cx)).is_some())
            })
            .collect();
        threads
            .into_iter()
            .filter_map(|t| match t.join() {
                Ok(done) => {
                    ran += done as usize;
                    None
                }
                Err(e) => Some(e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()),
            })
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    let outs = bytes_out.into_inner().unwrap();
    for (lang, out) in outs.iter().skip(1) {
        let (first, want) = &outs[0];
        assert!(want == out, "{}", differ(&format!("{} on bytes that are not UTF-8", name), first, lang, &cases_b, want, out));
    }
    eprintln!("{}: {} cases agree in {} languages", name, n, ran);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The text of output with invalid UTF-8, each invalid byte as U+FFFD. C and C++ print the bytes of the
/// input, Go U+FFFD for each. (`from_utf8_lossy` makes one of the bytes of a character cut short.)
fn decode(out: &[u8]) -> String {
    out.utf8_chunks().flat_map(|c| c.valid().chars().chain(c.invalid().iter().map(|_| '\u{fffd}'))).collect()
}

/// Run f on a thread with a stack as large as `polypact`'s
fn big_stack(f: &(dyn Fn() -> String + Sync)) -> String {
    std::thread::scope(|s| std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(s, f).unwrap().join().unwrap())
}

/// The `init` line of a spec in tests/cross/conformance.manifest
fn conformance_init(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cross/conformance.manifest")).unwrap();
    let section = text.split_once(&format!("\n[{}]\n", name))?.1.split("\n[").next().unwrap().to_string();
    section.lines().find_map(|l| l.strip_prefix("init = ").map(String::from))
}

/// The interpreter's output for the cases.
fn interpret(spec: &Spec, src: &str, cases: &[(String, String)]) -> String {
    interpret_as(spec, src, cases, true)
}

/// `dialects`: whether an error says which other configuration accepts the text
fn interpret_as(spec: &Spec, src: &str, cases: &[(String, String)], dialects: bool) -> String {
    let out = polypact::check(spec.path, src);
    let (c, (g, v)) = (out.checked.unwrap(), out.grammar.unwrap());
    let mut it = polypact::interp::Interp::new(c, g, v);
    if !dialects {
        it.forget_dialects();
    }
    // The externs of the specs that have some, as in the drivers' EXTERNS
    polypact::conformance::set_conformance_externs(&it);
    let configs: Vec<usize> = spec.features.iter().map(|f| it.config(&rust_features(f[2])).unwrap()).collect();
    let config_of = |st: &str| match st.split_once('@') {
        Some((st, k)) => (st.to_string(), configs[k.parse::<usize>().unwrap()]),
        None => (st.to_string(), 0),
    };
    let name = Path::new(spec.path).file_stem().unwrap().to_string_lossy();
    let init: Vec<String> = match conformance_init(&name) {
        Some(line) => polypact::conformance::json_strings(&line).unwrap(),
        None => vec![],
    };
    let mut out = String::new();
    for (i, (start, text)) in cases.iter().enumerate() {
        let (start, config) = config_of(start);
        it.reset_states();
        let start = start.strip_suffix('!').map_or(start.as_str(), |s| {
            init.iter().for_each(|x| it.init(x).unwrap());
            s
        });
        polypact::interp::cross_case(&it, i, start, config, text, &mut out);
    }
    out
}

/// Python, plain and with the extension built by Cython
fn check_python(cx: &Cx) {
    let py = cx.gen("python").pop().unwrap();
    let dir = cx.inputs.parent().unwrap();
    std::fs::write(dir.join(&py.path), &py.contents).unwrap();
    let module = py.path.trim_end_matches(".py");
    let handlers: Vec<String> = cx.handlers.iter().map(|h| format!("{:?}", h)).collect();
    let states = match init_states(cx.name, "python") {
        "" => String::new(),
        init => format!("\ndef states() -> object:\n    return {}\n", init),
    };
    let effects = format!("{}\nHANDLERS: list[str] = [{}]\nREPAIR = {}\n", states, handlers.join(", "), if cx.repair { "True" } else { "False" });
    let driver = PY_DRIVER
        .replace("SKIPPED)", if cx.kept { ", skipped=(skipped := m.SkippedList()))" } else { ")" })
        .replace("KEPT\n", &kept_code(cx, PY_KEPT, ""))
        .replace("MODULE", module)
        .replace("EXTERNS", &format!("{}\n{}", cx.spec.py_externs, effects))
        .replace("FEATS", &format!("FEATURES: list[object] = [{}]\nTOKENS_VARY = {}", cx.feats(0).join(", "), if cx.vary { "True" } else { "False" }));
    std::fs::write(dir.join("driver.py"), cx.select(driver)).unwrap();
    cx.check("Python", Command::new("python3").arg("driver.py").current_dir(dir));
    cx.check_surrogates("Python", Command::new("python3").arg("driver.py").current_dir(dir));
    if common::install_extension(Path::new(cx.spec.path), module, dir) {
        cx.check("Python with Cython", Command::new("python3").arg("driver.py").current_dir(dir));
        cx.check_surrogates("Python with Cython", Command::new("python3").arg("driver.py").current_dir(dir));
    }
    check_python_plain(cx, dir, &std::fs::read_to_string(dir.join("driver.py")).unwrap());
}

/// `--opt style=plain`, for the specs that it supports
fn check_python_plain(cx: &Cx, dir: &Path, driver: &str) {
    let py = match polypact::compile_python_plain(cx.spec.path, cx.src) {
        Ok(py) => py,
        Err(e) => {
            assert!(e.iter().all(|e| e.contains("`--opt style=plain`")), "{}", e.join("\n"));
            return;
        }
    };
    std::fs::create_dir_all(dir.join("plain")).unwrap();
    std::fs::write(dir.join("plain").join(&py.path), &py.contents).unwrap();
    let (head, main) = driver.split_at(driver.find("\nfor i, line in").unwrap());
    std::fs::write(dir.join("plain.py"), format!("{}{}{}", head, PY_PLAIN.replace("MODULE", py.path.trim_end_matches(".py")), main)).unwrap();
    let run = |inputs: &Path| {
        let r = Command::new("python3").arg("plain.py").arg(inputs).env("POLYPACT_NO_SPEEDUPS", "1").current_dir(dir).run();
        assert!(r.status.success(), "{}: the driver of the plain Python module failed:\n{}", cx.name, String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).unwrap()
    };
    // Of the full output what such a parser gives
    let part = |out: &str| {
        let mut lines = String::new();
        for case in out.split_inclusive('\n').fold(Vec::<Vec<&str>>::new(), |mut cases, l| {
            if l.starts_with("# ") {
                cases.push(vec![]);
            }
            cases.last_mut().unwrap().push(l.trim_end_matches('\n'));
            cases
        }) {
            lines += &format!("{}\n", case[0]);
            let error = case.iter().position(|l| l.starts_with("error "));
            for l in case[1..].iter().enumerate().filter(|(i, l)| match l.split(' ').next().unwrap() {
                "strict" | "tokens" => true,
                "error" => error == Some(i + 1),
                "report" | "state" => error.is_none(),
                _ => false,
            }) {
                // It repairs nothing, and has one error
                let l = l.1.split_once(" (and ").map_or(*l.1, |x| x.0);
                let l = match l.split_once(" (repaired by ") {
                    Some((l, rest)) => format!("{}{}", l, rest.find(")\" :expected").map_or("", |i| &rest[i + 1..])),
                    None => l.to_string(),
                };
                lines += &format!("{}\n", l);
            }
        }
        lines
    };
    let want = |cases: &[(String, String)]| big_stack(&|| interpret_as(cx.spec, cx.src, cases, false));
    // Putting 100,000 elements in front of a list would take minutes: `[x, ..rest]` is a copy there (docs/reference/python.md)
    let long = |c: &(String, String)| cx.name == "stacks" && c.1.len() > 100_000;
    if cx.cases.iter().any(long) {
        let cases: Vec<_> = cx.cases.iter().filter(|c| !long(c)).cloned().collect();
        let inputs = dir.join("plain.jsonl");
        std::fs::write(&inputs, cases.iter().map(|(s, t)| format!("[{}, {}]\n", json_str(s), json_str(t))).collect::<String>()).unwrap();
        compare(cx.name, "plain Python", &cases, &part(&want(&cases)), &run(&inputs));
    } else {
        compare(cx.name, "plain Python", cx.cases, &part(&if cx.dialects { want(cx.cases) } else { cx.want.to_string() }), &run(cx.inputs));
    }
    if !cx.surrogates_cases.is_empty() {
        let cases: Vec<_> = cx.surrogates_cases.iter().map(|(s, t)| (s.clone(), t.replace(is_surrogate, "\u{fffd}"))).collect();
        compare(cx.name, "plain Python (surrogates)", &cases, &part(&want(&cases)), &run(cx.surrogates));
    }
    // (Names of that spec are any of the host's)
    if cx.name != "reserved" {
        for word in ["Any", "cast(", "getattr(", "__new__", "frozen", "Generic[", "\n    field: ", "\n    __A"] {
            assert!(!py.contents.contains(word), "{}: `{}` in the plain Python module", cx.name, word);
        }
    }
    if have("mypy") {
        let r = Command::new("mypy").args(["--strict", "--no-incremental"]).arg(Path::new("plain").join(&py.path)).current_dir(dir).run();
        assert!(r.status.success(), "{}: mypy --strict of the plain Python module:\n{}", cx.name, String::from_utf8_lossy(&r.stdout));
    }
}

fn check_go(cx: &Cx) {
    let go = cx.gen("go").pop().unwrap();
    let pkg = go.path.trim_end_matches(".go").to_string();
    let has_ext = !cx.spec.go_externs.is_empty();
    let xarg = if has_ext { ", X" } else { "" };
    let f = if cx.multi { "Features: F, " } else { "" };
    let f = &if cx.handlers.is_empty() { f.to_string() } else { format!("{}States: S, ", f) };
    let mut cases_go = String::new();
    for (rule, gname) in cx.spec.starts {
        let _ = writeln!(cases_go, "\tcase {:?}:", rule);
        let _ = writeln!(cases_go, "\t\tvalue, err = m.Parse{}(src{}, &m.ParseOptions{{{}Reports: &diags}})", gname, xarg, f);
        let _ = writeln!(cases_go, "\t\tsv, serr = m.Parse{}(src{}, &m.ParseOptions{{{}MaxErrors: 1}})", gname, xarg, f);
    }
    let lenient: String = cx.spec.starts.iter().map(|(rule, gname)| format!("\t\tcase {:?}:\n\t\t\tsv, serr = m.Parse{}(src{}, &m.ParseOptions{{{}Lenient: m.LevelWarning, Reports: &diags}})\n", rule, gname, xarg, f)).collect();
    let (fdecl, fsetup) = if cx.multi {
        (
            format!("var feats = []m.Features{{{}}}", cx.feats(1).join(", ")),
            "\tstart, kk, _ := strings.Cut(start, \"@\")\n\tvar k int\n\tfmt.Sscan(kk, &k)\n\tF := feats[k]".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let mut fxsetup = String::new();
    let mut states_go = String::new();
    if !cx.handlers.is_empty() {
        fxsetup = "\n\tvar S *m.States\n\tstart, on := strings.CutSuffix(start, \"!\")\n\t_ = on\n".into();
        if !init_states(cx.name, "go").is_empty() {
            fxsetup += &format!("\tif on {{\n\t\tS = {}\n\t}}", init_states(cx.name, "go"));
        }
        // The states at the end, from the checkpoint API
        let _ = writeln!(states_go, "\tif (failed == nil || failed.HasValue) && (len(errs) == 0 || {}) {{\n\t\tvar cp m.Checkpoint\n\t\tswitch start {{", !cx.repair);
        for (rule, gname) in cx.spec.starts {
            let args: Vec<&str> = [has_ext.then_some("X"), cx.multi.then_some("F"), Some("S")].into_iter().flatten().collect();
            let _ = writeln!(states_go, "\t\tcase {:?}:\n\t\t\tcp = m.Start{}({})", rule, gname, args.join(", "));
        }
        states_go += "\t\t}\n\t\ttoks := m.Tokenize(src TXARG)\n\t\tfor done := false; !done; {\n\t\t\tswitch c := cp.(type) {\n";
        states_go += "\t\t\tcase *m.InputNeeded:\n\t\t\t\tcp = c.Offer(toks[0])\n\t\t\t\ttoks = toks[1:]\n";
        states_go += "\t\t\tcase interface{ Resume() m.Checkpoint }:\n\t\t\t\tcp = c.Resume()\n\t\t\tcase *m.Accepted:\n";
        for h in &cx.handlers {
            let _ = writeln!(states_go, "\t\t\t\tout = append(out, \"state {} \"+m.ToSexp(c.States.{}))", h, polypact::backend::camel_case(h));
        }
        states_go += "\t\t\t\tdone = true\n\t\t\t}\n\t\t}\n\t}\n";
    }
    let go_case = format!("\tcase \"RULE\":\n\t\t_, kerr = m.ParseBASE(src{}, &m.ParseOptions{{{}Skipped: &kept}})\n", xarg, f);
    let driver = GO_DRIVER
        .replace("KEPT_LIST", if cx.kept { "\tvar skipped m.SkippedList\n" } else { "" })
        .replace("KEPT\n", &kept_code(cx, GO_KEPT, &go_case))
        .replace("FEATSETUP", &format!("{}{}", fsetup, fxsetup))
        .replace("STATES\n", &states_go)
        .replace("FEATS", &fdecl)
        .replace("PKG", &pkg)
        .replace("EXTERNS", cx.spec.go_externs)
        .replace("CASES\n", &cases_go)
        .replace("LENIENT\n", &lenient)
        .replace(" TXARG", &format!("{}{}{}", xarg, if cx.vary { ", F" } else { "" }, if cx.kept { ", &skipped" } else { "" }))
        .replace(" XARG", xarg);
    let driver = cx.select(driver);
    let source = format!("{}/{}", pkg, go.path);
    let dir = build(
        &format!("{}-go", cx.name),
        &[("go.mod", "module gotest\n\ngo 1.21\n"), (&source, &go.contents), ("main.go", &driver)],
        &[vec!["go", "vet", "./..."], vec!["go", "build", "-o", "driver", "."]],
    );
    cx.check("Go", &mut Command::new(dir.join("driver")));
    cx.check_bytes("Go", &mut Command::new(dir.join("driver")));
}

/// Some short ones of the cases in the expected output, and as many mutants. Miri takes seconds for a
/// hundred characters.
fn miri_cases(known: &[(String, String)], mutants: &[(String, String)]) -> Vec<(String, String)> {
    let short = |cases: &[(String, String)]| -> Vec<(String, String)> {
        let cases: Vec<_> = cases.iter().filter(|c| c.1.len() < 80).collect();
        cases.iter().step_by((cases.len() / 12).max(1)).map(|c| (*c).clone()).collect()
    };
    [short(known), short(mutants)].concat()
}

/// Run a program under Miri: `main` with the generated module, on the arguments (`run`), or its tests
fn miri(name: &str, module: &polypact::backend::OutputFile, main: &str, args: &[&str]) -> std::process::Output {
    let dir = polypact::files::temp_dir(&format!("polypact-miri-{}-{}", std::process::id(), name)).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"driver\"\nversion = \"0.0.0\"\nedition = \"2021\"\n[workspace]\n").unwrap();
    std::fs::write(dir.join("src").join(&module.path), &module.contents).unwrap();
    std::fs::write(dir.join("src/main.rs"), main).unwrap();
    let mut c = Command::new("cargo");
    c.args(["+nightly", "miri"]).args(args).current_dir(&dir);
    // (Of `cargo test`, for the stable toolchain. The drivers read files.)
    for v in ["CARGO", "RUSTC", "RUSTDOC", "RUSTUP_TOOLCHAIN", "CARGO_TARGET_DIR"] {
        c.env_remove(v);
    }
    let r = c.env("MIRIFLAGS", "-Zmiri-disable-isolation").run();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// The Rust driver under Miri
fn check_miri(cx: &Cx) {
    let (rs, driver) = rust_driver(cx);
    let r = miri(cx.name, &rs, &driver, &["run", "-q", "--", &cx.inputs.to_string_lossy()]);
    assert!(r.status.success(), "{}: Miri:\n{}", cx.name, String::from_utf8_lossy(&r.stderr));
    compare(cx.name, "Rust under Miri", cx.cases, cx.want, &String::from_utf8_lossy(&r.stdout));
}

/// The generated module and the driver
fn rust_driver(cx: &Cx) -> (polypact::backend::OutputFile, String) {
    let rs = cx.gen("rust").pop().unwrap();
    let module = rs.path.trim_end_matches(".rs").to_string();
    let has_ext = !cx.spec.rs_externs.is_empty();
    let xarg = if has_ext { ", &ext" } else { "" };
    let mut opts = vec![];
    opts.extend(cx.multi.then_some("features: f"));
    opts.extend((!cx.handlers.is_empty()).then_some("states: init(arena, on)"));
    opts.push("..Default::default()");
    let opts = if opts.len() == 1 { "m::ParseOptions::default()".to_string() } else { format!("m::ParseOptions {{ {} }}", opts.join(", ")) };
    let init = init_states(cx.name, "rust");
    let fxsetup = if cx.handlers.is_empty() { "" } else { "    let (start, on) = start.strip_suffix('!').map_or((start, false), |s| (s, true));\n" };
    let init_fn = match (cx.handlers.is_empty(), init) {
        (true, _) => String::new(),
        (_, "") => "fn init<'a>(_arena: &'a m::Arena, _on: bool) -> Option<m::States<'a>> {\n    None\n}\n".into(),
        (_, init) => format!("fn init<'a>(arena: &'a m::Arena, on: bool) -> Option<m::States<'a>> {{\n    on.then(|| {})\n}}\n", init),
    };
    // The states at the end, from the checkpoint API
    let mut states_rs = String::new();
    if !cx.handlers.is_empty() {
        let _ = writeln!(states_rs, "    if accepted && (errs.is_empty() || {}) {{\n        let mut toks = m::tokenize(arena, src TXARG).into_iter();\n        let mut cp = match start {{", !cx.repair);
        for (rule, _) in cx.spec.starts {
            let _ = writeln!(states_rs, "            {:?} => m::start_{}(arena{}{}, init(arena, on)),", rule, rule, xarg, if cx.multi { ", f" } else { "" });
        }
        let _ = writeln!(states_rs, "            _ => unreachable!(),\n        }};\n        loop {{\n            cp = match &cp {{");
        let _ = writeln!(states_rs, "                m::Checkpoint::InputNeeded(_) => cp.offer(toks.next().unwrap()),");
        let _ = writeln!(states_rs, "                m::Checkpoint::Accepted {{ states, .. }} => {{");
        for h in &cx.handlers {
            let _ = writeln!(states_rs, "                    out.push(format!(\"state {} {{}}\", m::to_sexp(&states.{})));", h, polypact::backend::snake_case(h));
        }
        let _ = writeln!(states_rs, "                    break;\n                }}\n                _ => cp.resume(),\n            }};\n        }}\n    }}");
    }
    let ds = if cx.diags { "d.diagnostic.as_ref().map_or(\"-\".to_string(), |x| m::to_sexp(x))" } else { "\"-\".to_string()" };
    let mut cases_rs = String::new();
    for (rule, _) in cx.spec.starts {
        // The result of a parse as strings; the same for the copy by `to_owned`, and for the parse
        // into an `Owned`
        let _ = write!(
            cases_rs,
            r#"        {rule:?} => {{
            let o = {opts};
            let r = o.parse_{rule}(arena, src{xarg});
            let strict = match (m::ParseOptions {{ max_errors: 1, ..o.clone() }}).parse_{rule}(arena, src{xarg}).into_result() {{ Ok(v) => format!("strict ok {{}}", m::to_sexp(&v)), Err(e) => format!("strict error {{}}{{}}", e, locales(|l| e.message_in(l))) }};
// #if dialects
            let strict = if r.errors.is_empty() {{ strict }} else {{
                let r = (m::ParseOptions {{ lenient: Some(m::Level::Warning), ..o.clone() }}).parse_{rule}(arena, src{xarg});
                let notes: String = r.diagnostics.iter().map(|d| format!("\nnote {{}} {{}} {{}}", d.level, d.loc.start, d.message)).collect();
                if notes.is_empty() {{ strict }} else {{ strict + &match r.into_result() {{ Ok(v) => format!("\nlenient ok {{}}", m::to_sexp(&v)), Err(e) => format!("\nlenient error {{}}", e) }} + &notes }}
            }};
// #end
            let res = (r.value.is_some(), r.value.as_ref().map(|v| m::to_sexp(v)), r.errors.iter().map(|e| m::to_sexp(e) + &locales(|l| e.message_in(l))).collect::<Vec<_>>(), r.diagnostics.iter().map(|d| format!("report {{}} {{}} {{}} {{}}{{}}", d.level, d.loc.start, {ds}, d.message, locales(|l| d.message_in(l)))).collect::<Vec<_>>());
            if let Some(v) = r.value {{
                let c = m::to_owned(v);
                assert_eq!(Some(m::to_sexp(&c)), res.1, "to_owned");
                assert!(m::to_sexp(&v).contains("NaN") || c.get() == v, "to_owned: not equal");
                let r = owned_like(&c, |arena| ({opts}).parse_{rule}(arena, src{xarg}));
                let own = (r.value.is_some(), r.value.as_ref().map(|v| m::to_sexp(v)), r.errors.iter().map(|e| m::to_sexp(e) + &locales(|l| e.message_in(l))).collect::<Vec<_>>(), r.diagnostics.iter().map(|d| format!("report {{}} {{}} {{}} {{}}{{}}", d.level, d.loc.start, {ds}, d.message, locales(|l| d.message_in(l)))).collect::<Vec<_>>());
                assert_eq!(own, res, "Owned");
            }}
            (res.0, res.1, res.2, res.3, strict)
        }}
"#
        );
    }
    let (fdecl, fsetup) = if cx.multi {
        (
            format!("fn feats() -> Vec<m::Features> {{\n    vec![{}]\n}}", cx.feats(2).join(", ")),
            "    let (start, k) = start.split_once('@').unwrap();\n    let f = feats()[k.parse::<usize>().unwrap()];".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let rs_case = format!("        \"RULE\" => {{\n            let r = {}.parse_RULE(arena, src{});\n            m::Parsed::<(), ()> {{ value: None, errors: r.errors, diagnostics: vec![], skipped: r.skipped }}\n        }}\n", opts, xarg);
    let driver = RS_DRIVER
        .replace("DIAG_A", if cx.diags { "m::Diagnostic<'a>" } else { "()" })
        .replace("DIAG_S", if cx.diags { "m::Diagnostic<'static>" } else { "()" })
        .replace("EXTSETUP", if has_ext { "\n    let ext = Ext;" } else { "" })
        .replace("FEATSETUP", &format!("{}\n{}", fsetup, fxsetup))
        .replace("STATES\n", &states_rs)
        .replace("FEATS", &fdecl)
        .replace("MODULE", &module)
        .replace("EXTERNS", &format!("{}\n{}", cx.spec.rs_externs, init_fn))
        .replace("CASES\n", &cases_rs)
        .replace("KEPT_LIST", if cx.kept { "    let mut skipped = m::SkippedList::default();\n" } else { "" })
        .replace("KEPT\n", &kept_code(cx, RS_KEPT, &rs_case))
        .replace(" TXARG", &format!("{}{}{}", xarg, if cx.vary { ", f" } else { "" }, if cx.kept { ", &mut skipped" } else { "" }))
        .replace(" XARG", xarg);
    // Without locales there is no message_in
    let driver = if cx.locales { driver } else { driver.replace("e, locales(|l| e.message_in(l))", "e, \"\"").replace("locales(|l| e.message_in(l))", "\"\"").replace("locales(|l| d.message_in(l))", "\"\"") };
    (rs, cx.select(driver))
}

fn check_rust(cx: &Cx) {
    let (rs, driver) = rust_driver(cx);
    // Debug assertions check the types of the values on the stack
    let rustc = vec!["rustc", "--edition", "2021", "-D", "warnings", "-O", "-C", "debug-assertions", "-C", "overflow-checks=off", "main.rs", "-o", "driver"];
    let dir = build(&format!("{}-rust", cx.name), &[(&rs.path, &rs.contents), ("main.rs", &driver)], &[rustc]);
    cx.check("Rust", &mut Command::new(dir.join("driver")));
}

fn check_c(cx: &Cx) {
    let files = cx.gen("c");
    let module = files[0].path.trim_end_matches(".h").to_string();
    let lower = format!("{}_", module);
    // The C backend's prefix: c_pp -> CPp
    let camel: String = module.split('_').map(|w| format!("{}{}", w[..1].to_ascii_uppercase(), &w[1..])).collect();
    let has_ext = !cx.spec.c_externs.is_empty();
    let xarg = if has_ext { ", &X" } else { "" };
    let setup = if cx.multi { " o.features = F;" } else { "" };
    let fx = !cx.handlers.is_empty();
    let setup = &if fx { format!("{} o.states = states;", setup) } else { setup.to_string() };
    let ds = if cx.diags { format!("d->diagnostic ? {}sexp_diagnostic(a, d->diagnostic) : \"-\"", lower) } else { "\"-\"".to_string() };
    let mut cases_c = String::new();
    for (rule, _) in cx.spec.starts {
        let value = common::c_value_type(&files[0].contents, &format!("bool {}parse_{}(", lower, rule));
        let _ = writeln!(cases_c, "    else if (strcmp(start, {:?}) == 0) {{", rule);
        let _ = writeln!(cases_c, "        {}ParseOptions o = {{0}};{}", camel, setup);
        let _ = writeln!(cases_c, "        {} v;\n        {} s;", value, value);
        let _ = writeln!(cases_c, "        {}ParseError r, e;", camel);
        let _ = writeln!(cases_c, "        bool ok = {}parse_{}(a, src, len{}, &o, &v, &r);", lower, rule, xarg);
        let _ = writeln!(cases_c, "        if (ok != (*{}parse_error_string(a, &r) == 0) || (ok && !r.has_value)) abort();", lower);
        let _ = writeln!(cases_c, "        if (r.has_value) printf(\"accepted\\nvalue %s\\n\", {}sexp_start_{}(a, v));", lower, rule);
        let _ = writeln!(cases_c, "        else printf(\"rejected\\n\");");
        if fx {
            // The states at the end, from the checkpoint API
            let args = format!("{}{}, states", xarg, if cx.multi { ", F" } else { "" });
            let _ = writeln!(cases_c, "        if (r.has_value && (r.errors.len == 0 || {})) states_at_end(a, {}start_{}(a{}), P_tokenize(a, src, len TXARG));", !cx.repair, lower, rule, args);
        }
        let _ = writeln!(cases_c, "        for (size_t i = 0; i < r.errors.len; i++) {{\n            printf(\"error %s\\n\", {}sexp_syntax_error(a, r.errors.items[i]));", lower);
        let _ = writeln!(cases_c, "/* #if locale */\n            for (const char *const *l = {}locales; *l; l++) printf(\"in %s %s\\n\", *l, {}message_in(a, r.errors.items[i], *l).ptr);\n/* #end */\n        }}", lower, lower);
        let _ = writeln!(cases_c, "        for (size_t i = 0; i < r.diagnostics.len; i++) {{");
        let _ = writeln!(cases_c, "            const {}Report *d = &r.diagnostics.items[i];", camel);
        let _ = writeln!(
            cases_c,
            "            printf(\"report %s %d:%d %s %s\\n\", {}level_name(d->level), (int)d->loc.start.line, (int)d->loc.start.col, {}, d->message.ptr);",
            lower, ds
        );
        let _ = writeln!(cases_c, "/* #if locale */\n            for (const char *const *l = {}locales; *l; l++) printf(\"in %s %s\\n\", *l, {}report_message_in(a, d, *l).ptr);\n/* #end */", lower, lower);
        let _ = writeln!(cases_c, "        }}");
        let _ = writeln!(cases_c, "        o.max_errors = 1;");
        let _ = writeln!(cases_c, "        if ({}parse_{}(a, src, len{}, &o, &s, &e)) printf(\"strict ok %s\\n\", {}sexp_start_{}(a, s));", lower, rule, xarg, lower, rule);
        let _ = writeln!(cases_c, "        else {{\n            printf(\"strict error %s\\n\", {}parse_error_string(a, &e));", lower);
        let _ = writeln!(cases_c, "/* #if locale */\n            for (const char *const *l = {}locales; *l; l++) printf(\"in %s %s\\n\", *l, {}parse_error_string_in(a, &e, *l));\n/* #end */\n        }}", lower, lower);
        let _ = writeln!(cases_c, "/* #if dialects */\n        if (r.errors.len) {{\n            o.max_errors = 0;\n            o.lenient = {}_LEVEL_WARNING;", module.to_ascii_uppercase());
        let _ = writeln!(cases_c, "            bool ok2 = {}parse_{}(a, src, len{}, &o, &s, &e);\n            if (!e.diagnostics.len) {{}}\n            else if (ok2) printf(\"lenient ok %s\\n\", {}sexp_start_{}(a, s));", lower, rule, xarg, lower, rule);
        let _ = writeln!(cases_c, "            else printf(\"lenient error %s\\n\", {}parse_error_string(a, &e));", lower);
        let _ = writeln!(cases_c, "            for (size_t i = 0; i < e.diagnostics.len; i++) {{\n                const {}Report *d = &e.diagnostics.items[i];", camel);
        let _ = writeln!(cases_c, "                printf(\"note %s %d:%d %s\\n\", {}level_name(d->level), (int)d->loc.start.line, (int)d->loc.start.col, d->message.ptr);\n            }}\n        }}\n/* #end */", lower);
        let _ = writeln!(cases_c, "    }}");
    }
    let (fdecl, fsetup) = if cx.multi {
        (
            format!("static const PFeatures feats[] = {{{}}};", cx.feats(3).join(", ")),
            "    char name[64];\n    const char *at = strchr(start, '@');\n    memcpy(name, start, (size_t)(at - start));\n    name[at - start] = 0;\n    PFeatures F = feats[atoi(at + 1)];\n    start = name;".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let (mut fdecl, mut fxsetup) = (fdecl, String::new());
    if fx {
        let upper = lower.to_ascii_uppercase();
        let _ = writeln!(fdecl, "\nstatic void states_at_end(PArena *a, {}Checkpoint cp, PTokens toks) {{\n    size_t i = 0;", camel);
        let _ = writeln!(fdecl, "    while (cp.kind != {}ACCEPTED) cp = cp.kind == {}INPUT_NEEDED ? P_offer(cp, toks.items[i++]) : P_resume(cp);", upper, upper);
        let _ = writeln!(fdecl, "    const {}States *s = P_env_states(cp.env);", camel);
        for h in &cx.handlers {
            let f = polypact::backend::snake_case(h);
            let _ = writeln!(fdecl, "    printf(\"state {} %s\\n\", P_sexp_state_{}(a, s->{}));", h, f, f);
        }
        fdecl += "}\n";
        let _ = write!(fxsetup, "\n    char plain[64];\n    size_t end = strlen(start) - 1;\n    {}States initial;\n    const {}States *states = NULL;", camel, camel);
        fxsetup += "\n    memset(&initial, 0, sizeof initial);\n    if (start[end] == '!') {\n        memcpy(plain, start, end);\n        plain[end] = 0;\n        start = plain;\n";
        let _ = write!(fxsetup, "        {}\n        states = &initial;\n    }}", init_states(cx.name, "c"));
    }
    let c_case = format!(
        "    if (strcmp(start, \"RULE\") == 0) {{\n        {}ParseOptions o = {{0}};{}\n        o.skipped = &skipped;\n        clean = {}parse_RULE(a, src, len{}, &o, NULL, NULL);\n    }}\n",
        camel, setup, lower, xarg
    );
    let driver = C_DRIVER
        .replace("KEPT_LIST", if cx.kept { "    PSkippedList skipped;\n" } else { "" })
        .replace("KEPT\n", &kept_code(cx, C_KEPT, &c_case))
        .replace("FEATSETUP", &fsetup)
        .replace("    if (0) {\n", &format!("{}\n    if (0) {{\n", fxsetup.trim_start()))
        .replace("FEATS", &fdecl)
        .replace("PFeatures", &format!("{}Features", camel))
        .replace("MODULE", &module)
        .replace("EXTERNS", cx.spec.c_externs)
        .replace("CASES\n", &cases_c)
        .replace(" TXARG", &format!("{}{}{}", xarg, if cx.vary { ", F" } else { "" }, if cx.kept { ", &skipped" } else { "" }))
        .replace(" XARG", xarg)
        .replace("PSkipped", &format!("{}Skipped", camel))
        .replace("PLoc", &format!("{}Loc", camel))
        .replace("PArena", &format!("{}Arena", camel))
        .replace("PTokens", &format!("{}Tokens", camel))
        .replace("P_", &lower);
    let driver = cx.select(driver);
    // With the sanitizers if they are available. The one that reads long inputs is built as users
    // build it: the test is about the stack
    let mut gcc = vec!["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "main.c", &files[1].path, "-o", "driver"];
    if long_cases(cx.name).is_empty() && have("c-sanitizers") {
        gcc.push("-O1");
        gcc.extend(SANITIZE);
    } else {
        gcc.push("-O2");
    }
    let dir = build(&format!("{}-c", cx.name), &[(&files[0].path, &files[0].contents), (&files[1].path, &files[1].contents), ("main.c", &driver)], &[gcc]);
    let out = cx.output("C", &mut Command::new(dir.join("driver")));
    compare(cx.name, "C", cx.cases, cx.want, &out);
    cx.check_bytes("C", &mut Command::new(dir.join("driver")));
}

/// OCaml with `int64` (bit-identical), or with the default 63-bit `int` (see `compare_native`)
fn check_ocaml(cx: &Cx, int64: bool) {
    let opts = polypact::backend::ocaml::OcamlOptions { int64, ..Default::default() };
    let ml = polypact::compile_ocaml_with(cx.spec.path, cx.src, opts).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let module = ml.path.trim_end_matches(".ml").to_string();
    let has_ext = !cx.spec.ml_externs.is_empty();
    let xarg = if has_ext { " ~externs:x" } else { "" };
    let mut fxarg = format!("{}{}", xarg, if cx.multi { " ~features:f" } else { "" });
    if !cx.handlers.is_empty() {
        fxarg += " ?states:(init on)";
    }
    let ds = if cx.diags { "(match d.diagnostic with None -> \"-\" | Some x -> sexp_diagnostic x)" } else { "\"-\"" };
    let mut cases_ml = String::new();
    for (rule, _) in cx.spec.starts {
        let _ = writeln!(cases_ml, "  | {:?} ->", rule);
        // (The value beside the errors has another type for each start rule)
        let tag = format!("`{}{}", rule[..1].to_ascii_uppercase(), &rule[1..]);
        let other = if cx.spec.starts.len() > 1 { "| Some _ -> failwith \"the value of another start rule\"" } else { "" };
        let _ = writeln!(cases_ml, "      let reports = ref [] in");
        let _ = writeln!(cases_ml, "      let value, errors = match parse_{}{} ~reports src with v -> (Some v, [])", rule, fxarg);
        let _ = writeln!(
            cases_ml,
            "        | exception Parse_error e -> assert (List.compare_lengths e.diagnostics !reports = 0 && List.for_all2 (==) e.diagnostics !reports); ((match e.value with Some ({} v) -> Some v | None -> None {}), e.errors) in",
            tag, other
        );
        let _ = writeln!(cases_ml, "      (match value with Some v -> add \"accepted\"; add (\"value \" ^ to_sexp_{} v) | None -> add \"rejected\");", rule);
        if !cx.handlers.is_empty() {
            // The states at the end, from the checkpoint API
            let _ = writeln!(cases_ml, "      if Option.is_some value && (errors = [] || {}) then begin", !cx.repair);
            let _ = writeln!(cases_ml, "        let toks = ref (tokenize TXARG src) in");
            let _ = writeln!(cases_ml, "        let rec go = function");
            let _ = writeln!(cases_ml, "          | InputNeeded _ as cp -> let tok = List.hd !toks in toks := List.tl !toks; go (offer cp tok)");
            let _ = writeln!(cases_ml, "          | Accepted (_, _, states) ->");
            for h in &cx.handlers {
                let f = polypact::backend::snake_case(h);
                let _ = writeln!(cases_ml, "              add (\"state {} \" ^ to_sexp_state_{} states.{});", h, f, f);
            }
            let _ = writeln!(cases_ml, "          | Rejected _ -> failwith \"rejected\"");
            let _ = writeln!(cases_ml, "          | cp -> go (resume cp) in");
            let _ = writeln!(cases_ml, "        go (start_{}{} ())\n      end;", rule, fxarg);
        }
        let _ = writeln!(cases_ml, "      List.iter (fun e -> add (\"error \" ^ sexp_syntax_error e){}) errors;", if cx.locales { "; List.iter (fun l -> add (\"in \" ^ l ^ \" \" ^ message_in l e)) locales" } else { "" });
        let _ = writeln!(
            cases_ml,
            "      List.iter (fun (d : _ report) -> add (Printf.sprintf \"report %s %s %s %s\" (Level.name d.level) (string_of_pos d.loc.start) {} d.message){}) !reports;",
            ds,
            if cx.locales { "; List.iter (fun l -> add (\"in \" ^ l ^ \" \" ^ report_message_in l d)) locales" } else { "" }
        );
        let _ = writeln!(
            cases_ml,
            "      (match parse_{}{} ~max_errors:1 src with v -> add (\"strict ok \" ^ to_sexp_{} v) | exception Parse_error e -> add (\"strict error \" ^ string_of_parse_error e){})",
            rule,
            fxarg,
            rule,
            if cx.locales { "; List.iter (fun l -> add (\"in \" ^ l ^ \" \" ^ parse_error_message_in l e)) locales" } else { "" }
        );
        if cx.dialects {
            let _ = writeln!(
                cases_ml,
                "      ;if errors <> [] then begin\n        let reports = ref [] in\n        let line = match parse_{}{} ~lenient:Level.Warning ~reports src with v -> \"lenient ok \" ^ to_sexp_{} v | exception Parse_error e -> \"lenient error \" ^ string_of_parse_error e in\n        if !reports <> [] then add line;\n        List.iter (fun (d : _ report) -> add (Printf.sprintf \"note %s %s %s\" (Level.name d.level) (string_of_pos d.loc.start) d.message)) !reports\n      end",
                rule, fxarg, rule
            );
        }
    }
    let module_cap = format!("{}{}", module[..1].to_ascii_uppercase(), &module[1..]);
    let (fdecl, fsetup) = if cx.multi {
        (
            format!("let feats : features array = [|\n  {};\n|]", cx.spec.ml_features.join(";\n  ")),
            "  let start, f = match String.index_opt start '@' with\n    | Some k -> (String.sub start 0 k, feats.(int_of_string (String.sub start (k + 1) (String.length start - k - 1))))\n    | None -> (start, default_features) in".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let (mut fdecl, mut fsetup) = (fdecl, fsetup);
    if !cx.handlers.is_empty() {
        let init = init_states(cx.name, "ocaml").replace("INT ", if int64 { "Int64.of_int " } else { "" });
        fdecl += &match init.is_empty() {
            true => "\nlet init (_ : bool) : states option = None\n".to_string(),
            false => format!("\nlet init (on : bool) : states option =\n  if not on then None\n  else\n    Some (\n      {})\n", init),
        };
        fsetup += "\n  let on = String.ends_with ~suffix:\"!\" start in\n  let start = if on then String.sub start 0 (String.length start - 1) else start in";
    }
    let ml_case = format!("     | \"RULE\" -> ignore (parse_RULE{} ~skipped src)\n", fxarg);
    let driver = ML_DRIVER
        .replace("KEPT_LIST", if cx.kept { "  let skipped = skipped_list () in\n" } else { "" })
        .replace("KEPT\n", &kept_code(cx, ML_KEPT, &ml_case))
        .replace("FEATSETUP", &fsetup)
        .replace("FEATS", &fdecl)
        .replace("MODULE", &module_cap)
        .replace("EXTERNS", &cx.spec.ml_externs.replace("INT_OF_STRING", if int64 { "Int64.of_string" } else { "int_of_string" }))
        .replace("CASES\n", &cases_ml)
        .replace(" TXARG", &format!("{}{}", xarg, match (cx.vary, cx.kept) {
            (true, true) => " ~features:f ~skipped",
            (true, false) => " ~features:f",
            (false, true) => " ~skipped",
            (false, false) => "",
        }));
    let ocamlopt = vec!["ocamlopt", "-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "-O3", &ml.path, "main.ml", "-o", "driver"];
    let dir = build(&format!("{}-ocaml{}", cx.name, if int64 { "-int64" } else { "" }), &[(&ml.path, &ml.contents), ("main.ml", &driver)], &[ocamlopt]);
    let mut cmd = Command::new(dir.join("driver"));
    if int64 {
        cx.check("OCaml (int64)", &mut cmd);
        cx.check_bytes("OCaml (int64)", &mut Command::new(dir.join("driver")));
    } else {
        compare_native(cx.name, cx.cases, cx.want, &cx.output("OCaml", &mut cmd));
    }
}

fn check_ts(cx: &Cx) {
    let ts = cx.gen("ts").pop().unwrap();
    let module = ts.path.trim_end_matches(".ts").to_string();
    let externs = ts_externs(cx.name);
    let xarg = if externs.is_empty() { "" } else { ", X" };
    let features = if cx.multi { "features: F, " } else { "" };
    let features = &if cx.handlers.is_empty() { features.to_string() } else { format!("{}states: S, ", features) };
    let mut cases_ts = String::new();
    for (rule, _) in cx.spec.starts {
        let gname: String = rule.split('_').map(|w| format!("{}{}", w[..1].to_ascii_uppercase(), &w[1..])).collect();
        let _ = writeln!(cases_ts, "    case {:?}: {{", rule);
        let _ = writeln!(cases_ts, "      const res = outcome((reports) => m.parse{}(src{}, {{ {}reports }}));", gname, xarg, features);
        let _ = writeln!(cases_ts, "      accepted = res.value !== undefined;");
        let _ = writeln!(cases_ts, "      value = res.value !== undefined ? m.toSexp{0}(res.value) : \"\";", gname);
        let _ = writeln!(cases_ts, "      errors = res.errors;");
        let _ = writeln!(cases_ts, "      diags = res.diagnostics;");
        let _ = writeln!(cases_ts, "      try {{");
        let _ = writeln!(cases_ts, "        strict = \"strict ok \" + m.toSexp{}(m.parse{}(src{}, {{ {}maxErrors: 1 }}));", gname, gname, xarg, features);
        let _ = writeln!(cases_ts, "      }} catch (e) {{");
        let _ = writeln!(cases_ts, "        if (!(e instanceof m.ParseError)) throw e;");
        let _ = writeln!(cases_ts, "        strict = e;");
        let _ = writeln!(cases_ts, "      }}");
        let _ = writeln!(cases_ts, "// #if dialects\n      if (errors.length > 0) {{\n        notes = [];");
        let _ = writeln!(cases_ts, "        try {{\n          lenient = \"lenient ok \" + m.toSexp{}(m.parse{}(src{}, {{ {}lenient: \"warning\", reports: notes }}));", gname, gname, xarg, features);
        let _ = writeln!(cases_ts, "        }} catch (e) {{\n          if (!(e instanceof m.ParseError)) throw e;\n          lenient = \"lenient error \" + e.message;\n        }}\n      }}\n// #end");
        let _ = writeln!(cases_ts, "      break;");
        let _ = writeln!(cases_ts, "    }}");
    }
    let (fdecl, fsetup) = if cx.multi {
        let fs: Vec<String> = cx.spec.features.iter().map(|f| ts_features(f[2])).collect();
        (
            format!("const FEATS: readonly m.Features[] = [{}];", fs.join(", ")),
            "  const at = start.indexOf(\"@\");\n  const F = FEATS[Number(start.slice(at + 1))]!;\n  start = start.slice(0, at);".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let (mut fxsetup, mut states_ts) = (String::new(), String::new());
    if !cx.handlers.is_empty() {
        let init = match init_states(cx.name, "ts") {
            "" => "{}",
            init => init,
        };
        fxsetup = format!("\n  const S: Partial<m.States> = start.endsWith(\"!\") ? {} : {{}};\n  if (start.endsWith(\"!\")) start = start.slice(0, -1);", init);
        // The states at the end, from the checkpoint API
        let _ = writeln!(states_ts, "  if (accepted && (errors.length === 0 || {})) {{\n    const toks = m.tokenize(src TXARG).values();\n    const starts: {{ [k: string]: () => m.Checkpoint<unknown> }} = {{", !cx.repair);
        for (rule, _) in cx.spec.starts {
            let args = [if externs.is_empty() { "" } else { "X, " }.to_string(), format!("{{ {}}}", features)].concat();
            let _ = writeln!(states_ts, "      {:?}: () => m.start{}({}),", rule, polypact::backend::camel_case(rule), args);
        }
        states_ts += "    };\n    let cp = starts[start]!();\n    while (cp.kind !== \"Accepted\") {\n      if (cp.kind === \"Rejected\") throw cp.error;\n";
        states_ts += "      cp = cp.kind === \"InputNeeded\" ? cp.offer(toks.next().value!) : cp.resume();\n    }\n    const end = m.statesToSexp(cp.states);\n";
        for h in &cx.handlers {
            let c = polypact::backend::camel_case(h);
            let _ = writeln!(states_ts, "    out.push(\"state {} \" + sexp(end.{}{}));", h, c[..1].to_ascii_lowercase(), &c[1..]);
        }
        states_ts += "  }\n";
    }
    let ts_case = format!("      case \"RULE\": m.parseBASE(src{}, {{ {}skipped }}); break;\n", xarg, features);
    let driver = TS_DRIVER
        .replace("KEPT_LIST", if cx.kept { "  const skipped = new m.SkippedList();\n" } else { "" })
        .replace("KEPT\n", &kept_code(cx, TS_KEPT, &ts_case))
        .replace("FEATSETUP", &format!("{}{}", fsetup, fxsetup))
        .replace("STATES\n", &states_ts)
        .replace("FEATS\n", &format!("{}\n", fdecl))
        .replace("MODULE", &module)
        .replace("EXTERNS", externs)
        .replace("CASES\n", &cases_ts)
        .replace(" TXARG", &format!("{}{}", xarg, match (cx.vary, cx.kept) {
            (true, true) => ", { features: F, skipped }",
            (true, false) => ", { features: F }",
            (false, true) => ", { skipped }",
            (false, false) => "",
        }));
    let driver = cx.select(driver);
    let files = [(ts.path.as_str(), ts.contents.as_str()), ("package.json", "{\"type\": \"module\"}\n"), ("node.d.ts", TS_NODE_DECLS), ("driver.ts", &driver)];
    let dir = build(&format!("{}-ts", cx.name), &files, &[[&TSC[..], &["driver.ts", "node.d.ts"]].concat()]);
    let node = || {
        let mut c = Command::new("node");
        c.args(["--experimental-strip-types", "--no-warnings"]).arg(dir.join("driver.ts"));
        c
    };
    cx.check("TypeScript", &mut node());
    cx.check_surrogates("TypeScript", &mut node());
}

fn check_java(cx: &Cx) {
    let jf = cx.gen("java").pop().unwrap();
    let (pkg, file) = jf.path.split_once('/').unwrap();
    let class = file.trim_end_matches(".java");
    let java_x = java_externs(cx.name);
    let has_ext = !java_x.is_empty();
    let xarg = if has_ext { ", X" } else { "" };
    let opts = format!("new ParseOptions(){}{}", if cx.multi { ".features(F)" } else { "" }, if cx.handlers.is_empty() { "" } else { ".states(S)" });
    let mut cases_java = String::new();
    for (rule, _) in cx.spec.starts {
        let base = polypact::backend::camel_case(rule);
        let _ = writeln!(cases_java, "            case {:?} -> {{", rule);
        let _ = writeln!(cases_java, "                try {{");
        let _ = writeln!(cases_java, "                    value = CLASS.parse{}(src{}, {}.reports(diags));", base, xarg, opts);
        let _ = writeln!(cases_java, "                    accepted = true;");
        let _ = writeln!(cases_java, "                }} catch (ParseError e) {{");
        let _ = writeln!(cases_java, "                    accepted = e.hasValue();");
        let _ = writeln!(cases_java, "                    value = e.value();");
        let _ = writeln!(cases_java, "                    errs = e.errors();");
        let _ = writeln!(cases_java, "                    if (!diags.equals(e.diagnostics())) {{");
        let _ = writeln!(cases_java, "                        throw new AssertionError(\"not the same reports\");");
        let _ = writeln!(cases_java, "                    }}");
        let _ = writeln!(cases_java, "                }}");
        let _ = writeln!(cases_java, "                String s;");
        let _ = writeln!(cases_java, "                try {{");
        let _ = writeln!(cases_java, "                    s = \"strict ok \" + CLASS.toSexp(CLASS.parse{}(src{}, {}.maxErrors(1)));", base, xarg, opts);
        let _ = writeln!(cases_java, "                }} catch (ParseError e) {{");
        let _ = writeln!(cases_java, "                    s = \"strict error \" + e.getMessage();");
        let _ = writeln!(cases_java, "// #if locale\n                    for (String l : CLASS.LOCALES) {{\n                        s += \"\\nin \" + l + \" \" + e.messageIn(l);\n                    }}\n// #end");
        let _ = writeln!(cases_java, "                }}");
        let _ = writeln!(cases_java, "// #if dialects\n                if (!errs.isEmpty()) {{\n                    List<Report> notes = new ArrayList<>();\n                    String lenient;\n                    try {{");
        let _ = writeln!(cases_java, "                        lenient = \"\\nlenient ok \" + CLASS.toSexp(CLASS.parse{}(src{}, {}.lenient(Level.WARNING).reports(notes)));", base, xarg, opts);
        let _ = writeln!(cases_java, "                    }} catch (ParseError e) {{\n                        lenient = \"\\nlenient error \" + e.getMessage();\n                    }}\n                    s += notes.isEmpty() ? \"\" : lenient;");
        let _ = writeln!(cases_java, "                    for (Report d : notes) {{\n                        s += \"\\nnote \" + d.level() + \" \" + d.loc().start() + \" \" + d.message();\n                    }}\n                }}\n// #end");
        let _ = writeln!(cases_java, "                strict = s;");
        let _ = writeln!(cases_java, "            }}");
    }
    let (fdecl, fsetup) = if cx.multi {
        (
            format!("    static final Features[] FEATURES = {{{}}};", cx.spec.features.iter().map(|f| java_features(f[2])).collect::<Vec<_>>().join(", ")),
            "        int at = start.indexOf('@');\n        Features F = FEATURES[Integer.parseInt(start.substring(at + 1))];\n        start = start.substring(0, at);".to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    let (mut fxsetup, mut states_java) = (String::new(), String::new());
    if !cx.handlers.is_empty() {
        fxsetup = "\n        States S = null;\n        if (start.endsWith(\"!\")) {\n            start = start.substring(0, start.length() - 1);\n".into();
        if !init_states(cx.name, "java").is_empty() {
            fxsetup += &format!("            S = {};\n", init_states(cx.name, "java"));
        }
        fxsetup += "        }";
        // The states at the end, from the checkpoint API
        let _ = writeln!(states_java, "        if (accepted && (errs.isEmpty() || {})) {{", !cx.repair);
        let _ = writeln!(states_java, "            var toks = CLASS.tokenize(src TXARG).iterator();\n            Checkpoint cp = switch (start) {{");
        for (rule, _) in cx.spec.starts {
            let args: Vec<&str> = [has_ext.then_some("X"), cx.multi.then_some("F"), Some("S")].into_iter().flatten().collect();
            let _ = writeln!(states_java, "                case {:?} -> CLASS.start{}({});", rule, polypact::backend::camel_case(rule), args.join(", "));
        }
        states_java += "                default -> throw new AssertionError();\n            };\n            while (!(cp instanceof Accepted)) {\n                cp = switch (cp) {\n";
        states_java += "                    case InputNeeded c -> c.offer(toks.next());\n                    case Shifting c -> c.resume();\n                    case AboutToReduce c -> c.resume();\n";
        states_java += "                    case HandlingError c -> c.resume();\n                    default -> throw new AssertionError(cp);\n                };\n            }\n";
        states_java += "            States end = ((Accepted) cp).states();\n";
        for h in &cx.handlers {
            let c = polypact::backend::camel_case(h);
            let _ = writeln!(states_java, "            lines.add(\"state {} \" + sexp(CLASS.toSexp(end.{}{}())));", h, c[..1].to_ascii_lowercase(), &c[1..]);
        }
        states_java += "        }\n";
    }
    let java_case = format!("                case \"RULE\" -> CLASS.parseBASE(src{}, {}.skipped(skipped));\n", xarg, opts);
    let driver = JAVA_DRIVER
        .replace("KEPT_LIST", if cx.kept { "        SkippedList skipped = new SkippedList();\n" } else { "" })
        .replace("KEPT\n", &kept_code(cx, JAVA_KEPT, &java_case))
        .replace("FEATSETUP", &format!("{}{}", fsetup, fxsetup))
        .replace("STATES\n", &states_java)
        .replace("FEATS", &fdecl)
        .replace("EXTERNS", java_x)
        .replace("CASES\n", &cases_java)
        .replace(" TXARG", &format!("{}{}{}", xarg, if cx.vary { ", F" } else { "" }, if cx.kept { ", skipped" } else { "" }))
        .replace("PKG", pkg)
        .replace("CLASS", class);
    let driver = cx.select(driver);
    let javac = vec!["javac", "-Xlint:all", "-Werror", "-encoding", "UTF-8", "-d", "classes", "Main.java", &jf.path];
    let dir = build(&format!("{}-java", cx.name), &[(&jf.path, &jf.contents), ("Main.java", &driver)], &[javac]);
    cx.check("Java", Command::new("java").arg("-cp").arg(dir.join("classes")).arg("Main"));
    cx.check_surrogates("Java", Command::new("java").arg("-cp").arg(dir.join("classes")).arg("Main"));
}

/// C++, with the sanitizers (CXX selects the compiler; g++ by default)
fn check_cpp(cx: &Cx) {
    let files = cx.gen("cpp");
    let module = files[0].path.trim_end_matches(".hpp").to_string();
    let cpp_x = cpp_externs(cx.name);
    let has_ext = !cpp_x.is_empty();
    let xarg = if has_ext { ", X" } else { "" };
    let ds = if cx.diags { "(d.diagnostic ? m::to_sexp(*d.diagnostic) : std::string(\"-\"))" } else { "\"-\"" };
    let mut cases_cpp = String::new();
    for (rule, _) in cx.spec.starts {
        let _ = writeln!(cases_cpp, "    else if (start == {:?}) {{", rule);
        let _ = writeln!(cases_cpp, "        auto r = m::parse_{}(arena, src{}, options);", rule, xarg);
        let _ = writeln!(cases_cpp, "        std::string sx;");
        let _ = writeln!(cases_cpp, "        if (r.value) {{");
        let _ = writeln!(cases_cpp, "            sx = m::to_sexp(*r.value);");
        let _ = writeln!(cases_cpp, "            std::cout << \"accepted\\nvalue \" << sx << \"\\n\";");
        let _ = writeln!(cases_cpp, "        }}");
        let _ = writeln!(cases_cpp, "        else std::cout << \"rejected\\n\";");
        if !cx.handlers.is_empty() {
            // The states at the end, from the checkpoint API
            let args: String = [has_ext.then_some(", X"), cx.multi.then_some(", F")].into_iter().flatten().collect();
            let _ = writeln!(cases_cpp, "        if (r.value && (r.errors.empty() || {})) states_at_end(m::start_{}(arena{}, options.states), m::tokenize(arena, src TXARG));", !cx.repair, rule, args);
        }
        let locales = |e: &str| if cx.locales { format!(" for (const auto& l : m::LOCALES) std::cout << \"in \" << l << \" \" << {}.message_in(l) << \"\\n\";", e) } else { String::new() };
        let _ = writeln!(cases_cpp, "        for (const auto& e : r.errors) {{ std::cout << \"error \" << m::to_sexp(e) << \"\\n\";{} }}", locales("e"));
        let _ = writeln!(
            cases_cpp,
            "        for (const auto& d : r.diagnostics) {{ std::cout << \"report \" << d.level << \" \" << d.loc.start << \" \" << {} << \" \" << d.message << \"\\n\";{} }}",
            ds,
            locales("d")
        );
        // The owned tier: a copy that outlives the arena prints the same
        let _ = writeln!(cases_cpp, "        if (r.value) owned_check(m::to_owned(*r.value), sx);");
        let _ = writeln!(cases_cpp, "        options.max_errors = 1;\n{}        auto s = m::parse_{}(arena, src{}, options).into_result();", if cx.handlers.is_empty() { "" } else { "        init(options, on);\n" }, rule, xarg);
        let _ = writeln!(cases_cpp, "        if (s) std::cout << \"strict ok \" << m::to_sexp(*s) << \"\\n\";");
        let _ = writeln!(cases_cpp, "        else {{ std::cout << \"strict error \" << s.error().to_string() << \"\\n\";{} }}", locales("s.error()"));
        if cx.dialects {
            let _ = writeln!(cases_cpp, "        if (!r.errors.empty()) {{\n            options.max_errors = 0;\n            options.lenient = m::Level::Warning;");
            let _ = writeln!(cases_cpp, "            auto l = m::parse_{}(arena, src{}, options);\n            options.lenient.reset();\n            auto notes = l.diagnostics;\n            auto t = std::move(l).into_result();", rule, xarg);
            let _ = writeln!(cases_cpp, "            if (notes.empty()) {{}}\n            else if (t) std::cout << \"lenient ok \" << m::to_sexp(*t) << \"\\n\";\n            else std::cout << \"lenient error \" << t.error().to_string() << \"\\n\";");
            let _ = writeln!(cases_cpp, "            for (const auto& d : notes) std::cout << \"note \" << d.level << \" \" << d.loc.start << \" \" << d.message << \"\\n\";\n        }}");
        }
        let _ = writeln!(cases_cpp, "    }}");
    }
    let (fdecl, fsetup) = if cx.multi {
        (
            format!("static std::vector<m::Features> feats() {{\n    return {{{}}};\n}}", cx.spec.features.iter().map(|f| cpp_features(f[2])).collect::<Vec<_>>().join(", ")),
            "    size_t at = start.find('@');\n    m::Features F = feats()[(size_t)std::stoi(start.substr(at + 1))];\n    start = start.substr(0, at);\n    m::ParseOptions options;\n    options.features = F;".to_string(),
        )
    } else {
        (String::new(), "    m::ParseOptions options;".to_string())
    };
    let (mut fdecl, mut fsetup) = (fdecl, fsetup);
    if !cx.handlers.is_empty() {
        let _ = writeln!(fdecl, "\nstatic void states_at_end(m::Checkpoint cp, const std::vector<m::Token>& toks) {{\n    size_t i = 0;");
        let _ = writeln!(fdecl, "    while (!cp.is<m::Accepted>()) cp = cp.is<m::InputNeeded>() ? cp.offer(toks[i++]) : cp.resume();");
        for h in &cx.handlers {
            let _ = writeln!(fdecl, "    std::cout << \"state {} \" << m::to_sexp(cp.get_if<m::Accepted>()->states.{}) << \"\\n\";", h, polypact::backend::snake_case(h));
        }
        fdecl += "}\n";
        fsetup += "\n    const bool on = start.back() == '!';\n    if (on) start.pop_back();\n    init(options, on);";
    }
    let init = format!("static void init(m::ParseOptions& options, bool on) {{\n    (void)options;\n    if (on) {{\n        {}\n    }}\n}}\n", init_states(cx.name, "cpp"));
    let cpp_case = format!(
        "    if (start == \"RULE\") {{\n        options.max_errors = 0;\n        auto r = m::parse_RULE(arena, src{}, options);\n        clean = r.errors.empty();\n        kept = r.skipped.size();\n        if (clean)\n            for (const auto& t : toks)\n                if (r.skipped_before(t.loc).size() != skipped.before(t.loc).size() || r.skipped_after(t.loc).size() != skipped.after(t.loc).size()) std::abort();\n    }}\n",
        xarg
    );
    let driver = CPP_DRIVER
        .replace("KEPT_LIST", if cx.kept { "    m::SkippedList skipped;\n" } else { "" })
        .replace("KEPT\n", &kept_code(cx, CPP_KEPT, &cpp_case))
        .replace("static void emit(", &format!("{}\nstatic void emit(", if cx.handlers.is_empty() { "" } else { &init }))
        .replace("FEATSETUP", &fsetup)
        .replace("FEATS", &fdecl)
        .replace("MODULE", &module)
        .replace("NAMESPACE", files[0].contents.lines().find_map(|l| l.strip_prefix("namespace ")?.strip_suffix(" {")).unwrap())
        .replace("EXTERNS", cpp_x)
        .replace("CASES\n", &cases_cpp)
        .replace(" TXARG", &format!("{}{}{}", xarg, if cx.vary { ", F" } else { "" }, if cx.kept { ", &skipped" } else { "" }));
    let cxx = cxx();
    let warnings = [cxx.as_str(), "-std=c++17", "-Wall", "-Wextra", "-Werror", "-O1"];
    let mut commands = Vec::new();
    let mut args = warnings.to_vec();
    if have("cpp-sanitizers") {
        args.extend(SANITIZE);
        // With both, GCC takes a quarter of an hour and 4.6 GB for the C grammar: there the warnings of the
        // optimizer come from a build of their own
        if files[1].contents.len() > 1_000_000 {
            args[5] = "-O0";
            commands.push([&warnings[..], &["-c", &files[1].path, "-o", "warnings.o"]].concat());
        }
    }
    args.extend(["-g1", "main.cpp", &files[1].path, "-o", "driver"]);
    commands.push(args);
    let dir = build(&format!("{}-cpp", cx.name), &[(&files[0].path, &files[0].contents), (&files[1].path, &files[1].contents), ("main.cpp", &driver)], &commands);
    cx.check("C++", &mut Command::new(dir.join("driver")));
    cx.check_bytes("C++", &mut Command::new(dir.join("driver")));
}

#[test]
fn cross_glr() {
    run_spec(&Spec {
        path: "tests/cross/glr.polypact",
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

/// GLR parsers that go on after errors: with `error`
#[test]
fn cross_glr_recover() {
    run_spec(&Spec {
        path: "tests/cross/glr_recover.polypact",
        starts: &[("program", "Program")],
        vocab: &["T", "x", "f", "1", "0", "(", "(", ")", ")", ";", ";", ";", "+", "-", "{", "}", "fun", "end", "val", "check", "=", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Recovery that leaves brackets that were not closed
#[test]
fn cross_leave() {
    run_spec(&Spec {
        path: "tests/cross/leave.polypact",
        starts: &[("prog", "Prog")],
        vocab: &["a", "b", "f", "(", "(", "(", ")", ")", ";", ";", ";", "+", ",", "{", "}", "for", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Recovery that leaves brackets that were not closed
#[test]
fn cross_leave_glr() {
    run_spec(&Spec {
        path: "tests/cross/leave_glr.polypact",
        starts: &[("prog", "Prog")],
        vocab: &["a", "b", "f", "(", "(", "(", ")", ")", ";", ";", ";", "+", ",", "{", "}", "for", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// GLR parsers that go on after errors: with `error` and `#[repair]`
#[test]
fn cross_glr_repair() {
    run_spec(&Spec {
        path: "tests/cross/glr_repair.polypact",
        starts: &[("program", "Program")],
        vocab: &["T", "x", "f", "1", "0", "(", "(", ")", ")", ";", ";", ",", "+", "-", "=", "{", "}", "let", "neg", "check", "$", "\"s\""],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Where locations start: at the first symbol that is not empty
#[test]
fn cross_starts() {
    run_spec(&Spec {
        path: "tests/cross/starts.polypact",
        starts: &[("items", "Items")],
        vocab: &["1", "22", "a", "b", "!", "!c", ";", ";", ";", "-", "=", "<", ">", "?"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// The same in a GLR parser
#[test]
fn cross_starts_glr() {
    run_spec(&Spec {
        path: "tests/cross/starts_glr.polypact",
        starts: &[("items", "Items")],
        vocab: &["1", "22", "a", "b", "!", "!c", ";", ";", ";", "-", "=", "<", ">", "?"],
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
    run_spec(&Spec {
        path: "tests/cross/dialects.polypact",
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

#[test]
fn cross_effects() {
    run_spec(&Spec {
        path: "tests/cross/effects.polypact",
        starts: &[("prog", "Prog"), ("expr", "Expr")],
        vocab: &[
            "T", "T", "x", "u", "let", "print", "async", "boom", "nameless", "typedef", "int", "for", "goto", "leave", "(", ")", "{", "}",
            ";", ";", ";", "=", "+", ":", "#", "1", "$",
        ],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &["default_features", "{ ext = true }"],
        features: &[["m.Features()", "m.Features{}", "m::Features::default()", "{0}"], ["m.Features(ext=True)", "m.Features{Ext: true}", "m::Features { ext: true }", "{.ext = true}"]],
    });
}

#[test]
fn cross_effects_repair() {
    run_spec(&Spec {
        path: "tests/cross/effects_repair.polypact",
        starts: &[("prog", "Prog")],
        vocab: &["T", "T", "x", "u", "var", "type", "{", "}", "(", ")", ";", ";", ",", "=", "1", "2"],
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
fn cross_effects_contexts() {
    run_spec(&Spec {
        path: "tests/cross/effects_contexts.polypact",
        starts: &[("items", "Items")],
        vocab: &["a", "a", "b", "`", "`", "/* c */", "/*", "*/", "$"],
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
fn cross_effects_init() {
    run_spec(&Spec {
        path: "tests/cross/effects_init.polypact",
        starts: &[("main", "Main")],
        vocab: &["a", "b", ";", ";", "$"],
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
fn cross_guards() {
    run_spec(&Spec {
        path: "tests/cross/guards.polypact",
        starts: &[("stmts", "Stmts"), ("expr", "Expr")],
        vocab: &["0", "0", "1", "2", "12", "13", "1.5", "2.5", "x", "nil", "-", "(", ")", ",", ";", ";", "=", "#", "#", "!", "$"],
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
fn cross_calc() {
    run_spec(&Spec {
        path: "examples/calc/calc.polypact",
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
    run_spec(&Spec {
        path: "tests/python/feat.polypact",
        starts: &[("top", "Top"), ("one", "One")],
        vocab: &[
            "1", "0x1f", "1.5", "yes", "no", "abc", ",", "(", ")", "[", "]", "!", "?", "#", "@", "~", "pair", "opt", "count", "rev",
            "info", "boom", "eq", "big", "drop", "0", "99999999999999999999", "$",
        ],
        py_externs: r#"
class Ext:
    def hex(self, a0: str) -> int:
        if len(a0) > 17:
            raise m.ActionError("too many digits")
        return int(a0, 16)

    def mk(self, a0: str, a1: int) -> m.V:
        return m.P(m.S(a0), m.I(a1))

X = (Ext(),)
"#,
        go_externs: r#"
type ext struct{}

func (ext) Hex(a0 string) int64 {
	if len(a0) > 17 {
		panic(&m.ActionError{Message: "too many digits"})
	}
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
    fn hex<'a>(&self, _arena: &'a m::Arena, a0: &'a str) -> Result<i64, String> {
        if a0.len() > 17 {
            return Err("too many digits".to_string());
        }
        i64::from_str_radix(&a0[2..], 16).map_err(|e| e.to_string())
    }

    fn mk<'a>(&self, arena: &'a m::Arena, a0: &'a str, a1: i64) -> Result<m::V<'a>, String> {
        let s = m::V::new(arena, m::VKind::S(a0), m::NO_LOC);
        let i = m::V::new(arena, m::VKind::I(a1), m::NO_LOC);
        Ok(m::V::new(arena, m::VKind::P(s, i), m::NO_LOC))
    }
}
"#,
        c_externs: r#"
static const char *ext_hex(void *ctx, FeatArena *arena, feat_str a0, int64_t *out) {
    (void)ctx, (void)arena;
    if (a0.len > 17) return "too many digits";
    *out = (int64_t)strtoll(a0.ptr + 2, NULL, 16);
    return NULL;
}

static const char *ext_mk(void *ctx, FeatArena *arena, feat_str a0, int64_t a1, FeatV **out) {
    FeatLoc z = {{0, 1, 1}, {0, 1, 1}};
    (void)ctx;
    *out = feat_v_p(arena, z, feat_v_s(arena, z, a0), feat_v_i(arena, z, a1));
    return NULL;
}

static const FeatExterns X = {NULL, ext_hex, ext_mk};
"#,
        ml_externs: r#"
let x : externs = {
  hex = (fun a0 -> if String.length a0 > 17 then raise (Action_error "too many digits") else INT_OF_STRING a0);
  mk = (fun a0 a1 -> ({ kind = P (({ kind = S a0; loc = no_loc } : v), ({ kind = I a1; loc = no_loc } : v)); loc = no_loc } : v));
}
"#,
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_recover() {
    run_spec(&Spec {
        path: "tests/python/recover.polypact",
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
    run_spec(&Spec {
        path: "tests/cross/shapes.polypact",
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
    run_spec(&Spec {
        path: "examples/c/c.polypact",
        starts: &[("translation_unit", "TranslationUnit")],
        vocab: &[
            "int", "char", "T", "T", "U", "x", "y", "f", "1", "2.5", "'c'", "\"s\"", "*", "+", "-", "&", "=", "+=", "==", "<", "?", ":", ",", ";",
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
            "{ std = `C17; gnu = true }",
            "{ std = `C23; gnu = true }",
        ],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(std=m.Std.C17)", "m.Features{Std: m.StdC17}", "m::Features { std: m::Std::C17, gnu: false }", "{.std = C_STD_C17}"],
            [
                "m.Features(std=m.Std.C17, gnu=True)",
                "m.Features{Std: m.StdC17, Gnu: true}",
                "m::Features { std: m::Std::C17, gnu: true }",
                "{.std = C_STD_C17, .gnu = true}",
            ],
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
    run_spec(&Spec {
        path: "examples/c/c_pp.polypact",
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
    run_spec(&Spec {
        path: "examples/cpp17/cpp17.polypact",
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
    run_spec(&Spec {
        path: "tests/cross/floats.polypact",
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
    run_spec(&Spec {
        path: "tests/cross/maps.polypact",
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
fn cross_nested() {
    run_spec(&Spec {
        path: "tests/cross/nested.polypact",
        starts: &[("main", "Main")],
        vocab: &["none", "some", "1", "2", "a", "x", "y", "#", "@", "%", "&", "=", ",", ";", ";", ";", "(", ")", "!", "$", "?"],
        // Python cannot represent options of options
        py_externs: "",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_checkmaps() {
    run_spec(&Spec {
        path: "tests/cross/checkmaps.polypact",
        starts: &[("main", "Main")],
        vocab: &["a", "b", "c", "x", "1", "2", "0"],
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
    run_spec(&Spec {
        path: "tests/cross/locs.polypact",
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
fn cross_fails() {
    run_spec(&Spec {
        path: "tests/cross/fails.polypact",
        starts: &[("main", "Main")],
        vocab: &["a", "b", "x", "y", "z", "(", ")", "+", "-", ",", ";", "=", "?"],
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
fn cross_early() {
    run_spec(&Spec {
        path: "tests/cross/early.polypact",
        starts: &[("main", "Main"), ("one", "One")],
        vocab: &["a", "b", "bad", "(", ")", ":=", ",", ";", "<", "!", "?", "#", "{", "}", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &["default_features", "{ tuples = true }"],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(tuples=True)", "m.Features{Tuples: true}", "m::Features { tuples: true }", "{.tuples = true}"],
        ],
    });
}

#[test]
fn cross_early_repair() {
    run_spec(&Spec {
        path: "tests/cross/early_repair.polypact",
        starts: &[("main", "Main")],
        vocab: &["1", "13", "-", "(", ")", ",", ";", "!", "?", "[", "]"],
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
fn cross_repair_fails() {
    run_spec(&Spec {
        path: "tests/cross/repair_fails.polypact",
        starts: &[("main", "Main"), ("strict", "Strict")],
        vocab: &["1", "0", "a", "b", "c", "d", "e", ";", "(", ")", ",", "$"],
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
    run_spec(&Spec {
        path: "tests/cross/unicode.polypact",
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
fn cross_chars() {
    run_spec(&Spec {
        path: "tests/cross/chars.polypact",
        starts: &[("main", "Main")],
        vocab: &["é", "あ", "ー", "😀", "'", "\\", "\"", "<", ">", "漢", "α", "@", "#", "&", "\u{FEFF}", "a", "1", "\n", "//"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// NUL characters in strings, tokens and what is skipped
#[test]
fn cross_nuls() {
    run_spec(&Spec {
        path: "tests/cross/nuls.polypact",
        starts: &[("items", "Items")],
        vocab: &["\0", "\0", "a", "a\0b", "\"\0\"", "\"a\0", "\"b\"", "=", "/", "*", "$", "0", "7\0", "!", "!\0", "%\0\n", "(", ")", ";", ";", ";"],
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
    run_spec(&Spec {
        path: "tests/cross/lexdialects.polypact",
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

/// Lexical contexts and kept skips: template strings with expressions in them, nested comments, and a
/// context that depends on a feature
#[test]
fn cross_contexts() {
    run_spec(&Spec {
        path: "tests/cross/contexts.polypact",
        starts: &[("exprs", "Exprs"), ("expr", "Expr")],
        vocab: &["`", "`", "${", "{", "}", "}", ";", "a", "12", "\\n", "\\u41", "\\u99999999999999999", "/*", "*/", "//c\n", "r'", "'", "$", "+"],
        py_externs: r#"
class Ext:
    def hex(self, a0: str) -> int:
        if len(a0) > 17:
            raise m.ActionError("too many digits")
        return int(a0[2:], 16)

X = (Ext(),)
"#,
        go_externs: r#"
type ext struct{}

func (ext) Hex(a0 string) int64 {
	if len(a0) > 17 {
		panic(&m.ActionError{Message: "too many digits"})
	}
	n, _ := strconv.ParseInt(a0[2:], 16, 64)
	return n
}

var X ext
"#,
        rs_externs: r#"
struct Ext;

impl m::Externs for Ext {
    fn hex<'a>(&self, _arena: &'a m::Arena, a0: &'a str) -> Result<i64, String> {
        if a0.len() > 17 {
            return Err("too many digits".to_string());
        }
        i64::from_str_radix(&a0[2..], 16).map_err(|e| e.to_string())
    }
}
"#,
        c_externs: r#"
static const char *ext_hex(void *ctx, ContextsArena *arena, contexts_str a0, int64_t *out) {
    (void)ctx, (void)arena;
    if (a0.len > 17) return "too many digits";
    char digits[20] = {0};
    memcpy(digits, a0.ptr + 2, a0.len - 2);
    *out = (int64_t)strtoll(digits, NULL, 16);
    return NULL;
}

static const ContextsExterns X = {NULL, ext_hex};
"#,
        ml_externs: r#"
let x : externs = {
  hex = (fun a0 -> if String.length a0 > 17 then raise (Action_error "too many digits") else INT_OF_STRING ("0x" ^ String.sub a0 2 (String.length a0 - 2)));
}
"#,
        ml_features: &["default_features", "{ raw = true }"],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(raw=True)", "m.Features{Raw: true}", "m::Features { raw: true }", "{.raw = true}"],
        ],
    });
}

/// Skips with names, without lexical contexts
#[test]
fn cross_kept() {
    run_spec(&Spec {
        path: "tests/cross/kept.polypact",
        starts: &[("items", "Items")],
        vocab: &["a", "doc", "(", ")", "/// d\n", "// l\n", "/**/", "/* b */", "/*", "*/", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Lexical contexts without kept skips, with repairs
#[test]
fn cross_nesting() {
    run_spec(&Spec {
        path: "tests/cross/nesting.polypact",
        starts: &[("expr", "Expr")],
        vocab: &["a", "\"", "\"", ",", "(", ")", "\\(", "(*", "*)", "*", "”", "\\\"", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Skips of another dialect, which the chosen one may have in another way
#[test]
fn cross_requires_skips() {
    run_spec(&Spec {
        path: "tests/cross/requires_skips.polypact",
        starts: &[("items", "Items")],
        vocab: &["a", "bad", "1", ";", ";", "+", "!", "!", "\t", "#c\n", "/*b*/", "/*", "*/", "{", "}"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &["default_features", "{ ext = true }"],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(ext=True)", "m.Features{Ext: true}", "m::Features { ext: true }", "{.ext = true}"],
        ],
    });
}

/// The same with a GLR parser, and with actions that fail in the other dialect
#[test]
fn cross_requires_glr() {
    run_spec(&Spec {
        path: "tests/cross/requires_glr.polypact",
        starts: &[("items", "Items")],
        vocab: &["a", "bad", "1", ";", ";", "+", "!", "!", "\t", "#c\n", "/*b*/", "/*", "*/", "{", "}"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &["default_features", "{ ext = true }"],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(ext=True)", "m.Features{Ext: true}", "m::Features { ext: true }", "{.ext = true}"],
        ],
    });
}

/// What an input requires that the features do not have, and parsing it all the same
#[test]
fn cross_requires() {
    run_spec(&Spec {
        path: "tests/cross/requires.polypact",
        starts: &[("program", "Program")],
        vocab: &["let", "do", "for", "end", "=", "+", "(", ")", ",", ";", ";", ";", "{", "}", "->", "pragma", "!", "#c\n", "~s~", "1", "200", "x", "y"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &["default_features", "{ default_features with std = `V2 }", "{ default_features with std = `V3 }", "{ default_features with ext = true }"],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(std=m.Std.V2)", "m.Features{Std: m.StdV2}", "m::Features { std: m::Std::V2, ..Default::default() }", "{.std = NEEDS_STD_V2}"],
            ["m.Features(std=m.Std.V3)", "m.Features{Std: m.StdV3}", "m::Features { std: m::Std::V3, ..Default::default() }", "{.std = NEEDS_STD_V3}"],
            ["m.Features(ext=True)", "m.Features{Ext: true}", "m::Features { ext: true, ..Default::default() }", "{.ext = true}"],
        ],
    });
}

#[test]
fn cross_params() {
    run_spec(&Spec {
        path: "tests/cross/params.polypact",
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

/// Suffixes, groups, standard rules and imports
#[test]
fn cross_sugar() {
    run_spec(&Spec {
        path: "tests/cross/sugar.polypact",
        starts: &[("main", "Main")],
        vocab: &["let", "use", "set", "map", "opt", "if", "go", "fn", "x", "1", "2", "+", "-", "*", "=", "(", ")", "[", "]", "{", "}", "<", ",", ";", ";", ":", "::", "!", "@"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Tokens whose texts are no names in some target, and a start rule without the check of the other
#[test]
fn cross_names() {
    run_spec(&Spec {
        path: "tests/cross/names.polypact",
        starts: &[("checked", "Checked"), ("unchecked", "Unchecked")],
        vocab: &["123", "1a", "é", "日本", "class", "Class", "CLASS", "error", "eof", "None", "a b", "A_U20_B", "_x", "_x_", "__y__", "__z", "__", "/*", "*/", "*)", "\\", "\"", "yes", "no", "num", "NUM!", "add", "+"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Options of options as the values of start rules, and lists of tokens without a value
#[test]
fn cross_optstart() {
    run_spec(&Spec {
        path: "tests/cross/optstart.polypact",
        starts: &[("number", "Number"), ("deep", "Deep"), ("units", "Units"), ("depth", "Depth")],
        vocab: &["none", "7", "a", "b"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Names that are taken, and values of features that start with a digit in CamelCase
#[test]
fn cross_time() {
    run_spec(&Spec {
        path: "tests/cross/time.polypact",
        starts: &[("time", "Time")],
        vocab: &["12", "7", ":"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &["default_features", "{ mode = `Full }"],
        features: &[
            ["m.Features()", "m.Features{}", "m::Features::default()", "{0}"],
            ["m.Features(mode=m.Mode.FULL)", "m.Features{Mode: m.ModeFull}", "m::Features { mode: m::Mode::Full }", "{.mode = TIME_MODE_FULL}"],
        ],
    });
}

/// Tokens that the lexer looks for far ahead
#[test]
fn cross_far() {
    run_spec(&Spec {
        path: "tests/cross/far.polypact",
        starts: &[("items", "Items")],
        vocab: &["/*", "/*", "<%", "<%", "$", "\"", "*/", "%>", "!", "!!", ";", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "cé", "aaaaaaaaaaaaaaaa-", "\n"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Integer literals and `parse_int` at the limits, and of many digits
#[test]
fn cross_ints() {
    run_spec(&Spec {
        path: "tests/cross/ints.polypact",
        starts: &[("items", "Items")],
        vocab: &["9223372036854775807", "-9223372036854775808", "9223372036854775808", "-9223372036854775809", "0", "-0", "00000000000000000000001", "'7", "'-0000000000000000000008", "'x", ";", ";", ";", "-"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Types that are called as type parameters of the runtimes
#[test]
fn cross_letters() {
    run_spec(&Spec {
        path: "tests/cross/letters.polypact",
        starts: &[("top", "Top")],
        vocab: &["[", "]", ",", "-", "1", "23"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Names that a target's renaming makes the same
#[test]
fn cross_samenames() {
    run_spec(&Spec {
        path: "tests/cross/samenames.polypact",
        starts: &[("items", "Items")],
        vocab: &["rec", "auto", "auto_", "own", "x", "_x", "_X", "red", "RED", "red_", "redX", "red_x", "f", ";", "(", ")", "1", "7"],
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
    run_spec(&Spec {
        path: "tests/cross/lr1.polypact",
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
    run_spec(&Spec {
        path: "tests/cross/repair.polypact",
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
fn cross_locales() {
    run_spec(&Spec {
        path: "tests/cross/locales.polypact",
        starts: &[("items", "Items")],
        vocab: &["x", "it", "all", "=", ";", "1", "13", "100", "1.5", "0x", "\"\"", "\"a\"", "(", ")", "/", "%", "<<", "day", ",", "check", "!", "$", "2_12", "37_0", "'a?'", "'a\\\\q'"],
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
fn cross_glr_locale() {
    run_spec(&Spec {
        path: "tests/cross/glr_locale.polypact",
        starts: &[("program", "Program")],
        vocab: &["x", "1", "+", "-", "(", ")", ";", "$"],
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
    run_spec(&Spec {
        path: "tests/cross/funs.polypact",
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
    run_spec(&Spec {
        path: "tests/cross/tail.polypact",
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
fn cross_deep() {
    run_spec(&Spec {
        path: "tests/cross/deep.polypact",
        starts: &[("main", "Main")],
        vocab: &["1", "2", "33", "+", "*", "-", "~", "?", "(", ")", "[", "]", "{", "}", ";", ";"],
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
    run_spec(&Spec {
        path: "tests/cross/stacks.polypact",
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

/// Names that mean something in the languages of the generated code
#[test]
fn cross_reserved() {
    run_spec(&Spec {
        path: "tests/cross/reserved.polypact",
        starts: &[("items", "Items"), ("main", "Main"), ("class", "Class"), ("constructor", "Constructor"), ("delete", "Delete"), ("import", "Import"), ("type", "Type")],
        vocab: &["class", "type", "constructor", "__proto__", "delete", "toString", "import", "7", "x", ";", ";", "@f", "@c", "@y", "NULL!", "$"],
        py_externs: "X: tuple[object, ...] = ()",
        go_externs: "",
        rs_externs: "",
        c_externs: "",
        ml_externs: "",
        ml_features: &[],
        features: &[],
    });
}

/// Strings of the spec, and hand-written messages, that try to leave the literals and comments of the
/// generated code
#[test]
fn cross_hostile() {
    run_spec(&Spec {
        path: "tests/cross/hostile.polypact",
        starts: &[("items", "Items")],
        vocab: &[
            "a\npwned(1);#",
            "b\rpwned(2);#",
            "c\u{2028}pwned(3);//\u{202e}\u{2066}",
            r"d*/pwned(4); *) \u000a\u002a/ (* {- #{x} ${pwned(4)} %s %d {} ??/ \",
            r#"e'"'"""'''`$(id)`+pwned(5)+'"#,
            "<nl>",
            "<cr>",
            "<ls>",
            "<mix>",
            "<quote>",
            "fail",
            "warn",
            "is",
            "7",
            "(",
            ";",
            ";",
            "$",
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

// `unquote`, which two specs use, for each language (for C under the names of strs.polypact)

const UNQUOTE_PY: &str = r#"
class Ext:
    def unquote(self, a0: str) -> str:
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
"#;

const UNQUOTE_GO: &str = r#"
type ext struct{}

func (ext) Unquote(a0 string) string {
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
"#;

const UNQUOTE_RS: &str = r#"
struct Ext;

impl m::Externs for Ext {
    fn unquote<'a>(&self, arena: &'a m::Arena, a0: &'a str) -> Result<&'a str, String> {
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
        Ok(arena.alloc_str(&out))
    }
}
"#;

const UNQUOTE_C: &str = r#"
static const char *ext_unquote(void *ctx, StrsArena *arena, strs_str a0, strs_str *out) {
    size_t n = a0.len;
    char *b = strs_arena_alloc(arena, n);
    size_t k = 0;
    (void)ctx;
    for (size_t i = 1; i + 1 < n; i++) {
        char c = a0.ptr[i];
        if (c != '\\') {
            b[k++] = c;
            continue;
        }
        switch (a0.ptr[++i]) {
        case 'n': b[k++] = '\n'; break;
        case 't': b[k++] = '\t'; break;
        case 'r': b[k++] = '\r'; break;
        case '"': case '\\': b[k++] = a0.ptr[i]; break;
        default: return "invalid escape sequence";
        }
    }
    /* (What follows the string does not matter) */
    *out = (strs_str){b, k};
    return NULL;
}

static const StrsExterns X = {NULL, ext_unquote};
"#;

const UNQUOTE_ML: &str = r#"
let x : externs = {
  unquote = (fun a0 ->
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
"#;

#[test]
fn cross_strs() {
    run_spec(&Spec {
        path: "tests/cross/strs.polypact",
        starts: &[("items", "Items")],
        vocab: &["k", "v", ":", ";", "\"s\"", "\"a\\tb\"", "\"\\q\"", "\"x", "$"],
        py_externs: UNQUOTE_PY,
        go_externs: UNQUOTE_GO,
        rs_externs: UNQUOTE_RS,
        c_externs: UNQUOTE_C,
        ml_externs: UNQUOTE_ML,
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_effects_calls() {
    run_spec(&Spec {
        path: "tests/cross/effects_calls.polypact",
        starts: &[("stmts", "Stmts")],
        vocab: &["\"a\"", "\"a\"", "\"b\"", "\"\\tab\"", "\"raw\"", "\"\\q\"", "'a'", "'\\q'", "=", "=", ";", ";", ";", "$"],
        py_externs: UNQUOTE_PY,
        go_externs: UNQUOTE_GO,
        rs_externs: UNQUOTE_RS,
        c_externs: Box::leak(UNQUOTE_C.replace("strs_", "effects_calls_").replace("Strs", "EffectsCalls").into_boxed_str()),
        ml_externs: UNQUOTE_ML,
        ml_features: &[],
        features: &[],
    });
}

#[test]
fn cross_lexemes() {
    run_spec(&Spec {
        path: "tests/cross/lexemes.polypact",
        starts: &[("main", "Main")],
        vocab: &[
            "0x1F", "0b1_0", "0b2", "12", "3k", "7m", "h1.8p1", "hx", "\"\\x41b\"", "\"\\q\"", "'aXa'", "'X'", "''", "$name", "$bad", "@", "?", "?a", "#11#3", "#9#9", "slice", "find", "replace",
            "split", "case", "trim", "float", "sum", "pairs", "small", "nested", "ends", "has", "double", "(", ")", ",",
        ],
        py_externs: r#"
class Ext:
    def classify(self, a0: str) -> str:
        if a0 == "bad":
            raise m.ActionError("a bad kind")
        return "kind " + a0

X = (Ext(),)
"#,
        go_externs: r#"
type ext struct{}

func (ext) Classify(a0 string) string {
	if a0 == "bad" {
		panic(&m.ActionError{Message: "a bad kind"})
	}
	return "kind " + a0
}

var X ext
"#,
        rs_externs: r#"
struct Ext;

impl m::Externs for Ext {
    fn classify<'a>(&self, arena: &'a m::Arena, a0: &'a str) -> Result<&'a str, String> {
        if a0 == "bad" { Err("a bad kind".to_string()) } else { Ok(arena.alloc_str(&format!("kind {}", a0))) }
    }
}
"#,
        c_externs: r#"
static const char *ext_classify(void *ctx, LexemesArena *arena, lexemes_str a0, lexemes_str *out) {
    (void)ctx;
    if (a0.len == 3 && memcmp(a0.ptr, "bad", 3) == 0) return "a bad kind";
    char *b = lexemes_arena_alloc(arena, a0.len + 5);
    memcpy(b, "kind ", 5);
    memcpy(b + 5, a0.ptr, a0.len);
    *out = (lexemes_str){b, a0.len + 5};
    return NULL;
}

static const LexemesExterns X = {NULL, ext_classify};
"#,
        ml_externs: r#"
let x : externs = { classify = (fun a0 -> if a0 = "bad" then raise (Action_error "a bad kind") else "kind " ^ a0) }
"#,
        ml_features: &[],
        features: &[],
    });
}

/// Go-specific API tests (`go test`) against the generated calc package.
#[test]
fn go_calc_api() {
    if !have("go") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-go-{}-calc", std::process::id())).unwrap();
    std::fs::create_dir_all(dir.join("calc")).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    let go = polypact::compile_go("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join("go.mod"), "module gotest\n\ngo 1.21\n").unwrap();
    std::fs::write(dir.join("calc").join(&go.path), &go.contents).unwrap();
    std::fs::copy(root.join("tests/go/calc_test.go"), dir.join("calc/calc_test.go")).unwrap();
    let r = Command::new("go").args(["test", "./..."]).current_dir(&dir).run();
    assert!(r.status.success(), "go test failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// `go test` of a file of tests in the package that is generated for a spec
fn go_test(name: &str, spec: &str, test: &str) {
    if !have("go") {
        return;
    }
    let dir = polypact::files::temp_dir(&format!("polypact-go-{}-{}", std::process::id(), name)).unwrap();
    let go = polypact::compile_go("test.polypact", spec).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join("go.mod"), "module gotest\n\ngo 1.21\n").unwrap();
    std::fs::write(dir.join(&go.path), &go.contents).unwrap();
    std::fs::write(dir.join("some_test.go"), test).unwrap();
    let r = Command::new("go").args(["test", "./..."]).current_dir(&dir).run();
    assert!(r.status.success(), "go test failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lists of numbers, with commas that a rule without symbols lets the user leave out
const KINDS: &str = "grammar Kinds
token NUM(int) = /[0-9]+/ -> parse_int($text)
token \",\"
skip / +/
start main
rule main = | xs=list(item) -> xs
rule item = | n=NUM comma -> n
rule comma = | -> () | \",\" -> ()
";

/// A lexer of the user's own can make tokens of kinds that the grammar has not: these are errors,
/// also for the kinds that are in free cells of the tables
#[test]
fn go_token_kinds() {
    let test = r#"package kinds

import (
	"strconv"
	"testing"
)

func TestKinds(t *testing.T) {
	for _, kind := range []int{-1 << 40, -65535, -1, len(tyTermNames), 0x7fff, 0xffff, 0x10000, 0x10001, 0xffffffff, 1 << 40} {
		for at := 0; at < 4; at++ {
			tokens := Tokenize("1 2, 3")
			tokens[at].Kind = kind
			want := tokens[at].Loc.Start.String() + ": unknown token kind " + strconv.Itoa(kind)
			if _, err := ParseMainTokens(tokens, nil); err == nil || err.Error() != want {
				t.Errorf("%d at %d: %v", kind, at, err)
			}
			if tokens[at].Kind != kind {
				t.Errorf("%d at %d: the caller's token is changed", kind, at)
			}
		}
		// CHECKPOINTS
	}
}
"#;
    let checkpoints = r#"start := StartMain()
		if start.Env.Acceptable(kind) {
			t.Errorf("%d is acceptable", kind)
		}
		h, ok := start.Offer(Token{Kind: kind, Loc: NoLoc}).(*HandlingError)
		if !ok || h.Env.Errors()[0].Message != "unknown token kind "+strconv.Itoa(kind) {
			t.Errorf("offer of %d: %v", kind, h)
		}"#;
    go_test("kinds", KINDS, &test.replace("// CHECKPOINTS", checkpoints));
    go_test("kinds_glr", &format!("#[glr]\n{}", KINDS), test);
}

/// A grammar that goes on after an error with a value, and whose check warns
const VALUES: &str = "grammar Values
diagnostic(VA01) Big(int)
token NUM(int) = /[0-9]+/ -> parse_int($text)
token \";\"
skip / +/
start main
#[check(look)]
rule main = | xs=list(item) -> xs
rule item = | n=NUM \";\" -> n | error \";\" -> 0
fn look(xs: List<int>) -> () = match xs with
  | [] -> ()
  | [x, ..rest] -> check_one(x); look(rest)
fn check_one(x: int) -> () = if x > 9 then warning(Big(x), \"big number\") else ()
";

/// The value beside errors, and the reports of parses that succeed and fail
#[test]
fn go_values_and_reports() {
    let test = r#"package values

import "testing"

func TestValues(t *testing.T) {
	var reports []Report
	opts := &ParseOptions{Reports: &reports}
	v, err := ParseMain("1; 10; 20;", opts)
	if err != nil || len(v) != 3 || len(reports) != 2 || reports[1].Message != "big number" {
		t.Fatal(v, err, reports)
	}
	opts.Levels.Set("big", LevelNone)
	if _, err = ParseMain("10;", opts); err != nil || len(reports) != 0 {
		t.Fatal(err, reports)
	}
	opts.Levels.Set("VA01", LevelError)
	v, err = ParseMain("1; 10; 20;", opts)
	e, _ := err.(*ParseError)
	if e == nil || !e.HasValue || len(v) != 3 || len(e.Errors) != 0 || len(e.Diagnostics) != 2 || len(reports) != 2 || err.Error() != "1:1: big number (and 1 more error)" {
		t.Fatal(v, err, reports)
	}
	v, err = ParseMain("1; 2 3; 10; 5 6; 7;", opts)
	e, _ = err.(*ParseError)
	if e == nil || !e.HasValue || ToSexp(v) != "[1 0 10 0 7]" || len(e.Errors) != 2 || len(e.Unwrap()) != 2 || err.Error() != "1:6: expected \";\" before NUM (and 2 more errors)" {
		t.Fatal(ToSexp(v), err)
	}
	opts.MaxErrors = 1
	v, err = ParseMain("1; 2 3; 10; 5 6; 7;", opts)
	if v != nil || err == nil || err.(*ParseError).HasValue || len(reports) != 0 || err.Error() != "1:6: expected \";\" before NUM" {
		t.Fatal(ToSexp(v), err)
	}
}
"#;
    go_test("values", VALUES, test);
}

/// Options of options that come from the host and go there
#[test]
fn go_nested_externs() {
    let spec = "grammar Nested
type Node = Leaf(int)
extern flip(Option<Option<int>>) -> Option<Option<int>>
extern nodes(Map<string, Option<Node>>) -> Option<Option<Node>>
token NUM(int) = /[0-9]+/ -> parse_int($text)
token \"none\"
skip / +/
start main
start one
rule one = | \"none\" -> Some(None) | n=NUM -> Some(Some(n)) | -> None
rule main =
  | -> (flip(None), nodes(map_empty()))
  | \"none\" -> (flip(Some(None)), nodes(map_set(map_empty(), \"a\", None)))
  | n=NUM -> (flip(Some(Some(n))), nodes(map_set(map_empty(), \"a\", Some(Leaf(n)))))
";
    let test = r##"package nested

import "testing"

type externs struct{}

func (externs) Flip(x **int64) **int64 {
	var none *int64
	switch {
	case x == nil:
		return &none
	case *x == nil:
		return nil
	}
	n := **x + 1
	p := &n
	return &p
}

func (externs) Nodes(m *Map[string, Node]) *Node {
	if n, ok := m.Get("a"); ok {
		return &n
	}
	return nil
}

func TestNested(t *testing.T) {
	for input, want := range map[string]string{
		"":     "#((Some None) None)",
		"none": "#(None (Some None))",
		"4":    "#((Some (Some 5)) (Some (Some (Leaf 4))))",
	} {
		r, err := ParseMain(input, externs{}, nil)
		if err != nil || ToSexp(r) != want {
			t.Errorf("%q: %s, %v", input, ToSexp(r), err)
		}
	}
	// (An option that is the value of a start rule is shown as what is in it)
	for input, want := range map[string]string{"": "None", "none": "None", "4": "(Some 4)"} {
		if r, err := ParseOne(input, externs{}, nil); err != nil || ToSexp(r) != want || (r == nil) != (input == "") {
			t.Errorf("%q: %s, %v", input, ToSexp(r), err)
		}
	}
}
"##;
    go_test("nested", spec, test);
}

/// Rust-specific API tests (`rustc --test`) against the generated calc module.
#[test]
fn rust_calc_api() {
    if !have("rust") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-rs-{}-calc", std::process::id())).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    let rs = polypact::compile_rust("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    if std::env::var_os("POLYPACT_MIRI").is_some() {
        let r = miri("calc_api", &rs, &std::fs::read_to_string(root.join("tests/rust/calc_api.rs")).unwrap(), &["test", "-q"]);
        assert!(r.status.success(), "Miri:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        return;
    }
    std::fs::write(dir.join(&rs.path), &rs.contents).unwrap();
    std::fs::copy(root.join("tests/rust/calc_api.rs"), dir.join("main.rs")).unwrap();
    let r = Command::new("rustc").args(["--edition", "2021", "-D", "warnings", "--test", "main.rs", "-o", "t"]).current_dir(&dir).run();
    assert!(r.status.success(), "rustc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).run();
    assert!(r.status.success(), "rust API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// Misuses of the Rust API that the compiler must reject (tests/rust/calc_misuse.txt).
#[test]
fn rust_misuse() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polypact-rs-{}-misuse", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    let rs = polypact::compile_rust("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&rs.path), &rs.contents).unwrap();
    let rustc = |args: &[&str]| Command::new("rustc").args(["--edition", "2021", "--emit", "metadata"]).args(args).current_dir(&dir).output().unwrap();
    let r = rustc(&["--crate-type", "lib", "calc.rs"]);
    assert!(r.status.success(), "rustc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let cases = std::fs::read_to_string(root.join("tests/rust/calc_misuse.txt")).unwrap();
    let cases: Vec<&str> = cases.split("\n//# ").skip(1).collect();
    assert!(cases.len() > 10);
    for (i, case) in cases.iter().enumerate() {
        let (head, body) = case.split_once('\n').unwrap();
        let (what, code) = head.rsplit_once(": ").unwrap();
        let file = format!("m{}.rs", i);
        let mk = "fn mk() -> Owned<Program<'static>> {\n    Owned::new(|a| parse_program(a, \"def f(x) = x; f(1)\").value.unwrap())\n}";
        std::fs::write(dir.join(&file), format!("#![allow(unused)]\nuse calc::*;\n{}\nfn main() {{\n{}}}\n", mk, body)).unwrap();
        let r = rustc(&["--extern", "calc=libcalc.rmeta", &file]);
        let err = String::from_utf8_lossy(&r.stderr);
        // The codes of the errors
        let mut codes: Vec<&str> = err.lines().filter_map(|l| l.strip_prefix("error[")?.split(']').next()).collect();
        codes.dedup();
        let expected: &[&str] = if code == "-" { &[] } else { &[code] };
        assert!(r.status.success() == (code == "-") && codes == expected, "{}: expected {}, got {:?}\n{}", what, code, codes, err);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// OCaml-specific API tests against the generated calc module (tests/ocaml/calc_api.ml).
#[test]
fn ocaml_calc_api() {
    if !have("ocaml") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-ml-{}-calc", std::process::id())).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    let ml = polypact::compile_ocaml("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&ml.path), &ml.contents).unwrap();
    std::fs::copy(root.join("tests/ocaml/calc_api.ml"), dir.join("main.ml")).unwrap();
    let r = Command::new("ocamlopt")
        .args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "calc.ml", "main.ml", "-o", "t"])
        .current_dir(&dir)
        .run();
    assert!(r.status.success(), "ocamlopt failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).run();
    assert!(r.status.success(), "OCaml API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// TypeScript-specific API tests (tests/ts/calc_api.ts) against the generated calc module.
#[test]
fn ts_calc_api() {
    if !have("ts") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-ts-{}-calc", std::process::id())).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    let ts = polypact::compile_ts("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&ts.path), &ts.contents).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
    std::fs::write(dir.join("node.d.ts"), TS_NODE_DECLS).unwrap();
    std::fs::copy(root.join("tests/ts/calc_api.ts"), dir.join("main.ts")).unwrap();
    tsc(&dir, &["main.ts", "node.d.ts"]);
    let r = node_ts(&dir, &["main.ts"]);
    assert!(r.status.success(), "TypeScript API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// In TypeScript a value may be `undefined`, which `ParseError.hasValue` tells from none, and reports are readable
/// strings, with locales too.
#[test]
fn ts_values_of_errors() {
    if !have("ts") {
        return;
    }
    const SPEC: &str = r#"grammar Unit
LOCALE
token NUM(int) = /[0-9]+/ -> parse_int($text)
token ";"
skip / +/

start s

#[check(odd)]
rule s =
  | NUM ";"   -> ()
  | error ";" -> ()

fn odd(u: ()) -> () = warning("always")
"#;
    const MAIN: &str = r#"import * as m from "./unit.ts";
const eq = (got: unknown, want: unknown): void => {
  if (got !== want) throw new Error(`got ${String(got)}, want ${String(want)}`);
};
const errorOf = (text: string): m.ParseError => {
  try {
    m.parseS(text);
  } catch (e) {
    if (e instanceof m.ParseError) return e;
  }
  throw new Error("no ParseError");
};
const a = errorOf(";");
const b = errorOf("1 1");
eq([a.value, a.hasValue, b.value, b.hasValue].join(), ",true,,false");
eq(`${a.errors[0]} / ${a.diagnostics[0]}`, '1:1: expected NUM before ";" / 1:1: warning: always');
const reports: m.Report[] = [];
eq(m.parseS("1;", { reports }), undefined);
eq(String(reports[0]), "1:1: warning: always");
eq(Object.keys(reports[0]!).filter((k) => !k.startsWith("$")).join(), "level,diagnostic,message,loc");
"#;
    for locale in ["", "locale ja =\n  \"always\" -> \"常に\"\n"] {
        let dir = polypact::files::temp_dir(&format!("polypact-ts-{}-unit", std::process::id())).unwrap();
        let ts = polypact::compile_ts("unit.polypact", &SPEC.replace("LOCALE\n", locale)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        for (name, text) in [(ts.path.as_str(), ts.contents.as_str()), ("package.json", "{\"type\": \"module\"}\n"), ("node.d.ts", TS_NODE_DECLS), ("main.ts", MAIN)] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        tsc(&dir, &["main.ts", "node.d.ts"]);
        let r = node_ts(&dir, &["main.ts"]);
        assert!(r.status.success(), "{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// TypeScript maps whose values are options, key order and persistence (tests/ts/map_options.ts).
#[test]
fn ts_map_options() {
    if !have("ts") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-ts-{}-maps", std::process::id())).unwrap();
    let path = "tests/ts/map_options.polypact";
    let src = std::fs::read_to_string(root.join(path)).unwrap();
    let ts = polypact::compile_ts(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&ts.path), &ts.contents).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
    std::fs::write(dir.join("node.d.ts"), TS_NODE_DECLS).unwrap();
    std::fs::copy(root.join("tests/ts/map_options.ts"), dir.join("main.ts")).unwrap();
    tsc(&dir, &["main.ts", "node.d.ts"]);
    let r = node_ts(&dir, &["main.ts"]);
    assert!(r.status.success(), "TypeScript map tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// OCaml's integer modes (tests/ocaml/ints.polypact): with the default 63-bit `int`, parse_int and
/// every operator report a result that does not fit as an error; with `int=int64` the values are
/// the 64-bit ones of the other targets.
#[test]
fn ocaml_ints() {
    if !have("ocaml") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(root.join("tests/ocaml/ints.polypact")).unwrap();
    for (mode, int64) in [("int", false), ("int64", true)] {
        let dir = polypact::files::temp_dir(&format!("polypact-ml-{}-ints-{}", std::process::id(), mode)).unwrap();
        let ml = polypact::compile_ocaml_with("tests/ocaml/ints.polypact", &src, polypact::backend::ocaml::OcamlOptions { int64, ..Default::default() })
            .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        std::fs::write(dir.join(&ml.path), &ml.contents).unwrap();
        std::fs::copy(root.join("tests/ocaml/ints_test.ml"), dir.join("main.ml")).unwrap();
        let r = Command::new("ocamlopt")
            .args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "ints.ml", "main.ml", "-o", "t"])
            .current_dir(&dir)
            .run();
        assert!(r.status.success(), "ocamlopt failed:\n{}", String::from_utf8_lossy(&r.stderr));
        let r = Command::new(dir.join("t")).current_dir(&dir).run();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let expected = std::fs::read_to_string(root.join(format!("tests/ocaml/ints.{}.expected", mode))).unwrap();
        assert_eq!(String::from_utf8(r.stdout).unwrap(), expected, "OCaml ints, int={}", mode);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Values in types written by hand, by a table (`polypact build --types`)
#[test]
fn ocaml_host_types() {
    if !have("ocaml") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ocaml");
    let dir = polypact::files::temp_dir(&format!("polypact-ml-{}-host", std::process::id())).unwrap();
    let r = Command::new(env!("CARGO_BIN_EXE_polypact"))
        .args(["build", "host.polypact", "--target", "ocaml", "--types", "host.types", "-o"])
        .arg(&dir)
        .current_dir(&root)
        .run();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    for (from, to) in [("host_ast.ml", "host_ast.ml"), ("host_test.ml", "main.ml")] {
        std::fs::copy(root.join(from), dir.join(to)).unwrap();
    }
    let r = Command::new("ocamlopt")
        .args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "host_ast.ml", "host.ml", "main.ml", "-o", "t"])
        .current_dir(&dir)
        .run();
    assert!(r.status.success(), "ocamlopt failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).run();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let out = String::from_utf8(r.stdout).unwrap();
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(root.join("host.expected"), &out).unwrap();
    }
    assert_eq!(out, std::fs::read_to_string(root.join("host.expected")).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compile the C files and run the program in `dir`, with sanitizers when available.
fn run_c(dir: &Path, files: &[&str]) {
    let san: &[&str] = if have("c-sanitizers") { &SANITIZE } else { &[] };
    let r = Command::new("gcc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-g", "-o", "t"])
        .args(san)
        .args(files)
        .arg("-lm")
        .current_dir(dir)
        .run();
    assert!(r.status.success(), "gcc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(dir).run();
    assert!(r.status.success(), "C tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
}

/// Build the C parser of `spec` in a new directory with `main` as `main.c`, and run it there.
fn c_test(spec: &str, main: &str) {
    if !have("c") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stem = Path::new(main).file_stem().unwrap().to_str().unwrap();
    let dir = polypact::files::temp_dir(&format!("polypact-c-{}-{}", std::process::id(), stem)).unwrap();
    let src = std::fs::read_to_string(root.join(spec)).unwrap();
    let files = polypact::compile_c(spec, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
    c_test("examples/calc/calc.polypact", "tests/c/calc_api.c");
}

/// The header can be included in C++, whatever the names of the spec.
#[test]
fn c_header_in_cpp() {
    if !have("cpp") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polypact-c-{}-header_in_cpp", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for spec in ["tests/cross/reserved.polypact", "examples/c/c.polypact"] {
        let src = std::fs::read_to_string(root.join(spec)).unwrap();
        for f in polypact::compile_c(&root.join(spec).to_string_lossy(), &src).unwrap_or_else(|e| panic!("{}", e.join("\n"))) {
            std::fs::write(dir.join(&f.path), &f.contents).unwrap();
            if f.path.ends_with(".h") {
                std::fs::write(dir.join("main.cpp"), format!("#include \"{}\"\n", f.path)).unwrap();
            }
        }
        let r = Command::new("g++").args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only", "main.cpp"]).current_dir(&dir).run();
        assert!(r.status.success(), "{}:\n{}", spec, String::from_utf8_lossy(&r.stderr));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The lifetime rule in C: AddressSanitizer reports a value read after its arena was reset or freed.
#[test]
fn c_misuse() {
    if !have("c") || !have("c-sanitizers") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polypact-c-{}-calc_misuse", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    for f in polypact::compile_c("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n"))) {
        std::fs::write(dir.join(&f.path), &f.contents).unwrap();
    }
    std::fs::copy(root.join("tests/c/calc_misuse.c"), dir.join("main.c")).unwrap();
    let args = ["-std=c11", "-Wall", "-Wextra", "-Werror", "-g", "-fsanitize=address", "main.c", "calc.c", "-o", "t"];
    let r = Command::new("gcc").args(args).current_dir(&dir).run();
    assert!(r.status.success(), "gcc failed:\n{}", String::from_utf8_lossy(&r.stderr));
    for (how, error) in [("reset", "use-after-poison"), ("free", "use-after-free")] {
        let r = Command::new(dir.join("t")).arg(how).current_dir(&dir).output().unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(!r.status.success() && err.contains(error), "use after {} not caught:\n{}", how, err);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `[x, ..xs]` in C: what shares a buffer does not change, and memory stays linear.
#[test]
fn c_prepend() {
    c_test("tests/c/prepend.polypact", "tests/c/prepend.c");
}

/// A failed allocation in C aborts, wherever it happens, also in the search for repairs.
#[test]
fn c_out_of_memory() {
    c_test("tests/cross/repair.polypact", "tests/c/out_of_memory.c");
}

/// Inputs made to take much time or memory do not.
#[test]
fn c_hostile() {
    c_test("tests/c/hostile.polypact", "tests/c/hostile.c");
}

#[test]
fn cross_pact() {
    run_spec(&Spec {
        path: "tests/cross/pact.polypact",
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
    run_spec(&Spec {
        path: "tests/cross/pact_glr.polypact",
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
    if !have("java") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-java-{}-calc", std::process::id())).unwrap();
    std::fs::create_dir_all(dir.join("calc")).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    let jf = polypact::compile_java("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&jf.path), &jf.contents).unwrap();
    std::fs::copy(root.join("tests/java/CalcApi.java"), dir.join("CalcApi.java")).unwrap();
    let r = Command::new("javac").args(["-Xlint:all", "-Werror", "-d", "classes", "CalcApi.java", &jf.path]).current_dir(&dir).run();
    assert!(r.status.success(), "javac failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
    let r = Command::new("java").args(["-cp", "classes", "CalcApi"]).current_dir(&dir).run();
    assert!(r.status.success(), "Java API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compile and run a program `Main` that uses the parser for a spec
fn java_test(name: &str, spec: &str, main: &str) {
    if !have("java") {
        return;
    }
    let dir = polypact::files::temp_dir(&format!("polypact-java-{}-{}", std::process::id(), name)).unwrap();
    let jf = polypact::compile_java("test.polypact", spec).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::create_dir_all(dir.join(&jf.path).parent().unwrap()).unwrap();
    std::fs::write(dir.join(&jf.path), &jf.contents).unwrap();
    std::fs::write(dir.join("Main.java"), main).unwrap();
    let r = Command::new("javac").args(["-Xlint:all", "-Werror", "-d", "classes", "Main.java", &jf.path]).current_dir(&dir).run();
    assert!(r.status.success(), "javac failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
    let r = Command::new("java").args(["-cp", "classes", "Main"]).current_dir(&dir).run();
    assert!(r.status.success(), "{}:\n{}{}", name, String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same as `go_token_kinds`, in Java
#[test]
fn java_token_kinds() {
    let test = r#"import java.util.ArrayList;
import java.util.List;
import kinds.Kinds;
import kinds.Kinds.*;

public class Main {
    static void check(String want, Object got) {
        if (!want.equals(String.valueOf(got))) {
            throw new IllegalStateException(got + ", not " + want);
        }
    }

    public static void main(String[] args) {
        int count = 0;
        for (var f : Kinds.class.getFields()) {
            count += f.getName().startsWith("TOK_") ? 1 : 0;
        }
        for (int kind : new int[] {Integer.MIN_VALUE, -65535, -1, count, 0x7fff, 0xffff, 0x10000, 0x10001, Integer.MAX_VALUE}) {
            for (int at = 0; at < 4; at++) {
                List<Token> tokens = new ArrayList<>(Kinds.tokenize("1 2, 3"));
                Token old = tokens.get(at);
                tokens.set(at, new Token(kind, old.value(), old.loc(), old.text()));
                String want = old.loc().start() + ": unknown token kind " + kind;
                try {
                    Kinds.parseMainTokens(tokens);
                    check("an error", null);
                } catch (ParseError e) {
                    check(want, e.getMessage());
                }
            }
            // CHECKPOINTS
        }
    }
}
"#;
    let checkpoints = r#"InputNeeded start = Kinds.startMain();
            check("false", start.env().acceptable(kind));
            HandlingError h = (HandlingError) start.offer(new Token(kind, null, Kinds.NO_LOC, ""));
            check("unknown token kind " + kind, h.env().errors().get(0).message());"#;
    java_test("kinds", KINDS, &test.replace("// CHECKPOINTS", checkpoints));
    java_test("kinds_glr", &format!("#[glr]\n{}", KINDS), test);
}

/// The same as `go_values_and_reports`, in Java
#[test]
fn java_values_and_reports() {
    let test = r#"import java.util.ArrayList;
import java.util.List;
import values.Values;
import values.Values.*;

public class Main {
    static void check(Object want, Object got) {
        if (!want.equals(got)) {
            throw new IllegalStateException(got + ", not " + want);
        }
    }

    static ParseError fails(String text, ParseOptions options) {
        try {
            Values.parseMain(text, options);
        } catch (ParseError e) {
            return e;
        }
        throw new IllegalStateException("no error");
    }

    public static void main(String[] args) {
        List<Report> reports = new ArrayList<>();
        ParseOptions options = new ParseOptions().reports(reports);
        check(List.of(1L, 10L, 20L), Values.parseMain("1; 10; 20;", options));
        check(2, reports.size());
        check("big number", reports.get(1).message());

        Levels levels = new Levels();
        levels.set("big", Level.NONE);
        reports.clear();
        Values.parseMain("10;", options.levels(levels));
        check(0, reports.size());
        // The options do not change
        Values.parseMain("10;", options);
        check(1, reports.size());

        Levels strict = new Levels();
        strict.set("VA01", Level.ERROR);
        options = new ParseOptions().levels(strict);
        ParseError e = fails("1; 10; 20;", options);
        check(List.of(1L, 10L, 20L), e.value());
        check(0, e.errors().size());
        check(2, e.diagnostics().size());
        check("1:1: big number (and 1 more error)", e.getMessage());

        e = fails("1; 2 3; 10; 5 6; 7;", options);
        check(true, e.hasValue());
        check(List.of(1L, 0L, 10L, 0L, 7L), e.value());
        check(2, e.errors().size());
        check("1:6: expected \";\" before NUM (and 2 more errors)", e.getMessage());

        e = fails("1; 2 3; 10; 5 6; 7;", options.maxErrors(1));
        check(false, e.hasValue() || e.value() != null);
        check(0, e.diagnostics().size());
        check("1:6: expected \";\" before NUM", e.getMessage());
    }
}
"#;
    java_test("values", VALUES, test);
}

/// Tokens without a value have the value `()`, not null, in options and lists too
#[test]
fn java_units() {
    let spec = "grammar Units
token \"a\"
token \"b\"
token \"c\"
skip / +/
start main
rule main = | x=\"a\"? ys=list(\"b\") z=mark -> (x, ys, z)
rule mark = | \"c\"
";
    let test = r#"import java.util.List;
import java.util.Optional;
import units.Units;
import units.Units.*;

public class Main {
    static void check(String input, Optional<Unit> x, List<Unit> ys) {
        var want = new Tuple3<Optional<Unit>, List<Unit>, Unit>(x, ys, Unit.UNIT);
        var got = Units.parseMain(input);
        if (!want.equals(got)) {
            throw new IllegalStateException(got + ", not " + want);
        }
    }

    public static void main(String[] args) {
        check("c", Optional.empty(), List.of());
        check("a c", Optional.of(Unit.UNIT), List.of());
        check("b b c", Optional.empty(), List.of(Unit.UNIT, Unit.UNIT));
    }
}
"#;
    java_test("units", spec, test);
}

/// Type-check a program with the parser of a spec, and run it
fn ts_test(name: &str, spec: &str, test: &str) {
    if !have("ts") {
        return;
    }
    let dir = polypact::files::temp_dir(&format!("polypact-ts-{}-{}", std::process::id(), name)).unwrap();
    let ts = polypact::compile_ts(&format!("{}.polypact", name), spec).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    std::fs::write(dir.join(&ts.path), &ts.contents).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
    std::fs::write(dir.join("main.ts"), test).unwrap();
    tsc(&dir, &["main.ts"]);
    let r = node_ts(&dir, &["main.ts"]);
    assert!(r.status.success(), "{} failed:\n{}{}", name, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same as `go_token_kinds`, in TypeScript
#[test]
fn ts_token_kinds() {
    let test = r#"import * as m from "./kinds.ts";

function check(want: string, got: string): void {
  if (want !== got) throw new Error(`${got}, not ${want}`);
}

const count = Object.keys(m.TokenKind).length;
for (const kind of [-Infinity, -(2 ** 40), -65535, -1, -0.5, 0.5, count, 0x7fff, 0xffff, 0x10000, 0x10001, 0xffffffff, 2 ** 32, 2 ** 40, NaN]) {
  for (let at = 0; at < 4; at++) {
    const tokens = m.tokenize("1 2, 3");
    const old = tokens[at]!;
    tokens[at] = { ...old, kind };
    const want = `${old.loc.start}: unknown token kind ${kind}`;
    // Read from an array, and from any other source
    for (const source of [() => tokens, () => new Set(tokens)]) {
      let got = "no error";
      try {
        m.parseMainTokens(source());
      } catch (e) {
        if (!(e instanceof m.ParseError)) throw e;
        got = e.message;
        check("1 undefined", `${e.errors.length} ${e.value}`);
      }
      check(want, got);
    }
    check(String(kind), String(tokens[at]!.kind));
  }
  // CHECKPOINTS
}
"#;
    let checkpoints = r#"const start = m.startMain();
  check("false", String(start.env.acceptable(kind)));
  const h = start.offer({ kind, value: null, loc: m.NO_LOC, text: "" });
  check(`unknown token kind ${kind}`, h instanceof m.HandlingError ? h.env.errors[0]!.message : h.kind);"#;
    ts_test("kinds", KINDS, &test.replace("// CHECKPOINTS", checkpoints));
    ts_test("kinds_glr", &format!("#[glr]\n{}", KINDS), test);
}

/// The error of an extern in an inlined rule is at that rule, not at the whole rule reduced
#[test]
fn ts_extern_errors() {
    let spec = "grammar Inlined
extern f(int) -> int
token NUM(int) = /[0-9]+/ -> parse_int($text)
token \"a\"
skip / +/
start main
#[inline]
rule one = | n=NUM -> f(n)
rule main = | \"a\" x=one \"a\" -> x + f(x)
";
    let test = r#"import * as m from "./inlined.ts";

for (const [bad, want] of [[7n, "1:3: no 7"], [8n, "1:1: no 8"]] as const) {
  let got = "no error";
  try {
    m.parseMain("a 7 a", {
      f(x: bigint): bigint {
        if (x === bad) throw new m.ActionError(`no ${x}`);
        return x + 1n;
      },
    });
  } catch (e) {
    got = (e as Error).message;
  }
  if (got !== want) throw new Error(`${got}, not ${want}`);
}
"#;
    ts_test("inlined", spec, test);
}

/// The sanitizer flags for the C++ compiler, if it can link with them
fn cxx_sanitizers() -> &'static [&'static str] {
    if have("cpp-sanitizers") {
        &SANITIZE
    } else {
        &[]
    }
}

/// C++-specific API tests against the generated calc parser, built with the sanitizers.
#[test]
fn cpp_calc_api() {
    if !have("cpp") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-cpp-{}-calc", std::process::id())).unwrap();
    let src = std::fs::read_to_string(root.join("examples/calc/calc.polypact")).unwrap();
    let files = polypact::compile_cpp("examples/calc/calc.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for f in &files {
        std::fs::write(dir.join(&f.path), &f.contents).unwrap();
    }
    std::fs::copy(root.join("tests/cpp/calc_api.cpp"), dir.join("main.cpp")).unwrap();
    let flags = ["-std=c++17", "-Wall", "-Wextra", "-Werror", "-g", "-pthread"];
    let r = Command::new(cxx()).args(flags).args(cxx_sanitizers()).args(["main.cpp", "calc.cpp", "-o", "t"]).current_dir(&dir).run();
    assert!(r.status.success(), "g++ failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).run();
    assert!(r.status.success(), "C++ API tests failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    // Without exceptions, the parse functions still work (the throwing variants are left out)
    let r = Command::new(cxx()).args(["-std=c++17", "-Wall", "-Wextra", "-Werror", "-fno-exceptions", "-c", "calc.cpp", "-o", "calc.o"]).current_dir(&dir).run();
    assert!(r.status.success(), "g++ -fno-exceptions failed:\n{}", String::from_utf8_lossy(&r.stderr));
    // The lifetime rule: AddressSanitizer reports a value read after its arena was reset or
    // destroyed (tests/cpp/calc_misuse.cpp)
    let san = cxx_sanitizers();
    if !san.is_empty() {
        std::fs::copy(root.join("tests/cpp/calc_misuse.cpp"), dir.join("misuse.cpp")).unwrap();
        let r = Command::new(cxx()).args(flags).args(san).args(["misuse.cpp", "calc.cpp", "-o", "misuse"]).current_dir(&dir).run();
        assert!(r.status.success(), "g++ failed:\n{}", String::from_utf8_lossy(&r.stderr));
        for how in ["reset", "destroy"] {
            let r = Command::new(dir.join("misuse")).arg(how).current_dir(&dir).run();
            let err = String::from_utf8_lossy(&r.stderr);
            assert!(!r.status.success() && err.contains("ERROR: AddressSanitizer"), "use after {} not caught:\n{}", how, err);
            assert!(err.contains(if how == "reset" { "use-after-poison" } else { "use-after-free" }), "use after {}:\n{}", how, err);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keys chosen to collide do not make maps slow in C++.
#[test]
fn cpp_hostile() {
    if !have("cpp") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("polypact-cpp-{}-hostile", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::fs::read_to_string(root.join("tests/c/hostile.polypact")).unwrap();
    for f in polypact::compile_cpp("tests/c/hostile.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n"))) {
        std::fs::write(dir.join(&f.path), &f.contents).unwrap();
    }
    std::fs::copy(root.join("tests/cpp/hostile.cpp"), dir.join("main.cpp")).unwrap();
    let flags = ["-std=c++17", "-Wall", "-Wextra", "-Werror", "-g"];
    let r = Command::new(cxx()).args(flags).args(cxx_sanitizers()).args(["main.cpp", "hostile.cpp", "-o", "t"]).current_dir(&dir).run();
    assert!(r.status.success(), "g++ failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let r = Command::new(dir.join("t")).current_dir(&dir).run();
    assert!(r.status.success(), "C++ tests failed:\n{}", String::from_utf8_lossy(&r.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `check_<rule>` (`Check<Rule>`, `<prefix>check_<rule>`, ...): a start rule's `#[check]` function
/// on a value, with the declared levels and with others (`Levels`, set by code and by name), the
/// table of the diagnostics, and a strict parse with those levels, in every language
/// (tests/cross/funs.polypact).
#[test]
fn check_api() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = polypact::files::temp_dir(&format!("polypact-api-{}-funs", std::process::id())).unwrap();
    let path = "tests/cross/funs.polypact";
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
        let r = cmd.run();
        assert!(r.status.success(), "{} failed:\n{}{}", what, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).unwrap()
    };

    if have("python") {
        let py = polypact::compile_python(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
try:
    raise AssertionError(m.parse_prog(INPUT))
except m.ParseError as e:
    v = e.value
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
    }

    if have("go") {
        let go = polypact::compile_go(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
	v, _ := m.ParseProg(input, nil)
	show(m.CheckProg(v, nil))
	lv := &m.Levels{{}}
	if !lv.Set("FN01", m.LevelWarning) || !lv.Set("lucky", m.LevelNone) || !lv.Set("zero", m.LevelError) || lv.Set("FN09", m.LevelNone) || len(m.Diagnostics) != 3 {{
		panic("Levels.Set")
	}}
	show(m.CheckProg(v, lv))
	if _, err := m.ParseProg(input, &m.ParseOptions{{Levels: *lv}}); err != nil {{
		fmt.Println("strict", err)
	}}
}}
"#,
            input
        );
        std::fs::write(dir.join("go/main.go"), driver).unwrap();
        assert_eq!(run(Command::new("go").args(["run", "."]).current_dir(dir.join("go")), "go"), expected, "Go");
    }

    if have("rust") {
        let rs = polypact::compile_rust(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
    let arena = funs::Arena::new();
    let v = funs::parse_prog(&arena, input).value.unwrap();
    let used = arena.allocated_bytes();
    let reports = funs::check_prog(&arena, v, &funs::Levels::default());
    show(&reports);
    // What the check made is not in the arena, only what the reports refer to
    let kept = arena.allocated_bytes() - used;
    assert!(kept <= reports.len() * std::mem::size_of::<funs::DiagnosticNode>(), "the check left {{}} bytes", kept);
    // The value and its reports, without a lifetime
    let r = funs::Owned::<&[funs::Out]>::new_parsed(|a| funs::parse_prog(a, input));
    let kept: Vec<_> = r.diagnostics.iter().map(|d| d.diagnostic.clone()).collect();
    drop(r);
    for (k, d) in kept.iter().zip(&reports) {{
        assert_eq!(k.as_ref().map(|k| k.get()), d.diagnostic);
    }}
    let mut lv = funs::Levels::default();
    assert!(lv.set("FN01", funs::Level::Warning) && lv.set("lucky", funs::Level::None) && lv.set("zero", funs::Level::Error));
    assert!(!lv.set("FN09", funs::Level::None) && funs::DIAGNOSTICS.len() == 3);
    show(&funs::check_prog(&arena, v, &lv));
    if let Err(e) = (funs::ParseOptions {{ levels: lv, ..Default::default() }}).parse_prog(&arena, input).into_result() {{
        println!("strict {{}}", e);
    }}
}}
"#,
            input
        );
        std::fs::write(dir.join("main.rs"), driver).unwrap();
        run(Command::new("rustc").args(["--edition", "2021", "-D", "warnings", "main.rs", "-o", "rs_api"]).current_dir(&dir), "rustc");
        assert_eq!(run(&mut Command::new(dir.join("rs_api")), "rust"), expected, "Rust");
    }

    if have("c") {
        let files = polypact::compile_c(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
        printf("%s %d:%d %s %s %s\n", funs_level_name(r->level), (int)r->loc.start.line, (int)r->loc.start.col, code, name, r->message.ptr);
    }}
}}

int main(void) {{
    FunsArena *a = funs_arena_new();
    const char *src = {:?};
    FunsList_out v;
    if (funs_parse_prog(a, src, strlen(src), NULL, &v, NULL)) abort();
    show(funs_check_prog(a, v, NULL));
    FunsLevels lv = {{0}};
    if (!funs_levels_set(&lv, "FN01", FUNS_LEVEL_WARNING) || !funs_levels_set(&lv, "lucky", FUNS_LEVEL_NONE) || !funs_levels_set(&lv, "zero", FUNS_LEVEL_ERROR) || funs_levels_set(&lv, "FN09", FUNS_LEVEL_NONE)) abort();
    if (sizeof funs_diagnostics / sizeof funs_diagnostics[0] != 3) abort();
    show(funs_check_prog(a, v, &lv));
    FunsParseOptions o = {{0}};
    o.levels = lv;
    FunsParseError e;
    if (!funs_parse_prog(a, src, strlen(src), &o, NULL, &e)) printf("strict %s\n", funs_parse_error_string(a, &e));
    /* A successful parse may have reports; a repair gives a value beside the errors */
    if (funs_levels_set(&o.levels, "zero", FUNS_LEVEL_WARNING), !funs_parse_prog(a, src, strlen(src), &o, &v, &e)) abort();
    if (!e.has_value || e.errors.len || e.diagnostics.len != 3 || *funs_parse_error_string(a, &e)) abort();
    if (funs_parse_prog(a, "mirror <13 7", 12, NULL, &v, &e) || !e.has_value || e.errors.len != 1 || e.diagnostics.len != 2) abort();
    const char *message = funs_parse_error_string(a, &e);
    if (!strstr(message, " (repaired by inserting \">\") (and 1 more error)") || strncmp(message, "1:13: ", 6) != 0) abort();
    if (funs_check_prog(a, v, &lv).len != 1) abort();
    o.max_errors = 1;
    if (funs_parse_prog(a, "mirror <13 7", 12, &o, &v, &e) || e.has_value || e.errors.len != 1) abort();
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
    if have("ocaml") {
        let ml = polypact::compile_ocaml(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
  let reports = ref [] in
  (* The value beside the errors that the check found *)
  let v = match parse_prog ~reports input with v -> v | exception Parse_error {{ value = Some (`Prog v); errors = []; _ }} -> v in
  show !reports;
  assert (check_prog v = !reports);
  let set n l lv = match levels_set n l lv with Some lv -> lv | None -> failwith "levels_set" in
  let lv = default_levels |> set "FN01" Level.Warning |> set "lucky" Level.None |> set "zero" Level.Error in
  assert (levels_set "FN09" Level.None lv = None && Array.length diagnostics = 3);
  show (check_prog ~levels:lv v);
  (match parse_prog ~levels:lv input with
   | _ -> ()
   | exception Parse_error e -> print_endline ("strict " ^ string_of_parse_error e));
  (* The reports of a parse that succeeds *)
  reports := [];
  let lv = set "zero" Level.Warning lv in
  assert (to_sexp_prog (parse_prog ~levels:lv ~reports input) = to_sexp_prog v && List.length !reports = 3)
"#,
            input
        );
        std::fs::write(dir.join("ocaml/main.ml"), driver).unwrap();
        run(Command::new("ocamlopt").args(["-w", "+a-4-9-40-41-42-44-45-70", "-warn-error", "+a", "funs.ml", "main.ml", "-o", "ml_api"]).current_dir(dir.join("ocaml")), "ocamlopt");
        assert_eq!(run(&mut Command::new(dir.join("ocaml/ml_api")), "ocaml"), expected, "OCaml");
    }
    if have("ts") {
        let ts = polypact::compile_ts(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
const reports: m.Report<m.Diagnostic>[] = [];
let v: ReturnType<typeof m.parseProg> = [];
try {{
  m.parseProg(input, {{ reports }});
}} catch (e) {{
  // The value beside the errors that the check found
  if (!(e instanceof m.ParseError) || e.errors.length > 0) throw e;
  v = e.value as typeof v;
}}
show(reports);
if (m.checkProg(v).length !== reports.length) throw new Error("checkProg");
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
// The reports of a parse that succeeds
reports.length = 0;
lv.set("zero", "warning");
if (m.toSexpProg(m.parseProg(input, {{ levels: lv, reports }})) !== m.toSexpProg(v) || reports.length !== 3) throw new Error("reports");
"#,
            input
        );
        std::fs::write(tdir.join("api.ts"), driver).unwrap();
        tsc(&tdir, &["api.ts", "node.d.ts"]);
        assert_eq!(run(Command::new("node").args(["--experimental-strip-types", "--no-warnings", "api.ts"]).current_dir(&tdir), "node"), expected, "TypeScript");
    }
    if have("java") {
        let jf = polypact::compile_java(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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

    @SuppressWarnings("unchecked")
    static List<Out> value(String input) {{
        try {{
            return Funs.parseProg(input);
        }} catch (ParseError e) {{
            return (List<Out>) e.value();
        }}
    }}

    public static void main(String[] args) {{
        String input = {:?};
        List<Out> v = value(input);
        show(Funs.checkProg(v));
        Levels lv = new Levels();
        if (!lv.set("FN01", Level.WARNING) || !lv.set("lucky", Level.NONE) || !lv.set("zero", Level.ERROR) || lv.set("FN09", Level.NONE) || Funs.DIAGNOSTICS.size() != 3) {{
            throw new AssertionError("Levels.set");
        }}
        show(Funs.checkProg(v, lv));
        try {{
            Funs.parseProg(input, new ParseOptions().levels(lv));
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
        let r = Command::new("javac").args(["-Xlint:all", "-Werror", "-d", "classes", "Api.java", &jf.path]).current_dir(&jdir).run();
        assert!(r.status.success(), "javac failed:\n{}{}", String::from_utf8_lossy(&r.stdout), java_stderr(&r.stderr));
        assert_eq!(run(Command::new("java").args(["-cp", "classes", "Api"]).current_dir(&jdir), "java"), expected, "Java");
    }
    if have("cpp") {
        let files = polypact::compile_cpp(path, &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
    auto r = funs::parse_prog(arena, src);
    show(funs::check_prog(arena, *r.value));
    funs::Levels lv;
    if (!lv.set("FN01", funs::Level::Warning) || !lv.set("lucky", funs::Level::None) || !lv.set("zero", funs::Level::Error) || lv.set("FN09", funs::Level::None)) std::abort();
    if (sizeof funs::DIAGNOSTICS / sizeof funs::DIAGNOSTICS[0] != 3) std::abort();
    show(funs::check_prog(arena, *r.value, lv));
    funs::ParseOptions o;
    o.levels = lv;
    auto s = funs::parse_prog(arena, src, o).into_result();
    if (!s) std::cout << "strict " << s.error() << "\n";
    if (s || !s.error().errors.empty() || s.error().diagnostics.size() != 3) std::abort();
    const funs::Report<funs::DiagnosticInfo>& first = s.error().diagnostics[0];
    if (!first.diagnostic || std::string(first.diagnostic->name) != "unlucky" || first.level != funs::Level::Warning) std::abort();
    // A successful parse may have reports; a repair gives a value beside the errors
    o.levels.set("zero", funs::Level::Warning);
    r = funs::parse_prog(arena, src, o);
    if (!r.ok() || r.diagnostics.size() != 3 || !r.into_result()) std::abort();
    r = funs::parse_prog(arena, "mirror <13 7");
    if (r.ok() || !r.value || r.errors.size() != 1 || r.diagnostics.size() != 2) std::abort();
    const std::string message = r.into_result().error().what();
    if (message.compare(0, 6, "1:13: ") != 0 || message.find(" (repaired by inserting \">\") (and 1 more error)") == std::string::npos) std::abort();
    o.max_errors = 1;
    r = funs::parse_prog(arena, "mirror <13 7", o);
    if (r.value || r.errors.size() != 1) std::abort();
    return 0;
}}
"#,
            input
        );
        std::fs::write(dir.join("main.cpp"), driver).unwrap();
        run(
            Command::new(cxx()).args(["-std=c++17", "-Wall", "-Wextra", "-Werror"]).args(cxx_sanitizers()).args(["main.cpp", "funs.cpp", "-o", "cpp_api"]).current_dir(&dir),
            "g++",
        );
        assert_eq!(run(&mut Command::new(dir.join("cpp_api")), "c++"), expected, "C++");
    }
    // The interpreter, as `polypact run` uses it
    {
        use polypact::interp::{Interp, Level};
        let out = polypact::check(path, &src);
        let (g, v) = out.grammar.unwrap();
        let it = Interp::new(out.checked.unwrap(), g, v);
        let show = |rs: &[polypact::interp::Report], out: &mut String| {
            for r in rs {
                let code = it.code(r).unwrap_or("-");
                let _ = writeln!(out, "{} {} {}", r.level, r.loc.start, code);
            }
        };
        let v = it.parse(0, "prog", input, 0).unwrap().value.unwrap();
        let mut got = String::new();
        show(&it.check("prog", &v), &mut got);
        it.set_level("FN01", Level::Warning).unwrap();
        it.set_level("lucky", Level::None).unwrap();
        it.set_level("zero", Level::Error).unwrap();
        assert!(it.set_level("FN09", Level::None).is_err());
        show(&it.check("prog", &v), &mut got);
        let want: String = expected.lines().filter(|l| !l.starts_with("strict")).map(|l| l.split(' ').take(3).collect::<Vec<_>>().join(" ") + "\n").collect();
        assert_eq!(got, want, "interpreter");
        let e = it.parse(0, "prog", input, 1).unwrap().into_result().unwrap_err();
        assert_eq!(format!("strict {}: {}\n", e.loc.start, e.message), expected.lines().last().unwrap().to_string() + "\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The C parsing loop grows its stack when an empty production is reduced on a full stack (it
/// wrote past the end): nested parentheses, each with an empty rule after `(`, built with sanitizers
/// when available.
#[test]
fn c_empty_reduction_on_full_stack() {
    if !have("c") {
        return;
    }
    let dir = polypact::files::temp_dir(&format!("polypact-c-{}-nest", std::process::id())).unwrap();
    let src = "grammar Nest\n\ntoken \"(\" \")\" \"x\"\n\nstart e\n\nrule e =\n  | \"(\" mark inner=e \")\" -> inner + 1\n  | \"x\" -> 0\n\nrule mark =\n  | -> 0\n";
    let files = polypact::compile_c("nest.polypact", src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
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
        if (!nest_parse_e(a, s, 2 * depth + 1, NULL, &v, NULL) || v != (int64_t)depth) {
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
    run_c(&dir, &["main.c", "nest.c"]);
    let _ = std::fs::remove_dir_all(&dir);
}
