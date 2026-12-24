/* The harness for a generated C parser. tests/fuzz.rs writes config.h, which includes the parser and defines
 *   P(x), T(x), K(x)  the names with the parser's prefixes: calc_x, CalcX, CALC_x
 *   STARTS(F)         F(rule, Rule) for each start rule
 *   PARSE_ARGS, CHECKPOINT_ARGS, TOKEN_ARGS  the externs, features and levels of the calls, with commas
 *   CONFIG            sets the features from `selector`
 *   CHECKPOINTS       1 if there is a checkpoint API (not for GLR)
 *   REPAIRS           1 with #[repair], which checkpoints do not do
 *   CHECKED           1 if the start rules have a #[check], whose errors only the strict parse returns */
#include "engine.h"

#include <stdlib.h>
#include <string.h>

#include "config.h"

/* Print the results that differ, before CHECK reports it */
static bool equal(const char *what, const char *a, const char *b) {
    if (strcmp(a, b) == 0) return true;
    fprintf(stderr, "%s:\n  %s\n  %s\n", what, a, b);
    return false;
}

/* Read all of a string, of C or of the parser */
static void see(const char *s) {
    volatile size_t n = strlen(s);
    (void)n;
}

/* A result as a string, to compare those of two ways to parse the same */
static const char *errors_string(T(Arena) *a, T(Errors) errors) {
    const char **parts = P(arena_alloc)(a, (errors.len + 1) * sizeof *parts);
    size_t len = 1;
    for (size_t i = 0; i < errors.len; i++) {
        see(P(error_string)(a, errors.items[i]));
        parts[i] = P(sexp_syntax_error)(a, errors.items[i]);
        len += strlen(parts[i]);
    }
    char *s = P(arena_alloc)(a, len), *p = s;
    for (size_t i = 0; i < errors.len; i++) {
        size_t n = strlen(parts[i]);
        memcpy(p, parts[i], n);
        p += n;
    }
    return s;
}

static void see_str(P(str) s) {
    for (size_t i = 0; i < s.len; i++) (void)*(const volatile char *)&s.ptr[i];
}

static void check_tokens(T(Arena) *a, T(Tokens) ts, size_t len) {
    size_t at = 0;
    CHECK(ts.len > 0 && ts.items[ts.len - 1].kind == K(TOK_EOF));
    for (size_t i = 0; i < ts.len; i++) {
        T(Loc) l = ts.items[i].loc;
        CHECK(l.start.offset >= at && l.end.offset >= l.start.offset && l.end.offset <= len);
        at = l.end.offset;
        see_str(ts.items[i].text);
        see(P(loc_string)(a, l));
    }
}

/* Exchange, repeat and drop some tokens; the last one stays EOF */
static T(Tokens) shuffle(T(Arena) *a, T(Tokens) ts, Rnd *r) {
    T(Token) *items = P(arena_alloc)(a, ts.len * sizeof *items);
    memcpy(items, ts.items, ts.len * sizeof *items);
    size_t n = ts.len - 1;
    for (uint32_t k = 1 + rnd_below(r, 4); k > 0 && n > 0; k--) {
        size_t i = rnd_below(r, n), j = rnd_below(r, n);
        T(Token) t = items[i];
        items[i] = items[j];
        if (rnd_below(r, 2)) items[j] = t;
        if (rnd_below(r, 4) == 0) items[i] = items[--n];
    }
    items[n] = ts.items[ts.len - 1];
    return (T(Tokens)){n + 1, items};
}

#if CHECKPOINTS
/* Everything the environment tells, for some environments: the cost grows with the stack and the errors */
static void look(T(Arena) *a, const T(Env) *env, T(Tokens) ts, Rnd *r) {
    if (rnd_below(r, 32)) return;
    T(List_str) names = P(env_expected_tokens)(env);
    for (size_t i = 0; i < names.len; i++) see_str(names.items[i]);
    P(env_acceptable)(env, ts.items[rnd_below(r, ts.len)].kind);
    T(Errors) errors = P(env_errors)(env);
    if (errors.len) see(P(error_string)(a, errors.items[rnd_below(r, errors.len)]));
    const T(Token) *t = P(env_lookahead)(env);
    if (t) see_str(t->text);
    T(Items) items = P(env_items)(env, rnd_below(r, 2) ? P(env_state)(env) : -1);
    for (size_t i = 0; i < items.len; i++) {
        see(P(item_string)(a, items.items[i]));
        see(P(item_string)(a, P(env_production)(env, items.items[i].production)));
    }
    T(Elements) stack = P(env_stack)(env);
    size_t depth = 0;
    T(Element) top;
    for (const T(Env) *e = env; P(env_top)(e, &top); e = P(env_pop)(e)) {
        depth++;
        CHECK(depth <= stack.len && stack.items[stack.len - depth].state == top.state);
        see(top.symbol);
    }
    CHECK(depth == stack.len);
}

typedef struct {
    T(Checkpoint) cp;
    size_t next; /* the token to offer next */
} Saved;

/* Go on from s to the end, keeping some of the checkpoints on the way */
static T(Checkpoint) finish(T(Arena) *a, Saved s, T(Tokens) ts, Rnd *r, Saved *kept, size_t *n_kept) {
    for (size_t steps = 0;; steps++) {
        CHECK(steps < 1000 * (ts.len + 10));
        if (s.cp.env) look(a, s.cp.env, ts, r);
        if (rnd_below(r, 4) == 0 && kept) {
            size_t i = *n_kept < 8 ? (*n_kept)++ : rnd_below(r, 8);
            kept[i] = s;
        }
        switch (s.cp.kind) {
        case K(INPUT_NEEDED):
            /* (EOF again if recovery dropped it) */
            s.cp = P(offer)(s.cp, ts.items[s.next < ts.len ? s.next++ : ts.len - 1]);
            break;
        case K(SHIFTING): look(a, s.cp.after, ts, r); s.cp = P(resume)(s.cp); break;
        case K(ABOUT_TO_REDUCE): see(P(item_string)(a, P(env_production)(s.cp.env, s.cp.production))); s.cp = P(resume)(s.cp); break;
        case K(HANDLING_ERROR):
            if (s.cp.error) see(P(error_string)(a, s.cp.error));
            s.cp = P(resume)(s.cp);
            break;
        default: return s.cp;
        }
    }
}
#endif

#define START(rule, Rule)                                                                                             \
    static void fuzz_##rule(T(Arena) *a, const char *text, size_t len, uint8_t selector, Rnd *r) {                    \
        CONFIG                                                                                                        \
        T(Rule##Result) want = P(try_parse_##rule)(a, text, len PARSE_ARGS);                                          \
        const char *errors = errors_string(a, want.errors);                                                           \
        const char *value = want.accepted ? P(sexp_start_##rule)(a, want.value) : "";                                 \
        for (size_t i = 0; i < want.diagnostics.len; i++) see_str(want.diagnostics.items[i].message);                 \
        /* The strict parse stops at the first of the same errors */                                                  \
        T(Rule##Result) strict;                                                                                       \
        T(SyntaxError) *e = NULL;                                                                                     \
        if (P(parse_##rule)(a, text, len PARSE_ARGS, &strict.value, &e)) {                                            \
            CHECK(want.accepted && want.errors.len == 0 && equal("results", P(sexp_start_##rule)(a, strict.value), value));       \
        } else {                                                                                                      \
            /* (A repair is told in the message) */                                                                       \
            CHECK(want.errors.len > 0 ? REPAIRS || equal("results", P(sexp_syntax_error)(a, e), P(sexp_syntax_error)(a, want.errors.items[0])) \
                                      : CHECKED);                                                                     \
        }                                                                                                             \
        T(Tokens) ts = P(tokenize)(a, text, len TOKEN_ARGS);                                                          \
        check_tokens(a, ts, len);                                                                                     \
        for (int round = 0; round < 2; round++) {                                                                     \
            T(Rule##Result) got = P(try_parse_##rule##_tokens)(a, ts PARSE_ARGS);                                     \
            const char *got_errors = errors_string(a, got.errors);                                                    \
            const char *got_value = got.accepted ? P(sexp_start_##rule)(a, got.value) : "";                           \
            /* (The second round has other tokens) */                                                                 \
            if (round == 0) CHECK(got.accepted == want.accepted && equal("results", got_errors, errors) && equal("results", got_value, value)); \
            else P(parse_##rule##_tokens)(a, ts PARSE_ARGS, &strict.value, &e);                                       \
            WITH_CHECKPOINTS(rule, ts, got.accepted, got_errors, got_value)                                           \
            ts = shuffle(a, ts, r);                                                                                   \
        }                                                                                                             \
    }

#if CHECKPOINTS
/* The same with checkpoints, and again from some that were kept: a checkpoint does not change */
/* (What a #[check] rejects is accepted there) */
#define SAME_END(rule, end_, accepted_, errors_, value_)                                                            \
    CHECK((((end_).kind == K(ACCEPTED)) == (accepted_) || CHECKED) && equal("results", errors_string(a, (end_).errors), errors_) &&          \
          (!(accepted_) || equal("results", P(sexp_start_##rule)(a, *(__typeof__(&want.value))(end_).value), value_)))
#define WITH_CHECKPOINTS(rule, ts, accepted_, errors_, value_)                                                      \
    {                                                                                                               \
        Saved kept[8], first = {P(start_##rule)(a CHECKPOINT_ARGS), 0};                                             \
        size_t n = 0;                                                                                               \
        T(Checkpoint) end = finish(a, first, ts, r, kept, &n);                                                      \
        if (!REPAIRS) SAME_END(rule, end, accepted_, errors_, value_);                                              \
        if (n) {                                                                                                    \
            T(Checkpoint) again = finish(a, kept[rnd_below(r, n)], ts, r, NULL, NULL);                              \
            CHECK(again.kind == end.kind && equal("results", errors_string(a, again.errors), errors_string(a, end.errors)));    \
            if (!REPAIRS) SAME_END(rule, again, accepted_, errors_, value_);                                        \
        }                                                                                                           \
    }
#else
#define WITH_CHECKPOINTS(rule, ts, accepted_, errors_, value_)
#endif

STARTS(START)

void fuzz_one(const uint8_t *data, size_t size) {
    static const struct {
        void (*run)(T(Arena) *, const char *, size_t, uint8_t, Rnd *);
    } starts[] = {
#define ENTRY(rule, Rule) {fuzz_##rule},
        STARTS(ENTRY)};
    enum { N = sizeof starts / sizeof *starts };
    static T(Arena) *arena;
    static unsigned count;
    if (!size) return;
    Rnd r = rnd_of(data, size);
    /* An arena that is reset between inputs, and a new one now and then */
    if (arena && count++ % 64 == 63) {
        P(arena_free)(arena);
        arena = NULL;
    }
    if (arena) P(arena_reset)(arena);
    else arena = P(arena_new)();
    starts[data[0] % N].run(arena, (const char *)data + 1, size - 1, data[0] / N, &r);
}
