// ---------------------------------------------------------------------------
// polypact runtime (C++17), internal part. Generated code; do not edit.
// ---------------------------------------------------------------------------

// ---------------- Messages ----------------

/// A template with its arguments in place of {0}, {1}, ...; {{0} stands for the text {0}
static std::string ty_fill(std::string_view t, const std::string* args, size_t n) {
    std::string out;
    for (size_t i = 0; i < t.size(); i++) {
        if (t[i] == '{') {
            bool quoted = i + 1 < t.size() && t[i + 1] == '{';
            size_t first = quoted ? i + 2 : i + 1, j = first, k = 0;
            for (; j < t.size() && t[j] >= '0' && t[j] <= '9'; j++)
                if (k < n) k = k * 10 + (size_t)(t[j] - '0');
            if (j > first && j < t.size() && t[j] == '}') {
                if (quoted) out += t.substr(i + 1, j - i);
                else if (k < n) out += args[k];
                else out += t.substr(i, j + 1 - i);
                i = j;
                continue;
            }
        }
        out += t[i];
    }
    return out;
}

// #if locale
struct TyMessage {
    std::string_view key, text;
};

struct TyMessages {
    std::string_view name;
    const TyMessage* items;  // sorted by key
    size_t len;
};

/// A message from its source, which keeps what message_in translates apart from the rest: \1 t \3 is the
/// message t, \1 t \2 a \2 b \3 the template t with the arguments a and b, which are sources too. What is
/// outside of them is the same in all languages. \1 to \4 themselves are written as \4 and A to D.
static std::string ty_render(std::string_view source, const TyMessages* l) {
    std::vector<std::vector<std::string>> open{{""}};
    for (size_t i = 0; i < source.size(); i++) {
        char c = source[i];
        std::string& part = open.back().back();
        if (c == 1) {
            open.push_back({""});
        } else if (c == 2) {
            open.back().emplace_back();
        } else if (c == 3) {
            std::vector<std::string> parts = std::move(open.back());
            open.pop_back();
            std::string_view t = parts[0];
            if (l) {
                const TyMessage* end = l->items + l->len;
                const TyMessage* m = std::lower_bound(l->items, end, t, [](const TyMessage& x, std::string_view k) { return x.key < k; });
                if (m != end && m->key == t) t = m->text;
            }
            open.back().back() += parts.size() > 1 ? ty_fill(t, &parts[1], parts.size() - 1) : std::string(t);
        } else if (c == 4) {
            part += (char)(source[++i] & 7);
        } else {
            part += c;
        }
    }
    return std::move(open[0][0]);
}

/*@@LOCALES@@*/
std::string ty_message_in(std::string_view source, std::string_view locale) {
    for (const TyMessages& l : ty_locales)
        if (l.name == locale) return ty_render(source, &l);
    return ty_render(source, nullptr);
}

// #end
/// Text that is not translated, as an argument of ty_msg
static std::string ty_quote(std::string_view s) {
    // #if locale
    std::string out;
    for (char c : s) {
        if (c >= 1 && c <= 4) {
            out += (char)4;
            out += (char)(c + 0x40);
        } else {
            out += c;
        }
    }
    return out;
    // #end
    // #if !locale
    return std::string(s);
    // #end
}

/// A message or a name without arguments
static std::string ty_text(std::string_view s) {
    // #if locale
    return "\1" + ty_quote(s) + "\3";
    // #end
    // #if !locale
    return std::string(s);
    // #end
}

/// A message: a template and its arguments, from ty_msg, ty_text and ty_quote
static std::string ty_msg(std::string_view t, std::initializer_list<std::string> args) {
    // #if locale
    std::string out = "\1";
    out += t;
    for (const std::string& a : args) out += "\2" + a;
    return out + "\3";
    // #end
    // #if !locale
    return ty_fill(t, args.begin(), args.size());
    // #end
}

/// An error with a message that ty_text or ty_msg made
static SyntaxError ty_error(Loc loc, std::string message, std::vector<std::string> expected, std::string found) {
    // #if locale
    return SyntaxError{loc, ty_render(message, nullptr), std::move(expected), std::move(found), message};
    // #end
    // #if !locale
    return SyntaxError{loc, std::move(message), std::move(expected), std::move(found)};
    // #end
}

/// The message of an error as an argument of another
static std::string ty_said(const SyntaxError& e) {
    // #if locale
    if (!e.ty_source.empty()) return e.ty_source;
    // #end
    return ty_text(e.message);
}

// #if locale
std::string SyntaxError::message_in(std::string_view locale) const { return ty_message_in(ty_said(*this), locale); }

[[maybe_unused]] static std::string_view ty_quote_in(Arena& a, std::string_view s) { return a.str(ty_quote(s)); }

// #end
/// The context of an action, a function or a conversion: the arena values are made in, the
/// externs, and the error it failed with (its message from ty_text or ty_msg).
struct TyCtx {
    Arena* a;
    const Externs* x;
    std::string err_msg;
    Loc err_loc;
    //@fx
    /// The states of the handlers, which operations read and change
    TyStates s = {};
    //@end
};

[[maybe_unused]] static bool ty_fail(TyCtx& cx, std::string_view msg, Loc loc) {
    cx.err_msg.assign(msg.data(), msg.size());
    cx.err_loc = loc;
    return false;
}

/// The result of an extern: its value goes to out; false with its error, at loc, if it failed
template <class T>
[[maybe_unused]] static bool ty_ok(TyCtx& cx, const Result<T, std::string>& r, Loc loc, T& out) {
    if (!r) return ty_fail(cx, ty_text(r.error()), loc);
    out = *r;
    return true;
}

/// The collector of the reports of a `#[check]` function, passed to the functions that report. The
/// function runs in a scratch arena: `add` copies what a report keeps into the parse's (`a`).
/// `level_of` gives the level a diagnostic is overridden to, if any.
template <class D>
struct TyReporter {
    Arena& a;
    std::optional<Level> (*level_of)(const void* levels, const D& d) = nullptr;
    const void* levels = nullptr;
    std::vector<Report<D>> out = {};

    /// The level of a report of `d` at `level`: the override, if any (`None`: dropped).
    Level level(Level level, const std::optional<D>& d) const {
        if (d && level_of) {
            if (auto l = level_of(levels, *d)) return *l;
        }
        return level;
    }

    /// Record a report at the level `level()` gave (the message is built only then).
    Unit add(Level level, const std::optional<D>& d, std::string_view message, Loc loc) {
        // #if locale
        out.push_back(Report<D>{level, ty_copy(a, d), ty_render(message, nullptr), loc, std::string(message)});
        // #end
        // #if !locale
        out.push_back(Report<D>{level, ty_copy(a, d), std::string(message), loc});
        // #end
        return Unit{};
    }

    /// The reports, in the order they were made; an error raised in the check function (`ok` is
    /// false) is the last, at level `Error`.
    std::vector<Report<D>> finish(bool ok, TyCtx& cx) {
        if (!ok) add(Level::Error, std::nullopt, cx.err_msg, cx.err_loc);
        return std::move(out);
    }
};

ParseError::ParseError(std::vector<SyntaxError> e, std::vector<Report<DiagnosticInfo>> d) : errors(std::move(e)), diagnostics(std::move(d)) {
    size_t n = errors.size();
    if (n) what_ = errors[0].to_string();
    // #if locale
    Loc loc;
    if (n) {
        loc = errors[0].loc;
        ty_source_ = ty_said(errors[0]);
    }
    // #end
    for (const auto& r : diagnostics) {
        if (r.level != Level::Error) continue;
        if (n++) continue;
        what_ = POLYPACT_NS::to_string(r.loc.start) + ": " + r.message;
        // #if locale
        loc = r.loc;
        ty_source_ = r.ty_source;
        // #end
    }
    if (n > 1) what_ += " (and " + std::to_string(n - 1) + (n == 2 ? " more error)" : " more errors)");
    // #if locale
    if (n == 2) ty_source_ = ty_msg("{0} (and 1 more error)", {ty_source_});
    if (n > 2) ty_source_ = ty_msg("{0} (and {1} more errors)", {ty_source_, std::to_string(n - 1)});
    if (n) ty_source_ = POLYPACT_NS::to_string(loc.start) + ": " + ty_source_;
    // #end
}

/// The SyntaxError of an action error.
static SyntaxError ty_action_error(TyCtx& cx) { return ty_error(cx.err_loc, cx.err_msg, {}, ""); }

// ---------------- The hash function of maps ----------------

static uint64_t ty_secret() {
    static const uint64_t secret = [] {
        std::random_device d;
        // (Some old libraries have a random_device that is not random: add what varies)
        int here = 0;
        uint64_t r = static_cast<uint64_t>(std::chrono::high_resolution_clock::now().time_since_epoch().count());
        r = (r ^ static_cast<uint64_t>(reinterpret_cast<uintptr_t>(&here))) * 0x9e3779b97f4a7c15u;
        return r ^ (static_cast<uint64_t>(d()) << 32 | d());
    }();
    return secret;
}

static uint64_t ty_rotl(uint64_t x, int n) { return x << n | x >> (64 - n); }

static void ty_sip_round(uint64_t (&v)[4]) {
    v[0] += v[1], v[1] = ty_rotl(v[1], 13) ^ v[0], v[0] = ty_rotl(v[0], 32);
    v[2] += v[3], v[3] = ty_rotl(v[3], 16) ^ v[2];
    v[0] += v[3], v[3] = ty_rotl(v[3], 21) ^ v[0];
    v[2] += v[1], v[1] = ty_rotl(v[1], 17) ^ v[2], v[2] = ty_rotl(v[2], 32);
}

/// SipHash-1-3 (without its final byte order, which does not matter here)
uint64_t ty_hash(const void* data, size_t n) {
    uint64_t k0 = ty_secret(), k1 = k0 * 0x9e3779b97f4a7c15u;
    uint64_t v[4] = {k0 ^ 0x736f6d6570736575u, k1 ^ 0x646f72616e646f6du, k0 ^ 0x6c7967656e657261u, k1 ^ 0x7465646279746573u};
    const unsigned char* p = static_cast<const unsigned char*>(data);
    uint64_t m, last = static_cast<uint64_t>(n) << 56;
    for (; n >= 8; n -= 8, p += 8) {
        std::memcpy(&m, p, 8);
        v[3] ^= m;
        ty_sip_round(v);
        v[0] ^= m;
    }
    for (size_t i = 0; i < n; i++) last |= static_cast<uint64_t>(p[i]) << 8 * i;
    v[3] ^= last;
    ty_sip_round(v);
    v[0] ^= last;
    v[2] ^= 0xff;
    for (int i = 0; i < 3; i++) ty_sip_round(v);
    return v[0] ^ v[1] ^ v[2] ^ v[3];
}

template <class T>
static const T& ty_get(const StackValue& v) {
    if constexpr (ty_boxed<T>) return *std::get_if<TyBox<T>>(&v)->p;
    else return *std::get_if<T>(&v);
}

/// Store x in out (in the arena if it is large).
template <class T>
static void ty_put(Arena& a, StackValue& out, const T& x) {
    if constexpr (ty_boxed<T>) out.emplace<TyBox<T>>(TyBox<T>{a.make<T>(x)});
    else out.emplace<T>(x);
}

template <class T>
[[maybe_unused]] static List<T> ty_cons(Arena& a, const T& h, const List<T>& t) {
    T* p = static_cast<T*>(a.prepend(t.begin(), t.size(), sizeof(T), alignof(T)));
    new (p) T(h);
    if (p + 1 != t.begin())
        for (size_t i = 0; i < t.size(); i++) new (p + i + 1) T(t[i]);
    return List<T>(p, t.size() + 1);
}

template <class T>
[[maybe_unused]] static List<T> ty_append(Arena& a, const List<T>& x, const List<T>& y) {
    if (x.empty()) return y;
    if (y.empty()) return x;
    T* p = a.alloc_n<T>(x.size() + y.size());
    for (size_t i = 0; i < x.size(); i++) new (p + i) T(x[i]);
    for (size_t i = 0; i < y.size(); i++) new (p + x.size() + i) T(y[i]);
    return List<T>(p, x.size() + y.size());
}

template <class T>
[[maybe_unused]] static List<T> ty_rev(Arena& a, const List<T>& x) {
    T* p = a.alloc_n<T>(x.size());
    for (size_t i = 0; i < x.size(); i++) new (p + i) T(x[x.size() - 1 - i]);
    return List<T>(p, x.size());
}

[[maybe_unused]] static std::string_view ty_concat(Arena& a, const List<std::string_view>& xs) {
    size_t n = 0;
    for (std::string_view s : xs) {
        if (s.size() > SIZE_MAX - n) std::abort();
        n += s.size();
    }
    if (n == 0) return std::string_view();
    char* p = static_cast<char*>(a.alloc(n, 1));
    size_t k = 0;
    for (std::string_view s : xs) {
        if (!s.empty()) std::memcpy(p + k, s.data(), s.size());
        k += s.size();
    }
    return std::string_view(p, n);
}

/// `a ++ b`: the strings are only looked at now
[[maybe_unused]] static std::string_view ty_concat(Arena& a, std::initializer_list<std::string_view> xs) {
    return ty_concat(a, List<std::string_view>(xs.begin(), xs.size()));
}

[[maybe_unused]] static std::string_view ty_string_of_int(Arena& a, int64_t v) { return a.str(std::to_string(v)); }

/// The integer operators that can fail (DESIGN §3.5): `/` truncates toward zero, `%` has the sign of
/// a, `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count
/// outside 0..63 are errors. The result goes to out.
static bool ty_int_op(TyCtx& cx, char op, int64_t a, int64_t b, Loc loc, int64_t& out) {
    if (op == '/' || op == '%') {
        if (b == 0) return ty_fail(cx, ty_text("division by zero"), loc);
        if (b == -1) {
            if (op == '/' && a == INT64_MIN) return ty_fail(cx, ty_text("integer overflow in division"), loc);
            out = op == '/' ? (int64_t)(0 - (uint64_t)a) : 0;
            return true;
        }
        out = op == '/' ? a / b : a % b;
        return true;
    }
    if (b < 0 || b > 63) return ty_fail(cx, ty_msg("shift count out of range: {0}", {std::to_string(b)}), loc);
    // `>>` of a negative number is arithmetic on every compiler polypact supports
    out = op == '<' ? (int64_t)((uint64_t)a << b) : a >> b;
    return true;
}

/// Length of the valid UTF-8 character at s[0..n), or 0 if the bytes there are not valid UTF-8.
static size_t ty_utf8_len(const unsigned char* s, size_t n) {
    unsigned c = s[0];
    size_t w;
    unsigned min;
    if (c < 0x80) return 1;
    if (c >= 0xC2 && c <= 0xDF) {
        w = 2;
        min = 0x80;
    } else if (c >= 0xE0 && c <= 0xEF) {
        w = 3;
        min = 0x800;
    } else if (c >= 0xF0 && c <= 0xF4) {
        w = 4;
        min = 0x10000;
    } else {
        return 0;
    }
    if (w > n) return 0;
    unsigned cp = c & (0x7Fu >> w);
    for (size_t i = 1; i < w; i++) {
        if ((s[i] & 0xC0) != 0x80) return 0;
        cp = (cp << 6) | (s[i] & 0x3Fu);
    }
    if (cp < min || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return 0;
    return w;
}

/// The next code point of UTF-8 text at s[*i..n) (U+FFFD for an invalid byte, which it skips).
static int32_t ty_utf8_next(std::string_view s, size_t* i) {
    const unsigned char* p = (const unsigned char*)s.data() + *i;
    size_t avail = s.size() - *i;
    int32_t c = p[0];
    int n = c < 0x80 ? 0 : (c & 0xE0) == 0xC0 ? 1 : (c & 0xF0) == 0xE0 ? 2 : (c & 0xF8) == 0xF0 ? 3 : -1;
    if (n < 0 || (size_t)n >= avail) {
        *i += 1;
        return 0xFFFD;
    }
    int32_t v = n == 0 ? c : n == 1 ? (c & 0x1F) : n == 2 ? (c & 0x0F) : (c & 0x07);
    for (int k = 1; k <= n; k++) {
        if ((p[k] & 0xC0) != 0x80) {
            *i += 1;
            return 0xFFFD;
        }
        v = (v << 6) | (p[k] & 0x3F);
    }
    static const int32_t min[] = {0, 0x80, 0x800, 0x10000};
    if (v < min[n] || v > 0x10FFFF || (v >= 0xD800 && v <= 0xDFFF)) {
        *i += 1;
        return 0xFFFD;
    }
    *i += (size_t)n + 1;
    return v;
}

static std::string ty_char_string(int64_t n) {
    uint32_t c = (n < 0 || n > 0x10FFFF || (n >= 0xD800 && n <= 0xDFFF)) ? 0xFFFD : (uint32_t)n;
    std::string out;
    if (c < 0x80) {
        out += (char)c;
    } else if (c < 0x800) {
        out += (char)(0xC0 | (c >> 6));
        out += (char)(0x80 | (c & 0x3F));
    } else if (c < 0x10000) {
        out += (char)(0xE0 | (c >> 12));
        out += (char)(0x80 | ((c >> 6) & 0x3F));
        out += (char)(0x80 | (c & 0x3F));
    } else {
        out += (char)(0xF0 | (c >> 18));
        out += (char)(0x80 | ((c >> 12) & 0x3F));
        out += (char)(0x80 | ((c >> 6) & 0x3F));
        out += (char)(0x80 | (c & 0x3F));
    }
    return out;
}

[[maybe_unused]] static std::string_view ty_char_of(Arena& a, int64_t n) { return a.str(ty_char_string(n)); }

[[maybe_unused]] static List<std::string_view> ty_chars(Arena& a, std::string_view s) {
    // The characters are slices of s (an invalid byte becomes U+FFFD)
    std::vector<std::string_view> out;
    for (size_t i = 0; i < s.size();) {
        size_t j = i;
        int32_t c = ty_utf8_next(s, &i);
        if (c == 0xFFFD && !(i - j == 3 && (unsigned char)s[j] == 0xEF)) out.push_back(a.str(ty_char_string(c)));
        else out.push_back(s.substr(j, i - j));
    }
    return List<std::string_view>::of(a, out.data(), out.size());
}

[[maybe_unused]] static bool ty_same_start(const Loc& a, const Loc& b) {
    return a.start.offset == b.start.offset && a.start.line == b.start.line && a.start.col == b.start.col;
}

[[maybe_unused]] static int64_t ty_char_code(std::string_view s) {
    if (s.empty()) return -1;
    size_t i = 0;
    return ty_utf8_next(s, &i);
}

/// Quote a string the way Python's repr does for printable text (identical in every target language).
static std::string ty_py_repr(std::string_view s) {
    char q = '\'';
    if (s.find('\'') != std::string_view::npos && s.find('"') == std::string_view::npos) q = '"';
    std::string b(1, q);
    for (unsigned char c : s) {
        if (c == '\\') {
            b += "\\\\";
        } else if (c == '\n') {
            b += "\\n";
        } else if (c == '\t') {
            b += "\\t";
        } else if (c == '\r') {
            b += "\\r";
        } else if (c == (unsigned char)q) {
            b += '\\';
            b += q;
        } else if (c < 0x20 || c == 0x7f) {
            char tmp[8];
            std::snprintf(tmp, sizeof tmp, "\\x%02x", c);
            b += tmp;
        } else {
            b += (char)c;
        }
    }
    b += q;
    return b;
}

static bool ty_is_digits(std::string_view s) {
    if (s.empty()) return false;
    for (char c : s)
        if (c < '0' || c > '9') return false;
    return true;
}

[[maybe_unused]] static bool ty_int_of_string(TyCtx& cx, std::string_view s, Loc loc, int64_t& out) {
    bool neg = !s.empty() && s[0] == '-';
    std::string_view d = neg ? s.substr(1) : s;
    if (!ty_is_digits(d)) return ty_fail(cx, ty_msg("parse_int: invalid integer {0}", {ty_py_repr(s)}), loc);
    uint64_t v = 0;
    uint64_t lim = neg ? (uint64_t)INT64_MAX + 1 : (uint64_t)INT64_MAX;
    for (char ch : d) {
        unsigned dig = (unsigned)(ch - '0');
        if (v > (lim - dig) / 10) return ty_fail(cx, ty_msg("parse_int: integer out of range {0}", {ty_py_repr(s)}), loc);
        v = v * 10 + dig;
    }
    out = neg ? (int64_t)(0 - v) : (int64_t)v;
    return true;
}

/// [0-9]+(\.[0-9]*)? | \.[0-9]+, then an optional exponent
static bool ty_is_float_syntax(std::string_view s) {
    size_t i = 0, m = 0, n = s.size();
    auto digit = [&](size_t k) { return k < n && s[k] >= '0' && s[k] <= '9'; };
    while (digit(i)) i++, m++;
    if (i < n && s[i] == '.') {
        i++;
        while (digit(i)) i++, m++;
    }
    if (m == 0) return false;
    if (i < n && (s[i] == 'e' || s[i] == 'E')) {
        i++;
        if (i < n && (s[i] == '+' || s[i] == '-')) i++;
        size_t e = 0;
        while (digit(i)) i++, e++;
        if (e == 0) return false;
    }
    return i == n;
}

[[maybe_unused]] static bool ty_float_of_string(TyCtx& cx, std::string_view s, Loc loc, double& out) {
    std::string_view t = !s.empty() && (s[0] == '+' || s[0] == '-') ? s.substr(1) : s;
    if (!ty_is_float_syntax(t)) return ty_fail(cx, ty_msg("parse_float: invalid float {0}", {ty_py_repr(s)}), loc);
    std::string z(s);
    out = std::strtod(z.c_str(), nullptr);
    return true;
}

/// Whether a location is empty. (Tokens from outside may have only lines and columns, or only offsets.)
[[maybe_unused]] static inline bool ty_is_empty(const Loc& l) {
    return l.start.offset == l.end.offset && l.start.line == l.end.line && l.start.col == l.end.col;
}

/// The location of the n > 0 symbols of a right-hand side: from the first that is not empty to the last.
[[maybe_unused]] static inline Loc ty_covered(const Loc* l, size_t n) {
    Loc loc{l[n - 1].end, l[n - 1].end};
    for (size_t i = 0; i < n; i++)
        if (!ty_is_empty(l[i])) {
            loc.start = l[i].start;
            break;
        }
    return loc;
}

/// Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol.
[[maybe_unused]] static Loc ty_range_loc(const Loc* locs, size_t lo, size_t hi, Loc loc) {
    if (lo < hi) return ty_covered(locs + lo, hi - lo);
    Pos p = lo > 0 ? locs[lo - 1].end : loc.start;
    return Loc{p, p};
}

// ---------------- Lexing ----------------

/// The conversion of a token's text to its value; false with the error in cx on failure.
using TyConvertFn = bool (*)(TyCtx& cx, int kind, std::string_view s, Loc loc, StackValue& out);

// The number types of the tables (TyLexClass, TyActBase, ...) are the narrowest that fit; they are
// defined at the top of this file.

/// One DFA for the lexers of all configurations, which differ in the start state. State 0 is dead.
struct TyLexTables {
    const TyLexClass* byte_class;
    size_t num_classes;
    const TyLexTrans* trans;
    // 0: not accepting, 1: skip, >= 2: terminal
    const TyLexAccept* accept;
    size_t start;
    TyConvertFn convert;
    //@if kept
    int kinds;  // the first kind of a kept skip
    //@end
    //@if contexts
    // Of the codes in accept from special_from on: the kind, the code for convert, and what happens to
    // the lexical context (0: nothing, 1: leave it, 2 + c: enter context c)
    int special_from;
    const int (*special)[3];
    // By context: where its tokens start, and what messages call it ("" for main)
    const size_t* starts;
    const char* const* contexts;
    //@end
};
//@if kept

std::vector<SkippedText> SkippedList::find(bool before, size_t offset) const {
    auto at = [&](const std::pair<size_t, size_t>& g) { return before ? g.second : g.first; };
    auto lo = std::partition_point(gaps_.begin(), gaps_.end(), [&](const auto& g) { return at(g) < offset; });
    auto hi = std::partition_point(lo, gaps_.end(), [&](const auto& g) { return at(g) <= offset; });
    return {items_.begin() + (lo - gaps_.begin()), items_.begin() + (hi - gaps_.begin())};
}

void SkippedList::add(int kind, std::string_view text, Loc loc) {
    items_.push_back(SkippedText{kind, text, loc});
    gaps_.emplace_back(end_, SIZE_MAX);
}

/// For each token
void SkippedList::token(Loc loc) {
    for (; closed_ < gaps_.size(); closed_++) gaps_[closed_].second = loc.start.offset;
    end_ = loc.end.offset;
}
//@end
//@if contexts

/// Lexical contexts nested deeper than this are an error.
static constexpr size_t TY_MAX_CONTEXTS = 10000;
//@end

static Pos ty_advance(const char* data, Pos pos, size_t n) {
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
    return Pos{end, line, col};
}

/// Matching the longest token may look far ahead for nothing: a comment that is never closed is known to
/// be none only at the end of the input. So that the next one does not do the same again, what such a scan
/// came through (every TY_FAR bytes, a position and state after which no token ended) is remembered, and
/// a scan that comes there stops. So lexing is linear (Reps, "Maximal-munch tokenization in linear time").
static constexpr size_t TY_FAR = 32;

static inline size_t ty_lex_step(const TyLexTables* t, size_t state, char c) {
    return t->trans[state * t->num_classes + t->byte_class[(unsigned char)c]];
}

/// The source of a parse's tokens. After the last one, `next` gives it again.
struct TySource {
    virtual const Token& next() = 0;
    /// Where the last token ends, if `next` has given it and there may be none like it after it
    virtual std::optional<Pos> ended() const { return std::nullopt; }

protected:
    ~TySource() = default;
};

/// The tokens of a text, made one at a time as they are asked for. The text is copied into the arena;
/// the tokens' texts (and string values) are slices of the copy.
struct TyLexer final : TySource {
    Arena& arena;
    const TyLexTables* t;
    std::string_view text;
    TyCtx cx;
    Pos pos = START_POS;
    Token tok;
    // The states remembered at each multiple of TY_FAR (empty: nothing yet), and up to where
    std::vector<std::vector<uint32_t>> far;
    size_t far_end = 0;
    //@if modes

    //@end
    //@if contexts
    // The contexts that were entered, and where; the start state of the innermost
    std::vector<std::pair<size_t, Pos>> stack;
    size_t first;
    //@end
    //@if kept
    SkippedList* skipped;  // or null
    //@end
    //@if pieces
    // Of the kept skip that is being read: its kind (0: none), where it starts, and how many contexts are
    // around it
    int piece = 0;
    Pos piece_start = START_POS;
    size_t piece_depth = 0;
    //@end
    //@fx

    /// Give the tokens from the first one again
    void restart() {
        pos = START_POS;
        //@if contexts
        stack.clear();
        first = t->start;
        //@end
        //@if kept
        if (skipped) *skipped = SkippedList();
        //@end
        //@if pieces
        piece = 0;
        //@end
    }
    //@end

    //@if pieces
    TyLexer(Arena& a, const TyLexTables* tables, std::string_view input, const Externs* x, SkippedList* skips)
        : arena(a), t(tables), text(a.str(input)), cx{&a, x, {}, NO_LOC}, first(tables->start), skipped(skips) {
        if (skipped) *skipped = SkippedList();
    }
    //@else
    //@if contexts
    //@- TyLexer(Arena& a, const TyLexTables* tables, std::string_view input, const Externs* x)
        //@- : arena(a), t(tables), text(a.str(input)), cx{&a, x, {}, NO_LOC}, first(tables->start) {}
    //@else
    //@if kept
    //@- TyLexer(Arena& a, const TyLexTables* tables, std::string_view input, const Externs* x, SkippedList* skips)
        //@- : arena(a), t(tables), text(a.str(input)), cx{&a, x, {}, NO_LOC}, skipped(skips) {
        //@- if (skipped) *skipped = SkippedList();
    //@- }
    //@else
    //@- TyLexer(Arena& a, const TyLexTables* tables, std::string_view input, const Externs* x)
        //@- : arena(a), t(tables), text(a.str(input)), cx{&a, x, {}, NO_LOC} {}
    //@end
    //@end
    //@end

    const Token& error(const SyntaxError& e, Loc loc, std::string_view lexeme) {
        tok = Token{1, StackValue(), loc, lexeme};
        ty_put(arena, tok.value, ErrorValue::of(arena, e));
        return tok;
    }
    //@if contexts

    /// Leave the context, or enter another at a text from `at` on. False if there are too many
    bool step(int step, Pos at) {
        if (step > 1) {
            if (stack.size() == TY_MAX_CONTEXTS) return false;
            stack.emplace_back((size_t)step - 2, at);
        } else if (step == 1 && !stack.empty()) {
            stack.pop_back();
        }
        first = stack.empty() ? t->start : t->starts[stack.back().first];
        return true;
    }

    /// Too many contexts: the rest of the input is not read
    const Token& too_deep(Loc loc) {
        stack.clear();
        pos = ty_advance(text.data(), loc.end, text.size() - loc.end.offset);
        std::string_view lexeme = text.substr(loc.start.offset, loc.end.offset - loc.start.offset);
        std::string message = ty_msg("lexical contexts are nested too deeply (more than {0})", {std::to_string(TY_MAX_CONTEXTS)});
        return error(ty_error(loc, message, {}, ty_py_repr(lexeme)), loc, lexeme);
    }

    /// The error at the end of the input, if it is inside a context with a name, or null
    const Token* unclosed() {
        std::vector<std::pair<size_t, Pos>> open;
        open.swap(stack);
        for (auto c = open.rbegin(); c != open.rend(); ++c) {
            if (c->first == 0) continue;
            std::string at = std::to_string(c->second.line) + ":" + std::to_string(c->second.col);
            Loc loc{pos, pos};
            std::string message = ty_msg("end of input inside {0}, which begins at {1}", {ty_text(t->contexts[c->first]), at});
            return &error(ty_error(loc, message, {}, "end of input"), loc, std::string_view());
        }
        return nullptr;
    }
    //@end

    /// The length of the longest match from start on (0: none), as in `next`, using and extending what is
    /// remembered
    size_t match_far(size_t start, int& acc) {
        //@if contexts
        size_t n = text.size(), i = start, last = start, state = first, last_state = state;
        //@else
        //@- size_t n = text.size(), i = start, last = start, state = t->start, last_state = state;
        //@end
        while (i < n) {
            state = ty_lex_step(t, state, text[i]);
            if (state == 0) break;
            i++;
            if (t->accept[state] != 0) {
                last = i;
                last_state = state;
                acc = (int)t->accept[state];
            } else if (i % TY_FAR == 0 && i < far_end) {
                const std::vector<uint32_t>& f = far[i / TY_FAR];
                if (std::find(f.begin(), f.end(), (uint32_t)state) != f.end()) break;
            }
        }
        if (i - last > 2 * TY_FAR) {
            far.resize(n / TY_FAR + 1);
            state = last_state;
            for (size_t j = last; j + 1 < i;) {
                state = ty_lex_step(t, state, text[j++]);
                if (j % TY_FAR == 0) far[j / TY_FAR].push_back((uint32_t)state);
            }
            far_end = std::max(far_end, i);
        }
        return last - start;
    }

    const Token& next() override {
        const char* data = text.data();
        size_t n = text.size();
        while (pos.offset < n) {
            size_t start = pos.offset, i = start;
            //@if contexts
            size_t state = first;
            //@else
            //@- size_t state = t->start;
            //@end
            size_t last_len = 0;
            int last_acc = 0;
            if (start < far_end) i = n + 3 * TY_FAR;  // (only match_far scans)
            while (i < n) {
                state = ty_lex_step(t, state, data[i]);
                if (state == 0) break;
                i++;
                int ac = (int)t->accept[state];
                if (ac != 0) {
                    last_len = i - start;
                    last_acc = ac;
                }
            }
            if (i - start - last_len > 2 * TY_FAR) last_len = match_far(start, last_acc);
            if (last_len == 0) {
                // Lexical error: skip one character and hand an error token to the parser. An invalid
                // byte is reported as U+FFFD (as Go and Rust do)
                size_t w = ty_utf8_len((const unsigned char*)data + start, n - start);
                std::string ch = w ? std::string(data + start, w) : std::string("\xEF\xBF\xBD");
                if (!w) w = 1;
                Loc loc{pos, ty_advance(data, pos, w)};
                pos = loc.end;
                //@if kept
                if (skipped) skipped->token(loc);
                //@end
                std::string r = ty_py_repr(ch);
                return error(ty_error(loc, ty_msg("unexpected character {0}", {r}), {}, r), loc, text.substr(start, w));
            }
            Loc loc{pos, ty_advance(data, pos, last_len)};
            pos = loc.end;
            if (last_acc == 1) continue;
            std::string_view lexeme(data + start, last_len);
            //@if modes
            int kind = last_acc;
            //@end
            //@if contexts
            if (last_acc >= t->special_from) {
                const int* special = t->special[last_acc - t->special_from];
                kind = special[0];
                last_acc = special[1];
                //@if pieces
                if (kind >= t->kinds && special[2] > 1) {
                    piece = kind;
                    piece_start = loc.start;
                    piece_depth = stack.size();
                }
                //@end
                if (!step(special[2], loc.start)) {
                    //@if kept
                    if (skipped) skipped->token(loc);
                    //@end
                    return too_deep(loc);
                }
                //@if pieces
                if (piece) {
                    if (stack.size() == piece_depth) {
                        if (skipped) skipped->add(piece, text.substr(piece_start.offset, pos.offset - piece_start.offset), Loc{piece_start, pos});
                        piece = 0;
                    }
                    continue;
                }
                //@end
                if (kind == 1) continue;
            }
            //@end
            //@if kept
            if (kind >= t->kinds) {
                if (skipped) skipped->add(kind, lexeme, loc);
                continue;
            }
            if (skipped) skipped->token(loc);
            //@end
            //@if modes
            tok.kind = kind;
            //@else
            //@- tok.kind = last_acc;
            //@end
            tok.loc = loc;
            tok.text = lexeme;
            if (!t->convert(cx, last_acc, lexeme, loc, tok.value)) return error(ty_error(cx.err_loc, cx.err_msg, {}, ty_py_repr(lexeme)), loc, lexeme);
            return tok;
        }
        //@if contexts
        if (!stack.empty())
            if (const Token* e = unclosed()) return *e;
        //@end
        //@if kept
        if (skipped) skipped->token(Loc{pos, pos});
        //@end
        tok = Token{0, StackValue(), Loc{pos, pos}, std::string_view()};
        return tok;
    }

    std::vector<Token> all() {
        std::vector<Token> out;
        out.reserve(text.size() / 4 + 1);
        do out.push_back(next());
        while (out.back().kind != 0);
        return out;
    }
};

/// The tables have no rows for a kind that is none of the grammar's, which a lexer of the user's own can
/// make: such a token becomes an error token where it enters. `terms`: the number of terminals
static bool ty_known(int terms, int kind) { return kind >= 0 && kind < terms; }

static void ty_check_token(int terms, Arena& a, Token& tok) {
    if (ty_known(terms, tok.kind)) return;
    SyntaxError e = ty_error(tok.loc, ty_msg("unknown token kind {0}", {std::to_string(tok.kind)}), {}, ty_py_repr(tok.text));
    tok.kind = 1;
    ty_put(a, tok.value, ErrorValue::of(a, e));
}

/// The tokens of an array, and EOF if it is not the last of them
struct TyTokens final : TySource {
    const Token* tokens;
    size_t n, i = 0;
    /// A copy, if some are of unknown kinds or EOF is missing
    std::vector<Token> checked;

    TyTokens(Arena& a, int terms, const std::vector<Token>& toks) : tokens(toks.data()), n(toks.size()) {
        const bool ends = n && toks[n - 1].kind == 0;
        if (ends && std::all_of(toks.begin(), toks.end(), [&](const Token& t) { return ty_known(terms, t.kind); })) return;
        checked.reserve(n + 1);
        checked = toks;
        for (Token& t : checked) ty_check_token(terms, a, t);
        if (!ends) {
            const Pos end = n ? toks[n - 1].loc.end : NO_LOC.start;
            checked.push_back(Token{0, StackValue(), Loc{end, end}, std::string_view()});
        }
        tokens = checked.data();
        n = checked.size();
    }
    TyTokens(const TyTokens&) = delete;
    TyTokens& operator=(const TyTokens&) = delete;
    //@fx
    void restart() { i = 0; }
    //@end
    const Token& next() override {
        return tokens[i < n ? i++ : n - 1];
    }
    std::optional<Pos> ended() const override { return i < n ? std::nullopt : std::optional<Pos>(tokens[n - 1].loc.end); }
};

// ---------------- Parsing (checkpoint style) ----------------

/// A production's action: reads the right-hand side's values (it may move them out) and locations.
using TyActionFn = bool (*)(TyCtx& cx, StackValue* v, const Loc* l, Loc loc, StackValue& out);

struct TyProd {
    int lhs;
    int n;
    // For the limit of the depth of the values: 1 if the production adds a level, or 0, then how many symbols
    // follow, of whose values it is the largest depth. nullptr: it is that of the symbol if there is only one, else
    // it cannot grow with the input and counts as 0
    const unsigned short* nesting;
    TyActionFn fn;
};

/// What a syntax error message needs to know about a state (see ty_syntax_error)
struct TyErrInfo {
    // where the list of the categories it expects starts in cats
    int expects;
    // what was just read
    const char* ctx;
    // +close / -close for bracket states
    int bracket;
    // for an opening one, the category in cats of what can come before the closing one
    int inside;
};

struct TyParseTables {
    // Actions and gotos, rows packed by row displacement: the entry of row b, column c is in cell
    // b + c if the low half of that cell is c. Rows of all configurations are in one array, equal
    // ones once. The high half is the code plus a bias of half its range. Actions: >= 0 shift
    // target, -1 accept, <= -2 reduce (production = -code - 2); a biased code of 0 is the state's
    // most frequent reduction, act_default[state] (a production), kept out of the row so that more
    // rows are equal.
    const TyActCell* act_cells;
    const TyGotoCell* goto_cells;
    const TyActBase* act_base;
    const TyActDefault* act_default;
    // The states from this one on only reduce, by act_default, so the parser does it before it reads
    // the next token
    size_t reducing;
    const TyGotoBase* goto_base;
    const TyProd* prods;
    int num_terms;
    const char* const* term_names;
    // kernel items of state s, k = state_kernel[s]: pairs (production, dot) in
    // kernel_items[2 * kernel_off[k] .. 2 * kernel_off[k + 1]]
    const TyStateKernel* state_kernel;
    const TyKernelOff* kernel_off;
    const TyKernelItem* kernel_items;
    const char* const* prod_lhs;
    // right-hand sides: names, each list ended by nullptr
    const char* const* const* prod_rhs;
    // Syntax error messages of state s: errors[state_error[s]]
    const TyStateError* state_error;
    const TyErrInfo* errors;
    // Categories: the number of the name in cat_names, the number of terminals, the terminals. A list
    // of them: its length, then where each starts in cats
    const TyCat* cats;
    const char* const* cat_names;
    // GLR (empty unless #[glr]): actions besides the one in the action table, as triples
    // (state, terminal, code) sorted by (state, terminal); #[prefer] of each production; display
    // name of each nonterminal
    const int32_t* extra;
    size_t extra_len;
    const bool* prefer;
    const char* const* nt_names;
    // Repairs (repair_terms_len = 0 with #[glr]): for each terminal, -1 if a repair never inserts it,
    // -2 if it has no value, -3 if it has one, which a repair with a value cannot make up, else the
    // production computing its value (#[missing]); and the nonterminals a repair may insert, as pairs
    // (nonterminal, production)
    const int32_t* repair_terms;
    size_t repair_terms_len;
    const int32_t* repair_nts;
    size_t repair_nts_len;
    // #[repair]: whether to try a repair with a value
    bool repair;
    // Whether a rule has the error symbol
    bool recovers;
    // For each terminal: 1 an opening bracket, -1 a closing one, 0 none
    const int8_t* brackets;
    //@fx
    // How a token is read (ty_read_step): for each terminal with guarded occurrences, its column in the
    // rows, plus 1; the number of columns; for each state and column, where the step starts, or 0; and
    // the steps
    const uint16_t* bases;
    size_t width;
    const TyReadRow* reads;
    const TyReadStep* steps;
    // Each hidden terminal, which stands for a guarded occurrence, and the terminal of its token, as pairs
    const int32_t* hidden;
    size_t hidden_len;
    // Whether the guard of a hidden terminal holds for a token; false if it raised an error
    bool (*guard)(TyCtx& cx, int kind, const StackValue* v, Loc loc, bool& out);
    //@end
};

template <int Bits, class Cell>
constexpr uint64_t ty_column(Cell c) {
    return c & ((uint64_t(1) << Bits) - 1);
}

template <int Bits, class Cell>
constexpr int32_t ty_code(Cell c) {
    return int32_t(int64_t(c >> Bits) - (int64_t(1) << (Bits - 1)));
}

static inline bool ty_action(const TyParseTables* t, size_t state, int term, int32_t* code) {
    TyActCell c = t->act_cells[t->act_base[state] + (size_t)term];
    if (ty_column<TY_ACT_BITS>(c) != (uint64_t)term) return false;
    *code = c >> TY_ACT_BITS ? ty_code<TY_ACT_BITS>(c) : -(int32_t)t->act_default[state] - 2;
    return true;
}

/// -1 if there is none
static inline int32_t ty_goto_opt(const TyParseTables* t, size_t state, int nt) {
    TyGotoCell c = t->goto_cells[t->goto_base[state] + (size_t)nt];
    return ty_column<TY_GOTO_BITS>(c) == (uint64_t)nt ? ty_code<TY_GOTO_BITS>(c) : -1;
}

static inline size_t ty_goto(const TyParseTables* t, size_t state, int nt) {
    int32_t to = ty_goto_opt(t, state, nt);
    if (to < 0) std::abort();
    return (size_t)to;
}

/// The symbol a state is entered on ("" for a start state)
static const char* ty_state_symbol(const TyParseTables* t, size_t state) {
    const TyKernelItem* it = t->kernel_items + 2 * (size_t)t->kernel_off[t->state_kernel[state]];
    return it[1] > 0 ? t->prod_rhs[it[0]][it[1] - 1] : "";
}

//@fx
/// What comes first when a token of terminal `kind` is the lookahead in this state. 0: it is plain. Else a
/// place in `steps`: a 0 and the production of a reduction, or the number of guards to try and for each
/// twice its hidden terminal, plus 1 if it must be shown first that the stack can take it
static inline size_t ty_read_step(const TyParseTables* t, size_t state, int kind) {
    if (!t->width || !t->bases[kind]) return 0;
    return t->reads[state * t->width + t->bases[kind] - 1];
}

/// The terminal of the token that `kind` stands for
static int ty_base(const TyParseTables* t, int kind) {
    for (size_t i = 0; i < t->hidden_len; i++)
        if (t->hidden[2 * i] == kind) return t->hidden[2 * i + 1];
    return kind;
}

/// The terminals that a token may be read as: its own, then the hidden ones
static std::vector<int> ty_readings(const TyParseTables* t, int kind) {
    std::vector<int> out{kind};
    for (size_t i = 0; i < t->hidden_len; i++)
        if (t->hidden[2 * i + 1] == kind) out.push_back(t->hidden[2 * i]);
    return out;
}

//@end
/// Calls f(terminal, code) for each terminal with an action, in order
template <class F>
static void ty_each_action(const TyParseTables* t, size_t state, F f) {
    int32_t code;
    for (int k = 0; k < t->num_terms; k++)
        if (ty_action(t, state, k, &code)) f(k, code);
}

/// How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each
/// level, and stacks are small in some threads.
static constexpr uint32_t TY_MAX_DEPTH = 1000;

struct TyFrame {
    size_t state;
    uint32_t depth = 0;  // how deep the value is nested, if that is known to matter
    StackValue value;
    Loc loc;
    // There is no value: the phrase has a token made up to find more errors, or its action failed
    bool is_void;
    mutable std::shared_ptr<const TyFrame> below;
    //@fx
    // The states of the handlers after the step that made the frame
    TyStates states = {};
    //@end

    TyFrame(size_t s, StackValue v, Loc l, std::shared_ptr<const TyFrame> b, bool vo) : state(s), value(std::move(v)), loc(l), is_void(vo), below(std::move(b)) {}
    TyFrame(const TyFrame&) = delete;
    TyFrame& operator=(const TyFrame&) = delete;
    /// (Not recursive, as it would be without this: the input decides how deep the stack is)
    ~TyFrame() {
        std::shared_ptr<const TyFrame> p = std::move(below);
        while (p && p.use_count() == 1) p = std::shared_ptr<const TyFrame>(std::move(p->below));
    }
};

using TyFramePtr = std::shared_ptr<const TyFrame>;

static TyFramePtr ty_frame(size_t state, StackValue value, Loc loc, TyFramePtr below, bool is_void = false, uint32_t depth = 0) {
    auto f = std::make_shared<TyFrame>(state, std::move(value), loc, std::move(below), is_void);
    f->depth = depth;
    return f;
}

/// The depth of the value that a production makes, of those of its symbols
template <class F>
static inline uint32_t ty_depth(const TyProd& p, F of) {
    if (!p.nesting) return p.n == 1 ? of(0) : 0;
    uint32_t depth = 0;
    for (const unsigned short *k = p.nesting + 2, *end = k + p.nesting[1]; k < end; k++) depth = std::max<uint32_t>(depth, of(*k));
    return depth + p.nesting[0];
}

/// The limit as the parsers compare it, which leaves room for one level more. 0: the default
[[maybe_unused]] static uint32_t ty_max_depth(size_t max) {
    return max == 0 ? TY_MAX_DEPTH : (uint32_t)std::min<size_t>(max, UINT32_MAX - 1);
}

static bool ty_nested_too_deep(TyCtx& cx, uint32_t max, Loc loc) {
    return ty_fail(cx, ty_msg("nested too deeply: more than {0} levels", {std::to_string(max)}), loc);
}

/// Put a frame on `below`, a part of the parser's stack
static void ty_push(Env& env, size_t state, StackValue value, Loc loc, TyFramePtr below, bool is_void = false, uint32_t depth = 0) {
    //@fx
    auto f = std::make_shared<TyFrame>(state, std::move(value), loc, std::move(below), is_void);
    f->depth = depth;
    f->states = env.ty_states;
    env.ty_top = std::move(f);
    //@plain
    //- env.ty_top = ty_frame(state, std::move(value), loc, std::move(below), is_void, depth);
    //@end
}

/// Make `top` the stack. (What has been dropped from it has no effects, and nothing is decided about the
/// lookahead)
static void ty_cut(Env& env, TyFramePtr top) {
    env.ty_top = std::move(top);
    //@fx
    env.ty_states = env.ty_top->states;
    env.ty_read = 0;
    env.ty_before.reset();
    //@end
}

/// Number of tokens that must be shifted after an error before a new error is reported (as in yacc).
static constexpr size_t TY_ERR_SHIFTS = 3;

/// How many errors a parse finds before it stops, unless the caller says so.
[[maybe_unused]] static constexpr size_t TY_MAX_ERRORS = 100;

struct TyErrList {
    SyntaxError info;
    // How many there are, with this one
    size_t count;
    mutable std::shared_ptr<const TyErrList> rest;

    TyErrList(SyntaxError i, std::shared_ptr<const TyErrList> r) : info(std::move(i)), count(r ? r->count + 1 : 1), rest(std::move(r)) {}
    TyErrList(const TyErrList&) = delete;
    TyErrList& operator=(const TyErrList&) = delete;
    ~TyErrList() {
        std::shared_ptr<const TyErrList> p = std::move(rest);
        while (p && p.use_count() == 1) p = std::shared_ptr<const TyErrList>(std::move(p->rest));
    }
};

using TyErrs = std::shared_ptr<const TyErrList>;

static TyErrs ty_errs_push(SyntaxError info, TyErrs rest) {
    return std::make_shared<TyErrList>(std::move(info), std::move(rest));
}

static std::vector<SyntaxError> ty_errs_list(const TyErrs& e) {
    std::vector<SyntaxError> out;
    for (const TyErrList* p = e.get(); p; p = p->rest.get()) out.push_back(p->info);
    std::reverse(out.begin(), out.end());
    return out;
}

size_t Env::state() const { return ty_top->state; }

std::vector<SyntaxError> Env::errors() const { return ty_errs_list(ty_errors); }

/// The reductions one terminal may cause when it is only tried. With more, it counts as taken: an
/// error must not cost a walk down a stack as deep as the input is long for each terminal.
static constexpr int TY_TRIAL_STEPS = 1000;

/// Run the reductions terminal kind causes, at most TY_TRIAL_STEPS, and shift it, on states only
/// (no values). Nothing if kind is an error there. Accepting returns the frame unchanged.
/// (`most`: another number of them, -1: any)
static TyFramePtr ty_feed(const TyParseTables* t, TyFramePtr top, int kind, int most = TY_TRIAL_STEPS) {
    for (int steps = 0;; steps += most >= 0) {
        int32_t code;
        if (!ty_action(t, top->state, kind, &code)) return nullptr;
        if (code == -1) return top;
        if (code >= 0) {
            Loc loc = top->loc;
            return ty_frame((size_t)code, StackValue(), loc, std::move(top));
        }
        if (steps == most) return top;
        const TyProd* p = &t->prods[-code - 2];
        const TyFrame* f = top.get();
        TyFramePtr fp = top;
        for (int i = 0; i < p->n; i++) fp = fp->below;
        f = fp.get();
        top = ty_frame(ty_goto(t, f->state, p->lhs), StackValue(), f->loc, fp);
    }
}

/// The terminals of the state's row that the parser would take with this stack, but for error: a
/// lookahead of a reduction may be an error after it, since a state serves several contexts.
static std::vector<int> ty_expected(const Env& env) {
    std::vector<int> kinds;
    ty_each_action(env.ty_tables, env.ty_top->state, [&](int k, int32_t) {
        if (k != 1 && ty_feed(env.ty_tables, env.ty_top, k)) kinds.push_back(k);
    });
    return kinds;
}

static std::vector<std::string> ty_names_of(const TyParseTables* t, const std::vector<int>& kinds) {
    std::vector<std::string> out;
    for (int k : kinds) out.push_back(t->term_names[k]);
    return out;
}

//@fx
/// The terminals of kinds that a message or a list of expected tokens names: a hidden one adds nothing
/// where its token is expected too, and several may have the same name
static std::vector<int> ty_named(const TyParseTables* t, const std::vector<int>& kinds) {
    std::vector<int> named;
    for (int k : kinds) {
        const int base = ty_base(t, k);
        if (base != k && std::find(kinds.begin(), kinds.end(), base) != kinds.end()) continue;
        if (std::none_of(named.begin(), named.end(), [&](int x) { return std::strcmp(t->term_names[x], t->term_names[k]) == 0; })) named.push_back(k);
    }
    return named;
}

std::vector<std::string> Env::expected_tokens() const { return ty_names_of(ty_tables, ty_named(ty_tables, ty_expected(*this))); }

bool Env::acceptable(int kind) const {
    if (!ty_known(ty_tables->num_terms, kind)) return false;
    const std::vector<int> all = ty_readings(ty_tables, kind);
    return std::any_of(all.begin(), all.end(), [&](int k) { return ty_feed(ty_tables, ty_top, k) != nullptr; });
}
//@plain
//- std::vector<std::string> Env::expected_tokens() const { return ty_names_of(ty_tables, ty_expected(*this)); }
//-
//- bool Env::acceptable(int kind) const { return ty_known(ty_tables->num_terms, kind) && ty_feed(ty_tables, ty_top, kind) != nullptr; }
//@end

std::optional<StackElement> Env::top() const {
    const TyFrame* f = ty_top.get();
    if (!f->below) return std::nullopt;
    return StackElement{f->state, ty_state_symbol(ty_tables, f->state), f->value, f->loc};
}

std::optional<Env> Env::pop() const {
    if (!ty_top->below) return std::nullopt;
    Env e = *this;
    ty_cut(e, ty_top->below);
    return e;
}

std::vector<StackElement> Env::stack() const {
    std::vector<StackElement> out;
    for (const TyFrame* f = ty_top.get(); f->below; f = f->below.get())
        out.push_back(StackElement{f->state, ty_state_symbol(ty_tables, f->state), f->value, f->loc});
    std::reverse(out.begin(), out.end());
    return out;
}

static LrItem ty_item(const TyParseTables* t, size_t p, size_t dot) {
    LrItem it;
    it.production = p;
    it.lhs = t->prod_lhs[p];
    for (const char* const* r = t->prod_rhs[p]; *r; r++) it.rhs.push_back(*r);
    it.dot = dot == SIZE_MAX ? it.rhs.size() : dot;
    return it;
}

std::vector<LrItem> Env::items(std::optional<size_t> state) const {
    const TyParseTables* t = ty_tables;
    size_t s = state ? *state : ty_top->state;
    std::vector<LrItem> out;
    size_t kernel = t->state_kernel[s];
    for (size_t k = t->kernel_off[kernel]; k < t->kernel_off[kernel + 1]; k++)
        out.push_back(ty_item(t, t->kernel_items[2 * k], t->kernel_items[2 * k + 1]));
    return out;
}

LrItem Env::production(size_t p) const { return ty_item(ty_tables, p, SIZE_MAX); }

std::string LrItem::to_string() const {
    std::string b = lhs;
    b += " ->";
    for (size_t i = 0; i <= rhs.size(); i++) {
        if (i == dot) b += " .";
        if (i < rhs.size()) {
            b += ' ';
            b += rhs[i];
        }
    }
    return b;
}

/// A list of strings copied into the arena.
//@fx
[[maybe_unused]] static Checkpoint ty_start(Arena& a, const TyParseTables* t, size_t state, const Externs* x, const TyStates& states) {
//@plain
//- [[maybe_unused]] static Checkpoint ty_start(Arena& a, const TyParseTables* t, size_t state, const Externs* x) {
//@end
    Env e;
    e.ty_arena = &a;
    e.ty_tables = t;
    //@fx
    e.ty_states = states;
    //@end
    ty_push(e, state, StackValue(), NO_LOC, nullptr);
    e.ty_externs = x;
    return Checkpoint(InputNeeded{std::move(e)});
}

static SyntaxError ty_token_error(const Token& tok) {
    if (const ErrorValue* e = value_as<ErrorValue>(tok.value)) return e->to_error();
    return ty_error(tok.loc, ty_text("invalid token"), {}, ty_py_repr(tok.text));
}

/// With more alternatives than this, a message does not name what is expected
static constexpr size_t TY_MAX_ALTERNATIVES = 8;

/// What a message says that the states at expect, whose terminals are kinds ("": nothing), and whether
/// that is a single category. A category stands for its terminals only if all of them are in kinds;
/// the others are named if they are in named.
static std::pair<std::string, bool> ty_describe(const TyParseTables* t, const std::vector<size_t>& at, const std::vector<int>& kinds, const std::vector<int>& named) {
    std::vector<std::string> names;
    std::vector<int> rest = named, covered;
    auto has = [](const std::vector<int>& v, int k) { return std::find(v.begin(), v.end(), k) != v.end(); };
    std::vector<size_t> list;
    for (size_t s : at) {
        const TyCat* l = t->cats + t->errors[t->state_error[s]].expects;
        list.insert(list.end(), l + 1, l + 1 + l[0]);
    }
    for (size_t i : list) {
        const TyCat* c = t->cats + i;
        std::vector<int> terms(c + 2, c + 2 + c[1]);
        if (!std::all_of(terms.begin(), terms.end(), [&](int k) { return has(kinds, k); }) ||
            std::all_of(terms.begin(), terms.end(), [&](int k) { return has(covered, k); }))
            continue;
        covered.insert(covered.end(), terms.begin(), terms.end());
        rest.erase(std::remove_if(rest.begin(), rest.end(), [&](int k) { return has(terms, k); }), rest.end());
        std::string name = t->cat_names[c[0]];
        if (std::find(names.begin(), names.end(), name) == names.end()) names.push_back(std::move(name));
    }
    bool single = names.size() == 1 && rest.empty();
    for (int k : rest) names.push_back(t->term_names[k]);
    if (names.empty() || names.size() > TY_MAX_ALTERNATIVES) return {"", false};
    std::string desc = ty_text(names[0]);
    for (size_t i = 1; i < names.size(); i++) desc = ty_msg(i + 1 == names.size() ? "{0} or {1}" : "{0}, {1}", {desc, ty_text(names[i])});
    return {desc, single};
}

/// The message about a token where desc ("": too much to say) is expected after what was just read
static std::string ty_unexpected(const std::string& desc, const char* read, const std::string& found) {
    const std::string ctx = ty_quote(read);
    if (desc.empty()) return ctx.empty() ? ty_msg("unexpected {0}", {found}) : ty_msg("unexpected {0} after {1}", {found, ctx});
    return ctx.empty() ? ty_msg("expected {0}, found {1}", {desc, found}) : ty_msg("expected {0} after {1}, found {2}", {desc, ctx, found});
}

static SyntaxError ty_syntax_error(const Env& at) {
    //@fx
    const Env& env = at.ty_before ? *at.ty_before : at;
    //@plain
    //- const Env& env = at;
    //@end
    const Token& la = *env.ty_lookahead;
    const TyParseTables* t = env.ty_tables;
    size_t s = env.ty_top->state;
    std::string found = la.kind == 0 ? "end of input" : t->term_names[la.kind];
    const std::vector<int> kinds = ty_expected(env);
    //@fx
    const std::vector<int> named = ty_named(t, kinds);
    //@plain
    //- const std::vector<int>& named = kinds;
    //@end
    const auto [desc, single] = ty_describe(t, {s}, kinds, named);
    const TyErrInfo& info = t->errors[t->state_error[s]];
    // Tokens whose insertion would let the parser take the lookahead
    std::vector<int> fits;
    for (int k : kinds)
        if (k > 1 && ty_feed(t, ty_feed(t, env.ty_top, k), la.kind)) fits.push_back(k);
    std::string msg;
    if (single || fits.size() != 1) {
        msg = ty_unexpected(desc, info.ctx, ty_text(found));
    } else if (la.kind == 0) {
        msg = ty_msg("expected {0} at end of input", {ty_text(t->term_names[fits[0]])});
    } else {
        msg = ty_msg("expected {0} before {1}", {ty_text(t->term_names[fits[0]]), ty_text(found)});
    }
    // The innermost unclosed bracket, if inserting its closing bracket would fix the error
    std::vector<int32_t> pending;
    for (const TyFrame* fr = env.ty_top.get(); fr->below; fr = fr->below.get()) {
        int32_t br = t->errors[t->state_error[fr->state]].bracket;
        if (br < 0) {
            pending.push_back(-br);
        } else if (br > 0) {
            if (!pending.empty()) {
                int32_t c = pending.back();
                pending.pop_back();
                if (c != br) break;
                continue;
            }
            if (std::find(fits.begin(), fits.end(), br) != fits.end()) {
                const std::string open = ty_text(ty_state_symbol(t, fr->state)), close = ty_text(t->term_names[br]);
                msg = ty_msg("{0}; {1} at {2} has no matching {3}", {msg, open, to_string(fr->loc.start), close});
            }
            break;
        }
    }
    return ty_error(la.loc, std::move(msg), ty_names_of(t, named), std::move(found));
}

/// `reduce`: the production whose action failed, or -1
static Checkpoint ty_handling(Env env, std::optional<SyntaxError> error, SyntaxError info, int reduce, bool consume) {
    return Checkpoint(HandlingError{std::move(env), std::move(error), std::move(info), reduce, consume});
}

//@fx
/// Decide how to read the lookahead: by the first guard that is true, or plainly. `kind` is then the
/// terminal. A checkpoint if something else comes first: a reduction, which the token causes whichever way
/// it is read, or the error of a guard
static std::optional<Checkpoint> ty_read(Env& env, int& kind) {
    kind = env.ty_read - 1;
    if (env.ty_read > 0) return std::nullopt;
    const Token& la = *env.ty_lookahead;
    const TyParseTables* t = env.ty_tables;
    const size_t state = env.ty_top->state;
    const size_t at = ty_read_step(t, state, la.kind);
    kind = la.kind;
    if (at) {
        const size_t n = t->steps[at];
        if (n == 0) {
            int32_t code;
            if (!env.ty_before && !ty_action(t, state, la.kind, &code)) env.ty_before = std::make_shared<const Env>(env);
            const size_t prod = t->steps[at + 1];
            return Checkpoint(AboutToReduce{std::move(env), prod});
        }
        TyCtx cx{env.ty_arena, env.ty_externs, {}, NO_LOC, env.ty_states};
        for (size_t i = 1; i <= n; i++) {
            const int k = (int)(t->steps[at + i] / 2);
            if (t->steps[at + i] % 2 && !ty_feed(t, env.ty_top, k, -1)) continue;
            bool holds = false;
            if (!t->guard(cx, k, &la.value, la.loc, holds)) {
                SyntaxError e = ty_action_error(cx);
                return ty_handling(std::move(env), e, e, -1, false);
            }
            if (holds) {
                kind = k;
                break;
            }
        }
        env.ty_states = cx.s;
    }
    env.ty_read = kind + 1;
    return std::nullopt;
}

//@end
static Checkpoint ty_decide(Env env) {
    // Right after a recovery the token is read first: if the action fails, that token is discarded, so
    // recovery comes to an end
    if (env.ty_top->state >= env.ty_tables->reducing && (env.ty_lookahead || env.ty_err_shifts < TY_ERR_SHIFTS)) {
        size_t prod = env.ty_tables->act_default[env.ty_top->state];
        return Checkpoint(AboutToReduce{std::move(env), prod});
    }
    if (!env.ty_lookahead) return Checkpoint(InputNeeded{std::move(env)});
    const Token& la = *env.ty_lookahead;
    const TyParseTables* t = env.ty_tables;
    //@fx
    int kind;
    if (auto cp = ty_read(env, kind)) return std::move(*cp);
    //@plain
    //- const int kind = la.kind;
    //@end
    int32_t code;
    if (!ty_action(t, env.ty_top->state, kind, &code)) {
        if (la.kind == 1) {
            SyntaxError info = ty_token_error(la);
            return ty_handling(std::move(env), std::nullopt, std::move(info), -1, true);
        }
        SyntaxError info = ty_syntax_error(env);
        if (env.ty_err_shifts == 0) return ty_handling(std::move(env), info, info, -1, false);
        // Suppressed: the error symbol keeps carrying the most recently reported error
        SyntaxError last = env.ty_errors ? env.ty_errors->info : info;
        return ty_handling(std::move(env), std::nullopt, std::move(last), -1, false);
    }
    if (code >= 0) {
        StackValue value;
        size_t n;
        if (la.kind == 1) {
            ty_put(*env.ty_arena, value, ErrorValue::of(*env.ty_arena, ty_token_error(la)));
            n = TY_ERR_SHIFTS;
        } else {
            value = la.value;
            n = env.ty_err_shifts > 0 ? env.ty_err_shifts - 1 : 0;
        }
        Env after = env;
        ty_push(after, (size_t)code, std::move(value), la.loc, env.ty_top);
        after.ty_lookahead.reset();
        after.ty_err_shifts = n;
        return Checkpoint(Shifting{std::move(env), std::move(after)});
    }
    if (code == -1) {
        StackValue v = env.ty_top->value;
        //@fx
        return Checkpoint(Accepted{std::move(v), env.errors(), env.ty_states});
        //@plain
        //- return Checkpoint(Accepted{std::move(v), env.errors()});
        //@end
    }
    return Checkpoint(AboutToReduce{std::move(env), (size_t)(-code - 2)});
}

/// Reduce; on an action error returns nothing and fills err. The action does not run without the values.
static std::optional<Env> ty_reduce(const Env& env, size_t prod, SyntaxError& err) {
    const TyParseTables* t = env.ty_tables;
    const TyProd* p = &t->prods[prod];
    std::vector<StackValue> v((size_t)p->n);
    std::vector<Loc> l((size_t)p->n);
    std::vector<uint32_t> d((size_t)p->n);
    const TyFrame* f = env.ty_top.get();
    TyFramePtr fp = env.ty_top;
    bool is_void = false;
    for (int i = p->n - 1; i >= 0; i--) {
        is_void = is_void || fp->is_void;
        v[(size_t)i] = fp->value;
        l[(size_t)i] = fp->loc;
        d[(size_t)i] = fp->depth;
        fp = fp->below;
    }
    f = fp.get();
    Loc loc = p->n > 0 ? ty_covered(l.data(), (size_t)p->n) : Loc{f->loc.end, f->loc.end};
    TyCtx cx{env.ty_arena, env.ty_externs, {}, NO_LOC};
    //@fx
    cx.s = env.ty_states;
    //@end
    StackValue value;
    const uint32_t depth = is_void ? 0 : ty_depth(*p, [&](size_t i) { return d[i]; });
    if (depth > env.ty_max_depth ? !ty_nested_too_deep(cx, env.ty_max_depth, loc) : !is_void && !p->fn(cx, v.data(), l.data(), loc, value)) {
        err = ty_action_error(cx);
        return std::nullopt;
    }
    Env c = env;
    //@fx
    c.ty_states = std::move(cx.s);
    //@end
    ty_push(c, ty_goto(t, f->state, p->lhs), std::move(value), loc, fp, is_void, depth);
    return c;
}

/// The parser after a reduction whose action failed: it goes on without the value.
static Env ty_reduce_void(const HandlingError& h) {
    Env e = h.env;
    const TyProd* p = &e.ty_tables->prods[h.ty_reduce];
    TyFramePtr f = e.ty_top;
    Loc loc{f->loc.end, f->loc.end};
    for (int i = 0; i < p->n; i++) {
        if (!ty_is_empty(f->loc)) loc.start = f->loc.start;
        f = f->below;
    }
    //@fx
    e.ty_states = e.ty_top->states;
    //@end
    ty_push(e, ty_goto(e.ty_tables, f->state, p->lhs), StackValue(), loc, f, true);
    if (h.error) e.ty_errors = ty_errs_push(*h.error, e.ty_errors);
    return e;
}

static int ty_only_reduction(const TyParseTables* t, size_t state) {
    int prod = -1;
    for (int k = 0; k < t->num_terms; k++) {
        int32_t code;
        if (!ty_action(t, state, k, &code)) continue;
        if (code > -2 || (prod >= 0 && -code - 2 != prod)) return -1;
        prod = -code - 2;
    }
    return prod;
}

/// yacc-style recovery: pop to a state that can shift error, then shift it.
/// See the Python runtime for the exact rules; all languages must behave identically. Nothing if there
/// is no such state; errors is then the errors.
static std::optional<Checkpoint> ty_try_recover(const HandlingError& h, TyErrs& errors) {
    const Env& e = h.env;
    const TyParseTables* t = e.ty_tables;
    errors = e.ty_errors;
    if (h.error) errors = ty_errs_push(*h.error, errors);
    bool have = false;
    Pos lo = START_POS, hi = START_POS;
    auto cover = [&](Loc l) {
        if (!have || l.start.offset < lo.offset) lo = l.start;
        if (!have || l.end.offset > hi.offset) hi = l.end;
        have = true;
    };
    TyFramePtr top = e.ty_top;
    for (int i = h.ty_reduce < 0 ? 0 : t->prods[h.ty_reduce].n; i > 0; i--) {
        cover(top->loc);
        top = top->below;
    }
    std::optional<Token> la = e.ty_lookahead;
    bool reject = false;
    size_t nest = 0;
    if (la) {
        cover(la->loc);
        if (h.ty_consume) {
            la.reset();
        } else if (e.ty_err_shifts == TY_ERR_SHIFTS) {
            // Recovery just happened and this token still does not fit: discard it
            if (la->kind == 0) reject = true;
            int b = t->brackets[la->kind];
            nest = b > 0 ? e.ty_nest + 1 : b < 0 && e.ty_nest > 0 ? e.ty_nest - 1 : e.ty_nest;
            la.reset();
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
            // Default reduction: the state can only reduce, so finish that phrase instead of discarding it
            Env env = e;
            ty_cut(env, top);
            SyntaxError err;
            std::optional<Env> next = ty_reduce(env, (size_t)red, err);
            if (next) {
                top = next->ty_top;
            } else {
                errors = ty_errs_push(std::move(err), errors);
                for (int i = 0; i < t->prods[red].n; i++) {
                    cover(top->loc);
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
        cover(top->loc);
        top = top->below;
        popped = true;
    }
    if (reject) return std::nullopt;
    if (!have) lo = hi = top->loc.end;
    Env after = e;
    StackValue ev;
    ty_put(*e.ty_arena, ev, ErrorValue::of(*e.ty_arena, h.ty_info));
    ty_cut(after, top);
    ty_push(after, (size_t)code, std::move(ev), Loc{lo, hi}, top);
    after.ty_lookahead = std::move(la);
    after.ty_err_shifts = TY_ERR_SHIFTS;
    after.ty_nest = nest;
    after.ty_errors = std::move(errors);
    return Checkpoint(Shifting{e, std::move(after)});
}

static Checkpoint ty_recover(const HandlingError& h) {
    TyErrs errors;
    if (auto cp = ty_try_recover(h, errors)) return std::move(*cp);
    std::vector<SyntaxError> errs = ty_errs_list(errors);
    SyntaxError first = errs.empty() ? h.ty_info : errs[0];
    return Checkpoint(Rejected{std::move(first), std::move(errs)});
}

/// A stack of the search: the frames of the parser from base down, and states above them. Copying it doesn't
/// copy the parser's stack, whose depth the input decides.
struct TyRStack {
    const TyFrame* base;
    std::vector<size_t> st = {};

    size_t top() const { return st.empty() ? base->state : st.back(); }
    void push(size_t state) { st.push_back(state); }
    void pop(size_t n) {
        for (; n && !st.empty(); n--) st.pop_back();
        for (; n; n--) base = base->below.get();
    }
};

/// Feed a terminal on a stack of states, in place: 0 after a shift, 1 on accept, 2 on an error or without a
/// budget.
static int ty_repair_step(const TyParseTables* t, TyRStack& s, int kind, long& budget) {
    for (;;) {
        int32_t code;
        budget--;
        if (!ty_action(t, s.top(), kind, &code) || budget < 0) return 2;
        if (code == -1) return 1;
        if (code >= 0) {
            s.push((size_t)code);
            return 0;
        }
        const TyProd* p = &t->prods[-code - 2];
        s.pop((size_t)p->n);
        s.push(ty_goto(t, s.top(), p->lhs));
    }
}

/// Whether terminal `kind` is in the category that starts at `at` in `cats`
static bool ty_in_category(const TyParseTables* t, int at, int kind) {
    for (int i = 0; i < (int)t->cats[at + 1]; i++)
        if ((int)t->cats[at + 2 + i] == kind) return true;
    return false;
}

/// Recovery drops tokens until one fits, but not past the end of what has the error:
/// - if the token closes the brackets around it, what has the error goes, and the parser continues inside
///   the brackets without it;
/// - if the token cannot be in these brackets, they were not closed, and the parser continues where it takes
///   the token outside of them, after an error symbol in place of what has the brackets if it takes one there.
///
/// Nothing if this is not so.
static std::optional<Env> ty_leave(const HandlingError& h) {
    const Env& e = h.env;
    const TyParseTables* t = e.ty_tables;
    if (!e.ty_lookahead || h.ty_consume || h.ty_reduce >= 0 || h.error || e.ty_err_shifts != TY_ERR_SHIFTS || e.ty_nest > 0) return std::nullopt;
    const int kind = e.ty_lookahead->kind;
    const bool closes = t->brackets[kind] == -1;
    if (!closes && !t->recovers) return std::nullopt;
    long budget = TY_TRIAL_STEPS;
    std::vector<int> closed;
    // Whether the parser is outside of the brackets around the error
    bool left = false;
    Loc loc = e.ty_top->loc;
    for (TyFramePtr top = e.ty_top->below; top && budget > 0; top = top->below) {
        budget--;
        if (closes) {
            TyRStack s{top.get()};
            if (ty_repair_step(t, s, kind, budget) != 2) {
                Env env = e;
                ty_cut(env, top);
                return env;
            }
        }
        int32_t code;
        if ((closes || left) && ty_action(t, top->state, 1, &code) && code >= 0) {
            TyRStack s{top.get()};
            s.push((size_t)code);
            if (ty_repair_step(t, s, kind, budget) != 2) {
                Env env = e;
                StackValue ev;
                ty_put(*e.ty_arena, ev, ErrorValue::of(*e.ty_arena, h.ty_info));
                ty_cut(env, top);
                ty_push(env, (size_t)code, std::move(ev), loc, top);
                return env;
            }
        }
        const TyErrInfo& err = t->errors[t->state_error[top->state]];
        const int b = err.bracket;
        if (b < 0) {
            closed.push_back(-b);
        } else if (b > 0 && !closed.empty() && closed.back() == b) {
            closed.pop_back();
        } else if (b > 0) {
            if (!closed.empty() || !t->recovers || b == kind || ty_in_category(t, err.inside, kind)) return std::nullopt;
            left = true;
        }
        if (top->loc.start.offset < loc.start.offset) loc.start = top->loc.start;
        if (top->loc.end.offset > loc.end.offset) loc.end = top->loc.end;
    }
    return std::nullopt;
}

/// Feed a token whose kind the grammar has.
static Checkpoint ty_offer(Env e, Token tok) {
    if (tok.kind == 1) {
        // An error token from the lexer has already been diagnosed: record it as is
        e.ty_errors = ty_errs_push(ty_token_error(tok), e.ty_errors);
    }
    e.ty_lookahead = std::move(tok);
    //@fx
    e.ty_read = 0;
    e.ty_before.reset();
    //@end
    return ty_decide(std::move(e));
}
//@fx

/// Offer a token that a repair makes up: it is plain, whatever its guards say
static Checkpoint ty_offer_plain(Env e, Token tok) {
    e.ty_read = tok.kind + 1;
    e.ty_before.reset();
    e.ty_lookahead = std::move(tok);
    return ty_decide(std::move(e));
}
//@end

Checkpoint Checkpoint::offer(Token tok) const {
    const InputNeeded* in = std::get_if<InputNeeded>(&v_);
    if (!in) std::abort();
    ty_check_token(in->env.ty_tables->num_terms, *in->env.ty_arena, tok);
    return ty_offer(in->env, std::move(tok));
}

Checkpoint Checkpoint::with_max_depth(size_t max_depth) const {
    const InputNeeded* in = std::get_if<InputNeeded>(&v_);
    if (!in) std::abort();
    Env env = in->env;
    env.ty_max_depth = ty_max_depth(max_depth);
    return Checkpoint(InputNeeded{std::move(env)});
}

Checkpoint Checkpoint::resume() const {
    if (const Shifting* s = std::get_if<Shifting>(&v_)) return ty_decide(s->after);
    if (const AboutToReduce* r = std::get_if<AboutToReduce>(&v_)) {
        SyntaxError err;
        std::optional<Env> next = ty_reduce(r->env, r->production, err);
        if (next) return ty_decide(std::move(*next));
        return ty_handling(r->env, err, err, (int)r->production, false);
    }
    if (const HandlingError* h = std::get_if<HandlingError>(&v_)) {
        if (auto env = ty_leave(*h)) return ty_decide(std::move(*env));
        return ty_recover(*h);
    }
    std::abort();
}

/// The stack of the fast loop: parallel arrays, so that the values and locations of a
/// production's right-hand side are contiguous and the action reads them in place.
struct TyStack {
    /// A state, and how deep the value there is nested
    struct Slot {
        uint32_t state, depth;
    };
    std::vector<Slot> slots;
    std::vector<StackValue> vals;
    std::vector<Loc> locs;
    void push(size_t s, StackValue&& v, Loc l, uint32_t depth) {
        slots.push_back(Slot{(uint32_t)s, depth});
        vals.push_back(std::move(v));
        locs.push_back(l);
    }
    void resize(size_t n) {
        slots.resize(n);
        vals.resize(n);
        locs.resize(n);
    }
    size_t size() const { return slots.size(); }
};

//@plain
//- /// The persistent Env of a stack held in a vector
//- static Env ty_env_of(Arena& a, const TyParseTables* t, const Externs* x, const TyStack& st, std::optional<Token> la, uint32_t max_depth) {
//-     TyFramePtr top;
//-     for (size_t k = 0; k < st.size(); k++) top = ty_frame(st.slots[k].state, st.vals[k], st.locs[k], top, false, st.slots[k].depth);
//-     Env e;
//-     e.ty_arena = &a;
//-     e.ty_tables = t;
//-     e.ty_top = std::move(top);
//-     e.ty_lookahead = std::move(la);
//-     e.ty_externs = x;
//-     e.ty_max_depth = max_depth;
//-     return e;
//- }
//-
//@end
//@fx
/// Whether the parser can shift a terminal after the reductions that it causes, on the states of the stack
static bool ty_shiftable(const TyParseTables* t, const std::vector<TyStack::Slot>& states, int kind) {
    // The stack is the first n of states, then more
    size_t n = states.size();
    std::vector<size_t> more;
    for (;;) {
        int32_t code;
        if (!ty_action(t, more.empty() ? (size_t)states[n - 1].state : more.back(), kind, &code)) return false;
        if (code >= -1) return true;
        const TyProd* p = &t->prods[-code - 2];
        const size_t above = std::min((size_t)p->n, more.size());
        more.resize(more.size() - above);
        n -= (size_t)p->n - above;
        more.push_back(ty_goto(t, more.empty() ? (size_t)states[n - 1].state : more.back(), p->lhs));
    }
}

/// The parsing loop without checkpoints: the stack is a vector and no intermediate states are
/// built. Returns true on acceptance (value set), and false at the first error. (`Src` is a `TySource`
/// whose calls are direct)
template <class Src>
static bool ty_fast(Arena& arena, const TyParseTables* t, size_t state, Src& tokens, const Externs* x, uint32_t max_depth, StackValue& value, const TyStates& states) {
//@plain
//- /// The parsing loop without checkpoints: the stack is a vector and no intermediate states are
//- /// built. Returns true on acceptance (value set). At the first error it returns false with cp the
//- /// checkpoint the checkpoint API would have reached there; pending is then a lexer error token still
//- /// to be offered to it (and cp is InputNeeded), or empty. (`Src` is a `TySource` whose calls are direct)
//- template <class Src>
//- static bool ty_fast(Arena& arena, const TyParseTables* t, size_t state, Src& tokens, const Externs* x, uint32_t max_depth, StackValue& value,
//-                     std::optional<Checkpoint>& cp, std::optional<Token>& pending) {
//@end
    TyStack st;
    st.slots.reserve(256);
    st.vals.reserve(256);
    st.locs.reserve(256);
    st.push(state, StackValue(), NO_LOC, 0);
    TyCtx cx{&arena, x, {}, NO_LOC};
    //@fx
    cx.s = states;
    // The terminal as which the token is read, and whether that is decided
    int kind = 0;
    bool decided = false;
    //@end
    const size_t reducing = t->reducing;
    // The next token, once it is read
    const Token* tok = nullptr;
    for (;;) {
        size_t prod;
        //@fx
        size_t at = 0;
        //@end
        if (state >= reducing) {
            prod = t->act_default[state];
        } else {
            if (!tok) {
                tok = &tokens.next();
                //@fx
                if (tok->kind == 1) return false;
                kind = tok->kind;
                decided = false;
                //@plain
                //- if (tok->kind == 1) {
                //-     cp = Checkpoint(InputNeeded{ty_env_of(arena, t, x, st, std::nullopt, max_depth)});
                //-     pending = *tok;
                //-     return false;
                //- }
                //@end
            }
            int32_t code;
            //@fx
            if (!decided && (at = ty_read_step(t, state, kind))) {
                for (size_t i = 1; i <= t->steps[at]; i++) {
                    const int k = (int)(t->steps[at + i] / 2);
                    if (t->steps[at + i] % 2 && !ty_shiftable(t, st.slots, k)) continue;
                    bool holds = false;
                    if (!t->guard(cx, k, &tok->value, tok->loc, holds)) return false;
                    if (holds) {
                        kind = k;
                        break;
                    }
                }
            }
            if (at && t->steps[at] == 0) {
                // Whichever way the token is read
                code = -(int32_t)t->steps[at + 1] - 2;
            } else {
                decided = true;
                if (!ty_action(t, state, kind, &code)) return false;
            }
            //@plain
            //- if (!ty_action(t, state, tok->kind, &code)) {
            //-     cp = ty_decide(ty_env_of(arena, t, x, st, *tok, max_depth));
            //-     return false;
            //- }
            //@end
            if (code >= 0) {
                state = (size_t)code;
                st.push(state, StackValue(tok->value), tok->loc, 0);
                tok = nullptr;
                continue;
            }
            if (code == -1) {
                value = std::move(st.vals.back());
                return true;
            }
            prod = (size_t)(-code - 2);
        }
        const TyProd* p = &t->prods[prod];
        size_t n = (size_t)p->n;
        size_t base = st.size() - n;
        const Loc* l = st.locs.data() + base;
        Loc loc = n > 0 ? ty_covered(l, n) : Loc{st.locs[base - 1].end, st.locs[base - 1].end};
        StackValue out;
        // The action reads its arguments in place; it moves out of them only when it cannot
        // fail (the EBNF actions), so on failure the stack is intact
        const TyStack::Slot* slots = st.slots.data() + base;
        const uint32_t depth = ty_depth(*p, [&](size_t i) { return slots[i].depth; });
        if (depth > max_depth ? !ty_nested_too_deep(cx, max_depth, loc) : !p->fn(cx, st.vals.data() + base, l, loc, out)) {
            //@plain
            //- SyntaxError e = ty_action_error(cx);
            //- cp = ty_handling(ty_env_of(arena, t, x, st, tok ? std::optional<Token>(*tok) : std::nullopt, max_depth), e, e, (int)prod, false);
            //@end
            return false;
        }
        if (n == 1) {
            // In place: the location stays too
            state = ty_goto(t, st.slots[base - 1].state, p->lhs);
            st.slots[base] = TyStack::Slot{(uint32_t)state, depth};
            st.vals[base] = std::move(out);
            continue;
        }
        st.resize(base);
        state = ty_goto(t, st.slots.back().state, p->lhs);
        st.push(state, std::move(out), loc, depth);
    }
}

// ---------------- Repairs ----------------
//
// The same search as the Python runtime: costs 1 to TY_REPAIR_COST, deletions from 0 up, insertions
// depth-first (nonterminals with #[missing] first, then terminals). A repair fits if the parser takes the
// next TY_REPAIR_CHECK tokens after it. Of those of the smallest cost, the one with which it gets furthest
// in the next TY_REPAIR_TOKENS tokens is taken, or else the first. A repair whose value is kept
// (#[repair]) inserts only what has no value or a #[missing] one. The search stops after
// TY_REPAIR_BUDGET shifts and reductions, which are only simulated.

static constexpr int TY_REPAIR_COST = 3;
static constexpr size_t TY_REPAIR_CHECK = 3;
static constexpr size_t TY_REPAIR_TOKENS = 12;
static constexpr long TY_REPAIR_BUDGET = 4000;

/// A symbol a repair inserts: a terminal (nt < 0) or a nonterminal with its value (in tok).
struct TyInsert {
    int nt;
    Token tok;
};

/// The tokens a repair has looked at, which the parser reads before it asks for more
struct TyAhead {
    TySource& src;
    std::deque<Token> buf = {};

    /// The next token of the source, and EOF after the last one. (That may have been made an ERROR token.)
    Token read() {
        if (std::optional<Pos> end = src.ended()) return Token{0, StackValue(), Loc{*end, *end}, std::string_view()};
        return src.next();
    }
    Token next() {
        if (buf.empty()) return read();
        Token t = std::move(buf.front());
        buf.pop_front();
        return t;
    }
    const Token& peek(size_t k) {
        while (buf.size() <= k) buf.push_back(read());
        return buf[k];
    }
};

/// The stack that a repair is tried on. A GLR parser has a TyGlrTrial, for all that are alive.
struct TyLrTrial {
    using Top = TyRStack;
    const TyParseTables* t;

    /// Feed a terminal: 0 after a shift, 1 on accept, 2 on an error or without a budget
    int step(TyRStack& s, int kind, long& budget) const { return ty_repair_step(t, s, kind, budget); }
    /// Push a nonterminal. False if it has no place there
    bool push(TyRStack& s, int nt) const {
        int32_t to = ty_goto_opt(t, s.top(), nt);
        if (to >= 0) s.push((size_t)to);
        return to >= 0;
    }
    /// What was made since a mark is no longer used
    size_t mark() const { return 0; }
    void undo(size_t) const {}
};

template <class Trial>
struct TyRepair {
    using Top = typename Trial::Top;
    Trial trial;
    const std::vector<Token>* toks;
    std::vector<int> cands;
    long budget = TY_REPAIR_BUDGET;
    std::vector<int> seq = {};
    /// The best repair so far: the token that it gets to (0: there is none), how many tokens it deletes,
    /// and the symbols it inserts (a terminal k as k, a nonterminal n as -n - 1)
    size_t best = 0, deleted = 0;
    std::vector<int> inserted = {};

    //@fx
    /// The token that the parser gets to from token i, if a token is taken in any reading
    size_t reach(const Top& st, size_t i) {
        const size_t n = toks->size();
        size_t far = i;
        if (i == n) return n;
        for (int k : ty_readings(trial.t, (*toks)[i].kind)) {
            Top s = st;
            const int res = trial.step(s, k, budget);
            if (res != 2) far = std::max(far, res == 1 ? n : reach(s, i + 1));
            if (far == n) break;
        }
        return far;
    }

    //@end
    /// Look at a repair, whose insertions are in seq. True if none can be better
    bool check(Top s, size_t d) {
        const size_t n = toks->size();
        //@fx
        const size_t i = reach(s, d);
        //@plain
        //- size_t i = d;
        //- while (i < n) {
        //-     int res = trial.step(s, (*toks)[i].kind, budget);
        //-     if (res == 2) break;
        //-     i = res == 1 ? n : i + 1;
        //- }
        //@end
        if ((i >= d + TY_REPAIR_CHECK || i == n) && i > best) {
            best = i;
            deleted = d;
            inserted = seq;
        }
        return i == n;
    }

    /// True if the search is over
    bool dfs(const Top& st, int left, size_t d) {
        const size_t mark = trial.mark();
        if (left == 0) {
            bool end = check(st, d);
            trial.undo(mark);
            return end;
        }
        for (int c : cands) {
            if (budget <= 0) return true;
            Top s = st;
            bool ok;
            if (c >= 0) {
                ok = trial.step(s, c, budget) == 0;
            } else {
                budget--;
                ok = trial.push(s, -c - 1);
            }
            if (ok) {
                seq.push_back(c);
                if (dfs(s, left - 1, d)) return true;
                seq.pop_back();
            }
            trial.undo(mark);
        }
        return false;
    }

    void search(const Top& st) {
        for (int cost = 1; cost <= TY_REPAIR_COST && best == 0; cost++) {
            for (int d = 0; d <= cost; d++) {
                if (d > 0 && ((size_t)d >= toks->size() || (*toks)[(size_t)d - 1].kind == 0)) break;
                if (dfs(st, cost - d, (size_t)d)) return;
            }
        }
    }
};

/// Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
/// input repairs.
static bool ty_unfit(const Env& env) {
    int32_t code;
    //@fx
    const int kind = env.ty_read - 1;
    if (kind < 0) return false;
    //@plain
    //- const int kind = env.ty_lookahead ? env.ty_lookahead->kind : 0;
    //@end
    return env.ty_lookahead && env.ty_top->state < env.ty_tables->reducing && !ty_action(env.ty_tables, env.ty_top->state, kind, &code);
}

/// Look for a repair before the token la. If there is one, ins gets what it inserts, tokens what is read after
/// that, and the result says what it does. `keep`: the value is kept.
template <class Trial>
static std::optional<std::string> ty_apply_repair(Arena* arena, const Externs* x, const TyParseTables* t, bool keep, Trial trial, const typename Trial::Top& top,
                                                  const Token& la, TyAhead& tokens, std::vector<TyInsert>& ins) {
    std::vector<Token> toks;
    toks.push_back(la);
    while (toks.size() < TY_REPAIR_TOKENS && toks.back().kind != 0) {
        const Token& tk = tokens.peek(toks.size() - 1);
        if (tk.kind == 1) break;
        toks.push_back(tk);
    }
    TyRepair<Trial> r{trial, &toks, {}};
    for (size_t k = 0; keep && k < t->repair_nts_len; k++) r.cands.push_back(-t->repair_nts[2 * k] - 1);
    for (size_t k = 2; k < t->repair_terms_len; k++)
        if (t->repair_terms[k] != -1 && !(keep && t->repair_terms[k] == -3)) r.cands.push_back((int)k);
    r.search(top);
    if (r.best == 0) return std::nullopt;
    const size_t d = r.deleted;
    Pos at = toks[d].loc.start;
    Loc loc{at, at};
    std::vector<TyInsert> inserted;
    for (int c : r.inserted) {
        TyCtx cx{arena, x, {}, NO_LOC};
        StackValue value;
        int prod = -1;
        if (c >= 0) {
            prod = keep ? t->repair_terms[c] : -1;
        } else {
            for (size_t j = 0; j < t->repair_nts_len; j++)
                if (t->repair_nts[2 * j] == -c - 1) prod = t->repair_nts[2 * j + 1];
        }
        if (prod >= 0 && !t->prods[prod].fn(cx, nullptr, nullptr, loc, value)) return std::nullopt;
        inserted.push_back(TyInsert{c >= 0 ? -1 : -c - 1, Token{c >= 0 ? c : 0, std::move(value), loc, std::string_view()}});
    }
    ins = std::move(inserted);
    if (d == 0) tokens.buf.push_front(la);
    for (size_t k = 1; k < d; k++) tokens.buf.pop_front();
    std::string del, add;
    for (size_t k = 0; k < d; k++) del += (k ? " " : "") + ty_text(toks[k].kind == 0 ? "end of input" : t->term_names[toks[k].kind]);
    for (int k : r.inserted) add += (add.empty() ? "" : " ") + ty_text(k >= 0 ? t->term_names[k] : t->nt_names[-k - 1]);
    return del.empty() ? ty_msg("inserting {0}", {add}) : add.empty() ? ty_msg("deleting {0}", {del}) : ty_msg("replacing {0} with {1}", {del, add});
}

static SyntaxError ty_repaired(SyntaxError info, bool keep, const std::string& how) {
    if (!keep) return info;
    return ty_error(info.loc, ty_msg("{0} (repaired by {1})", {ty_said(info), how}), info.expected, info.found);
}

/// The parser after a repair of the error of h, or nothing (see _try_repair in the Python runtime).
/// `keep`: the value is kept. The lookahead is the token before the next one (a repair is not tried while
/// inserted symbols are pending); the next one is then the first token not deleted.
static std::optional<Env> ty_try_repair(const HandlingError& h, bool keep, TyAhead& tokens, std::vector<TyInsert>& ins) {
    const Env& e = h.env;
    const TyParseTables* t = e.ty_tables;
    auto how = ty_apply_repair(e.ty_arena, e.ty_externs, t, keep, TyLrTrial{t}, TyRStack{e.ty_top.get()}, *e.ty_lookahead, tokens, ins);
    if (!how) return std::nullopt;
    Env c = e;
    if (h.error) c.ty_errors = ty_errs_push(ty_repaired(*h.error, keep, *how), c.ty_errors);
    c.ty_lookahead.reset();
    ty_cut(c, c.ty_top);
    return c;
}

/// What a parse gives: the value, if there is one, and the errors
struct TyOutcome {
    std::optional<StackValue> value;
    std::vector<SyntaxError> errors;
};

/// The parser without the lookahead. What follows from that is not reported for some tokens
static Env ty_leave_out(Env e) {
    e.ty_lookahead.reset();
    e.ty_err_shifts = TY_ERR_SHIFTS;
    return e;
}

/// Whether there are as many errors as the caller wants: out is then those
static bool ty_full(const Checkpoint& cp, size_t max, std::vector<SyntaxError>& out) {
    const Env* env = nullptr;
    const SyntaxError* last = nullptr;
    if (const auto* n = cp.get_if<InputNeeded>()) env = &n->env;
    if (const auto* r = cp.get_if<AboutToReduce>()) env = &r->env;
    if (const auto* s = cp.get_if<Shifting>()) env = &s->after;
    if (const auto* h = cp.get_if<HandlingError>()) {
        env = &h->env;
        if (h->error) last = &*h->error;
    }
    if (!env || (env->ty_errors ? env->ty_errors->count : 0) + (last ? 1 : 0) < max) return false;
    out = env->errors();
    if (last) out.push_back(*last);
    if (out.size() > max) out.erase(out.begin() + (ptrdiff_t)max, out.end());
    return true;
}

/// The rest of a parse, from the first error on.
///
/// With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is tried
/// first. If neither helps, the parser still goes on to find more errors, but there is no value then: it
/// leaves out a token of a lexical error, does without the value of an action that failed, and makes up
/// tokens where one is missing. Actions run only where all their values are there.
static TyOutcome ty_go_on(const TyParseTables* t, Checkpoint cp, TySource& src, size_t max) {
    TyAhead tokens{src};
    // Symbols a repair inserts: offered before reading on
    std::vector<TyInsert> ins;
    size_t iins = 0;
    // The token after a repair is not repaired again: an action may fail there, and the parser would
    // find the same repair for ever. So this counts the tokens offered since the last repair.
    size_t since = 2;
    // The token being shifted is made up
    bool is_void = false;
    // There is no value at the end
    bool lost = false;
    std::vector<SyntaxError> full;
    for (;;) {
        if (ty_full(cp, max, full)) return TyOutcome{std::nullopt, std::move(full)};
        if (const InputNeeded* in = cp.get_if<InputNeeded>()) {
            if (iins < ins.size()) {
                const TyInsert& s = ins[iins++];
                if (s.nt >= 0) {
                    // If an action failed since the repair, the stack may be another one, where the nonterminal has no place
                    const int32_t to = ty_goto_opt(t, in->env.ty_top->state, s.nt);
                    if (to < 0) continue;
                    Env e = in->env;
                    ty_push(e, (size_t)to, s.tok.value, s.tok.loc, e.ty_top);
                    cp = ty_decide(std::move(e));
                } else {
                    is_void = lost;
                    //@fx
                    cp = ty_offer_plain(in->env, s.tok);
                    //@plain
                    //- cp = ty_offer(in->env, s.tok);
                    //@end
                }
                continue;
            }
            since++;
            cp = ty_offer(in->env, tokens.next());
            continue;
        }
        if (const HandlingError* h = cp.get_if<HandlingError>()) {
            const bool may = !h->ty_consume && since >= 2 && iins == ins.size() && ty_unfit(h->env);
            std::optional<Env> next;
            if (may && t->repair) next = ty_try_repair(*h, true, tokens, ins);
            if (next) {
                iins = since = 0;
                cp = Checkpoint(InputNeeded{std::move(*next)});
                continue;
            }
            if ((next = ty_leave(*h))) {
                cp = ty_decide(std::move(*next));
                continue;
            }
            if (t->recovers) {
                TyErrs errors;
                if (auto r = ty_try_recover(*h, errors)) {
                    cp = std::move(*r);
                    continue;
                }
            }
            lost = true;
            if (h->ty_consume) {
                cp = Checkpoint(InputNeeded{ty_leave_out(h->env)});
            } else if (h->ty_reduce >= 0) {
                cp = ty_decide(ty_reduce_void(*h));
            } else if (may && (next = ty_try_repair(*h, false, tokens, ins))) {
                iins = since = 0;
                cp = Checkpoint(InputNeeded{std::move(*next)});
            } else {
                cp = ty_recover(*h);
            }
            continue;
        }
        if (const Accepted* a = cp.get_if<Accepted>()) return TyOutcome{lost ? std::nullopt : std::optional<StackValue>(a->value), a->errors};
        if (const Rejected* rj = cp.get_if<Rejected>()) {
            full = rj->errors;
            if (full.size() > max) full.erase(full.begin() + (ptrdiff_t)max, full.end());
            return TyOutcome{std::nullopt, std::move(full)};
        }
        const Shifting* s = cp.get_if<Shifting>();
        if (s && is_void) {
            is_void = false;
            Env e = s->after;
            ty_push(e, e.ty_top->state, StackValue(), e.ty_top->loc, e.ty_top->below, true);
            cp = ty_decide(std::move(e));
            continue;
        }
        cp = cp.resume();
    }
}

//@fx
/// Parse, and go on after errors, up to `max` of them (0: the default).
///
/// In the fast loop there is one version of the states of the handlers, the current one. To go on after an
/// error takes those there were at every frame of the stack, so the parse starts again, with the loop that
/// keeps them. (Actions and conversions are pure.)
template <class Src>
[[maybe_unused]] static TyOutcome ty_run(Arena& arena, const TyParseTables* t, size_t state, Src&& tokens, const Externs* x, size_t max, size_t max_depth, const TyStates& states) {
    StackValue value;
    if (ty_fast(arena, t, state, tokens, x, ty_max_depth(max_depth), value, states)) return TyOutcome{std::move(value), {}};
    tokens.restart();
    return ty_go_on(t, ty_start(arena, t, state, x, states).with_max_depth(max_depth), tokens, max ? max : TY_MAX_ERRORS);
}
//@plain
//- /// Parse, and go on after errors, up to `max` of them (0: the default).
//- template <class Src>
//- [[maybe_unused]] static TyOutcome ty_run(Arena& arena, const TyParseTables* t, size_t state, Src&& tokens, const Externs* x, size_t max, size_t max_depth) {
//-     StackValue value;
//-     std::optional<Checkpoint> cp;
//-     std::optional<Token> pending;
//-     if (ty_fast(arena, t, state, tokens, x, ty_max_depth(max_depth), value, cp, pending)) return TyOutcome{std::move(value), {}};
//-     if (pending) cp = ty_offer(cp->get_if<InputNeeded>()->env, std::move(*pending));
//-     return ty_go_on(t, std::move(*cp), tokens, max ? max : TY_MAX_ERRORS);
//- }
//@end

// ---------------- GLR ----------------
//
// A graph-structured stack; reductions are recorded as derivations and evaluated after the parse,
// once ambiguities are resolved. See the Python runtime: every language runs the same algorithm.
// Nodes, edges and derivations live in vectors and refer to each other by index.

// The work of the parser is limited: it makes at most `ParseOptions::glr_limit` reductions for each token
// it has read, and for TY_GLR_TOKENS more. (C++ takes about 10 per token.)
static constexpr size_t TY_GLR_LIMIT = 200;
static constexpr uint64_t TY_GLR_TOKENS = 1000;

struct TyGNode {
    size_t state;
    Pos end;
    std::vector<size_t> edges;
    size_t up;  // the last edge that leads here
};

struct TyGDeriv {
    size_t prod;
    std::vector<size_t> kids;
    Pos end;
};

struct TyGEdge {
    size_t above, to;
    size_t up;  // the edge made before this one that leads to the same node
    const Token* leaf;
    std::vector<TyGDeriv> derivs;
    long score;         // number of #[prefer] productions in the best reading (-1: not computed yet)
    size_t best, ties;  // the first of the best readings, and how many there are
    bool done;
    bool is_void;  // no value: it has a token made up to find more errors, or its action failed
    StackValue value;
    Loc loc;
    uint32_t depth;  // of the value
};

struct TyGss {
    std::vector<TyGNode> nodes = {};
    std::vector<TyGEdge> edges = {};
    std::deque<Token> tokens = {};  // (the leaves point to them)

    size_t node(size_t state, Pos end) {
        nodes.push_back(TyGNode{state, end, {}, SIZE_MAX});
        return nodes.size() - 1;
    }

    size_t edge(size_t above, size_t to, const Token* leaf, std::vector<TyGDeriv> derivs) {
        size_t e = edges.size();
        edges.push_back(TyGEdge{above, to, nodes[to].up, leaf, std::move(derivs), -1, 0, 0, false, false, StackValue(), NO_LOC, 0});
        nodes[to].up = e;
        nodes[above].edges.push_back(e);
        return e;
    }

    /// Take back the edges made since there were `n`, and their nodes
    void undo(size_t n) {
        while (edges.size() > n) {
            const size_t above = edges.back().above;
            nodes[edges.back().to].up = edges.back().up;
            edges.pop_back();
            // (A node is made with its first edge)
            if (nodes[above].edges[0] == edges.size()) nodes.erase(nodes.begin() + (std::ptrdiff_t)above, nodes.end());
        }
    }
};

static void ty_glr_actions(const TyParseTables* t, size_t state, int kind, std::vector<int32_t>& out) {
    out.clear();
    int32_t code;
    if (!ty_action(t, state, kind, &code)) return;
    out.push_back(code);
    // The extra actions of (state, kind), by binary search over the sorted triples
    size_t lo = 0, hi = t->extra_len;
    while (lo < hi) {
        size_t mid = (lo + hi) / 2;
        const int32_t* x = t->extra + 3 * mid;
        if ((size_t)x[0] < state || ((size_t)x[0] == state && x[1] < kind)) lo = mid + 1;
        else hi = mid;
    }
    for (size_t k = lo; k < t->extra_len && (size_t)t->extra[3 * k] == state && t->extra[3 * k + 1] == kind; k++) out.push_back(t->extra[3 * k + 2]);
}

/// The search for the paths of a reduction: with `via`, only those through that edge. All edges are
/// older than `bound`, so each path is found once, by its newest edge. `empty` has the edges made at
/// this token that lead to a node of this token (readings of nothing). `work` counts the reductions, of
/// which there may be `max`.
struct TyGWalk {
    struct Job {
        size_t node, prod, via, bound;
    };
    const TyGss& g;
    uint64_t max = 0;
    size_t via = 0, bound = 0;
    std::vector<size_t> empty = {};
    std::vector<size_t> kids = {};
    /// Of ty_glr_reduce: the reductions to do, and the actions of a node
    std::vector<Job> queue = {};
    std::vector<int32_t> acts = {};
    std::vector<std::pair<size_t, std::vector<size_t>>> out = {};
    uint64_t work = 0;

    void walk(size_t node, size_t k) {
        if (k == 0) {
            work++;
            out.emplace_back(node, std::vector<size_t>(kids.rbegin(), kids.rend()));
            return;
        }
        for (size_t e : g.nodes[node].edges) {
            if (e >= bound || work > max) break;
            kids.push_back(e);
            walk(g.edges[e].to, k - 1);
            kids.pop_back();
        }
    }

    /// Walk to `via`: only an edge made at this token leads to a node that it may start from.
    void find(size_t node, size_t k) {
        if (k == 0) return;
        for (size_t e : empty) {
            if (e >= via || work > max) break;
            if (g.edges[e].above != node) continue;
            kids.push_back(e);
            find(g.edges[e].to, k - 1);
            kids.pop_back();
        }
        if (g.edges[via].above != node) return;
        kids.push_back(via);
        walk(g.edges[via].to, k - 1);
        kids.pop_back();
    }
};

/// Make every reduction that terminal `kind` allows on the stacks that end in the nodes `frontier`, and add the
/// nodes they lead to. False if there are too many.
static bool ty_glr_reduce(const TyParseTables* t, TyGss& g, TyGWalk& w, std::vector<size_t>& frontier, int kind) {
    using Job = TyGWalk::Job;
    std::vector<Job>& queue = w.queue;
    std::vector<int32_t>& acts = w.acts;
    queue.clear();
    const size_t live = frontier.size();
    const size_t old_nodes = frontier[0], old_edges = g.edges.size();  // what is older than this token
    const Pos end = g.nodes[old_nodes].end;
    w.empty.clear();
    for (size_t n : frontier) {
        ty_glr_actions(t, g.nodes[n].state, kind, acts);
        for (int32_t code : acts)
            if (code <= -2) queue.push_back(Job{n, (size_t)(-code - 2), SIZE_MAX, old_edges});
    }
    for (size_t qi = 0; qi < queue.size(); qi++) {
        Job job = queue[qi];
        const TyProd& pr = t->prods[job.prod];
        w.via = job.via;
        w.bound = job.bound;
        w.out.clear();
        if (job.via == SIZE_MAX) w.walk(job.node, (size_t)pr.n);
        else w.find(job.node, (size_t)pr.n);
        if (w.work > w.max) return false;
        for (auto& [pred, pkids] : w.out) {
            size_t s2 = ty_goto(t, g.nodes[pred].state, pr.lhs);
            TyGDeriv d{job.prod, std::move(pkids), g.nodes[pred].end};
            size_t m = SIZE_MAX;
            // Not one of the first: if a repair inserted a nonterminal, that is a phrase of its own
            for (size_t i = live; i < frontier.size(); i++)
                if (g.nodes[frontier[i]].state == s2) {
                    m = frontier[i];
                    break;
                }
            if (m == SIZE_MAX) {
                m = g.node(s2, end);
                size_t e = g.edge(m, pred, nullptr, {std::move(d)});
                if (pred >= old_nodes) w.empty.push_back(e);
                frontier.push_back(m);
                ty_glr_actions(t, s2, kind, acts);
                for (int32_t code : acts)
                    if (code <= -2) queue.push_back(Job{m, (size_t)(-code - 2), SIZE_MAX, e + 1});
                continue;
            }
            size_t old = g.nodes[pred].up;
            while (old != SIZE_MAX && old >= old_edges && g.edges[old].above != m) old = g.edges[old].up;
            if (old != SIZE_MAX && old >= old_edges) {
                // Another reading of the same symbol over the same input
                g.edges[old].derivs.push_back(std::move(d));
                continue;
            }
            size_t e = g.edge(m, pred, nullptr, {std::move(d)});
            // Paths through the new edge may allow reductions already done elsewhere: from its
            // node, and from those that readings of nothing lead there from
            for (size_t xn : frontier) {
                if (xn != m && w.empty.empty()) continue;
                ty_glr_actions(t, g.nodes[xn].state, kind, acts);
                for (int32_t code : acts)
                    if (code <= -2 && t->prods[-code - 2].n > 0) queue.push_back(Job{xn, (size_t)(-code - 2), e, e + 1});
            }
            if (pred >= old_nodes) w.empty.push_back(e);
        }
    }
    return true;
}

/// Push a symbol on the stacks that end in `n`: to its state in `next`, or into a new node there.
static void ty_glr_push(TyGss& g, std::vector<size_t>& next, size_t n, size_t state, const Token* leaf, Pos end) {
    size_t m = SIZE_MAX;
    for (size_t xn : next)
        if (g.nodes[xn].state == state) {
            m = xn;
            break;
        }
    if (m == SIZE_MAX) {
        m = g.node(state, end);
        next.push_back(m);
    }
    g.edge(m, n, leaf, {});
}

/// The nodes after a terminal, whose numbers follow each other: none if no stack takes it.
static std::vector<size_t> ty_glr_shift(const TyParseTables* t, TyGss& g, std::vector<int32_t>& acts, const std::vector<size_t>& frontier, int kind, const Token* leaf, Pos end) {
    std::vector<size_t> next;
    for (size_t n : frontier) {
        ty_glr_actions(t, g.nodes[n].state, kind, acts);
        for (int32_t code : acts)
            if (code >= 0) ty_glr_push(g, next, n, (size_t)code, leaf, end);
    }
    return next;
}

/// The same for a nonterminal.
static std::vector<size_t> ty_glr_insert(const TyParseTables* t, TyGss& g, const std::vector<size_t>& frontier, int nt, const Token* leaf, Pos end) {
    std::vector<size_t> next;
    for (size_t n : frontier) {
        int32_t to = ty_goto_opt(t, g.nodes[n].state, nt);
        if (to >= 0) ty_glr_push(g, next, n, (size_t)to, leaf, end);
    }
    return next;
}

/// Whether one of the nodes accepts, or with `any` takes the terminal
static bool ty_glr_has(const TyParseTables* t, const TyGss& g, const std::vector<size_t>& nodes, int kind, bool any) {
    std::vector<int32_t> acts;
    for (size_t n : nodes) {
        ty_glr_actions(t, g.nodes[n].state, kind, acts);
        for (int32_t code : acts)
            if (code == -1 || (any && code >= 0)) return true;
    }
    return false;
}

/// The stacks for a repair, in the graph itself: what is tried is taken back
struct TyGlrTrial {
    using Top = std::vector<size_t>;  // the nodes that the stacks end in
    const TyParseTables* t;
    TyGss* g;

    int step(Top& s, int kind, long& budget) const {
        if (--budget < 0) return 2;
        TyGWalk w{*g, (uint64_t)budget};
        const bool ok = ty_glr_reduce(t, *g, w, s, kind);
        budget -= (long)w.work;
        if (!ok) return 2;
        if (ty_glr_has(t, *g, s, kind, false)) return 1;
        s = ty_glr_shift(t, *g, w.acts, s, kind, nullptr, NO_LOC.end);
        return s.empty() ? 2 : 0;
    }
    bool push(Top& s, int nt) const {
        s = ty_glr_insert(t, *g, s, nt, nullptr, NO_LOC.end);
        return !s.empty();
    }
    size_t mark() const { return g->edges.size(); }
    void undo(size_t mark) const { g->undo(mark); }
};

/// Whether a stack that ends in one of the nodes `from` takes terminal `kind`. Nothing if this takes more than
/// `steps` reductions, which are taken from it.
static std::optional<bool> ty_glr_takes(const TyParseTables* t, TyGss& g, std::vector<size_t> from, int kind, long& steps) {
    const size_t mark = g.edges.size();
    TyGWalk w{g, (uint64_t)steps};
    std::optional<bool> takes;
    if (ty_glr_reduce(t, g, w, from, kind)) takes = ty_glr_has(t, g, from, kind, true);
    steps -= (long)w.work;
    g.undo(mark);
    return takes;
}

/// The first `live` nodes of the frontier are those before the reductions that the token caused:
/// what they take is expected. What was just read is that of the first stack that died.
static SyntaxError ty_glr_syntax_error(const TyParseTables* t, TyGss& g, const std::vector<size_t>& frontier, size_t live, const Token& tok) {
    int kind = tok.kind;
    std::vector<int32_t> acts;
    std::vector<size_t> dead;
    for (size_t n : frontier) {
        ty_glr_actions(t, g.nodes[n].state, kind, acts);
        if (acts.empty()) dead.push_back(n);
    }
    if (dead.empty()) dead = frontier;
    size_t s = g.nodes[dead[0]].state;
    std::string found = kind == 0 ? "end of input" : t->term_names[kind];
    const std::vector<size_t> before(frontier.begin(), frontier.begin() + (std::ptrdiff_t)live);
    std::vector<int> kinds;
    for (int k = 0; k < t->num_terms; k++) {
        long steps = TY_TRIAL_STEPS;
        if (k != 1 && ty_glr_takes(t, g, before, k, steps).value_or(true)) kinds.push_back(k);
    }
    std::vector<size_t> at{s};
    for (size_t n : frontier) at.push_back(g.nodes[n].state);
    const std::string desc = ty_describe(t, at, kinds, kinds).first;
    std::string msg = ty_unexpected(desc, t->errors[t->state_error[s]].ctx, ty_text(found));
    return ty_error(tok.loc, std::move(msg), ty_names_of(t, kinds), std::move(found));
}

static Loc ty_glr_span(const TyGss& g, size_t e) {
    size_t last = e;
    while (!g.edges[last].leaf && !g.edges[last].derivs[0].kids.empty()) last = g.edges[last].derivs[0].kids.back();
    Pos end = g.edges[last].leaf ? g.edges[last].leaf->loc.end : g.edges[last].derivs[0].end;
    // The first token that is not empty
    std::vector<size_t> todo{e};
    while (!todo.empty()) {
        const TyGEdge& ed = g.edges[todo.back()];
        todo.pop_back();
        if (!ed.leaf) {
            todo.insert(todo.end(), ed.derivs[0].kids.rbegin(), ed.derivs[0].kids.rend());
        } else if (!ty_is_empty(ed.leaf->loc)) {
            return Loc{ed.leaf->loc.start, end};
        }
    }
    return Loc{end, end};
}

/// Find the best readings of every edge below `root`, and score it by them: the number of #[prefer]
/// productions they contain. The highest score is the best.
static void ty_glr_scores(const TyParseTables* t, TyGss& g, size_t root) {
    std::vector<std::pair<size_t, bool>> stack{{root, false}};
    while (!stack.empty()) {
        auto [e, ready] = stack.back();
        stack.pop_back();
        if (g.edges[e].score >= 0) continue;
        if (g.edges[e].leaf) {
            g.edges[e].score = 0;
            continue;
        }
        if (!ready) {
            stack.emplace_back(e, true);
            for (const TyGDeriv& d : g.edges[e].derivs)
                for (size_t k : d.kids)
                    if (g.edges[k].score < 0) stack.emplace_back(k, false);
            continue;
        }
        long score = -1;
        size_t best = 0, ties = 0;
        const std::vector<TyGDeriv>& ds = g.edges[e].derivs;
        for (size_t i = 0; i < ds.size(); i++) {
            long s = t->prefer[ds[i].prod] ? 1 : 0;
            for (size_t k : ds[i].kids) s += g.edges[k].score;
            if (s > score) {
                score = s;
                best = i;
                ties = 0;
            }
            if (s == score) ties++;
        }
        g.edges[e].score = score;
        g.edges[e].best = best;
        g.edges[e].ties = ties;
    }
}

/// Gets what the chosen readings are made of: the tokens (true) and productions (false)
struct TySeen {
    virtual void see(bool token, size_t i, Loc loc) = 0;

protected:
    ~TySeen() = default;
};

/// Run the actions of the chosen readings, children first and left to right. What has no value because of an
/// error is void, and so is what it is a part of, whose action does not run. `errors` gets the errors, up to `max`.
static std::optional<StackValue> ty_glr_eval(Arena& arena, const TyParseTables* t, TyGss& g, size_t root, std::vector<SyntaxError>& errors, size_t max,
                                             uint32_t max_depth, const Externs* x, TySeen* seen) {
    // After a syntax error, only the input as repaired may be ambiguous: the first reading does
    const bool first = !errors.empty();
    ty_glr_scores(t, g, root);
    std::vector<size_t> stack{root};
    TyCtx cx{&arena, x, {}, NO_LOC};
    while (!stack.empty()) {
        TyGEdge& e = g.edges[stack.back()];
        if (e.done) {
            stack.pop_back();
            continue;
        }
        if (e.leaf) {
            e.value = e.leaf->value;
            e.loc = e.leaf->loc;
            e.done = true;
            stack.pop_back();
            if (seen) seen->see(true, (size_t)e.leaf->kind, e.loc);
            continue;
        }
        const TyGDeriv& d = e.derivs[e.best];
        if (e.ties > 1 && !first) {
            e.loc = ty_glr_span(g, stack.back());
            const char* name = t->nt_names[t->prods[d.prod].lhs];
            errors.push_back(ty_error(e.loc, ty_msg("ambiguous input: {0} ways to read this as {1}", {std::to_string(e.ties), ty_text(name)}), {}, ""));
            e.is_void = true;
        } else {
            bool waiting = false;
            for (auto it = d.kids.rbegin(); it != d.kids.rend(); ++it) {
                if (!g.edges[*it].done) {
                    stack.push_back(*it);
                    waiting = true;
                }
            }
            if (waiting) continue;
            size_t n = d.kids.size();
            std::vector<StackValue> vals(n);
            std::vector<Loc> locs(n);
            for (size_t k = 0; k < n; k++) {
                const TyGEdge& kid = g.edges[d.kids[k]];
                vals[k] = kid.value;
                locs[k] = kid.loc;
                e.is_void = e.is_void || kid.is_void;
            }
            e.loc = n == 0 ? Loc{d.end, d.end} : ty_covered(locs.data(), n);
            if (seen) seen->see(false, d.prod, e.loc);
            const TyProd& p = t->prods[d.prod];
            if (!e.is_void) e.depth = ty_depth(p, [&](size_t i) { return g.edges[d.kids[i]].depth; });
            if (!e.is_void && (e.depth > max_depth ? !ty_nested_too_deep(cx, max_depth, e.loc) : !p.fn(cx, vals.data(), locs.data(), e.loc, e.value))) {
                // (No error if only what the readings are made of is asked for)
                if (!seen) errors.push_back(ty_action_error(cx));
                e.is_void = true;
                e.depth = 0;
            }
        }
        if (errors.size() >= max && e.is_void) return std::nullopt;
        e.done = true;
        stack.pop_back();
    }
    if (g.edges[root].is_void) return std::nullopt;
    return std::move(g.edges[root].value);
}

/// The GLR parser between two tokens
struct TyGlr {
    Arena& arena;
    const TyParseTables* t;
    TyGss g = {};
    std::vector<size_t> frontier = {};  // the nodes that the stacks end in
    /// The frontier after each symbol that was pushed: its first node, and how many there are. Nothing changes
    /// these nodes, so the parser can go back to any of them.
    std::vector<std::pair<size_t, size_t>> history = {};
    /// For places in it, what error_place found from there (0: not looked at)
    std::vector<size_t> error_places = {};
    /// As in Env
    size_t err_shifts = 0, nest = 0;

    void advance(std::vector<size_t> next) {
        history.emplace_back(next[0], next.size());
        frontier = std::move(next);
    }

    std::vector<size_t> at(size_t place) const {
        std::vector<size_t> nodes;
        for (size_t i = 0; i < history[place].second; i++) nodes.push_back(history[place].first + i);
        return nodes;
    }

    void back(size_t place) {
        history.erase(history.begin() + (std::ptrdiff_t)place + 1, history.end());
        if (error_places.size() > place + 1) error_places.resize(place + 1);
        frontier = at(place);
    }

    /// 1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0
    int bracket(size_t place) const {
        const int b = t->errors[t->state_error[g.nodes[history[place].first].state]].bracket;
        return (b > 0) - (b < 0);
    }

    /// The last place where a stack takes the error symbol, and which is not within brackets that were closed
    /// since. What is found is kept for the places that were looked at, so each is looked at once.
    std::optional<size_t> error_place() {
        error_places.resize(history.size());
        std::vector<size_t> seen;
        size_t found = 1;  // 2 more than the place, 1 if there is none
        for (size_t i = history.size(); i-- > 0;) {
            if (error_places[i]) {
                found = error_places[i];
                break;
            }
            seen.push_back(i);
            long steps = TY_TRIAL_STEPS;
            if (ty_glr_takes(t, g, at(i), 1, steps).value_or(false)) {
                found = i + 2;
                break;
            }
            // Past the brackets that end here
            for (int closed = std::min(bracket(i), 0); closed < 0 && i > 0;) closed += bracket(--i);
        }
        for (size_t i : seen) error_places[i] = found;
        if (found == 1) return std::nullopt;
        return found - 2;
    }

    /// Whether a stack takes the error symbol at the place, and then terminal `kind`, as ty_glr_takes
    std::optional<bool> takes_after_error(size_t place, int kind, long& steps) {
        if (--steps < 0) return std::nullopt;
        const size_t mark = g.edges.size();
        std::vector<size_t> from = at(place);
        TyGWalk w{g, (uint64_t)steps};
        std::optional<bool> takes;
        const bool done = ty_glr_reduce(t, g, w, from, 1);
        steps -= (long)w.work;
        if (done) {
            const std::vector<size_t> next = ty_glr_shift(t, g, w.acts, from, 1, nullptr, NO_LOC.end);
            takes = next.empty() ? false : ty_glr_takes(t, g, next, kind, steps);
        }
        g.undo(mark);
        return takes;
    }

    /// Where the parser goes on if the token ends what has the error, as ty_leave: the place, and whether the
    /// error symbol comes first there.
    std::optional<std::pair<size_t, bool>> leave_place(int kind) {
        const bool closes = t->brackets[kind] == -1;
        if (!closes && !t->recovers) return std::nullopt;
        long steps = TY_TRIAL_STEPS;
        int closed = 0;
        bool left = false;
        for (size_t i = history.size(); i-- > 0;) {
            if (closed == 0 && closes) {
                std::optional<bool> takes = ty_glr_takes(t, g, at(i), kind, steps);
                if (!takes) return std::nullopt;
                if (*takes) return std::make_pair(i, false);
            }
            if (closed == 0 && (closes || left) && i + 1 < history.size()) {
                std::optional<bool> takes = takes_after_error(i, kind, steps);
                if (!takes) return std::nullopt;
                if (*takes) return std::make_pair(i, true);
            }
            if (--steps < 0) return std::nullopt;
            closed += bracket(i);
            if (closed > 0) {
                const TyErrInfo& err = t->errors[t->state_error[g.nodes[history[i].first].state]];
                if (!t->recovers || err.bracket == kind || ty_in_category(t, err.inside, kind)) return std::nullopt;
                closed = 0;
                left = true;
            }
        }
        return std::nullopt;
    }

    /// Go back to the place, and shift the error symbol instead of what was read since and what is at `last`
    void shift_error(size_t place, Loc last, const SyntaxError& info) {
        Pos start = last.start;
        if (place + 1 < history.size()) start = g.edges[g.nodes[history[place + 1].first].edges[0]].leaf->loc.start;
        back(place);
        g.tokens.push_back(Token{1, StackValue(), Loc{start, last.end}, std::string_view()});
        ty_put(arena, g.tokens.back().value, ErrorValue::of(arena, info));
        const Token& error = g.tokens.back();
        TyGWalk w{g, UINT64_MAX};
        ty_glr_reduce(t, g, w, frontier, 1);
        advance(ty_glr_shift(t, g, w.acts, frontier, 1, &error, error.loc.end));
    }

    /// Go back to the last place that takes the error symbol, and shift it instead of what was read since and,
    /// if it is discarded, the token. As ty_try_recover.
    bool recover(const Token& tok, const SyntaxError& info, TyAhead& tokens) {
        // Recovery just happened and this token still does not fit: discard it
        const bool again = tok.kind != 1 && err_shifts == TY_ERR_SHIFTS;
        if (again && tok.kind == 0) return false;
        const std::optional<size_t> to = error_place();
        if (!to) return false;
        const int b = t->brackets[tok.kind];
        if (!again) nest = 0;
        else if (b == 1) nest++;
        else if (b == -1 && nest) nest--;
        shift_error(*to, tok.loc, info);
        err_shifts = TY_ERR_SHIFTS;
        if (!again && tok.kind != 1) tokens.buf.push_front(tok);
        return true;
    }
};

/// Parse with the GLR parser, and go on after errors as ty_go_on, up to `max` of them. `limit`: reductions per
/// token. (0: the default for both.)
[[maybe_unused]] static TyOutcome ty_glr_run(Arena& arena, const TyParseTables* t, size_t state, TySource&& src, const Externs* x, size_t max, size_t limit, size_t max_depth,
                                               TySeen* seen = nullptr) {
    if (!max) max = TY_MAX_ERRORS;
    if (!limit) limit = TY_GLR_LIMIT;
    TyGlr p{arena, t};
    TyGss& g = p.g;
    p.advance({g.node(state, NO_LOC.end)});
    TyGWalk w{g};
    TyAhead tokens{src};
    // Symbols a repair inserts: offered before reading on
    std::vector<TyInsert> ins;
    size_t iins = 0;
    std::vector<SyntaxError> errors;
    // There is no value at the end
    bool lost = false;
    for (uint64_t count = TY_GLR_TOKENS;;) {
        bool made = false;
        if (iins < ins.size()) {
            const TyInsert& s = ins[iins++];
            g.tokens.push_back(s.tok);
            if (s.nt >= 0) {
                p.advance(ty_glr_insert(t, g, p.frontier, s.nt, &g.tokens.back(), s.tok.loc.end));
                continue;
            }
            made = lost;
        } else {
            g.tokens.push_back(tokens.next());
        }
        const Token& tok = g.tokens.back();
        const int kind = tok.kind;
        if (kind == 1) {
            // An error token from the lexer has already been diagnosed
            errors.push_back(ty_token_error(tok));
            if (errors.size() >= max) return TyOutcome{std::nullopt, std::move(errors)};
            if (!t->recovers || !p.recover(tok, errors.back(), tokens)) {
                // Leave it out
                lost = true;
                p.err_shifts = TY_ERR_SHIFTS;
            }
            continue;
        }
        count++;
        w.max = limit <= UINT64_MAX / count ? limit * count : UINT64_MAX;
        const size_t live = p.frontier.size(), mark = g.edges.size();
        if (!ty_glr_reduce(t, g, w, p.frontier, kind)) {
            errors.push_back(ty_error(tok.loc, ty_msg("too ambiguous: gave up after {0} reductions", {std::to_string(w.max)}), {}, ""));
            return TyOutcome{std::nullopt, std::move(errors)};
        }
        if (kind == 0) {
            for (size_t n : p.frontier) {
                if (!ty_glr_has(t, g, {n}, 0, false)) continue;
                std::optional<StackValue> value = ty_glr_eval(arena, t, g, g.nodes[n].edges[0], errors, max, ty_max_depth(max_depth), x, seen);
                if (lost) value.reset();
                return TyOutcome{std::move(value), std::move(errors)};
            }
        }
        const size_t shifted = g.edges.size();
        std::vector<size_t> next = ty_glr_shift(t, g, w.acts, p.frontier, kind, &tok, tok.loc.end);
        if (!next.empty()) {
            for (size_t e = shifted; made && e < g.edges.size(); e++) g.edges[e].is_void = true;
            p.advance(std::move(next));
            if (p.err_shifts) p.err_shifts--;
            continue;
        }
        // No stack takes the token. As in ty_go_on, right after an error this is not reported
        std::optional<SyntaxError> error;
        if (p.err_shifts == 0) error = ty_glr_syntax_error(t, g, p.frontier, live, tok);
        g.undo(mark);
        p.frontier.resize(live);
        if (error && errors.size() + 1 >= max) {
            errors.push_back(std::move(*error));
            return TyOutcome{std::nullopt, std::move(errors)};
        }
        auto repair = [&](bool keep) {
            iins = 0;
            ins.clear();
            auto how = ty_apply_repair(&arena, x, t, keep, TyGlrTrial{t, &g}, p.frontier, tok, tokens, ins);
            g.undo(mark);
            return how;
        };
        if (t->repair) {
            if (auto how = repair(true)) {
                if (error) errors.push_back(ty_repaired(std::move(*error), true, *how));
                continue;
            }
        }
        if (error) errors.push_back(std::move(*error));
        if (p.err_shifts == TY_ERR_SHIFTS && p.nest == 0) {
            if (auto to = p.leave_place(kind)) {
                // What was dropped ends where the last symbol ends
                const Pos end = g.nodes[p.frontier[0]].end;
                if (to->second) p.shift_error(to->first, Loc{end, end}, errors.back());
                else p.back(to->first);
                tokens.buf.push_front(tok);
                continue;
            }
        }
        if (t->recovers && p.recover(tok, errors.back(), tokens)) continue;
        lost = true;
        if (!repair(false)) return TyOutcome{std::nullopt, std::move(errors)};
    }
}

// #if dialects
// ---------------- Other dialects ----------------
//
// After a syntax error the text is read with the tables of the other configurations of the features, the
// nearest first, until one takes all of it. What that one uses and the chosen one does not have is why the
// text is an error: see docs/DESIGN.md §7.7. Reading runs no actions and makes no values but those of
// tokens. Every runtime does the same.

/// A place that needs a condition, by its number: 0 for what is in every dialect
struct TyNote {
    Loc loc;
    size_t when;
};

struct TyDialects {
    // The tables of each configuration, and the number of their states
    const TyParseTables* const* tables;
    const uint32_t* states;
    const TyLexTables* const* lexers;
    size_t configs;
    // What needs condition w at 2 * w ("": nothing to call it), then its text ("": something else is to blame)
    const char* const* whens;
    // holds[when * configs + config]: 1 if it holds
    const uint8_t* holds;
    // The condition of production p at 2 * p, then where it is in the grammar with those of its symbols
    const uint16_t* prods;
    const uint16_t* terms;
    // States of the lexer that accept a skip with a condition, and the condition
    const uint32_t* skips;
    size_t nskips;
    // The configurations to try for each: ntries for all
    const uint8_t* tries;
    size_t ntries;

    bool has(size_t when, size_t config) const { return when == 0 || holds[when * configs + config] != 0; }
    std::string_view what(size_t when) const { return whens[2 * when]; }
    std::string_view text(size_t when) const { return whens[2 * when + 1]; }

    /// Whether the condition a is enough for b
    bool implies(size_t a, size_t b) const {
        for (size_t k = 0; k < configs; k++)
            if (has(a, k) && !has(b, k)) return false;
        return true;
    }

    /// Add a place that needs a condition, unless the chosen dialect has it. If something else that begins there needs one
    /// too, only the stronger one counts, by the better name.
    void note(size_t chosen, std::vector<TyNote>& notes, Loc at, size_t w) const {
        if (has(w, chosen)) return;
        for (TyNote& n : notes) {
            if (n.loc.start.offset != at.start.offset) continue;
            const bool enough = implies(n.when, w), needed = implies(w, n.when);
            if (needed && (!enough || !what(w).empty())) n.when = w;
            if (enough || needed) return;
        }
        notes.push_back(TyNote{at, w});
    }
};

static TyLexer ty_relex(Arena& arena, const TyLexTables* l, std::string_view text, const Externs* x) {
    //@if kept
    return TyLexer(arena, l, text, x, nullptr);
    //@else
    //@- return TyLexer(arena, l, text, x);
    //@end
}

/// A piece of the text that a lexer skips: one match, or all until the lexical context that it enters is left
struct TySkip {
    /// Where it starts and ends
    size_t start, end;
    /// The skips in it that the chosen dialect does not have
    std::vector<TyNote> notes;
};

/// What the lexer skips in the text
static std::vector<TySkip> ty_skips(const TyDialects& d, size_t chosen, const TyLexTables* l, Arena& arena, std::string_view text, const Externs* x) {
    std::vector<TySkip> out;
    TyLexer lexer = ty_relex(arena, l, text, x);
    // The piece that is being read
    std::optional<TySkip> piece;
    //@if contexts
    // How many lexical contexts there are around the piece, and around the last noted skip while its context lasts
    size_t around = 0, noted = SIZE_MAX;
    //@end
    while (lexer.pos.offset < text.size()) {
        const Pos pos = lexer.pos;
        //@if contexts
        size_t state = lexer.first;
        //@else
        //@- size_t state = l->start;
        //@end
        int kind = 0;
        const size_t n = lexer.match_far(pos.offset, kind);
        for (size_t i = 0; i < n; i++) state = ty_lex_step(l, state, text[pos.offset + i]);
        const Pos end = lexer.pos = ty_advance(text.data(), pos, n ? n : 1);
        //@if contexts
        const size_t depth = lexer.stack.size();
        if (kind >= l->special_from) {
            const int* special = l->special[kind - l->special_from];
            kind = special[0];
            if (!lexer.step(special[2], pos)) break;
        }
        //@end
        //@if kept
        const bool skip = kind == 1 || kind >= l->kinds;
        //@else
        //@- const bool skip = kind == 1;
        //@end
        if (!skip) {
            piece.reset();
            //@if contexts
            noted = SIZE_MAX;
            //@end
            continue;
        }
        if (!piece) {
            piece = TySkip{pos.offset, 0, {}};
            //@if contexts
            around = depth;
            //@end
        }
        size_t w = 0;
        for (size_t k = 0; k < d.nskips; k++)
            if (d.skips[2 * k] == state) w = d.skips[2 * k + 1];
        //@if contexts
        if (noted != SIZE_MAX) w = 0;
        //@end
        if (!d.has(w, chosen)) {
            piece->notes.push_back(TyNote{Loc{pos, end}, w});
            //@if contexts
            noted = depth;
            //@end
        }
        //@if contexts
        if (noted != SIZE_MAX && lexer.stack.size() <= noted) noted = SIZE_MAX;
        if (lexer.stack.size() > around) continue;
        //@end
        piece->end = end.offset;
        out.push_back(std::move(*piece));
        piece.reset();
    }
    return out;
}

/// Note the skips of the text as another dialect that the chosen one does not have, unless it skips the same text
static void ty_note_skips(const TyDialects& d, size_t chosen, size_t other, Arena& arena, std::string_view text, const Externs* x, std::vector<TyNote>& notes) {
    if (!d.nskips || d.lexers[chosen] == d.lexers[other]) return;
    const std::vector<TySkip> theirs = ty_skips(d, chosen, d.lexers[other], arena, text, x);
    if (std::all_of(theirs.begin(), theirs.end(), [](const TySkip& p) { return p.notes.empty(); })) return;
    const std::vector<TySkip> mine = ty_skips(d, chosen, d.lexers[chosen], arena, text, x);
    // What the chosen dialect skips without a token between
    size_t start = 0, end = 0, k = 0;
    for (const TySkip& p : theirs) {
        if (p.notes.empty()) continue;
        for (; end < p.end && k < mine.size(); k++) {
            if (mine[k].start != end) start = mine[k].start;
            end = mine[k].end;
        }
        if (start > p.start || end < p.end) notes.insert(notes.end(), p.notes.begin(), p.notes.end());
    }
}

// #end
// #if lr-dialects
/// A symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1; the tokens from
/// `first` to `end` that it stands for; and how many phrases were found up to its end
struct TySpan {
    int sym;
    size_t first, end, upto;
};

/// A phrase of a production that the chosen dialect does not have. `from`: the first phrase in it
struct TyPhrase {
    size_t prod;
    TySpan span;
    std::vector<TySpan> parts;
    size_t from;
};

/// A phrase that the chosen dialect does not have, with the token where it fails (none: its condition says nothing)
struct TyFound {
    size_t phrase;
    std::optional<size_t> at;
};

/// The text read as another dialect, against the tables of the chosen one
struct TyReading {
    const TyDialects& d;
    size_t chosen;
    const TyParseTables* t = d.tables[chosen];
    std::vector<std::pair<int, Loc>> tokens = {};
    /// Inner ones and those further left first
    std::vector<TyPhrase> phrases = {};
    /// The symbols on the stack of the other dialect
    std::vector<TySpan> symbols = {};
    /// Stacks of states: each state with the index of the one below it, the bottom with its own
    std::vector<std::pair<size_t, size_t>> stacks = {};
    /// For each nonterminal, once it is known, a state that can go on after it (or SIZE_MAX). What a phrase can be
    /// does not depend on the state
    std::unordered_map<int, size_t> starts = {};
    /// How many parts were read, at most MAX_READS: that, and that each phrase is explained once, limits the work
    size_t reads = 0;
    static constexpr size_t MAX_READS = 1000;

    /// The other dialect reads the last token, as this terminal
    void shift(int kind) { symbols.push_back(TySpan{kind, tokens.size() - 1, tokens.size(), phrases.size()}); }

    /// The other dialect reads the last symbols by the production, before the token `at`
    void reduce(size_t prod, const TyProd& p, size_t at) {
        const auto first = symbols.end() - (std::ptrdiff_t)p.n;
        TySpan span{-p.lhs - 1, p.n ? first->first : at, at, phrases.size()};
        std::vector<TySpan> parts(first, symbols.end());
        symbols.erase(first, symbols.end());
        if (!d.has(d.prods[2 * prod + 1], chosen)) {
            span.upto++;
            phrases.push_back(TyPhrase{prod, span, std::move(parts), symbols.empty() ? 0 : symbols.back().upto});
        }
        symbols.push_back(span);
    }

    /// What the chosen dialect does not have, at most TY_MAX_ERRORS
    std::vector<TyNote> notes(size_t state) {
        std::vector<TyNote> notes;
        // The first one last
        std::vector<TyFound> todo, inner;
        // Of each phrase: 1 once it was explained, 2 with a token
        std::vector<char> explained(phrases.size());
        read(state, -1, TySpan{0, 0, tokens.size() - 1, phrases.size()}, 0, inner);
        for (;;) {
            todo.insert(todo.end(), inner.rbegin(), inner.rend());
            inner.clear();
            if (todo.empty() || notes.size() >= TY_MAX_ERRORS) return notes;
            const TyFound f = todo.back();
            todo.pop_back();
            // (One that contains it may have it too)
            const char how = f.at ? 2 : 1;
            if (explained[f.phrase] >= how) continue;
            explained[f.phrase] = how;
            const TyPhrase& p = phrases[f.phrase];
            if (f.at) d.note(chosen, notes, p.span.first <= *f.at && *f.at < p.span.end ? tokens[*f.at].second : loc(p.span), d.prods[2 * p.prod]);
            size_t from = p.from;
            for (const TySpan& part : p.parts) {
                if (part.sym >= 0) {
                    d.note(chosen, notes, loc(part), d.terms[part.sym]);
                } else if (size_t s = start(-part.sym - 1); s != SIZE_MAX) {
                    read(s, ty_goto_opt(t, s, -part.sym - 1), part, from, inner);
                } else {
                    // The chosen dialect does not have the nonterminal at all. So its productions are not what is missing,
                    // but for the one with the token
                    inner.push_back(TyFound{part.upto - 1, f.at && part.first <= *f.at && *f.at < part.end ? f.at : std::nullopt});
                }
                from = part.upto;
            }
        }
    }

    size_t start(int nt) {
        const auto [it, added] = starts.emplace(nt, SIZE_MAX);
        for (size_t s = 0; added && it->second == SIZE_MAX && s < d.states[chosen]; s++)
            if (ty_goto_opt(t, s, nt) >= 0) it->second = s;
        return it->second;
    }

    Loc loc(const TySpan& s) const {
        const Pos start = tokens[s.first].second.start;
        return Loc{start, s.end > s.first ? tokens[s.end - 1].second.end : start};
    }

    /// Read the tokens of the span as the chosen dialect does, from the state, up to `goal` (-1: the whole text). Where
    /// that fails, a phrase of the other dialect is why, which counts as read then. Adds these to `found`, each with the
    /// token. `from`: the first phrase in the span.
    void read(size_t state, int32_t goal, const TySpan& span, size_t from, std::vector<TyFound>& found) {
        if (++reads > MAX_READS) return;
        stacks.assign(1, {state, 0});
        // The stack before each token
        std::vector<size_t> before(span.end - span.first + 1);
        size_t i = span.first;
        for (size_t n = 0; n < TY_MAX_ERRORS; n++) {
            for (size_t top; i < span.end; before[++i - span.first] = top) {
                top = before[i - span.first];
                if (!take(top, tokens[i].first, tokens[i].first)) break;
            }
            const int kind = tokens[i].first;
            size_t top = before[i - span.first], k = from;
            if (i == span.end && (goal < 0 ? take(top, 0, 0) : ends(top, (size_t)goal, kind))) return;
            // The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token that it
            // does not have must be in the phrase
            const bool unknown = i < span.end && !d.has(d.terms[kind], chosen);
            for (; k < span.upto; k++) {
                const TySpan& p = phrases[k].span;
                if (p.first > i || p.end < i || (p.end == i && unknown)) continue;
                top = before[p.first - span.first];
                if (take(top, p.sym, tokens[p.first].first)) break;
            }
            if (k == span.upto) return;  // only precedences differ
            found.push_back(TyFound{k, i});
            from = k + 1;
            i = phrases[k].span.end;
            before[i - span.first] = top;
        }
    }

    bool push(size_t& top, int32_t state) {
        stacks.emplace_back((size_t)state, top);
        top = stacks.size() - 1;
        return true;
    }

    /// The stack after the symbol; false if it does not fit. `next`: the terminal that causes the reductions before a
    /// nonterminal
    bool take(size_t& top, int sym, int next) {
        for (int steps = 0; steps < TY_TRIAL_STEPS; steps++) {
            const size_t state = stacks[top].first;
            int32_t code = 0, to = -1;
            const bool any = ty_action(t, state, next, &code);
            if (sym < 0) to = ty_goto_opt(t, state, -sym - 1);
            else if (!any) return false;
            else if (code == -1) return true;
            else to = code;
            if (to >= 0) return push(top, to);
            if (!reduced(top, any, code)) return false;
        }
        return false;
    }

    /// Whether what is on the stack is a phrase that leads to the state `goal`
    bool ends(size_t top, size_t goal, int next) {
        for (int steps = 0; steps < TY_TRIAL_STEPS; steps++) {
            const auto [state, below] = stacks[top];
            if (state == goal && below == 0 && top != 0) return true;
            int32_t code = 0;
            const bool any = ty_action(t, state, next, &code);
            if (!reduced(top, any, code)) return false;
        }
        return false;
    }

    /// The stack after a reduction: by the code, if there is one (`any`) and it is that of a reduction, else by the
    /// production that the state reduces by most often (what follows a phrase may not be possible where it is read here).
    /// False if there is none, or not on this stack.
    bool reduced(size_t& top, bool any, int32_t code) {
        const size_t state = stacks[top].first;
        for (int k = 0; !any || code > -2; k++) {
            if (k == t->num_terms) return false;
            any = ty_action(t, state, k, &code);
            if (any && code <= -2) code = -(int32_t)t->act_default[state] - 2;
        }
        const TyProd& p = t->prods[-code - 2];
        for (int i = 0; i < (int)p.n; i++) {
            if (top == 0) return false;
            top = stacks[top].second;
        }
        const int32_t to = ty_goto_opt(t, stacks[top].first, p.lhs);
        return to >= 0 && push(top, to);
    }
};

//@fx
/// Read the text as the dialect `other` from the start state, and note what the chosen one does not have. False
/// if it is an error there too. The actions run, since what a token is may depend on their effects, and an error of one is
/// an error.
static bool ty_try(const TyDialects& d, size_t chosen, size_t other, size_t state, Arena& arena, std::string_view text, const Externs* x,
                   std::vector<TyNote>& notes, size_t max_depth, const TyStates& states) {
    const TyParseTables* t = d.tables[other];
    TyReading r{d, chosen};
    TyLexer lexer = ty_relex(arena, d.lexers[other], text, x);
    Checkpoint cp = ty_start(arena, t, state, x, states).with_max_depth(max_depth);
    for (;;) {
        if (const auto* needed = cp.get_if<InputNeeded>()) {
            const Token& tok = lexer.next();
            if (tok.kind == 1) return false;
            r.tokens.emplace_back(tok.kind, tok.loc);
            cp = ty_offer(needed->env, tok);
        } else if (const auto* shifting = cp.get_if<Shifting>()) {
            const int kind = shifting->before.ty_read - 1;
            r.tokens.back().first = kind;
            r.shift(kind);
            cp = cp.resume();
        } else if (const auto* reducing = cp.get_if<AboutToReduce>()) {
            r.reduce(reducing->production, t->prods[reducing->production], r.tokens.size() - (reducing->env.ty_lookahead ? 1 : 0));
            cp = cp.resume();
        } else {
            if (!cp.is<Accepted>()) return false;
            const std::vector<TyNote> why = r.notes(state);
            notes.insert(notes.end(), why.begin(), why.end());
            ty_note_skips(d, chosen, other, arena, text, x, notes);
            return true;
        }
    }
}

//@plain
//- /// Read the text as the dialect `other` from the start state, and note what the chosen one does not have. False
//- /// if it is an error there too.
//- static bool ty_try(const TyDialects& d, size_t chosen, size_t other, size_t state, Arena& arena, std::string_view text, const Externs* x,
//-                    std::vector<TyNote>& notes) {
//-     const TyParseTables* t = d.tables[other];
//-     TyReading r{d, chosen};
//-     TyLexer lexer = ty_relex(arena, d.lexers[other], text, x);
//-     std::vector<size_t> stack{state};
//-     for (size_t at = 0;; at++) {
//-         const Token& tok = lexer.next();
//-         if (tok.kind == 1) return false;
//-         r.tokens.emplace_back(tok.kind, tok.loc);
//-         for (;;) {
//-             int32_t code;
//-             if (!ty_action(t, stack.back(), tok.kind, &code)) return false;
//-             if (code == -1) {
//-                 const std::vector<TyNote> why = r.notes(state);
//-                 notes.insert(notes.end(), why.begin(), why.end());
//-                 ty_note_skips(d, chosen, other, arena, text, x, notes);
//-                 return true;
//-             }
//-             if (code >= 0) {
//-                 stack.push_back((size_t)code);
//-                 r.shift(tok.kind);
//-                 break;
//-             }
//-             const TyProd& p = t->prods[-code - 2];
//-             r.reduce((size_t)(-code - 2), p, at);
//-             stack.resize(stack.size() - (size_t)p.n);
//-             stack.push_back(ty_goto(t, stack.back(), p.lhs));
//-         }
//-     }
//- }
//@end

// #end
// #if glr-dialects
/// Read the text as the dialect `other` from the start state, and note what the chosen one does not have. False
/// if it is an error there too. The actions do run: which reading is the best is known only then.
static bool ty_try(const TyDialects& d, size_t chosen, size_t other, size_t state, Arena& arena, std::string_view text, const Externs* x, std::vector<TyNote>& notes, size_t limit,
                   size_t max_depth) {
    struct Noting final : TySeen {
        const TyDialects& d;
        size_t chosen;
        std::vector<TyNote>& notes;

        Noting(const TyDialects& d_, size_t chosen_, std::vector<TyNote>& notes_) : d(d_), chosen(chosen_), notes(notes_) {}
        void see(bool token, size_t i, Loc loc) override {
            if (notes.size() < TY_MAX_ERRORS) d.note(chosen, notes, loc, token ? d.terms[i] : d.prods[2 * i]);
        }
    } seen(d, chosen, notes);
    TyLexer lexer = ty_relex(arena, d.lexers[other], text, x);
    if (!ty_glr_run(arena, d.tables[other], state, std::move(lexer), x, 1, limit, max_depth, &seen).errors.empty()) return false;
    ty_note_skips(d, chosen, other, arena, text, x, notes);
    return true;
}

// #end
// #if dialects
/// Parse the text as the chosen dialect, by `run`. If it is of another one, the errors say so, or with a level it is
/// parsed as that, and `first` gets the reports of that level.
template <class D, class Run>
static TyOutcome ty_run_dialects(const Run& run, const TyDialects& d, size_t chosen, size_t state, Arena& arena, std::string_view text, const Externs* x,
                                 //@fx
                                 const TyStates& states,
                                 //@end
                                 size_t max, size_t limit, size_t max_depth, std::optional<Level> lenient, std::vector<Report<D>>& first) {
    TyOutcome r = run(chosen);
    // (An error that an action made has no `found`)
    const auto made = [](const SyntaxError& e) { return e.found.empty(); };
    if (std::all_of(r.errors.begin(), r.errors.end(), made)) return r;
    const auto before = [](const SyntaxError& a, const SyntaxError& b) { return a.loc.start.offset < b.loc.start.offset; };
    // The first dialect that takes the text with reasons, else the first (only precedences may differ)
    std::optional<size_t> other;
    std::vector<TyNote> notes;
    for (size_t k = 0; k < d.ntries && notes.empty(); k++) {
        const size_t next = d.tries[chosen * d.ntries + k];
        TyScratch scratch(arena);
        // #end
        // #if glr-dialects
        const bool ok = ty_try(d, chosen, next, state, scratch.arena(), text, x, notes, limit, max_depth);
        // #end
        // #if lr-dialects
        (void)limit, (void)max_depth;
        //@fx
        const bool ok = ty_try(d, chosen, next, state, scratch.arena(), text, x, notes, max_depth, states);
        //@plain
        //- const bool ok = ty_try(d, chosen, next, state, scratch.arena(), text, x, notes);
        //@end
        // #end
        // #if dialects
        if (!ok) notes.clear();
        if (ok && (!other || !notes.empty())) other = next;
    }
    if (!other || (notes.empty() && !lenient)) return r;
    std::vector<SyntaxError> why;
    for (const TyNote& n : notes) {
        const std::string when = ty_text(d.text(n.when));
        std::string message = d.what(n.when).empty() ? ty_msg("requires {0}", {when}) : ty_msg("{0} requires {1}", {ty_text(d.what(n.when)), when});
        why.push_back(ty_error(n.loc, std::move(message), {}, ""));
    }
    // (If it is not known why, the errors tell where)
    if (why.empty()) std::remove_copy_if(r.errors.begin(), r.errors.end(), std::back_inserter(why), made);
    std::stable_sort(why.begin(), why.end(), before);
    if (why.size() > TY_MAX_ERRORS) why.erase(why.begin() + (ptrdiff_t)TY_MAX_ERRORS, why.end());
    if (!lenient) {
        std::copy_if(r.errors.begin(), r.errors.end(), std::back_inserter(why), made);
        std::stable_sort(why.begin(), why.end(), before);
        const size_t most = max ? max : TY_MAX_ERRORS;
        if (why.size() > most) why.erase(why.begin() + (ptrdiff_t)most, why.end());
        r.errors = std::move(why);
        return r;
    }
    if (*lenient != Level::None) {
        TyReporter<D> rep{arena};
        for (const SyntaxError& e : why) rep.add(*lenient, std::nullopt, ty_said(e), e.loc);
        first = std::move(rep.out);
    }
    return run(*other);
}

// #end
// ---------------- Actions for EBNF expansions ----------------

/// A list under construction: a reversed linked list in the arena
struct TyBuilder {
    StackValue head;
    TyBuilderPtr tail;
    size_t len;
};

[[maybe_unused]] static bool ty_m_unit(TyCtx&, StackValue*, const Loc*, Loc, StackValue& out) {
    out = Unit{};
    return true;
}

/// The value of a symbol, as it is
template <int I>
[[maybe_unused]] static bool ty_m_pick(TyCtx&, StackValue* v, const Loc*, Loc, StackValue& out) {
    out = v[I];
    return true;
}

[[maybe_unused]] static bool ty_m_nil(TyCtx&, StackValue*, const Loc*, Loc, StackValue& out) {
    out = TyBuilderPtr();
    return true;
}

[[maybe_unused]] static bool ty_m_single(TyCtx& cx, StackValue* v, const Loc*, Loc, StackValue& out) {
    out = TyBuilderPtr(cx.a->make<TyBuilder>(v[0], nullptr, (size_t)1));
    return true;
}

template <int LI, int EI>
[[maybe_unused]] static bool ty_m_cons(TyCtx& cx, StackValue* v, const Loc*, Loc, StackValue& out) {
    TyBuilderPtr tail = ty_get<TyBuilderPtr>(v[LI]);
    out = TyBuilderPtr(cx.a->make<TyBuilder>(v[EI], tail, (tail ? tail->len : 0) + 1));
    return true;
}

template <class T>
[[maybe_unused]] static bool ty_m_freeze(TyCtx& cx, StackValue* v, const Loc*, Loc, StackValue& out) {
    TyBuilderPtr b = ty_get<TyBuilderPtr>(v[0]);
    if (!b) {
        out = List<T>();
        return true;
    }
    size_t n = b->len;
    T* items = cx.a->alloc_n<T>(n);
    size_t k = n;
    for (const TyBuilder* p = b; p; p = p->tail) new (items + --k) T(ty_get<T>(p->head));
    out = List<T>(items, n);
    return true;
}

// ---------------- S-expressions (canonical form for cross-language tests) ----------------

void ty_sexp(std::string& o, int64_t v) { o += std::to_string(v); }

void ty_sexp(std::string& o, bool v) { o += v ? "true" : "false"; }

void ty_sexp(std::string& o, Unit) { o += "()"; }

void ty_sexp(std::string& o, std::string_view s) {
    o += '"';
    for (unsigned char c : s) {
        if (c == '"') {
            o += "\\\"";
        } else if (c == '\\') {
            o += "\\\\";
        } else if (c == '\n') {
            o += "\\n";
        } else if (c == '\t') {
            o += "\\t";
        } else if (c == '\r') {
            o += "\\r";
        } else if (c < 0x20 || c == 0x7f) {
            char tmp[16];
            std::snprintf(tmp, sizeof tmp, "\\u{%x}", c);
            o += tmp;
        } else {
            o += (char)c;
        }
    }
    o += '"';
}

/// Format a float like Python's repr.
void ty_sexp(std::string& o, double f) {
    if (std::isnan(f)) {
        o += "nan";
        return;
    }
    if (std::isinf(f)) {
        o += f > 0 ? "inf" : "-inf";
        return;
    }
    // The shortest representation that reads back as f
    char tmp[64];
    for (int prec = 0; prec < 17; prec++) {
        std::snprintf(tmp, sizeof tmp, "%.*e", prec, f);
        if (std::strtod(tmp, nullptr) == f) break;
    }
    // tmp is [-]d[.ddd]e[+-]xx
    bool neg = tmp[0] == '-';
    char* m = neg ? tmp + 1 : tmp;
    char* e = std::strchr(m, 'e');
    int exp = std::atoi(e + 1);
    *e = 0;
    std::string digits;
    for (char* p = m; *p; p++)
        if (*p != '.') digits += *p;
    while (digits.size() > 1 && digits.back() == '0') digits.pop_back();
    if (neg) o += '-';
    int nd = (int)digits.size();
    if (exp < -4 || exp >= 16) {
        o += digits[0];
        if (nd > 1) {
            o += '.';
            o += digits.substr(1);
        }
        char es[16];
        std::snprintf(es, sizeof es, "e%c%02d", exp < 0 ? '-' : '+', exp < 0 ? -exp : exp);
        o += es;
    } else if (exp < 0) {
        o += "0.";
        o.append((size_t)(-exp - 1), '0');
        o += digits;
    } else if (nd <= exp + 1) {
        o += digits;
        o.append((size_t)(exp + 1 - nd), '0');
        o += ".0";
    } else {
        o += digits.substr(0, (size_t)exp + 1);
        o += '.';
        o += digits.substr((size_t)exp + 1);
    }
}

void ty_sexp(std::string& o, const Loc& l) {
    o += '@';
    o += std::to_string(l.start.line);
    o += ':';
    o += std::to_string(l.start.col);
    o += '-';
    o += std::to_string(l.end.line);
    o += ':';
    o += std::to_string(l.end.col);
}

template <class E>
static void ty_sexp_error(std::string& o, const E& e) {
    o += "{SyntaxError :loc ";
    ty_sexp(o, e.loc);
    o += " :message ";
    ty_sexp(o, std::string_view(e.message));
    o += " :expected ";
    o += '[';
    for (size_t i = 0; i < e.expected.size(); i++) {
        if (i) o += ' ';
        ty_sexp(o, std::string_view(e.expected[i]));
    }
    o += ']';
    o += " :found ";
    ty_sexp(o, std::string_view(e.found));
    o += '}';
}

void ty_sexp(std::string& o, const ErrorValue& e) { ty_sexp_error(o, e); }
void ty_sexp(std::string& o, const SyntaxError& e) { ty_sexp_error(o, e); }

// ---------------------------------------------------------------------------
// end of polypact runtime
// ---------------------------------------------------------------------------
