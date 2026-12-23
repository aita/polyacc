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
    HostileItemsResult r = hostile_try_parse_items(a, text, 9 * N - 1);
    CHECK(!r.accepted && r.errors.len == N + 1);
    CHECK(asked > 0 && asked < 5000 * (size_t)N);
    hostile_arena_free(a);
    free(text);
}

/* A NUL character is an error where it is; it does not cut a string short, which would make different
 * tokens equal */
static void test_nul(void) {
    static const struct {
        const char *text;
        size_t len;
        const char *errors[3];
    } cases[] = {
#define TEXT(s) s, sizeof s - 1
        {TEXT("\"a\0b\" \"a\0c\""), {"1:3: NUL character in the input", "1:9: NUL character in the input", "1:11: unexpected character '\"'"}},
        {TEXT("\0"), {"1:1: NUL character in the input"}},
        {TEXT("a # b\0\n\0 c"), {"1:6: NUL character in the input", "2:1: NUL character in the input"}},
        {TEXT("a \"\n\0"), {"1:3: unexpected character '\"'", "2:1: NUL character in the input"}},
        {TEXT("a \"b\""), {NULL}},
    };
    for (size_t i = 0; i < sizeof cases / sizeof *cases; i++) {
        HostileArena *a = hostile_arena_new();
        HostileTokens ts = hostile_tokenize(a, cases[i].text, cases[i].len);
        size_t n = 0;
        for (size_t k = 0; k < ts.len; k++) {
            HostileToken t = ts.items[k];
            CHECK(t.loc.end.offset <= cases[i].len);
            if (t.kind != HOSTILE_TOK_ERROR) {
                CHECK(strlen(t.text) == t.loc.end.offset - t.loc.start.offset);
                continue;
            }
            CHECK(n < 3 && cases[i].errors[n] && strcmp(hostile_error_string(a, t.value), cases[i].errors[n]) == 0);
            n++;
        }
        CHECK(n == 3 || !cases[i].errors[n]);
        HostileMap *m = NULL;
        HostileSyntaxError *e = NULL;
        CHECK(hostile_parse_names(a, cases[i].text, cases[i].len, &m, &e) == (n == 0));
        CHECK(n == 0 || strcmp(hostile_error_string(a, e), cases[i].errors[0]) == 0);
        hostile_arena_free(a);
    }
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
    CHECK(ty_map_hash(&t, (TyMapKey){.s = "a"}) != ty_map_hash(&u, (TyMapKey){.s = "a"}));
    CHECK(ty_map_hash(&t, (TyMapKey){.s = "a"}) != ty_map_hash(&t, (TyMapKey){.s = "b"}));
    CHECK(ty_map_hash(&t, (TyMapKey){.s = "abcdefgh"}) != ty_map_hash(&t, (TyMapKey){.s = "abcdefghi"}));

    /* And a map of such keys */
    char *text = malloc(24 * N), *p = text;
    for (uint64_t i = 0; i < N; i++) p += sprintf(p, "%" PRId64 "\n", (int64_t)unsplitmix(i << 32));
    HostileArena *a = hostile_arena_new();
    HostileMap *m = NULL;
    HostileSyntaxError *e = NULL;
    CHECK(hostile_parse_ints(a, text, (size_t)(p - text), &m, &e) && hostile_map_len(m) == N);
    hostile_arena_free(a);
    free(text);
}

int main(void) {
    test_colliding_keys();
    test_nul();
    test_errors_in_depth();
    return 0;
}
