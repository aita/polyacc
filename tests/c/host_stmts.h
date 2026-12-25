#ifndef HOST_STMTS_H
#define HOST_STMTS_H

#include "host_ast.h"

typedef struct stmt stmt;

struct stmt {
    enum { STMT_LET, STMT_EVAL, STMT_BLOCK } kind;
    Span loc;
    union {
        struct {
            char *name;
            struct expr *value;
        } let;
        struct {
            struct expr *value;
        } eval;
        struct {
            struct {
                stmt *const *items;
                size_t len;
            } body;
        } block;
    };
};

#endif
