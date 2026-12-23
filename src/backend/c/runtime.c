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

const char *tyP_level_name(TyPLevel level) {
    switch (level) {
    case TYP_LEVEL_NONE: return "none";
    case TYP_LEVEL_WARNING: return "warning";
    case TYP_LEVEL_ERROR: return "error";
    default: return "default";
    }
}

/* The collector of the reports of a check function. level_of(levels, d) gives the level a
 * diagnostic is overridden to (TYP_LEVEL_DEFAULT: none). */
typedef struct {
    TyPLevel (*level_of)(const void *levels, const void *d);
    const void *levels;
    TyPReport *items;
    size_t len, cap;
} TyReporter;

typedef struct {
    TyPArena *arena;
    const TyPExterns *x;
    /* set when an action fails */
    const char *err_msg;
    TyPLoc err_loc;
    /* in a check function, the collector of its reports */
    TyReporter *rep;
} TyCtx;

/* ---------------- Persistent maps ----------------
   Map<K, V>: a hash table of keys (int64_t for int, bool and enum keys; strings) and boxed values,
   arena-allocated. The versions of a map share one table: the newest holds it, and each older one
   holds the change that turns it back into that version. Using an older version moves the table
   back to it ("rerooting"), so the usual use, where only the newest version is used, costs a table
   operation. */
typedef union {
    int64_t i;
    const char *s;
} TyMapKey;

typedef struct {
    TyPArena *arena;
    bool str;              /* string keys */
    size_t cap, len, used; /* used: full and deleted slots */
    unsigned char *state;  /* 0 empty, 1 full, 2 deleted */
    TyMapKey *keys;
    void **vals;
} TyMapTable;

struct TyPMap {
    TyMapTable *root; /* the data, in the version that holds it */
    TyMapKey key;     /* otherwise: this version is next's with key bound to old (NULL: absent) */
    void *old;
    TyPMap *next;
};

static uint64_t ty_map_hash(bool str, TyMapKey k) {
    if (str) {
        uint64_t h = 1469598103934665603u;
        for (const unsigned char *p = (const unsigned char *)k.s; *p; p++) h = (h ^ *p) * 1099511628211u;
        return h;
    }
    uint64_t x = (uint64_t)k.i + 0x9e3779b97f4a7c15u;
    x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9u;
    x = (x ^ (x >> 27)) * 0x94d049bb133111ebu;
    return x ^ (x >> 31);
}

static bool ty_map_key_eq(bool str, TyMapKey a, TyMapKey b) { return str ? strcmp(a.s, b.s) == 0 : a.i == b.i; }

/* The slot of k, or of where it would go (the first deleted slot on the way, else the empty one) */
static size_t ty_map_slot(const TyMapTable *t, TyMapKey k, bool *found) {
    size_t mask = t->cap - 1, i = (size_t)ty_map_hash(t->str, k) & mask, del = SIZE_MAX;
    for (;; i = (i + 1) & mask) {
        if (t->state[i] == 0) {
            *found = false;
            return del != SIZE_MAX ? del : i;
        }
        if (t->state[i] == 2) {
            if (del == SIZE_MAX) del = i;
        } else if (ty_map_key_eq(t->str, t->keys[i], k)) {
            *found = true;
            return i;
        }
    }
}

static void ty_map_alloc(TyMapTable *t, size_t cap) {
    t->cap = cap;
    t->len = t->used = 0;
    t->state = tyP_arena_alloc(t->arena, cap);
    t->keys = tyP_arena_alloc(t->arena, cap * sizeof *t->keys);
    t->vals = tyP_arena_alloc(t->arena, cap * sizeof *t->vals);
}

/* Bind k to the boxed value v, or remove it (v NULL); returns the previous value (NULL: absent) */
static void *ty_map_put(TyMapTable *t, TyMapKey k, void *v) {
    bool found;
    size_t i = ty_map_slot(t, k, &found);
    void *old = found ? t->vals[i] : NULL;
    if (!v) {
        if (found) {
            t->state[i] = 2;
            t->len--;
        }
        return old;
    }
    if (found) {
        t->vals[i] = v;
        return old;
    }
    if (t->state[i] == 0) t->used++;
    t->state[i] = 1;
    t->keys[i] = k;
    t->vals[i] = v;
    t->len++;
    if (4 * t->used >= 3 * t->cap) {
        /* Rehash, doubling unless most used slots are deleted ones */
        TyMapTable n = *t;
        ty_map_alloc(&n, 2 * t->len >= t->cap ? 2 * t->cap : t->cap);
        for (size_t j = 0; j < t->cap; j++) {
            if (t->state[j] == 1) {
                bool f;
                size_t s = ty_map_slot(&n, t->keys[j], &f);
                n.state[s] = 1;
                n.keys[s] = t->keys[j];
                n.vals[s] = t->vals[j];
                n.len++;
                n.used++;
            }
        }
        *t = n;
    }
    return old;
}

/* Make m the version that holds the table */
static TyMapTable *ty_map_data(TyPMap *m) {
    if (m->root) return m->root;
    /* Reverse the links from m to the holder, then undo the changes from the holder back to m */
    TyPMap *prev = NULL, *cur = m;
    while (!cur->root) {
        TyPMap *nx = cur->next;
        cur->next = prev;
        prev = cur;
        cur = nx;
    }
    TyPMap *holder = cur, *v = prev;
    while (v) {
        TyPMap *toward_m = v->next;
        TyMapTable *d = holder->root;
        void *now = ty_map_put(d, v->key, v->old);
        holder->root = NULL;
        holder->key = v->key;
        holder->old = now;
        holder->next = v;
        v->root = d;
        v->old = NULL;
        v->next = NULL;
        holder = v;
        v = toward_m;
    }
    return m->root;
}

static void *ty_map_get(TyPMap *m, TyMapKey k) {
    if (!m) return NULL;
    TyMapTable *d = ty_map_data(m);
    bool found;
    size_t i = ty_map_slot(d, k, &found);
    return found ? d->vals[i] : NULL;
}

/* m with k bound to the boxed value v, or without k (v NULL) */
static TyPMap *ty_map_with(TyPArena *a, TyPMap *m, bool str, TyMapKey k, void *v) {
    if (!m) {
        if (!v) return NULL;
        TyPMap *r = tyP_arena_alloc(a, sizeof *r);
        r->root = tyP_arena_alloc(a, sizeof *r->root);
        r->root->arena = a;
        r->root->str = str;
        ty_map_alloc(r->root, 8);
        ty_map_put(r->root, k, v);
        return r;
    }
    if (!v && !ty_map_get(m, k)) return m;
    TyMapTable *d = ty_map_data(m);
    void *old = ty_map_put(d, k, v);
    TyPMap *r = tyP_arena_alloc(a, sizeof *r);
    r->root = d;
    m->root = NULL;
    m->key = k;
    m->old = old;
    m->next = r;
    return r;
}

size_t tyP_map_len(TyPMap *m) { return m ? ty_map_data(m)->len : 0; }

static int ty_map_cmp_int(const void *a, const void *b) {
    int64_t x = ((const TyMapKey *)a)->i, y = ((const TyMapKey *)b)->i;
    return x < y ? -1 : x > y;
}

static int ty_map_cmp_str(const void *a, const void *b) { return strcmp(((const TyMapKey *)a)->s, ((const TyMapKey *)b)->s); }

/* The keys of m in order (ints by value, strings by their bytes) */
static TyMapKey *ty_map_keys(TyPArena *a, TyPMap *m, size_t *n) {
    *n = 0;
    if (!m) return NULL;
    TyMapTable *d = ty_map_data(m);
    TyMapKey *ks = tyP_arena_alloc(a, (d->len ? d->len : 1) * sizeof *ks);
    for (size_t i = 0; i < d->cap; i++) {
        if (d->state[i] == 1) ks[(*n)++] = d->keys[i];
    }
    qsort(ks, *n, sizeof *ks, d->str ? ty_map_cmp_str : ty_map_cmp_int);
    return ks;
}

/* `error(d, msg, loc: l)` and the like: the level of the report, overridden by the levels
   (TYP_LEVEL_NONE: dropped) */
static TyPLevel ty_report_level(TyCtx *cx, TyPLevel level, const void *d) {
    TyReporter *r = cx->rep;
    if (d && r->level_of) {
        TyPLevel l = r->level_of(r->levels, d);
        if (l != TYP_LEVEL_DEFAULT) return l;
    }
    return level;
}

/* Record a report at the level ty_report_level gave (the message is built only then). */
static void ty_report_add(TyCtx *cx, TyPLevel level, void *d, const char *message, TyPLoc loc) {
    TyReporter *r = cx->rep;
    if (r->len == r->cap) {
        size_t cap = r->cap ? 2 * r->cap : 8;
        TyPReport *items = tyP_arena_alloc(cx->arena, cap * sizeof *items);
        if (r->len) memcpy(items, r->items, r->len * sizeof *items);
        r->items = items;
        r->cap = cap;
    }
    r->items[r->len++] = (TyPReport){level, d, message, loc};
}

/* The reports of a check function that returned ok; an error raised in it (`fail`) is the last. */
static TyPReports ty_reports_done(TyCtx *cx, bool ok) {
    if (!ok) {
        ty_report_add(cx, TYP_LEVEL_ERROR, NULL, cx->err_msg, cx->err_loc);
    }
    return (TyPReports){cx->rep->len, cx->rep->items};
}

/* The error of a non-recovering parse at the first error-level report, or NULL. */
static TyPSyntaxError *ty_first_error(TyPArena *a, TyPReports rs) {
    for (size_t i = 0; i < rs.len; i++) {
        if (rs.items[i].level == TYP_LEVEL_ERROR) {
            TyPSyntaxError *e = tyP_arena_alloc(a, sizeof *e);
            *e = (TyPSyntaxError){rs.items[i].loc, rs.items[i].message, {0, NULL}, ""};
            return e;
        }
    }
    return NULL;
}

/* A `SyntaxError { ... }` record built by an action. */
static TyPSyntaxError *ty_new_syntax_error(TyPArena *a, TyPLoc loc, const char *message, TyPList_str expected, const char *found) {
    TyPSyntaxError *e = tyP_arena_alloc(a, sizeof *e);
    *e = (TyPSyntaxError){loc, message, expected, found};
    return e;
}

/* The empty location at the start of the input (`#[check]` functions run at it). */
#define ty_no_loc ((TyPLoc){{0, 1, 1}, {0, 1, 1}})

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

/* The integer operators that can fail (DESIGN §3.5): `/` truncates toward zero, `%` has the sign of
   a, `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count
   outside 0..63 are errors. The result goes to *out. */
static bool ty_int_op(TyCtx *cx, char op, int64_t a, int64_t b, TyPLoc loc, int64_t *out) {
    if (op == '/' || op == '%') {
        if (b == 0) return ty_fail(cx, "division by zero", loc);
        if (b == -1) {
            if (op == '/' && a == INT64_MIN) return ty_fail(cx, "integer overflow in division", loc);
            *out = op == '/' ? (int64_t)(0 - (uint64_t)a) : 0;
            return true;
        }
        *out = op == '/' ? a / b : a % b;
        return true;
    }
    if (b < 0 || b > 63) {
        TyBuf m = {cx->arena, 0, 0, 0};
        ty_buf_str(&m, "shift count out of range: ");
        ty_buf_str(&m, ty_string_of_int(cx->arena, b));
        return ty_fail(cx, ty_buf_done(&m), loc);
    }
    /* `>>` of a negative number is arithmetic on every compiler polyacc supports */
    *out = op == '<' ? (int64_t)((uint64_t)a << b) : a >> b;
    return true;
}

/* The next code point of UTF-8 text at *s (U+FFFD for an invalid byte, which it skips) */
static int32_t ty_utf8_next(const unsigned char **s) {
    const unsigned char *p = *s;
    int32_t c = p[0];
    int n = c < 0x80 ? 0 : (c & 0xE0) == 0xC0 ? 1 : (c & 0xF0) == 0xE0 ? 2 : (c & 0xF8) == 0xF0 ? 3 : -1;
    if (n < 0) {
        *s = p + 1;
        return 0xFFFD;
    }
    int32_t v = n == 0 ? c : n == 1 ? (c & 0x1F) : n == 2 ? (c & 0x0F) : (c & 0x07);
    for (int i = 1; i <= n; i++) {
        if ((p[i] & 0xC0) != 0x80) {
            *s = p + 1;
            return 0xFFFD;
        }
        v = (v << 6) | (p[i] & 0x3F);
    }
    static const int32_t min[] = {0, 0x80, 0x800, 0x10000};
    if (v < min[n] || v > 0x10FFFF || (v >= 0xD800 && v <= 0xDFFF)) {
        *s = p + 1;
        return 0xFFFD;
    }
    *s = p + n + 1;
    return v;
}

static const char *ty_char_of(TyPArena *a, int64_t n) {
    char *out = tyP_arena_alloc(a, 5);
    uint32_t c = (n < 0 || n > 0x10FFFF || (n >= 0xD800 && n <= 0xDFFF)) ? 0xFFFD : (uint32_t)n;
    if (c < 0x80) {
        out[0] = (char)c;
        out[1] = 0;
    } else if (c < 0x800) {
        out[0] = (char)(0xC0 | (c >> 6));
        out[1] = (char)(0x80 | (c & 0x3F));
        out[2] = 0;
    } else if (c < 0x10000) {
        out[0] = (char)(0xE0 | (c >> 12));
        out[1] = (char)(0x80 | ((c >> 6) & 0x3F));
        out[2] = (char)(0x80 | (c & 0x3F));
        out[3] = 0;
    } else {
        out[0] = (char)(0xF0 | (c >> 18));
        out[1] = (char)(0x80 | ((c >> 12) & 0x3F));
        out[2] = (char)(0x80 | ((c >> 6) & 0x3F));
        out[3] = (char)(0x80 | (c & 0x3F));
        out[4] = 0;
    }
    return out;
}

static TyPList_str ty_chars(TyPArena *a, const char *s) {
    size_t n = 0;
    for (const unsigned char *p = (const unsigned char *)s; *p;) {
        ty_utf8_next(&p);
        n++;
    }
    const char **items = tyP_arena_alloc(a, (n ? n : 1) * sizeof *items);
    size_t i = 0;
    for (const unsigned char *p = (const unsigned char *)s; *p;) items[i++] = ty_char_of(a, ty_utf8_next(&p));
    return (TyPList_str){n, items};
}

static int64_t ty_char_code(const char *s) {
    if (!*s) return -1;
    const unsigned char *p = (const unsigned char *)s;
    return ty_utf8_next(&p);
}

/* Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol. */
static TyPLoc ty_range_loc(const TyPLoc *locs, int lo, int hi, TyPLoc loc) {
    if (lo < hi) return (TyPLoc){locs[lo].start, locs[hi - 1].end};
    TyPPos p = lo > 0 ? locs[lo - 1].end : loc.start;
    return (TyPLoc){p, p};
}

/* ---------------- Lexing ---------------- */

/* Returns false with cx->err_msg set on failure */
typedef bool (*TyConvertFn)(TyCtx *cx, int kind, const char *s, TyPLoc loc, void **out);

/* The number types of the tables (TyLexClass, TyActBase, ...) are the narrowest that fit; they are
 * defined at the top of this file. */

/* One DFA for the lexers of all configurations, which differ in the start state. State 0 is dead. */
typedef struct {
    const TyLexClass *byte_class;
    size_t num_classes;
    const TyLexTrans *trans;
    /* 0: not accepting, 1: skip, >= 2: terminal */
    const TyLexAccept *accept;
    size_t start;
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
        size_t state = t->start;
        size_t last_len = (size_t)-1;
        int last_acc = 0;
        for (;;) {
            int ac = (int)t->accept[state];
            if (ac != 0 && i > start) {
                last_len = i - start;
                last_acc = ac;
            }
            if (i >= n) break;
            size_t nxt = t->trans[state * t->num_classes + t->byte_class[(unsigned char)data[i]]];
            if (nxt == 0) break;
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
        if (last_acc != 1) {
            const char *lexeme = ty_strndup(a, data + start, last_len);
            TyPLoc loc = {pos, end};
            TyCtx cx = {a, x, NULL, loc, NULL};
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

/* What a syntax error message needs to know about a state (see ty_syntax_error) */
typedef struct {
    /* what it expects ("": nothing to say) and what was just read */
    const char *desc;
    const char *ctx;
    /* hand-written message from a .messages file ("": none) */
    const char *message;
    /* desc is a single category */
    bool single;
    /* +close / -close for bracket states */
    int bracket;
} TyErrInfo;

typedef struct {
    /* Actions and gotos, rows packed by row displacement: the entry of row b, column c is in cell
     * b + c if the low half of that cell is c. Rows of all configurations are in one array, equal ones
     * once. The high half is the code plus a bias of half its range. Actions: >= 0 shift target, -1
     * accept, <= -2 reduce (production = -code - 2); a biased code of 0 is the state's most frequent
     * reduction, act_default[state] (a production), kept out of the row so that more rows are equal. */
    const TyActCell *act_cells;
    const TyGotoCell *goto_cells;
    const TyActBase *act_base;
    const TyActDefault *act_default;
    const TyGotoBase *goto_base;
    const TyProd *prods;
    int num_terms;
    const char *const *term_names;
    /* kernel items of state s, k = state_kernel[s]: pairs (production, dot) in
     * kernel_items[2 * kernel_off[k] .. 2 * kernel_off[k + 1]] */
    const TyStateKernel *state_kernel;
    const TyKernelOff *kernel_off;
    const TyKernelItem *kernel_items;
    const char *const *prod_lhs;
    const char *const *const *prod_rhs;
    /* Syntax error messages of state s: errors[state_error[s]] */
    const TyStateError *state_error;
    const TyErrInfo *errors;
    /* GLR (empty unless #[glr]): actions besides the one in the action table, as triples
     * (state, terminal, code) sorted by (state, terminal), extra_len of them; #[prefer] of each
     * production; display name of each nonterminal */
    const int32_t *extra;
    size_t extra_len;
    const bool *prefer;
    const char *const *nt_names;
    /* #[repair] (repair_terms_len = 0 unless declared): for each terminal, -1 if a repair never inserts
     * it, -2 if it is inserted without a value, else the production computing its value (#[missing]);
     * and the nonterminals a repair may insert, as pairs (nonterminal, production), repair_nts_len of them */
    const int32_t *repair_terms;
    size_t repair_terms_len;
    const int32_t *repair_nts;
    size_t repair_nts_len;
} TyParseTables;

#define TY_COLUMN(cell, bits) ((cell) & (((uint64_t)1 << (bits)) - 1))
#define TY_BIAS(bits) ((int64_t)1 << ((bits)-1))

static inline bool ty_action(const TyParseTables *t, int state, int term, int32_t *code) {
    TyActCell c = t->act_cells[(size_t)t->act_base[state] + (size_t)term];
    if (TY_COLUMN(c, TY_ACT_BITS) != (uint64_t)term) return false;
    c >>= TY_ACT_BITS;
    *code = c ? (int32_t)((int64_t)c - TY_BIAS(TY_ACT_BITS)) : -(int32_t)t->act_default[state] - 2;
    return true;
}

/* -1 if there is none */
static inline int ty_goto_opt(const TyParseTables *t, int state, int nt) {
    TyGotoCell c = t->goto_cells[(size_t)t->goto_base[state] + (size_t)nt];
    if (TY_COLUMN(c, TY_GOTO_BITS) != (uint64_t)nt) return -1;
    return (int)((int64_t)(c >> TY_GOTO_BITS) - TY_BIAS(TY_GOTO_BITS));
}

static inline int ty_goto(const TyParseTables *t, int state, int nt) {
    int to = ty_goto_opt(t, state, nt);
    if (to < 0) abort();
    return to;
}

/* The symbol a state is entered on ("" for a start state) */
static const char *ty_state_symbol(const TyParseTables *t, int state) {
    const TyKernelItem *it = t->kernel_items + 2 * (size_t)t->kernel_off[t->state_kernel[state]];
    return it[1] > 0 ? t->prod_rhs[it[0]][it[1] - 1] : "";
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
    int32_t code;
    size_t n = 0;
    for (int k = 0; k < t->num_terms; k++) n += k != 1 && ty_action(t, s, k, &code);
    const char **items = tyP_arena_alloc(env->arena, (n ? n : 1) * sizeof *items);
    size_t i = 0;
    for (int k = 0; k < t->num_terms; k++)
        if (k != 1 && ty_action(t, s, k, &code)) items[i++] = t->term_names[k];
    return (TyPList_str){n, items};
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
    *out = (TyPElement){f->state, ty_state_symbol(env->tables, f->state), f->value, f->loc};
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
        items[--i] = (TyPElement){f->state, ty_state_symbol(env->tables, f->state), f->value, f->loc};
    return (TyPElements){n, items};
}

TyPItems tyP_env_items(const TyPEnv *env, int state) {
    const TyParseTables *t = env->tables;
    if (state < 0) state = env->top->state;
    size_t first = t->kernel_off[t->state_kernel[state]], n = t->kernel_off[t->state_kernel[state] + 1] - first;
    TyPItem *items = tyP_arena_alloc(env->arena, (n ? n : 1) * sizeof *items);
    for (size_t k = 0; k < n; k++) {
        int p = (int)t->kernel_items[2 * (first + k)];
        int dot = (int)t->kernel_items[2 * (first + k) + 1];
        size_t rl = 0;
        while (t->prod_rhs[p][rl]) rl++;
        items[k] = (TyPItem){p, dot, t->prod_lhs[p], rl, t->prod_rhs[p]};
    }
    return (TyPItems){n, items};
}

TyPItem tyP_env_production(const TyPEnv *env, int production) {
    const TyParseTables *t = env->tables;
    size_t rl = 0;
    while (t->prod_rhs[production][rl]) rl++;
    return (TyPItem){production, (int)rl, t->prod_lhs[production], rl, t->prod_rhs[production]};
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
    const TyErrInfo *info = &t->errors[t->state_error[s]];
    if (info->message[0]) {
        TyPSyntaxError *e = tyP_arena_alloc(env->arena, sizeof *e);
        *e = (TyPSyntaxError){la->loc, info->message, expected, found};
        return e;
    }
    /* Tokens whose insertion would let the parser take the lookahead */
    size_t nfits = 0;
    int first_fit = -1;
    int *fits = tyP_arena_alloc(env->arena, (expected.len + 1) * sizeof *fits);
    for (int k = 2; k < t->num_terms; k++) {
        const TyFrame *f = ty_feed(env->arena, t, env->top, k);
        if (f && ty_feed(env->arena, t, f, la->kind)) {
            if (nfits == 0) first_fit = k;
            fits[nfits++] = k;
        }
    }
    TyBuf b = {env->arena, 0, 0, 0};
    if (!info->single && nfits == 1) {
        ty_buf_str(&b, "expected ");
        ty_buf_str(&b, t->term_names[first_fit]);
        if (la->kind == 0) {
            ty_buf_str(&b, " at end of input");
        } else {
            ty_buf_str(&b, " before ");
            ty_buf_str(&b, found);
        }
    } else if (info->desc[0]) {
        ty_buf_str(&b, "expected ");
        ty_buf_str(&b, info->desc);
        ty_buf_str(&b, info->ctx);
        ty_buf_str(&b, ", found ");
        ty_buf_str(&b, found);
    } else {
        ty_buf_str(&b, "unexpected ");
        ty_buf_str(&b, found);
        ty_buf_str(&b, info->ctx);
    }
    /* The innermost unclosed bracket, if inserting its closing bracket would fix the error */
    size_t depth = 0;
    for (const TyFrame *fr = env->top; fr->below; fr = fr->below) depth++;
    int *pending = tyP_arena_alloc(env->arena, (depth + 1) * sizeof *pending);
    size_t np = 0;
    for (const TyFrame *fr = env->top; fr->below; fr = fr->below) {
        int br = t->errors[t->state_error[fr->state]].bracket;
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
                    ty_buf_str(&b, ty_state_symbol(t, fr->state));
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
    TyCtx cx = {env->arena, env->x, NULL, loc, NULL};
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
    for (int k = 0; k < t->num_terms; k++) {
        int32_t code;
        if (!ty_action(t, state, k, &code)) continue;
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
            TyCtx cx = {a, x, NULL, loc, NULL};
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
            if (n == cap) { /* an empty production grows the stack too */
                cap *= 2;
                st = realloc(st, cap * sizeof *st);
                if (!st) abort();
            }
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
/* ---------------- Repairs (#[repair]) ----------------
 *
 * The same search as the Python runtime: costs 1 to TY_REPAIR_COST, deletions from 0 up, insertions
 * depth-first (nonterminals with #[missing] first, then terminals), checked on the next
 * TY_REPAIR_CHECK tokens, within a budget of TY_REPAIR_BUDGET simulated steps. */

#define TY_REPAIR_COST 3
#define TY_REPAIR_CHECK 3
#define TY_REPAIR_BUDGET 4000

/* A symbol a repair inserts: a terminal (nt < 0) or a nonterminal with its value (in tok). */
typedef struct {
    int nt;
    TyPToken tok;
} TyInsert;

/* Token p; past the end, the final EOF repeats */
static TyPToken ty_token_at(TyPTokens tokens, size_t p) { return tokens.items[p < tokens.len ? p : tokens.len - 1]; }

/* The search: stacks of states are arrays, copied at each step */
typedef struct {
    const TyParseTables *t;
    const TyPToken *toks;
    size_t ntoks;
    int *cands;
    int ncands;
    long budget;
    int seq[TY_REPAIR_COST];
} TyRepair;

/* A stack of states, grown as needed */
typedef struct {
    int *st;
    size_t n, cap;
} TyRStack;

static void ty_rpush(TyRStack *s, int state) {
    if (s->n == s->cap) {
        s->cap = s->cap * 2 + 8;
        s->st = realloc(s->st, s->cap * sizeof *s->st);
    }
    s->st[s->n++] = state;
}

static TyRStack ty_rcopy(const TyRStack *s) {
    TyRStack c = {malloc((s->n + 8) * sizeof *c.st), s->n, s->n + 8};
    memcpy(c.st, s->st, s->n * sizeof *c.st);
    return c;
}

/* Feed a terminal on states, changing s in place: 0 after a shift, 1 on accept, 2 on an error. */
static int ty_repair_step(const TyParseTables *t, TyRStack *s, int kind) {
    for (;;) {
        int32_t code;
        if (!ty_action(t, s->st[s->n - 1], kind, &code)) return 2;
        if (code == -1) return 1;
        if (code >= 0) {
            ty_rpush(s, code);
            return 0;
        }
        const TyProd *p = &t->prods[-code - 2];
        s->n -= (size_t)p->n;
        ty_rpush(s, ty_goto(t, s->st[s->n - 1], p->lhs));
    }
}

static bool ty_repair_check(TyRepair *r, const TyRStack *st, size_t d) {
    TyRStack s = ty_rcopy(st);
    bool ok = true;
    for (size_t i = d; i < d + TY_REPAIR_CHECK && i < r->ntoks; i++) {
        r->budget--;
        int res = ty_repair_step(r->t, &s, r->toks[i].kind);
        if (res == 2) {
            ok = false;
            break;
        }
        if (res == 1) break;
    }
    free(s.st);
    return ok;
}

static bool ty_repair_dfs(TyRepair *r, const TyRStack *st, int left, int at, size_t d) {
    if (left == 0) return ty_repair_check(r, st, d);
    bool found = false;
    for (int ci = 0; ci < r->ncands && !found; ci++) {
        if (r->budget <= 0) break;
        r->budget--;
        int c = r->cands[ci];
        TyRStack s = ty_rcopy(st);
        bool ok = true;
        if (c >= 0) {
            ok = ty_repair_step(r->t, &s, c) == 0;
        } else {
            int to = ty_goto_opt(r->t, s.st[s.n - 1], -c - 1);
            if (to < 0) ok = false;
            else ty_rpush(&s, to);
        }
        if (ok) {
            r->seq[at] = c;
            found = ty_repair_dfs(r, &s, left - 1, at + 1, d);
        }
        free(s.st);
    }
    return found;
}

/* Repair the error of h if possible (see _try_repair in the Python runtime). The lookahead is
 * token *p - 1 (a repair is not tried while inserted symbols are pending); *p moves to the first
 * token not deleted. */
static bool ty_try_repair(TyPCheckpoint h, TyPTokens tokens, size_t *p, TyInsert *ins, size_t *nins, TyPCheckpoint *out) {
    const TyPEnv *e = h.env;
    const TyParseTables *t = e->tables;
    TyPArena *a = e->arena;
    TyPToken toks[TY_REPAIR_COST + TY_REPAIR_CHECK];
    size_t ntoks = 1;
    toks[0] = *e->lookahead;
    /* The final EOF may have been read without moving past it */
    if (toks[0].kind == 0) *p = tokens.len;
    while (ntoks < TY_REPAIR_COST + TY_REPAIR_CHECK && toks[ntoks - 1].kind != 0) {
        TyPToken tk = ty_token_at(tokens, *p - 1 + ntoks);
        if (tk.kind == 1) break;
        toks[ntoks++] = tk;
    }
    TyRepair r;
    r.t = t;
    r.toks = toks;
    r.ntoks = ntoks;
    r.ncands = 0;
    r.cands = malloc((t->repair_nts_len + t->repair_terms_len + 1) * sizeof *r.cands);
    for (size_t k = 0; k < t->repair_nts_len; k++) r.cands[r.ncands++] = -t->repair_nts[2 * k] - 1;
    for (size_t k = 2; k < t->repair_terms_len; k++)
        if (t->repair_terms[k] != -1) r.cands[r.ncands++] = (int)k;
    r.budget = TY_REPAIR_BUDGET;
    size_t n = 0;
    for (const TyFrame *f = e->top; f; f = f->below) n++;
    TyRStack st = {malloc(n * sizeof(int)), n, n};
    {
        size_t k = n;
        for (const TyFrame *f = e->top; f; f = f->below) st.st[--k] = f->state;
    }
    int found_d = -1, found_len = 0;
    for (int cost = 1; cost <= TY_REPAIR_COST && found_d < 0; cost++) {
        for (int d = 0; d <= cost; d++) {
            if (d > 0 && ((size_t)d >= ntoks || toks[d - 1].kind == 0)) break;
            if (ty_repair_dfs(&r, &st, cost - d, 0, (size_t)d)) {
                found_d = d;
                found_len = cost - d;
                break;
            }
            if (r.budget <= 0) break;
        }
        if (r.budget <= 0) break;
    }
    free(st.st);
    free(r.cands);
    if (found_d < 0) return false;
    size_t d = (size_t)found_d;
    TyPPos at = toks[d].loc.start;
    TyPLoc loc = {at, at};
    for (int k = 0; k < found_len; k++) {
        int c = r.seq[k];
        TyCtx cx = {a, e->x, NULL, loc, NULL};
        void *value = NULL;
        int prod = -1;
        if (c >= 0) {
            prod = t->repair_terms[c];
        } else {
            for (size_t j = 0; j < t->repair_nts_len; j++)
                if (t->repair_nts[2 * j] == -c - 1) prod = t->repair_nts[2 * j + 1];
        }
        if (prod >= 0 && !t->prods[prod].fn(&cx, NULL, NULL, loc, &value)) return false;
        ins[k] = (TyInsert){c >= 0 ? -1 : -c - 1, {c >= 0 ? c : 0, value, loc, ""}};
    }
    *nins = (size_t)found_len;
    TyBuf b = {a, 0, 0, 0};
    if (h.error) {
        ty_buf_str(&b, h.error->message);
        ty_buf_str(&b, " (repaired by ");
        ty_buf_str(&b, d == 0 ? "inserting " : found_len == 0 ? "deleting " : "replacing ");
        for (size_t k = 0; k < d; k++) {
            if (k) ty_buf_str(&b, " ");
            ty_buf_str(&b, toks[k].kind == 0 ? "end of input" : t->term_names[toks[k].kind]);
        }
        if (d > 0 && found_len > 0) ty_buf_str(&b, " with ");
        for (int k = 0; k < found_len; k++) {
            if (k) ty_buf_str(&b, " ");
            int c = r.seq[k];
            ty_buf_str(&b, c >= 0 ? t->term_names[c] : t->nt_names[-c - 1]);
        }
        ty_buf_str(&b, ")");
    }
    TyPEnv *c = ty_env_copy(e);
    if (h.error) {
        TyPSyntaxError *info = tyP_arena_alloc(a, sizeof *info);
        *info = *h.error;
        info->message = ty_buf_done(&b);
        c->errors = ty_errs_push(a, info, c->errors);
    }
    c->lookahead = NULL;
    *p = *p - 1 + d;
    *out = ty_cp(TYP_INPUT_NEEDED, c);
    return true;
}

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
    /* The next token to read (past the end, the final EOF repeats), and symbols a repair inserts:
     * offered before reading on */
    size_t p = pending ? (size_t)(pending - tokens.items) + 1 : i;
    TyInsert ins[TY_REPAIR_COST];
    size_t nins = 0, iins = 0;
    for (;;) {
        switch (cp.kind) {
        case TYP_INPUT_NEEDED: {
            if (iins < nins) {
                TyInsert *s = &ins[iins++];
                if (s->nt >= 0) {
                    TyPEnv *e = ty_env_copy(cp.env);
                    TyFrame *nf = tyP_arena_alloc(a, sizeof *nf);
                    *nf = (TyFrame){ty_goto(t, e->top->state, s->nt), s->tok.value, s->tok.loc, e->top};
                    e->top = nf;
                    cp = ty_cp(TYP_INPUT_NEEDED, e);
                } else {
                    cp = tyP_offer(cp, s->tok);
                }
                break;
            }
            cp = tyP_offer(cp, ty_token_at(tokens, p++));
            break;
        }
        case TYP_HANDLING_ERROR:
            if (t->repair_terms_len > 0 && cp.ty_pop == 0 && !cp.ty_consume && iins == nins) {
                TyPCheckpoint r;
                if (ty_try_repair(cp, tokens, &p, ins, &nins, &r)) {
                    iins = 0;
                    cp = r;
                    break;
                }
            }
            cp = tyP_resume(cp);
            break;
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

/* ---------------- GLR ----------------
 *
 * A graph-structured stack; reductions are recorded as derivations and evaluated after the parse,
 * once ambiguities are resolved. See the Python runtime: every language runs the same algorithm.
 * Everything lives in the arena; lists keep insertion order. */

typedef struct TyGEdge TyGEdge;

typedef struct TyGDeriv {
    int prod;
    int nkids;
    TyGEdge **kids;
    TyPPos end;
    struct TyGDeriv *next;
} TyGDeriv;

typedef struct TyGNode {
    int state;
    TyPPos end;
    TyGEdge *edges, *last_edge;
} TyGNode;

struct TyGEdge {
    TyGNode *to;
    const TyPToken *leaf;
    TyGDeriv *derivs, *last_deriv;
    int nderivs;
    long score; /* number of #[prefer] productions in the best reading (-1: not computed yet) */
    bool done;
    void *value;
    TyPLoc loc;
    TyGEdge *next;
};

/* Growable array of pointers (malloc) */
typedef struct {
    void **p;
    size_t len, cap;
} TyVec;

static void ty_vec_push(TyVec *v, void *x) {
    if (v->len == v->cap) {
        v->cap = v->cap ? v->cap * 2 : 16;
        v->p = realloc(v->p, v->cap * sizeof *v->p);
        if (!v->p) abort();
    }
    v->p[v->len++] = x;
}

/* Actions of (state, kind): the main one, then the extra ones. Returns how many (at most 64). */
static int ty_glr_actions(const TyParseTables *t, int state, int kind, int32_t *out) {
    int32_t code;
    if (!ty_action(t, state, kind, &code)) return 0;
    int n = 0;
    out[n++] = code;
    size_t lo = 0, hi = t->extra_len;
    while (lo < hi) {
        size_t mid = (lo + hi) / 2;
        const int32_t *e = t->extra + 3 * mid;
        if (e[0] < state || (e[0] == state && e[1] < kind)) lo = mid + 1;
        else hi = mid;
    }
    for (size_t k = lo; k < t->extra_len && t->extra[3 * k] == state && t->extra[3 * k + 1] == kind && n < 64; k++) out[n++] = t->extra[3 * k + 2];
    return n;
}

typedef struct {
    TyGNode *pred;
    TyGEdge **kids;
} TyGPath;

typedef struct {
    TyPArena *a;
    TyGEdge *via;
    TyGEdge **stack;
    int size;
    TyGPath *out;
    size_t len, cap;
} TyGWalk;

static void ty_glr_walk(TyGWalk *w, TyGNode *node, int k, bool used) {
    if (k == 0) {
        if (w->via && !used) return;
        if (w->len == w->cap) {
            w->cap = w->cap ? w->cap * 2 : 8;
            w->out = realloc(w->out, w->cap * sizeof *w->out);
            if (!w->out) abort();
        }
        TyGEdge **kids = tyP_arena_alloc(w->a, (size_t)(w->size ? w->size : 1) * sizeof *kids);
        for (int i = 0; i < w->size; i++) kids[i] = w->stack[w->size - 1 - i];
        w->out[w->len++] = (TyGPath){node, kids};
        return;
    }
    for (TyGEdge *e = node->edges; e; e = e->next) {
        w->stack[w->size - k] = e;
        ty_glr_walk(w, e->to, k - 1, used || e == w->via);
    }
}

static TyGEdge *ty_glr_edge(TyPArena *a, TyGNode *m, TyGNode *to, const TyPToken *leaf, TyGDeriv *d) {
    TyGEdge *e = tyP_arena_alloc(a, sizeof *e);
    e->to = to;
    e->leaf = leaf;
    e->derivs = e->last_deriv = d;
    e->nderivs = d ? 1 : 0;
    e->score = -1;
    if (m->last_edge) m->last_edge->next = e;
    else m->edges = e;
    m->last_edge = e;
    return e;
}

static bool ty_same_deriv(const TyGDeriv *x, const TyGDeriv *y) {
    if (x->prod != y->prod || x->nkids != y->nkids || x->end.offset != y->end.offset) return false;
    for (int i = 0; i < x->nkids; i++)
        if (x->kids[i] != y->kids[i]) return false;
    return true;
}

typedef struct {
    TyGNode *n;
    int prod;
    TyGEdge *via;
} TyGItem;

static TyPSyntaxError *ty_glr_syntax_error(const TyParseTables *t, TyPArena *a, TyVec *frontier, const TyPToken *tok) {
    int32_t acts[64];
    int kind = tok->kind;
    TyVec dead = {0};
    for (size_t i = 0; i < frontier->len; i++) {
        TyGNode *n = frontier->p[i];
        if (ty_glr_actions(t, n->state, kind, acts) == 0) ty_vec_push(&dead, n);
    }
    TyVec *d = dead.len ? &dead : frontier;
    int s = ((TyGNode *)d->p[0])->state;
    const char *found = kind == 0 ? "end of input" : t->term_names[kind];
    /* Union of the terminals the dead states accept, in terminal order */
    bool *seen = tyP_arena_alloc(a, (size_t)t->num_terms);
    size_t count = 0;
    for (size_t i = 0; i < d->len; i++) {
        int st = ((TyGNode *)d->p[i])->state;
        for (int k = 0; k < t->num_terms; k++) {
            int32_t code;
            if (k != 1 && !seen[k] && ty_action(t, st, k, &code)) {
                seen[k] = true;
                count++;
            }
        }
    }
    const char **items = tyP_arena_alloc(a, (count ? count : 1) * sizeof *items);
    size_t c = 0;
    for (int k = 0; k < t->num_terms; k++)
        if (seen[k]) items[c++] = t->term_names[k];
    const TyErrInfo *info = &t->errors[t->state_error[s]];
    TyBuf b = {a, NULL, 0, 0};
    if (info->message[0]) {
        ty_buf_str(&b, info->message);
    } else if (info->desc[0]) {
        ty_buf_str(&b, "expected ");
        ty_buf_str(&b, info->desc);
        ty_buf_str(&b, info->ctx);
        ty_buf_str(&b, ", found ");
        ty_buf_str(&b, found);
    } else {
        ty_buf_str(&b, "unexpected ");
        ty_buf_str(&b, found);
        ty_buf_str(&b, info->ctx);
    }
    free(dead.p);
    TyPSyntaxError *e = tyP_arena_alloc(a, sizeof *e);
    *e = (TyPSyntaxError){tok->loc, ty_buf_done(&b), {count, items}, found};
    return e;
}

static TyPPos ty_glr_span_end(const TyGEdge *e, bool last) {
    for (;;) {
        if (e->leaf) return last ? e->leaf->loc.end : e->leaf->loc.start;
        const TyGDeriv *d = e->derivs;
        if (d->nkids == 0) return d->end;
        e = last ? d->kids[d->nkids - 1] : d->kids[0];
    }
}

static long ty_glr_deriv_score(const TyParseTables *t, const TyGDeriv *d) {
    long s = t->prefer[d->prod] ? 1 : 0;
    for (int k = 0; k < d->nkids; k++) s += d->kids[k]->score;
    return s;
}

/* Score every edge below root: the most #[prefer] productions any of its readings contains.
 * The stack holds edges; a tagged pointer (low bit set) marks an edge whose children are done. */
static void ty_glr_scores(const TyParseTables *t, TyGEdge *root) {
    TyVec stack = {0};
    ty_vec_push(&stack, root);
    while (stack.len) {
        uintptr_t top = (uintptr_t)stack.p[--stack.len];
        TyGEdge *e = (TyGEdge *)(top & ~(uintptr_t)1);
        if (e->score >= 0) continue;
        if (e->leaf) {
            e->score = 0;
            continue;
        }
        if (!(top & 1)) {
            ty_vec_push(&stack, (void *)((uintptr_t)e | 1));
            for (TyGDeriv *d = e->derivs; d; d = d->next)
                for (int k = 0; k < d->nkids; k++)
                    if (d->kids[k]->score < 0) ty_vec_push(&stack, d->kids[k]);
            continue;
        }
        long best = -1;
        for (TyGDeriv *d = e->derivs; d; d = d->next) {
            long s = ty_glr_deriv_score(t, d);
            if (s > best) best = s;
        }
        e->score = best;
    }
    free(stack.p);
}

static TyGDeriv *ty_glr_choose(const TyParseTables *t, TyPArena *a, TyGEdge *e, TyPSyntaxError **err) {
    if (e->nderivs == 1) return e->derivs;
    int cands = 0;
    TyGDeriv *pick = NULL;
    for (TyGDeriv *d = e->derivs; d; d = d->next)
        if (ty_glr_deriv_score(t, d) == e->score) {
            cands++;
            if (!pick) pick = d;
        }
    if (cands == 1) return pick;
    TyBuf b = {a, NULL, 0, 0};
    ty_buf_str(&b, "ambiguous input: ");
    ty_buf_str(&b, ty_fmt_size(a, (size_t)cands));
    ty_buf_str(&b, " ways to read this as ");
    ty_buf_str(&b, t->nt_names[t->prods[e->derivs->prod].lhs]);
    TyPSyntaxError *x = tyP_arena_alloc(a, sizeof *x);
    *x = (TyPSyntaxError){{ty_glr_span_end(e, false), ty_glr_span_end(e, true)}, ty_buf_done(&b), {0, NULL}, ""};
    *err = x;
    return NULL;
}

static void *ty_glr_eval(const TyParseTables *t, TyPArena *a, const TyPExterns *x, TyGEdge *root, TyPSyntaxError **err) {
    ty_glr_scores(t, root);
    TyVec stack = {0};
    ty_vec_push(&stack, root);
    void *vals[64];
    TyPLoc locs[64];
    while (stack.len) {
        TyGEdge *e = stack.p[stack.len - 1];
        if (e->done) {
            stack.len--;
            continue;
        }
        if (e->leaf) {
            e->value = e->leaf->value;
            e->loc = e->leaf->loc;
            e->done = true;
            stack.len--;
            continue;
        }
        TyGDeriv *d = ty_glr_choose(t, a, e, err);
        if (!d) {
            free(stack.p);
            return NULL;
        }
        bool pushed = false;
        for (int k = d->nkids - 1; k >= 0; k--)
            if (!d->kids[k]->done) {
                ty_vec_push(&stack, d->kids[k]);
                pushed = true;
            }
        if (pushed) continue;
        void **v = d->nkids <= 64 ? vals : tyP_arena_alloc(a, (size_t)d->nkids * sizeof *v);
        TyPLoc *l = d->nkids <= 64 ? locs : tyP_arena_alloc(a, (size_t)d->nkids * sizeof *l);
        for (int k = 0; k < d->nkids; k++) {
            v[k] = d->kids[k]->value;
            l[k] = d->kids[k]->loc;
        }
        TyPLoc loc = d->nkids > 0 ? (TyPLoc){l[0].start, l[d->nkids - 1].end} : (TyPLoc){d->end, d->end};
        TyCtx cx = {a, x, NULL, loc, NULL};
        void *out = NULL;
        if (!t->prods[d->prod].fn(&cx, v, l, loc, &out)) {
            TyPSyntaxError *ex = tyP_arena_alloc(a, sizeof *ex);
            *ex = (TyPSyntaxError){cx.err_loc, cx.err_msg, {0, NULL}, ""};
            *err = ex;
            free(stack.p);
            return NULL;
        }
        e->value = out;
        e->loc = loc;
        e->done = true;
        stack.len--;
    }
    free(stack.p);
    return root->value;
}

/* Parse with the GLR parser. On an error or unresolved ambiguity returns NULL with *err set. */
static void *ty_glr_parse(const TyParseTables *t, int state, TyPArena *a, TyPTokens tokens, const TyPExterns *x, TyPSyntaxError **err) {
    int32_t acts[64], acts2[64];
    TyVec frontier = {0}, next = {0};
    TyGNode *start = tyP_arena_alloc(a, sizeof *start);
    start->state = state;
    start->end = (TyPPos){0, 1, 1};
    ty_vec_push(&frontier, start);
    TyPPos end = start->end;
    TyGItem *queue = NULL;
    size_t qcap = 0;
    TyGWalk w = {a, NULL, NULL, 0, NULL, 0, 0};
    void *result = NULL;
    for (size_t i = 0;; i++) {
        const TyPToken *tok = &tokens.items[i < tokens.len ? i : tokens.len - 1];
        int kind = tok->kind;
        if (kind == 1) {
            *err = ty_token_error(a, tok);
            goto done;
        }
        size_t qlen = 0;
#define TY_QPUSH(N, P, V)                                         \
    do {                                                          \
        if (qlen == qcap) {                                       \
            qcap = qcap ? qcap * 2 : 64;                          \
            queue = realloc(queue, qcap * sizeof *queue);         \
            if (!queue) abort();                                  \
        }                                                         \
        queue[qlen++] = (TyGItem){(N), (P), (V)};                 \
    } while (0)
        for (size_t f = 0; f < frontier.len; f++) {
            TyGNode *n = frontier.p[f];
            int na = ty_glr_actions(t, n->state, kind, acts);
            for (int k = 0; k < na; k++)
                if (acts[k] <= -2) TY_QPUSH(n, -acts[k] - 2, NULL);
        }
        for (size_t qi = 0; qi < qlen; qi++) {
            TyGItem it = queue[qi];
            const TyProd *p = &t->prods[it.prod];
            TyGEdge *stackbuf[64];
            w.via = it.via;
            w.stack = p->n <= 64 ? stackbuf : tyP_arena_alloc(a, (size_t)p->n * sizeof *w.stack);
            w.size = p->n;
            w.len = 0;
            ty_glr_walk(&w, it.n, p->n, false);
            for (size_t pi = 0; pi < w.len; pi++) {
                TyGNode *pred = w.out[pi].pred;
                int s2 = ty_goto(t, pred->state, p->lhs);
                TyGDeriv *d = tyP_arena_alloc(a, sizeof *d);
                *d = (TyGDeriv){it.prod, p->n, w.out[pi].kids, pred->end, NULL};
                TyGNode *m = NULL;
                for (size_t f = 0; f < frontier.len; f++)
                    if (((TyGNode *)frontier.p[f])->state == s2) {
                        m = frontier.p[f];
                        break;
                    }
                if (!m) {
                    m = tyP_arena_alloc(a, sizeof *m);
                    m->state = s2;
                    m->end = end;
                    ty_glr_edge(a, m, pred, NULL, d);
                    ty_vec_push(&frontier, m);
                    int na = ty_glr_actions(t, s2, kind, acts);
                    for (int k = 0; k < na; k++)
                        if (acts[k] <= -2) TY_QPUSH(m, -acts[k] - 2, NULL);
                    continue;
                }
                TyGEdge *old = NULL;
                for (TyGEdge *e = m->edges; e; e = e->next)
                    if (e->to == pred) {
                        old = e;
                        break;
                    }
                if (old) {
                    /* Another reading of the same symbol over the same input */
                    bool dup = false;
                    for (TyGDeriv *o = old->derivs; o; o = o->next)
                        if (ty_same_deriv(o, d)) dup = true;
                    if (!dup) {
                        old->last_deriv->next = d;
                        old->last_deriv = d;
                        old->nderivs++;
                    }
                    continue;
                }
                TyGEdge *e = ty_glr_edge(a, m, pred, NULL, d);
                /* Paths through the new edge may allow reductions already done elsewhere */
                for (size_t f = 0; f < frontier.len; f++) {
                    TyGNode *xn = frontier.p[f];
                    int na = ty_glr_actions(t, xn->state, kind, acts);
                    for (int k = 0; k < na; k++)
                        if (acts[k] <= -2 && t->prods[-acts[k] - 2].n > 0) TY_QPUSH(xn, -acts[k] - 2, e);
                }
            }
        }
#undef TY_QPUSH
        if (kind == 0) {
            for (size_t f = 0; f < frontier.len; f++) {
                TyGNode *n = frontier.p[f];
                int na = ty_glr_actions(t, n->state, 0, acts);
                for (int k = 0; k < na; k++)
                    if (acts[k] == -1) {
                        result = ty_glr_eval(t, a, x, n->edges, err);
                        goto done;
                    }
            }
        }
        next.len = 0;
        for (size_t f = 0; f < frontier.len; f++) {
            TyGNode *n = frontier.p[f];
            int na = ty_glr_actions(t, n->state, kind, acts2);
            for (int k = 0; k < na; k++) {
                if (acts2[k] < 0) continue;
                TyGNode *m = NULL;
                for (size_t j = 0; j < next.len; j++)
                    if (((TyGNode *)next.p[j])->state == acts2[k]) {
                        m = next.p[j];
                        break;
                    }
                if (!m) {
                    m = tyP_arena_alloc(a, sizeof *m);
                    m->state = acts2[k];
                    m->end = tok->loc.end;
                    ty_vec_push(&next, m);
                }
                ty_glr_edge(a, m, n, tok, NULL);
            }
        }
        if (next.len == 0) {
            *err = ty_glr_syntax_error(t, a, &frontier, tok);
            goto done;
        }
        TyVec tmp = frontier;
        frontier = next;
        next = tmp;
        end = tok->loc.end;
    }
done:
    free(frontier.p);
    free(next.p);
    free(queue);
    free(w.out);
    return result;
}

/* Parse with the GLR parser: stop at the first error or unresolved ambiguity. */
static void *ty_glr_run(const TyParseTables *t, int state, TyPArena *a, TyPTokens tokens, const TyPExterns *x, TyPSyntaxError **err) {
    *err = NULL;
    void *v = ty_glr_parse(t, state, a, tokens, x, err);
    return *err ? NULL : v;
}

/* The GLR parser does not recover from errors: the result holds the first error. */
static void *ty_glr_run_recover(const TyParseTables *t, int state, TyPArena *a, TyPTokens tokens, const TyPExterns *x, TyPErrors *errors,
                                bool *accepted) {
    TyPSyntaxError *err = NULL;
    void *v = ty_glr_parse(t, state, a, tokens, x, &err);
    TyPSyntaxError **items = tyP_arena_alloc(a, sizeof *items);
    if (err) {
        items[0] = err;
        *errors = (TyPErrors){1, items};
        *accepted = false;
        return NULL;
    }
    *errors = (TyPErrors){0, items};
    *accepted = true;
    return v;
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
