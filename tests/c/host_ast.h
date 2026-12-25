/* Types written by hand, for host.types. They need nothing of the parser. */
#ifndef HOST_AST_H
#define HOST_AST_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct {
    int line, col, end_line, end_col;
} Span;

typedef enum { PLUS, MINUS } sign;

typedef struct SyntaxLit {
    enum { SYNTAX_LIT_NULL, SYNTAX_LIT_STR, SYNTAX_LIT_INT } kind;
    union {
        struct {
            int64_t value;
        } int_;
        struct {
            const char *value;
        } str;
    };
} SyntaxLit;

typedef struct SyntaxArg {
    const struct expr *value;
    /* NULL: none */
    const char *name;
    Span where;
} SyntaxArg;

enum { EXPR_CALL = 1, EXPR_BINARY, EXPR_VAR, EXPR_CONST };

struct expr {
    Span span;
    unsigned char tag;
    bool seen;
    union {
        struct {
            const SyntaxLit *value;
        } lit;
        struct {
            struct {
                size_t len;
                const char *ptr;
            } id;
        } var;
        struct {
            const struct expr *lhs, *rhs;
            sign op;
        } binary;
        struct {
            const struct expr *callee;
            struct {
                SyntaxArg **items;
                int len;
            } args;
        } call;
    } u;
};

#endif
