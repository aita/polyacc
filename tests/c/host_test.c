/* The parser of tests/ocaml/host.polypact with host.types: the output is that of host_test.ml. */
#include "host.h"

#include <inttypes.h>
#include <stdio.h>
#include <string.h>

static void loc(Span s) {
    printf("%d:%d-%d:%d", s.line, s.col, s.end_line, s.end_col);
}

static void expr(const struct expr *e) {
    switch (e->tag) {
    case EXPR_CONST: {
        const SyntaxLit *l = e->u.lit.value;
        if (l->kind == SYNTAX_LIT_INT) printf("%" PRId64, l->int_.value);
        else if (l->kind == SYNTAX_LIT_STR) printf("\"%s\"", l->str.value);
        else printf("null");
        break;
    }
    case EXPR_VAR: printf("%.*s", (int)e->u.var.id.len, e->u.var.id.ptr); break;
    case EXPR_BINARY:
        printf("(");
        expr(e->u.binary.lhs);
        printf(e->u.binary.op == PLUS ? " + " : " - ");
        expr(e->u.binary.rhs);
        printf(")");
        break;
    default:
        expr(e->u.call.callee);
        printf("(");
        for (int i = 0; i < e->u.call.args.len; i++) {
            const SyntaxArg *a = e->u.call.args.items[i];
            printf("%s%s=", i ? ", " : "", a->name ? a->name : "_");
            expr(a->value);
            printf(" in ");
            loc(a->where);
        }
        printf(")");
    }
    printf("@");
    loc(e->span);
}

static void show(const stmt *s) {
    switch (s->kind) {
    case STMT_LET:
        printf("let %s = ", s->let.name);
        expr(s->let.value);
        break;
    case STMT_EVAL: expr(s->eval.value); break;
    case STMT_BLOCK:
        printf("{");
        for (size_t i = 0; i < s->block.body.len; i++) {
            if (i) printf("; ");
            show(s->block.body.items[i]);
        }
        printf("}");
    }
    printf("@");
    loc(s->loc);
}

static const char *known(void *ctx, HostArena *a, host_str name, struct expr *e, bool *out) {
    (void)ctx, (void)a;
    *out = strcmp(name.ptr, "old") == 0 || (e->tag == EXPR_CONST && e->u.lit.value->kind == SYNTAX_LIT_NULL);
    return NULL;
}

int main(void) {
    static const char *const texts[] = {"let x = 1 + 2 - y;\n{ f(1, a = \"s\")(null); }", "let old =\n  0 + f(a = 1);", "1 ! 2; a ! b = 3;", "let x = null; 1 +;"};
    HostExterns externs = {.known = known};
    HostArena *arena = host_arena_new();
    for (size_t t = 0; t < sizeof texts / sizeof *texts; t++) {
        HostList_stmt v;
        HostParseError err;
        if (!host_parse_stmts(arena, texts[t], strlen(texts[t]), &externs, NULL, &v, &err)) {
            for (size_t i = 0; i < err.errors.len; i++) printf("%s\n", host_error_string(arena, err.errors.items[i]));
            continue;
        }
        for (size_t i = 0; i < v.len; i++) {
            show(v.items[i]);
            printf("\n");
        }
        printf("[");
        for (size_t i = 0; i < v.len; i++) printf("%s%s", i ? " " : "", host_sexp_stmt(arena, v.items[i]));
        printf("]\n");
        host_arena_reset(arena);
    }
    /* A value that the program makes */
    struct expr *e = host_expr_const(arena, (HostLoc){0}, host_lit_str(arena, (HostLoc){0}, host_str_of("a")));
    bool ok = strcmp(host_sexp_expr(arena, e), "(Const (Str \"a\"))") == 0 && strcmp(host_sexp_op(arena, PLUS), "Add") == 0;
    host_arena_free(arena);
    return ok ? 0 : 1;
}
