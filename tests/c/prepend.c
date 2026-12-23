/* Prepending to lists: views of a list stay as they were whatever is prepended to it or to parts of
 * it, and building a list by prepending takes linear memory. Includes the parser to call its
 * internal functions and to count what the arena asks for. */
#include <stdlib.h>

static size_t asked = 0;

static void *counting_realloc(void *p, size_t n) {
    if (!p) asked += n;
    return realloc(p, n);
}

#define realloc counting_realloc
#include "pre.c"
#undef realloc

#define CHECK(cond)                                                                      \
    do {                                                                                 \
        if (!(cond)) {                                                                   \
            fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond);     \
            exit(1);                                                                     \
        }                                                                                \
    } while (0)

static unsigned seed = 1;

static unsigned below(unsigned n) {
    seed = seed * 1103515245u + 12345u;
    return (seed >> 8) % n;
}

/* A stack as a linked list, to compare with */
typedef struct Model {
    int64_t n;
    size_t len;
    const struct Model *up;
} Model;

static const Model *push(PreArena *a, int64_t n, const Model *up) {
    Model *m = pre_arena_alloc(a, sizeof *m);
    *m = (Model){n, up ? up->len + 1 : 1, up};
    return m;
}

static size_t model_len(const Model *m) { return m ? m->len : 0; }

static void check_items(PreList_item l, const Model *m) {
    CHECK(l.len == model_len(m));
    for (size_t i = 0; i < l.len; i++, m = m->up) CHECK(l.items[i]->n == m->n);
}

/* Random pushes, pops, replacements and saves through the parser */
static void test_parser(unsigned nops) {
    PreArena *a = pre_arena_new();
    char *text = malloc(8 * (size_t)nops + 1);
    size_t len = 0, nsaved = 0;
    const Model *st = NULL, **saved = malloc(nops * sizeof *saved);
    for (unsigned i = 0; i < nops; i++) {
        unsigned op = below(10);
        if (op < 6) {
            len += (size_t)sprintf(text + len, "%u ", i);
            st = push(a, i, st);
        } else if (op < 8) {
            len += (size_t)sprintf(text + len, "- ");
            if (st) st = st->up;
        } else if (op < 9) {
            len += (size_t)sprintf(text + len, "=%u ", i);
            if (st) st = push(a, i, st->up);
        } else {
            len += (size_t)sprintf(text + len, "+ ");
            saved[nsaved++] = st;
        }
    }
    PreState *r = NULL;
    PreSyntaxError *err = NULL;
    CHECK(pre_parse_main(a, text, len, &r, &err));
    check_items(r->top, st);
    CHECK(r->saved.len == nsaved);
    for (size_t i = 0; i < nsaved; i++) check_items(r->saved.items[i], saved[nsaved - 1 - i]);
    pre_arena_free(a);
    free(saved);
    free(text);
}

/* Prepending to any part of any list made so far, with items of 1 byte and of 16 */
enum { LISTS = 3000 };

static void test_views(void) {
    static PreList_bool bs[LISTS];
    static PreList_list_item ls[LISTS];
    static const Model *ms[LISTS];
    PreArena *a = pre_arena_new();
    size_t n = 1;
    memset(&bs[0], 0, sizeof bs[0]);
    memset(&ls[0], 0, sizeof ls[0]);
    ms[0] = NULL;
    for (; n < LISTS; n++) {
        /* Mostly the last list, so that some get long */
        size_t from = below(4) ? n - 1 : below((unsigned)n);
        PreList_bool b = bs[from];
        PreList_list_item l = ls[from];
        const Model *m = ms[from];
        for (unsigned drop = below(3) ? 0 : below(4); drop && m; drop--, m = m->up) {
            b = (PreList_bool){b.len - 1, b.items + 1};
            l = (PreList_list_item){l.len - 1, l.items + 1};
        }
        bs[n] = ty_cons_list_bool(a, n % 3 == 0, b);
        ls[n] = ty_cons_list_list_item(a, (PreList_item){n, NULL}, l);
        ms[n] = push(a, (int64_t)n, m);
    }
    for (size_t i = 0; i < n; i++) {
        const Model *m = ms[i];
        CHECK(bs[i].len == model_len(m) && ls[i].len == bs[i].len);
        for (size_t k = 0; k < bs[i].len; k++, m = m->up) {
            CHECK(bs[i].items[k] == (m->n % 3 == 0));
            CHECK(ls[i].items[k].len == (size_t)m->n);
        }
    }
    pre_arena_free(a);
}

/* Lists that grow in turn (more than any small cache of buffers would know), in linear memory */
static void test_memory(void) {
    enum { N = 500, EACH = 2000 };
    static PreList_list_item ls[N];
    memset(ls, 0, sizeof ls);
    PreArena *a = pre_arena_new();
    asked = 0;
    for (size_t k = 0; k < EACH; k++)
        for (size_t i = 0; i < N; i++) ls[i] = ty_cons_list_list_item(a, (PreList_item){k + i, NULL}, ls[i]);
    for (size_t i = 0; i < N; i++)
        for (size_t k = 0; k < EACH; k++) CHECK(ls[i].items[k].len == EACH - 1 - k + i);
    CHECK(asked > 0);
    CHECK(asked < (size_t)10 * N * EACH * sizeof(PreList_item));
    pre_arena_free(a);
}

int main(void) {
    for (unsigned nops = 1; nops < 3000; nops = nops * 2 + 1) test_parser(nops);
    test_parser(20000);
    test_views();
    test_memory();
    return 0;
}
