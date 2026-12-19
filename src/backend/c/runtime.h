/* ------------------------------------------------------------------------
 * polyacc runtime (C), public part. Generated code; do not edit.
 * ------------------------------------------------------------------------ */

/* A source position. offset is a UTF-8 byte offset; line / col are 1-based (col counts characters). */
typedef struct {
    size_t offset;
    size_t line;
    size_t col;
} TyPPos;

/* Half-open range [start, end). */
typedef struct {
    TyPPos start;
    TyPPos end;
} TyPLoc;

/* Arena: every value, string and parser state lives in one arena and is freed with it. */
typedef struct TyPArena TyPArena;

TyPArena *tyP_arena_new(void);
void tyP_arena_free(TyPArena *a);
/* Zero-initialized memory that lives as long as the arena. Aborts when out of memory. */
void *tyP_arena_alloc(TyPArena *a, size_t n);
/* Copy of a NUL-terminated string in the arena. */
const char *tyP_arena_strdup(TyPArena *a, const char *s);

/* List of strings. */
typedef struct {
    size_t len;
    const char **items;
} TyPList_str;

/* One lexical, syntax, or semantic-action error.
 * It is also the value of the `error` symbol in actions (the spec type `SyntaxError`).
 * found is the display name of the offending token ("" for action errors). */
typedef struct TyPSyntaxError {
    TyPLoc loc;
    const char *message;
    TyPList_str expected;
    const char *found;
} TyPSyntaxError;

/* List of errors, in input order. */
typedef struct {
    size_t len;
    TyPSyntaxError **items;
} TyPErrors;

/* "line:col: message" in the arena. */
const char *tyP_error_string(TyPArena *a, const TyPSyntaxError *e);
/* Canonical S-expression of an error, in the arena. */
const char *tyP_sexp_syntax_error(TyPArena *a, const TyPSyntaxError *e);
/* "l:c-l:c" in the arena. */
const char *tyP_loc_string(TyPArena *a, TyPLoc loc);

/* One token. kind is a TYP_TOK_* constant. value points to the token's value
 * (e.g. an int64_t for an int token, a const char * for a string token), or is NULL.
 * Kind 1 (ERROR) carries a TyPSyntaxError *. */
typedef struct {
    int kind;
    void *value;
    TyPLoc loc;
    const char *text;
} TyPToken;

typedef struct {
    size_t len;
    TyPToken *items;
} TyPTokens;

typedef struct TyPExterns TyPExterns;
