/* ------------------------------------------------------------------------
 * polypact runtime (C). Generated code; do not edit.
 * ------------------------------------------------------------------------ */

/* ---------------- Arena ---------------- */

/* A bump allocator. Values are taken from the start of the free part of the newest chunk and strings,
   which need no alignment, from its end. Chunks start at 64 KiB and double up to 4 MiB. */
typedef struct TyChunk {
    struct TyChunk *next;
    size_t size; /* of data */
    max_align_t data[];
} TyChunk;

/* A buffer with free slots below lo, the lowest used one (see ty_prepend) */
typedef struct {
    char *lo, *base;
} TyRoom;

struct TyPArena {
    char *cur;   /* the free part of the newest chunk, aligned for every generated type */
    size_t left; /* its size */
    size_t next_size;
    TyChunk *chunks;
    /* The buffers with free slots, an open-addressing hash table with key lo (malloc) */
    TyRoom *rooms;
    size_t rooms_len, rooms_cap;
    /* Memory for the values of check functions (see ty_scratch_open), kept if reused */
    struct TyPArena *scratch;
    bool reused;       /* reset at least once, so that the arena serves several parses */
    bool is_scratch;
    struct TyLent *lent; /* in a scratch arena: maps of other arenas whose table it changed */
};

/* Under AddressSanitizer, the memory an arena keeps at a reset is poisoned until it is allocated
   again, so that using a value of an earlier parse is reported */
#if defined(__SANITIZE_ADDRESS__)
#define TY_ASAN 1
#elif defined(__has_feature)
#if __has_feature(address_sanitizer)
#define TY_ASAN 1
#endif
#endif
#ifdef TY_ASAN
void __asan_poison_memory_region(void const volatile *addr, size_t size);
void __asan_unpoison_memory_region(void const volatile *addr, size_t size);
#define TY_POISON(p, n) __asan_poison_memory_region(p, n)
#define TY_UNPOISON(p, n) __asan_unpoison_memory_region(p, n)
#else
#define TY_POISON(p, n) ((void)0)
#define TY_UNPOISON(p, n) ((void)0)
#endif

/* n + m, and the size of n items of the given size: aborts when it does not fit in size_t (on 64-bit
   targets memory runs out long before) */
static inline size_t ty_sum(size_t n, size_t m) {
    if (n > SIZE_MAX - m) abort();
    return n + m;
}

static inline size_t ty_size(size_t n, size_t size) {
    if (n > SIZE_MAX / size) abort();
    return n * size;
}

/* realloc (malloc if p is NULL) for n > 0 items */
static void *ty_realloc(void *p, size_t n, size_t size) {
    p = realloc(p, ty_size(n, size));
    if (!p) abort();
    return p;
}

TyPArena *tyP_arena_new(void) {
    TyPArena *a = calloc(1, sizeof *a);
    if (!a) abort();
    a->next_size = 65536;
    return a;
}

void tyP_arena_free(TyPArena *a) {
    if (!a) return;
    TyChunk *c = a->chunks;
    while (c) {
        TyChunk *n = c->next;
        free(c);
        c = n;
    }
    free(a->rooms);
    tyP_arena_free(a->scratch);
    free(a);
}

void tyP_arena_reset(TyPArena *a) {
    a->reused = true;
    TyChunk *keep = NULL;
    for (TyChunk *c = a->chunks, *n; c; c = n) {
        n = c->next;
        if (!keep || c->size > keep->size) {
            free(keep);
            keep = c;
        } else {
            free(c);
        }
    }
    a->chunks = keep;
    a->cur = NULL;
    a->left = 0;
    if (keep) {
        keep->next = NULL;
        a->cur = (char *)keep->data;
        /* (A chunk of its own has any size) */
        a->left = keep->size / 8 * 8;
        TY_POISON(a->cur, a->left);
    }
    a->rooms_len = 0;
    if (a->rooms_cap) memset(a->rooms, 0, a->rooms_cap * sizeof *a->rooms);
    a->lent = NULL;
}

/* A chunk of its own for something large, or a new one to allocate from (then n bytes fit in it) */
static void *ty_grow(TyPArena *a, size_t n, bool top) {
    bool own = n > a->next_size / 4;
    size_t size = own ? n : a->next_size;
    TyChunk *c = ty_realloc(NULL, ty_sum(sizeof(TyChunk), size), 1);
    c->next = a->chunks;
    c->size = size;
    a->chunks = c;
    if (own) return c->data;
    if (a->next_size < 4194304) a->next_size *= 2;
    a->left = size - n;
    a->cur = (char *)c->data + (top ? 0 : n);
    TY_POISON(a->cur, a->left);
    return (char *)c->data + (top ? a->left : 0);
}

/* The alignment of the types of the parser and of semantic values */
#define TY_ALIGN 8

/* Uninitialized memory for a value */
static inline void *ty_alloc(TyPArena *a, size_t n) {
    n = ty_sum(n, TY_ALIGN - 1) / TY_ALIGN * TY_ALIGN;
    if (a->left < n) return ty_grow(a, n, false);
    char *p = a->cur;
    a->cur += n;
    a->left -= n;
    TY_UNPOISON(p, n);
    return p;
}

/* The same for n items */
static inline void *ty_alloc_n(TyPArena *a, size_t n, size_t size) { return ty_alloc(a, ty_size(n, size)); }

/* Uninitialized memory for n > 0 chars */
static inline char *ty_alloc_str(TyPArena *a, size_t n) {
    if (a->left < n) return ty_grow(a, n, true);
    a->left -= n;
    TY_UNPOISON(a->cur + a->left, n);
    return a->cur + a->left;
}

void *tyP_arena_alloc(TyPArena *a, size_t n) {
    if (n == 0) n = 1;
    while ((uintptr_t)a->cur % _Alignof(max_align_t)) ty_alloc(a, TY_ALIGN);
    void *p = ty_alloc(a, n);
    memset(p, 0, n);
    return p;
}

/* A literal as a tyP_str; TY_LIT is for initializers of static variables */
#define TY_LIT(s) {s, sizeof(s) - 1}
#define TY_STR(s) ((tyP_str)TY_LIT(s))

tyP_str tyP_str_of(const char *s) { return (tyP_str){s, strlen(s)}; }

static inline bool ty_streq(tyP_str a, tyP_str b) { return a.len == b.len && (a.len == 0 || memcmp(a.ptr, b.ptr, a.len) == 0); }

bool tyP_str_eq(tyP_str a, tyP_str b) { return ty_streq(a, b); }

static inline tyP_str ty_strndup(TyPArena *a, const char *s, size_t n) {
    char *p = ty_alloc_str(a, ty_sum(n, 1));
    if (n) memcpy(p, s, n);
    p[n] = 0;
    return (tyP_str){p, n};
}

tyP_str tyP_arena_strdup(TyPArena *a, const char *s) { return ty_strndup(a, s, strlen(s)); }

tyP_str tyP_arena_strndup(TyPArena *a, const char *s, size_t n) { return ty_strndup(a, s, n); }

static inline void *ty_box(TyPArena *a, const void *p, size_t n) {
    void *q = ty_alloc(a, n);
    memcpy(q, p, n);
    return q;
}

static tyP_str ty_copy_str(TyPArena *a, tyP_str s) { return ty_strndup(a, s.ptr, s.len); }

/* ---------------- Prepending to lists ----------------
   `[x, ..xs]` is a new array, but one made from a list of TY_ROOM_MIN items or more has free slots at
   its front, and prepending to a list that starts at the lowest used slot of such a buffer takes the
   next slot in place: building a list by prepending costs O(1) per item. A slot is written once,
   so lists that share a buffer do not affect each other. The arena knows the buffers by the address
   of their lowest used slot. */
#define TY_ROOM_MIN 8

/* The entry with key p, or the empty one where it would go */
static size_t ty_room_slot(const TyPArena *a, uintptr_t p) {
    size_t mask = a->rooms_cap - 1, i = (size_t)(((uint64_t)p * 0x9e3779b97f4a7c15u) >> 32) & mask;
    while (a->rooms[i].lo && (uintptr_t)a->rooms[i].lo != p) i = (i + 1) & mask;
    return i;
}

static void ty_room_add(TyPArena *a, char *lo, char *base) {
    if (2 * a->rooms_len >= a->rooms_cap) {
        TyRoom *old = a->rooms;
        size_t cap = a->rooms_cap;
        a->rooms_cap = cap ? 2 * cap : 16;
        a->rooms = calloc(a->rooms_cap, sizeof *a->rooms);
        if (!a->rooms) abort();
        for (size_t i = 0; i < cap; i++)
            if (old[i].lo) a->rooms[ty_room_slot(a, (uintptr_t)old[i].lo)] = old[i];
        free(old);
    }
    a->rooms[ty_room_slot(a, (uintptr_t)lo)] = (TyRoom){lo, base};
    a->rooms_len++;
}

static void ty_room_remove(TyPArena *a, size_t i) {
    size_t mask = a->rooms_cap - 1;
    a->rooms[i].lo = NULL;
    a->rooms_len--;
    /* Put back the entries that may have been moved past i */
    for (size_t j = (i + 1) & mask; a->rooms[j].lo; j = (j + 1) & mask) {
        TyRoom r = a->rooms[j];
        a->rooms[j].lo = NULL;
        a->rooms[ty_room_slot(a, (uintptr_t)r.lo)] = r;
    }
}

/* An array of len + 1 items of the given size: the first is for the caller to set, the others are
   those of items */
static void *ty_prepend(TyPArena *a, const void *items, size_t len, size_t size) {
    size_t room = 0;
    if (len >= TY_ROOM_MIN) {
        room = len + 1;
        if (a->rooms_len) {
            size_t i = ty_room_slot(a, (uintptr_t)items);
            if (a->rooms[i].lo) {
                char *base = a->rooms[i].base, *lo = a->rooms[i].lo - size;
                ty_room_remove(a, i);
                if (lo != base) ty_room_add(a, lo, base);
                return lo;
            }
            /* Replacing the first item of a list, `[y, ..tail]`: growth is less likely */
            if (a->rooms[ty_room_slot(a, (uintptr_t)items - size)].lo) room = len / 8 + 1;
        }
    }
    char *base = ty_alloc_n(a, ty_sum(ty_sum(room, 1), len), size), *p = base + room * size;
    if (len) memcpy(p + size, items, len * size);
    if (room) ty_room_add(a, p, base);
    return p;
}

/* Growable string buffer in the arena */
typedef struct {
    TyPArena *a;
    char *p;
    size_t len, cap;
} TyBuf;

static void ty_buf_add(TyBuf *b, const char *s, size_t n) {
    size_t need = ty_sum(ty_sum(b->len, n), 1);
    if (need > b->cap) {
        size_t cap = b->cap ? ty_size(b->cap, 2) : 64;
        while (cap < need) cap = ty_size(cap, 2);
        char *q = ty_alloc(b->a, cap);
        if (b->len) memcpy(q, b->p, b->len);
        b->p = q;
        b->cap = cap;
    }
    if (n) memcpy(b->p + b->len, s, n);
    b->len += n;
    b->p[b->len] = 0;
}

static void ty_buf_str(TyBuf *b, const char *s) { ty_buf_add(b, s, strlen(s)); }

static void ty_buf_text(TyBuf *b, tyP_str s) { ty_buf_add(b, s.ptr, s.len); }

static tyP_str ty_buf_done(TyBuf *b) { return b->p ? (tyP_str){b->p, b->len} : TY_STR(""); }

static tyP_str ty_fmt_size(TyPArena *a, size_t n) {
    char tmp[32];
    snprintf(tmp, sizeof tmp, "%zu", n);
    return tyP_arena_strdup(a, tmp);
}

/* ---------------- Messages ---------------- */

/* The arguments of ty_msg: TY_ARGS(x, y) */
#define TY_ARGS(...) (const tyP_str[]){__VA_ARGS__}, sizeof((const tyP_str[]){__VA_ARGS__}) / sizeof(tyP_str)

/* A template with its arguments in place of {0}, {1}, ...; {{0} stands for the text {0} */
static void ty_fill(TyBuf *b, tyP_str t, const tyP_str *args, size_t n) {
    size_t from = 0;
    for (size_t i = 0; i < t.len; i++) {
        if (t.ptr[i] != '{') continue;
        bool quoted = i + 1 < t.len && t.ptr[i + 1] == '{';
        size_t first = quoted ? i + 2 : i + 1, j = first, k = 0;
        for (; j < t.len && t.ptr[j] >= '0' && t.ptr[j] <= '9'; j++)
            if (k < n) k = k * 10 + (size_t)(t.ptr[j] - '0');
        if (j == first || j == t.len || t.ptr[j] != '}') continue;
        ty_buf_add(b, t.ptr + from, i - from);
        if (quoted) {
            from = i + 1;
        } else if (k < n) {
            ty_buf_text(b, args[k]);
            from = j + 1;
        } else {
            from = i;
        }
        i = j;
    }
    ty_buf_add(b, t.ptr + from, t.len - from);
}

/* #if locale */
/* A message from its source, which keeps what tyP_message_in translates apart from the
   rest: \1 t \3 is the message t, \1 t \2 a \2 b \3 the template t with the arguments a and b, which are
   sources too. What is outside of them is the same in all languages. \1 to \4 themselves are written as \4
   and A to D. */
typedef struct {
    const char *key, *text;
    size_t key_len, text_len;
} TyMessage;

typedef struct {
    size_t len;
    const TyMessage *items; /* sorted by key */
} TyMessages;

static tyP_str ty_translate(const TyMessages *l, tyP_str t) {
    size_t lo = 0, hi = l ? l->len : 0;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        const TyMessage *m = &l->items[mid];
        int c = memcmp(m->key, t.ptr, m->key_len < t.len ? m->key_len : t.len);
        if (c == 0 && m->key_len == t.len) return (tyP_str){m->text, m->text_len};
        if (c < 0 || (c == 0 && m->key_len < t.len)) lo = mid + 1;
        else hi = mid;
    }
    return t;
}

/* A template that is being read, with what is around it */
typedef struct TyOpen {
    struct TyOpen *outer;
    TyBuf b; /* the part that is being read */
    tyP_str *parts; /* those before */
    size_t len, cap;
} TyOpen;

static void ty_open_part(TyPArena *a, TyOpen *o) {
    if (o->len == o->cap) {
        size_t cap = o->cap ? 2 * o->cap : 4;
        tyP_str *parts = ty_alloc_n(a, cap, sizeof *parts);
        if (o->len) memcpy(parts, o->parts, o->len * sizeof *parts);
        o->parts = parts;
        o->cap = cap;
    }
    o->parts[o->len++] = ty_buf_done(&o->b);
    o->b = (TyBuf){a, 0, 0, 0};
}

static tyP_str ty_render(TyPArena *a, tyP_str source, const TyMessages *l) {
    TyOpen bottom = {NULL, {a, 0, 0, 0}, NULL, 0, 0}, *top = &bottom;
    size_t from = 0;
    for (size_t i = 0; i < source.len; i++) {
        char c = source.ptr[i];
        if (c < 1 || c > 4) continue;
        ty_buf_add(&top->b, source.ptr + from, i - from);
        if (c == 1) {
            TyOpen *o = ty_alloc(a, sizeof *o);
            *o = (TyOpen){top, {a, 0, 0, 0}, NULL, 0, 0};
            top = o;
        } else if (c == 2) {
            ty_open_part(a, top);
        } else if (c == 3) {
            ty_open_part(a, top);
            tyP_str t = ty_translate(l, top->parts[0]);
            TyBuf *b = &top->outer->b;
            if (top->len > 1) ty_fill(b, t, top->parts + 1, top->len - 1);
            else ty_buf_text(b, t);
            top = top->outer;
        } else {
            char x = (char)(source.ptr[++i] & 7);
            ty_buf_add(&top->b, &x, 1);
        }
        from = i + 1;
    }
    ty_buf_add(&top->b, source.ptr + from, source.len - from);
    return ty_buf_done(&top->b);
}

/* #end */
/* Text that is not translated, as an argument of ty_msg */
static tyP_str ty_quote(TyPArena *a, tyP_str s) {
    (void)a;
    /* #if locale */
    for (size_t i = 0; i < s.len; i++) {
        if (s.ptr[i] < 1 || s.ptr[i] > 4) continue;
        TyBuf b = {a, 0, 0, 0};
        for (size_t j = 0; j < s.len; j++) {
            char c = s.ptr[j], x[2] = {4, (char)(c + 0x40)};
            ty_buf_add(&b, c >= 1 && c <= 4 ? x : &c, c >= 1 && c <= 4 ? 2 : 1);
        }
        return ty_buf_done(&b);
    }
    /* #end */
    return s;
}

/* A message or a name without arguments */
static tyP_str ty_text(TyPArena *a, tyP_str s) {
    /* #if locale */
    TyBuf b = {a, 0, 0, 0};
    ty_buf_str(&b, "\1");
    ty_buf_text(&b, ty_quote(a, s));
    ty_buf_str(&b, "\3");
    s = ty_buf_done(&b);
    /* #end */
    (void)a;
    return s;
}

static tyP_str ty_name(TyPArena *a, const char *s) { return ty_text(a, tyP_str_of(s)); }

/* A message: a template and its arguments, from ty_msg, ty_text and ty_quote */
static tyP_str ty_msg(TyPArena *a, const char *t, const tyP_str *args, size_t n) {
    TyBuf b = {a, 0, 0, 0};
    /* #if locale */
    ty_buf_str(&b, "\1");
    ty_buf_str(&b, t);
    for (size_t i = 0; i < n; i++) {
        ty_buf_str(&b, "\2");
        ty_buf_text(&b, args[i]);
    }
    ty_buf_str(&b, "\3");
    /* #end */
    /* #if !locale */
    ty_fill(&b, tyP_str_of(t), args, n);
    /* #end */
    return ty_buf_done(&b);
}

/* An error with a message that ty_text or ty_msg made */
static TyPSyntaxError *ty_error(TyPArena *a, TyPLoc loc, tyP_str message, TyPList_str expected, tyP_str found) {
    TyPSyntaxError *e = ty_alloc(a, sizeof *e);
    /* #if locale */
    *e = (TyPSyntaxError){loc, ty_render(a, message, NULL), expected, found, message};
    /* #end */
    /* #if !locale */
    *e = (TyPSyntaxError){loc, message, expected, found};
    /* #end */
    return e;
}

/* An error of the lexer or an action, with nothing expected */
static TyPSyntaxError *ty_failure(TyPArena *a, TyPLoc loc, tyP_str message, tyP_str found) {
    return ty_error(a, loc, message, (TyPList_str){0, NULL}, found);
}

/* The message of an error as an argument of another */
static tyP_str ty_said(TyPArena *a, const TyPSyntaxError *e) {
    /* #if locale */
    if (e->ty_source.len) return e->ty_source;
    /* #end */
    return ty_text(a, e->message);
}

const char *tyP_loc_string(TyPArena *a, TyPLoc loc) {
    char tmp[128];
    snprintf(tmp, sizeof tmp, "%zu:%zu-%zu:%zu", loc.start.line, loc.start.col, loc.end.line, loc.end.col);
    return tyP_arena_strdup(a, tmp).ptr;
}

static tyP_str ty_pos_string(TyPArena *a, TyPPos p) {
    char tmp[64];
    snprintf(tmp, sizeof tmp, "%zu:%zu", p.line, p.col);
    return tyP_arena_strdup(a, tmp);
}

const char *tyP_error_string(TyPArena *a, const TyPSyntaxError *e) {
    TyBuf b = {a, 0, 0, 0};
    ty_buf_text(&b, ty_pos_string(a, e->loc.start));
    ty_buf_str(&b, ": ");
    ty_buf_text(&b, e->message);
    return ty_buf_done(&b).ptr;
}

/* The first syntax error or error-level report in *first; how many there are */
static size_t ty_first_error(const TyPParseError *e, TyPSyntaxError *first) {
    size_t n = e->errors.len;
    if (n) *first = *e->errors.items[0];
    for (size_t i = 0; i < e->diagnostics.len; i++) {
        const TyPReport *r = &e->diagnostics.items[i];
        if (r->level != TYP_LEVEL_ERROR || n++) continue;
        memset(first, 0, sizeof *first);
        first->loc = r->loc;
        first->message = r->message;
        /* #if locale */
        first->ty_source = r->ty_source;
        /* #end */
    }
    return n;
}

const char *tyP_parse_error_string(TyPArena *a, const TyPParseError *e) {
    TyPSyntaxError first;
    size_t n = ty_first_error(e, &first);
    if (!n) return "";
    TyBuf b = {a, 0, 0, 0};
    ty_buf_str(&b, tyP_error_string(a, &first));
    if (n > 1) {
        ty_buf_str(&b, " (and ");
        ty_buf_text(&b, ty_fmt_size(a, n - 1));
        ty_buf_str(&b, n == 2 ? " more error)" : " more errors)");
    }
    return ty_buf_done(&b).ptr;
}

/* #if locale */
/*@@LOCALES@@*/
static const TyMessages *ty_locale(const char *name) {
    for (size_t i = 0; tyP_locales[i]; i++)
        if (!strcmp(tyP_locales[i], name)) return &ty_locales[i];
    return NULL;
}

tyP_str tyP_message_in(TyPArena *a, const TyPSyntaxError *e, const char *locale) { return ty_render(a, ty_said(a, e), ty_locale(locale)); }

tyP_str tyP_report_message_in(TyPArena *a, const TyPReport *r, const char *locale) { return ty_render(a, r->ty_source, ty_locale(locale)); }

const char *tyP_parse_error_string_in(TyPArena *a, const TyPParseError *e, const char *locale) {
    TyPSyntaxError first;
    size_t n = ty_first_error(e, &first);
    if (!n) return "";
    tyP_str m = ty_said(a, &first);
    if (n == 2) m = ty_msg(a, "{0} (and 1 more error)", TY_ARGS(m));
    if (n > 2) m = ty_msg(a, "{0} (and {1} more errors)", TY_ARGS(m, ty_fmt_size(a, n - 1)));
    TyBuf b = {a, 0, 0, 0};
    ty_buf_text(&b, ty_pos_string(a, first.loc.start));
    ty_buf_str(&b, ": ");
    ty_buf_text(&b, ty_render(a, m, ty_locale(locale)));
    return ty_buf_done(&b).ptr;
}
/* #end */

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
    TyPArena *arena; /* the parse's: the reports are copied into it (the check runs in a scratch) */
    void *(*copy)(TyPArena *a, const void *d); /* copies a diagnostic (NULL: the spec has none) */
    TyPLevel (*level_of)(const void *levels, const void *d);
    const void *levels;
    TyPReport *items;
    size_t len, cap;
} TyReporter;

typedef struct {
    TyPArena *arena;
    const TyPExterns *x;
    /* set when an action fails */
    tyP_str err_msg;
    TyPLoc err_loc;
    /* in a check function, the collector of its reports */
    TyReporter *rep;
    //@fx
    /* the states of the handlers, which operations read and change */
    TyStates s;
    //@end
} TyCtx;

//@fx
/* (By name: no number of braces is right for the first member of every TyStates) */
#define TY_CTX(a_, x_, l_, r_) {.arena = a_, .x = x_, .err_loc = l_, .rep = r_}
//@plain
//- #define TY_CTX(a, x, loc, rep) {a, x, {0}, loc, rep}
//@end

/* ---------------- Persistent maps ----------------
   Map<K, V>: a hash table of keys (int64_t for int, bool and enum keys; strings) and boxed values,
   arena-allocated. The versions of a map share one table: the newest holds it, and each older one
   holds the change that turns it back into that version. Using an older version moves the table
   back to it ("rerooting"), so the usual use, where only the newest version is used, costs a table
   operation. */
typedef union {
    int64_t i;
    tyP_str s;
} TyMapKey;

typedef struct TyMapTable {
    TyPArena *arena;
    TyPArena *lent;        /* the scratch arena that has versions of the map, if any */
    bool str;              /* string keys */
    uint64_t secret;       /* of the hash function */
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

/* A number that whoever writes the input cannot know: from the system, or, without /dev/urandom, from
 * addresses and clocks */
static uint64_t ty_random(void) {
    uint64_t r = 0;
    FILE *f = fopen("/dev/urandom", "rb");
    if (f) {
        setvbuf(f, NULL, _IONBF, 0);
        if (fread(&r, sizeof r, 1, f) != 1) r = 0;
        fclose(f);
    }
    if (!r) {
        struct timespec ts = {0, 0};
        if (timespec_get(&ts, TIME_UTC) == 0) ts.tv_sec = time(NULL);
        r = ((uint64_t)ts.tv_sec << 30) ^ (uint64_t)ts.tv_nsec ^ ((uint64_t)clock() << 40);
        r = (r ^ (uint64_t)(uintptr_t)stdin) * 0x9e3779b97f4a7c15u ^ (uint64_t)(uintptr_t)&r;
    }
    return r | 1;
}

/* The secret of the hash tables of this process (of each table if the compiler has no atomics) */
static uint64_t ty_secret(void) {
#ifdef __STDC_NO_ATOMICS__
    return ty_random();
#else
    static _Atomic uint64_t secret;
    uint64_t s = secret;
    if (!s) {
        uint64_t r = ty_random();
        if (atomic_compare_exchange_strong(&secret, &s, r)) s = r;
    }
    return s;
#endif
}

static inline uint64_t ty_rotl(uint64_t x, int n) { return x << n | x >> (64 - n); }

static inline void ty_sip_round(uint64_t v[4]) {
    v[0] += v[1], v[1] = ty_rotl(v[1], 13) ^ v[0], v[0] = ty_rotl(v[0], 32);
    v[2] += v[3], v[3] = ty_rotl(v[3], 16) ^ v[2];
    v[0] += v[3], v[3] = ty_rotl(v[3], 21) ^ v[0];
    v[2] += v[1], v[1] = ty_rotl(v[1], 17) ^ v[2], v[2] = ty_rotl(v[2], 32);
}

/* SipHash-1-3 (without its final byte order, which does not matter here): without the secret, nobody
 * can find keys that collide, which would make every access as slow as a list */
static uint64_t ty_siphash(uint64_t secret, const void *data, size_t n) {
    uint64_t k0 = secret, k1 = secret * 0x9e3779b97f4a7c15u;
    uint64_t v[4] = {k0 ^ 0x736f6d6570736575u, k1 ^ 0x646f72616e646f6du, k0 ^ 0x6c7967656e657261u, k1 ^ 0x7465646279746573u};
    const unsigned char *p = data;
    uint64_t m, last = (uint64_t)n << 56;
    for (; n >= 8; n -= 8, p += 8) {
        memcpy(&m, p, 8);
        v[3] ^= m;
        ty_sip_round(v);
        v[0] ^= m;
    }
    for (size_t i = 0; i < n; i++) last |= (uint64_t)p[i] << 8 * i;
    v[3] ^= last;
    ty_sip_round(v);
    v[0] ^= last;
    v[2] ^= 0xff;
    for (int i = 0; i < 3; i++) ty_sip_round(v);
    return v[0] ^ v[1] ^ v[2] ^ v[3];
}

static uint64_t ty_map_hash(const TyMapTable *t, TyMapKey k) {
    return t->str ? ty_siphash(t->secret, k.s.ptr, k.s.len) : ty_siphash(t->secret, &k.i, sizeof k.i);
}

static bool ty_map_key_eq(bool str, TyMapKey a, TyMapKey b) { return str ? ty_streq(a.s, b.s) : a.i == b.i; }

/* The slot of k, or of where it would go (the first deleted slot on the way, else the empty one) */
static size_t ty_map_slot(const TyMapTable *t, TyMapKey k, bool *found) {
    size_t mask = t->cap - 1, i = (size_t)ty_map_hash(t, k) & mask, del = SIZE_MAX;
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
    t->keys = ty_alloc_n(t->arena, cap, sizeof *t->keys);
    t->vals = ty_alloc_n(t->arena, cap, sizeof *t->vals);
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

/* A map of another arena that a check function made new versions of, in its scratch arena. The table
   goes back to m before the scratch is gone (m and its other versions there refer to it no more). */
typedef struct TyLent {
    TyPMap *m;
    TyPArena *before;
    struct TyLent *next;
} TyLent;

static void ty_map_lend(TyPArena *a, TyPMap *m, TyMapTable *d) {
    TyLent *l = ty_alloc(a, sizeof *l);
    *l = (TyLent){m, d->lent, a->lent};
    a->lent = l;
    d->lent = a;
}

/* The arena for the values that a check function makes: they are not part of the result, so they go
   after the check. An arena that is reused keeps it for the next one. */
static TyPArena *ty_scratch_open(TyPArena *a) {
    TyPArena *s = a->scratch;
    a->scratch = NULL;
    if (!s) s = tyP_arena_new();
    s->is_scratch = true;
    return s;
}

static void ty_scratch_close(TyPArena *a, TyPArena *s) {
    for (TyLent *l = s->lent; l; l = l->next) ty_map_data(l->m)->lent = l->before;
    if (a->reused) {
        tyP_arena_reset(s);
        tyP_arena_free(a->scratch);
        a->scratch = s;
    } else {
        tyP_arena_free(s);
    }
}

/* m with k bound to the boxed value v, or without k (v NULL) */
static TyPMap *ty_map_with(TyPArena *a, TyPMap *m, bool str, TyMapKey k, void *v) {
    if (!m) {
        if (!v) return NULL;
        TyPMap *r = ty_alloc(a, sizeof *r);
        r->root = ty_alloc(a, sizeof *r->root);
        r->root->arena = a;
        r->root->lent = NULL;
        r->root->str = str;
        r->root->secret = ty_secret();
        ty_map_alloc(r->root, 8);
        ty_map_put(r->root, k, v);
        return r;
    }
    TyMapTable *d = ty_map_data(m);
    bool found;
    size_t i = ty_map_slot(d, k, &found);
    if (!v && !found) return m;
    if (a->is_scratch && d->arena != a && d->lent != a) ty_map_lend(a, m, d);
    /* Undoing a removal puts the key back: the one of the table, which may live longer than k */
    if (found) k = d->keys[i];
    void *old = ty_map_put(d, k, v);
    TyPMap *r = ty_alloc(a, sizeof *r);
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

static int ty_map_cmp_str(const void *a, const void *b) {
    tyP_str x = ((const TyMapKey *)a)->s, y = ((const TyMapKey *)b)->s;
    size_t n = x.len < y.len ? x.len : y.len;
    int c = n ? memcmp(x.ptr, y.ptr, n) : 0;
    return c ? c : x.len < y.len ? -1 : x.len > y.len;
}

/* The keys of m in order (ints by value, strings by their bytes) */
static TyMapKey *ty_map_keys(TyPArena *a, TyPMap *m, size_t *n) {
    *n = 0;
    if (!m) return NULL;
    TyMapTable *d = ty_map_data(m);
    TyMapKey *ks = ty_alloc_n(a, d->len ? d->len : 1, sizeof *ks);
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

/* Record a report at the level ty_report_level gave (the message is built only then), copied into the
   arena of the parse. */
static void ty_report_add(TyCtx *cx, TyPLevel level, void *d, tyP_str message, TyPLoc loc) {
    TyReporter *r = cx->rep;
    if (r->len == r->cap) {
        size_t cap = r->cap ? 2 * r->cap : 8;
        TyPReport *items = ty_alloc_n(r->arena, cap, sizeof *items);
        if (r->len) memcpy(items, r->items, r->len * sizeof *items);
        r->items = items;
        r->cap = cap;
    }
    /* #if locale */
    r->items[r->len++] = (TyPReport){level, d ? r->copy(r->arena, d) : NULL, ty_render(r->arena, message, NULL), loc, ty_copy_str(r->arena, message)};
    /* #end */
    /* #if !locale */
    r->items[r->len++] = (TyPReport){level, d ? r->copy(r->arena, d) : NULL, ty_copy_str(r->arena, message), loc};
    /* #end */
}

/* The reports of a check function that returned ok; an error raised in it (`fail`) is the last. */
static TyPReports ty_reports_done(TyCtx *cx, bool ok) {
    if (!ok) {
        ty_report_add(cx, TYP_LEVEL_ERROR, NULL, cx->err_msg, cx->err_loc);
    }
    ty_scratch_close(cx->rep->arena, cx->arena);
    return (TyPReports){cx->rep->len, cx->rep->items};
}

/* Whether a parse with these errors and reports succeeded */
static bool ty_parse_ok(const TyPParseError *e) {
    for (size_t i = 0; i < e->diagnostics.len; i++)
        if (e->diagnostics.items[i].level == TYP_LEVEL_ERROR) return false;
    return e->errors.len == 0;
}

/* A `SyntaxError { ... }` record built by an action. */
static TyPSyntaxError *ty_new_syntax_error(TyPArena *a, TyPLoc loc, tyP_str message, TyPList_str expected, tyP_str found) {
    return ty_error(a, loc, ty_text(a, message), expected, found);
}

/* The empty location at the start of the input (`#[check]` functions run at it). */
#define ty_no_loc ((TyPLoc){{0, 1, 1}, {0, 1, 1}})

/* An error with a message that ty_text or ty_msg made */
static bool ty_fail(TyCtx *cx, tyP_str msg, TyPLoc loc) {
    cx->err_msg = msg;
    cx->err_loc = loc;
    return false;
}

/* What an extern returned: NULL, or the message of an error at loc. It is copied, as the extern may
 * write the next one in the same buffer. */
static inline bool ty_ok(TyCtx *cx, const char *msg, const TyPLoc *loc) {
    return !msg || ty_fail(cx, ty_text(cx->arena, tyP_arena_strdup(cx->arena, msg)), *loc);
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
static tyP_str ty_py_repr(TyPArena *a, tyP_str s) {
    char q = '\'';
    if (s.len && memchr(s.ptr, '\'', s.len) && !memchr(s.ptr, '"', s.len)) q = '"';
    TyBuf b = {a, 0, 0, 0};
    ty_buf_add(&b, &q, 1);
    for (const unsigned char *p = (const unsigned char *)s.ptr, *end = p + s.len; p < end; p++) {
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

static bool ty_is_digits(const char *s, size_t n) {
    for (size_t i = 0; i < n; i++)
        if (s[i] < '0' || s[i] > '9') return false;
    return n > 0;
}

static bool ty_int_of_string(TyCtx *cx, tyP_str s, TyPLoc loc, int64_t *out) {
    size_t neg = s.len && s.ptr[0] == '-';
    if (!ty_is_digits(s.ptr + neg, s.len - neg)) {
        return ty_fail(cx, ty_msg(cx->arena, "parse_int: invalid integer {0}", TY_ARGS(ty_py_repr(cx->arena, s))), loc);
    }
    uint64_t v = 0;
    uint64_t lim = neg ? (uint64_t)INT64_MAX + 1 : (uint64_t)INT64_MAX;
    for (size_t i = neg; i < s.len; i++) {
        unsigned dig = (unsigned)(s.ptr[i] - '0');
        if (v > (lim - dig) / 10) {
            return ty_fail(cx, ty_msg(cx->arena, "parse_int: integer out of range {0}", TY_ARGS(ty_py_repr(cx->arena, s))), loc);
        }
        v = v * 10 + dig;
    }
    *out = neg ? (int64_t)(0 - v) : (int64_t)v;
    return true;
}

/* [0-9]+(\.[0-9]*)? | \.[0-9]+, then an optional exponent; s[n] is 0 */
static bool ty_is_float_syntax(const char *s, size_t n) {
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
    return i == n;
}

static bool ty_float_of_string(TyCtx *cx, tyP_str s, TyPLoc loc, double *out) {
    /* A string from an extern may have no NUL after it, and strtod wants one */
    char tmp[64];
    const char *p = s.len < sizeof tmp ? tmp : ty_strndup(cx->arena, s.ptr, s.len).ptr;
    if (p == tmp) {
        if (s.len) memcpy(tmp, s.ptr, s.len);
        tmp[s.len] = 0;
    }
    size_t sign = p[0] == '+' || p[0] == '-';
    if (!ty_is_float_syntax(p + sign, s.len - sign)) {
        return ty_fail(cx, ty_msg(cx->arena, "parse_float: invalid float {0}", TY_ARGS(ty_py_repr(cx->arena, s))), loc);
    }
    *out = strtod(p, NULL);
    return true;
}

static tyP_str ty_string_of_int(TyPArena *a, int64_t n) {
    char tmp[32];
    snprintf(tmp, sizeof tmp, "%" PRId64, n);
    return tyP_arena_strdup(a, tmp);
}

static tyP_str ty_concat(TyPArena *a, TyPList_str l) {
    size_t n = 0;
    for (size_t i = 0; i < l.len; i++) n = ty_sum(n, l.items[i].len);
    char *r = ty_alloc_str(a, ty_sum(n, 1)), *p = r;
    for (size_t i = 0; i < l.len; i++) {
        size_t k = l.items[i].len;
        if (k) memcpy(p, l.items[i].ptr, k);
        p += k;
    }
    *p = 0;
    return (tyP_str){r, n};
}

/* The integer operators that can fail (DESIGN §3.5): `/` truncates toward zero, `%` has the sign of
   a, `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count
   outside 0..63 are errors. The result goes to *out. */
static bool ty_int_op(TyCtx *cx, char op, int64_t a, int64_t b, TyPLoc loc, int64_t *out) {
    if (op == '/' || op == '%') {
        if (b == 0) return ty_fail(cx, ty_name(cx->arena, "division by zero"), loc);
        if (b == -1) {
            if (op == '/' && a == INT64_MIN) return ty_fail(cx, ty_name(cx->arena, "integer overflow in division"), loc);
            *out = op == '/' ? (int64_t)(0 - (uint64_t)a) : 0;
            return true;
        }
        *out = op == '/' ? a / b : a % b;
        return true;
    }
    if (b < 0 || b > 63) return ty_fail(cx, ty_msg(cx->arena, "shift count out of range: {0}", TY_ARGS(ty_string_of_int(cx->arena, b))), loc);
    /* `>>` of a negative number is arithmetic on every compiler polypact supports */
    *out = op == '<' ? (int64_t)((uint64_t)a << b) : a >> b;
    return true;
}

/* The next code point of UTF-8 text at *s, before end (U+FFFD for an invalid byte, which it skips) */
static int32_t ty_utf8_next(const unsigned char **s, const unsigned char *end) {
    const unsigned char *p = *s;
    int32_t c = p[0];
    int n = c < 0x80 ? 0 : (c & 0xE0) == 0xC0 ? 1 : (c & 0xF0) == 0xE0 ? 2 : (c & 0xF8) == 0xF0 ? 3 : -1;
    if (n < 0) {
        *s = p + 1;
        return 0xFFFD;
    }
    int32_t v = n == 0 ? c : n == 1 ? (c & 0x1F) : n == 2 ? (c & 0x0F) : (c & 0x07);
    for (int i = 1; i <= n; i++) {
        if (p + i >= end || (p[i] & 0xC0) != 0x80) {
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

/* The strings of one ASCII character */
#define TY_CH4(c) {c}, {c + 1}, {c + 2}, {c + 3}
#define TY_CH16(c) TY_CH4(c), TY_CH4(c + 4), TY_CH4(c + 8), TY_CH4(c + 12)
static const char ty_ascii[128][2] = {TY_CH16(0),  TY_CH16(16), TY_CH16(32), TY_CH16(48),
                                      TY_CH16(64), TY_CH16(80), TY_CH16(96), TY_CH16(112)};

static tyP_str ty_char_of(TyPArena *a, int64_t n) {
    uint32_t c = (n < 0 || n > 0x10FFFF || (n >= 0xD800 && n <= 0xDFFF)) ? 0xFFFD : (uint32_t)n;
    if (c < 0x80) return (tyP_str){ty_ascii[c], 1};
    size_t w = c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
    char *out = ty_alloc_str(a, w + 1);
    if (c < 0x800) {
        out[0] = (char)(0xC0 | (c >> 6));
        out[1] = (char)(0x80 | (c & 0x3F));
    } else if (c < 0x10000) {
        out[0] = (char)(0xE0 | (c >> 12));
        out[1] = (char)(0x80 | ((c >> 6) & 0x3F));
        out[2] = (char)(0x80 | (c & 0x3F));
    } else {
        out[0] = (char)(0xF0 | (c >> 18));
        out[1] = (char)(0x80 | ((c >> 12) & 0x3F));
        out[2] = (char)(0x80 | ((c >> 6) & 0x3F));
        out[3] = (char)(0x80 | (c & 0x3F));
    }
    out[w] = 0;
    return (tyP_str){out, w};
}

static TyPList_str ty_chars(TyPArena *a, tyP_str s) {
    const unsigned char *start = (const unsigned char *)s.ptr, *end = start + s.len;
    size_t n = 0;
    for (const unsigned char *p = start; p < end; n++) ty_utf8_next(&p, end);
    tyP_str *items = ty_alloc_n(a, n ? n : 1, sizeof *items);
    size_t i = 0;
    for (const unsigned char *p = start; p < end;) items[i++] = ty_char_of(a, ty_utf8_next(&p, end));
    return (TyPList_str){n, items};
}

static int64_t ty_char_code(tyP_str s) {
    if (!s.len) return -1;
    const unsigned char *p = (const unsigned char *)s.ptr;
    return ty_utf8_next(&p, p + s.len);
}

static bool ty_same_start(TyPLoc a, TyPLoc b) {
    return a.start.offset == b.start.offset && a.start.line == b.start.line && a.start.col == b.start.col;
}

/* Whether a location is empty. (Tokens from outside may have only lines and columns, or only offsets.) */
static inline bool ty_is_empty(TyPLoc l) {
    return l.start.offset == l.end.offset && l.start.line == l.end.line && l.start.col == l.end.col;
}

/* The location of the n > 0 symbols of a right-hand side: from the first that is not empty to the last. */
static inline TyPLoc ty_covered(const TyPLoc *l, int n) {
    TyPLoc loc = {l[n - 1].end, l[n - 1].end};
    for (int i = 0; i < n; i++)
        if (!ty_is_empty(l[i])) {
            loc.start = l[i].start;
            break;
        }
    return loc;
}

/* Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol. */
static inline TyPLoc ty_range_loc(const TyPLoc *locs, int lo, int hi, TyPLoc loc) {
    if (lo < hi) return ty_covered(locs + lo, hi - lo);
    TyPPos p = lo > 0 ? locs[lo - 1].end : loc.start;
    return (TyPLoc){p, p};
}

/* ---------------- Lexing ---------------- */

/* Returns false with cx->err_msg set on failure */
typedef bool (*TyConvertFn)(TyCtx *cx, int kind, tyP_str s, TyPLoc loc, void **out);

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
    /* whether each terminal has a value, which convert computes from its text */
    const bool *has_value;
    TyConvertFn convert;
    //@if kept
    int kinds; /* the first kind of a kept skip */
    //@end
    //@if contexts
    /* Of the codes in accept from special_from on: the kind, the code for convert, and what happens to
     * the lexical context (0: nothing, 1: leave it, 2 + c: enter context c) */
    int special_from;
    const int (*special)[3];
    /* By context: where its tokens start, and what messages call it ("" for main) */
    const size_t *starts;
    const char *const *contexts;
    //@end
} TyLexTables;
//@if contexts

/* Lexical contexts nested deeper than this are an error */
#define TY_MAX_CONTEXTS 10000

/* A context that was entered, where, and how many there are with it */
typedef struct TyContext {
    size_t context;
    TyPPos pos;
    size_t depth;
    struct TyContext *below;
} TyContext;
//@end

/* Matching the longest token may look far ahead for nothing: a comment that is never closed is known to
 * be none only at the end of the input. So that the next one does not do the same again, what such a scan
 * came through (every TY_FAR bytes, a position and state after which no token ended) is remembered, and
 * a scan that comes there stops. So lexing is linear (Reps, "Maximal-munch tokenization in linear time"). */
#define TY_FAR 32

typedef struct TyFar {
    size_t state;
    struct TyFar *next;
} TyFar;

typedef struct {
    const TyLexTables *t;
    TyPArena *a;
    const char *data;
    size_t n;
    const TyPExterns *x;
    TyPPos pos;
    TyFar **far; /* what is remembered at each multiple of TY_FAR (NULL: nothing yet) */
    size_t far_end; /* and up to where */
    size_t plain_end; /* where ty_lex_next has to look whether something is remembered, or the end of data */
    //@if kept
    TyPSkippedList *skipped; /* or NULL */
    //@end
    //@if contexts
    size_t start; /* the start state of the innermost context */
    TyContext *stack, *unused; /* the contexts that were entered, and entries to use again */
    //@end
    //@if pieces
    /* Of the kept skip that is being read: its kind (0: none), where it starts, and how many contexts are
     * around it */
    int piece;
    TyPPos piece_start;
    size_t piece_depth;
    //@end
} TyLexer;

//@if kept
static TyLexer ty_lexer_new(const TyLexTables *t, TyPArena *a, const char *data, size_t n, const TyPExterns *x, TyPSkippedList *skipped) {
    TyLexer lx = {0};
    lx.skipped = skipped;
    if (skipped) memset(skipped, 0, sizeof *skipped);
    //@else
//@- static TyLexer ty_lexer_new(const TyLexTables *t, TyPArena *a, const char *data, size_t n, const TyPExterns *x) {
    //@if contexts
    //@- TyLexer lx = {0};
    //@end
    //@end
    //@if modes
    lx.t = t;
    lx.a = a;
    lx.data = data;
    lx.n = lx.plain_end = n;
    lx.x = x;
    lx.pos = (TyPPos){0, 1, 1};
    //@if contexts
    lx.start = t->start;
    //@end
    return lx;
    //@else
    //@- return (TyLexer){t, a, data, n, x, {0, 1, 1}, NULL, 0, n};
    //@end
}
//@if kept

static void ty_skipped_add(TyLexer *lx, int kind, TyPLoc loc) {
    TyPSkippedList *s = lx->skipped;
    if (!s) return;
    if (s->len == s->ty_cap) {
        size_t cap = s->ty_cap ? ty_size(s->ty_cap, 2) : 8;
        TyPSkippedText *items = ty_alloc_n(lx->a, cap, sizeof *items);
        if (s->len) memcpy(items, s->items, s->len * sizeof *items);
        s->items = items;
        s->ty_cap = cap;
    }
    size_t at = loc.start.offset;
    s->items[s->len++] = (TyPSkippedText){kind, ty_strndup(lx->a, lx->data + at, loc.end.offset - at), loc, s->ty_end, SIZE_MAX};
}

/* For each token */
static void ty_skipped_token(TyLexer *lx, TyPLoc loc) {
    TyPSkippedList *s = lx->skipped;
    if (!s) return;
    for (; s->ty_closed < s->len; s->ty_closed++) s->items[s->ty_closed].ty_before = loc.start.offset;
    s->ty_end = loc.end.offset;
}

static TyPSkippedList ty_skipped_find(const TyPSkippedList *s, bool before, size_t offset) {
    size_t lo = 0, hi = s->len;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        if ((before ? s->items[mid].ty_before : s->items[mid].ty_after) < offset) lo = mid + 1;
        else hi = mid;
    }
    size_t end = lo;
    while (end < s->len && (before ? s->items[end].ty_before : s->items[end].ty_after) == offset) end++;
    TyPSkippedList out = {0};
    out.len = end - lo;
    out.items = out.len ? s->items + lo : NULL;
    return out;
}

TyPSkippedList tyP_skipped_before(const TyPSkippedList *list, TyPLoc loc) { return ty_skipped_find(list, true, loc.start.offset); }
TyPSkippedList tyP_skipped_after(const TyPSkippedList *list, TyPLoc loc) { return ty_skipped_find(list, false, loc.end.offset); }
//@end
//@if contexts

/* Leave the context, or enter another at a text from pos on. Returns false if there are too many. */
static bool ty_step_context(TyLexer *lx, int step, TyPPos pos) {
    if (step > 1) {
        size_t depth = lx->stack ? lx->stack->depth : 0;
        if (depth == TY_MAX_CONTEXTS) return false;
        TyContext *c = lx->unused;
        if (c) lx->unused = c->below;
        else c = ty_alloc(lx->a, sizeof *c);
        *c = (TyContext){(size_t)step - 2, pos, depth + 1, lx->stack};
        lx->stack = c;
    } else if (step == 1 && lx->stack) {
        TyContext *c = lx->stack;
        lx->stack = c->below;
        c->below = lx->unused;
        lx->unused = c;
    }
    lx->start = lx->stack ? lx->t->starts[lx->stack->context] : lx->t->start;
    return true;
}

static inline TyPPos ty_advance(const char *data, TyPPos pos, size_t end);

/* Too many contexts: the rest of the input is not read */
static void ty_too_deep(TyLexer *lx, TyPToken *out, TyPLoc loc) {
    tyP_str message = ty_msg(lx->a, "lexical contexts are nested too deeply (more than {0})", TY_ARGS(ty_string_of_int(lx->a, TY_MAX_CONTEXTS)));
    tyP_str text = ty_strndup(lx->a, lx->data + loc.start.offset, loc.end.offset - loc.start.offset);
    *out = (TyPToken){1, ty_failure(lx->a, loc, message, ty_py_repr(lx->a, text)), loc, text};
    lx->stack = NULL;
    lx->pos = ty_advance(lx->data, loc.end, lx->n);
}

/* The error at the end of the input, if it is inside a context with a name */
static bool ty_unclosed(TyLexer *lx, TyPToken *out) {
    TyContext *c = lx->stack;
    lx->stack = NULL;
    while (c && c->context == 0) c = c->below;
    if (!c) return false;
    tyP_str name = ty_name(lx->a, lx->t->contexts[c->context]);
    tyP_str message = ty_msg(lx->a, "end of input inside {0}, which begins at {1}", TY_ARGS(name, ty_pos_string(lx->a, c->pos)));
    TyPLoc loc = {lx->pos, lx->pos};
    *out = (TyPToken){1, ty_failure(lx->a, loc, message, TY_STR("end of input")), loc, TY_STR("")};
    return true;
}
//@end

static inline TyPPos ty_advance(const char *data, TyPPos pos, size_t end) {
    size_t line = pos.line, col = pos.col;
    for (size_t i = pos.offset; i < end; i++) {
        unsigned char b = (unsigned char)data[i];
        if (b == '\n') {
            line++;
            col = 1;
        } else {
            col += (b & 0xC0) != 0x80;
        }
    }
    return (TyPPos){end, line, col};
}

static inline size_t ty_lex_step(const TyLexTables *t, size_t state, char c) {
    return t->trans[state * t->num_classes + t->byte_class[(unsigned char)c]];
}

/* The longest match from start on, as in ty_lex_next, using and extending what is remembered */
static size_t ty_lex_far(TyLexer *lx, size_t start, int *acc) {
    const TyLexTables *t = lx->t;
    //@if contexts
    size_t state = lx->start, last = start, last_state = state, i = start;
    //@else
    //@- size_t state = t->start, last = start, last_state = state, i = start;
    //@end
    while (i < lx->n) {
        state = ty_lex_step(t, state, lx->data[i]);
        if (state == 0) break;
        i++;
        if (t->accept[state] != 0) {
            last = i;
            last_state = state;
            *acc = (int)t->accept[state];
        } else if (i % TY_FAR == 0 && i < lx->far_end) {
            const TyFar *f = lx->far[i / TY_FAR];
            while (f && f->state != state) f = f->next;
            if (f) break;
        }
    }
    if (i - last > 2 * TY_FAR) {
        if (!lx->far) {
            size_t size = ty_size(lx->n / TY_FAR + 1, sizeof *lx->far);
            lx->far = memset(ty_alloc(lx->a, size), 0, size);
        }
        state = last_state;
        for (size_t j = last; j + 1 < i;) {
            state = ty_lex_step(t, state, lx->data[j++]);
            if (j % TY_FAR == 0) {
                TyFar *f = ty_alloc(lx->a, sizeof *f);
                *f = (TyFar){state, lx->far[j / TY_FAR]};
                lx->far[j / TY_FAR] = f;
            }
        }
        if (lx->far_end < i) lx->far_end = i;
        lx->plain_end = 0;
    }
    return last;
}

/* The next token; at the end of the input EOF, again and again. Its text is copied into the arena if
 * the caller wants it or a value is made from it, and is "" otherwise. */
static void ty_lex_next(TyLexer *lx, TyPToken *out, bool text) {
    const TyLexTables *t = lx->t;
    TyPArena *a = lx->a;
    const char *data = lx->data;
    size_t n = lx->n;
    for (;;) {
        TyPPos pos = lx->pos;
        size_t start = pos.offset, last = start, i = start;
        if (start >= lx->plain_end) {
            if (start >= n) {
                //@if contexts
                if (lx->stack && ty_unclosed(lx, out)) return;
                //@end
                //@if kept
                ty_skipped_token(lx, (TyPLoc){pos, pos});
                //@end
                *out = (TyPToken){0, NULL, {pos, pos}, TY_STR("")};
                return;
            }
            if (start < lx->far_end) i = n + 3 * TY_FAR; /* (only ty_lex_far scans) */
            else lx->plain_end = n;
        }
        //@if contexts
        size_t state = lx->start;
        //@else
        //@- size_t state = t->start;
        //@end
        int acc = 0;
        while (i < n) {
            state = ty_lex_step(t, state, data[i]);
            if (state == 0) break;
            i++;
            int ac = (int)t->accept[state];
            if (ac != 0) {
                last = i;
                acc = ac;
            }
        }
        if (i - last > 2 * TY_FAR) last = ty_lex_far(lx, start, &acc);
        if (acc == 0) {
            /* Lexical error: skip one character and hand an error token to the parser */
            size_t w = ty_utf8_len((const unsigned char *)data + start, n - start);
            /* An invalid byte is reported as U+FFFD (as Go and Rust do) */
            tyP_str ch = w ? (tyP_str){data + start, w} : TY_STR("\xEF\xBF\xBD");
            if (!w) w = 1;
            TyPLoc loc = {pos, ty_advance(data, pos, start + w)};
            tyP_str r = ty_py_repr(a, ch);
            TyPSyntaxError *info = ty_failure(a, loc, ty_msg(a, "unexpected character {0}", TY_ARGS(r)), r);
            *out = (TyPToken){1, info, loc, ty_strndup(a, data + start, w)};
            lx->pos = loc.end;
            //@if kept
            ty_skipped_token(lx, loc);
            //@end
            return;
        }
        lx->pos = ty_advance(data, pos, last);
        if (acc == 1) continue;
        //@if modes
        int kind = acc;
        //@end
        //@if contexts
        if (acc >= t->special_from) {
            const int *special = t->special[acc - t->special_from];
            kind = special[0];
            acc = special[1];
            //@if pieces
            if (kind >= t->kinds && special[2] > 1) {
                lx->piece = kind;
                lx->piece_start = pos;
                lx->piece_depth = lx->stack ? lx->stack->depth : 0;
            }
            //@end
            if (!ty_step_context(lx, special[2], pos)) {
                TyPLoc loc = {pos, lx->pos};
                //@if kept
                ty_skipped_token(lx, loc);
                //@end
                ty_too_deep(lx, out, loc);
                return;
            }
            //@if pieces
            if (lx->piece) {
                if ((lx->stack ? lx->stack->depth : 0) == lx->piece_depth) {
                    ty_skipped_add(lx, lx->piece, (TyPLoc){lx->piece_start, lx->pos});
                    lx->piece = 0;
                }
                continue;
            }
            //@end
            if (kind == 1) continue;
        }
        //@end
        //@if kept
        if (kind >= t->kinds) {
            ty_skipped_add(lx, kind, (TyPLoc){pos, lx->pos});
            continue;
        }
        ty_skipped_token(lx, (TyPLoc){pos, lx->pos});
        //@end
        //@if modes
        out->kind = kind;
        //@else
        //@- out->kind = acc;
        //@end
        out->value = NULL;
        out->loc = (TyPLoc){pos, lx->pos};
        out->text = TY_STR("");
        if (text || t->has_value[acc]) out->text = ty_strndup(a, data + start, last - start);
        if (t->has_value[acc]) {
            TyCtx cx = TY_CTX(a, lx->x, out->loc, NULL);
            if (!t->convert(&cx, acc, out->text, out->loc, &out->value)) {
                out->kind = 1;
                out->value = ty_failure(a, cx.err_loc, cx.err_msg, ty_py_repr(a, out->text));
            }
        }
        return;
    }
}

/* The tokens up to EOF, after first if it is not NULL. The array is a chunk of its own, so growing it
 * leaves nothing behind in the arena. */
static TyPTokens ty_lex_all(TyLexer *lx, const TyPToken *first, bool text) {
    size_t cap = (lx->n - lx->pos.offset) / 8 + 16, len = 0;
    TyChunk *c = NULL;
    TyPToken *out = NULL;
    bool more = !first || first->kind != 0;
    for (;;) {
        if (len == cap || !c) {
            if (c) cap *= 2;
            c = ty_realloc(c, ty_sum(sizeof(TyChunk), ty_size(cap, sizeof *out)), 1);
            out = (TyPToken *)(void *)c->data;
            if (first && len == 0) out[len++] = *first;
            if (!more) break;
        }
        ty_lex_next(lx, &out[len], text);
        if (out[len++].kind == 0) break;
    }
    TyChunk *fit = realloc(c, sizeof(TyChunk) + len * sizeof *out);
    if (fit) c = fit;
    c->size = len * sizeof *out;
    c->next = lx->a->chunks;
    lx->a->chunks = c;
    return (TyPTokens){len, (TyPToken *)(void *)c->data};
}

//@if kept
static TyPTokens ty_lex(const TyLexTables *t, TyPArena *a, const char *data, size_t n, const TyPExterns *x, TyPSkippedList *skipped) {
    TyLexer lx = ty_lexer_new(t, a, data, n, x, skipped);
    //@else
//@- static TyPTokens ty_lex(const TyLexTables *t, TyPArena *a, const char *data, size_t n, const TyPExterns *x) {
    //@- TyLexer lx = ty_lexer_new(t, a, data, n, x);
    //@end
    return ty_lex_all(&lx, NULL, true);
}

/* What a parser reads: the tokens of an array, or those of a text, made one at a time as the parser
 * needs them (without their texts, which only the tokens of the public API have) */
typedef struct {
    bool lexing;
    TyLexer lexer;
    TyPToken cur; /* the last token made */
    TyPTokens tokens;
    size_t i; /* the next token of the array */
} TySource;

//@if kept
static TySource ty_from_text(const TyLexTables *t, TyPArena *a, const char *data, size_t n, const TyPExterns *x, TyPSkippedList *skipped) {
    //@else
//@- static TySource ty_from_text(const TyLexTables *t, TyPArena *a, const char *data, size_t n, const TyPExterns *x) {
    //@end
    TySource s;
    memset(&s, 0, sizeof s);
    s.lexing = true;
    //@if kept
    s.lexer = ty_lexer_new(t, a, data, n, x, skipped);
    //@else
    //@- s.lexer = ty_lexer_new(t, a, data, n, x);
    //@end
    return s;
}


static inline const TyPToken *ty_next(TySource *s) {
    if (s->lexing) {
        ty_lex_next(&s->lexer, &s->cur, false);
        return &s->cur;
    }
    /* (The last token repeats) */
    return &s->tokens.items[s->i < s->tokens.len ? s->i++ : s->tokens.len - 1];
}

/* Every token as an array, before any was read */
static TyPTokens ty_all_tokens(TySource *s) { return s->lexing ? ty_lex_all(&s->lexer, NULL, false) : s->tokens; }

/* Make s read an array that has the last token read, if there is one, and those after it */
static void ty_to_array(TySource *s) {
    if (!s->lexing) return;
    bool read = s->cur.loc.start.line > 0;
    s->tokens = ty_lex_all(&s->lexer, read ? &s->cur : NULL, false);
    s->lexing = false;
    s->i = read ? 1 : 0;
}

/* ---------------- Parsing (checkpoint style) ---------------- */

/* The values and locations of the right-hand side, and the location of the whole */
typedef bool (*TyActionFn)(TyCtx *cx, void **v, const TyPLoc *l, const TyPLoc *loc, void **out);

typedef struct {
    int lhs;
    int n;
    /* the symbol of the right-hand side whose value is the result (then fn is NULL), or -1 */
    int pick;
    /* For the limit of the depth of the values: 1 if the production adds a level, or 0, then how many symbols
     * follow, of whose values it is the largest depth. NULL: it is that of the symbol if there is only one, else
     * it cannot grow with the input and counts as 0 */
    const unsigned short *nesting;
    TyActionFn fn;
} TyProd;

static inline bool ty_call(const TyProd *p, TyCtx *cx, void **v, const TyPLoc *l, const TyPLoc *loc, void **out) {
    if (p->pick < 0) return p->fn(cx, v, l, loc, out);
    *out = v[p->pick];
    return true;
}

/* What a syntax error message needs to know about a state (see ty_syntax_error) */
typedef struct {
    /* where the list of the categories it expects starts in cats */
    int expects;
    /* what was just read */
    const char *ctx;
    /* +close / -close for bracket states */
    int bracket;
    /* for an opening one, the category in cats of what can come before the closing one */
    int inside;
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
    /* The states from this one on only reduce, by act_default, so the parser does it before it reads the
     * next token */
    int reducing;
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
    /* Categories: the number of the name in cat_names, the number of terminals, the terminals. A list
     * of them: its length, then where each starts in cats */
    const TyCat *cats;
    const char *const *cat_names;
    /* GLR (empty unless #[glr]): actions besides the one in the action table, as triples
     * (state, terminal, code) sorted by (state, terminal), extra_len of them; #[prefer] of each
     * production; display name of each nonterminal */
    const int32_t *extra;
    size_t extra_len;
    const bool *prefer;
    const char *const *nt_names;
    /* Repairs (repair_terms_len = 0 with #[glr]): for each terminal, -1 if a repair never inserts it, -2
     * if it has no value, -3 if it has one, which a repair with a value cannot make up, else the production
     * computing its value (#[missing]); and the nonterminals a repair may insert, as pairs (nonterminal,
     * production), repair_nts_len of them */
    const int32_t *repair_terms;
    size_t repair_terms_len;
    const int32_t *repair_nts;
    size_t repair_nts_len;
    /* #[repair]: whether to try a repair with a value */
    bool repair;
    /* Whether a rule has the error symbol */
    bool recovers;
    /* For each terminal: 1 an opening bracket, -1 a closing one, 0 none */
    const int8_t *brackets;
    //@fx
    /* How a token is read (ty_read_step): for each terminal with guarded occurrences, its column in the
     * rows, plus 1; the number of columns; for each state and column, where the step starts, or 0; and the
     * steps */
    const uint16_t *bases;
    size_t width;
    const TyReadRow *reads;
    const TyReadStep *steps;
    /* Each hidden terminal, which stands for a guarded occurrence, and the terminal of its token, as pairs */
    const int32_t *hidden;
    size_t hidden_len;
    /* Whether the guard of a hidden terminal holds for a token with the value *v; false if it raised an error */
    bool (*guard)(TyCtx *cx, int kind, void **v, const TyPLoc *loc, bool *out);
    //@end
} TyParseTables;

static bool ty_known(const TyParseTables *t, int kind) { return kind >= 0 && kind < t->num_terms; }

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

//@fx
/* What comes first when a token of terminal kind is the lookahead in this state. 0: it is plain. Else a
 * place in steps: a 0 and the production of a reduction, or the number of guards to try and for each twice
 * its hidden terminal, plus 1 if it must be shown first that the stack can take it */
static inline size_t ty_read_step(const TyParseTables *t, int state, int kind) {
    if (!t->width || !t->bases[kind]) return 0;
    return t->reads[(size_t)state * t->width + t->bases[kind] - 1];
}

/* The terminal of the token that kind stands for */
static int ty_base(const TyParseTables *t, int kind) {
    for (size_t i = 0; i < t->hidden_len; i++)
        if (t->hidden[2 * i] == kind) return t->hidden[2 * i + 1];
    return kind;
}

/* The terminals that a token may be read as: reading 0 is its own, then come the hidden ones; -1 after them.
 * *i is the place to go on from, 0 at first */
static int ty_reading(const TyParseTables *t, int kind, size_t *i) {
    if (*i == 0) {
        *i = 1;
        return kind;
    }
    while (*i <= t->hidden_len) {
        size_t j = (*i)++ - 1;
        if (t->hidden[2 * j + 1] == kind) return t->hidden[2 * j];
    }
    return -1;
}

//@end
typedef struct TyFrame {
    int state;
    uint32_t depth; /* how deep the value is nested, if that is known to matter */
    void *value; /* TY_VOID if there is none */
    TyPLoc loc;
    const struct TyFrame *below;
    //@fx
    /* the states of the handlers after the step that made the frame */
    TyStates states;
    //@end
} TyFrame;

/* The value of a phrase that has a token made up to find more errors, or whose action failed. No action
 * sees it: that of a phrase with such a part does not run. (NULL is the value of a token without one.) */
static char ty_void;
#define TY_VOID ((void *)&ty_void)

/* Number of tokens that must be shifted after an error before a new error is reported (as in yacc). */
#define TY_ERR_SHIFTS 3

/* How many errors a parse finds before it stops, unless the caller says so. */
#define TY_MAX_ERRORS 100

/* How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each
 * level, and stacks are small in some threads. */
#define TY_MAX_DEPTH 1000

/* The limit as the parsers compare it, which leaves room for one level more. 0: the default */
static uint32_t ty_max_depth(size_t max) { return max == 0 ? TY_MAX_DEPTH : max < UINT32_MAX ? (uint32_t)max : UINT32_MAX - 1; }

static bool ty_nested_too_deep(TyCtx *cx, uint32_t max, TyPLoc loc) {
    return ty_fail(cx, ty_msg(cx->arena, "nested too deeply: more than {0} levels", TY_ARGS(ty_fmt_size(cx->arena, max))), loc);
}

typedef struct TyErrList {
    TyPSyntaxError *info;
    size_t count; /* how many there are, with this one */
    const struct TyErrList *rest;
} TyErrList;

struct TyPEnv {
    const TyParseTables *tables;
    TyPArena *arena;
    const TyPExterns *x;
    const TyFrame *top;
    const TyPToken *lookahead;
    uint32_t max_depth;
    int err_shifts;
    /* The brackets opened in the tokens that recovery dropped since the error symbol was shifted */
    size_t nest;
    const TyErrList *errors;
    //@fx
    TyStates states;
    /* The terminal as which the lookahead is read, plus 1 (0: that is not decided yet) */
    int read;
    /* The parser before the first reduction that it made only because guarded readings of the lookahead make
     * it: if the token turns out to be plain, the error is about this state */
    const TyPEnv *before;
    //@end
};

static TyPEnv *ty_env_copy(const TyPEnv *e) {
    TyPEnv *c = ty_alloc(e->arena, sizeof *c);
    *c = *e;
    return c;
}

/* Put a frame on below, a part of the stack of e. depth: of the value */
static void ty_push_deep(TyPEnv *e, int state, uint32_t depth, void *value, TyPLoc loc, const TyFrame *below) {
    TyFrame *f = ty_alloc(e->arena, sizeof *f);
    f->state = state;
    f->depth = depth;
    f->value = value;
    f->loc = loc;
    f->below = below;
    //@fx
    f->states = e->states;
    //@end
    e->top = f;
}

static void ty_push(TyPEnv *e, int state, void *value, TyPLoc loc, const TyFrame *below) { ty_push_deep(e, state, 0, value, loc, below); }

/* Make top the stack. (What has been dropped from it has no effects, and nothing is decided about the
 * lookahead) */
static void ty_cut(TyPEnv *e, const TyFrame *top) {
    e->top = top;
    //@fx
    e->states = top->states;
    e->read = 0;
    e->before = NULL;
    //@end
}

static size_t ty_errs_count(const TyErrList *e) { return e ? e->count : 0; }

static const TyErrList *ty_errs_push(TyPArena *a, TyPSyntaxError *info, const TyErrList *rest) {
    TyErrList *l = ty_alloc(a, sizeof *l);
    l->info = info;
    l->count = ty_errs_count(rest) + 1;
    l->rest = rest;
    return l;
}

static TyPErrors ty_errs_list(TyPArena *a, const TyErrList *e) {
    size_t n = ty_errs_count(e);
    TyPSyntaxError **items = ty_alloc_n(a, n ? n : 1, sizeof *items);
    size_t i = n;
    for (const TyErrList *p = e; p; p = p->rest) items[--i] = p->info;
    return (TyPErrors){n, items};
}

int tyP_env_state(const TyPEnv *env) { return env->top->state; }

const TyPToken *tyP_env_lookahead(const TyPEnv *env) { return env->lookahead; }

TyPErrors tyP_env_errors(const TyPEnv *env) { return ty_errs_list(env->arena, env->errors); }

/* The states a TyTrial holds without an allocation (a test makes it 1, to reach the allocations) */
#ifndef TY_TRIAL_BUF
#define TY_TRIAL_BUF 32
#endif

/* A stack to try terminals on, without values: the first ones of base, then the states of st. It uses no
 * memory of the arena, which would keep it: an error may be found at any token. */
typedef struct {
    const TyFrame *base;
    int *st; /* buf, or from malloc */
    size_t n, cap;
    int buf[TY_TRIAL_BUF];
} TyTrial;

static void ty_trial_init(TyTrial *s, const TyFrame *base) {
    s->base = base;
    s->st = s->buf;
    s->n = 0;
    s->cap = sizeof s->buf / sizeof *s->buf;
}

static void ty_trial_free(TyTrial *s) {
    if (s->st != s->buf) free(s->st);
}

static int ty_rtop(const TyTrial *s) { return s->n ? s->st[s->n - 1] : s->base->state; }

static void ty_trial_push(TyTrial *s, int state) {
    if (s->n == s->cap) {
        int *st = ty_realloc(s->st == s->buf ? NULL : s->st, 2 * s->cap, sizeof *st);
        if (s->st == s->buf) memcpy(st, s->buf, sizeof s->buf);
        s->st = st;
        s->cap *= 2;
    }
    s->st[s->n++] = state;
}

static void ty_trial_pop(TyTrial *s, size_t n) {
    for (; n && s->n; n--) s->n--;
    for (; n; n--) s->base = s->base->below;
}

/* The reductions one terminal may cause when it is only tried. With more, it counts as taken: an error
 * must not cost a walk down a stack as deep as the input is long for each terminal. */
#define TY_TRIAL_STEPS 1000

/* Run the reductions terminal kind causes, at most TY_TRIAL_STEPS unless any is true, and shift it. False if
 * kind is an error there. */
static bool ty_trial_feed(const TyParseTables *t, TyTrial *s, int kind, bool any) {
    for (int steps = 0;; steps += !any) {
        int32_t code;
        if (!ty_action(t, ty_rtop(s), kind, &code)) return false;
        if (code == -1) return true;
        if (code >= 0) {
            ty_trial_push(s, code);
            return true;
        }
        if (steps == TY_TRIAL_STEPS) return true;
        const TyProd *p = &t->prods[-code - 2];
        ty_trial_pop(s, (size_t)p->n);
        ty_trial_push(s, ty_goto(t, ty_rtop(s), p->lhs));
    }
}

/* Whether the stack top takes terminal kind, and then terminal then (unless it is negative) */
static bool ty_acceptable(const TyParseTables *t, const TyFrame *top, int kind, int then) {
    TyTrial s;
    ty_trial_init(&s, top);
    bool ok = ty_trial_feed(t, &s, kind, false) && (then < 0 || ty_trial_feed(t, &s, then, false));
    ty_trial_free(&s);
    return ok;
}

//@fx
/* (Guards are not evaluated) */
bool tyP_env_acceptable(const TyPEnv *env, int kind) {
    if (!ty_known(env->tables, kind)) return false;
    size_t i = 0;
    for (int k; (k = ty_reading(env->tables, kind, &i)) >= 0;)
        if (ty_acceptable(env->tables, env->top, k, -1)) return true;
    return false;
}
//@plain
//- bool tyP_env_acceptable(const TyPEnv *env, int kind) {
//-     return ty_known(env->tables, kind) && ty_acceptable(env->tables, env->top, kind, -1);
//- }
//@end

/* The terminals of the state's row that the parser would take with this stack, but for error, as flags
 * (to be freed): a lookahead of a reduction may be an error after it, since a state serves several
 * contexts. */
static bool *ty_expected(const TyPEnv *env) {
    const TyParseTables *t = env->tables;
    bool *kinds = ty_realloc(NULL, (size_t)t->num_terms, sizeof *kinds);
    for (int k = 0; k < t->num_terms; k++) kinds[k] = k != 1 && ty_acceptable(t, env->top, k, -1);
    return kinds;
}

//@fx
/* The terminals of kinds that a message or a list of expected tokens names, as flags (to be freed): a hidden
 * one adds nothing where its token is expected too, and several may have the same name */
static bool *ty_named(const TyParseTables *t, const bool *kinds) {
    bool *named = ty_realloc(NULL, (size_t)t->num_terms, sizeof *named);
    for (int k = 0; k < t->num_terms; k++) {
        int base = ty_base(t, k);
        named[k] = kinds[k] && (base == k || !kinds[base]);
        for (int j = 0; j < k && named[k]; j++)
            if (named[j] && !strcmp(t->term_names[j], t->term_names[k])) named[k] = false;
    }
    return named;
}

//@end
static TyPList_str ty_names_of(const TyParseTables *t, TyPArena *a, const bool *kinds) {
    size_t n = 0;
    for (int k = 0; k < t->num_terms; k++) n += kinds[k];
    tyP_str *items = ty_alloc_n(a, n ? n : 1, sizeof *items);
    size_t i = 0;
    for (int k = 0; k < t->num_terms; k++)
        if (kinds[k]) items[i++] = tyP_str_of(t->term_names[k]);
    return (TyPList_str){n, items};
}

TyPList_str tyP_env_expected_tokens(const TyPEnv *env) {
    bool *kinds = ty_expected(env);
    //@fx
    bool *named = ty_named(env->tables, kinds);
    TyPList_str names = ty_names_of(env->tables, env->arena, named);
    free(named);
    //@plain
    //- TyPList_str names = ty_names_of(env->tables, env->arena, kinds);
    //@end
    free(kinds);
    return names;
}

bool tyP_env_top(const TyPEnv *env, TyPStackElement *out) {
    const TyFrame *f = env->top;
    if (!f->below) return false;
    *out = (TyPStackElement){f->state, ty_state_symbol(env->tables, f->state), f->value, f->loc};
    return true;
}

const TyPEnv *tyP_env_pop(const TyPEnv *env) {
    if (!env->top->below) return NULL;
    TyPEnv *c = ty_env_copy(env);
    ty_cut(c, env->top->below);
    return c;
}

TyPStackElements tyP_env_stack(const TyPEnv *env) {
    size_t n = 0;
    for (const TyFrame *f = env->top; f->below; f = f->below) n++;
    TyPStackElement *items = ty_alloc_n(env->arena, n ? n : 1, sizeof *items);
    size_t i = n;
    for (const TyFrame *f = env->top; f->below; f = f->below)
        items[--i] = (TyPStackElement){f->state, ty_state_symbol(env->tables, f->state), f->value, f->loc};
    return (TyPStackElements){n, items};
}

TyPLrItems tyP_env_items(const TyPEnv *env, int state) {
    const TyParseTables *t = env->tables;
    if (state < 0) state = env->top->state;
    size_t first = t->kernel_off[t->state_kernel[state]], n = t->kernel_off[t->state_kernel[state] + 1] - first;
    TyPLrItem *items = ty_alloc_n(env->arena, n ? n : 1, sizeof *items);
    for (size_t k = 0; k < n; k++) {
        int p = (int)t->kernel_items[2 * (first + k)];
        int dot = (int)t->kernel_items[2 * (first + k) + 1];
        size_t rl = 0;
        while (t->prod_rhs[p][rl]) rl++;
        items[k] = (TyPLrItem){p, dot, t->prod_lhs[p], rl, t->prod_rhs[p]};
    }
    return (TyPLrItems){n, items};
}

TyPLrItem tyP_env_production(const TyPEnv *env, int production) {
    const TyParseTables *t = env->tables;
    size_t rl = 0;
    while (t->prod_rhs[production][rl]) rl++;
    return (TyPLrItem){production, (int)rl, t->prod_lhs[production], rl, t->prod_rhs[production]};
}

const char *tyP_item_string(TyPArena *a, TyPLrItem it) {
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
    return ty_buf_done(&b).ptr;
}

static TyPCheckpoint ty_cp(TyPCheckpointKind kind, const TyPEnv *env) {
    TyPCheckpoint c;
    memset(&c, 0, sizeof c);
    c.kind = kind;
    c.env = env;
    return c;
}

//@fx
static TyPCheckpoint ty_start(const TyParseTables *t, int state, TyPArena *a, const TyPExterns *x, TyStates states) {
//@plain
//- static TyPCheckpoint ty_start(const TyParseTables *t, int state, TyPArena *a, const TyPExterns *x) {
//@end
    TyPEnv *e = ty_alloc(a, sizeof *e);
    memset(e, 0, sizeof *e);
    e->tables = t;
    e->arena = a;
    e->x = x;
    e->max_depth = TY_MAX_DEPTH;
    //@fx
    e->states = states;
    //@end
    ty_push(e, state, NULL, (TyPLoc){{0, 1, 1}, {0, 1, 1}}, NULL);
    return ty_cp(TYP_INPUT_NEEDED, e);
}

static TyPSyntaxError *ty_token_error(TyPArena *a, const TyPToken *tok) {
    if (tok->value) return tok->value;
    return ty_failure(a, tok->loc, ty_name(a, "invalid token"), ty_py_repr(a, tok->text));
}

/* The tables have no rows for a kind that is none of the grammar's, which a lexer of the user's own can make:
 * such a token becomes an error token where it enters */
static void ty_check_token(const TyParseTables *t, TyPArena *a, TyPToken *tok) {
    if (ty_known(t, tok->kind)) return;
    tyP_str message = ty_msg(a, "unknown token kind {0}", TY_ARGS(ty_string_of_int(a, tok->kind)));
    tok->kind = 1;
    tok->value = ty_failure(a, tok->loc, message, ty_py_repr(a, tok->text));
}

static TySource ty_from_tokens(const TyParseTables *t, TyPArena *a, TyPTokens tokens) {
    TySource s;
    memset(&s, 0, sizeof s);
    s.tokens = tokens;
    size_t n = tokens.len, i = 0;
    bool ends = n && tokens.items[n - 1].kind == 0;
    while (i < n && ty_known(t, tokens.items[i].kind)) i++;
    if (ends && i == n) return s;
    /* A copy, with known kinds and EOF at the end */
    TyPToken *all = ty_alloc(a, ty_size(ty_sum(n, 1), sizeof *all));
    if (n) memcpy(all, tokens.items, n * sizeof *all);
    for (; i < n; i++) ty_check_token(t, a, &all[i]);
    if (!ends) {
        TyPPos end = {0, 1, 1};
        if (n) end = all[n - 1].loc.end;
        all[n++] = (TyPToken){0, NULL, {end, end}, TY_STR("")};
    }
    s.tokens = (TyPTokens){n, all};
    return s;
}

/* With more alternatives than this, a message does not name what is expected */
#define TY_MAX_ALTERNATIVES 8

/* What a message says that a state expects */
typedef struct {
    const char *names[TY_MAX_ALTERNATIVES];
    int n; /* 0: nothing to say */
    bool single; /* a single category */
} TyExpects;

static void ty_expects_add(TyExpects *e, const char *name) {
    if (e->n < TY_MAX_ALTERNATIVES) e->names[e->n] = name;
    e->n++;
}

/* What the nat states at expect, whose terminals are kinds. A category stands for its terminals
 * only if all of them are in kinds; the others are named if they are in named. */
static TyExpects ty_describe(const TyParseTables *t, const int *at, size_t nat, const bool *kinds, const bool *named) {
    TyExpects e = {{NULL}, 0, false};
    /* (Categories may have terminals in common) */
    bool *covered = ty_realloc(NULL, (size_t)t->num_terms, sizeof *covered);
    memset(covered, 0, (size_t)t->num_terms * sizeof *covered);
    for (size_t s = 0; s < nat; s++) {
        const TyCat *list = t->cats + t->errors[t->state_error[at[s]]].expects;
        for (size_t i = 1; i <= list[0]; i++) {
            const TyCat *c = t->cats + list[i];
            bool all = true, more = false, known = false;
            for (size_t j = 0; j < c[1]; j++) {
                all = all && kinds[c[2 + j]];
                more = more || !covered[c[2 + j]];
            }
            if (!all || !more) continue;
            for (size_t j = 0; j < c[1]; j++) covered[c[2 + j]] = true;
            for (int j = 0; j < e.n && j < TY_MAX_ALTERNATIVES; j++) known = known || !strcmp(e.names[j], t->cat_names[c[0]]);
            if (!known) ty_expects_add(&e, t->cat_names[c[0]]);
        }
    }
    e.single = e.n == 1;
    for (int k = 0; k < t->num_terms; k++)
        if (named[k] && !covered[k]) {
            ty_expects_add(&e, t->term_names[k]);
            e.single = false;
        }
    free(covered);
    if (e.n > TY_MAX_ALTERNATIVES) e.n = 0;
    return e;
}

/* The message about a token found where e is expected after ctx ("": nothing to name) */
static tyP_str ty_unexpected(TyPArena *a, const TyExpects *e, const char *ctx, const char *found) {
    tyP_str f = ty_name(a, found), c = ty_quote(a, tyP_str_of(ctx));
    if (!e->n) return c.len ? ty_msg(a, "unexpected {0} after {1}", TY_ARGS(f, c)) : ty_msg(a, "unexpected {0}", TY_ARGS(f));
    tyP_str desc = ty_name(a, e->names[0]);
    for (int i = 1; i < e->n; i++) desc = ty_msg(a, i + 1 == e->n ? "{0} or {1}" : "{0}, {1}", TY_ARGS(desc, ty_name(a, e->names[i])));
    return c.len ? ty_msg(a, "expected {0} after {1}, found {2}", TY_ARGS(desc, c, f)) : ty_msg(a, "expected {0}, found {1}", TY_ARGS(desc, f));
}

static TyPSyntaxError *ty_syntax_error(const TyPEnv *env) {
    //@fx
    if (env->before) env = env->before;
    //@end
    const TyPToken *la = env->lookahead;
    const TyParseTables *t = env->tables;
    int s = env->top->state;
    const char *found = la->kind == 0 ? "end of input" : t->term_names[la->kind];
    bool *kinds = ty_expected(env);
    //@fx
    bool *named = ty_named(t, kinds);
    //@plain
    //- const bool *named = kinds;
    //@end
    TyPList_str expected = ty_names_of(t, env->arena, named);
    TyExpects expects = ty_describe(t, &s, 1, kinds, named);
    //@fx
    free(named);
    //@end
    const TyErrInfo *info = &t->errors[t->state_error[s]];
    /* Tokens whose insertion would let the parser take the lookahead */
    size_t nfits = 0;
    int first_fit = -1;
    for (int k = 2; k < t->num_terms; k++)
        if (kinds[k] && ty_acceptable(t, env->top, k, la->kind) && nfits++ == 0) first_fit = k;
    free(kinds);
    TyPArena *a = env->arena;
    tyP_str msg;
    if (expects.single || nfits != 1) msg = ty_unexpected(a, &expects, info->ctx, found);
    else if (la->kind == 0) msg = ty_msg(a, "expected {0} at end of input", TY_ARGS(ty_name(a, t->term_names[first_fit])));
    else msg = ty_msg(a, "expected {0} before {1}", TY_ARGS(ty_name(a, t->term_names[first_fit]), ty_name(a, found)));
    /* The innermost unclosed bracket, if inserting its closing bracket would fix the error */
    TyTrial pending;
    ty_trial_init(&pending, NULL);
    for (const TyFrame *fr = env->top; fr->below; fr = fr->below) {
        int br = t->errors[t->state_error[fr->state]].bracket;
        if (br < 0) {
            ty_trial_push(&pending, -br);
        } else if (br > 0) {
            if (pending.n > 0) {
                if (pending.st[--pending.n] != br) break;
                continue;
            }
            if (ty_acceptable(t, env->top, br, la->kind)) {
                tyP_str open = ty_name(a, ty_state_symbol(t, fr->state)), close = ty_name(a, t->term_names[br]);
                msg = ty_msg(a, "{0}; {1} at {2} has no matching {3}", TY_ARGS(msg, open, ty_pos_string(a, fr->loc.start), close));
            }
            break;
        }
    }
    ty_trial_free(&pending);
    return ty_error(a, la->loc, msg, expected, tyP_str_of(found));
}

/* reduce: the production whose action failed, or -1 */
static TyPCheckpoint ty_handling(const TyPEnv *env, TyPSyntaxError *error, TyPSyntaxError *info, int reduce, bool consume) {
    TyPCheckpoint c = ty_cp(TYP_HANDLING_ERROR, env);
    c.error = error;
    c.ty_info = info;
    c.ty_reduce = reduce;
    c.ty_consume = consume;
    return c;
}

//@fx
/* Decide how to read the lookahead of *env: by the first guard that is true, or plainly. *kind is then the
 * terminal, and *env the parser after that. False, with *out, if something else comes first: a reduction, which
 * the token causes whichever way it is read, or the error of a guard */
static bool ty_read(const TyPEnv **env, int *kind, TyPCheckpoint *out) {
    const TyPEnv *e = *env;
    const TyParseTables *t = e->tables;
    const TyPToken *la = e->lookahead;
    *kind = e->read - 1;
    if (e->read) return true;
    *kind = la->kind;
    size_t at = ty_read_step(t, e->top->state, la->kind);
    TyPEnv *c = ty_env_copy(e);
    if (at) {
        size_t n = t->steps[at];
        if (n == 0) {
            int32_t code;
            if (!e->before && !ty_action(t, e->top->state, la->kind, &code)) c->before = e;
            *out = ty_cp(TYP_ABOUT_TO_REDUCE, c);
            out->production = (int)t->steps[at + 1];
            return false;
        }
        TyCtx cx = TY_CTX(e->arena, e->x, la->loc, NULL);
        cx.s = e->states;
        for (size_t i = 1; i <= n; i++) {
            int k = (int)(t->steps[at + i] / 2);
            if (t->steps[at + i] % 2) {
                TyTrial s;
                ty_trial_init(&s, e->top);
                bool fits = ty_trial_feed(t, &s, k, true);
                ty_trial_free(&s);
                if (!fits) continue;
            }
            void *v = la->value;
            bool holds = false;
            if (!t->guard(&cx, k, &v, &la->loc, &holds)) {
                TyPSyntaxError *err = ty_failure(e->arena, cx.err_loc, cx.err_msg, TY_STR(""));
                *out = ty_handling(e, err, err, -1, false);
                return false;
            }
            if (holds) {
                *kind = k;
                break;
            }
        }
        c->states = cx.s;
    }
    c->read = *kind + 1;
    *env = c;
    return true;
}

//@end
static TyPCheckpoint ty_decide(const TyPEnv *env) {
    const TyPToken *la = env->lookahead;
    const TyParseTables *t = env->tables;
    /* Right after a recovery the token is read first: if the action fails, that token is discarded, so
     * recovery comes to an end */
    if (env->top->state >= t->reducing && (la || env->err_shifts < TY_ERR_SHIFTS)) {
        TyPCheckpoint c = ty_cp(TYP_ABOUT_TO_REDUCE, env);
        c.production = (int)t->act_default[env->top->state];
        return c;
    }
    if (!la) return ty_cp(TYP_INPUT_NEEDED, env);
    //@fx
    int kind;
    TyPCheckpoint first;
    if (!ty_read(&env, &kind, &first)) return first;
    //@plain
    //- const int kind = la->kind;
    //@end
    int32_t code;
    if (!ty_action(t, env->top->state, kind, &code)) {
        if (la->kind == 1) return ty_handling(env, NULL, ty_token_error(env->arena, la), -1, true);
        TyPSyntaxError *info = ty_syntax_error(env);
        if (env->err_shifts == 0) return ty_handling(env, info, info, -1, false);
        /* Suppressed: the error symbol keeps carrying the most recently reported error */
        return ty_handling(env, NULL, env->errors ? env->errors->info : info, -1, false);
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
        TyPEnv *after = ty_env_copy(env);
        ty_push(after, code, value, la->loc, env->top);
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

/* Reduce; on an action error returns NULL and fills *err. The action does not run without the values */
static const TyPEnv *ty_reduce(const TyPEnv *env, int prod, TyPSyntaxError **err) {
    const TyParseTables *t = env->tables;
    const TyProd *p = &t->prods[prod];
    void *vals[64];
    TyPLoc locs[64];
    void **v = p->n <= 64 ? vals : ty_alloc_n(env->arena, (size_t)p->n, sizeof *v);
    TyPLoc *l = p->n <= 64 ? locs : ty_alloc_n(env->arena, (size_t)p->n, sizeof *l);
    const TyFrame *f = env->top;
    bool is_void = false;
    uint32_t depths[64];
    uint32_t *d = p->n <= 64 ? depths : ty_alloc_n(env->arena, (size_t)p->n, sizeof *d);
    for (int i = p->n - 1; i >= 0; i--) {
        v[i] = f->value;
        d[i] = f->depth;
        is_void = is_void || f->value == TY_VOID;
        l[i] = f->loc;
        f = f->below;
    }
    TyPLoc loc = p->n > 0 ? ty_covered(l, p->n) : (TyPLoc){f->loc.end, f->loc.end};
    TyCtx cx = TY_CTX(env->arena, env->x, loc, NULL);
    //@fx
    cx.s = env->states;
    //@end
    void *value = is_void ? TY_VOID : NULL;
    uint32_t depth = 0;
    if (!is_void && !p->nesting) {
        depth = p->n == 1 ? d[0] : 0;
    } else if (!is_void) {
        for (int i = 0; i < p->nesting[1]; i++)
            if (d[p->nesting[2 + i]] > depth) depth = d[p->nesting[2 + i]];
        depth += p->nesting[0];
    }
    if (depth > env->max_depth) ty_nested_too_deep(&cx, env->max_depth, loc);
    if (!is_void && (depth > env->max_depth || !ty_call(p, &cx, v, l, &loc, &value))) {
        *err = ty_failure(env->arena, cx.err_loc, cx.err_msg, TY_STR(""));
        return NULL;
    }
    TyPEnv *c = ty_env_copy(env);
    //@fx
    c->states = cx.s;
    //@end
    ty_push_deep(c, ty_goto(t, f->state, p->lhs), depth, value, loc, f);
    return c;
}

/* The parser after a reduction whose action failed: it goes on without the value. */
static const TyPEnv *ty_reduce_void(const TyPCheckpoint *h) {
    const TyPEnv *env = h->env;
    const TyProd *p = &env->tables->prods[h->ty_reduce];
    const TyFrame *f = env->top;
    TyPLoc loc = {f->loc.end, f->loc.end};
    for (int i = 0; i < p->n; i++) {
        if (!ty_is_empty(f->loc)) loc.start = f->loc.start;
        f = f->below;
    }
    TyPEnv *c = ty_env_copy(env);
    //@fx
    c->states = c->top->states;
    //@end
    ty_push(c, ty_goto(env->tables, f->state, p->lhs), TY_VOID, loc, f);
    if (h->error) c->errors = ty_errs_push(env->arena, h->error, c->errors);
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
 * See the Python runtime for the exact rules; all languages must behave identically. False if there is no
 * such state; *errs is then the errors. */
static bool ty_try_recover(const TyPCheckpoint *h, TyPCheckpoint *out, const TyErrList **errs) {
    const TyPEnv *e = h->env;
    const TyParseTables *t = e->tables;
    TyPArena *a = e->arena;
    const TyErrList *errors = e->errors;
    if (h->error) errors = ty_errs_push(a, h->error, errors);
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
    for (int i = h->ty_reduce < 0 ? 0 : t->prods[h->ty_reduce].n; i > 0; i--) {
        TY_COVER(top->loc);
        top = top->below;
    }
    const TyPToken *la = e->lookahead;
    bool reject = false;
    size_t nest = 0;
    if (la) {
        TY_COVER(la->loc);
        if (h->ty_consume) {
            la = NULL;
        } else if (e->err_shifts == TY_ERR_SHIFTS) {
            /* Recovery just happened and this token still does not fit: discard it */
            if (la->kind == 0) reject = true;
            int b = t->brackets[la->kind];
            nest = b > 0 ? e->nest + 1 : b < 0 && e->nest > 0 ? e->nest - 1 : e->nest;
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
            ty_cut(env, top);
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
        *errs = errors;
        return false;
    }
    if (!have) lo = hi = top->loc.end;
    TyPEnv *after = ty_env_copy(e);
    ty_cut(after, top);
    ty_push(after, code, ty_box(a, &h->ty_info, sizeof h->ty_info), (TyPLoc){lo, hi}, top);
    after->lookahead = la;
    after->err_shifts = TY_ERR_SHIFTS;
    after->nest = nest;
    after->errors = errors;
    *out = ty_cp(TYP_SHIFTING, e);
    out->after = after;
    return true;
}

static TyPCheckpoint ty_recover(const TyPCheckpoint *h) {
    TyPCheckpoint r;
    const TyErrList *errors;
    if (ty_try_recover(h, &r, &errors)) return r;
    r = ty_cp(TYP_REJECTED, h->env);
    r.errors = ty_errs_list(h->env->arena, errors);
    r.error = r.errors.len ? r.errors.items[0] : h->ty_info;
    return r;
}

/* Feed a terminal on states, changing s in place: 0 after a shift, 1 on accept, 2 on an error or without a
 * budget. */
static int ty_repair_step(const TyParseTables *t, TyTrial *s, int kind, long *budget) {
    for (;;) {
        int32_t code;
        --*budget;
        if (!ty_action(t, ty_rtop(s), kind, &code) || *budget < 0) return 2;
        if (code == -1) return 1;
        if (code >= 0) {
            ty_trial_push(s, code);
            return 0;
        }
        const TyProd *p = &t->prods[-code - 2];
        ty_trial_pop(s, (size_t)p->n);
        ty_trial_push(s, ty_goto(t, ty_rtop(s), p->lhs));
    }
}

/* Whether terminal kind is in the category that starts at at in cats */
static bool ty_in_category(const TyParseTables *t, int at, int kind) {
    for (int i = 0; i < (int)t->cats[at + 1]; i++)
        if ((int)t->cats[at + 2 + i] == kind) return true;
    return false;
}

/* Recovery drops tokens until one fits, but not past the end of what has the error:
 * - if the token closes the brackets around it, what has the error goes, and the parser continues inside
 *   the brackets without it;
 * - if the token cannot be in these brackets, they were not closed, and the parser continues where it takes
 *   the token outside of them, after an error symbol in place of what has the brackets if it takes one there.
 * NULL if this is not so. */
static const TyPEnv *ty_leave(const TyPCheckpoint *h) {
    const TyPEnv *e = h->env;
    const TyParseTables *t = e->tables;
    if (!e->lookahead || h->ty_consume || h->ty_reduce >= 0 || h->error || e->err_shifts != TY_ERR_SHIFTS || e->nest > 0) return NULL;
    int kind = e->lookahead->kind;
    bool closes = t->brackets[kind] == -1;
    if (!closes && !t->recovers) return NULL;
    long budget = TY_TRIAL_STEPS;
    TyTrial closed;
    ty_trial_init(&closed, NULL);
    /* Whether the parser is outside of the brackets around the error */
    bool left = false;
    TyPLoc loc = e->top->loc;
    const TyFrame *top = e->top->below;
    TyPEnv *env = NULL;
    for (; top && budget-- > 0; top = top->below) {
        TyTrial s;
        if (closes) {
            ty_trial_init(&s, top);
            bool fits = ty_repair_step(t, &s, kind, &budget) != 2;
            ty_trial_free(&s);
            if (fits) {
                env = ty_env_copy(e);
                ty_cut(env, top);
                break;
            }
        }
        int32_t code;
        if ((closes || left) && ty_action(t, top->state, 1, &code) && code >= 0) {
            ty_trial_init(&s, top);
            ty_trial_push(&s, code);
            bool fits = ty_repair_step(t, &s, kind, &budget) != 2;
            ty_trial_free(&s);
            if (fits) {
                env = ty_env_copy(e);
                ty_cut(env, top);
                ty_push(env, code, ty_box(e->arena, &h->ty_info, sizeof h->ty_info), loc, top);
                break;
            }
        }
        const TyErrInfo *err = &t->errors[t->state_error[top->state]];
        int b = err->bracket;
        if (b < 0) ty_trial_push(&closed, -b);
        else if (b > 0 && closed.n && closed.st[closed.n - 1] == b) closed.n--;
        else if (b > 0) {
            if (closed.n || !t->recovers || b == kind || ty_in_category(t, err->inside, kind)) break;
            left = true;
        }
        if (top->loc.start.offset < loc.start.offset) loc.start = top->loc.start;
        if (top->loc.end.offset > loc.end.offset) loc.end = top->loc.end;
    }
    ty_trial_free(&closed);
    return env;
}

/* Feed a token whose kind the grammar has. */
static TyPCheckpoint ty_offer(const TyPEnv *env, TyPToken tok) {
    TyPEnv *e = ty_env_copy(env);
    TyPToken *t = ty_box(e->arena, &tok, sizeof tok);
    if (tok.kind == 1) {
        /* An error token from the lexer has already been diagnosed: record it as is */
        e->errors = ty_errs_push(e->arena, ty_token_error(e->arena, t), e->errors);
    }
    e->lookahead = t;
    //@fx
    e->read = 0;
    e->before = NULL;
    //@end
    return ty_decide(e);
}
//@fx

/* Offer a token that a repair makes up: it is plain, whatever its guards say */
static TyPCheckpoint ty_offer_plain(const TyPEnv *env, TyPToken tok) {
    TyPEnv *e = ty_env_copy(env);
    e->lookahead = ty_box(e->arena, &tok, sizeof tok);
    e->read = tok.kind + 1;
    e->before = NULL;
    return ty_decide(e);
}
//@end


TyPCheckpoint tyP_offer(TyPCheckpoint cp, TyPToken tok) {
    if (cp.kind != TYP_INPUT_NEEDED) abort();
    ty_check_token(cp.env->tables, cp.env->arena, &tok);
    return ty_offer(cp.env, tok);
}

TyPCheckpoint tyP_with_max_depth(TyPCheckpoint cp, size_t max_depth) {
    if (cp.kind != TYP_INPUT_NEEDED) abort();
    TyPEnv *e = ty_env_copy(cp.env);
    e->max_depth = ty_max_depth(max_depth);
    cp.env = e;
    return cp;
}

TyPCheckpoint tyP_resume(TyPCheckpoint cp) {
    switch (cp.kind) {
    case TYP_SHIFTING:
        return ty_decide(cp.after);
    case TYP_ABOUT_TO_REDUCE: {
        TyPSyntaxError *err = NULL;
        const TyPEnv *next = ty_reduce(cp.env, cp.production, &err);
        if (next) return ty_decide(next);
        return ty_handling(cp.env, err, err, cp.production, false);
    }
    case TYP_HANDLING_ERROR: {
        const TyPEnv *env = ty_leave(&cp);
        return env ? ty_decide(env) : ty_recover(&cp);
    }
    default:
        abort();
    }
}

/* A state on the stack of the loop, and how deep the value there is nested */
typedef struct {
    int state;
    uint32_t depth;
} TySlot;

/* The stack of the parsing loop without checkpoints, in arrays that grow */
typedef struct {
    size_t n, cap;
    TySlot *slots;
    void **vals;
    TyPLoc *locs;
} TyStack;

static void ty_stack_grow(TyStack *s) {
    s->cap = s->cap ? 2 * s->cap : 256;
    s->slots = ty_realloc(s->slots, s->cap, sizeof *s->slots);
    s->vals = ty_realloc(s->vals, s->cap, sizeof *s->vals);
    s->locs = ty_realloc(s->locs, s->cap, sizeof *s->locs);
}

//@fx
/* Whether the parser can shift a terminal after the reductions that it causes, on the n states of the stack */
static bool ty_shiftable(const TyParseTables *t, const TySlot *states, size_t n, int kind) {
    /* The stack is the first n of states, then more */
    TyTrial more;
    ty_trial_init(&more, NULL);
    bool ok = false;
    for (;;) {
        int32_t code;
        if (!ty_action(t, more.n ? more.st[more.n - 1] : states[n - 1].state, kind, &code)) break;
        if (code >= -1) {
            ok = true;
            break;
        }
        const TyProd *p = &t->prods[-code - 2];
        size_t above = (size_t)p->n < more.n ? (size_t)p->n : more.n;
        more.n -= above;
        n -= (size_t)p->n - above;
        ty_trial_push(&more, ty_goto(t, more.n ? more.st[more.n - 1] : states[n - 1].state, p->lhs));
    }
    ty_trial_free(&more);
    return ok;
}

/* The parsing loop without checkpoints: no intermediate states are built. Returns true on acceptance (*value
 * set), and false at the first error. */
static bool ty_fast(const TyParseTables *t, int state, TyPArena *a, TySource *src, const TyPExterns *x, uint32_t max_depth, void **value, TyStates states) {
//@plain
//- static const TyPEnv *ty_env_of(const TyParseTables *t, TyPArena *a, const TyPExterns *x, const TyStack *s, const TyPToken *tok, uint32_t max_depth) {
//-     const TyFrame *top = NULL;
//-     for (size_t k = 0; k < s->n; k++) {
//-         TyFrame *f = ty_alloc(a, sizeof *f);
//-         *f = (TyFrame){s->slots[k].state, s->slots[k].depth, s->vals[k], s->locs[k], top};
//-         top = f;
//-     }
//-     TyPToken *la = tok ? ty_box(a, tok, sizeof *tok) : NULL;
//-     TyPEnv *e = ty_alloc(a, sizeof *e);
//-     *e = (TyPEnv){t, a, x, top, la, max_depth, 0, 0, NULL};
//-     return e;
//- }
//-
//- /* The parsing loop without checkpoints: no intermediate states are built. Returns true on acceptance
//-  * (*value set). At the first error it returns false with *cp the checkpoint the checkpoint API would have
//-  * reached there; *pending is then a lexer error token still to be offered to it (and *cp is
//-  * TYP_INPUT_NEEDED), or NULL. */
//- static bool ty_fast(const TyParseTables *t, int state, TyPArena *a, TySource *src, const TyPExterns *x, uint32_t max_depth, void **value, TyPCheckpoint *cp,
//-                     const TyPToken **pending) {
//@end
    TyStack s = {0, 0, NULL, NULL, NULL};
    ty_stack_grow(&s);
    s.slots[0] = (TySlot){state, 0};
    s.vals[0] = NULL;
    s.locs[0] = (TyPLoc){{0, 1, 1}, {0, 1, 1}};
    s.n = 1;
    TyCtx cx = TY_CTX(a, x, ty_no_loc, NULL);
    //@fx
    cx.s = states;
    /* The terminal as which the token is read, and whether that is decided */
    int kind = 0;
    bool decided = false;
    //@end
    bool ok = false;
    //@plain
    //- *pending = NULL;
    //@end
    const int reducing = t->reducing;
    /* The next token, once it is read */
    const TyPToken *tok = NULL;
    for (;;) {
        int prod;
        //@fx
        size_t at = 0;
        //@end
        if (state >= reducing) {
            prod = (int)t->act_default[state];
        } else {
            if (!tok) {
                tok = ty_next(src);
                //@fx
                if (tok->kind == 1) goto done;
                kind = tok->kind;
                decided = false;
                //@plain
                //- if (tok->kind == 1) {
                //-     *cp = ty_cp(TYP_INPUT_NEEDED, ty_env_of(t, a, x, &s, NULL, max_depth));
                //-     *pending = tok;
                //-     goto done;
                //- }
                //@end
            }
            int32_t code;
            //@fx
            if (!decided && (at = ty_read_step(t, state, kind))) {
                for (size_t i = 1; i <= t->steps[at]; i++) {
                    int k = (int)(t->steps[at + i] / 2);
                    if (t->steps[at + i] % 2 && !ty_shiftable(t, s.slots, s.n, k)) continue;
                    void *v = tok->value;
                    bool holds = false;
                    if (!t->guard(&cx, k, &v, &tok->loc, &holds)) goto done;
                    if (holds) {
                        kind = k;
                        break;
                    }
                }
            }
            if (at && t->steps[at] == 0) {
                /* Whichever way the token is read */
                code = -(int32_t)t->steps[at + 1] - 2;
            } else {
                decided = true;
                if (!ty_action(t, state, kind, &code)) goto done;
            }
            //@plain
            //- if (!ty_action(t, state, tok->kind, &code)) {
            //-     *cp = ty_decide(ty_env_of(t, a, x, &s, tok, max_depth));
            //-     goto done;
            //- }
            //@end
            if (code >= 0) {
                if (s.n == s.cap) ty_stack_grow(&s);
                state = code;
                s.slots[s.n] = (TySlot){code, 0};
                s.vals[s.n] = tok->value;
                s.locs[s.n++] = tok->loc;
                tok = NULL;
                continue;
            }
            if (code == -1) {
                *value = s.vals[s.n - 1];
                ok = true;
                goto done;
            }
            prod = -code - 2;
        }
        const TyProd *p = &t->prods[prod];
        /* An empty production grows the stack */
        if (s.n == s.cap) ty_stack_grow(&s);
        size_t base = s.n - (size_t)p->n;
        TyPLoc *l = s.locs + base;
        if (p->pick >= 0) {
            /* The value of one symbol: the location is all that may change */
            if (p->n > 1) {
                s.slots[base].depth = s.slots[base + (size_t)p->pick].depth;
                s.vals[base] = s.vals[base + (size_t)p->pick];
                *l = ty_covered(l, p->n);
            }
        } else {
            TyPLoc loc = p->n > 0 ? ty_covered(l, p->n) : (TyPLoc){l[-1].end, l[-1].end};
            void *out = NULL;
            const unsigned short *nesting = p->nesting;
            uint32_t depth = 0;
            if (!nesting) {
                if (p->n == 1) depth = s.slots[base].depth;
            } else {
                for (const unsigned short *k = nesting + 2, *end = k + nesting[1]; k < end; k++)
                    if (s.slots[base + *k].depth > depth) depth = s.slots[base + *k].depth;
                depth += nesting[0];
            }
            if (depth > max_depth ? !ty_nested_too_deep(&cx, max_depth, loc) : !p->fn(&cx, s.vals + base, l, &loc, &out)) {
                //@plain
                //- TyPSyntaxError *e = ty_failure(a, cx.err_loc, cx.err_msg, TY_STR(""));
                //- *cp = ty_handling(ty_env_of(t, a, x, &s, tok, max_depth), e, e, prod, false);
                //@end
                goto done;
            }
            s.slots[base].depth = depth;
            s.vals[base] = out;
            *l = loc;
        }
        state = ty_goto(t, s.slots[base - 1].state, p->lhs);
        s.slots[base].state = state;
        s.n = base + 1;
    }
done:
    free(s.slots);
    free(s.vals);
    free(s.locs);
    return ok;
}

/* ---------------- Repairs ----------------
 *
 * The same search as the Python runtime: costs 1 to TY_REPAIR_COST, deletions from 0 up, insertions
 * depth-first (nonterminals with #[missing] first, then terminals). A repair fits if the parser takes the
 * next TY_REPAIR_CHECK tokens after it. Of those of the smallest cost, the one with which it gets furthest
 * in the next TY_REPAIR_TOKENS tokens is taken, or else the first. A repair whose value is kept
 * (#[repair]) inserts only what has no value or a #[missing] one. The search stops after TY_REPAIR_BUDGET
 * shifts and reductions, which are only simulated. */

#define TY_REPAIR_COST 3
#define TY_REPAIR_CHECK 3
#define TY_REPAIR_TOKENS 12
#define TY_REPAIR_BUDGET 4000

/* A symbol a repair inserts: a terminal (nt < 0) or a nonterminal with its value (in tok). */
typedef struct {
    int nt;
    TyPToken tok;
} TyInsert;

/* Token p; past the end, EOF. (The last one may have been made an ERROR token.) */
static TyPToken ty_token_at(TyPTokens tokens, size_t p) {
    if (p < tokens.len) return tokens.items[p];
    TyPPos end = tokens.items[tokens.len - 1].loc.end;
    return (TyPToken){0, NULL, {end, end}, TY_STR("")};
}

/* Growable array of pointers (malloc) */
typedef struct {
    void **p;
    size_t len, cap;
} TyVec;

static void ty_vec_push(TyVec *v, void *x) {
    if (v->len == v->cap) {
        v->cap = v->cap ? v->cap * 2 : 16;
        v->p = ty_realloc(v->p, v->cap, sizeof *v->p);
    }
    v->p[v->len++] = x;
}

/* The search. A step copies the states above the parser's stack, not the stack, whose depth the input
 * decides. A GLR parser (glr) tries it on all stacks that are alive. */
typedef struct {
    const TyParseTables *t;
    struct TyGWalk *glr;
    const TyPToken *toks;
    size_t ntoks;
    int *cands;
    int ncands;
    long budget;
    int seq[TY_REPAIR_COST];
    /* The best repair so far: the token that it gets to (0: there is none), how many tokens it deletes, and
     * the symbols it inserts (a terminal k as k, a nonterminal n as -n - 1) */
    size_t best, deleted;
    int inserted[TY_REPAIR_COST], ninserted;
} TyRepair;

/* One stack, or with glr the nodes that the stacks end in, and the edges made before it */
typedef struct {
    TyTrial lr;
    TyVec nodes;
    size_t mark;
} TyStacks;

static size_t ty_glr_mark(struct TyGWalk *w);
static void ty_glr_undo(struct TyGWalk *w, size_t mark);
static int ty_glr_step(const TyParseTables *t, struct TyGWalk *w, TyVec *nodes, int kind, long *budget);
static bool ty_glr_goto(const TyParseTables *t, struct TyGWalk *w, TyVec *nodes, int nt);

static void ty_rcopy(TyRepair *r, TyStacks *c, const TyStacks *s) {
    if (r->glr) {
        c->nodes = (TyVec){0};
        for (size_t i = 0; i < s->nodes.len; i++) ty_vec_push(&c->nodes, s->nodes.p[i]);
        c->mark = ty_glr_mark(r->glr);
        return;
    }
    c->lr.base = s->lr.base;
    c->lr.n = s->lr.n;
    c->lr.st = c->lr.buf;
    c->lr.cap = sizeof c->lr.buf / sizeof *c->lr.buf;
    if (s->lr.n > c->lr.cap) c->lr.st = ty_realloc(NULL, c->lr.cap = 2 * s->lr.n, sizeof *c->lr.st);
    if (s->lr.n) memcpy(c->lr.st, s->lr.st, s->lr.n * sizeof *c->lr.st);
}

static void ty_rfree(TyRepair *r, TyStacks *s) {
    if (r->glr) {
        ty_glr_undo(r->glr, s->mark);
        free(s->nodes.p);
    } else {
        ty_trial_free(&s->lr);
    }
}

/* Feed a terminal: 0 after a shift, 1 on accept, 2 on an error or without a budget */
static int ty_rstep(TyRepair *r, TyStacks *s, int kind) {
    return r->glr ? ty_glr_step(r->t, r->glr, &s->nodes, kind, &r->budget) : ty_repair_step(r->t, &s->lr, kind, &r->budget);
}

/* Push a nonterminal. False if it has no place there */
static bool ty_rgoto(TyRepair *r, TyStacks *s, int nt) {
    if (r->glr) return ty_glr_goto(r->t, r->glr, &s->nodes, nt);
    int to = ty_goto_opt(r->t, ty_rtop(&s->lr), nt);
    if (to >= 0) ty_trial_push(&s->lr, to);
    return to >= 0;
}

//@fx
/* The token that the parser gets to from token i, if a token is taken in any reading */
static size_t ty_reach(TyRepair *r, const TyStacks *st, size_t i) {
    if (i == r->ntoks) return i;
    size_t far = i, j = 0;
    for (int k; far < r->ntoks && (k = ty_reading(r->t, r->toks[i].kind, &j)) >= 0;) {
        TyStacks s;
        ty_rcopy(r, &s, st);
        int res = ty_rstep(r, &s, k);
        size_t to = res == 0 ? ty_reach(r, &s, i + 1) : res == 1 ? r->ntoks : i;
        ty_rfree(r, &s);
        if (to > far) far = to;
    }
    return far;
}

//@end
/* Look at a repair, whose n insertions are in seq. True if none can be better */
static bool ty_repair_check(TyRepair *r, const TyStacks *st, int n, size_t d) {
    //@fx
    size_t i = ty_reach(r, st, d);
    //@plain
    //- TyStacks s;
    //- ty_rcopy(r, &s, st);
    //- size_t i = d;
    //- while (i < r->ntoks) {
    //-     int res = ty_rstep(r, &s, r->toks[i].kind);
    //-     if (res == 2) break;
    //-     i = res == 1 ? r->ntoks : i + 1;
    //- }
    //- ty_rfree(r, &s);
    //@end
    if ((i >= d + TY_REPAIR_CHECK || i == r->ntoks) && i > r->best) {
        r->best = i;
        r->deleted = d;
        r->ninserted = n;
        memcpy(r->inserted, r->seq, sizeof r->seq);
    }
    return i == r->ntoks;
}

/* True if the search is over */
static bool ty_repair_dfs(TyRepair *r, const TyStacks *st, int left, int at, size_t d) {
    if (left == 0) return ty_repair_check(r, st, at, d);
    bool over = false;
    for (int ci = 0; ci < r->ncands && !over; ci++) {
        if (r->budget <= 0) return true;
        int c = r->cands[ci];
        TyStacks s;
        ty_rcopy(r, &s, st);
        bool ok;
        if (c >= 0) {
            ok = ty_rstep(r, &s, c) == 0;
        } else {
            r->budget--;
            ok = ty_rgoto(r, &s, -c - 1);
        }
        if (ok) {
            r->seq[at] = c;
            over = ty_repair_dfs(r, &s, left - 1, at + 1, d);
        }
        ty_rfree(r, &s);
    }
    return over;
}

static void ty_repair_search(TyRepair *r, const TyStacks *st) {
    for (int cost = 1; cost <= TY_REPAIR_COST && r->best == 0; cost++) {
        for (int d = 0; d <= cost; d++) {
            if (d > 0 && ((size_t)d >= r->ntoks || r->toks[d - 1].kind == 0)) break;
            if (ty_repair_dfs(r, st, cost - d, 0, (size_t)d)) return;
        }
    }
}

/* Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
 * input repairs. */
static bool ty_unfit(const TyPEnv *env) {
    int32_t code;
    //@fx
    return env->lookahead && env->read && env->top->state < env->tables->reducing && !ty_action(env->tables, env->top->state, env->read - 1, &code);
    //@plain
    //- return env->lookahead && env->top->state < env->tables->reducing && !ty_action(env->tables, env->top->state, env->lookahead->kind, &code);
    //@end
}

/* Look for a repair of a syntax error at token *p - 1, for the stacks st (glr: as in TyRepair). If there is
 * one, ins gets what it inserts, and *p moves to the first token not deleted. If the value is kept (keep),
 * info gets the message. */
static bool ty_apply_repair(const TyParseTables *t, bool keep, struct TyGWalk *glr, const TyStacks *st, TyPTokens tokens, size_t *p, TyInsert *ins,
                            size_t *nins, TyPSyntaxError *info, TyPArena *a, const TyPExterns *x) {
    TyPToken toks[TY_REPAIR_TOKENS];
    size_t ntoks = 1;
    toks[0] = ty_token_at(tokens, *p - 1);
    while (ntoks < TY_REPAIR_TOKENS && toks[ntoks - 1].kind != 0) {
        TyPToken tk = ty_token_at(tokens, *p - 1 + ntoks);
        if (tk.kind == 1) break;
        toks[ntoks++] = tk;
    }
    TyRepair r;
    r.t = t;
    r.glr = glr;
    r.toks = toks;
    r.ntoks = ntoks;
    r.best = 0;
    r.ncands = 0;
    r.cands = ty_realloc(NULL, t->repair_nts_len + t->repair_terms_len + 1, sizeof *r.cands);
    for (size_t k = 0; keep && k < t->repair_nts_len; k++) r.cands[r.ncands++] = -t->repair_nts[2 * k] - 1;
    for (size_t k = 2; k < t->repair_terms_len; k++)
        if (t->repair_terms[k] != -1 && !(keep && t->repair_terms[k] == -3)) r.cands[r.ncands++] = (int)k;
    r.budget = TY_REPAIR_BUDGET;
    ty_repair_search(&r, st);
    free(r.cands);
    if (r.best == 0) return false;
    size_t d = r.deleted;
    int n = r.ninserted;
    TyPPos at = toks[d].loc.start;
    TyPLoc loc = {at, at};
    for (int k = 0; k < n; k++) {
        int c = r.inserted[k];
        TyCtx cx = TY_CTX(a, x, loc, NULL);
        void *value = NULL;
        int prod = -1;
        if (c >= 0) {
            prod = keep ? t->repair_terms[c] : -1;
        } else {
            for (size_t j = 0; j < t->repair_nts_len; j++)
                if (t->repair_nts[2 * j] == -c - 1) prod = t->repair_nts[2 * j + 1];
        }
        if (prod >= 0 && !ty_call(&t->prods[prod], &cx, NULL, NULL, &loc, &value)) return false;
        ins[k] = (TyInsert){c >= 0 ? -1 : -c - 1, {c >= 0 ? c : 0, value, loc, TY_STR("")}};
    }
    *nins = (size_t)n;
    *p = *p - 1 + d;
    if (info && keep) {
        TyBuf del = {a, 0, 0, 0}, add = {a, 0, 0, 0};
        for (size_t k = 0; k < d; k++) {
            if (k) ty_buf_str(&del, " ");
            ty_buf_text(&del, ty_name(a, toks[k].kind == 0 ? "end of input" : t->term_names[toks[k].kind]));
        }
        for (int k = 0; k < n; k++) {
            if (k) ty_buf_str(&add, " ");
            int c = r.inserted[k];
            ty_buf_text(&add, ty_name(a, c >= 0 ? t->term_names[c] : t->nt_names[-c - 1]));
        }
        tyP_str how = d == 0   ? ty_msg(a, "inserting {0}", TY_ARGS(ty_buf_done(&add)))
                      : n == 0 ? ty_msg(a, "deleting {0}", TY_ARGS(ty_buf_done(&del)))
                               : ty_msg(a, "replacing {0} with {1}", TY_ARGS(ty_buf_done(&del), ty_buf_done(&add)));
        *info = *ty_error(a, info->loc, ty_msg(a, "{0} (repaired by {1})", TY_ARGS(ty_said(a, info), how)), info->expected, info->found);
    }
    return true;
}

/* The parser after a repair of the error of h, or NULL (see _try_repair in the Python runtime). keep: the
 * value is kept. The lookahead is token *p - 1 (a repair is not tried while inserted symbols are pending);
 * *p moves to the first token not deleted. */
static const TyPEnv *ty_try_repair(const TyPCheckpoint *h, bool keep, TyPTokens tokens, size_t *p, TyInsert *ins, size_t *nins) {
    const TyPEnv *e = h->env;
    TyStacks st;
    ty_trial_init(&st.lr, e->top);
    TyPSyntaxError info = {0};
    if (h->error) info = *h->error;
    if (!ty_apply_repair(e->tables, keep, NULL, &st, tokens, p, ins, nins, h->error ? &info : NULL, e->arena, e->x)) return NULL;
    TyPEnv *c = ty_env_copy(e);
    if (h->error) c->errors = ty_errs_push(e->arena, ty_box(e->arena, &info, sizeof info), c->errors);
    c->lookahead = NULL;
    ty_cut(c, c->top);
    return c;
}

/* The parser without the lookahead. What follows from that is not reported for some tokens */
static const TyPEnv *ty_leave_out(const TyPEnv *env) {
    TyPEnv *e = ty_env_copy(env);
    e->lookahead = NULL;
    e->err_shifts = TY_ERR_SHIFTS;
    return e;
}

/* Whether there are as many errors as the caller wants: *out is then those */
static bool ty_full(const TyPCheckpoint *cp, size_t max, TyPErrors *out) {
    if (cp->kind == TYP_ACCEPTED || cp->kind == TYP_REJECTED) return false;
    const TyPEnv *env = cp->kind == TYP_SHIFTING ? cp->after : cp->env;
    TyPSyntaxError *last = cp->kind == TYP_HANDLING_ERROR ? cp->error : NULL;
    if (ty_errs_count(env->errors) + (last ? 1 : 0) < max) return false;
    *out = ty_errs_list(env->arena, last ? ty_errs_push(env->arena, last, env->errors) : env->errors);
    if (out->len > max) out->len = max;
    return true;
}

/* The rest of a parse, from the first error on. Returns whether there is a value.
 *
 * With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is tried
 * first. If neither helps, the parser still goes on to find more errors, but there is no value then: it
 * leaves out a token of a lexical error, does without the value of an action that failed, and makes up
 * tokens where one is missing. Actions run only where all their values are there. */
static bool ty_go_on(TyPCheckpoint cp, TySource *src, size_t max, void **value, TyPErrors *errors) {
    if (ty_full(&cp, max, errors)) return false;
    ty_to_array(src);
    TyPTokens tokens = src->tokens;
    const TyParseTables *t = cp.env->tables;
    TyPArena *a = cp.env->arena;
    /* The next token to read, and symbols a repair inserts: offered before reading on */
    size_t p = src->i;
    TyInsert ins[TY_REPAIR_COST];
    size_t nins = 0, iins = 0;
    /* The token after a repair is not repaired again: an action may fail there, and the parser would
     * find the same repair for ever. So this counts the tokens offered since the last repair. */
    size_t since = 2;
    /* The token being shifted is made up */
    bool is_void = false;
    /* There is no value at the end */
    bool lost = false;
    for (;;) {
        if (ty_full(&cp, max, errors)) return false;
        const TyPEnv *next;
        switch (cp.kind) {
        case TYP_INPUT_NEEDED: {
            if (iins < nins) {
                TyInsert *s = &ins[iins++];
                if (s->nt >= 0) {
                    /* If an action failed since the repair, the stack may be another one, where the nonterminal has no place */
                    int to = ty_goto_opt(t, cp.env->top->state, s->nt);
                    if (to < 0) break;
                    TyPEnv *e = ty_env_copy(cp.env);
                    ty_push(e, to, s->tok.value, s->tok.loc, e->top);
                    cp = ty_decide(e);
                } else {
                    is_void = lost;
                    //@fx
                    cp = ty_offer_plain(cp.env, s->tok);
                    //@plain
                    //- cp = ty_offer(cp.env, s->tok);
                    //@end
                }
                break;
            }
            since++;
            cp = ty_offer(cp.env, ty_token_at(tokens, p++));
            break;
        }
        case TYP_HANDLING_ERROR: {
            bool may = !cp.ty_consume && since >= 2 && iins == nins && ty_unfit(cp.env);
            if (may && t->repair && (next = ty_try_repair(&cp, true, tokens, &p, ins, &nins))) {
                iins = 0;
                since = 0;
                cp = ty_cp(TYP_INPUT_NEEDED, next);
                break;
            }
            if ((next = ty_leave(&cp))) {
                cp = ty_decide(next);
                break;
            }
            TyPCheckpoint r;
            const TyErrList *errs;
            if (t->recovers && ty_try_recover(&cp, &r, &errs)) {
                cp = r;
                break;
            }
            lost = true;
            if (cp.ty_consume) {
                cp = ty_cp(TYP_INPUT_NEEDED, ty_leave_out(cp.env));
            } else if (cp.ty_reduce >= 0) {
                cp = ty_decide(ty_reduce_void(&cp));
            } else if (may && (next = ty_try_repair(&cp, false, tokens, &p, ins, &nins))) {
                iins = 0;
                since = 0;
                cp = ty_cp(TYP_INPUT_NEEDED, next);
            } else {
                cp = ty_recover(&cp);
            }
            break;
        }
        case TYP_ACCEPTED:
        case TYP_REJECTED:
            *errors = cp.errors;
            if (errors->len > max) errors->len = max;
            *value = cp.value;
            return cp.kind == TYP_ACCEPTED && !lost;
        case TYP_SHIFTING:
            if (is_void) {
                is_void = false;
                TyFrame *nf = ty_box(a, cp.after->top, sizeof *nf);
                nf->value = TY_VOID;
                nf->depth = 0;
                TyPEnv *e = ty_env_copy(cp.after);
                e->top = nf;
                cp = ty_decide(e);
                break;
            }
            /* fall through */
        default:
            cp = tyP_resume(cp);
        }
    }
}

//@fx
/* Parse, and go on after errors, up to max of them (0: the default). Returns whether there is a value.
 *
 * In the fast loop there is one version of the states of the handlers, the current one. To go on after an
 * error takes those there were at every frame of the stack, so the parse starts again, with the loop that
 * keeps them. (Actions and conversions are pure.) */
static bool ty_run(const TyParseTables *t, int state, TyPArena *a, TySource *src, const TyPExterns *x, size_t max, size_t max_depth, void **value, TyPErrors *errors, TyStates states) {
    TySource again = *src;
    if (ty_fast(t, state, a, src, x, ty_max_depth(max_depth), value, states)) return true;
    //@if kept
    if (again.lexing && again.lexer.skipped) memset(again.lexer.skipped, 0, sizeof *again.lexer.skipped);
    //@end
    return ty_go_on(tyP_with_max_depth(ty_start(t, state, a, x, states), max_depth), &again, max ? max : TY_MAX_ERRORS, value, errors);
}
//@plain
//- /* Parse, and go on after errors, up to max of them (0: the default). Returns whether there is a value. */
//- static bool ty_run(const TyParseTables *t, int state, TyPArena *a, TySource *src, const TyPExterns *x, size_t max, size_t max_depth, void **value, TyPErrors *errors) {
//-     TyPCheckpoint cp;
//-     const TyPToken *pending;
//-     if (ty_fast(t, state, a, src, x, ty_max_depth(max_depth), value, &cp, &pending)) return true;
//-     if (pending) cp = ty_offer(cp.env, *pending);
//-     return ty_go_on(cp, src, max ? max : TY_MAX_ERRORS, value, errors);
//- }
//@end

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

/* The work of the parser is limited: it makes at most this many reductions for each token it has
 * read, and for TY_GLR_TOKENS more. (C++ takes about 10 per token.) */
#define TY_GLR_LIMIT 200
#define TY_GLR_TOKENS 1000

typedef struct TyGNode {
    int state;
    TyPPos end;
    size_t at; /* the number of the token it was reached with */
    TyGEdge *edges, *last_edge;
    TyGEdge *up; /* the last edge that leads here */
} TyGNode;

struct TyGEdge {
    size_t num; /* in the order they are made */
    TyGNode *above, *to;
    TyGEdge *up; /* the edge made before this one that leads to the same node */
    const TyPToken *leaf;
    TyGDeriv *derivs, *last_deriv;
    long score;     /* number of #[prefer] productions in the best reading (-1: not computed yet) */
    TyGDeriv *best; /* the first of the best readings, and how many there are */
    size_t ties;
    bool done;
    bool is_void; /* no value: it has a token made up to find more errors, or its action failed */
    uint32_t depth; /* of the value */
    void *value;
    TyPLoc loc;
    TyGEdge *next;
};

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
    TyGNode *n;
    int prod;
    TyGEdge *via;
    size_t bound;
} TyGItem;

/* The search for the paths of a reduction: with via, only those through that edge. All edges are
 * numbered below bound, so each path is found once, by its newest edge. empty has the edges made at
 * this token that lead to a node of this token (readings of nothing). work counts the reductions, of which
 * there may be max. */
typedef struct TyGWalk {
    TyPArena *a;
    TyGEdge *via;
    size_t bound;
    TyVec empty;
    TyGEdge **stack;
    int size;
    TyGPath *out;
    size_t len, cap;
    size_t edges; /* made so far */
    uint64_t work, max;
    TyGItem *queue;
    size_t qcap;
    /* While something is only tried, a is the arena for that, and made has the edges */
    TyPArena *arena, *trial;
    TyVec made;
} TyGWalk;

static void ty_glr_walk(TyGWalk *w, TyGNode *node, int k) {
    if (k == 0) {
        w->work++;
        if (w->len == w->cap) {
            w->cap = w->cap ? w->cap * 2 : 8;
            w->out = ty_realloc(w->out, w->cap, sizeof *w->out);
        }
        TyGEdge **kids = ty_alloc_n(w->a, (size_t)(w->size ? w->size : 1), sizeof *kids);
        for (int i = 0; i < w->size; i++) kids[i] = w->stack[w->size - 1 - i];
        w->out[w->len++] = (TyGPath){node, kids};
        return;
    }
    for (TyGEdge *e = node->edges; e && e->num < w->bound && w->work <= w->max; e = e->next) {
        w->stack[w->size - k] = e;
        ty_glr_walk(w, e->to, k - 1);
    }
}

/* Walk to via: only an edge made at this token leads to a node that it may start from. */
static void ty_glr_find(TyGWalk *w, TyGNode *node, int k) {
    if (k == 0) return;
    for (size_t i = 0; i < w->empty.len; i++) {
        TyGEdge *e = w->empty.p[i];
        if (e->num >= w->via->num || w->work > w->max) break;
        if (e->above == node) {
            w->stack[w->size - k] = e;
            ty_glr_find(w, e->to, k - 1);
        }
    }
    if (w->via->above == node) {
        w->stack[w->size - k] = w->via;
        ty_glr_walk(w, w->via->to, k - 1);
    }
}

static inline TyGNode *ty_glr_node(TyPArena *a, int state, TyPPos end, size_t at) {
    TyGNode *n = tyP_arena_alloc(a, sizeof *n);
    n->state = state;
    n->end = end;
    n->at = at;
    return n;
}

static inline TyGEdge *ty_glr_edge(TyGWalk *w, TyGNode *m, TyGNode *to, const TyPToken *leaf, TyGDeriv *d) {
    TyGEdge *e = tyP_arena_alloc(w->a, sizeof *e);
    e->num = w->edges++;
    e->above = m;
    e->to = to;
    e->up = to->up;
    to->up = e;
    e->leaf = leaf;
    e->derivs = e->last_deriv = d;
    e->score = -1;
    if (m->last_edge) m->last_edge->next = e;
    else m->edges = e;
    m->last_edge = e;
    if (w->a != w->arena) ty_vec_push(&w->made, e);
    return e;
}

/* Begin to try something, and end it */
static void ty_glr_try(TyGWalk *w) {
    if (!w->trial) w->trial = tyP_arena_new();
    w->a = w->trial;
}

static void ty_glr_tried(TyGWalk *w) {
    ty_glr_undo(w, 0);
    tyP_arena_reset(w->trial);
    w->a = w->arena;
}

static size_t ty_glr_mark(TyGWalk *w) { return w->made.len; }

/* Forget the edges tried since a mark */
static void ty_glr_undo(TyGWalk *w, size_t mark) {
    while (w->made.len > mark) {
        TyGEdge *e = w->made.p[--w->made.len];
        e->to->up = e->up;
    }
}

static inline void ty_glr_queue(TyGWalk *w, size_t *len, TyGNode *n, int32_t code, TyGEdge *via) {
    if (*len == w->qcap) {
        w->qcap = w->qcap ? w->qcap * 2 : 64;
        w->queue = ty_realloc(w->queue, w->qcap, sizeof *w->queue);
    }
    w->queue[(*len)++] = (TyGItem){n, -code - 2, via, w->edges};
}

/* Make every reduction that terminal kind allows on the stacks that end in the nodes frontier, and add the
 * nodes they lead to. False if there are too many. */
static bool ty_glr_reduce(const TyParseTables *t, TyGWalk *w, TyVec *frontier, int kind) {
    int32_t acts[64];
    TyPArena *a = w->a;
    size_t at = ((TyGNode *)frontier->p[0])->at;
    TyPPos end = ((TyGNode *)frontier->p[0])->end;
    w->empty.len = 0;
    size_t first = w->edges; /* the first edge of this token */
    size_t qlen = 0, live = frontier->len;
    for (size_t f = 0; f < live; f++) {
        TyGNode *n = frontier->p[f];
        int na = ty_glr_actions(t, n->state, kind, acts);
        for (int k = 0; k < na; k++)
            if (acts[k] <= -2) ty_glr_queue(w, &qlen, n, acts[k], NULL);
    }
    for (size_t qi = 0; qi < qlen; qi++) {
        TyGItem it = w->queue[qi];
        const TyProd *p = &t->prods[it.prod];
        TyGEdge *stackbuf[64];
        w->via = it.via;
        w->bound = it.bound;
        w->stack = p->n <= 64 ? stackbuf : ty_alloc_n(a, (size_t)p->n, sizeof *w->stack);
        w->size = p->n;
        w->len = 0;
        if (it.via) ty_glr_find(w, it.n, p->n);
        else ty_glr_walk(w, it.n, p->n);
        if (w->work > w->max) return false;
        for (size_t pi = 0; pi < w->len; pi++) {
            TyGNode *pred = w->out[pi].pred;
            int s2 = ty_goto(t, pred->state, p->lhs);
            TyGDeriv *d = ty_alloc(a, sizeof *d);
            *d = (TyGDeriv){it.prod, p->n, w->out[pi].kids, pred->end, NULL};
            TyGNode *m = NULL;
            /* Not one of the first: if a repair inserted a nonterminal, that is a phrase of its own */
            for (size_t f = live; f < frontier->len; f++)
                if (((TyGNode *)frontier->p[f])->state == s2) {
                    m = frontier->p[f];
                    break;
                }
            if (!m) {
                m = ty_glr_node(a, s2, end, at);
                TyGEdge *e = ty_glr_edge(w, m, pred, NULL, d);
                if (pred->at == at) ty_vec_push(&w->empty, e);
                ty_vec_push(frontier, m);
                int na = ty_glr_actions(t, s2, kind, acts);
                for (int k = 0; k < na; k++)
                    if (acts[k] <= -2) ty_glr_queue(w, &qlen, m, acts[k], NULL);
                continue;
            }
            TyGEdge *old = pred->up;
            while (old && old->num >= first && old->above != m) old = old->up;
            if (old && old->num >= first) {
                /* Another reading of the same symbol over the same input */
                old->last_deriv->next = d;
                old->last_deriv = d;
                continue;
            }
            TyGEdge *e = ty_glr_edge(w, m, pred, NULL, d);
            /* Paths through the new edge may allow reductions already done elsewhere: from its
             * node, and from those that readings of nothing lead there from */
            for (size_t f = 0; f < frontier->len; f++) {
                TyGNode *xn = frontier->p[f];
                if (xn != m && w->empty.len == 0) continue;
                int na = ty_glr_actions(t, xn->state, kind, acts);
                for (int k = 0; k < na; k++)
                    if (acts[k] <= -2 && t->prods[-acts[k] - 2].n > 0) ty_glr_queue(w, &qlen, xn, acts[k], e);
            }
            if (pred->at == at) ty_vec_push(&w->empty, e);
        }
    }
    return true;
}

/* Push a symbol on the stacks that end in n: to its state in next, or into a new node there */
static void ty_glr_push(TyGWalk *w, TyVec *next, TyGNode *n, int state, const TyPToken *leaf, TyPPos end) {
    TyGNode *m = NULL;
    for (size_t j = 0; j < next->len; j++)
        if (((TyGNode *)next->p[j])->state == state) {
            m = next->p[j];
            break;
        }
    if (!m) {
        m = ty_glr_node(w->a, state, end, n->at + 1);
        ty_vec_push(next, m);
    }
    ty_glr_edge(w, m, n, leaf, NULL);
}

/* next gets the nodes after a terminal: none if no stack takes it */
static void ty_glr_shift(const TyParseTables *t, TyGWalk *w, const TyVec *frontier, int kind, const TyPToken *leaf, TyPPos end, TyVec *next) {
    int32_t acts[64];
    next->len = 0;
    for (size_t f = 0; f < frontier->len; f++) {
        TyGNode *n = frontier->p[f];
        int na = ty_glr_actions(t, n->state, kind, acts);
        for (int k = 0; k < na; k++)
            if (acts[k] >= 0) ty_glr_push(w, next, n, acts[k], leaf, end);
    }
}

/* The same for a nonterminal */
static void ty_glr_insert(const TyParseTables *t, TyGWalk *w, const TyVec *frontier, int nt, const TyPToken *leaf, TyPPos end, TyVec *next) {
    next->len = 0;
    for (size_t f = 0; f < frontier->len; f++) {
        TyGNode *n = frontier->p[f];
        int to = ty_goto_opt(t, n->state, nt);
        if (to >= 0) ty_glr_push(w, next, n, to, leaf, end);
    }
}

/* Whether one of the nodes accepts, or with any takes the terminal */
static bool ty_glr_has(const TyParseTables *t, void *const *nodes, size_t n, int kind, bool any) {
    int32_t acts[64];
    for (size_t i = 0; i < n; i++) {
        int na = ty_glr_actions(t, ((TyGNode *)nodes[i])->state, kind, acts);
        for (int k = 0; k < na; k++)
            if (acts[k] == -1 || (any && acts[k] >= 0)) return true;
    }
    return false;
}

static int ty_glr_step(const TyParseTables *t, TyGWalk *w, TyVec *nodes, int kind, long *budget) {
    if (--*budget < 0) return 2;
    uint64_t work = w->work, max = w->max;
    w->work = 0;
    w->max = (uint64_t)*budget;
    bool ok = ty_glr_reduce(t, w, nodes, kind);
    *budget -= (long)w->work;
    w->work = work;
    w->max = max;
    if (!ok) return 2;
    if (ty_glr_has(t, nodes->p, nodes->len, kind, false)) return 1;
    TyVec next = {0};
    TyPPos end = {0, 1, 1};
    ty_glr_shift(t, w, nodes, kind, NULL, end, &next);
    free(nodes->p);
    *nodes = next;
    return next.len ? 0 : 2;
}

static bool ty_glr_goto(const TyParseTables *t, TyGWalk *w, TyVec *nodes, int nt) {
    TyVec next = {0};
    TyPPos end = {0, 1, 1};
    ty_glr_insert(t, w, nodes, nt, NULL, end, &next);
    free(nodes->p);
    *nodes = next;
    return next.len > 0;
}

/* Whether a stack that ends in one of the nodes from takes terminal kind: 1 or 0, or -1 if this takes more
 * than *steps reductions, which are taken from it. */
static int ty_glr_takes(const TyParseTables *t, TyGWalk *w, void **from, size_t nfrom, int kind, long *steps) {
    TyVec all = {0};
    for (size_t i = 0; i < nfrom; i++) ty_vec_push(&all, from[i]);
    uint64_t work = w->work, max = w->max;
    w->work = 0;
    w->max = (uint64_t)*steps;
    ty_glr_try(w);
    int takes = ty_glr_reduce(t, w, &all, kind) ? ty_glr_has(t, all.p, all.len, kind, true) : -1;
    ty_glr_tried(w);
    *steps -= (long)w->work;
    w->work = work;
    w->max = max;
    free(all.p);
    return takes;
}

/* The first live nodes of the frontier are those before the reductions that the token caused: what they
 * take is expected. What was just read is that of the first stack that died. */
static TyPSyntaxError *ty_glr_syntax_error(const TyParseTables *t, TyGWalk *w, TyVec *frontier, size_t live, const TyPToken *tok) {
    TyPArena *a = w->a;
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
    bool *kinds = ty_realloc(NULL, (size_t)t->num_terms, sizeof *kinds);
    for (int k = 0; k < t->num_terms; k++) {
        long steps = TY_TRIAL_STEPS;
        kinds[k] = k != 1 && ty_glr_takes(t, w, frontier->p, live, k, &steps) != 0;
    }
    TyPList_str expected = ty_names_of(t, a, kinds);
    int *at = ty_realloc(NULL, frontier->len + 1, sizeof *at);
    at[0] = s;
    for (size_t i = 0; i < frontier->len; i++) at[i + 1] = ((TyGNode *)frontier->p[i])->state;
    TyExpects expects = ty_describe(t, at, frontier->len + 1, kinds, kinds);
    free(at);
    free(kinds);
    free(dead.p);
    return ty_error(a, tok->loc, ty_unexpected(a, &expects, t->errors[t->state_error[s]].ctx, found), expected, tyP_str_of(found));
}

static TyPLoc ty_glr_span(const TyGEdge *e) {
    const TyGEdge *last = e;
    while (!last->leaf && last->derivs->nkids > 0) last = last->derivs->kids[last->derivs->nkids - 1];
    TyPPos end = last->leaf ? last->leaf->loc.end : last->derivs->end;
    TyPLoc loc = {end, end};
    /* The first token that is not empty */
    TyVec todo = {0};
    ty_vec_push(&todo, (void *)e);
    while (todo.len > 0) {
        const TyGEdge *at = todo.p[--todo.len];
        if (!at->leaf) {
            for (int k = at->derivs->nkids - 1; k >= 0; k--) ty_vec_push(&todo, at->derivs->kids[k]);
        } else if (!ty_is_empty(at->leaf->loc)) {
            loc.start = at->leaf->loc.start;
            break;
        }
    }
    free(todo.p);
    return loc;
}

/* Find the best readings of every edge below root, and score it by them: the number of #[prefer]
 * productions they contain. The highest score is the best.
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
        long score = -1;
        for (TyGDeriv *d = e->derivs; d; d = d->next) {
            long s = t->prefer[d->prod] ? 1 : 0;
            for (int k = 0; k < d->nkids; k++) s += d->kids[k]->score;
            if (s > score) {
                score = s;
                e->best = d;
                e->ties = 0;
            }
            if (s == score) e->ties++;
        }
        e->score = score;
    }
    free(stack.p);
}

/* Gets what the chosen readings are made of: the tokens (true) and productions (false) */
typedef struct TySeen TySeen;
struct TySeen {
    void (*see)(TySeen *s, bool token, int i, TyPLoc loc);
};

/* Run the actions of the chosen readings, children first and left to right. What has no value because of an
 * error is void, and so is what it is a part of, whose action does not run. Returns whether there is a
 * value; errs gets the errors, up to max. If only what the readings are made of is asked for
 * (seen), that an action fails is no error. */
static bool ty_glr_eval(const TyParseTables *t, TyPArena *a, const TyPExterns *x, TyGEdge *root, TyVec *errs, size_t max, uint32_t max_depth,
                        void **value, TySeen *seen) {
    /* After a syntax error, only the input as repaired may be ambiguous: the first reading does */
    bool first = errs->len > 0;
    ty_glr_scores(t, root);
    TyVec stack = {0};
    ty_vec_push(&stack, root);
    void *vals[64];
    TyPLoc locs[64];
    while (stack.len && errs->len < max) {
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
            if (seen) seen->see(seen, true, e->leaf->kind, e->loc);
            continue;
        }
        TyGDeriv *d = e->best;
        if (e->ties > 1 && !first) {
            tyP_str name = ty_name(a, t->nt_names[t->prods[d->prod].lhs]);
            e->loc = ty_glr_span(e);
            ty_vec_push(errs, ty_failure(a, e->loc, ty_msg(a, "ambiguous input: {0} ways to read this as {1}", TY_ARGS(ty_fmt_size(a, e->ties), name)), TY_STR("")));
            e->is_void = true;
        } else {
            bool pushed = false;
            for (int k = d->nkids - 1; k >= 0; k--)
                if (!d->kids[k]->done) {
                    ty_vec_push(&stack, d->kids[k]);
                    pushed = true;
                }
            if (pushed) continue;
            void **v = d->nkids <= 64 ? vals : ty_alloc_n(a, (size_t)d->nkids, sizeof *v);
            TyPLoc *l = d->nkids <= 64 ? locs : ty_alloc_n(a, (size_t)d->nkids, sizeof *l);
            for (int k = 0; k < d->nkids; k++) {
                v[k] = d->kids[k]->value;
                l[k] = d->kids[k]->loc;
                e->is_void = e->is_void || d->kids[k]->is_void;
            }
            e->loc = d->nkids > 0 ? ty_covered(l, d->nkids) : (TyPLoc){d->end, d->end};
            if (seen) seen->see(seen, false, d->prod, e->loc);
            TyCtx cx = TY_CTX(a, x, e->loc, NULL);
            const TyProd *p = &t->prods[d->prod];
            if (e->is_void) {
                e->depth = 0;
            } else if (!p->nesting) {
                e->depth = d->nkids == 1 ? d->kids[0]->depth : 0;
            } else {
                for (int k = 0; k < p->nesting[1]; k++)
                    if (d->kids[p->nesting[2 + k]]->depth > e->depth) e->depth = d->kids[p->nesting[2 + k]]->depth;
                e->depth += p->nesting[0];
            }
            if (!e->is_void && (e->depth > max_depth ? !ty_nested_too_deep(&cx, max_depth, e->loc) : !ty_call(p, &cx, v, l, &e->loc, &e->value))) {
                if (!seen) ty_vec_push(errs, ty_failure(a, cx.err_loc, cx.err_msg, TY_STR("")));
                e->is_void = true;
                e->depth = 0;
            }
        }
        e->done = true;
        stack.len--;
    }
    bool all = stack.len == 0;
    free(stack.p);
    *value = root->value;
    return all && !root->is_void;
}

/* The GLR parser between two tokens */
typedef struct {
    const TyParseTables *t;
    TyGWalk w;
    TyVec frontier; /* the nodes that the stacks end in */
    /* The frontiers after each symbol that was pushed, one after the other: nodes, and where each begins.
     * Nothing changes them, so the parser can go back to any of them. */
    TyVec nodes;
    size_t *begin, places, cap;
    /* What ty_glr_error_place found from the first `looked` places (0: it did not look at one) */
    size_t *known, looked, known_cap;
    /* As in TyPEnv */
    size_t err_shifts, nest;
} TyGlr;

/* Go on with the nodes next, which gets the space of the old ones */
static void ty_glr_advance(TyGlr *p, TyVec *next) {
    if (p->places == p->cap) {
        p->cap = p->cap ? p->cap * 2 : 64;
        p->begin = ty_realloc(p->begin, p->cap, sizeof *p->begin);
    }
    p->begin[p->places++] = p->nodes.len;
    for (size_t i = 0; i < next->len; i++) ty_vec_push(&p->nodes, next->p[i]);
    TyVec tmp = p->frontier;
    p->frontier = *next;
    *next = tmp;
}

static void **ty_glr_at(const TyGlr *p, size_t place, size_t *n) {
    *n = (place + 1 < p->places ? p->begin[place + 1] : p->nodes.len) - p->begin[place];
    return p->nodes.p + p->begin[place];
}

static void ty_glr_back(TyGlr *p, size_t place) {
    size_t n;
    void **nodes = ty_glr_at(p, place, &n);
    p->frontier.len = 0;
    for (size_t i = 0; i < n; i++) ty_vec_push(&p->frontier, nodes[i]);
    p->nodes.len = p->begin[place] + n;
    p->places = place + 1;
    if (p->looked > p->places) p->looked = p->places;
}

/* Whether a stack takes terminal kind at the place, as ty_glr_takes */
static int ty_glr_takes_at(TyGlr *p, size_t place, int kind, long *steps) {
    size_t n;
    void **nodes = ty_glr_at(p, place, &n);
    return ty_glr_takes(p->t, &p->w, nodes, n, kind, steps);
}

/* 1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0 */
static int ty_glr_bracket(const TyGlr *p, size_t place) {
    size_t n;
    int b = p->t->errors[p->t->state_error[((TyGNode *)ty_glr_at(p, place, &n)[0])->state]].bracket;
    return (b > 0) - (b < 0);
}

/* The last place where a stack takes the error symbol, and which is not within brackets that were closed since.
 * False if there is none. What is found is kept for the places that were looked at, so each is looked at
 * once. */
static bool ty_glr_error_place(TyGlr *p, size_t *place) {
    if (p->places > p->known_cap) {
        p->known_cap = p->cap;
        p->known = ty_realloc(p->known, p->known_cap, sizeof *p->known);
    }
    for (; p->looked < p->places; p->looked++) p->known[p->looked] = 0;
    size_t found = 1; /* 2 more than the place, 1 if there is none */
    size_t end = 0;   /* where the search ended */
    /* Those that were looked at are marked with SIZE_MAX until then */
    for (size_t i = p->places; i-- > 0;) {
        end = i;
        if (p->known[i]) {
            found = p->known[i];
            break;
        }
        p->known[i] = SIZE_MAX;
        long steps = TY_TRIAL_STEPS;
        if (ty_glr_takes_at(p, i, 1, &steps) == 1) {
            found = i + 2;
            break;
        }
        /* Past the brackets that end here */
        for (int closed = ty_glr_bracket(p, i) < 0 ? -1 : 0; closed < 0 && i > 0;) closed += ty_glr_bracket(p, --i);
    }
    for (size_t i = end; i < p->places; i++)
        if (p->known[i] == SIZE_MAX) p->known[i] = found;
    *place = found - 2;
    return found > 1;
}

/* Whether a stack takes the error symbol at the place, and then terminal kind, as ty_glr_takes */
static int ty_glr_takes_after_error(TyGlr *p, size_t place, int kind, long *steps) {
    if (--*steps < 0) return -1;
    size_t n;
    void **nodes = ty_glr_at(p, place, &n);
    TyVec all = {0}, next = {0};
    for (size_t i = 0; i < n; i++) ty_vec_push(&all, nodes[i]);
    TyGWalk *w = &p->w;
    TyPPos end = {0, 1, 1};
    uint64_t work = w->work, max = w->max;
    w->work = 0;
    w->max = (uint64_t)*steps;
    ty_glr_try(w);
    int takes = -1;
    if (ty_glr_reduce(p->t, w, &all, 1)) {
        ty_glr_shift(p->t, w, &all, 1, NULL, end, &next);
        takes = 0;
        if (next.len) takes = ty_glr_reduce(p->t, w, &next, kind) ? ty_glr_has(p->t, next.p, next.len, kind, true) : -1;
    }
    ty_glr_tried(w);
    *steps -= (long)w->work;
    w->work = work;
    w->max = max;
    free(all.p);
    free(next.p);
    return takes;
}

/* Where the parser goes on if the token ends what has the error, as ty_leave: the place, and whether the
 * error symbol comes first there. False if there is none. */
static bool ty_glr_leave_place(TyGlr *p, int kind, size_t *place, bool *error) {
    const TyParseTables *t = p->t;
    bool closes = t->brackets[kind] == -1, left = false;
    if (!closes && !t->recovers) return false;
    long steps = TY_TRIAL_STEPS;
    int closed = 0;
    for (size_t i = p->places; i-- > 0;) {
        *place = i;
        if (closed == 0 && closes) {
            int takes = ty_glr_takes_at(p, i, kind, &steps);
            *error = false;
            if (takes) return takes > 0;
        }
        if (closed == 0 && (closes || left) && i + 1 < p->places) {
            int takes = ty_glr_takes_after_error(p, i, kind, &steps);
            *error = true;
            if (takes) return takes > 0;
        }
        if (--steps < 0) return false;
        closed += ty_glr_bracket(p, i);
        if (closed > 0) {
            size_t n;
            const TyErrInfo *err = &t->errors[t->state_error[((TyGNode *)ty_glr_at(p, i, &n)[0])->state]];
            if (!t->recovers || err->bracket == kind || ty_in_category(t, err->inside, kind)) return false;
            closed = 0;
            left = true;
        }
    }
    return false;
}

/* Go back to the place, and shift the error symbol instead of what was read since and what is at last */
static void ty_glr_shift_error(TyGlr *p, size_t place, TyPLoc last, TyPSyntaxError *info, TyVec *next) {
    size_t n;
    TyPPos start = last.start;
    if (place + 1 < p->places) start = ((TyGNode *)ty_glr_at(p, place + 1, &n)[0])->edges->leaf->loc.start;
    ty_glr_back(p, place);
    TyPToken *e = ty_alloc(p->w.a, sizeof *e);
    *e = (TyPToken){1, ty_box(p->w.a, &info, sizeof info), {start, last.end}, TY_STR("")};
    uint64_t work = p->w.work;
    p->w.max = UINT64_MAX;
    ty_glr_reduce(p->t, &p->w, &p->frontier, 1);
    p->w.work = work;
    ty_glr_shift(p->t, &p->w, &p->frontier, 1, e, e->loc.end, next);
    ty_glr_advance(p, next);
}

/* Go back to the last place that takes the error symbol, and shift it instead of what was read since and, if
 * it is discarded, the token. As ty_try_recover. *again: the token was not discarded. */
static bool ty_glr_recover(TyGlr *p, const TyPToken *tok, TyPSyntaxError *info, TyVec *next, bool *again) {
    const TyParseTables *t = p->t;
    /* Recovery just happened and this token still does not fit: discard it */
    bool discard = tok->kind != 1 && p->err_shifts == TY_ERR_SHIFTS;
    size_t place;
    if ((discard && tok->kind == 0) || !ty_glr_error_place(p, &place)) return false;
    int b = t->brackets[tok->kind];
    if (!discard) p->nest = 0;
    else if (b == 1) p->nest++;
    else if (b == -1 && p->nest) p->nest--;
    ty_glr_shift_error(p, place, tok->loc, info, next);
    p->err_shifts = TY_ERR_SHIFTS;
    *again = !discard && tok->kind != 1;
    return true;
}

static bool ty_glr_repair(TyGlr *p, bool keep, TyPTokens tokens, size_t *i, TyInsert *ins, size_t *nins, TyPSyntaxError *info, const TyPExterns *x) {
    TyStacks st;
    st.nodes = p->frontier;
    st.mark = 0;
    ty_glr_try(&p->w);
    bool ok = ty_apply_repair(p->t, keep, &p->w, &st, tokens, i, ins, nins, info, p->w.arena, x);
    ty_glr_tried(&p->w);
    return ok;
}

/* Parse with the GLR parser, and go on after errors as ty_go_on, up to max of them. limit: reductions per
 * token. (0: the default for both.) seen: see ty_glr_eval. Returns whether there is a value. */
static bool ty_glr_parse(const TyParseTables *t, int state, TyPArena *a, TySource *src, const TyPExterns *x, size_t max, uint64_t limit, size_t max_depth, void **value,
                         TyPErrors *errors, TySeen *seen) {
    if (!max) max = TY_MAX_ERRORS;
    if (!limit) limit = TY_GLR_LIMIT;
    TyPTokens tokens = ty_all_tokens(src);
    TyGlr p = {0};
    p.t = t;
    p.w.a = p.w.arena = a;
    TyVec next = {0}, errs = {0};
    ty_vec_push(&next, ty_glr_node(a, state, (TyPPos){0, 1, 1}, 0));
    ty_glr_advance(&p, &next);
    /* The next token to read, and symbols a repair inserts: offered before reading on */
    size_t i = 0;
    TyInsert ins[TY_REPAIR_COST];
    size_t nins = 0, iins = 0;
    uint64_t count = TY_GLR_TOKENS;
    /* There is no value at the end */
    bool lost = false, result = false;
    for (;;) {
        bool made = false, again;
        const TyPToken *tok;
        if (iins < nins) {
            TyInsert *s = &ins[iins++];
            tok = ty_box(a, &s->tok, sizeof s->tok);
            if (s->nt >= 0) {
                ty_glr_insert(t, &p.w, &p.frontier, s->nt, tok, tok->loc.end, &next);
                ty_glr_advance(&p, &next);
                continue;
            }
            made = lost;
        } else {
            tok = &tokens.items[i < tokens.len ? i : tokens.len - 1];
            i++;
        }
        int kind = tok->kind;
        if (kind == 1) {
            /* An error token from the lexer has already been diagnosed */
            TyPSyntaxError *info = ty_token_error(a, tok);
            ty_vec_push(&errs, info);
            if (errs.len >= max) break;
            if (!t->recovers || !ty_glr_recover(&p, tok, info, &next, &again)) {
                /* Leave it out */
                lost = true;
                p.err_shifts = TY_ERR_SHIFTS;
            }
            continue;
        }
        count++;
        p.w.max = limit <= UINT64_MAX / count ? limit * count : UINT64_MAX;
        size_t live = p.frontier.len;
        if (!ty_glr_reduce(t, &p.w, &p.frontier, kind)) {
            char tmp[32];
            snprintf(tmp, sizeof tmp, "%" PRIu64, p.w.max);
            ty_vec_push(&errs, ty_failure(a, tok->loc, ty_msg(a, "too ambiguous: gave up after {0} reductions", TY_ARGS(tyP_arena_strdup(a, tmp))), TY_STR("")));
            break;
        }
        if (kind == 0 && ty_glr_has(t, p.frontier.p, p.frontier.len, 0, false)) {
            size_t f = 0;
            while (!ty_glr_has(t, p.frontier.p + f, 1, 0, false)) f++;
            result = ty_glr_eval(t, a, x, ((TyGNode *)p.frontier.p[f])->edges, &errs, max, ty_max_depth(max_depth), value, seen) && !lost;
            break;
        }
        ty_glr_shift(t, &p.w, &p.frontier, kind, tok, tok->loc.end, &next);
        if (next.len) {
            for (size_t f = 0; made && f < next.len; f++)
                for (TyGEdge *e = ((TyGNode *)next.p[f])->edges; e; e = e->next) e->is_void = true;
            ty_glr_advance(&p, &next);
            if (p.err_shifts) p.err_shifts--;
            continue;
        }
        /* No stack takes the token. As in ty_go_on, right after an error this is not reported */
        TyPSyntaxError *error = p.err_shifts ? NULL : ty_glr_syntax_error(t, &p.w, &p.frontier, live, tok);
        p.frontier.len = live;
        if (error) ty_vec_push(&errs, error);
        if (errs.len >= max) break;
        if (t->repair && ty_glr_repair(&p, true, tokens, &i, ins, &nins, error, x)) {
            iins = 0;
            continue;
        }
        size_t place;
        bool to_error;
        if (p.err_shifts == TY_ERR_SHIFTS && p.nest == 0 && ty_glr_leave_place(&p, kind, &place, &to_error)) {
            /* What was dropped ends where the last symbol ends */
            TyPPos end = ((TyGNode *)p.frontier.p[0])->end;
            if (to_error) ty_glr_shift_error(&p, place, (TyPLoc){end, end}, errs.p[errs.len - 1], &next);
            else ty_glr_back(&p, place);
            i--;
            continue;
        }
        if (t->recovers && ty_glr_recover(&p, tok, errs.p[errs.len - 1], &next, &again)) {
            if (again) i--;
            continue;
        }
        lost = true;
        if (!ty_glr_repair(&p, false, tokens, &i, ins, &nins, NULL, x)) break;
        iins = 0;
    }
    if (errs.len) *errors = (TyPErrors){errs.len, ty_box(a, errs.p, errs.len * sizeof *errs.p)};
    free(errs.p);
    free(next.p);
    free(p.frontier.p);
    free(p.nodes.p);
    free(p.begin);
    free(p.known);
    free(p.w.queue);
    free(p.w.empty.p);
    free(p.w.out);
    free(p.w.made.p);
    tyP_arena_free(p.w.trial);
    return result;
}

static inline bool ty_glr_run(const TyParseTables *t, int state, TyPArena *a, TySource *src, const TyPExterns *x, size_t max, uint64_t limit, size_t max_depth,
                              void **value, TyPErrors *errors) {
    return ty_glr_parse(t, state, a, src, x, max, limit, max_depth, value, errors, NULL);
}

/* #if dialects */
/* ---------------- Other dialects ----------------
 *
 * After a syntax error the text is read with the tables of the other configurations of the features, the
 * nearest first, until one takes all of it. What that one uses and the chosen one does not have is why the
 * text is an error: see docs/DESIGN.md §7.7. Reading runs no actions and makes no values but those of
 * tokens. Every runtime does the same. */

/* Conditions are numbers, 0 for what is in every dialect */
typedef struct {
    /* The tables of each configuration, and the number of their states */
    const TyParseTables *const *tables;
    const uint32_t *states;
    const TyLexTables *const *lexers;
    size_t configs;
    /* What needs condition w at 2 * w ("": nothing to call it), then its text ("": something else is to blame) */
    const char *const *whens;
    /* holds[when * configs + config]: 1 if it holds */
    const uint8_t *holds;
    /* The condition of production p at 2 * p, then where it is in the grammar with those of its symbols */
    const uint16_t *prods;
    const uint16_t *terms;
    /* States of the lexer that accept a skip with a condition, and the condition */
    const uint32_t *skips;
    size_t nskips;
    /* The configurations to try for each: ntries for all */
    const uint8_t *tries;
    size_t ntries;
} TyDialects;

/* A place that needs a condition, by its number */
typedef struct {
    TyPLoc loc;
    size_t when;
} TyNote;

typedef struct {
    TyNote *p;
    size_t len, cap;
} TyNotes;

/* Add an element to a growable array (malloc) */
#define TY_ADD(v, ...)                                    \
    do {                                                  \
        if ((v).len == (v).cap) {                         \
            (v).cap = (v).cap ? 2 * (v).cap : 16;         \
            (v).p = ty_realloc((v).p, (v).cap, sizeof *(v).p); \
        }                                                 \
        (v).p[(v).len++] = __VA_ARGS__;                   \
    } while (0)

static bool ty_has(const TyDialects *d, size_t when, size_t config) { return when == 0 || d->holds[when * d->configs + config] != 0; }

/* What a lexer skips in a text, piece by piece */
typedef struct {
    const TyDialects *d;
    size_t chosen;
    TyLexer lx;
    /* The skips so far that the chosen dialect does not have (free the array) */
    TyNotes notes;
} TySkips;

/* A piece: one match, or all until the lexical context that it enters is left */
typedef struct {
    /* Where it starts and ends, and the first of its notes, which are the last ones */
    size_t start, end, notes;
} TySkip;

/* The next piece. False: there is none */
static bool ty_skips_next(TySkips *s, TySkip *p) {
    const TyDialects *d = s->d;
    TyLexer *lx = &s->lx;
    const TyLexTables *l = lx->t;
    bool open = false;
    //@if contexts
    /* How many lexical contexts there are around the piece, and around the last noted skip while its context lasts */
    size_t around = 0, noted = SIZE_MAX;
    //@end
    while (lx->pos.offset < lx->n) {
        TyPPos pos = lx->pos;
        //@if contexts
        size_t state = lx->start;
        //@else
        //@- size_t state = l->start;
        //@end
        int kind = 0;
        size_t last = ty_lex_far(lx, pos.offset, &kind);
        for (size_t i = pos.offset; i < last; i++) state = ty_lex_step(l, state, lx->data[i]);
        lx->pos = ty_advance(lx->data, pos, last > pos.offset ? last : pos.offset + 1);
        //@if contexts
        size_t depth = lx->stack ? lx->stack->depth : 0;
        if (kind >= l->special_from) {
            const int *special = l->special[kind - l->special_from];
            kind = special[0];
            if (!ty_step_context(lx, special[2], pos)) return false;
        }
        size_t inside = lx->stack ? lx->stack->depth : 0;
        //@end
        //@if kept
        bool skip = kind == 1 || kind >= l->kinds;
        //@else
        //@- bool skip = kind == 1;
        //@end
        if (!skip) {
            open = false;
            //@if contexts
            noted = SIZE_MAX;
            //@end
            continue;
        }
        if (!open) {
            open = true;
            *p = (TySkip){pos.offset, 0, s->notes.len};
            //@if contexts
            around = depth;
            //@end
        }
        size_t w = 0;
        for (size_t k = 0; k < d->nskips; k++)
            if (d->skips[2 * k] == state) w = d->skips[2 * k + 1];
        //@if contexts
        if (noted != SIZE_MAX) w = 0;
        //@end
        if (!ty_has(d, w, s->chosen)) {
            TY_ADD(s->notes, (TyNote){{pos, lx->pos}, w});
            //@if contexts
            noted = depth;
            //@end
        }
        //@if contexts
        if (noted != SIZE_MAX && inside <= noted) noted = SIZE_MAX;
        if (inside > around) continue;
        //@end
        p->end = lx->pos.offset;
        return true;
    }
    return false;
}

static TySource ty_source_of(const TyLexTables *l, TyPArena *a, const char *text, size_t len, const TyPExterns *x);

/* Note the skips of the text as another dialect that the chosen one does not have, unless it skips the same text */
static void ty_note_skips(const TyDialects *d, size_t chosen, size_t other, TyPArena *a, const char *text, size_t len, const TyPExterns *x, TyNotes *notes) {
    if (!d->nskips || d->lexers[chosen] == d->lexers[other]) return;
    TySkips theirs = {d, chosen, ty_source_of(d->lexers[other], a, text, len, x).lexer, {0}};
    TySkips mine = {d, chosen, ty_source_of(d->lexers[chosen], a, text, len, x).lexer, {0}};
    /* What the chosen dialect skips without a token between */
    size_t start = 0, end = 0;
    TySkip p, q;
    while (ty_skips_next(&theirs, &p)) {
        if (theirs.notes.len == p.notes) continue;
        while (end < p.end && ty_skips_next(&mine, &q)) {
            if (q.start != end) start = q.start;
            end = q.end;
        }
        if (start > p.start || end < p.end)
            for (size_t i = p.notes; i < theirs.notes.len; i++) TY_ADD(*notes, theirs.notes.p[i]);
    }
    free(theirs.notes.p);
    free(mine.notes.p);
}

static TySource ty_source_of(const TyLexTables *l, TyPArena *a, const char *text, size_t len, const TyPExterns *x) {
    //@if kept
    return ty_from_text(l, a, text, len, x, NULL);
    //@else
    //@- return ty_from_text(l, a, text, len, x);
    //@end
}

/* Whether the condition a is enough for b */
static bool ty_implies(const TyDialects *d, size_t a, size_t b) {
    for (size_t k = 0; k < d->configs; k++)
        if (ty_has(d, a, k) && !ty_has(d, b, k)) return false;
    return true;
}

/* Add a place that needs a condition, unless the chosen dialect has it. If something else that begins there needs one
 * too, only the stronger one counts, by the better name. */
static void ty_note(const TyDialects *d, size_t chosen, TyNotes *notes, TyPLoc at, size_t w) {
    if (ty_has(d, w, chosen)) return;
    for (size_t i = 0; i < notes->len; i++) {
        TyNote *n = &notes->p[i];
        if (n->loc.start.offset != at.start.offset) continue;
        bool enough = ty_implies(d, n->when, w), needed = ty_implies(d, w, n->when);
        if (needed && (!enough || d->whens[2 * w][0])) n->when = w;
        if (enough || needed) return;
    }
    TY_ADD(*notes, (TyNote){at, w});
}

/* #end */
/* #if lr-dialects */
/* A symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1; the tokens from first
 * to end that it stands for; and how many phrases were found up to its end */
typedef struct {
    int sym;
    size_t first, end, upto;
} TySpan;

/* A phrase of a production that the chosen dialect does not have */
typedef struct {
    size_t prod;
    TySpan span;
    /* The first of its parts, and the first phrase in it */
    size_t parts, from;
} TyPhrase;

/* A phrase that the chosen dialect does not have, with the token where it fails (TY_NO_TOKEN: its condition says
 * nothing) */
typedef struct {
    size_t phrase, at;
} TyFound;

typedef struct {
    TyFound *p;
    size_t len, cap;
} TyFounds;

#define TY_NO_TOKEN SIZE_MAX

typedef struct {
    int state;
    size_t below;
} TyBelow;

/* The text read as another dialect, against the tables of the chosen one. The arrays are of malloc */
typedef struct {
    const TyDialects *d;
    size_t chosen;
    const TyParseTables *t;
    struct {
        TyPToken *p;
        size_t len, cap;
    } tokens;
    /* Inner ones and those further left first */
    struct {
        TyPhrase *p;
        size_t len, cap;
    } phrases;
    struct {
        TySpan *p;
        size_t len, cap;
    } parts;
    /* The symbols on the stack of the other dialect */
    struct {
        TySpan *p;
        size_t len, cap;
    } symbols;
    /* Stacks of states: each state with the index of the one below it, the bottom with its own */
    struct {
        TyBelow *p;
        size_t len, cap;
    } stacks;
    /* For the nonterminals up to its length, a state that can go on after it, plus 1, or -1 if there is none (0: not
     * known yet). What a phrase can be does not depend on the state */
    struct {
        int *p;
        size_t len, cap;
    } starts;
    /* Of each phrase: 1 once it was explained, 2 with a token */
    unsigned char *explained;
    /* How many parts were read */
    size_t reads;
} TyReading;

/* The work that explaining takes: each phrase is explained once, and at most this many times part of the text is read */
#define TY_MAX_READS 1000

static int ty_start_of(TyReading *r, int nt) {
    while (r->starts.len <= (size_t)nt) TY_ADD(r->starts, 0);
    if (!r->starts.p[nt]) {
        size_t s = 0;
        while (s < r->d->states[r->chosen] && ty_goto_opt(r->t, (int)s, nt) < 0) s++;
        r->starts.p[nt] = s < r->d->states[r->chosen] ? (int)s + 1 : -1;
    }
    return r->starts.p[nt];
}

static TyPLoc ty_span_loc(const TyReading *r, TySpan s) {
    TyPPos start = r->tokens.p[s.first].loc.start;
    return (TyPLoc){start, s.end > s.first ? r->tokens.p[s.end - 1].loc.end : start};
}

/* The stack after a reduction: by the code, if there is one (any) and it is that of a reduction, else by the
 * production that the state reduces by most often (what follows a phrase may not be possible where it is read here).
 * False if there is none, or not on this stack. */
static bool ty_reduced(TyReading *r, size_t *top, bool any, int32_t code) {
    const TyParseTables *t = r->t;
    int state = r->stacks.p[*top].state;
    for (int k = 0; !any || code > -2; k++) {
        if (k == t->num_terms) return false;
        any = ty_action(t, state, k, &code);
        if (any && code <= -2) code = -(int32_t)t->act_default[state] - 2;
    }
    const TyProd *p = &t->prods[-code - 2];
    for (int i = 0; i < p->n; i++) {
        if (*top == 0) return false;
        *top = r->stacks.p[*top].below;
    }
    int to = ty_goto_opt(t, r->stacks.p[*top].state, p->lhs);
    if (to < 0) return false;
    TY_ADD(r->stacks, (TyBelow){to, *top});
    *top = r->stacks.len - 1;
    return true;
}

/* The stack after the symbol; false if it does not fit. next: the terminal that causes the reductions before a
 * nonterminal */
static bool ty_take(TyReading *r, size_t *top, int sym, int next) {
    for (int steps = 0; steps < TY_TRIAL_STEPS; steps++) {
        int state = r->stacks.p[*top].state, to = -1;
        int32_t code = 0;
        bool any = ty_action(r->t, state, next, &code);
        if (sym < 0) to = ty_goto_opt(r->t, state, -sym - 1);
        else if (!any) return false;
        else if (code == -1) return true;
        else to = code;
        if (to >= 0) {
            TY_ADD(r->stacks, (TyBelow){to, *top});
            *top = r->stacks.len - 1;
            return true;
        }
        if (!ty_reduced(r, top, any, code)) return false;
    }
    return false;
}

/* Whether what is on the stack is a phrase that leads to the state goal */
static bool ty_ends(TyReading *r, size_t top, int goal, int next) {
    for (int steps = 0; steps < TY_TRIAL_STEPS; steps++) {
        TyBelow s = r->stacks.p[top];
        if (s.state == goal && s.below == 0 && top != 0) return true;
        int32_t code = 0;
        bool any = ty_action(r->t, s.state, next, &code);
        if (!ty_reduced(r, &top, any, code)) return false;
    }
    return false;
}

/* Read the tokens of the span as the chosen dialect does, from the state, up to goal (-1: the whole text). Where that
 * fails, a phrase of the other dialect is why, which counts as read then. Adds these to found, each with the token.
 * from: the first phrase in the span */
static void ty_read_span(TyReading *r, int state, int goal, TySpan span, size_t from, TyFounds *found) {
    if (++r->reads > TY_MAX_READS) return;
    r->stacks.len = 0;
    TY_ADD(r->stacks, (TyBelow){state, 0});
    /* The stack before each token */
    size_t *before = ty_realloc(NULL, span.end - span.first + 1, sizeof *before), i = span.first;
    before[0] = 0;
    for (size_t n = 0; n < TY_MAX_ERRORS; n++) {
        while (i < span.end) {
            size_t top = before[i - span.first];
            if (!ty_take(r, &top, r->tokens.p[i].kind, r->tokens.p[i].kind)) break;
            before[++i - span.first] = top;
        }
        int kind = r->tokens.p[i].kind;
        size_t top = before[i - span.first], k = from;
        if (i == span.end && (goal < 0 ? ty_take(r, &top, 0, 0) : ty_ends(r, top, goal, kind))) break;
        /* The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token that it
         * does not have must be in the phrase */
        bool unknown = i < span.end && !ty_has(r->d, r->d->terms[kind], r->chosen);
        for (; k < span.upto; k++) {
            TySpan p = r->phrases.p[k].span;
            if (p.first > i || p.end < i || (p.end == i && unknown)) continue;
            top = before[p.first - span.first];
            if (ty_take(r, &top, p.sym, r->tokens.p[p.first].kind)) break;
        }
        if (k == span.upto) break; /* only precedences differ */
        TY_ADD(*found, (TyFound){k, i});
        from = k + 1;
        i = r->phrases.p[k].span.end;
        before[i - span.first] = top;
    }
    free(before);
}

/* Add what the chosen dialect does not have to notes, at most TY_MAX_ERRORS */
static void ty_reasons(TyReading *r, int state, TyNotes *notes) {
    /* The first one last */
    TyFounds todo = {0}, inner = {0};
    r->explained = ty_realloc(NULL, r->phrases.len + 1, 1);
    memset(r->explained, 0, r->phrases.len + 1);
    ty_read_span(r, state, -1, (TySpan){0, 0, r->tokens.len - 1, r->phrases.len}, 0, &inner);
    for (;;) {
        while (inner.len) TY_ADD(todo, inner.p[--inner.len]);
        if (!todo.len || notes->len >= TY_MAX_ERRORS) break;
        TyFound f = todo.p[--todo.len];
        /* (One that contains it may have it too) */
        unsigned char how = f.at == TY_NO_TOKEN ? 1 : 2;
        if (r->explained[f.phrase] >= how) continue;
        r->explained[f.phrase] = how;
        TyPhrase p = r->phrases.p[f.phrase];
        if (f.at != TY_NO_TOKEN)
            ty_note(r->d, r->chosen, notes, p.span.first <= f.at && f.at < p.span.end ? r->tokens.p[f.at].loc : ty_span_loc(r, p.span), r->d->prods[2 * p.prod]);
        size_t from = p.from;
        for (int i = 0; i < r->d->tables[r->chosen]->prods[p.prod].n; i++) {
            TySpan part = r->parts.p[p.parts + (size_t)i];
            if (part.sym >= 0) {
                ty_note(r->d, r->chosen, notes, ty_span_loc(r, part), r->d->terms[part.sym]);
            } else {
                int s = ty_start_of(r, -part.sym - 1) - 1;
                if (s >= 0) {
                    ty_read_span(r, s, ty_goto_opt(r->t, s, -part.sym - 1), part, from, &inner);
                } else {
                    /* The chosen dialect does not have the nonterminal at all. So its productions are not what is missing,
                     * but for the one with the token */
                    bool in = f.at != TY_NO_TOKEN && part.first <= f.at && f.at < part.end;
                    TY_ADD(inner, (TyFound){part.upto - 1, in ? f.at : TY_NO_TOKEN});
                }
            }
            from = part.upto;
        }
    }
    free(todo.p);
    free(inner.p);
}

static TyReading ty_reading_new(const TyDialects *d, size_t chosen) {
    TyReading r;
    memset(&r, 0, sizeof r);
    r.d = d;
    r.chosen = chosen;
    r.t = d->tables[chosen];
    return r;
}

static void ty_reading_free(TyReading *r) {
    free(r->tokens.p);
    free(r->phrases.p);
    free(r->parts.p);
    free(r->symbols.p);
    free(r->stacks.p);
    free(r->starts.p);
    free(r->explained);
}

/* The other dialect reads the last token, as this terminal */
static void ty_reading_shift(TyReading *r, int kind) {
    TySpan span = {kind, r->tokens.len - 1, r->tokens.len, r->phrases.len};
    TY_ADD(r->symbols, span);
}

/* The other dialect reads the last symbols by the production, before the token at */
static void ty_reading_reduce(TyReading *r, int prod, const TyProd *p, size_t at) {
    size_t base = r->symbols.len - (size_t)p->n;
    TySpan span = {-p->lhs - 1, p->n ? r->symbols.p[base].first : at, at, r->phrases.len};
    if (!ty_has(r->d, r->d->prods[2 * prod + 1], r->chosen)) {
        span.upto++;
        TY_ADD(r->phrases, (TyPhrase){(size_t)prod, span, r->parts.len, base ? r->symbols.p[base - 1].upto : 0});
        for (size_t i = base; i < r->symbols.len; i++) TY_ADD(r->parts, r->symbols.p[i]);
    }
    r->symbols.len = base;
    TY_ADD(r->symbols, span);
}

//@fx
/* Read the text as the dialect other from the start state, and note what the chosen one does not have. False if
 * it is an error there too. The actions run, since what a token is may depend on their effects, and an error of one is an
 * error. */
static bool ty_try(const TyDialects *d, size_t chosen, size_t other, int state, TyPArena *a, const char *text, size_t len, const TyPExterns *x, TyNotes *notes, size_t max_depth, TyStates states) {
    const TyParseTables *t = d->tables[other];
    const TyLexTables *l = d->lexers[other];
    TyReading r = ty_reading_new(d, chosen);
    TySource src = ty_source_of(l, a, text, len, x);
    bool ok = false;
    TyPCheckpoint cp = tyP_with_max_depth(ty_start(t, state, a, x, states), max_depth);
    for (;; cp = tyP_resume(cp)) {
        while (cp.kind == TYP_INPUT_NEEDED) {
            TyPToken tok;
            ty_lex_next(&src.lexer, &tok, false);
            if (tok.kind == 1) goto done;
            TY_ADD(r.tokens, tok);
            cp = ty_offer(cp.env, tok);
        }
        if (cp.kind == TYP_SHIFTING) {
            int kind = cp.env->read - 1;
            r.tokens.p[r.tokens.len - 1].kind = kind;
            ty_reading_shift(&r, kind);
        } else if (cp.kind == TYP_ABOUT_TO_REDUCE) {
            ty_reading_reduce(&r, cp.production, &t->prods[cp.production], r.tokens.len - (cp.env->lookahead != NULL));
        } else {
            ok = cp.kind == TYP_ACCEPTED;
            break;
        }
    }
done:
    if (ok) {
        ty_reasons(&r, state, notes);
        ty_note_skips(d, chosen, other, a, text, len, x, notes);
    }
    ty_reading_free(&r);
    return ok;
}

//@plain
//- /* Read the text as the dialect other from the start state, and note what the chosen one does not have. False if
//-  * it is an error there too. */
//- static bool ty_try(const TyDialects *d, size_t chosen, size_t other, int state, TyPArena *a, const char *text, size_t len, const TyPExterns *x, TyNotes *notes) {
//-     const TyParseTables *t = d->tables[other];
//-     const TyLexTables *l = d->lexers[other];
//-     TyReading r = ty_reading_new(d, chosen);
//-     TySource src = ty_source_of(l, a, text, len, x);
//-     bool ok = false;
//-     struct {
//-         int *p;
//-         size_t len, cap;
//-     } stack = {0};
//-     TY_ADD(stack, state);
//-     for (;;) {
//-         TyPToken tok;
//-         ty_lex_next(&src.lexer, &tok, false);
//-         if (tok.kind == 1) break;
//-         size_t at = r.tokens.len;
//-         TY_ADD(r.tokens, tok);
//-         int32_t code;
//-         while ((ok = ty_action(t, stack.p[stack.len - 1], tok.kind, &code)) && code <= -2) {
//-             const TyProd *prod = &t->prods[-code - 2];
//-             ty_reading_reduce(&r, -code - 2, prod, at);
//-             stack.len -= (size_t)prod->n;
//-             int to = ty_goto(t, stack.p[stack.len - 1], prod->lhs);
//-             TY_ADD(stack, to);
//-         }
//-         if (!ok || code == -1) break;
//-         TY_ADD(stack, code);
//-         ty_reading_shift(&r, tok.kind);
//-         ok = false;
//-     }
//-     if (ok) {
//-         ty_reasons(&r, state, notes);
//-         ty_note_skips(d, chosen, other, a, text, len, x, notes);
//-     }
//-     ty_reading_free(&r);
//-     free(stack.p);
//-     return ok;
//- }
//@end

/* #end */
/* #if glr-dialects */
/* A TySeen that notes what the chosen dialect does not have */
typedef struct {
    TySeen seen;
    const TyDialects *d;
    size_t chosen;
    TyNotes *notes;
} TyNoting;

static void ty_noting_see(TySeen *seen, bool token, int i, TyPLoc loc) {
    TyNoting *s = (TyNoting *)(void *)seen;
    if (s->notes->len < TY_MAX_ERRORS) ty_note(s->d, s->chosen, s->notes, loc, token ? s->d->terms[i] : s->d->prods[2 * i]);
}

/* Read the text as the dialect other from the start state, and note what the chosen one does not have. False if
 * it is an error there too. The actions do run: which reading is the best is known only then. */
static bool ty_try(const TyDialects *d, size_t chosen, size_t other, int state, TyPArena *a, const char *text, size_t len, const TyPExterns *x, TyNotes *notes,
                   uint64_t limit, size_t max_depth) {
    TyNoting seen = {{ty_noting_see}, d, chosen, notes};
    void *value = NULL;
    TyPErrors errors = {0};
    TySource src = ty_source_of(d->lexers[other], a, text, len, x);
    ty_glr_parse(d->tables[other], state, a, &src, x, 1, limit, max_depth, &value, &errors, &seen.seen);
    if (errors.len) return false;
    ty_note_skips(d, chosen, other, a, text, len, x, notes);
    return true;
}

/* #end */
/* #if dialects */
/* Add an error to those in the order of the text, after those at the same place */
static void ty_insert_error(TyPErrors *es, TyPSyntaxError *e) {
    size_t i = es->len++;
    for (; i > 0 && es->items[i - 1]->loc.start.offset > e->loc.start.offset; i--) es->items[i] = es->items[i - 1];
    es->items[i] = e;
}

/* What the parse functions pass on */
typedef struct {
    int state;
    TyPArena *a;
    const char *text;
    size_t len;
    const TyPExterns *x;
    size_t max, max_depth;
    /* #end */
    /* #if glr-dialects */
    uint64_t limit;
    /* #end */
    /* #if dialects */
    //@if kept
    TyPSkippedList *skipped;
    //@end
    //@fx
    TyStates states;
    //@end
} TyTextParse;

/* Parse the text as the dialect */
static TyPParseError ty_parse_as(const TyTextParse *p, const TyDialects *d, size_t config, void **value) {
    TyPParseError r = {0};
    //@if kept
    TySource src = ty_from_text(d->lexers[config], p->a, p->text, p->len, p->x, p->skipped);
    //@else
    //@- TySource src = ty_from_text(d->lexers[config], p->a, p->text, p->len, p->x);
    //@end
    /* #end */
    /* #if glr-dialects */
    r.has_value = ty_glr_run(d->tables[config], p->state, p->a, &src, p->x, p->max, p->limit, p->max_depth, value, &r.errors);
    /* #end */
    /* #if lr-dialects */
    //@fx
    r.has_value = ty_run(d->tables[config], p->state, p->a, &src, p->x, p->max, p->max_depth, value, &r.errors, p->states);
    //@plain
    //- r.has_value = ty_run(d->tables[config], p->state, p->a, &src, p->x, p->max, p->max_depth, value, &r.errors);
    //@end
    /* #end */
    /* #if dialects */
    return r;
}

/* Parse the text as the chosen dialect. If it is of another one, the errors say so, or with a level it is parsed as
 * that, and the reports of that level are in the diagnostics. Returns what is wrong. */
static TyPParseError ty_run_dialects(const TyTextParse *p, const TyDialects *d, size_t chosen, TyPLevel lenient, void **value) {
    TyPArena *a = p->a;
    TyPParseError r = ty_parse_as(p, d, chosen, value);
    /* (An error that an action made has no found) */
    size_t made = 0;
    for (size_t i = 0; i < r.errors.len; i++) made += r.errors.items[i]->found.len == 0;
    if (made == r.errors.len) return r;
    TyNotes notes = {0};
    /* The first dialect that takes the text with reasons, else the first (only precedences may differ) */
    size_t other = SIZE_MAX;
    for (size_t k = 0; k < d->ntries && !notes.len; k++) {
        size_t next = d->tries[chosen * d->ntries + k];
        TyPArena *s = ty_scratch_open(a);
        bool ok;
        /* #end */
        /* #if glr-dialects */
        ok = ty_try(d, chosen, next, p->state, s, p->text, p->len, p->x, &notes, p->limit, p->max_depth);
        /* #end */
        /* #if lr-dialects */
        //@fx
        ok = ty_try(d, chosen, next, p->state, s, p->text, p->len, p->x, &notes, p->max_depth, p->states);
        //@plain
        //- ok = ty_try(d, chosen, next, p->state, s, p->text, p->len, p->x, &notes);
        //@end
        /* #end */
        /* #if dialects */
        ty_scratch_close(a, s);
        if (!ok) notes.len = 0;
        if (ok && (other == SIZE_MAX || notes.len)) other = next;
    }
    if (other == SIZE_MAX || (!notes.len && lenient == TYP_LEVEL_DEFAULT)) {
        free(notes.p);
        return r;
    }
    TyPErrors why = {0, ty_alloc_n(a, ty_sum(notes.len, r.errors.len), sizeof *why.items)};
    for (size_t i = 0; i < notes.len; i++) {
        const char *const *w = d->whens + 2 * notes.p[i].when;
        tyP_str when = ty_name(a, w[1]);
        tyP_str message = w[0][0] ? ty_msg(a, "{0} requires {1}", TY_ARGS(ty_name(a, w[0]), when)) : ty_msg(a, "requires {0}", TY_ARGS(when));
        ty_insert_error(&why, ty_failure(a, notes.p[i].loc, message, TY_STR("")));
    }
    /* (If it is not known why, the errors tell where) */
    for (size_t i = 0; !notes.len && i < r.errors.len; i++)
        if (r.errors.items[i]->found.len) ty_insert_error(&why, r.errors.items[i]);
    free(notes.p);
    if (why.len > TY_MAX_ERRORS) why.len = TY_MAX_ERRORS;
    if (lenient == TYP_LEVEL_DEFAULT) {
        for (size_t i = 0; i < r.errors.len; i++)
            if (r.errors.items[i]->found.len == 0) ty_insert_error(&why, r.errors.items[i]);
        size_t max = p->max ? p->max : TY_MAX_ERRORS;
        if (why.len > max) why.len = max;
        r.errors = why;
        return r;
    }
    TyReporter rep = {a, NULL, NULL, NULL, NULL, 0, 0};
    TyCtx cx = TY_CTX(a, p->x, ty_no_loc, &rep);
    if (lenient != TYP_LEVEL_NONE)
        for (size_t i = 0; i < why.len; i++) ty_report_add(&cx, lenient, NULL, ty_said(a, why.items[i]), why.items[i]->loc);
    r = ty_parse_as(p, d, other, value);
    r.diagnostics = (TyPReports){rep.len, rep.items};
    return r;
}

/* The reports of both */
static TyPReports ty_reports_join(TyPArena *a, TyPReports p, TyPReports q) {
    if (!p.len) return q;
    TyPReport *items = ty_alloc_n(a, ty_sum(p.len, q.len), sizeof *items);
    memcpy(items, p.items, p.len * sizeof *items);
    if (q.len) memcpy(items + p.len, q.items, q.len * sizeof *items);
    return (TyPReports){p.len + q.len, items};
}

/* #end */
/* ---------------- Actions for EBNF expansions ---------------- */

/* A list under construction: a reversed linked list, NULL when empty. It is the value itself (not a
 * pointer to one, as values of other types are). */
typedef struct TyBuilder {
    void *head;
    const struct TyBuilder *tail;
    size_t len;
} TyBuilder;

static bool ty_m_null(TyCtx *cx, void **v, const TyPLoc *l, const TyPLoc *loc, void **out) {
    (void)cx, (void)v, (void)l, (void)loc;
    *out = NULL;
    return true;
}

static bool ty_m_single(TyCtx *cx, void **v, const TyPLoc *l, const TyPLoc *loc, void **out) {
    (void)l, (void)loc;
    TyBuilder *c = ty_alloc(cx->arena, sizeof *c);
    *c = (TyBuilder){v[0], NULL, 1};
    *out = c;
    return true;
}

static inline bool ty_m_cons_(TyCtx *cx, void **v, int li, int ei, void **out) {
    const TyBuilder *t = v[li];
    TyBuilder *c = ty_alloc(cx->arena, sizeof *c);
    *c = (TyBuilder){v[ei], t, t ? t->len + 1 : 1};
    *out = c;
    return true;
}

/* ---------------- S-expressions (canonical form for cross-language tests) ---------------- */

static void ty_sexp_str(TyBuf *b, tyP_str s) {
    ty_buf_str(b, "\"");
    for (const unsigned char *p = (const unsigned char *)s.ptr, *end = p + s.len; p < end; p++) {
        char tmp[16];
        if (*p == '"') ty_buf_str(b, "\\\"");
        else if (*p == '\\') ty_buf_str(b, "\\\\");
        else if (*p == '\n') ty_buf_str(b, "\\n");
        else if (*p == '\t') ty_buf_str(b, "\\t");
        else if (*p == '\r') ty_buf_str(b, "\\r");
        else if (*p < 0x20 || *p == 0x7f) {
            snprintf(tmp, sizeof tmp, "\\u{%x}", *p);
            ty_buf_str(b, tmp);
        } else ty_buf_add(b, (const char *)p, 1);
    }
    ty_buf_str(b, "\"");
}

/* Format a float like Python's repr (shortest round-trip digits). */
static void ty_sexp_float(TyBuf *b, double f) {
    if (isnan(f) || isinf(f)) {
        ty_buf_str(b, isnan(f) ? "nan" : f > 0 ? "inf" : "-inf");
        return;
    }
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
    if (neg) ty_buf_str(b, "-");
    if (exp < -4 || exp >= 16) {
        ty_buf_add(b, digits, 1);
        if (nd > 1) {
            ty_buf_str(b, ".");
            ty_buf_str(b, digits + 1);
        }
        char es[16];
        snprintf(es, sizeof es, "e%c%02d", exp < 0 ? '-' : '+', exp < 0 ? -exp : exp);
        ty_buf_str(b, es);
    } else if (exp < 0) {
        ty_buf_str(b, "0.");
        for (int i = 0; i < -exp - 1; i++) ty_buf_str(b, "0");
        ty_buf_str(b, digits);
    } else if ((int)nd <= exp + 1) {
        ty_buf_str(b, digits);
        for (int i = 0; i < exp + 1 - (int)nd; i++) ty_buf_str(b, "0");
        ty_buf_str(b, ".0");
    } else {
        ty_buf_add(b, digits, (size_t)exp + 1);
        ty_buf_str(b, ".");
        ty_buf_str(b, digits + exp + 1);
    }
}

static void ty_sexp_int(TyBuf *b, int64_t n) { ty_buf_text(b, ty_string_of_int(b->a, n)); }

static void ty_sexp_bool(TyBuf *b, bool v) { ty_buf_str(b, v ? "true" : "false"); }

static void ty_sexp_unit(TyBuf *b, char u) {
    (void)u;
    ty_buf_str(b, "()");
}

static void ty_sexp_loc(TyBuf *b, TyPLoc l) {
    char tmp[128];
    snprintf(tmp, sizeof tmp, "@%zu:%zu-%zu:%zu", l.start.line, l.start.col, l.end.line, l.end.col);
    ty_buf_str(b, tmp);
}

static void ty_sexp_error(TyBuf *b, const TyPSyntaxError *e) {
    ty_buf_str(b, "{SyntaxError :loc ");
    ty_sexp_loc(b, e->loc);
    ty_buf_str(b, " :message ");
    ty_sexp_str(b, e->message);
    ty_buf_str(b, " :expected [");
    for (size_t i = 0; i < e->expected.len; i++) {
        if (i) ty_buf_str(b, " ");
        ty_sexp_str(b, e->expected.items[i]);
    }
    ty_buf_str(b, "] :found ");
    ty_sexp_str(b, e->found);
    ty_buf_str(b, "}");
}

const char *tyP_sexp_syntax_error(TyPArena *a, const TyPSyntaxError *e) {
    TyBuf b = {a, 0, 0, 0};
    ty_sexp_error(&b, e);
    return ty_buf_done(&b).ptr;
}

/* ------------------------------------------------------------------------
 * end of polypact runtime
 * ------------------------------------------------------------------------ */
