/* C-specific API tests against the generated calc parser (built with -std=c11 -Werror -pedantic). */
#include "calc.h"

#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int failures = 0;

#define CHECK(cond)                                                    \
    do {                                                               \
        if (!(cond)) {                                                 \
            fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond); \
            failures++;                                                \
        }                                                              \
    } while (0)

#define STREQ(a, b) (strcmp((a), (b)) == 0)
/* A string value and a literal; what the parser makes ends in a NUL too */
#define VALUE_IS(s, lit) (calc_str_eq((s), calc_str_of(lit)) && (s).ptr[(s).len] == 0)

/* What the header promises of the arena: zeroed memory, aligned for any type */
static void test_arena(void) {
    CalcArena *a = calc_arena_new();
    for (size_t i = 0; i < 3000; i++) {
        size_t n = i % 100 == 99 ? 100000 : i % 70;
        calc_str s = calc_arena_strdup(a, "abc");
        unsigned char *p = calc_arena_alloc(a, n);
        CHECK(p != NULL && (size_t)p % _Alignof(max_align_t) == 0);
        for (size_t k = 0; k < n; k++) CHECK(p[k] == 0);
        if (n) memset(p, 0xff, n);
        CHECK(VALUE_IS(s, "abc"));
    }
    calc_arena_free(a);
}

static jmp_buf aborted;

static void on_abort(int sig) {
    (void)sig;
    longjmp(aborted, 1);
}

/* A size that overflows when it is rounded up or added to aborts, as other allocations that fail */
static void test_huge_sizes(void) {
    static const size_t sizes[] = {SIZE_MAX, SIZE_MAX - 1, SIZE_MAX - 7, SIZE_MAX - 8};
    for (volatile size_t i = 0; i < 2 * sizeof sizes / sizeof *sizes; i++) {
        CalcArena *a = calc_arena_new();
        if (i % 2) calc_arena_alloc(a, 100);
        signal(SIGABRT, on_abort);
        if (setjmp(aborted) == 0) {
            calc_arena_alloc(a, sizes[i / 2]);
            CHECK(!"allocated");
        }
        signal(SIGABRT, SIG_DFL);
        calc_arena_free(a);
    }
}

/* Parsing a text, which makes tokens as they are needed, and parsing its tokens give the same */
static void test_text_and_tokens(void) {
    static const char *const texts[] = {"", "1", "1 + 2", "1 +", "$", "1 $ + 2 $", "def f(x) = x $ 2; f(1", "99999999999999999999 + 1",
                                        "def f( = 1; def g(x) = ) ; g(1) $"};
    for (size_t i = 0; i < sizeof texts / sizeof *texts; i++) {
        CalcArena *a = calc_arena_new();
        size_t n = strlen(texts[i]);
        char *text = malloc(n + 1);
        memcpy(text, texts[i], n);
        CalcTokens toks = calc_tokenize(a, text, n);
        CalcProgram *p = NULL, *q = NULL;
        CalcParseError r, s;
        bool ok = calc_parse_program(a, text, n, NULL, &p, &r);
        CHECK(calc_parse_program_tokens(a, toks, NULL, &q, &s) == ok);
        CHECK(r.has_value == ok && s.has_value == ok && ok == (r.errors.len == 0));
        /* Nothing points into the text, and the tokens' texts are strings */
        memset(text, '?', n);
        free(text);
        CHECK(toks.items[toks.len - 1].kind == CALC_TOK_EOF);
        for (size_t k = 0; k < toks.len; k++) {
            const CalcToken *t = &toks.items[k];
            CHECK(t->text.len == t->loc.end.offset - t->loc.start.offset && t->text.ptr[t->text.len] == 0);
            CHECK(memcmp(t->text.ptr, texts[i] + t->loc.start.offset, t->text.len) == 0);
        }
        if (ok) CHECK(STREQ(calc_sexp_start_program(a, p), calc_sexp_start_program(a, q)));
        CHECK(r.errors.len == s.errors.len);
        for (size_t k = 0; k < r.errors.len && k < s.errors.len; k++)
            CHECK(STREQ(calc_sexp_syntax_error(a, r.errors.items[k]), calc_sexp_syntax_error(a, s.errors.items[k])));
        calc_arena_free(a);
    }
}

/* Strings have a length, and may be empty, hold NUL characters, or end without one */
static void test_strings(void) {
    CalcArena *a = calc_arena_new();
    CalcLoc z = {{0, 1, 1}, {0, 1, 1}};
    calc_str none = {0}, empty = calc_str_of(""), nul = {"a\0b", 3}, part = {"abcd", 2};
    CHECK(calc_str_eq(none, empty) && calc_str_eq(empty, none) && !calc_str_eq(none, nul));
    CHECK(!calc_str_eq(nul, calc_str_of("a")) && !calc_str_eq(nul, (calc_str){"a\0c", 3}));
    CHECK(calc_str_eq(part, calc_str_of("ab")));
    calc_str copy = calc_arena_strndup(a, nul.ptr, nul.len), cut = calc_arena_strndup(a, part.ptr, part.len);
    CHECK(copy.ptr != nul.ptr && calc_str_eq(copy, nul) && copy.ptr[3] == 0 && VALUE_IS(cut, "ab"));
    CHECK(calc_arena_strndup(a, NULL, 0).ptr[0] == 0);
    CHECK(STREQ(calc_sexp_expr(a, calc_expr_var(a, z, none)), "(Var \"\")"));
    CHECK(STREQ(calc_sexp_expr(a, calc_expr_var(a, z, nul)), "(Var \"a\\u{0}b\")"));
    CHECK(STREQ(calc_sexp_expr(a, calc_expr_var(a, z, part)), "(Var \"ab\")"));
    calc_arena_free(a);
}

static void test_typed_result(void) {
    CalcArena *a = calc_arena_new();
    const char *src = "def f(x) = x * 2; f(1 + 2)";
    CalcProgram *p = NULL;
    CalcParseError err;
    CHECK(calc_parse_program(a, src, strlen(src), NULL, &p, &err));
    CHECK(err.errors.len == 0 && err.diagnostics.len == 0 && err.has_value && STREQ(calc_parse_error_string(a, &err), ""));
    CHECK(p->defs.len == 1 && VALUE_IS(p->defs.items[0]->name, "f"));
    CHECK(p->defs.items[0]->params.len == 1 && VALUE_IS(p->defs.items[0]->params.items[0], "x"));
    CHECK(STREQ(calc_loc_string(a, p->defs.items[0]->loc), "1:1-1:18"));
    CalcExpr *call = p->main_;
    CHECK(call->tag == CALC_EXPR_CALL && VALUE_IS(call->u.call.fn, "f") && call->u.call.args.len == 1);
    CalcExpr *b = call->u.call.args.items[0];
    CHECK(b->tag == CALC_EXPR_BINOP && b->u.binop.op == CALC_BINOP_ADD);
    CHECK(STREQ(calc_loc_string(a, b->loc), "1:21-1:26"));
    CHECK(b->u.binop.lhs->tag == CALC_EXPR_NUM && b->u.binop.lhs->u.num.f0 == 1);
    calc_arena_free(a);
}

static void test_errors(void) {
    CalcArena *a = calc_arena_new();
    const char *src = "1 + * 2";
    CalcProgram *p = NULL;
    CalcParseError err;
    CHECK(!calc_parse_program(a, src, strlen(src), NULL, &p, &err));
    CHECK(p == NULL && !err.has_value && err.errors.len == 1);
    CHECK(VALUE_IS(err.errors.items[0]->found, "\"*\""));
    CHECK(STREQ(calc_error_string(a, err.errors.items[0]), "1:5: expected an expression after `+`, found \"*\""));
    CHECK(STREQ(calc_parse_error_string(a, &err), "1:5: expected an expression after `+`, found \"*\""));
    /* A parser goes on to find more errors, unless it is told not to */
    src = "def f(= 1; 2 + $ )";
    CalcParseOptions options = {0};
    CHECK(!calc_parse_program(a, src, strlen(src), &options, NULL, &err) && err.errors.len == 2);
    const char *first = calc_error_string(a, err.errors.items[0]), *all = calc_parse_error_string(a, &err);
    CHECK(strncmp(all, first, strlen(first)) == 0 && STREQ(all + strlen(first), " (and 1 more error)"));
    options.max_errors = 1;
    CHECK(!calc_parse_program(a, src, strlen(src), &options, NULL, &err) && err.errors.len == 1);
    CHECK(STREQ(calc_parse_error_string(a, &err), first));
    CHECK(!calc_parse_program(a, "$ $ $ 1", 7, NULL, NULL, &err) && err.errors.len == 3);
    all = calc_parse_error_string(a, &err);
    CHECK(STREQ(all, "1:1: unexpected character '$' (and 2 more errors)"));
    /* 100 errors, unless there is another limit */
    char many[301];
    memset(many, '$', 300);
    many[300] = 0;
    CHECK(!calc_parse_program(a, many, 300, NULL, NULL, &err) && err.errors.len == 100);
    options.max_errors = 200;
    CHECK(!calc_parse_program(a, many, 300, &options, NULL, &err) && err.errors.len == 200);
    options.max_errors = SIZE_MAX;
    CHECK(!calc_parse_program(a, many, 300, &options, NULL, &err) && err.errors.len == 300);
    CHECK(!calc_parse_program(a, many, 300, NULL, NULL, NULL));
    CHECK(calc_parse_program(a, "1 + 2", 5, NULL, &p, &err) && err.errors.len == 0);
    CHECK(STREQ(calc_sexp_start_program(a, p), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}"));
    calc_arena_free(a);
}

static void test_constructors(void) {
    CalcArena *a = calc_arena_new();
    CalcLoc z = {{0, 1, 1}, {0, 1, 1}};
    CalcExpr *e = calc_expr_binop(a, z, CALC_BINOP_MUL, calc_expr_num(a, z, 6), calc_expr_neg(a, z, calc_expr_var(a, z, calc_str_of("x"))));
    CHECK(STREQ(calc_sexp_expr(a, e), "(Binop :op Mul :lhs (Num 6) :rhs (Neg (Var \"x\")))"));
    CalcExpr *i = calc_expr_if(a, z, calc_expr_num(a, z, 1), calc_expr_num(a, z, 2), NULL);
    CHECK(STREQ(calc_sexp_expr(a, i), "(If (Num 1) (Num 2) None)"));
    calc_arena_free(a);
}

/* Run the checkpoint loop to the end. */
static CalcCheckpoint drive(CalcArena *a, CalcCheckpoint cp, const char *src) {
    CalcTokens toks = calc_tokenize(a, src, strlen(src));
    size_t i = 0;
    for (;;) {
        switch (cp.kind) {
        case CALC_INPUT_NEEDED:
            cp = calc_offer(cp, toks.items[i++]);
            break;
        case CALC_SHIFTING:
        case CALC_ABOUT_TO_REDUCE:
        case CALC_HANDLING_ERROR:
            cp = calc_resume(cp);
            break;
        default:
            return cp;
        }
    }
}

static void test_checkpoints_are_persistent(void) {
    CalcArena *a = calc_arena_new();
    /* Feed "1" and stop before EOF */
    CalcCheckpoint cp = calc_start_program(a);
    CalcTokens toks = calc_tokenize(a, "1", 1);
    for (size_t i = 0; toks.items[i].kind != CALC_TOK_EOF; i++) {
        cp = calc_offer(cp, toks.items[i]);
        while (cp.kind == CALC_SHIFTING || cp.kind == CALC_ABOUT_TO_REDUCE) cp = calc_resume(cp);
    }
    CHECK(cp.kind == CALC_INPUT_NEEDED);
    CalcCheckpoint saved = cp;
    CalcCheckpoint r1 = drive(a, saved, "* 3");
    CalcCheckpoint r2 = drive(a, saved, "- 4");
    CHECK(r1.kind == CALC_ACCEPTED && r2.kind == CALC_ACCEPTED);
    CHECK(STREQ(calc_sexp_program(a, *(CalcProgram **)r1.value), "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}"));
    CHECK(STREQ(calc_sexp_program(a, *(CalcProgram **)r2.value), "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}"));
    CalcCheckpoint r3 = drive(a, saved, ")");
    CHECK(r3.kind == CALC_REJECTED && VALUE_IS(r3.error->found, "\")\""));

    const CalcEnv *env = saved.env;
    CalcList_str exp = calc_env_expected_tokens(env);
    CHECK(exp.len > 0 && VALUE_IS(exp.items[0], "end of input"));
    CHECK(calc_env_acceptable(env, CALC_TOK_PLUS) && !calc_env_acceptable(env, CALC_TOK_NUM));
    CalcStackElement top;
    /* The action that makes an expr of the number has run: it needs no next token */
    CHECK(calc_env_top(env, &top) && STREQ(top.symbol, "expr") && STREQ(calc_sexp_expr(a, *(CalcExpr **)top.value), "(Num 1)"));
    CalcLrItems items = calc_env_items(env, -1);
    CHECK(items.len == 5 && STREQ(calc_item_string(a, items.items[0]), "program -> list(def) expr ."));
    const CalcEnv *popped = calc_env_pop(env);
    CHECK(popped && calc_env_top(popped, &top) && STREQ(top.symbol, "list(def)"));
    CHECK(calc_env_stack(env).len == 2);
    CHECK(!calc_env_top(calc_start_program(a).env, &top) && calc_env_pop(calc_start_program(a).env) == NULL);
    calc_arena_free(a);
}

/* A reset arena is empty and keeps its memory, for any number of parses */
static void test_reset(void) {
    CalcArena *a = calc_arena_new();
    calc_arena_reset(a); /* (nothing in it) */
    char *text = malloc(200001);
    const CalcParseOptions any_depth = {.max_depth = SIZE_MAX};
    for (size_t i = 0; i < 200000; i += 2) memcpy(text + i, i ? "+1" : " 1", 2);
    text[200000] = 0;
    CalcProgram *p;
    CHECK(calc_parse_program(a, text, 200000, &any_depth, &p, NULL));
    calc_arena_reset(a);
    /* What fits in the memory it kept is made there */
    char *first = calc_arena_alloc(a, 16);
    for (int i = 0; i < 200; i++) {
        calc_arena_reset(a);
        CHECK(calc_arena_alloc(a, 16) == first);
        CHECK(calc_parse_program(a, "1 + 2", 5, NULL, &p, NULL));
        CHECK(strcmp(calc_sexp_program(a, p), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}") == 0);
        unsigned char *z = calc_arena_alloc(a, 1000);
        for (int k = 0; k < 1000; k++) CHECK(z[k] == 0);
    }
    /* A piece of memory of any size may be the one that is kept */
    for (size_t n = 100000; n < 100020; n++) {
        CalcArena *b = calc_arena_new();
        calc_arena_alloc(b, n);
        calc_arena_strdup(b, text);
        if (n % 2) CHECK(calc_tokenize(b, text, 200000).len == 200000); /* (also a piece of its own) */
        calc_arena_reset(b);
        calc_arena_strdup(b, "x");
        memset(calc_arena_alloc(b, 10), 1, 10);
        CHECK(calc_parse_program(b, text, 200000, &any_depth, &p, NULL));
        calc_arena_free(b);
    }
    free(text);
    calc_arena_free(a);
}

/* Tokens may leave out EOF at the end */
static void test_tokens_without_end(void) {
    CalcArena *a = calc_arena_new();
    CalcParseError err;
    CalcTokens toks = calc_tokenize(a, "1 + )", 5);
    toks.len--;
    CHECK(!calc_parse_program_tokens(a, toks, NULL, NULL, &err) && err.errors.len > 0);
    CHECK(err.errors.items[0]->loc.start.offset == 4);
    toks = calc_tokenize(a, "1 $", 3);
    toks.len--;
    CHECK(!calc_parse_program_tokens(a, toks, NULL, NULL, &err) && err.errors.len == 1);
    CalcProgram *p = NULL;
    toks = calc_tokenize(a, "1 + 2", 5);
    toks.len--;
    CHECK(calc_parse_program_tokens(a, toks, NULL, &p, &err) && p && err.errors.len == 0);
    toks.len--;
    CHECK(!calc_parse_program_tokens(a, toks, NULL, NULL, &err));
    CHECK(STREQ(calc_parse_error_string(a, &err), "1:4: expected an expression after `+`, found end of input"));
    CHECK(!calc_parse_program_tokens(a, (CalcTokens){0}, NULL, NULL, &err));
    CHECK(STREQ(calc_parse_error_string(a, &err), "1:1: expected a program, found end of input"));
    calc_arena_free(a);
}

int main(void) {
    test_tokens_without_end();
    test_arena();
    test_reset();
    test_huge_sizes();
    test_text_and_tokens();
    test_strings();
    test_typed_result();
    test_errors();
    test_constructors();
    test_checkpoints_are_persistent();
    if (failures) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("ok\n");
    return 0;
}
