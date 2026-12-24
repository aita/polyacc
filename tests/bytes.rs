//! Input that is not valid UTF-8, which the parsers in C, C++, Go and OCaml may get: a byte that
//! belongs to no character counts as U+FFFD, so comments and strings in Latin-1 pass, and elsewhere
//! it is one lexical error. The tokens must be the same in all four.

use std::path::Path;
use std::process::Command;

const SPEC: &str = r#"
grammar B

type T = | Id(string) | Str(string) | Two(string)

token ID(string) = /[\p{L}_]+/
token STR(string) = /"([^"\\]|\\.)*"/
token TWO(string) = /<.{2}>/
skip /[ \n]+/
skip /#[^\n]*/

start main

rule main = | xs=list(item) -> xs

rule item =
  | x=ID  -> Id(x)
  | x=STR -> Str(x)
  | x=TWO -> Two(x)
"#;

/// Inputs, and for each token its kind (1: a lexical error) and byte offsets
const CASES: &[(&[u8], &str)] = &[
    (b"# caf\xE9 au lait\nx", "2:15-16"),
    (b"# caf\xE9\nx", "2:7-8"),
    (b"\"caf\xE9\" x", "3:0-6 2:7-8"),
    (b"\"\\\xE9\"", "3:0-4"),
    ("\"\\é\" é".as_bytes(), "3:0-5 2:6-8"),
    (b"x\xE9y", "2:0-1 1:1-2 2:2-3"),
    // A truncated character is one error per byte; a surrogate and an overlong form are none
    (b"x\xE3\x81 y", "2:0-1 1:1-2 1:2-3 2:4-5"),
    (b"\xED\xA0\x80\xC0\x80", "1:0-1 1:1-2 1:2-3 1:3-4 1:4-5"),
    ("<éあ> <é>".as_bytes(), "4:0-7 1:8-9 2:9-11 1:11-12"),
    (b"<\xE3\x81> <\x81\xFF>", "4:0-4 4:5-9"),
    ("<あ>".as_bytes(), "1:0-1 2:1-4 1:4-5"),
    // A NUL is a character like any other
    (b"\"a\0\" \0x # \0\n<\0\0>", "3:0-4 1:5-6 2:6-7 4:12-16"),
];

fn has(cmd: &str, arg: &str) -> bool {
    let found = Command::new(cmd).arg(arg).output().is_ok_and(|o| o.status.success());
    if !found {
        eprintln!("{} not found; skipping", cmd);
    }
    found
}

fn run(dir: &Path, argv: &[&str]) -> Vec<u8> {
    let r = Command::new(argv[0]).args(&argv[1..]).current_dir(dir).output().unwrap();
    assert!(r.status.success(), "{:?} failed:\n{}{}", argv, String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    r.stdout
}

/// Run a program on each case's file, and compare the tokens it prints (without the last, the end).
fn check(lang: &str, dir: &Path, argv: &[&str]) {
    for (i, (input, want)) in CASES.iter().enumerate() {
        std::fs::write(dir.join("input"), input).unwrap();
        let out = String::from_utf8(run(dir, argv)).unwrap();
        let got: Vec<&str> = out.split_whitespace().collect();
        assert_eq!(got[..got.len() - 1].join(" "), *want, "{}, case {}: {:X?}", lang, i, input);
    }
}

#[test]
fn invalid_utf8() {
    let dir = polypact::files::temp_dir("polypact-bytes-test").unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    if has("gcc", "--version") {
        for f in polypact::compile_c("b.polypact", SPEC).unwrap() {
            write(&f.path, &f.contents);
        }
        write(
            "main.c",
            r#"#include <stdio.h>
#include "b.h"
int main(void) {
    static char buf[4096];
    FILE *f = fopen("input", "rb");
    size_t n = fread(buf, 1, sizeof buf, f);
    fclose(f);
    BArena *a = b_arena_new();
    BTokens t = b_tokenize(a, buf, n);
    for (size_t i = 0; i < t.len; i++) printf("%d:%d-%d ", (int)t.items[i].kind, (int)t.items[i].loc.start.offset, (int)t.items[i].loc.end.offset);
    b_arena_free(a);
    return 0;
}
"#,
        );
        run(&dir, &["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "main.c", "b.c", "-o", "c_test"]);
        check("C", &dir, &["./c_test"]);
    }
    if has("g++", "--version") {
        for f in polypact::compile_cpp("b.polypact", SPEC).unwrap() {
            write(&f.path, &f.contents);
        }
        write(
            "main.cpp",
            r#"#include <fstream>
#include <iostream>
#include <iterator>
#include "b.hpp"
int main() {
    std::ifstream f("input", std::ios::binary);
    std::string s((std::istreambuf_iterator<char>(f)), std::istreambuf_iterator<char>());
    b::Arena arena;
    for (const b::Token& t : b::tokenize(arena, s)) std::cout << t.kind << ":" << t.loc.start.offset << "-" << t.loc.end.offset << " ";
}
"#,
        );
        run(&dir, &["g++", "-std=c++17", "-Wall", "-Wextra", "-Werror", "main.cpp", "b.cpp", "-o", "cpp_test"]);
        check("C++", &dir, &["./cpp_test"]);
    }
    if has("go", "version") {
        let f = polypact::compile_go("b.polypact", SPEC).unwrap();
        std::fs::create_dir_all(dir.join("go/b")).unwrap();
        write("go/go.mod", "module bytestest\n\ngo 1.21\n");
        write(&format!("go/b/{}", f.path), &f.contents);
        write(
            "go/main.go",
            r#"package main

import (
	"bytestest/b"
	"fmt"
	"os"
)

func main() {
	data, err := os.ReadFile("input")
	if err != nil {
		panic(err)
	}
	for _, t := range b.Tokenize(string(data)) {
		fmt.Printf("%d:%d-%d ", t.Kind, t.Loc.Start.Offset, t.Loc.End.Offset)
	}
}
"#,
        );
        run(&dir.join("go"), &["go", "build", "-o", "../go_test", "."]);
        check("Go", &dir, &["./go_test"]);
    }
    if has("ocamlfind", "ocamlopt") || has("ocamlopt", "-version") {
        let f = polypact::compile_ocaml("b.polypact", SPEC).unwrap();
        write(&f.path, &f.contents);
        write(
            "main.ml",
            r#"let () =
  let ic = open_in_bin "input" in
  let s = really_input_string ic (in_channel_length ic) in
  Array.iter (fun (t : B.token) -> Printf.printf "%d:%d-%d " t.kind t.loc.start.offset t.loc.end_.offset) (Array.of_seq (List.to_seq (B.tokenize s)))
"#,
        );
        run(&dir, &["ocamlopt", &f.path, "main.ml", "-o", "ml_test"]);
        check("OCaml", &dir, &["./ml_test"]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
