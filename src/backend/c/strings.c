/* ---------------- Functions on strings ---------------- */
/* Only in parsers whose spec uses them. Positions count characters. */

static int64_t ty_str_len(tyP_str s) {
    const unsigned char *p = (const unsigned char *)s.ptr;
    int64_t n = 0;
    if (s.len)
        for (const unsigned char *end = p + s.len; p < end; n++) ty_utf8_next(&p, end);
    return n;
}

/* The bytes from..to of s, as a string of its own */
static tyP_str ty_bytes(TyPArena *a, tyP_str s, size_t from, size_t to) {
    return from < to ? tyP_arena_strndup(a, s.ptr + from, to - from) : TY_STR("");
}

/* The characters from..to; negative positions count from the end, and those outside are the nearest
   ones inside */
static tyP_str ty_slice(TyPArena *a, tyP_str s, int64_t from, int64_t to) {
    if (from < 0 || to < 0) {
        int64_t n = ty_str_len(s);
        if (from < 0) from = from + n < 0 ? 0 : from + n;
        if (to < 0) to = to + n < 0 ? 0 : to + n;
    }
    if (from >= to || !s.len) return TY_STR("");
    const unsigned char *start = (const unsigned char *)s.ptr, *p = start, *end = p + s.len;
    int64_t k = 0;
    for (; k < from && p < end; k++) ty_utf8_next(&p, end);
    size_t lo = (size_t)(p - start);
    for (; k < to && p < end; k++) ty_utf8_next(&p, end);
    return ty_bytes(a, s, lo, (size_t)(p - start));
}

static bool ty_has_at(tyP_str s, size_t i, tyP_str t) {
    return t.len <= s.len - i && (!t.len || memcmp(s.ptr + i, t.ptr, t.len) == 0);
}

/* Where t is in s, from i on, or SIZE_MAX */
static size_t ty_find(tyP_str s, tyP_str t, size_t i) {
    for (; t.len <= s.len - i; i++) {
        if (ty_has_at(s, i, t)) return i;
        const char *p = memchr(s.ptr + i + 1, t.ptr[0], s.len - i - 1);
        if (!p) break;
        i = (size_t)(p - s.ptr) - 1;
    }
    return SIZE_MAX;
}

static bool ty_contains(tyP_str s, tyP_str t) { return ty_find(s, t, 0) != SIZE_MAX; }

static bool ty_starts_with(tyP_str s, tyP_str t) { return ty_has_at(s, 0, t); }

static bool ty_ends_with(tyP_str s, tyP_str t) { return t.len <= s.len && ty_has_at(s, s.len - t.len, t); }

static TyPList_str ty_split(TyPArena *a, tyP_str s, tyP_str sep) {
    size_t n = 1, i = 0;
    if (sep.len)
        for (size_t j = 0; (j = ty_find(s, sep, j)) != SIZE_MAX; j += sep.len) n++;
    tyP_str *items = ty_alloc_n(a, n, sizeof *items);
    for (size_t k = 0; k < n; k++) {
        size_t j = k + 1 < n ? ty_find(s, sep, i) : s.len;
        items[k] = ty_bytes(a, s, i, j);
        i = j + sep.len;
    }
    return (TyPList_str){n, items};
}

static tyP_str ty_join(TyPArena *a, TyPList_str xs, tyP_str sep) {
    TyBuf b = {a, 0, 0, 0};
    for (size_t i = 0; i < xs.len; i++) {
        if (i) ty_buf_text(&b, sep);
        ty_buf_text(&b, xs.items[i]);
    }
    return ty_buf_done(&b);
}

static tyP_str ty_replace(TyPArena *a, tyP_str s, tyP_str from, tyP_str to) {
    if (!from.len) return s;
    TyBuf b = {a, 0, 0, 0};
    size_t i = 0;
    for (size_t j; (j = ty_find(s, from, i)) != SIZE_MAX; i = j + from.len) {
        ty_buf_add(&b, s.ptr + i, j - i);
        ty_buf_text(&b, to);
    }
    if (!i) return s;
    ty_buf_add(&b, s.ptr + i, s.len - i);
    return ty_buf_done(&b);
}

static bool ty_is_space(char c) { return c == ' ' || (c >= '\t' && c <= '\r'); }

static tyP_str ty_trimmed(TyPArena *a, tyP_str s, bool start, bool end) {
    size_t i = 0, j = s.len;
    while (start && i < j && ty_is_space(s.ptr[i])) i++;
    while (end && i < j && ty_is_space(s.ptr[j - 1])) j--;
    return j - i == s.len ? s : ty_bytes(a, s, i, j);
}

static tyP_str ty_trim(TyPArena *a, tyP_str s) { return ty_trimmed(a, s, true, true); }
static tyP_str ty_trim_start(TyPArena *a, tyP_str s) { return ty_trimmed(a, s, true, false); }
static tyP_str ty_trim_end(TyPArena *a, tyP_str s) { return ty_trimmed(a, s, false, true); }

/* s with the ASCII letters from..from+25 in the other case */
static tyP_str ty_recase(TyPArena *a, tyP_str s, char from) {
    if (!s.len) return s;
    char *p = ty_alloc_str(a, ty_sum(s.len, 1));
    for (size_t i = 0; i < s.len; i++) p[i] = s.ptr[i] >= from && s.ptr[i] <= from + 25 ? (char)(s.ptr[i] ^ 0x20) : s.ptr[i];
    p[s.len] = 0;
    return (tyP_str){p, s.len};
}

static tyP_str ty_to_lower(TyPArena *a, tyP_str s) { return ty_recase(a, s, 'A'); }
static tyP_str ty_to_upper(TyPArena *a, tyP_str s) { return ty_recase(a, s, 'a'); }

static tyP_str ty_float_to_string(TyPArena *a, double f) { return tyP_str_of(ty_sexp_float(a, f)); }

/* The value of a letter or digit as a digit, or 99 */
static int ty_digit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'z') return c - 'a' + 10;
    if (c >= 'A' && c <= 'Z') return c - 'A' + 10;
    return 99;
}

/* An error about s: what, and s quoted */
static bool ty_bad_text(TyCtx *cx, const char *what, tyP_str s, TyPLoc loc) {
    TyBuf b = {cx->arena, 0, 0, 0};
    ty_buf_str(&b, what);
    ty_buf_text(&b, ty_py_repr(cx->arena, s));
    return ty_fail(cx, ty_buf_done(&b), loc);
}

static bool ty_int_of_base(TyCtx *cx, tyP_str s, int64_t base, TyPLoc loc, int64_t *out) {
    if (base < 2 || base > 36) {
        TyBuf b = {cx->arena, 0, 0, 0};
        ty_buf_str(&b, "parse_int: the base ");
        ty_buf_text(&b, ty_string_of_int(cx->arena, base));
        ty_buf_str(&b, " is not between 2 and 36");
        return ty_fail(cx, ty_buf_done(&b), loc);
    }
    bool neg = s.len && s.ptr[0] == '-', over = false;
    uint64_t v = 0, most = (uint64_t)INT64_MAX + neg;
    for (size_t i = neg; i < s.len; i++) {
        uint64_t d = (uint64_t)ty_digit(s.ptr[i]);
        if (d >= (uint64_t)base) return ty_bad_text(cx, "parse_int: invalid integer ", s, loc);
        if (over || v > (most - d) / (uint64_t)base) over = true;
        else v = v * (uint64_t)base + d;
    }
    if (s.len == (size_t)neg) return ty_bad_text(cx, "parse_int: invalid integer ", s, loc);
    if (over) return ty_bad_text(cx, "parse_int: integer out of range ", s, loc);
    *out = neg ? (int64_t)(0 - v) : (int64_t)v;
    return true;
}

/* The number nearest to m * 2^e (and a bit more if `more`, with m >= 2^58), to even if there are two */
static double ty_scaled(uint64_t m, int64_t e, bool more) {
    int64_t bits = 0;
    while (bits < 64 && m >> bits) bits++;
    int64_t top = e + bits - 1;
    /* The bits that a number of this size has */
    int64_t keep = top >= -1022 ? 53 : top + 1075;
    if (!m || keep < 0) return 0;
    if (top > 1023) return HUGE_VAL;
    int64_t drop = bits - keep;
    uint64_t q = drop > 0 ? m >> drop : m << -drop;
    if (drop > 0) {
        uint64_t rest = m & (((uint64_t)1 << drop) - 1), half = (uint64_t)1 << (drop - 1);
        if (rest > half || (rest == half && (more || (q & 1)))) q++;
    }
    /* (A carry goes into the exponent) */
    q += (uint64_t)(top + 1022 > 0 ? top + 1022 : 0) << 52;
    double f;
    memcpy(&f, &q, sizeof f);
    return f;
}

static bool ty_is_at(tyP_str s, size_t i, char c) { return i < s.len && s.ptr[i] == c; }

/* [-+]?(0x)?H*(.H*)?(p[-+]?D+)? with a digit, to the nearest number */
static bool ty_hex_float(TyCtx *cx, tyP_str s, TyPLoc loc, double *out) {
    size_t i = ty_is_at(s, 0, '+') || ty_is_at(s, 0, '-');
    if (ty_is_at(s, i, '0') && (ty_is_at(s, i + 1, 'x') || ty_is_at(s, i + 1, 'X'))) i += 2;
    /* The number is m * 2^e, and a bit more if `more` */
    uint64_t m = 0;
    int64_t e = 0;
    bool more = false, point = false, some = false;
    for (; i < s.len; i++) {
        if (s.ptr[i] == '.' && !point) {
            point = true;
            continue;
        }
        int d = ty_digit(s.ptr[i]);
        if (d >= 16) break;
        some = true;
        if (m >> 58 == 0) {
            m = m << 4 | (uint64_t)d;
            if (point) e -= 4;
        } else {
            more = more || d;
            if (!point) e += 4;
        }
    }
    if (some && (ty_is_at(s, i, 'p') || ty_is_at(s, i, 'P'))) {
        bool neg = ty_is_at(s, i + 1, '-');
        i += neg || ty_is_at(s, i + 1, '+') ? 2 : 1;
        int64_t n = 0;
        some = i < s.len;
        for (; i < s.len && ty_digit(s.ptr[i]) < 10; i++) {
            n = n * 10 + ty_digit(s.ptr[i]);
            if (n > (int64_t)1 << 50) n = (int64_t)1 << 50;
        }
        e += neg ? -n : n;
    }
    if (!some || i < s.len) return ty_bad_text(cx, "parse_float: invalid float ", s, loc);
    *out = ty_scaled(m, e, more);
    if (s.ptr[0] == '-') *out = -*out;
    return true;
}

/* The number of the hexadecimal digits s[i..j), or -1 */
static int32_t ty_hex_digits(tyP_str s, size_t i, size_t j) {
    if (i >= j || j > s.len) return -1;
    int32_t v = 0;
    for (; i < j; i++) {
        int d = ty_digit(s.ptr[i]);
        if (d >= 16) return -1;
        v = v << 4 | d;
    }
    return v;
}

static bool ty_unescape(TyCtx *cx, tyP_str s, TyPLoc loc, tyP_str *out) {
    tyP_str backslash = TY_STR("\\");
    size_t i = 0, j = ty_find(s, backslash, 0);
    if (j == SIZE_MAX) {
        *out = s;
        return true;
    }
    TyBuf b = {cx->arena, 0, 0, 0};
    for (; j != SIZE_MAX; j = ty_find(s, backslash, i)) {
        ty_buf_add(&b, s.ptr + i, j - i);
        i = j + 1;
        if (i < s.len) {
            const unsigned char *p = (const unsigned char *)s.ptr + i;
            ty_utf8_next(&p, (const unsigned char *)s.ptr + s.len);
            i = (size_t)(p - (const unsigned char *)s.ptr);
        }
        tyP_str name = {s.ptr + j, i - j};
        int32_t c = -1;
        switch (name.len == 2 ? name.ptr[1] : '?') {
        case 'n': c = 10; break;
        case 't': c = 9; break;
        case 'r': c = 13; break;
        case '0': c = 0; break;
        case 'a': c = 7; break;
        case 'b': c = 8; break;
        case 'f': c = 12; break;
        case 'v': c = 11; break;
        case '/': case '\\': case '"': case '\'': case '`': c = name.ptr[1]; break;
        case 'x':
            c = ty_hex_digits(s, i, i + 2);
            i += 2;
            break;
        case 'u':
            if (ty_is_at(s, i, '{')) {
                size_t k = ty_find(s, TY_STR("}"), i);
                if (k == SIZE_MAX || k - i > 7) break;
                c = ty_hex_digits(s, i + 1, k);
                i = k + 1;
                break;
            }
            c = ty_hex_digits(s, i, i + 4);
            i += 4;
            if (c >= 0xD800 && c < 0xDC00 && ty_is_at(s, i, '\\') && ty_is_at(s, i + 1, 'u')) {
                int32_t l = ty_hex_digits(s, i + 2, i + 6);
                if (l >= 0xDC00 && l < 0xE000) {
                    c = 0x10000 + ((c & 0x3FF) << 10) + (l & 0x3FF);
                    i += 6;
                }
            }
            break;
        default: break;
        }
        if (c < 0 || c > 0x10FFFF || (c >= 0xD800 && c <= 0xDFFF)) return ty_bad_text(cx, "unescape: invalid escape ", name, loc);
        ty_buf_text(&b, ty_char_of(cx->arena, c));
    }
    ty_buf_add(&b, s.ptr + i, s.len - i);
    *out = ty_buf_done(&b);
    return true;
}
