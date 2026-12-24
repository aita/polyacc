/* ------------------------------------------------------------------------
 * polypact runtime (C), public part. Generated code; do not edit.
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

/* A string value: len bytes of UTF-8 at ptr, which may have NUL characters among them. After those that
 * a parser makes there is one more, ptr[len], so printf("%s", s.ptr) works; those that you make need
 * not have it. {0} is an empty string, with a ptr that is NULL. (What is only for people to read, such
 * as tyP_error_string, is a plain C string.) */
typedef struct {
    const char *ptr;
    size_t len;
} tyP_str;

/* The string at a NUL-terminated s. It is not copied, so s must stay for as long as the result is used. */
tyP_str tyP_str_of(const char *s);
/* Whether two strings have the same bytes. */
bool tyP_str_eq(tyP_str a, tyP_str b);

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
tyP_str tyP_arena_strdup(TyPArena *a, const char *s);
/* Copy of n bytes in the arena, with a NUL after them. */
tyP_str tyP_arena_strndup(TyPArena *a, const char *s, size_t n);

/* A persistent map (Map<K, V> in the spec), opaque; NULL is the empty map. Values of every Map
   type have this C type. */
typedef struct TyPMap TyPMap;
/* The number of entries. */
size_t tyP_map_len(TyPMap *m);

/* List of strings. */
typedef struct {
    size_t len;
    tyP_str *items;
} TyPList_str;

/* One lexical, syntax, or semantic-action error.
 * It is also the value of the `error` symbol in actions (the spec type `SyntaxError`).
 * found is the display name of the offending token (empty for action errors). */
typedef struct TyPSyntaxError {
    TyPLoc loc;
    tyP_str message;
    TyPList_str expected;
    tyP_str found;
    /* #if locale */
    /* private: the message for tyP_message_in, its template and arguments */
    tyP_str ty_source;
    /* #end */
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
    tyP_str message;
    TyPLoc loc;
    /* #if locale */
    /* private: as in TyPSyntaxError */
    tyP_str ty_source;
    /* #end */
} TyPReport;

/* Reports, in the order the check function made them. */
typedef struct {
    size_t len;
    TyPReport *items;
} TyPReports;

/* What is wrong with the input. A parser goes on after an error to find the others, so errors has all it
 * found, in input order. */
typedef struct {
    TyPErrors errors;
    /* what the `#[check]` function reported, also if the parse succeeded (empty without one) */
    TyPReports diagnostics;
    /* whether there is a value. With errors, there is one only if the grammar says how to go on with one
     * (`error` rules, `#[repair]`). */
    bool has_value;
} TyPParseError;

/* The first syntax error, or else the first error-level report, as "line:col: message", and how many more
 * there are (" (and 2 more errors)"); in the arena. "" if there is none. */
const char *tyP_parse_error_string(TyPArena *a, const TyPParseError *e);

/* #if locale */
/* The languages of the functions that follow, with NULL after them. */
extern const char *const tyP_locales[];
/* The message of an error in one of these languages, in the arena. What that does not translate stays
 * English. */
tyP_str tyP_message_in(TyPArena *a, const TyPSyntaxError *e, const char *locale);
/* The same for a report. */
tyP_str tyP_report_message_in(TyPArena *a, const TyPReport *r, const char *locale);
/* tyP_parse_error_string in one of these languages. */
const char *tyP_parse_error_string_in(TyPArena *a, const TyPParseError *e, const char *locale);
/* #end */

/* "line:col: message" in the arena, up to the first NUL character of the message. */
const char *tyP_error_string(TyPArena *a, const TyPSyntaxError *e);
/* Canonical S-expression of an error, in the arena. */
const char *tyP_sexp_syntax_error(TyPArena *a, const TyPSyntaxError *e);
/* "l:c-l:c" in the arena. */
const char *tyP_loc_string(TyPArena *a, TyPLoc loc);

/* One token. kind is a TYP_TOK_* constant. value points to the token's value
 * (e.g. an int64_t for an int token, a tyP_str for a string token), or is NULL.
 * Kind 1 (ERROR) carries a TyPSyntaxError *. */
typedef struct {
    int kind;
    void *value;
    TyPLoc loc;
    tyP_str text;
} TyPToken;

typedef struct {
    size_t len;
    TyPToken *items;
} TyPTokens;
//@if kept

/* A piece of the input that a `skip` with a name matched. Its text is in the arena; kind is a TYP_TOK_*
 * constant. */
typedef struct {
    int kind;
    tyP_str text;
    TyPLoc loc;
    /* private: where the token before it ends and the one after it starts */
    size_t ty_after, ty_before;
} TyPSkippedText;

/* What the skips with names matched, in input order. */
typedef struct {
    size_t len;
    TyPSkippedText *items;
    /* private */
    size_t ty_cap, ty_end, ty_closed;
} TyPSkippedList;

/* What was skipped right before loc, the location of a token or phrase: since the token before it. */
TyPSkippedList tyP_skipped_before(const TyPSkippedList *list, TyPLoc loc);
/* What was skipped right after loc, the location of a token or phrase: up to the next token. */
TyPSkippedList tyP_skipped_after(const TyPSkippedList *list, TyPLoc loc);
//@end

typedef struct TyPExterns TyPExterns;
