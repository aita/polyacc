/* ---------------- Checkpoint API ---------------- */

/* Parser state. Immutable: a saved environment can be resumed at any time (it lives in the arena). */
typedef struct TyPEnv TyPEnv;

typedef enum {
    TYP_INPUT_NEEDED,    /* the parser needs the next token: tyP_offer */
    TYP_SHIFTING,        /* a token (or the error symbol) is about to be shifted: tyP_resume */
    TYP_ABOUT_TO_REDUCE, /* a production is about to be reduced: tyP_resume */
    TYP_HANDLING_ERROR,  /* an error was detected; tyP_resume performs yacc-style recovery (no repairs) */
    TYP_ACCEPTED,        /* the input was accepted */
    TYP_REJECTED         /* recovery failed */
} TyPCheckpointKind;

typedef struct {
    TyPCheckpointKind kind;
    /* INPUT_NEEDED, ABOUT_TO_REDUCE, HANDLING_ERROR: the state; SHIFTING: the state before the shift */
    const TyPEnv *env;
    /* SHIFTING: the state after the shift */
    const TyPEnv *after;
    /* ABOUT_TO_REDUCE */
    int production;
    /* HANDLING_ERROR: the error this step reports, or NULL when suppressed / already reported by the lexer.
     * REJECTED: the first reported error. */
    TyPSyntaxError *error;
    /* ACCEPTED: pointer to the value (of the start rule's C type) */
    void *value;
    /* ACCEPTED, REJECTED: every reported error */
    TyPErrors errors;
    /* private */
    TyPSyntaxError *ty_info;
    int ty_reduce;
    bool ty_consume;
} TyPCheckpoint;

/* Feed the next token (only on INPUT_NEEDED). */
TyPCheckpoint tyP_offer(TyPCheckpoint cp, TyPToken tok);
/* This parser (only on INPUT_NEEDED) with another limit of how deep values may be nested: max_depth, as in the
 * options of the parse functions. */
TyPCheckpoint tyP_with_max_depth(TyPCheckpoint cp, size_t max_depth);
/* Continue (on SHIFTING, ABOUT_TO_REDUCE and HANDLING_ERROR). */
TyPCheckpoint tyP_resume(TyPCheckpoint cp);

/* One stack entry: the LR state, the grammar symbol it was entered on, a pointer to its value, and its location. */
typedef struct {
    int state;
    const char *symbol;
    void *value;
    TyPLoc loc;
} TyPStackElement;

typedef struct {
    size_t len;
    TyPStackElement *items;
} TyPStackElements;

/* An LR(0) item: production number and dot position. */
typedef struct {
    int production;
    int dot;
    const char *lhs;
    size_t rhs_len;
    const char *const *rhs;
} TyPLrItem;

typedef struct {
    size_t len;
    TyPLrItem *items;
} TyPLrItems;

int tyP_env_state(const TyPEnv *env);
/* The token being decided on, or NULL. */
const TyPToken *tyP_env_lookahead(const TyPEnv *env);
/* Errors reported so far, in input order. */
TyPErrors tyP_env_errors(const TyPEnv *env);
/* Names of the terminals that are acceptable now (excluding error). */
TyPList_str tyP_env_expected_tokens(const TyPEnv *env);
/* Whether feeding terminal kind next leads to at least one shift (or accept). True also if that is not
 * known after 1000 reductions. */
//@fx
/* Guards are not evaluated: it is true if some guarded or plain occurrence of the token fits. */
//@end
bool tyP_env_acceptable(const TyPEnv *env, int kind);
/* Top of the stack; false if the stack holds only the start state. */
bool tyP_env_top(const TyPEnv *env, TyPStackElement *out);
/* The state with the top entry removed, or NULL if the stack holds only the start state. */
const TyPEnv *tyP_env_pop(const TyPEnv *env);
/* Stack entries from bottom to top (the start state is not included). */
TyPStackElements tyP_env_stack(const TyPEnv *env);
/* Kernel LR(0) items of a state; a negative state means the current one. */
TyPLrItems tyP_env_items(const TyPEnv *env, int state);
/* A production as a completed item (the dot at the end), e.g. that of ABOUT_TO_REDUCE. */
TyPLrItem tyP_env_production(const TyPEnv *env, int production);
/* "lhs -> a . b" in the arena. */
const char *tyP_item_string(TyPArena *a, TyPLrItem it);
