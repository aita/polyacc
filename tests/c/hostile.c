/* Inputs made to take much time or memory. Includes the parser to count what the arena asks for. */
#include <stdlib.h>

static size_t asked = 0;

static void *counting_realloc(void *p, size_t n) {
    if (!p) asked += n;
    return realloc(p, n);
}

#define realloc counting_realloc
#include "hostile.c"
#undef realloc

#define CHECK(cond)                                                                      \
    do {                                                                                 \
        if (!(cond)) {                                                                   \
            fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond);     \
            exit(1);                                                                     \
        }                                                                                \
    } while (0)

/* The memory of an error does not depend on the depth of the stack */
static void test_errors_in_depth(void) {
    enum { N = 20000 };
    char *text = malloc(9 * N);
    memset(text, '(', N);
    for (size_t i = 0; i < N; i++) memcpy(text + N + 8 * i, "+;a;a; \n", 8);
    asked = 0;
    HostileArena *a = hostile_arena_new();
    HostileParseOptions all = {.max_errors = SIZE_MAX};
    HostileParseError r;
    CHECK(!hostile_parse_items(a, text, 9 * N - 1, &all, NULL, &r) && !r.has_value && r.errors.len == N + 1);
    CHECK(asked > 0 && asked < 5000 * (size_t)N);
    hostile_arena_free(a);
    free(text);
}

#define TEXT(s) ((hostile_str){s, sizeof s - 1})

/* A NUL character is one like any other: strings that differ after it are different keys */
static void test_nul(void) {
    static const char text[] = "\"a\0b\" \"a\0c\" \"a\" \"a\0b\" # b\0\n \"\0\"";
    HostileArena *a = hostile_arena_new();
    HostileMap *m = NULL;
    CHECK(hostile_parse_names(a, text, sizeof text - 1, NULL, &m, NULL) && hostile_map_len(m) == 4);
    HostileTokens ts = hostile_tokenize(a, "\0a", 2);
    CHECK(ts.items[0].kind == HOSTILE_TOK_ERROR && hostile_str_eq(ts.items[0].text, TEXT("\0")));
    CHECK(strcmp(hostile_error_string(a, ts.items[0].value), "1:1: unexpected character '\\x00'") == 0);
    hostile_arena_free(a);
}

/* Strings that a host made need no NUL at their end: exact copies, which AddressSanitizer guards */
static hostile_str exact(const char *s, size_t n) {
    char *p = malloc(n ? n : 1);
    memcpy(p, s, n);
    return (hostile_str){p, n};
}

static const char *sexp_str(HostileArena *a, hostile_str s) {
    TyBuf b = {a, 0, 0, 0};
    ty_sexp_str(&b, s);
    return ty_buf_done(&b).ptr;
}

static void test_strings_without_end(void) {
    HostileArena *a = hostile_arena_new();
    TyCtx cx = {a, NULL, {0}, ty_no_loc, NULL};
    int64_t n = 0;
    double f = 0;
    hostile_str s;
#define WITH(text, check)                   \
    do {                                    \
        s = exact(text, sizeof text - 1);   \
        CHECK(check);                       \
        free((void *)(uintptr_t)s.ptr);     \
    } while (0)
    WITH("-123", ty_int_of_string(&cx, s, ty_no_loc, &n) && n == -123);
    WITH("-", !ty_int_of_string(&cx, s, ty_no_loc, &n));
    WITH("", !ty_int_of_string(&cx, s, ty_no_loc, &n) && ty_streq(cx.err_msg, TEXT("parse_int: invalid integer ''")));
    WITH("1\0", !ty_int_of_string(&cx, s, ty_no_loc, &n));
    WITH("+1.5e3", ty_float_of_string(&cx, s, ty_no_loc, &f) && f == 1500);
    WITH("1\0", !ty_float_of_string(&cx, s, ty_no_loc, &f));
    WITH("", !ty_float_of_string(&cx, s, ty_no_loc, &f));
    WITH("10000000000000000000000000000000000000000000000000000000000000000000000",
         ty_float_of_string(&cx, s, ty_no_loc, &f) && f == 1e70);
    /* The first two bytes of a character of three */
    WITH("a\xE3\x81", ty_chars(a, s).len == 3 && ty_streq(ty_chars(a, s).items[2], TEXT("\xEF\xBF\xBD")));
    WITH("\xE3\x81", ty_char_code(s) == 0xFFFD);
    WITH("it's", ty_streq(ty_py_repr(a, s), TEXT("\"it's\"")));
    WITH("a\0", strcmp(sexp_str(a, s), "\"a\\u{0}\"") == 0);
    CHECK(ty_char_code((hostile_str){0}) == -1 && ty_chars(a, (hostile_str){0}).len == 0);
    CHECK(!ty_int_of_string(&cx, (hostile_str){0}, ty_no_loc, &n) && !ty_float_of_string(&cx, (hostile_str){0}, ty_no_loc, &f));
    hostile_arena_free(a);
}

/* The inverse of a bijective hash function of integers (splitmix64), which maps had */
static uint64_t unsplitmix(uint64_t x) {
    x = (x ^ x >> 31 ^ x >> 62) * 0x319642b2d24d8ec3u;
    x = (x ^ x >> 27 ^ x >> 54) * 0x96de1b173f119089u;
    return (x ^ x >> 30 ^ x >> 60) - 0x9e3779b97f4a7c15u;
}

/* Keys that a fixed hash function puts in one slot are spread over the table, differently for each
 * secret */
static void test_colliding_keys(void) {
    enum { N = 1 << 14 };
    TyMapTable t = {.secret = ty_secret()}, u = {.secret = ty_random()};
    CHECK(ty_secret() == t.secret && t.secret != u.secret);
    static bool seen[N];
    size_t slots = 0, same = 0;
    for (uint64_t i = 0; i < N; i++) {
        TyMapKey k = {.i = (int64_t)unsplitmix(i << 32)};
        size_t h = ty_map_hash(&t, k) % N;
        slots += !seen[h];
        seen[h] = true;
        same += h == ty_map_hash(&u, k) % N;
    }
    /* (1 - 1/e of the slots, for a random function) */
    CHECK(slots > N / 2 && slots < N * 3 / 4 && same < 20);
    t.str = u.str = true;
    CHECK(ty_map_hash(&t, (TyMapKey){.s = TEXT("a")}) != ty_map_hash(&u, (TyMapKey){.s = TEXT("a")}));
    CHECK(ty_map_hash(&t, (TyMapKey){.s = TEXT("a")}) != ty_map_hash(&t, (TyMapKey){.s = TEXT("b")}));
    CHECK(ty_map_hash(&t, (TyMapKey){.s = TEXT("abcdefgh")}) != ty_map_hash(&t, (TyMapKey){.s = TEXT("abcdefghi")}));

    /* And a map of such keys */
    char *text = malloc(24 * N), *p = text;
    for (uint64_t i = 0; i < N; i++) p += sprintf(p, "%" PRId64 "\n", (int64_t)unsplitmix(i << 32));
    HostileArena *a = hostile_arena_new();
    HostileMap *m = NULL;
    CHECK(hostile_parse_ints(a, text, (size_t)(p - text), NULL, &m, NULL) && hostile_map_len(m) == N);
    hostile_arena_free(a);
    free(text);
}

int main(void) {
    test_colliding_keys();
    test_nul();
    test_strings_without_end();
    test_errors_in_depth();
    return 0;
}
