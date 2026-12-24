/* Every allocation of a parse fails in turn: each failure must end in abort(), never in the use of a
 * null pointer. Includes the parser to replace its allocation functions. */
#include <setjmp.h>
#include <signal.h>
#include <stdlib.h>

/* Allocation number `fails` fails */
static size_t fails, made;

static void *failing_realloc(void *p, size_t n) { return ++made == fails ? NULL : realloc(p, n); }
static void *failing_calloc(size_t n, size_t size) { return ++made == fails ? NULL : calloc(n, size); }

#define realloc failing_realloc
#define calloc failing_calloc
#define malloc use_ty_realloc_instead
/* Without room in the buffers of the search for repairs, its steps allocate too */
#define TY_TRIAL_BUF 1
#include "repair.c"
#undef realloc
#undef calloc
#undef malloc

/* What an aborted parse holds is lost */
const char *__asan_default_options(void);
const char *__asan_default_options(void) { return "detect_leaks=0"; }

static jmp_buf aborted;

static void on_abort(int sig) {
    (void)sig;
    longjmp(aborted, 1);
}

/* Whether each failure in a parse of the text aborts, and there are at least `least` places for one. Without
 * a failure the parse finds `errors` errors, and has a value or not. */
static bool all_abort(const char *text, size_t max, size_t errors, bool has_value, size_t least) {
    volatile size_t aborts = 0;
    for (fails = 1;; fails++) {
        made = 0;
        signal(SIGABRT, on_abort);
        if (setjmp(aborted)) {
            aborts++;
            continue;
        }
        RepairArena *a = repair_arena_new();
        RepairParseOptions options = {.max_errors = max};
        RepairList_stmt v;
        RepairParseError r;
        bool ok = repair_parse_prog(a, text, strlen(text), &options, &v, &r);
        size_t len = strlen(repair_parse_error_string(a, &r));
        repair_arena_free(a);
        if (ok || r.errors.len != errors || r.has_value != has_value || !len) {
            printf("%s: %zu errors, value: %d\n", text, r.errors.len, r.has_value);
            return false;
        }
        /* (Only giving back the end of the array of tokens may fail) */
        if (made < fails) {
            printf("%zu allocations, %zu aborts\n", made, aborts);
            return aborts >= least && aborts >= made - 1;
        }
    }
}

int main(void) {
    /* (14 without those of the search for repairs) */
    bool ok = all_abort("let x 1; print 1 +, 2; { let = 3; print (4; } let ) ( ; print f(1 2);", 0, 6, true, 50);
    /* A lexical error, brackets closed in panic mode, an error that nothing recovers from, and the limit */
    ok = all_abort("{ { { { let $ x } print f(1 2 2 2 2 2 2) $", 0, 3, false, 50) && ok;
    ok = all_abort("{ { { { let $ x } print f(1 2 2 2 2 2 2) $", 1, 1, false, 3) && ok;
    return ok ? 0 : 1;
}
