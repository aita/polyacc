/* usage: fuzz SEEDS WORDS RUNS SECONDS SEED MAXLEN | fuzz INPUT
 *
 * SEEDS and WORDS are files of records (length as 4 bytes, little-endian, and bytes): inputs to start from,
 * and texts to insert. An input is kept as another seed if it reaches code that no other did, or reaches
 * it another number of times. Runs until both RUNS inputs were tried and SECONDS of CPU time have passed.
 * What the sanitizers, a check of the harness or the time limit find ends the program, with the input on
 * standard error and in the file `finding`; `fuzz finding` tries that input again. */
#define _GNU_SOURCE
#include "engine.h"

#include <signal.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

enum { MAP = 1 << 16, MAX = 1 << 16, SLOW = 20 /* seconds of CPU time for one input */ };

void __sanitizer_set_death_callback(void (*callback)(void));

static uint8_t map[MAP], seen[MAP];
static uint32_t prev;
static uint8_t cur[MAX];
static size_t cur_len, max_len = MAX - 1;
static unsigned long long runs;
static Rnd rnd;

__attribute__((no_sanitize("address", "undefined"))) void __sanitizer_cov_trace_pc(void) {
    uint32_t pc = (uint32_t)((uintptr_t)__builtin_return_address(0) * 2654435761u >> 16) & (MAP - 1);
    map[pc ^ prev]++;
    prev = pc >> 1;
}

static void report(void) {
    static bool done;
    if (done) return;
    done = true;
    FILE *f = fopen("finding", "wb");
    if (f) {
        fwrite(cur, 1, cur_len, f);
        fclose(f);
    }
    fprintf(stderr, "\nFINDING after %llu inputs, start and configuration %d, the text: \"", runs, cur_len ? cur[0] : 0);
    for (size_t i = 1; i < cur_len; i++) {
        uint8_t c = cur[i];
        if (c == '"' || c == '\\') fprintf(stderr, "\\%c", c);
        else if (c >= 32 && c < 127) fputc(c, stderr);
        else fprintf(stderr, "\\%03o", c);
    }
    fprintf(stderr, "\"\n");
}

_Noreturn void fuzz_finding(const char *file, int line, const char *what) {
    fprintf(stderr, "%s:%d: check failed: %s\n", file, line, what);
    report();
    _exit(3);
}

static void on_abort(int sig) {
    (void)sig;
    fprintf(stderr, "aborted\n");
    report();
    _exit(4);
}

/* Each second of CPU time */
static void on_tick(int sig) {
    static unsigned long long last = ~0ull;
    static int ticks;
    (void)sig;
    if (getppid() == 1) _exit(6); /* the test was stopped */
    ticks = runs == last ? ticks + 1 : 0;
    last = runs;
    if (ticks < SLOW) return;
    fprintf(stderr, "too slow\n");
    report();
    _exit(5);
}

typedef struct {
    size_t len;
    uint8_t *data;
} Item;

typedef struct {
    size_t len, cap;
    Item *items;
} Items;

static Items seeds, words;

static void add(Items *v, const uint8_t *data, size_t len) {
    if (v->len == v->cap) {
        v->cap = v->cap ? 2 * v->cap : 256;
        v->items = realloc(v->items, v->cap * sizeof *v->items);
        if (!v->items) abort();
    }
    uint8_t *copy = malloc(len + 1);
    if (!copy) abort();
    memcpy(copy, data, len);
    v->items[v->len++] = (Item){len, copy};
}

/* Try the current input: whether it reached something new */
static bool try(void) {
    memset(map, 0, sizeof map);
    prev = 0;
    /* (A copy of the exact size, so that a read past its end is found) */
    uint8_t *data = malloc(cur_len ? cur_len : 1);
    if (!data) abort();
    memcpy(data, cur, cur_len);
    fuzz_one(data, cur_len);
    free(data);
    runs++;
    bool found = false;
    for (size_t i = 0; i < MAP; i++) {
        uint8_t n = map[i];
        if (!n) continue;
        uint8_t bit = n >= 128 ? 128 : n >= 32 ? 64 : n >= 16 ? 32 : n >= 8 ? 16 : n >= 4 ? 8 : n == 3 ? 4 : n;
        if (bit & ~seen[i]) {
            seen[i] |= bit;
            found = true;
        }
    }
    return found;
}

static void load(Items *v, const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) {
        perror(path);
        exit(1);
    }
    uint8_t n[4];
    static uint8_t buf[MAX];
    while (fread(n, 1, 4, f) == 4) {
        size_t len = n[0] | (size_t)n[1] << 8 | (size_t)n[2] << 16 | (size_t)n[3] << 24;
        if (len > MAX || fread(buf, 1, len, f) != len) abort();
        add(v, buf, len);
    }
    fclose(f);
}

static void insert(size_t at, const uint8_t *data, size_t len) {
    static uint8_t copy[MAX];
    if (cur_len + len > max_len) return;
    memcpy(copy, data, len);
    memmove(cur + at + len, cur + at, cur_len - at);
    memcpy(cur + at, copy, len);
    cur_len += len;
}

static void erase(size_t at, size_t len) {
    memmove(cur + at, cur + at + len, cur_len - at - len);
    cur_len -= len;
}

static uint32_t below(size_t n) { return rnd_below(&rnd, n); }

static void mutate(void) {
    /* The input at i, and a piece of it from there */
    size_t i = 1 + below(cur_len), len = 1 + below(below(4) ? 8 : 64);
    if (len > cur_len - i) len = cur_len - i;
    switch (below(10)) {
    case 0:
        if (len) cur[i] ^= (uint8_t)(1 << below(8));
        break;
    case 1:
        if (len) cur[i] = (uint8_t)below(256);
        break;
    case 2: erase(i, len); break;
    case 3:
    case 4:
    case 5: {
        const Item *w = &words.items[below(words.len)];
        if (below(2) && i > 1) insert(i, (const uint8_t *)" ", 1);
        insert(i, w->data, w->len);
        break;
    }
    case 6: {
        const Item *s = &seeds.items[below(seeds.len)];
        if (s->len < 2) break;
        size_t from = 1 + below(s->len - 1), n = 1 + below(40);
        insert(i, s->data + from, n < s->len - from ? n : s->len - from);
        break;
    }
    case 7: insert(i, cur + i, len); break;
    case 8:
        /* Now and then so often that values and stacks get deep */
        for (uint32_t k = below(8) ? 0 : below(below(4) ? 60 : 4000); k > 0 && cur_len + len <= max_len; k--) insert(i, cur + i, len);
        break;
    case 9:
        if (below(3) == 0) cur_len = i;
        else if (below(8) == 0) cur[0] = (uint8_t)below(256);
        break;
    }
}

int main(int argc, char **argv) {
    __sanitizer_set_death_callback(report);
    signal(SIGABRT, on_abort);
    signal(SIGPROF, on_tick);
    setitimer(ITIMER_PROF, &(struct itimerval){{1, 0}, {1, 0}}, NULL);
    if (argc == 2) {
        FILE *f = fopen(argv[1], "rb");
        if (!f) return 1;
        cur_len = fread(cur, 1, MAX, f);
        fclose(f);
        /* (Twice: in a new arena, and in one that was used before) */
        try();
        try();
        printf("nothing found\n");
        return 0;
    }
    if (argc != 7) return 1;
    load(&seeds, argv[1]);
    load(&words, argv[2]);
    unsigned long long want = strtoull(argv[3], NULL, 10);
    double seconds = strtod(argv[4], NULL);
    rnd.s = strtoull(argv[5], NULL, 10) * 0x9E3779B97F4A7C15u | 1;
    max_len = strtoul(argv[6], NULL, 10);
    size_t given = seeds.len;
    for (size_t k = 0; k < given; k++) {
        cur_len = seeds.items[k].len < max_len ? seeds.items[k].len : max_len;
        memcpy(cur, seeds.items[k].data, cur_len);
        try();
    }
    while (runs < want || (double)clock() / CLOCKS_PER_SEC < seconds) {
        /* One of the newest inputs now and then: they are near code that was reached last */
        size_t n = seeds.len, k = below(4) ? below(n) : n - 1 - below(n < 16 ? n : 16);
        cur_len = seeds.items[k].len < max_len ? seeds.items[k].len : max_len;
        memcpy(cur, seeds.items[k].data, cur_len);
        for (uint32_t m = 1 + below(5); m > 0; m--) mutate();
        if (try()) add(&seeds, cur, cur_len);
    }
    size_t edges = 0;
    for (size_t i = 0; i < MAP; i++) edges += seen[i] != 0;
    printf("%llu inputs, %zu kept, %zu edges, %.1f s\n", runs, seeds.len - given, edges, (double)clock() / CLOCKS_PER_SEC);
    return 0;
}
