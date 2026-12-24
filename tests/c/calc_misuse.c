/* A lifetime misuse that AddressSanitizer must catch: reading a parse result after its arena was reset
   (argv[1] is "reset") or freed ("free"). Expected to abort with a report. */
#include "calc.h"

#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    (void)argc;
    const char *text = "def name(x) = x; name(1)";
    CalcArena *a = calc_arena_new();
    CalcProgram *p;
    if (!calc_parse_program(a, text, strlen(text), NULL, &p, NULL)) return 2;
    if (strcmp(argv[1], "reset") == 0) {
        calc_arena_reset(a);
    } else {
        calc_arena_free(a);
    }
    printf("%p\n", (void *)p->main_);
    return 0;
}
