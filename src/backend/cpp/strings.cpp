// ---------------- Functions on strings ----------------
// Only in parsers whose spec uses them. Positions count characters.

static int64_t ty_str_len(std::string_view s) {
    int64_t n = 0;
    for (size_t i = 0; i < s.size(); n++) ty_utf8_next(s, &i);
    return n;
}

/// The characters from..to; negative positions count from the end, and those outside are the nearest
/// ones inside
static std::string_view ty_slice(std::string_view s, int64_t from, int64_t to) {
    if (from < 0 || to < 0) {
        int64_t n = ty_str_len(s);
        if (from < 0) from = from + n < 0 ? 0 : from + n;
        if (to < 0) to = to + n < 0 ? 0 : to + n;
    }
    if (from >= to) return {};
    size_t i = 0;
    int64_t k = 0;
    for (; k < from && i < s.size(); k++) ty_utf8_next(s, &i);
    size_t lo = i;
    for (; k < to && i < s.size(); k++) ty_utf8_next(s, &i);
    return s.substr(lo, i - lo);
}

static bool ty_contains(std::string_view s, std::string_view t) { return s.find(t) != std::string_view::npos; }

static bool ty_starts_with(std::string_view s, std::string_view t) { return s.substr(0, t.size()) == t; }

static bool ty_ends_with(std::string_view s, std::string_view t) {
    return s.size() >= t.size() && s.substr(s.size() - t.size()) == t;
}

static List<std::string_view> ty_split(Arena& a, std::string_view s, std::string_view sep) {
    std::vector<std::string_view> out;
    size_t i = 0;
    if (!sep.empty())
        for (size_t j; (j = s.find(sep, i)) != std::string_view::npos; i = j + sep.size()) out.push_back(s.substr(i, j - i));
    out.push_back(s.substr(i));
    return List<std::string_view>::of(a, out.data(), out.size());
}

static std::string_view ty_join(Arena& a, const List<std::string_view>& xs, std::string_view sep) {
    std::string out;
    for (size_t i = 0; i < xs.size(); i++) {
        if (i) out += sep;
        out += xs[i];
    }
    return a.str(out);
}

static std::string_view ty_replace(Arena& a, std::string_view s, std::string_view from, std::string_view to) {
    if (from.empty()) return s;
    std::string out;
    size_t i = 0;
    for (size_t j; (j = s.find(from, i)) != std::string_view::npos; i = j + from.size()) {
        out += s.substr(i, j - i);
        out += to;
    }
    if (i == 0) return s;
    out += s.substr(i);
    return a.str(out);
}

static std::string_view ty_trim_start(std::string_view s) {
    size_t i = s.find_first_not_of(" \t\n\r\v\f");
    return i == std::string_view::npos ? std::string_view() : s.substr(i);
}

static std::string_view ty_trim_end(std::string_view s) { return s.substr(0, s.find_last_not_of(" \t\n\r\v\f") + 1); }

static std::string_view ty_trim(std::string_view s) { return ty_trim_end(ty_trim_start(s)); }

/// s with the ASCII letters from..from+25 in the other case
static std::string_view ty_recase(Arena& a, std::string_view s, char from) {
    std::string out(s);
    for (char& c : out)
        if (c >= from && c <= from + 25) c = (char)(c ^ 0x20);
    return a.str(out);
}

static std::string_view ty_to_lower(Arena& a, std::string_view s) { return ty_recase(a, s, 'A'); }
static std::string_view ty_to_upper(Arena& a, std::string_view s) { return ty_recase(a, s, 'a'); }

static std::string_view ty_float_to_string(Arena& a, double f) {
    std::string out;
    ty_sexp(out, f);
    return a.str(out);
}

/// The value of a letter or digit as a digit, or 99
static int ty_digit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'z') return c - 'a' + 10;
    if (c >= 'A' && c <= 'Z') return c - 'A' + 10;
    return 99;
}

static bool ty_int_of_base(TyCtx& cx, std::string_view s, int64_t base, Loc loc, int64_t& out) {
    if (base < 2 || base > 36) return ty_fail(cx, ty_msg("parse_int: the base {0} is not between 2 and 36", {std::to_string(base)}), loc);
    bool neg = !s.empty() && s[0] == '-', over = false;
    uint64_t v = 0, most = (uint64_t)INT64_MAX + neg;
    for (size_t i = neg; i < s.size(); i++) {
        uint64_t d = (uint64_t)ty_digit(s[i]);
        if (d >= (uint64_t)base) return ty_fail(cx, ty_msg("parse_int: invalid integer {0}", {ty_py_repr(s)}), loc);
        if (over || v > (most - d) / (uint64_t)base) over = true;
        else v = v * (uint64_t)base + d;
    }
    if (s.size() == (size_t)neg) return ty_fail(cx, ty_msg("parse_int: invalid integer {0}", {ty_py_repr(s)}), loc);
    if (over) return ty_fail(cx, ty_msg("parse_int: integer out of range {0}", {ty_py_repr(s)}), loc);
    out = neg ? (int64_t)(0 - v) : (int64_t)v;
    return true;
}

/// The number nearest to m * 2^e (and a bit more if `more`, with m >= 2^58), to even if there are two
static double ty_scaled(uint64_t m, int64_t e, bool more) {
    int64_t bits = 0;
    while (bits < 64 && m >> bits) bits++;
    int64_t top = e + bits - 1;
    // The bits that a number of this size has
    int64_t keep = top >= -1022 ? 53 : top + 1075;
    if (!m || keep < 0) return 0;
    if (top > 1023) return std::numeric_limits<double>::infinity();
    int64_t drop = bits - keep;
    uint64_t q = drop > 0 ? m >> drop : m << -drop;
    if (drop > 0) {
        uint64_t rest = m & (((uint64_t)1 << drop) - 1), half = (uint64_t)1 << (drop - 1);
        if (rest > half || (rest == half && (more || (q & 1)))) q++;
    }
    // (A carry goes into the exponent)
    q += (uint64_t)(top + 1022 > 0 ? top + 1022 : 0) << 52;
    double f;
    std::memcpy(&f, &q, sizeof f);
    return f;
}

/// `[-+]?(0x)?H*(.H*)?(p[-+]?D+)?` with a digit, to the nearest number
static bool ty_hex_float(TyCtx& cx, std::string_view s, Loc loc, double& out) {
    auto is = [&](size_t i, char c) { return i < s.size() && s[i] == c; };
    size_t i = is(0, '+') || is(0, '-');
    if (is(i, '0') && (is(i + 1, 'x') || is(i + 1, 'X'))) i += 2;
    // The number is m * 2^e, and a bit more if `more`
    uint64_t m = 0;
    int64_t e = 0;
    bool more = false, point = false, some = false;
    for (; i < s.size(); i++) {
        if (s[i] == '.' && !point) {
            point = true;
            continue;
        }
        int d = ty_digit(s[i]);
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
    if (some && (is(i, 'p') || is(i, 'P'))) {
        bool neg = is(i + 1, '-');
        i += neg || is(i + 1, '+') ? 2 : 1;
        int64_t n = 0;
        some = i < s.size();
        for (; i < s.size() && ty_digit(s[i]) < 10; i++) n = std::min(n * 10 + ty_digit(s[i]), (int64_t)1 << 50);
        e += neg ? -n : n;
    }
    if (!some || i < s.size()) return ty_fail(cx, ty_msg("parse_float: invalid float {0}", {ty_py_repr(s)}), loc);
    out = ty_scaled(m, e, more);
    if (s[0] == '-') out = -out;
    return true;
}

/// The number of the hexadecimal digits s[i..j), or -1
static int32_t ty_hex_digits(std::string_view s, size_t i, size_t j) {
    if (i >= j || j > s.size()) return -1;
    int32_t v = 0;
    for (; i < j; i++) {
        int d = ty_digit(s[i]);
        if (d >= 16) return -1;
        v = v << 4 | d;
    }
    return v;
}

static bool ty_unescape(TyCtx& cx, std::string_view s, Loc loc, std::string_view& out) {
    if (s.find('\\') == std::string_view::npos) {
        out = s;
        return true;
    }
    std::string r;
    size_t i = 0;
    for (size_t j; (j = s.find('\\', i)) != std::string_view::npos;) {
        r += s.substr(i, j - i);
        i = j + 1;
        if (i < s.size()) ty_utf8_next(s, &i);
        std::string_view name = s.substr(j, i - j);
        int32_t c = -1;
        switch (name.size() == 2 ? name[1] : '?') {
            case 'n': c = 10; break;
            case 't': c = 9; break;
            case 'r': c = 13; break;
            case '0': c = 0; break;
            case 'a': c = 7; break;
            case 'b': c = 8; break;
            case 'f': c = 12; break;
            case 'v': c = 11; break;
            case '/': case '\\': case '"': case '\'': case '`': c = name[1]; break;
            case 'x':
                c = ty_hex_digits(s, i, i + 2);
                i += 2;
                break;
            case 'u':
                if (i < s.size() && s[i] == '{') {
                    size_t k = s.find('}', i);
                    if (k == std::string_view::npos || k - i > 7) break;
                    c = ty_hex_digits(s, i + 1, k);
                    i = k + 1;
                    break;
                }
                c = ty_hex_digits(s, i, i + 4);
                i += 4;
                if (c >= 0xD800 && c < 0xDC00 && i + 1 < s.size() && s[i] == '\\' && s[i + 1] == 'u') {
                    int32_t l = ty_hex_digits(s, i + 2, i + 6);
                    if (l >= 0xDC00 && l < 0xE000) {
                        c = 0x10000 + ((c & 0x3FF) << 10) + (l & 0x3FF);
                        i += 6;
                    }
                }
                break;
            default: break;
        }
        if (c < 0 || c > 0x10FFFF || (c >= 0xD800 && c <= 0xDFFF)) return ty_fail(cx, ty_msg("unescape: invalid escape {0}", {ty_py_repr(name)}), loc);
        r += ty_char_string(c);
    }
    r += s.substr(i);
    out = cx.a->str(r);
    return true;
}
