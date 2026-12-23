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
/* Empty the arena, for the next parse: everything in it is gone, but it keeps its largest piece of
   memory, which saves asking the system for it again. */
void tyP_arena_reset(TyPArena *a);
/* Zero-initialized memory that lives as long as the arena. Aborts when out of memory. */
void *tyP_arena_alloc(TyPArena *a, size_t n);
/* Copy of a NUL-terminated string in the arena. */
const char *tyP_arena_strdup(TyPArena *a, const char *s);

/* A persistent map (Map<K, V> in the spec), opaque; NULL is the empty map. Values of every Map
   type have this C type. */
typedef struct TyPMap TyPMap;
/* The number of entries. */
size_t tyP_map_len(TyPMap *m);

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

/* The level of a report of a `#[check]` function. TYP_LEVEL_DEFAULT, in Levels, keeps the level the
 * check function reports a diagnostic at. */
typedef enum { TYP_LEVEL_DEFAULT, TYP_LEVEL_NONE, TYP_LEVEL_WARNING, TYP_LEVEL_ERROR } TyPLevel;

/* "none", "warning" or "error" ("default" for TYP_LEVEL_DEFAULT). */
const char *tyP_level_name(TyPLevel level);

/* A `diagnostic` declaration: its code ("" if it has none) and its name in kebab-case
 * (`duplicate-case`). */
typedef struct {
    const char *code;
    const char *name;
} TyPDiagnosticInfo;

/* What a `#[check]` function reported (`error(d, msg, loc: l)`): the level (never
 * TYP_LEVEL_NONE), the diagnostic if one was given (a pointer to the spec's `Diagnostic` type, else
 * NULL), the message and where. */
typedef struct {
    TyPLevel level;
    void *diagnostic;
    const char *message;
    TyPLoc loc;
} TyPReport;

/* Reports, in the order the check function made them. */
typedef struct {
    size_t len;
    TyPReport *items;
} TyPReports;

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
