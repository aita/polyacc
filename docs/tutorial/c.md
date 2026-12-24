# The tutorial in C

The programs of the [tutorial](../tutorial.md), step by step, in C. You need a C11 compiler, here
`gcc`.

Work in the directory where your `calc.polypact` is. To start somewhere in the middle, take the spec
from this directory: [`step5.polypact`](step5.polypact), say, is `calc.polypact` after step 5. The API
is described in the [reference](../reference/c.md).

## Step 1

<!-- copy docs/tutorial/step1.polypact calc.polypact -->

The parser is `calc.h` and `calc.c`. All its names start with `calc_`, `Calc` or `CALC_`. What it
makes lives in an arena, and is freed with it.

```c file=tokens.c
#include <stdio.h>
#include <string.h>

#include "calc.h"

int main(void) {
    const char *text = "12 345";
    CalcArena *arena = calc_arena_new();
    CalcTokens tokens = calc_tokenize(arena, text, strlen(text));
    for (size_t i = 0; i < tokens.len; i++) {
        CalcToken t = tokens.items[i];
        printf("%s %d \"%s\"", calc_loc_string(arena, t.loc), t.kind, t.text.ptr);
        if (t.kind == CALC_TOK_NUM) printf(" %lld", (long long)*(int64_t *)t.value);
        printf("\n");
    }
    calc_arena_free(arena);
    return 0;
}
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (4 states, 2 productions)
wrote ./calc.c (4 states, 2 productions)
$ gcc -std=c11 -Wall -Wextra -o tokens tokens.c calc.c
$ ./tokens
1:1-1:3 2 "12" 12
1:4-1:7 2 "345" 345
1:7-1:7 0 ""
```

`kind` is one of the constants `CALC_TOK_...`. `value` points to the value of the token. A string has a
length and a pointer: `t.text.len` and `t.text.ptr`.

## Step 2

<!-- copy docs/tutorial/step2.polypact calc.polypact -->

```c file=calculate.c
#include <stdio.h>
#include <string.h>

#include "calc.h"

int main(void) {
    const char *text = "1 + 2 * (3 - -4)";
    CalcArena *arena = calc_arena_new();
    int64_t value;
    CalcParseError error;
    if (calc_parse_program(arena, text, strlen(text), NULL, &value, &error)) {
        printf("%lld\n", (long long)value);
    } else {
        printf("%s\n", calc_parse_error_string(arena, &error));
    }
    calc_arena_free(arena);
    return 0;
}
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (20 states, 11 productions)
wrote ./calc.c (20 states, 11 productions)
$ gcc -std=c11 -Wall -Wextra -o calculate calculate.c calc.c
$ ./calculate
15
```

`int` is `int64_t` in C. The `NULL` stands for the options of the parse, which are the defaults then.

## Step 3

<!-- copy docs/tutorial/step3.polypact calc.polypact -->

A variant type such as `Expr` is a pointer to a struct with a `tag`, a location, and a union `u`
with a member for each constructor. Parts without a name are called `f0`, `f1` and so on.

```c file=evaluate.c
#include <stdio.h>
#include <string.h>

#include "calc.h"

static int64_t evaluate(const CalcExpr *e) {
    switch (e->tag) {
    case CALC_EXPR_NUM:
        return e->u.num.f0;
    case CALC_EXPR_NEG:
        return -evaluate(e->u.neg.f0);
    case CALC_EXPR_BIN: {
        int64_t a = evaluate(e->u.bin.lhs), b = evaluate(e->u.bin.rhs);
        switch (e->u.bin.op) {
        case CALC_OP_ADD: return a + b;
        case CALC_OP_SUB: return a - b;
        case CALC_OP_MUL: return a * b;
        case CALC_OP_DIV: return a / b;
        }
    }
    }
    return 0;
}

int main(void) {
    const char *text = "1 + 2 * 3";
    CalcArena *arena = calc_arena_new();
    CalcExpr *tree;
    CalcParseError error;
    if (calc_parse_program(arena, text, strlen(text), NULL, &tree, &error)) {
        printf("%s\n", calc_sexp_expr(arena, tree));
        printf("%lld\n", (long long)evaluate(tree));
    } else {
        printf("%s\n", calc_parse_error_string(arena, &error));
    }
    calc_arena_free(arena);
    return 0;
}
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (20 states, 11 productions)
wrote ./calc.c (20 states, 11 productions)
$ gcc -std=c11 -Wall -Wextra -o evaluate evaluate.c calc.c
$ ./evaluate
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
7
```

## Step 4

The types have not changed, so the program of step 3 works with the new parser as it is.

## Step 5

<!-- copy docs/tutorial/step5.polypact calc.polypact -->

The location is the member `loc`.

```c file=interpret.c
#include <stdio.h>
#include <stdlib.h>

#include "calc.h"

static struct { calc_str name; int64_t value; } names[100];
static size_t defined = 0;

static void fail(CalcPos pos, const char *what) {
    printf("%zu:%zu: %s\n", pos.line, pos.col, what);
    exit(0);
}

static int64_t evaluate(const CalcExpr *e) {
    switch (e->tag) {
    case CALC_EXPR_NUM:
        return e->u.num.f0;
    case CALC_EXPR_VAR:
        for (size_t i = defined; i-- > 0;)
            if (calc_str_eq(names[i].name, e->u.var.f0)) return names[i].value;
        fail(e->loc.start, "undefined name");
        break;
    case CALC_EXPR_NEG:
        return -evaluate(e->u.neg.f0);
    case CALC_EXPR_BIN: {
        int64_t a = evaluate(e->u.bin.lhs), b = evaluate(e->u.bin.rhs);
        switch (e->u.bin.op) {
        case CALC_OP_ADD: return a + b;
        case CALC_OP_SUB: return a - b;
        case CALC_OP_MUL: return a * b;
        case CALC_OP_DIV:
            if (b == 0) fail(e->loc.start, "division by zero");
            return a / b;
        }
    }
    }
    return 0;
}

int main(int argc, char **argv) {
    static char text[10000];
    FILE *f = fopen(argv[argc - 1], "rb");
    if (!f) return 1;
    size_t len = fread(text, 1, sizeof text, f);
    fclose(f);
    CalcArena *arena = calc_arena_new();
    CalcList_stmt program;
    CalcParseError error;
    if (!calc_parse_program(arena, text, len, NULL, &program, &error)) {
        printf("%s\n", calc_parse_error_string(arena, &error));
        return 1;
    }
    for (size_t i = 0; i < program.len; i++) {
        const CalcStmt *s = program.items[i];
        switch (s->tag) {
        case CALC_STMT_LET:
            if (defined == 100) fail(s->loc.start, "too many names");
            names[defined].value = evaluate(s->u.let.f1);
            names[defined++].name = s->u.let.f0;
            break;
        case CALC_STMT_PRINT:
            printf("%lld\n", (long long)evaluate(s->u.print.f0));
            break;
        }
    }
    calc_arena_free(arena);
    return 0;
}
```

With `area.calc` from the tutorial:

```calc file=area.calc
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
print height / (width - 4);
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (29 states, 15 productions)
wrote ./calc.c (29 states, 15 productions)
$ gcc -std=c11 -Wall -Wextra -o interpret interpret.c calc.c
$ ./interpret area.calc
52
4:7: division by zero
```

## Step 6

<!-- copy docs/tutorial/step6.polypact calc.polypact -->

```c file=errors.c
#include <stdio.h>
#include <string.h>

#include "calc.h"

int main(void) {
    const char *text = "let x = ;";
    CalcArena *arena = calc_arena_new();
    CalcList_stmt program;
    CalcParseError error;
    if (!calc_parse_program(arena, text, strlen(text), NULL, &program, &error)) {
        const CalcSyntaxError *e = error.errors.items[0];
        printf("%s\n", calc_error_string(arena, e));
        printf("%zu %zu\n", e->loc.start.line, e->loc.start.col);
        printf("%s\n", e->message.ptr);
        printf("found: %s\n", e->found.ptr);
        printf("expected:");
        for (size_t i = 0; i < e->expected.len; i++) printf(" %s", e->expected.items[i].ptr);
        printf("\n");
    }
    calc_arena_free(arena);
    return 0;
}
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (29 states, 15 productions)
wrote ./calc.c (29 states, 15 productions)
$ gcc -std=c11 -Wall -Wextra -o errors errors.c calc.c
$ ./errors
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM NAME "-" "("
```

## Step 7

<!-- copy docs/tutorial/step7.polypact calc.polypact -->

```c file=recover.c
#include <stdio.h>

#include "calc.h"

int main(int argc, char **argv) {
    static char text[10000];
    const char *name = argv[argc - 1];
    FILE *f = fopen(name, "rb");
    if (!f) return 1;
    size_t len = fread(text, 1, sizeof text, f);
    fclose(f);
    CalcArena *arena = calc_arena_new();
    CalcList_stmt program;
    CalcParseError error;
    calc_parse_program(arena, text, len, NULL, &program, &error);
    for (size_t i = 0; i < error.errors.len; i++) printf("%s:%s\n", name, calc_error_string(arena, error.errors.items[i]));
    if (error.has_value) printf("%zu statements\n", program.len);
    calc_arena_free(arena);
    return 0;
}
```

With `wrong.calc` from the tutorial:

```calc file=wrong.calc
let a = 2
let b = a * ;
print (a + b;
print b;
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (31 states, 17 productions)
wrote ./calc.c (31 states, 17 productions)
$ gcc -std=c11 -Wall -Wextra -o recover recover.c calc.c
$ ./recover wrong.calc
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

## Step 8

<!-- copy docs/tutorial/step8.polypact calc.polypact -->

In a spec with diagnostics, the options have the levels. What is zero keeps the level of the check.

```c file=diagnose.c
#include <stdio.h>
#include <string.h>

#include "calc.h"

static const char *source = "let a = 2; print a + b; print a / 0;";

int main(void) {
    CalcArena *arena = calc_arena_new();
    CalcList_stmt program;
    CalcParseError error;
    calc_parse_program(arena, source, strlen(source), NULL, &program, &error);
    for (size_t i = 0; i < error.diagnostics.len; i++) {
        CalcReport r = error.diagnostics.items[i];
        printf("%zu:%zu: %s: %s\n", r.loc.start.line, r.loc.start.col, calc_level_name(r.level), r.message.ptr);
        const CalcDiagnostic *d = r.diagnostic;
        if (d && d->tag == CALC_DIAGNOSTIC_UNDEFINEDNAME) printf("  the name is %s\n", d->u.undefined_name.f0.ptr);
    }

    CalcParseOptions options = {.levels = {.undefined_name = CALC_LEVEL_WARNING, .division_by_zero = CALC_LEVEL_NONE}};
    bool ok = calc_parse_program(arena, source, strlen(source), &options, &program, &error);
    printf("%zu %s\n", error.diagnostics.len, ok ? "true" : "false");
    calc_arena_free(arena);
    return 0;
}
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (31 states, 17 productions)
wrote ./calc.c (31 states, 17 productions)
$ gcc -std=c11 -Wall -Wextra -o diagnose diagnose.c calc.c
$ ./diagnose
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
1 true
```

## Step 9

<!-- copy docs/tutorial/step9.polypact calc.polypact -->

The options have the features too.

```c file=features.c
#include <stdio.h>
#include <string.h>

#include "calc.h"

int main(void) {
    const char *text = "print 2 ** 10;  // 1024";
    CalcParseOptions options = {.features = {.power = true, .comments = CALC_COMMENTS_SLASHES}};
    CalcArena *arena = calc_arena_new();
    CalcList_stmt program;
    CalcParseError error;
    if (calc_parse_program(arena, text, strlen(text), &options, &program, &error))
        printf("%s\n", calc_sexp_start_program(arena, program));
    else
        printf("%s\n", calc_parse_error_string(arena, &error));
    calc_arena_free(arena);
    return 0;
}
```

```console
$ polypact build calc.polypact --target c
wrote ./calc.h (64 states in 2 tables, 18 productions)
wrote ./calc.c (64 states in 2 tables, 18 productions)
$ gcc -std=c11 -Wall -Wextra -o features features.c calc.c
$ ./features
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```
