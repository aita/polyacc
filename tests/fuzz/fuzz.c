/* The harness for a generated C parser. tests/fuzz.rs writes config.h, which includes the parser and defines
 *   P(x), T(x), K(x)  the names with the parser's prefixes: calc_x, CalcX, CALC_x
 *   STARTS(F)         F(rule, Value) for each start rule, with the type of its values
 *   PARSE_ARGS, CHECKPOINT_ARGS, TOKEN_ARGS  the externs and features of the calls, with commas
 *   CONFIG            sets the features from `selector`, also in `options`
 *   CHECKPOINTS       1 if there is a checkpoint API (not for GLR)
 *   REPAIRS           1 with #[repair], which checkpoints do not do
 *   CHECKED           1 if the start rules have a #[check], which may fail a parse without syntax errors */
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
    T(LrItems) items = P(env_items)(env, rnd_below(r, 2) ? P(env_state)(env) : -1);
    for (size_t i = 0; i < items.len; i++) {
        see(P(item_string)(a, items.items[i]));
        see(P(item_string)(a, P(env_production)(env, items.items[i].production)));
    }
    T(StackElements) stack = P(env_stack)(env);
    size_t depth = 0;
    T(StackElement) top;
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

#define START(rule, Value)                                                                                            \
    static void fuzz_##rule(T(Arena) *a, const char *text, size_t len, uint8_t selector, Rnd *r) {                    \
        T(ParseOptions) options = {0};                                                                                \
        CONFIG                                                                                                        \
        const size_t max_depth = options.max_depth = rnd_depth(r);                                                    \
        Value v;                                                                                                      \
        Value w;                                                                                                      \
        T(ParseError) want, some;                                                                                     \
        const bool ok = P(parse_##rule)(a, text, len PARSE_ARGS, &options, &v, &want);                                \
        const char *errors = errors_string(a, want.errors);                                                           \
        const char *value = want.has_value ? P(sexp_start_##rule)(a, v) : "";                                         \
        for (size_t i = 0; i < want.diagnostics.len; i++) see_str(want.diagnostics.items[i].message);                 \
        see(P(parse_error_string)(a, &want));                                                                         \
        CHECK(ok ? want.has_value && want.errors.len == 0 : want.errors.len > 0 || CHECKED);                          \
        /* What a text of another dialect requires is told only of a text, and with what the actions said until the parse stopped */\
        const bool told = strstr(errors, "requires ") != NULL;                                                        \
        /* A parse that stops sooner finds the first of the same errors */                                            \
        const size_t max = 1 + rnd_below(r, 5);                                                                       \
        options.max_errors = max;                                                                                     \
        CHECK(P(parse_##rule)(a, text, len PARSE_ARGS, &options, &w, &some) == ok);                                   \
        CHECK(told ? some.errors.len > 0 && some.errors.len <= max : some.errors.len == (want.errors.len < max ? want.errors.len : max));\
        CHECK(told || some.has_value == (want.has_value && want.errors.len < max));                                   \
        CHECK(!some.has_value || equal("results", P(sexp_start_##rule)(a, w), value));                                \
        /* (A repair is told in the message, but not if the parse stops there) */                                     \
        for (size_t i = 0; !told && i + REPAIRS < some.errors.len; i++)                                               \
            CHECK(equal("results", P(sexp_syntax_error)(a, some.errors.items[i]), P(sexp_syntax_error)(a, want.errors.items[i]))); \
        T(Tokens) ts = P(tokenize)(a, text, len TOKEN_ARGS);                                                          \
        check_tokens(a, ts, len);                                                                                     \
        for (int round = 0; round < 2; round++) {                                                                     \
            T(ParseError) got;                                                                                        \
            options.max_errors = 0;                                                                                   \
            P(parse_##rule##_tokens)(a, ts PARSE_ARGS, &options, &w, &got);                                           \
            const char *got_errors = errors_string(a, got.errors);                                                    \
            const char *got_value = got.has_value ? P(sexp_start_##rule)(a, w) : "";                                  \
            /* (The second round has other tokens) */                                                                 \
            if (round == 0) CHECK(got.has_value == want.has_value && (told || equal("results", got_errors, errors)) && equal("results", got_value, value));\
            WITH_CHECKPOINTS(rule, Value, ts, got, got_errors, got_value)                                             \
            /* Without EOF at the end, a parse with errors goes on as if it were there */                             \
            if (ts.len > 1) {                                                                                         \
                T(Tokens) open = {ts.len - 1, P(arena_alloc)(a, (ts.len - 1) * sizeof *ts.items)};                    \
                memcpy(open.items, ts.items, open.len * sizeof *open.items);                                          \
                open.items[0].kind = 1;                                                                               \
                open.items[0].value = NULL;                                                                           \
                options.max_errors = 1 + rnd_below(r, 100);                                                           \
                P(parse_##rule##_tokens)(a, open PARSE_ARGS, &options, &w, &some);                                    \
                CHECK(some.errors.len > 0 && some.errors.len <= options.max_errors);                                  \
            }                                                                                                         \
            ts = shuffle(a, ts, r);                                                                                   \
        }                                                                                                             \
    }

#if CHECKPOINTS
/* The same with checkpoints, which end at the first error that no `error` rule takes, and again from some
 * that were kept: a checkpoint does not change. (More than 100 errors end the parse alone) */
#define SAME_END(rule, Value, end_, got_, errors_, value_)                                                          \
    if ((end_).kind == K(ACCEPTED) && (end_).errors.len < 100) {                                                    \
        CHECK((got_).has_value && equal("results", errors_string(a, (end_).errors), errors_) &&                     \
              equal("results", P(sexp_start_##rule)(a, *(Value *)(end_).value), value_));                           \
    } else {                                                                                                        \
        CHECK(!(got_).has_value && (got_).errors.len > 0 &&                                                         \
              equal("results", P(sexp_syntax_error)(a, (end_).errors.items[0]), P(sexp_syntax_error)(a, (got_).errors.items[0]))); \
    }
#define WITH_CHECKPOINTS(rule, Value, ts, got_, errors_, value_)                                                    \
    {                                                                                                               \
        Saved kept[8], first = {P(with_max_depth)(P(start_##rule)(a CHECKPOINT_ARGS), max_depth), 0};               \
        size_t n = 0;                                                                                               \
        T(Checkpoint) end = finish(a, first, ts, r, kept, &n);                                                      \
        if (!REPAIRS) {                                                                                             \
            SAME_END(rule, Value, end, got_, errors_, value_)                                                       \
        }                                                                                                           \
        if (n) {                                                                                                    \
            T(Checkpoint) again = finish(a, kept[rnd_below(r, n)], ts, r, NULL, NULL);                              \
            CHECK(again.kind == end.kind && equal("results", errors_string(a, again.errors), errors_string(a, end.errors)));    \
        }                                                                                                           \
    }
#else
#define WITH_CHECKPOINTS(rule, Value, ts, got_, errors_, value_) (void)max_depth;
#endif

STARTS(START)

void fuzz_one(const uint8_t *data, size_t size) {
    static const struct {
        void (*run)(T(Arena) *, const char *, size_t, uint8_t, Rnd *);
    } starts[] = {
#define ENTRY(rule, Value) {fuzz_##rule},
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
