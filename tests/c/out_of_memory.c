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

int main(void) {
    static const char text[] = "let x 1; print 1 +, 2; { let = 3; print (4; } let ) ( ; print f(1 2);";
    volatile size_t aborts = 0;
    for (fails = 1;; fails++) {
        made = 0;
        signal(SIGABRT, on_abort);
        if (setjmp(aborted)) {
            aborts++;
            continue;
        }
        RepairArena *a = repair_arena_new();
        RepairProgResult r = repair_try_parse_prog(a, text, sizeof text - 1);
        repair_arena_free(a);
        if (r.errors.len != 6) return 1;
        /* (Only giving back the end of the array of tokens may fail) */
        if (made < fails) {
            printf("%zu allocations, %zu aborts\n", made, aborts);
            /* (14 without those of the search for repairs) */
            return aborts > 50 && aborts >= made - 1 ? 0 : 1;
        }
    }
}
