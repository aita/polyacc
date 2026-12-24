/* A small coverage-guided fuzzing engine for the generated C and C++ parsers (tests/fuzz.rs), which needs
 * no more than -fsanitize-coverage=trace-pc of the compiler. */
#ifndef ENGINE_H
#define ENGINE_H
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#ifdef __cplusplus
extern "C" {
#endif

/* The harness: try one input. Its first byte selects the start rule and the configuration. */
void fuzz_one(const uint8_t *data, size_t size);

/* The harness found a wrong result: report the input and exit. */
#if defined(__cplusplus)
[[noreturn]]
#else
_Noreturn
#endif
void fuzz_finding(const char *file, int line, const char *what);

#define CHECK(cond)                                          \
    do {                                                     \
        if (!(cond)) fuzz_finding(__FILE__, __LINE__, #cond); \
    } while (0)

/* Pseudo-random numbers for the choices of a harness, which depend only on the input */
typedef struct {
    uint64_t s;
} Rnd;

static inline uint32_t rnd_below(Rnd *r, size_t n) {
    r->s ^= r->s << 13;
    r->s ^= r->s >> 7;
    r->s ^= r->s << 17;
    return n ? (uint32_t)((r->s >> 11) % n) : 0;
}

static inline Rnd rnd_of(const uint8_t *data, size_t size) {
    Rnd r = {1469598103934665603u};
    for (size_t i = 0; i < size; i++) r.s = (r.s ^ data[i]) * 1099511628211u;
    r.s |= 1;
    return r;
}

/* A limit of the nesting of values for a parse: often the default, or few levels */
static inline size_t rnd_depth(Rnd *r) {
    static const size_t depths[] = {0, 0, 0, 1, 2, 3, 7, 1500};
    return depths[rnd_below(r, sizeof depths / sizeof *depths)];
}

#ifdef __cplusplus
}
#endif
#endif
