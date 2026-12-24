#include "growth.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static char *text(char **f, size_t n) {
    size_t size = strlen(f[0]) + strlen(f[2]) + strlen(f[4]) + n * (strlen(f[1]) + strlen(f[3]) + 40) + 1;
    char *s = malloc(size), *p = s;
    for (int k = 0; k < 5; k++) {
        for (size_t i = 0; i < (k % 2 ? n : 1); i++) {
            for (const char *c = f[k]; *c; c++) {
                if (*c == '@') p += sprintf(p, "%zu", i);
                else *p++ = *c == '~' ? '\n' : *c;
            }
        }
    }
    *p = 0;
    return s;
}

static double cost(const char *start, int show, char **f, size_t n) {
    char *s = text(f, n);
    size_t len = strlen(s);
    clock_t t = clock();
    GrowthArena *a = growth_arena_new();
    GrowthParseOptions all = {.max_errors = SIZE_MAX, .max_depth = SIZE_MAX};
    if (strcmp(start, "items") == 0) {
        ITEMS v;
        GrowthParseError r;
        growth_parse_items(a, s, len, &all, &v, &r);
        for (size_t i = 0; show && i < r.errors.len; i++) growth_error_string(a, r.errors.items[i]);
        if (show && r.has_value) growth_sexp_start_items(a, v);
    } else if (strcmp(start, "names") == 0) {
        growth_parse_names(a, s, len, &all, NULL, NULL);
    } else if (strcmp(start, "ints") == 0) {
        growth_parse_ints(a, s, len, &all, NULL, NULL);
    } else if (strcmp(start, "turned") == 0) {
        growth_parse_turned(a, s, len, &all, NULL, NULL);
    } else {
        growth_parse_letters(a, s, len, &all, NULL, NULL);
    }
    growth_arena_free(a);
    double d = (double)(clock() - t) / CLOCKS_PER_SEC;
    free(s);
    return d;
}

int main(int argc, char **argv) {
    static char line[4096];
    FILE *in = fopen(argv[argc - 1], "r");
    while (in && fgets(line, sizeof line, in)) {
        char *f[10], *p = line;
        for (int i = 0; i < 10; i++) {
            f[i] = p;
            p = p + strcspn(p, "\t\n");
            *p++ = 0;
        }
        size_t cap = strtoul(f[3], NULL, 10), n = strtoul(f[9], NULL, 10);
        double one;
        while ((one = cost(f[1], f[2][0] == '1', f + 4, n)) < 0.005 && n < cap) n *= 2;
        printf("%s\t%zu\t%f\t%f\n", f[0], n, one, cost(f[1], f[2][0] == '1', f + 4, 8 * n));
        fflush(stdout);
    }
    return 0;
}
