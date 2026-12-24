//! Tokens of kinds that the grammar has not, from a lexer of the user's own, in C, C++ and Rust: an
//! error like one of the lexer, at the token. The tables have no rows for them, and C and C++ do not
//! check where they read.

use std::process::Command;

mod common;
use common::{have, Run as _, SANITIZE};

/// Lists of numbers, with commas that a rule without symbols lets the user leave out
const SPEC: &str = "grammar Kinds
token NUM(int) = /[0-9]+/
token \",\"
skip / +/
start main
type Numbers = Numbers(List<int>)
rule main = | xs=list(item) -> Numbers(xs)
rule item = | n=NUM comma -> n
rule comma = | -> () | \",\" -> ()
";

const C_MAIN: &str = r#"#include "kinds.h"
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void check(bool ok, int kind, int at) {
    if (ok) return;
    fprintf(stderr, "kind %d at %d\n", kind, at);
    exit(1);
}

int main(void) {
    static const int kinds[] = {INT_MIN, -65535, -1, 4, 0x7fff, 0xffff, 0x10000, 0x10001, INT_MAX};
    for (size_t k = 0; k < sizeof kinds / sizeof *kinds; k++) {
        int kind = kinds[k];
        KindsArena *a = kinds_arena_new();
        char want[64];
        snprintf(want, sizeof want, "unknown token kind %d", kind);
        for (int at = 0; at < 6; at++) {
            KindsTokens tokens = kinds_tokenize(a, "1 2, 3", 6);
            check(tokens.len == 5, kind, at);
            /* (All of them at last) */
            for (int i = 0; i < 5; i++)
                if (i == at || at == 5) tokens.items[i].kind = kind;
            size_t offset = tokens.items[at % 5].loc.start.offset;
            KindsNumbers *value;
            KindsSyntaxError *e = NULL;
            check(!kinds_parse_main_tokens(a, tokens, &value, &e) && e && strcmp(e->message.ptr, want) == 0 && e->loc.start.offset == offset, kind, at);
            KindsMainResult r = kinds_try_parse_main_tokens(a, tokens);
            check(r.errors.len > 0 && strcmp(r.errors.items[0]->message.ptr, want) == 0, kind, at);
            check(tokens.items[at % 5].kind == kind, kind, at);
        }
#ifndef GLR
        KindsCheckpoint cp = kinds_start_main(a);
        check(!kinds_env_acceptable(cp.env, kind), kind, -1);
        KindsToken t;
        memset(&t, 0, sizeof t);
        t.kind = kind;
        cp = kinds_offer(cp, t);
        check(cp.kind == KINDS_HANDLING_ERROR && strcmp(kinds_env_errors(cp.env).items[0]->message.ptr, want) == 0, kind, -1);
#endif
        kinds_arena_free(a);
    }
    return 0;
}
"#;

const CPP_MAIN: &str = r#"#include "kinds.hpp"
#include <climits>
#include <iostream>

static void check(bool ok, int kind, size_t at) {
    if (ok) return;
    std::cerr << "kind " << kind << " at " << at << "\n";
    std::exit(1);
}

int main() {
    for (int kind : {INT_MIN, -65535, -1, 4, 0x7fff, 0xffff, 0x10000, 0x10001, INT_MAX}) {
        const std::string want = "unknown token kind " + std::to_string(kind);
        kinds::Arena a;
        for (size_t at = 0; at < 6; at++) {
            std::vector<kinds::Token> tokens = kinds::tokenize(a, "1 2, 3");
            check(tokens.size() == 5, kind, at);
            // (All of them at last)
            for (size_t i = 0; i < 5; i++)
                if (i == at || at == 5) tokens[i].kind = kind;
            auto s = kinds::parse_main_tokens(a, tokens);
            check(!s && s.error().message == want && s.error().loc.start.offset == tokens[at % 5].loc.start.offset, kind, at);
            auto r = kinds::try_parse_main_tokens(a, tokens);
            check(!r.errors.empty() && r.errors[0].message == want, kind, at);
        }
#ifndef GLR
        kinds::Checkpoint cp = kinds::start_main(a);
        check(!cp.get_if<kinds::InputNeeded>()->env.acceptable(kind), kind, 9);
        cp = cp.offer(kinds::Token{kind, kinds::Value(), kinds::NO_LOC, ""});
        const auto* h = cp.get_if<kinds::HandlingError>();
        check(h && h->env.errors()[0].message == want, kind, 9);
#endif
    }
}
"#;

const RUST_MAIN: &str = r#"mod kinds;
use kinds::*;

fn main() {
    for kind in [4, 0x7fff, 0xffff, 0x10000, 0x10001, 0xffff_ffff, usize::MAX] {
        let want = format!("unknown token kind {}", kind);
        let a = Arena::new();
        for at in 0..6 {
            let mut tokens = tokenize(&a, "1 2, 3");
            assert_eq!(tokens.len(), 5);
            // (All of them at last)
            (0..5).filter(|i| *i == at || at == 5).for_each(|i| tokens[i].kind = kind);
            let e = parse_main_tokens(&a, tokens.clone()).unwrap_err();
            assert_eq!((&e.message, e.loc), (&want, tokens[at % 5].loc));
            let r = try_parse_main_tokens(&a, tokens);
            assert_eq!(r.errors[0].message, want);
        }
        // CHECKPOINTS
    }
}
"#;

const RUST_CHECKPOINTS: &str = r#"let cp = start_main(&a);
        let Checkpoint::InputNeeded(env) = &cp else { panic!() };
        assert!(!env.acceptable(kind));
        let Checkpoint::HandlingError(h) = cp.offer(Token { kind, ..tokenize(&a, "").remove(0) }) else { panic!() };
        assert_eq!(h.env.errors()[0].message, want);"#;

/// Compile the parsers with and without `#[repair]`, and the GLR parser, and run them
fn run(target: &str, main: &str, compile: &[&str], glr: &str) {
    for (k, attr) in ["", "#[repair]\n", "#[glr]\n"].into_iter().enumerate() {
        let dir = polypact::files::temp_dir(&format!("polypact-kinds-{}-{}-{}", std::process::id(), target, k)).unwrap();
        let files = polypact::compile_target(target, "kinds.polypact", &format!("{}{}", attr, SPEC)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        files.iter().for_each(|f| std::fs::write(dir.join(&f.path), &f.contents).unwrap());
        let is_glr = attr.contains("glr");
        let main_text = if target == "rust" && !is_glr { RUST_MAIN.replace("// CHECKPOINTS", RUST_CHECKPOINTS) } else { main.to_string() };
        std::fs::write(dir.join(compile.iter().find(|a| a.starts_with("main.")).unwrap()), main_text).unwrap();
        let mut c = Command::new(compile[0]);
        c.args(&compile[1..]).args(is_glr.then_some(glr).filter(|a| !a.is_empty())).args(["-o", "kinds"]);
        let r = c.current_dir(&dir).run();
        assert!(r.status.success(), "{}{}:\n{}", attr, target, String::from_utf8_lossy(&r.stderr));
        let r = Command::new(dir.join("kinds")).run();
        assert!(r.status.success(), "{}{}:\n{}", attr, target, String::from_utf8_lossy(&r.stderr));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn c() {
    if have("c") {
        let mut args = vec!["gcc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-g", "main.c", "kinds.c"];
        args.extend(if have("c-sanitizers") { &SANITIZE[..] } else { &[] });
        run("c", C_MAIN, &args, "-DGLR");
    }
}

#[test]
fn cpp() {
    if have("cpp") {
        let cxx = common::cxx();
        let mut args = vec![&cxx[..], "-std=c++17", "-Wall", "-Wextra", "-Werror", "-g", "main.cpp", "kinds.cpp"];
        args.extend(if have("cpp-sanitizers") { &SANITIZE[..] } else { &[] });
        run("cpp", CPP_MAIN, &args, "-DGLR");
    }
}

#[test]
fn rust() {
    if have("rust") {
        run("rust", RUST_MAIN, &["rustc", "--edition", "2021", "-D", "warnings", "main.rs"], "");
    }
}
