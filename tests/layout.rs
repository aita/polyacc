//! The table layout of the backends (src/backend/layout.rs): it must decode to exactly the tables it
//! was made from, also in the wide formats and in the forms that Java, TypeScript and Python get. The
//! runtimes' own decoders run here on a grammar that needs the wide formats, and on all others in
//! tests/cross.rs.

use polypact::backend::layout::{conversions, lex_layout, parse_layout, Cells, LexLayout, Nums, ParseLayout, Rows, Sections, Special};
use polypact::backend::{action_code, error_info};
use polypact::elab::contexts::Step;
use polypact::elab::{Checked, LexTarget};
use polypact::grammar::errors::Category;
use polypact::grammar::{Grammar, Variants, FIRST_TOKEN};
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

mod common;

/// The entry of a row, as the runtimes look it up: the biased code
fn cell(c: &Cells, base: u64, col: usize) -> Option<i64> {
    let x = c.cells[base as usize + col];
    (x & ((1 << c.bits) - 1) == col as u64).then_some((x >> c.bits) as i64)
}

fn check_parse(name: &str, c: &Checked, g: &Grammar, v: &Variants, l: &ParseLayout) {
    let bias = |c: &Cells| 1i64 << (c.bits - 1);
    for (i, (rg, t)) in v.tables.iter().enumerate() {
        let st = &l.configs[i];
        let ei = error_info(c, rg, t);
        for s in 0..t.states.len() {
            for k in 0..g.terminals.len() {
                let got = cell(&l.act, st.act_base.values[s], k).map(|x| if x == 0 { -(st.act_default.values[s] as i64) - 2 } else { x - bias(&l.act) });
                assert_eq!(got, t.action[s].get(&k).map(action_code), "{}: table {}, state {}, terminal {}", name, i, s, k);
            }
            for n in 0..g.nonterms.len() {
                let got = cell(&l.goto, st.goto_base.values[s], n).map(|x| x - bias(&l.goto));
                assert_eq!(got, t.goto[s].get(&n).map(|&x| x as i64), "{}: table {}, state {}, nonterminal {}", name, i, s, n);
            }
            let k = st.kernel.values[s] as usize;
            let items = &l.kernel_items.values[2 * l.kernel_off.values[k] as usize..2 * l.kernel_off.values[k + 1] as usize];
            let items: Vec<(usize, usize)> = items.chunks(2).map(|x| (x[0] as usize, x[1] as usize)).collect();
            assert_eq!(items, t.states[s].kernel, "{}: table {}, state {}", name, i, s);
            let e = &l.errors[st.error.values[s] as usize];
            let cat = |i: usize| l.cats.values[i] as usize;
            let category = |c: usize| Category { name: l.cat_names[cat(c)].clone(), terminals: (0..cat(c + 1)).map(|j| cat(c + 2 + j)).collect() };
            let expects: Vec<Category> = (1..=cat(e.expects)).map(|i| category(cat(e.expects + i))).collect();
            assert_eq!(
                (expects, &e.ctx, e.bracket),
                (ei.expects[s].iter().map(|&x| ei.categories[x].clone()).collect(), &ei.ctx[s], ei.bracket[s]),
                "{}: table {}, state {}",
                name,
                i,
                s
            );
        }
    }
}

/// The cells as two arrays, which Java and TypeScript use, and the rows without the packing, which
/// Python uses
fn check_forms(name: &str, g: &Grammar, v: &Variants, l: &ParseLayout) {
    let default = -(g.prods.len() as i64) - 2;
    let (act_cols, act_codes) = (l.act.columns(g.terminals.len()), l.act.codes(default));
    let (goto_cols, goto_codes) = (l.goto.columns(g.nonterms.len()), l.goto.codes(default));
    let (act_rows, act_row) = l.act_rows(g);
    let (goto_rows, goto_row) = l.goto_rows(g);
    let range = |ptr: &[usize], r: u64| ptr[r as usize]..ptr[r as usize + 1];
    for (i, (_, t)) in v.tables.iter().enumerate() {
        let st = &l.configs[i];
        for s in 0..t.states.len() {
            let reduce = -(st.act_default.values[s] as i64) - 2;
            let action: Vec<(usize, i64)> = t.action[s].iter().map(|(&k, a)| (k, action_code(a))).collect();
            let goto: Vec<(usize, i64)> = t.goto[s].iter().map(|(&n, &x)| (n, x as i64)).collect();
            let cells = |cols: &Nums, codes: &[i64], base: u64, width: usize| -> Vec<(usize, i64)> {
                let found = (0..width).filter(|&k| cols.values[base as usize + k] == k as u64).map(|k| (k, codes[base as usize + k]));
                found.map(|(k, x)| (k, if x == default { reduce } else { x })).collect()
            };
            assert_eq!(cells(&act_cols, &act_codes, st.act_base.values[s], g.terminals.len()), action, "{}: table {}, state {}", name, i, s);
            assert_eq!(cells(&goto_cols, &goto_codes, st.goto_base.values[s], g.nonterms.len()), goto, "{}: table {}, state {}", name, i, s);
            let sparse = |rows: &Rows, r: u64| -> Vec<(usize, i64)> {
                let mut row: Vec<(usize, i64)> = rows.defaults[range(&rows.default_ptr, r)].iter().map(|&k| (k, reduce)).collect();
                row.extend(range(&rows.ptr, r).map(|j| (rows.columns[j], rows.codes[j])));
                row.sort();
                row
            };
            assert_eq!(sparse(&act_rows, act_row[i].values[s]), action, "{}: table {}, state {}", name, i, s);
            assert_eq!(sparse(&goto_rows, goto_row[i].values[s]), goto, "{}: table {}, state {}", name, i, s);
        }
    }
}

#[test]
fn sections() {
    let mut s = Sections::default();
    s.nums(&Nums::of([1, 255]));
    s.nums(&Nums::of([256]));
    s.nums(&Nums::of([65536]));
    s.signed([-128, 127]);
    s.signed([128]);
    s.signed([-32769]);
    s.signed([]);
    let want: &[u8] = &[
        2 << 3, 0, 0, 0, 1, 255, 0, 0, // 8 bits
        1 << 3 | 1, 0, 0, 0, 0, 1, 0, 0, // 16 bits
        1 << 3 | 2, 0, 0, 0, 0, 0, 1, 0, // 32 bits
        2 << 3 | 4, 0, 0, 0, 128, 127, 0, 0,
        1 << 3 | 5, 0, 0, 0, 128, 0, 0, 0,
        1 << 3 | 6, 0, 0, 0, 0xFF, 0x7F, 0xFF, 0xFF,
        4, 0, 0, 0,
    ];
    assert_eq!(s.bytes(), want);
    let mut s = Sections::without_bytes();
    s.nums(&Nums::of([1, 255]));
    s.signed([-1]);
    assert_eq!(s.bytes(), &[2 << 3 | 1, 0, 0, 0, 1, 0, 255, 0, 1 << 3 | 5, 0, 0, 0, 255, 255, 0, 0]);
}

/// Walk each lexer and the merged one together over every byte
fn check_lexers(name: &str, c: &Checked, l: &LexLayout) {
    for (i, lexer) in c.lexers.iter().enumerate() {
        let d = &lexer.dfa;
        let mut seen: HashSet<(usize, usize)> = HashSet::new();
        assert_eq!(l.starts[i], l.context_starts[i][0]);
        // The start states of the contexts, which are dead where they do not exist
        let mut work: Vec<(usize, usize)> = Vec::new();
        for (&a, &b) in lexer.starts.iter().zip(&l.context_starts[i]) {
            assert_eq!(a.is_none(), b == 0, "{}: lexer {}", name, i);
            work.extend(a.map(|a| (a, b)));
        }
        while let Some((a, b)) = work.pop() {
            if !seen.insert((a, b)) {
                continue;
            }
            let accept = l.accept.values[b] as usize;
            match d.accept[a] {
                None => assert_eq!(accept, 0, "{}: lexer {}, state {}", name, i, a),
                Some(p) => {
                    let decl = &c.lex[lexer.decls[p]];
                    let kind = match lexer.targets[p] {
                        LexTarget::Skip(None) => 1,
                        LexTarget::Skip(Some(k)) => FIRST_TOKEN + c.tokens.len() + k,
                        LexTarget::Token(k) => k + FIRST_TOKEN,
                    };
                    let s = if accept >= l.special_from { l.special[accept - l.special_from] } else { Special { kind: accept, convert: accept, step: 0 } };
                    let step = match decl.step {
                        Step::Stay => 0,
                        Step::Leave => 1,
                        Step::Enter(x) => x + 2,
                    };
                    assert_eq!((s.kind, s.step), (kind, step), "{}: lexer {}, state {}", name, i, a);
                    if let LexTarget::Token(_) = lexer.targets[p] {
                        let convert = conversions(c).into_iter().find(|x| x.0 == s.convert).map(|x| x.2);
                        assert_eq!(convert, decl.convert, "{}: lexer {}, state {}", name, i, a);
                    }
                }
            }
            for byte in 0..256 {
                let to = l.trans.values[b * l.num_classes + l.class.values[byte] as usize] as usize;
                match d.trans[a][d.byte_class[byte] as usize] {
                    None => assert_eq!(to, 0, "{}: lexer {}, state {}, byte {}", name, i, a, byte),
                    Some(t) => {
                        assert_ne!(to, 0, "{}: lexer {}, state {}, byte {}", name, i, a, byte);
                        work.push((t as usize, to));
                    }
                }
            }
        }
    }
}

fn specs() -> Vec<PathBuf> {
    common::specs(&["examples/calc", "examples/c", "examples/cpp17", "tests/cross", "tests/python"])
}

#[test]
fn layouts_decode_to_the_tables() {
    let mut n = 0;
    for p in specs() {
        let name = p.display().to_string();
        let o = polypact::check(&name, &std::fs::read_to_string(&p).unwrap());
        let (Some(c), Some((g, v))) = (o.checked, o.grammar) else { continue };
        n += 1;
        let mut l = parse_layout(&c, &g, &v);
        assert_eq!((l.act.bits, l.goto.bits), (16, 16), "{}", name);
        check_parse(&name, &c, &g, &v, &l);
        check_forms(&name, &g, &v, &l);
        l.widen();
        assert_eq!((l.act.bits, l.goto.bits), (32, 32), "{}", name);
        check_parse(&name, &c, &g, &v, &l);
        check_forms(&name, &g, &v, &l);
        if !c.lexers.is_empty() {
            check_lexers(&name, &c, &lex_layout(&c, None));
        }
    }
    assert!(n > 10, "only {} specs", n);
}

/// A grammar with more than 32767 states, whose actions and gotos do not fit in 16 bits:
/// 361 alternatives `a b x x x ... t` with different first two tokens. Returns the source.
fn wide_spec() -> String {
    let letters: Vec<String> = ('a'..='s').map(|c| format!("\"{}\"", c)).collect();
    let mut s = format!("grammar Wide\n\ntoken {} \"x\"\ntoken N(int) = /[0-9]+/ -> parse_int($text)\nskip / +/\n\nstart s\n\nrule s =\n", letters.join(" "));
    for (i, (a, b)) in letters.iter().flat_map(|a| letters.iter().map(move |b| (a, b))).enumerate() {
        s.push_str(&format!("  | {} {} {}n=t -> {} + n\n", a, b, "\"x\" ".repeat(WIDE_XS), 10 * i));
    }
    s.push_str("\nrule t = n=N -> n\n");
    s
}

const WIDE_XS: usize = 95;

const WIDE_C: &str = r#"#include "wide.h"
#include <inttypes.h>
#include <stdio.h>
#include <string.h>
int main(int argc, char **argv) {
    for (int i = 1; i < argc; i++) {
        WideArena *a = wide_arena_new();
        int64_t v;
        WideParseError e;
        if (wide_parse_s(a, argv[i], strlen(argv[i]), NULL, &v, &e)) printf("%" PRId64 "\n", v);
        else printf("%s\n", wide_parse_error_string(a, &e));
        wide_arena_free(a);
    }
    return 0;
}
"#;

const WIDE_CPP: &str = r#"#include "wide.hpp"
#include <cstdio>
int main(int argc, char** argv) {
    for (int i = 1; i < argc; i++) {
        wide::Arena arena;
        auto r = wide::parse_s(arena, argv[i]);
        if (r.ok()) std::printf("%lld\n", (long long)*r.value);
        else std::printf("%s\n", r.into_result().error().what());
    }
    return 0;
}
"#;

const WIDE_RS: &str = r#"mod wide;
fn main() {
    let arena = wide::Arena::new();
    for a in std::env::args().skip(1) {
        match wide::parse_s(&arena, &a).into_result() {
            Ok(v) => println!("{}", v),
            Err(e) => println!("{}", e),
        }
    }
}
"#;

const WIDE_GO: &str = r#"package main

import (
	"fmt"
	"os"
	"w/wide"
)

func main() {
	for _, a := range os.Args[1:] {
		if v, err := wide.ParseS(a, nil); err == nil {
			fmt.Println(v)
		} else {
			fmt.Println(err)
		}
	}
}
"#;

const WIDE_JAVA: &str = r#"import wide.Wide;
public class Main {
    public static void main(String[] args) {
        for (String a : args) {
            try {
                System.out.println(Wide.parseS(a));
            } catch (Wide.ParseError e) {
                System.out.println(e.getMessage());
            }
        }
    }
}
"#;

const WIDE_TS: &str = r#"import { parseS } from "./wide.ts";
for (const a of process.argv.slice(2)) {
  try {
    console.log(String(parseS(a)));
  } catch (e) {
    console.log((e as Error).message);
  }
}
"#;

const WIDE_ML: &str = r#"let () =
  for i = 1 to Array.length Sys.argv - 1 do
    match Wide.parse_s Sys.argv.(i) with
    | v -> print_endline (string_of_int v)
    | exception Wide.Parse_error e -> print_endline (Wide.string_of_parse_error e)
  done
"#;

const WIDE_PY: &str = r#"import sys
import wide
assert (wide._SPEEDUPS is not None) == (sys.argv[1] == "cython")
for a in sys.argv[2:]:
    try:
        print(wide.parse_s(a))
    except wide.ParseError as e:
        print(e)
"#;

#[test]
fn wide_tables() {
    let src = wide_spec();
    let dir = polypact::files::temp_dir(&format!("polypact-wide-{}", std::process::id())).unwrap();
    let xs = "x ".repeat(WIDE_XS);
    let inputs = [format!("a a {}1", xs), format!("b d {}1", xs), format!("s s {}1", xs), format!("s r {}x", xs), "a x".to_string()];
    let last = 7 + 2 * WIDE_XS - 2;
    let want = format!("1\n221\n3601\n1:{}: expected N after `s r{}`, found \"x\"\n1:3: unexpected \"x\" after `a`\n", last, " x".repeat(WIDE_XS));
    let build = |target: &str, main: &str, text: &str, cmd: &[&str], exe: &[&str]| {
        if !common::have(target) {
            return;
        }
        let files = polypact::compile_target(target, "wide.polypact", &src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        // A Go package has a directory of its own
        let code_dir = if target == "go" { dir.join("wide") } else { dir.clone() };
        std::fs::create_dir_all(&code_dir).unwrap();
        for f in &files {
            let path = code_dir.join(&f.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, &f.contents).unwrap();
        }
        // The tables really are in the wide format
        let code = &files.last().unwrap().contents;
        let formats: &[&str] = match target {
            "rust" => &["TyActCells = TyCells<8>", "TyGotoCells = TyCells<8>"],
            "go" => &["tyActBits  = 32", "tyGotoBits = 32"],
            "java" => &["int[] actCodes", "int[] gotoCodes"],
            "ocaml" => &["let[@inline] ty_act_code (s : string) (i : int) : int = ty_at32", "let[@inline] ty_goto_code (s : string) (i : int) : int = ty_at32"],
            // (Only the data says it)
            "ts" | "python" => &[],
            _ => &["TY_ACT_BITS = 32, TY_GOTO_BITS = 32"],
        };
        for f in formats {
            assert!(code.contains(f), "{}: no `{}`", target, f);
        }
        std::fs::write(dir.join(main), text).unwrap();
        if !cmd.is_empty() {
            let r = Command::new(cmd[0]).args(&cmd[1..]).current_dir(&dir).output().unwrap();
            assert!(r.status.success(), "{} failed:\n{}{}", cmd[0], String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        }
        let r = Command::new(exe[0]).args(&exe[1..]).args(&inputs).current_dir(&dir).output().unwrap();
        assert!(r.status.success(), "{}: {}", target, String::from_utf8_lossy(&r.stderr));
        assert_eq!(String::from_utf8_lossy(&r.stdout), want, "{}", target);
    };
    build("c", "main.c", WIDE_C, &["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "main.c", "wide.c", "-o", "t"], &["./t"]);
    build("cpp", "main.cpp", WIDE_CPP, &["g++", "-std=c++17", "-Wall", "-Wextra", "-Werror", "main.cpp", "wide.cpp", "-o", "t"], &["./t"]);
    build("rust", "main.rs", WIDE_RS, &["rustc", "--edition", "2021", "-D", "warnings", "main.rs", "-o", "t"], &["./t"]);
    std::fs::write(dir.join("go.mod"), "module w\n\ngo 1.21\n").unwrap();
    build("go", "main.go", WIDE_GO, &["go", "build", "-o", "t", "main.go"], &["./t"]);
    build("java", "Main.java", WIDE_JAVA, &["javac", "Main.java", "wide/Wide.java"], &["java", "Main"]);
    build("ts", "main.ts", WIDE_TS, &[], &["node", "--experimental-strip-types", "--no-warnings", "main.ts"]);
    build("ocaml", "main.ml", WIDE_ML, &["ocamlopt", "-w", "-a", "wide.ml", "main.ml", "-o", "t"], &["./t"]);
    build("python", "main.py", WIDE_PY, &[], &["python3", "main.py", "python"]);
    let spec = dir.join("wide.polypact");
    std::fs::write(&spec, &src).unwrap();
    if let Some(so) = common::extension(&spec) {
        std::fs::copy(&so, dir.join(so.file_name().unwrap())).unwrap();
        build("python", "main.py", WIDE_PY, &[], &["python3", "main.py", "cython"]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
