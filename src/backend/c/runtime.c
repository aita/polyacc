/* ------------------------------------------------------------------------
 * polyacc runtime (C). Generated code; do not edit.
 * ------------------------------------------------------------------------ */

/* ---------------- Arena ---------------- */

typedef struct TyChunk {
    struct TyChunk *next;
    size_t used, cap;
    max_align_t data[];
} TyChunk;

struct TyPArena {
    TyChunk *head;
};

TyPArena *tyP_arena_new(void) {
    TyPArena *a = calloc(1, sizeof *a);
    if (!a) abort();
    return a;
}

void tyP_arena_free(TyPArena *a) {
    if (!a) return;
    TyChunk *c = a->head;
    while (c) {
        TyChunk *n = c->next;
        free(c);
        c = n;
    }
    free(a);
}

void *tyP_arena_alloc(TyPArena *a, size_t n) {
    size_t al = sizeof(max_align_t);
    n = (n + al - 1) / al * al;
    if (n == 0) n = al;
    TyChunk *c = a->head;
    if (!c || c->cap - c->used < n) {
        size_t cap = n > 65536 ? n : 65536;
        c = calloc(1, sizeof(TyChunk) + cap);
        if (!c) abort();
        c->cap = cap;
        c->next = a->head;
        a->head = c;
    }
    void *p = (char *)c->data + c->used;
    c->used += n;
    return p;
}

const char *tyP_arena_strdup(TyPArena *a, const char *s) {
    size_t n = strlen(s);
    char *p = tyP_arena_alloc(a, n + 1);
    memcpy(p, s, n + 1);
    return p;
}

static const char *ty_strndup(TyPArena *a, const char *s, size_t n) {
    char *p = tyP_arena_alloc(a, n + 1);
    memcpy(p, s, n);
    p[n] = 0;
    return p;
}

static void *ty_box(TyPArena *a, const void *p, size_t n) {
    void *q = tyP_arena_alloc(a, n);
    memcpy(q, p, n);
    return q;
}

/* Growable string buffer in the arena */
typedef struct {
    TyPArena *a;
    char *p;
    size_t len, cap;
} TyBuf;

static void ty_buf_add(TyBuf *b, const char *s, size_t n) {
    if (b->len + n + 1 > b->cap) {
        size_t cap = (b->cap ? b->cap * 2 : 64);
        while (cap < b->len + n + 1) cap *= 2;
        char *q = tyP_arena_alloc(b->a, cap);
        if (b->len) memcpy(q, b->p, b->len);
        b->p = q;
        b->cap = cap;
    }
    memcpy(b->p + b->len, s, n);
    b->len += n;
    b->p[b->len] = 0;
}

static void ty_buf_str(TyBuf *b, const char *s) { ty_buf_add(b, s, strlen(s)); }

static const char *ty_buf_done(TyBuf *b) { return b->p ? b->p : ""; }

static const char *ty_fmt_size(TyPArena *a, size_t n) {
    char tmp[32];
    snprintf(tmp, sizeof tmp, "%zu", n);
    return tyP_arena_strdup(a, tmp);
}

const char *tyP_loc_string(TyPArena *a, TyPLoc loc) {
    char tmp[128];
    snprintf(tmp, sizeof tmp, "%zu:%zu-%zu:%zu", loc.start.line, loc.start.col, loc.end.line, loc.end.col);
    return tyP_arena_strdup(a, tmp);
}

const char *tyP_error_string(TyPArena *a, const TyPSyntaxError *e) {
    TyBuf b = {a, 0, 0, 0};
    ty_buf_str(&b, ty_fmt_size(a, e->loc.start.line));
    ty_buf_str(&b, ":");
    ty_buf_str(&b, ty_fmt_size(a, e->loc.start.col));
    ty_buf_str(&b, ": ");
    ty_buf_str(&b, e->message);
    return ty_buf_done(&b);
}

/* ---------------- Built-in functions ---------------- */

typedef struct {
    TyPArena *arena;
    const TyPExterns *x;
    /* set when an action fails */
    const char *err_msg;
    TyPLoc err_loc;
} TyCtx;

static bool ty_fail(TyCtx *cx, const char *msg, TyPLoc loc) {
    cx->err_msg = msg;
    cx->err_loc = loc;
    return false;
}

/* Length of the valid UTF-8 character at s[0..n), or 0 if the bytes there are not valid UTF-8. */
static size_t ty_utf8_len(const unsigned char *s, size_t n) {
    unsigned c = s[0];
    size_t w;
    unsigned min;
    if (c < 0x80) return 1;
    if (c >= 0xC2 && c <= 0xDF) w = 2, min = 0x80;
    else if (c >= 0xE0 && c <= 0xEF) w = 3, min = 0x800;
    else if (c >= 0xF0 && c <= 0xF4) w = 4, min = 0x10000;
    else return 0;
    if (w > n) return 0;
    unsigned cp = c & (0x7F >> w);
    for (size_t i = 1; i < w; i++) {
        if ((s[i] & 0xC0) != 0x80) return 0;
        cp = (cp << 6) | (s[i] & 0x3F);
    }
    if (cp < min || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return 0;
    return w;
}

/* Quote a string the way Python's repr does for printable text (identical in every target language). */
static const char *ty_py_repr(TyPArena *a, const char *s) {
    char q = '\'';
    if (strchr(s, '\'') && !strchr(s, '"')) q = '"';
    TyBuf b = {a, 0, 0, 0};
    ty_buf_add(&b, &q, 1);
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        char tmp[8];
        if (*p == '\\') ty_buf_str(&b, "\\\\");
        else if (*p == '\n') ty_buf_str(&b, "\\n");
        else if (*p == '\t') ty_buf_str(&b, "\\t");
        else if (*p == '\r') ty_buf_str(&b, "\\r");
        else if (*p == (unsigned char)q) {
            ty_buf_str(&b, "\\");
            ty_buf_add(&b, &q, 1);
        } else if (*p < 0x20 || *p == 0x7f) {
            snprintf(tmp, sizeof tmp, "\\x%02x", *p);
            ty_buf_str(&b, tmp);
        } else ty_buf_add(&b, (const char *)p, 1);
    }
    ty_buf_add(&b, &q, 1);
    return ty_buf_done(&b);
}

static bool ty_is_digits(const char *s) {
    if (!*s) return false;
    for (; *s; s++)
        if (*s < '0' || *s > '9') return false;
    return true;
}

static bool ty_int_of_string(TyCtx *cx, const char *s, TyPLoc loc, int64_t *out) {
    const char *d = s[0] == '-' ? s + 1 : s;
    if (!ty_is_digits(d)) {
        TyBuf b = {cx->arena, 0, 0, 0};
        ty_buf_str(&b, "parse_int: invalid integer ");
        ty_buf_str(&b, ty_py_repr(cx->arena, s));
        return ty_fail(cx, ty_buf_done(&b), loc);
    }
    uint64_t v = 0;
    uint64_t lim = s[0] == '-' ? (uint64_t)INT64_MAX + 1 : (uint64_t)INT64_MAX;
    for (; *d; d++) {
        unsigned dig = (unsigned)(*d - '0');
        if (v > (lim - dig) / 10) {
            TyBuf b = {cx->arena, 0, 0, 0};
            ty_buf_str(&b, "parse_int: integer out of range ");
            ty_buf_str(&b, ty_py_repr(cx->arena, s));
            return ty_fail(cx, ty_buf_done(&b), loc);
        }
        v = v * 10 + dig;
    }
    *out = s[0] == '-' ? (int64_t)(0 - v) : (int64_t)v;
    return true;
}

/* [0-9]+(\.[0-9]*)? | \.[0-9]+, then an optional exponent */
static bool ty_is_float_syntax(const char *s) {
    size_t i = 0, m = 0;
    while (s[i] >= '0' && s[i] <= '9') i++, m++;
    if (s[i] == '.') {
        i++;
        while (s[i] >= '0' && s[i] <= '9') i++, m++;
    }
    if (m == 0) return false;
    if (s[i] == 'e' || s[i] == 'E') {
        i++;
        if (s[i] == '+' || s[i] == '-') i++;
        size_t e = 0;
        while (s[i] >= '0' && s[i] <= '9') i++, e++;
        if (e == 0) return false;
    }
    return s[i] == 0;
}

static bool ty_float_of_string(TyCtx *cx, const char *s, TyPLoc loc, double *out) {
    const char *t = (s[0] == '+' || s[0] == '-') ? s + 1 : s;
    if (!ty_is_float_syntax(t)) {
        TyBuf b = {cx->arena, 0, 0, 0};
        ty_buf_str(&b, "parse_float: invalid float ");
        ty_buf_str(&b, ty_py_repr(cx->arena, s));
        return ty_fail(cx, ty_buf_done(&b), loc);
    }
    *out = strtod(s, NULL);
    return true;
}

static const char *ty_string_of_int(TyPArena *a, int64_t n) {
    char tmp[32];
    snprintf(tmp, sizeof tmp, "%" PRId64, n);
    return tyP_arena_strdup(a, tmp);
}

static const char *ty_concat(TyPArena *a, TyPList_str l) {
    TyBuf b = {a, 0, 0, 0};
    for (size_t i = 0; i < l.len; i++) ty_buf_str(&b, l.items[i]);
    return ty_buf_done(&b);
}

static bool ty_streq(const char *a, const char *b) { return strcmp(a, b) == 0; }

/* Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol. */
static TyPLoc ty_range_loc(const TyPLoc *locs, int lo, int hi, TyPLoc loc) {
    if (lo < hi) return (TyPLoc){locs[lo].start, locs[hi - 1].end};
    TyPPos p = lo > 0 ? locs[lo - 1].end : loc.start;
    return (TyPLoc){p, p};
}

/* ---------------- Lexing ---------------- */

/* Returns false with cx->err_msg set on failure */
typedef bool (*TyConvertFn)(TyCtx *cx, int kind, const char *s, TyPLoc loc, void **out);

typedef struct {
    const uint16_t *byte_class;
    int num_classes;
    const int32_t *trans;
    /* -1: not accepting, -2: skip, >= 0: terminal */
    const int32_t *accept;
    TyConvertFn convert;
} TyLexTables;

static TyPPos ty_advance(const char *data, TyPPos pos, size_t n) {
    size_t line = pos.line, col = pos.col, end = pos.offset + n;
    for (size_t i = pos.offset; i < end; i++) {
        unsigned char b = (unsigned char)data[i];
        if (b == '\n') {
            line++;
            col = 1;
        } else if ((b & 0xC0) != 0x80) {
            col++;
        }
    }
    return (TyPPos){end, line, col};
}

static TyPTokens ty_lex(const TyLexTables *t, TyPArena *a, const char *data, size_t n, const TyPExterns *x) {
    size_t cap = 64, len = 0;
    TyPToken *out = tyP_arena_alloc(a, cap * sizeof *out);
#define TY_PUSH(tok)                                                     \
    do {                                                                 \
        if (len == cap) {                                                \
            TyPToken *q = tyP_arena_alloc(a, 2 * cap * sizeof *q);       \
            memcpy(q, out, cap * sizeof *q);                             \
            out = q;                                                     \
            cap *= 2;                                                    \
        }                                                                \
        out[len++] = (tok);                                              \
    } while (0)
    TyPPos pos = {0, 1, 1};
    while (pos.offset < n) {
        size_t start = pos.offset, i = start;
        int state = 0;
        size_t last_len = (size_t)-1;
        int32_t last_acc = -1;
        for (;;) {
            int32_t ac = t->accept[state];
            if (ac != -1 && i > start) {
                last_len = i - start;
                last_acc = ac;
            }
            if (i >= n) break;
            int32_t nxt = t->trans[state * t->num_classes + t->byte_class[(unsigned char)data[i]]];
            if (nxt < 0) break;
            state = nxt;
            i++;
        }
        if (last_len == (size_t)-1) {
            /* Lexical error: skip one character and hand an error token to the parser */
            size_t w = ty_utf8_len((const unsigned char *)data + start, n - start);
            /* An invalid byte is reported as U+FFFD (as Go and Rust do) */
            const char *ch = w ? ty_strndup(a, data + start, w) : "\xEF\xBF\xBD";
            if (!w) w = 1;
            TyPPos end = ty_advance(data, pos, w);
            TyPLoc loc = {pos, end};
            const char *r = ty_py_repr(a, ch);
            TyBuf b = {a, 0, 0, 0};
            ty_buf_str(&b, "unexpected character ");
            ty_buf_str(&b, r);
            TyPSyntaxError *info = tyP_arena_alloc(a, sizeof *info);
            *info = (TyPSyntaxError){loc, ty_buf_done(&b), {0, NULL}, r};
            TY_PUSH(((TyPToken){1, info, loc, ty_strndup(a, data + start, w)}));
            pos = end;
            continue;
        }
        TyPPos end = ty_advance(data, pos, last_len);
        if (last_acc >= 0) {
            const char *lexeme = ty_strndup(a, data + start, last_len);
            TyPLoc loc = {pos, end};
            TyCtx cx = {a, x, NULL, loc};
            void *value = NULL;
            if (!t->convert(&cx, last_acc, lexeme, loc, &value)) {
                TyPSyntaxError *info = tyP_arena_alloc(a, sizeof *info);
                *info = (TyPSyntaxError){cx.err_loc, cx.err_msg, {0, NULL}, ty_py_repr(a, lexeme)};
                TY_PUSH(((TyPToken){1, info, loc, lexeme}));
            } else {
                TY_PUSH(((TyPToken){last_acc, value, loc, lexeme}));
            }
        }
        pos = end;
    }
    TY_PUSH(((TyPToken){0, NULL, (TyPLoc){pos, pos}, ""}));
#undef TY_PUSH
    return (TyPTokens){len, out};
}

/* ---------------- Parsing (checkpoint style) ---------------- */

typedef bool (*TyActionFn)(TyCtx *cx, void **v, const TyPLoc *l, TyPLoc loc, void **out);

typedef struct {
    int lhs;
    int n;
    TyActionFn fn;
} TyProd;

typedef struct {
    /* row s: pairs (terminal, code) in action_data[action_off[s] .. action_off[s+1]], sorted by terminal.
     * code >= 0: shift target, -1: accept, <= -2: reduce (production = -code - 2) */
    const int32_t *action_data;
    const uint32_t *action_off;
    const int32_t *goto_data;
    const uint32_t *goto_off;
    const TyProd *prods;
    const char *const *term_names;
    const char *const *state_symbols;
    /* kernel items of state s: pairs (production, dot) in items_data[items_off[s] .. items_off[s+1]] */
    const int32_t *items_data;
    const uint32_t *items_off;
    const char *const *prod_lhs;
    const char *const *const *prod_rhs;
    /* Syntax error messages of each state (see ty_syntax_error): what it expects, whether that is
     * a single category, what was just read, and +close / -close for bracket states */
    const char *const *err_desc;
    const bool *err_single;
    const char *const *err_ctx;
    const int32_t *err_bracket;
    /* The same action and goto tables packed by row displacement, for fast lookup: row s, column c
     * is at base[s] + c if check[base[s] + c] == s */
    const uint32_t *act_base;
    const int32_t *act_check;
    const int32_t *act_value;
    const uint32_t *goto_base;
    const int32_t *goto_check;
    const int32_t *goto_value;
} TyParseTables;

static inline bool ty_action(const TyParseTables *t, int state, int term, int32_t *code) {
    uint32_t i = t->act_base[state] + (uint32_t)term;
    if (t->act_check[i] != state) return false;
    *code = t->act_value[i];
    return true;
}

static inline int ty_goto(const TyParseTables *t, int state, int nt) {
    uint32_t i = t->goto_base[state] + (uint32_t)nt;
    if (t->goto_check[i] != state) abort();
    return t->goto_value[i];
}

typedef struct TyFrame {
    int state;
    void *value;
    TyPLoc loc;
    const struct TyFrame *below;
} TyFrame;

/* Number of tokens that must be shifted after an error before a new error is reported (as in yacc). */
#define TY_ERR_SHIFTS 3

typedef struct TyErrList {
    TyPSyntaxError *info;
    const struct TyErrList *rest;
} TyErrList;

struct TyPEnv {
    const TyParseTables *tables;
    TyPArena *arena;
    const TyPExterns *x;
    const TyFrame *top;
    const TyPToken *lookahead;
    int err_shifts;
    const TyErrList *errors;
};

static TyPEnv *ty_env_copy(const TyPEnv *e) {
    TyPEnv *c = tyP_arena_alloc(e->arena, sizeof *c);
    *c = *e;
    return c;
}

static const TyErrList *ty_errs_push(TyPArena *a, TyPSyntaxError *info, const TyErrList *rest) {
    TyErrList *l = tyP_arena_alloc(a, sizeof *l);
    l->info = info;
    l->rest = rest;
    return l;
}

static TyPErrors ty_errs_list(TyPArena *a, const TyErrList *e) {
    size_t n = 0;
    for (const TyErrList *p = e; p; p = p->rest) n++;
    TyPSyntaxError **items = tyP_arena_alloc(a, (n ? n : 1) * sizeof *items);
    size_t i = n;
    for (const TyErrList *p = e; p; p = p->rest) items[--i] = p->info;
    return (TyPErrors){n, items};
}

int tyP_env_state(const TyPEnv *env) { return env->top->state; }

const TyPToken *tyP_env_lookahead(const TyPEnv *env) { return env->lookahead; }

TyPErrors tyP_env_errors(const TyPEnv *env) { return ty_errs_list(env->arena, env->errors); }

TyPList_str tyP_env_expected_tokens(const TyPEnv *env) {
    const TyParseTables *t = env->tables;
    int s = env->top->state;
    size_t n = t->action_off[s + 1] - t->action_off[s];
    const char **items = tyP_arena_alloc(env->arena, (n ? n : 1) * sizeof *items);
    size_t k = 0;
    for (uint32_t i = t->action_off[s]; i < t->action_off[s + 1]; i++)
        if (t->action_data[2 * i] != 1) items[k++] = t->term_names[t->action_data[2 * i]];
    return (TyPList_str){k, items};
}

/* Run the reductions terminal kind causes and shift it, on states only (no values).
 * NULL if kind is an error there. Accepting returns the frame unchanged. */
static const TyFrame *ty_feed(TyPArena *a, const TyParseTables *t, const TyFrame *top, int kind) {
    for (;;) {
        int32_t code;
        if (!ty_action(t, top->state, kind, &code)) return NULL;
        if (code == -1) return top;
        TyFrame *nf = tyP_arena_alloc(a, sizeof *nf);
        if (code >= 0) {
            *nf = (TyFrame){code, NULL, top->loc, top};
            return nf;
        }
        const TyProd *p = &t->prods[-code - 2];
        const TyFrame *f = top;
        for (int i = 0; i < p->n; i++) f = f->below;
        *nf = (TyFrame){ty_goto(t, f->state, p->lhs), NULL, f->loc, f};
        top = nf;
    }
}

bool tyP_env_acceptable(const TyPEnv *env, int kind) {
    return ty_feed(env->arena, env->tables, env->top, kind) != NULL;
}

bool tyP_env_top(const TyPEnv *env, TyPElement *out) {
    const TyFrame *f = env->top;
    if (!f->below) return false;
    *out = (TyPElement){f->state, env->tables->state_symbols[f->state], f->value, f->loc};
    return true;
}

const TyPEnv *tyP_env_pop(const TyPEnv *env) {
    if (!env->top->below) return NULL;
    TyPEnv *c = ty_env_copy(env);
    c->top = env->top->below;
    return c;
}

TyPElements tyP_env_stack(const TyPEnv *env) {
    size_t n = 0;
    for (const TyFrame *f = env->top; f->below; f = f->below) n++;
    TyPElement *items = tyP_arena_alloc(env->arena, (n ? n : 1) * sizeof *items);
    size_t i = n;
    for (const TyFrame *f = env->top; f->below; f = f->below)
        items[--i] = (TyPElement){f->state, env->tables->state_symbols[f->state], f->value, f->loc};
    return (TyPElements){n, items};
}

TyPItems tyP_env_items(const TyPEnv *env, int state) {
    const TyParseTables *t = env->tables;
    if (state < 0) state = env->top->state;
    size_t n = t->items_off[state + 1] - t->items_off[state];
    TyPItem *items = tyP_arena_alloc(env->arena, (n ? n : 1) * sizeof *items);
    for (size_t k = 0; k < n; k++) {
        int p = t->items_data[2 * (t->items_off[state] + k)];
        int dot = t->items_data[2 * (t->items_off[state] + k) + 1];
        size_t rl = 0;
        while (t->prod_rhs[p][rl]) rl++;
        items[k] = (TyPItem){p, dot, t->prod_lhs[p], rl, t->prod_rhs[p]};
    }
    return (TyPItems){n, items};
}

const char *tyP_item_string(TyPArena *a, TyPItem it) {
    TyBuf b = {a, 0, 0, 0};
    ty_buf_str(&b, it.lhs);
    ty_buf_str(&b, " ->");
    for (size_t i = 0; i <= it.rhs_len; i++) {
        if ((int)i == it.dot) ty_buf_str(&b, " .");
        if (i < it.rhs_len) {
            ty_buf_str(&b, " ");
            ty_buf_str(&b, it.rhs[i]);
        }
    }
    return ty_buf_done(&b);
}

static TyPCheckpoint ty_cp(TyPCheckpointKind kind, const TyPEnv *env) {
    TyPCheckpoint c;
    memset(&c, 0, sizeof c);
    c.kind = kind;
    c.env = env;
    return c;
}

static TyPCheckpoint ty_start(const TyParseTables *t, int state, TyPArena *a, const TyPExterns *x) {
    TyFrame *f = tyP_arena_alloc(a, sizeof *f);
    *f = (TyFrame){state, NULL, {{0, 1, 1}, {0, 1, 1}}, NULL};
    TyPEnv *e = tyP_arena_alloc(a, sizeof *e);
    *e = (TyPEnv){t, a, x, f, NULL, 0, NULL};
    return ty_cp(TYP_INPUT_NEEDED, e);
}

static TyPSyntaxError *ty_token_error(TyPArena *a, const TyPToken *tok) {
    if (tok->value) return tok->value;
    TyPSyntaxError *e = tyP_arena_alloc(a, sizeof *e);
    *e = (TyPSyntaxError){tok->loc, "invalid token", {0, NULL}, ty_py_repr(a, tok->text)};
    return e;
}

static TyPSyntaxError *ty_syntax_error(const TyPEnv *env) {
    const TyPToken *la = env->lookahead;
    const TyParseTables *t = env->tables;
    int s = env->top->state;
    const char *found = la->kind == 0 ? "end of input" : t->term_names[la->kind];
    TyPList_str expected = tyP_env_expected_tokens(env);
    /* Tokens whose insertion would let the parser take the lookahead */
    size_t nfits = 0;
    int first_fit = -1;
    uint32_t lo = t->action_off[s], hi = t->action_off[s + 1];
    int *fits = tyP_arena_alloc(env->arena, (hi - lo + 1) * sizeof *fits);
    for (uint32_t i = lo; i < hi; i++) {
        int k = t->action_data[2 * i];
        if (k <= 1) continue;
        const TyFrame *f = ty_feed(env->arena, t, env->top, k);
        if (f && ty_feed(env->arena, t, f, la->kind)) {
            if (nfits == 0) first_fit = k;
            fits[nfits++] = k;
        }
    }
    TyBuf b = {env->arena, 0, 0, 0};
    if (!t->err_single[s] && nfits == 1) {
        ty_buf_str(&b, "expected ");
        ty_buf_str(&b, t->term_names[first_fit]);
        if (la->kind == 0) {
            ty_buf_str(&b, " at end of input");
        } else {
            ty_buf_str(&b, " before ");
            ty_buf_str(&b, found);
        }
    } else if (t->err_desc[s][0]) {
        ty_buf_str(&b, "expected ");
        ty_buf_str(&b, t->err_desc[s]);
        ty_buf_str(&b, t->err_ctx[s]);
        ty_buf_str(&b, ", found ");
        ty_buf_str(&b, found);
    } else {
        ty_buf_str(&b, "unexpected ");
        ty_buf_str(&b, found);
        ty_buf_str(&b, t->err_ctx[s]);
    }
    /* The innermost unclosed bracket, if inserting its closing bracket would fix the error */
    size_t depth = 0;
    for (const TyFrame *fr = env->top; fr->below; fr = fr->below) depth++;
    int *pending = tyP_arena_alloc(env->arena, (depth + 1) * sizeof *pending);
    size_t np = 0;
    for (const TyFrame *fr = env->top; fr->below; fr = fr->below) {
        int br = t->err_bracket[fr->state];
        if (br < 0) {
            pending[np++] = -br;
        } else if (br > 0) {
            if (np > 0) {
                if (pending[--np] != br) break;
                continue;
            }
            for (size_t i = 0; i < nfits; i++) {
                if (fits[i] == br) {
                    char tmp[64];
                    snprintf(tmp, sizeof tmp, " at %zu:%zu has no matching ", fr->loc.start.line, fr->loc.start.col);
                    ty_buf_str(&b, "; ");
                    ty_buf_str(&b, t->state_symbols[fr->state]);
                    ty_buf_str(&b, tmp);
                    ty_buf_str(&b, t->term_names[br]);
                }
            }
            break;
        }
    }
    TyPSyntaxError *e = tyP_arena_alloc(env->arena, sizeof *e);
    *e = (TyPSyntaxError){la->loc, ty_buf_done(&b), expected, found};
    return e;
}

static TyPCheckpoint ty_handling(const TyPEnv *env, TyPSyntaxError *error, TyPSyntaxError *info, int pop, bool consume) {
    TyPCheckpoint c = ty_cp(TYP_HANDLING_ERROR, env);
    c.error = error;
    c.ty_info = info;
    c.ty_pop = pop;
    c.ty_consume = consume;
    return c;
}

static TyPCheckpoint ty_decide(const TyPEnv *env) {
    const TyPToken *la = env->lookahead;
    if (!la) return ty_cp(TYP_INPUT_NEEDED, env);
    const TyParseTables *t = env->tables;
    int32_t code;
    if (!ty_action(t, env->top->state, la->kind, &code)) {
        if (la->kind == 1) return ty_handling(env, NULL, ty_token_error(env->arena, la), 0, true);
        TyPSyntaxError *info = ty_syntax_error(env);
        if (env->err_shifts == 0) return ty_handling(env, info, info, 0, false);
        /* Suppressed: the error symbol keeps carrying the most recently reported error */
        return ty_handling(env, NULL, env->errors ? env->errors->info : info, 0, false);
    }
    if (code >= 0) {
        void *value;
        int n;
        if (la->kind == 1) {
            TyPSyntaxError *e = ty_token_error(env->arena, la);
            value = ty_box(env->arena, &e, sizeof e);
            n = TY_ERR_SHIFTS;
        } else {
            value = la->value;
            n = env->err_shifts > 0 ? env->err_shifts - 1 : 0;
        }
        TyFrame *f = tyP_arena_alloc(env->arena, sizeof *f);
        *f = (TyFrame){code, value, la->loc, env->top};
        TyPEnv *after = ty_env_copy(env);
        after->top = f;
        after->lookahead = NULL;
        after->err_shifts = n;
        TyPCheckpoint c = ty_cp(TYP_SHIFTING, env);
        c.after = after;
        return c;
    }
    if (code == -1) {
        TyPCheckpoint c = ty_cp(TYP_ACCEPTED, env);
        c.value = env->top->value;
        c.errors = tyP_env_errors(env);
        return c;
    }
    TyPCheckpoint c = ty_cp(TYP_ABOUT_TO_REDUCE, env);
    c.production = -code - 2;
    return c;
}

/* Reduce; on an action error returns NULL and fills *err */
static const TyPEnv *ty_reduce(const TyPEnv *env, int prod, TyPSyntaxError **err) {
    const TyParseTables *t = env->tables;
    const TyProd *p = &t->prods[prod];
    void *vals[64];
    TyPLoc locs[64];
    void **v = p->n <= 64 ? vals : tyP_arena_alloc(env->arena, (size_t)p->n * sizeof *v);
    TyPLoc *l = p->n <= 64 ? locs : tyP_arena_alloc(env->arena, (size_t)p->n * sizeof *l);
    const TyFrame *f = env->top;
    for (int i = p->n - 1; i >= 0; i--) {
        v[i] = f->value;
        l[i] = f->loc;
        f = f->below;
    }
    TyPLoc loc = p->n > 0 ? (TyPLoc){l[0].start, l[p->n - 1].end} : (TyPLoc){f->loc.end, f->loc.end};
    TyCtx cx = {env->arena, env->x, NULL, loc};
    void *value = NULL;
    if (!p->fn(&cx, v, l, loc, &value)) {
        TyPSyntaxError *e = tyP_arena_alloc(env->arena, sizeof *e);
        *e = (TyPSyntaxError){cx.err_loc, cx.err_msg, {0, NULL}, ""};
        *err = e;
        return NULL;
    }
    TyFrame *nf = tyP_arena_alloc(env->arena, sizeof *nf);
    *nf = (TyFrame){ty_goto(t, f->state, p->lhs), value, loc, f};
    TyPEnv *c = ty_env_copy(env);
    c->top = nf;
    return c;
}

static int ty_only_reduction(const TyParseTables *t, int state) {
    int prod = -1;
    for (uint32_t i = t->action_off[state]; i < t->action_off[state + 1]; i++) {
        int32_t code = t->action_data[2 * i + 1];
        if (code > -2 || (prod >= 0 && -code - 2 != prod)) return -1;
        prod = -code - 2;
    }
    return prod;
}

/* yacc-style recovery: pop to a state that can shift error, then shift it.
 * See the Python runtime for the exact rules; all languages must behave identically. */
static TyPCheckpoint ty_recover(TyPCheckpoint h) {
    const TyPEnv *e = h.env;
    const TyParseTables *t = e->tables;
    TyPArena *a = e->arena;
    const TyErrList *errors = e->errors;
    if (h.error) errors = ty_errs_push(a, h.error, errors);
    bool have = false;
    TyPPos lo = {0, 1, 1}, hi = {0, 1, 1};
#define TY_COVER(l)                                              \
    do {                                                         \
        TyPLoc l_ = (l);                                         \
        if (!have || l_.start.offset < lo.offset) lo = l_.start; \
        if (!have || l_.end.offset > hi.offset) hi = l_.end;     \
        have = true;                                             \
    } while (0)
    const TyFrame *top = e->top;
    for (int i = 0; i < h.ty_pop; i++) {
        TY_COVER(top->loc);
        top = top->below;
    }
    const TyPToken *la = e->lookahead;
    bool reject = false;
    if (la) {
        TY_COVER(la->loc);
        if (h.ty_consume) {
            la = NULL;
        } else if (e->err_shifts == TY_ERR_SHIFTS) {
            /* Recovery just happened and this token still does not fit: discard it */
            if (la->kind == 0) reject = true;
            la = NULL;
        }
    }
    bool popped = false;
    int32_t code = -1;
    while (!reject) {
        int32_t c;
        if (ty_action(t, top->state, 1, &c) && c >= 0) {
            code = c;
            break;
        }
        int red = popped ? -1 : ty_only_reduction(t, top->state);
        if (red >= 0) {
            /* Default reduction: the state can only reduce, so finish that phrase instead of discarding it */
            TyPEnv *env = ty_env_copy(e);
            env->top = top;
            TyPSyntaxError *err = NULL;
            const TyPEnv *next = ty_reduce(env, red, &err);
            if (next) {
                top = next->top;
            } else {
                errors = ty_errs_push(a, err, errors);
                for (int i = 0; i < t->prods[red].n; i++) {
                    TY_COVER(top->loc);
                    top = top->below;
                }
                popped = true;
            }
            continue;
        }
        if (!top->below) {
            reject = true;
            break;
        }
        TY_COVER(top->loc);
        top = top->below;
        popped = true;
    }
#undef TY_COVER
    if (reject) {
        TyPCheckpoint r = ty_cp(TYP_REJECTED, e);
        r.errors = ty_errs_list(a, errors);
        r.error = r.errors.len ? r.errors.items[0] : h.ty_info;
        return r;
    }
    if (!have) lo = hi = top->loc.end;
    TyFrame *f = tyP_arena_alloc(a, sizeof *f);
    *f = (TyFrame){code, ty_box(a, &h.ty_info, sizeof h.ty_info), (TyPLoc){lo, hi}, top};
    TyPEnv *after = ty_env_copy(e);
    after->top = f;
    after->lookahead = la;
    after->err_shifts = TY_ERR_SHIFTS;
    after->errors = errors;
    TyPCheckpoint c = ty_cp(TYP_SHIFTING, e);
    c.after = after;
    return c;
}

TyPCheckpoint tyP_offer(TyPCheckpoint cp, TyPToken tok) {
    if (cp.kind != TYP_INPUT_NEEDED) abort();
    TyPEnv *e = ty_env_copy(cp.env);
    TyPToken *t = ty_box(e->arena, &tok, sizeof tok);
    if (tok.kind == 1) {
        /* An error token from the lexer has already been diagnosed: record it as is */
        e->errors = ty_errs_push(e->arena, ty_token_error(e->arena, t), e->errors);
    }
    e->lookahead = t;
    return ty_decide(e);
}

TyPCheckpoint tyP_resume(TyPCheckpoint cp) {
    switch (cp.kind) {
    case TYP_SHIFTING:
        return ty_decide(cp.after);
    case TYP_ABOUT_TO_REDUCE: {
        TyPSyntaxError *err = NULL;
        const TyPEnv *next = ty_reduce(cp.env, cp.production, &err);
        if (next) return ty_decide(next);
        return ty_handling(cp.env, err, err, cp.env->tables->prods[cp.production].n, false);
    }
    case TYP_HANDLING_ERROR:
        return ty_recover(cp);
    default:
        abort();
    }
}

/* The parsing loop without checkpoints: the stack is held in a growable array and no
 * intermediate states are built. Returns true on acceptance (*value set). At the first error it
 * returns false with *cp the checkpoint the checkpoint API would have reached there; *pending is
 * then a lexer error token still to be offered to it (and *cp is TYP_INPUT_NEEDED), or NULL. */
typedef struct {
    int state;
    void *value;
    TyPLoc loc;
} TyEntry;

static const TyPEnv *ty_env_of(const TyParseTables *t, TyPArena *a, const TyPExterns *x, const TyEntry *st, size_t n, const TyPToken *la) {
    const TyFrame *top = NULL;
    for (size_t k = 0; k < n; k++) {
        TyFrame *f = tyP_arena_alloc(a, sizeof *f);
        *f = (TyFrame){st[k].state, st[k].value, st[k].loc, top};
        top = f;
    }
    TyPEnv *e = tyP_arena_alloc(a, sizeof *e);
    *e = (TyPEnv){t, a, x, top, la, 0, NULL};
    return e;
}

static bool ty_fast(const TyParseTables *t, int state, TyPArena *a, TyPTokens tokens, size_t *i, const TyPExterns *x, void **value,
                    TyPCheckpoint *cp, const TyPToken **pending) {
    size_t cap = 256, n = 1;
    TyEntry *st = malloc(cap * sizeof *st);
    void *vals[64];
    TyPLoc locs[64];
    if (!st) abort();
    st[0] = (TyEntry){state, NULL, {{0, 1, 1}, {0, 1, 1}}};
    bool ok = false;
    *pending = NULL;
    for (;;) {
        const TyPToken *tok = &tokens.items[*i];
        if (*i + 1 < tokens.len) (*i)++;
        if (tok->kind == 1) {
            *cp = ty_cp(TYP_INPUT_NEEDED, ty_env_of(t, a, x, st, n, NULL));
            *pending = tok;
            goto done;
        }
        for (;;) {
            int32_t code;
            if (!ty_action(t, state, tok->kind, &code)) {
                TyPToken *la = tyP_arena_alloc(a, sizeof *la);
                *la = *tok;
                *cp = ty_decide(ty_env_of(t, a, x, st, n, la));
                goto done;
            }
            if (code >= 0) {
                if (n == cap) {
                    cap *= 2;
                    st = realloc(st, cap * sizeof *st);
                    if (!st) abort();
                }
                state = code;
                st[n++] = (TyEntry){code, tok->value, tok->loc};
                break;
            }
            if (code == -1) {
                *value = st[n - 1].value;
                ok = true;
                goto done;
            }
            const TyProd *p = &t->prods[-code - 2];
            size_t base = n - (size_t)p->n;
            void **v = p->n <= 64 ? vals : tyP_arena_alloc(a, (size_t)p->n * sizeof *v);
            TyPLoc *l = p->n <= 64 ? locs : tyP_arena_alloc(a, (size_t)p->n * sizeof *l);
            for (int k = 0; k < p->n; k++) {
                v[k] = st[base + k].value;
                l[k] = st[base + k].loc;
            }
            TyPLoc loc = p->n > 0 ? (TyPLoc){l[0].start, l[p->n - 1].end} : (TyPLoc){st[base - 1].loc.end, st[base - 1].loc.end};
            TyCtx cx = {a, x, NULL, loc};
            void *out = NULL;
            if (!p->fn(&cx, v, l, loc, &out)) {
                TyPSyntaxError *e = tyP_arena_alloc(a, sizeof *e);
                *e = (TyPSyntaxError){cx.err_loc, cx.err_msg, {0, NULL}, ""};
                TyPToken *la = tyP_arena_alloc(a, sizeof *la);
                *la = *tok;
                *cp = ty_handling(ty_env_of(t, a, x, st, n, la), e, e, p->n, false);
                goto done;
            }
            n = base;
            state = ty_goto(t, st[n - 1].state, p->lhs);
            st[n++] = (TyEntry){state, out, loc};
        }
    }
done:
    free(st);
    return ok;
}

/* Parse without recovery: stop at the first error. */
static void *ty_run(const TyParseTables *t, int state, TyPArena *a, TyPTokens tokens, const TyPExterns *x, TyPSyntaxError **err) {
    size_t i = 0;
    void *value = NULL;
    TyPCheckpoint cp;
    const TyPToken *pending;
    if (ty_fast(t, state, a, tokens, &i, x, &value, &cp, &pending)) return value;
    if (pending) {
        *err = ty_token_error(a, pending);
        return NULL;
    }
    *err = cp.error ? cp.error : cp.ty_info;
    return NULL;
}

/* Parse with error recovery. */
static void *ty_run_recover(const TyParseTables *t, int state, TyPArena *a, TyPTokens tokens, const TyPExterns *x, TyPErrors *errors,
                            bool *accepted) {
    size_t i = 0;
    void *value = NULL;
    TyPCheckpoint cp;
    const TyPToken *pending;
    if (ty_fast(t, state, a, tokens, &i, x, &value, &cp, &pending)) {
        *errors = (TyPErrors){0, tyP_arena_alloc(a, sizeof(TyPSyntaxError *))};
        *accepted = true;
        return value;
    }
    if (pending) cp = tyP_offer(cp, *pending);
    for (;;) {
        switch (cp.kind) {
        case TYP_INPUT_NEEDED: {
            TyPToken tok = tokens.items[i];
            if (i + 1 < tokens.len) i++;
            cp = tyP_offer(cp, tok);
            break;
        }
        case TYP_ACCEPTED:
            *errors = cp.errors;
            *accepted = true;
            return cp.value;
        case TYP_REJECTED:
            *errors = cp.errors;
            *accepted = false;
            return NULL;
        default:
            cp = tyP_resume(cp);
        }
    }
}

/* ---------------- Actions for EBNF expansions ---------------- */

/* A list under construction: reversed linked list */
typedef struct TyBuilder {
    void *head;
    const struct TyBuilder *tail;
} TyBuilder;

static bool ty_m_null(TyCtx *cx, void **v, const TyPLoc *l, TyPLoc loc, void **out) {
    (void)cx, (void)v, (void)l, (void)loc;
    *out = NULL;
    return true;
}

static bool ty_m_first(TyCtx *cx, void **v, const TyPLoc *l, TyPLoc loc, void **out) {
    (void)cx, (void)l, (void)loc;
    *out = v[0];
    return true;
}

static bool ty_m_nil(TyCtx *cx, void **v, const TyPLoc *l, TyPLoc loc, void **out) {
    (void)v, (void)l, (void)loc;
    const TyBuilder *b = NULL;
    *out = ty_box(cx->arena, &b, sizeof b);
    return true;
}

static bool ty_m_single(TyCtx *cx, void **v, const TyPLoc *l, TyPLoc loc, void **out) {
    (void)l, (void)loc;
    TyBuilder *c = tyP_arena_alloc(cx->arena, sizeof *c);
    *c = (TyBuilder){v[0], NULL};
    const TyBuilder *b = c;
    *out = ty_box(cx->arena, &b, sizeof b);
    return true;
}

static bool ty_m_cons_(TyCtx *cx, void **v, int li, int ei, void **out) {
    TyBuilder *c = tyP_arena_alloc(cx->arena, sizeof *c);
    *c = (TyBuilder){v[ei], *(const TyBuilder **)v[li]};
    const TyBuilder *b = c;
    *out = ty_box(cx->arena, &b, sizeof b);
    return true;
}

static size_t ty_builder_len(const TyBuilder *b) {
    size_t n = 0;
    for (; b; b = b->tail) n++;
    return n;
}

/* ---------------- S-expressions (canonical form for cross-language tests) ---------------- */

static const char *ty_sexp_str(TyPArena *a, const char *s) {
    TyBuf b = {a, 0, 0, 0};
    ty_buf_str(&b, "\"");
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        char tmp[16];
        if (*p == '"') ty_buf_str(&b, "\\\"");
        else if (*p == '\\') ty_buf_str(&b, "\\\\");
        else if (*p == '\n') ty_buf_str(&b, "\\n");
        else if (*p == '\t') ty_buf_str(&b, "\\t");
        else if (*p == '\r') ty_buf_str(&b, "\\r");
        else if (*p < 0x20 || *p == 0x7f) {
            snprintf(tmp, sizeof tmp, "\\u{%x}", *p);
            ty_buf_str(&b, tmp);
        } else ty_buf_add(&b, (const char *)p, 1);
    }
    ty_buf_str(&b, "\"");
    return ty_buf_done(&b);
}

/* Format a float like Python's repr (shortest round-trip digits). */
static const char *ty_sexp_float(TyPArena *a, double f) {
    if (isnan(f)) return "nan";
    if (isinf(f)) return f > 0 ? "inf" : "-inf";
    char tmp[64];
    int prec;
    for (prec = 0; prec < 17; prec++) {
        snprintf(tmp, sizeof tmp, "%.*e", prec, f);
        if (strtod(tmp, NULL) == f) break;
    }
    /* tmp is [-]d[.ddd]e[+-]xx */
    bool neg = tmp[0] == '-';
    char *m = neg ? tmp + 1 : tmp;
    char *e = strchr(m, 'e');
    int exp = atoi(e + 1);
    *e = 0;
    char digits[32];
    size_t nd = 0;
    for (char *p = m; *p; p++)
        if (*p != '.') digits[nd++] = *p;
    while (nd > 1 && digits[nd - 1] == '0') nd--;
    digits[nd] = 0;
    TyBuf b = {a, 0, 0, 0};
    if (neg) ty_buf_str(&b, "-");
    if (exp < -4 || exp >= 16) {
        ty_buf_add(&b, digits, 1);
        if (nd > 1) {
            ty_buf_str(&b, ".");
            ty_buf_str(&b, digits + 1);
        }
        char es[16];
        snprintf(es, sizeof es, "e%c%02d", exp < 0 ? '-' : '+', exp < 0 ? -exp : exp);
        ty_buf_str(&b, es);
    } else if (exp < 0) {
        ty_buf_str(&b, "0.");
        for (int i = 0; i < -exp - 1; i++) ty_buf_str(&b, "0");
        ty_buf_str(&b, digits);
    } else if ((int)nd <= exp + 1) {
        ty_buf_str(&b, digits);
        for (int i = 0; i < exp + 1 - (int)nd; i++) ty_buf_str(&b, "0");
        ty_buf_str(&b, ".0");
    } else {
        ty_buf_add(&b, digits, (size_t)exp + 1);
        ty_buf_str(&b, ".");
        ty_buf_str(&b, digits + exp + 1);
    }
    return ty_buf_done(&b);
}

static const char *ty_sexp_int(TyPArena *a, int64_t n) { return ty_string_of_int(a, n); }

static const char *ty_sexp_bool(TyPArena *a, bool v) {
    (void)a;
    return v ? "true" : "false";
}

static const char *ty_sexp_unit(TyPArena *a, char u) {
    (void)a, (void)u;
    return "()";
}

static const char *ty_sexp_loc(TyPArena *a, TyPLoc l) {
    char tmp[128];
    snprintf(tmp, sizeof tmp, "@%zu:%zu-%zu:%zu", l.start.line, l.start.col, l.end.line, l.end.col);
    return tyP_arena_strdup(a, tmp);
}

/* "(name p1 p2 ...)" or "name"; "{name ...}" for records. parts is NULL-terminated. */
static const char *ty_sexp_join(TyPArena *a, const char *open, const char *name, const char *const *parts, const char *close) {
    TyBuf b = {a, 0, 0, 0};
    if (!parts[0] && open[0] == '(') return name;
    ty_buf_str(&b, open);
    ty_buf_str(&b, name);
    for (size_t i = 0; parts[i]; i++) {
        if (i || name[0]) ty_buf_str(&b, " ");
        ty_buf_str(&b, parts[i]);
    }
    ty_buf_str(&b, close);
    return ty_buf_done(&b);
}

static const char *ty_cat(TyPArena *a, const char *x, const char *y) {
    TyBuf b = {a, 0, 0, 0};
    ty_buf_str(&b, x);
    ty_buf_str(&b, y);
    return ty_buf_done(&b);
}

static const char *ty_sexp_list_str(TyPArena *a, TyPList_str l) {
    TyBuf b = {a, 0, 0, 0};
    ty_buf_str(&b, "[");
    for (size_t i = 0; i < l.len; i++) {
        if (i) ty_buf_str(&b, " ");
        ty_buf_str(&b, ty_sexp_str(a, l.items[i]));
    }
    ty_buf_str(&b, "]");
    return ty_buf_done(&b);
}

const char *tyP_sexp_syntax_error(TyPArena *a, const TyPSyntaxError *e) {
    const char *parts[] = {ty_cat(a, ":loc ", ty_sexp_loc(a, e->loc)), ty_cat(a, ":message ", ty_sexp_str(a, e->message)),
                           ty_cat(a, ":expected ", ty_sexp_list_str(a, e->expected)), ty_cat(a, ":found ", ty_sexp_str(a, e->found)),
                           NULL};
    return ty_sexp_join(a, "{", "SyntaxError", parts, "}");
}

/* ------------------------------------------------------------------------
 * end of polyacc runtime
 * ------------------------------------------------------------------------ */
