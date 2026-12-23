// The harness for a generated C++ parser: fuzz.c in C++, and copies of the values. tests/fuzz.rs writes
// config.hpp, which includes the parser, names its namespace m, and defines what config.h does but the names.
#include "engine.h"

#include <cstring>
#include <memory>
#include <string>
#include <vector>

#include "config.hpp"

namespace {

template <class Errors>
std::string errors_string(const Errors& errors) {
    std::string s;
    for (const auto& e : errors) {
        s += m::to_sexp(e);
        s += e.to_string();
    }
    return s;
}

void check_tokens(const std::vector<m::Token>& ts, size_t len) {
    size_t at = 0;
    CHECK(!ts.empty() && ts.back().kind == m::TOK_EOF);
    for (const m::Token& t : ts) {
        CHECK(t.loc.start.offset >= at && t.loc.end.offset >= t.loc.start.offset && t.loc.end.offset <= len);
        at = t.loc.end.offset;
        CHECK(std::string(t.text).size() == t.text.size());
    }
}

// Exchange, repeat and drop some tokens; the last one stays EOF
void shuffle(std::vector<m::Token>& ts, Rnd& r) {
    for (uint32_t k = 1 + rnd_below(&r, 4); k > 0 && ts.size() > 1; k--) {
        size_t n = ts.size() - 1, i = rnd_below(&r, n), j = rnd_below(&r, n);
        if (rnd_below(&r, 2)) std::swap(ts[i], ts[j]);
        else ts[i] = ts[j];
        if (rnd_below(&r, 4) == 0) ts.erase(ts.begin() + static_cast<ptrdiff_t>(i));
    }
}

#if CHECKPOINTS
// (Only some environments: the cost grows with the stack and the errors)
void look(const m::Env& env, const std::vector<m::Token>& ts, Rnd& r) {
    if (rnd_below(&r, 32)) return;
    for (const std::string& s : env.expected_tokens()) CHECK(!s.empty());
    env.acceptable(ts[rnd_below(&r, ts.size())].kind);
    const std::vector<m::SyntaxError> errors = env.errors();
    if (!errors.empty()) CHECK(!errors[rnd_below(&r, errors.size())].to_string().empty());
    for (const m::Item& i : env.items(rnd_below(&r, 2) ? std::optional<size_t>(env.state()) : std::nullopt)) {
        CHECK(!i.to_string().empty() && !env.production(i.production).to_string().empty());
    }
    std::vector<m::Element> stack = env.stack();
    size_t depth = 0;
    for (std::optional<m::Env> e = env; e && e->top(); e = e->pop()) {
        depth++;
        CHECK(depth <= stack.size() && stack[stack.size() - depth].state == e->top()->state);
    }
    CHECK(depth == stack.size());
}

struct Saved {
    m::Checkpoint cp;
    size_t next; // the token to offer next
};

// Go on from s to the end, keeping some of the checkpoints on the way
m::Checkpoint finish(Saved s, const std::vector<m::Token>& ts, Rnd& r, std::vector<Saved>* kept) {
    for (size_t steps = 0;; steps++) {
        CHECK(steps < 1000 * (ts.size() + 10));
        if (kept && rnd_below(&r, 4) == 0) {
            if (kept->size() < 8) kept->push_back(s);
            else (*kept)[rnd_below(&r, 8)] = s;
        }
        if (const auto* i = s.cp.get_if<m::InputNeeded>()) {
            look(i->env, ts, r);
            // (EOF again if recovery dropped it)
            s.cp = s.cp.offer(s.next < ts.size() ? ts[s.next++] : ts.back());
            continue;
        }
        if (const auto* i = s.cp.get_if<m::Shifting>()) {
            look(i->before, ts, r);
            look(i->after, ts, r);
        } else if (const auto* i = s.cp.get_if<m::AboutToReduce>()) {
            CHECK(!i->env.production(i->production).to_string().empty());
            look(i->env, ts, r);
        } else if (const auto* i = s.cp.get_if<m::HandlingError>()) {
            if (i->error) CHECK(!i->error->to_string().empty());
            look(i->env, ts, r);
        } else {
            return s.cp;
        }
        s.cp = s.cp.resume();
    }
}

struct End {
    bool accepted = false;
    std::string errors, value;
    bool operator==(const End& o) const {
        // (What a #[check] rejects is accepted there)
        if (accepted != o.accepted && CHECKED) return errors == o.errors;
        return accepted == o.accepted && errors == o.errors && value == o.value;
    }
};

template <class T>
End end_of(const m::Checkpoint& cp) {
    End e;
    if (const auto* a = cp.get_if<m::Accepted>()) {
        const T* v = m::value_as<T>(a->value);
        CHECK(v);
        e = {true, errors_string(a->errors), m::to_sexp(*v)};
    } else {
        e.errors = errors_string(cp.get_if<m::Rejected>()->errors);
    }
    return e;
}
#endif

// A copy with an arena of its own, whose value must be the same after the first arena is gone
struct Copies {
    static constexpr size_t N = 4;
    std::string want[N];
    std::string (*show[N])(const void*) = {};
    std::shared_ptr<void> value[N];

    template <class T>
    void add(size_t i, const T& v, std::string sexp) {
        i %= N;
        want[i] = std::move(sexp);
        value[i] = std::make_shared<m::Owned<T>>(m::to_owned(v));
        show[i] = [](const void* p) { return m::to_sexp(static_cast<const m::Owned<T>*>(p)->get()); };
    }
    void check(size_t i) const {
        i %= N;
        if (value[i]) CHECK(show[i](value[i].get()) == want[i]);
    }
};
Copies copies;

#define START(rule, Rule)                                                                                             \
    void fuzz_##rule(m::Arena& a, std::string_view text, uint8_t selector, Rnd& r) {                                  \
        CONFIG                                                                                                        \
        const auto want = m::try_parse_##rule(a, text PARSE_ARGS);                                                    \
        const std::string errors = errors_string(want.errors), value = want.accepted ? m::to_sexp(*want.value) : "";  \
        if (want.accepted) copies.add(rnd_below(&r, 4), *want.value, value);                                          \
        const auto strict = m::parse_##rule(a, text PARSE_ARGS);                                                      \
        if (strict) CHECK(want.accepted && want.errors.empty() && m::to_sexp(*strict) == value);                      \
        else CHECK(want.errors.empty() ? CHECKED : REPAIRS || m::to_sexp(strict.error()) == m::to_sexp(want.errors[0]));         \
        std::vector<m::Token> ts = m::tokenize(a, text TOKEN_ARGS);                                                   \
        check_tokens(ts, text.size());                                                                                \
        for (int round = 0; round < 2; round++) {                                                                     \
            const auto got = m::try_parse_##rule##_tokens(a, ts PARSE_ARGS);                                          \
            const std::string got_errors = errors_string(got.errors), got_value = got.accepted ? m::to_sexp(*got.value) : ""; \
            if (round == 0) CHECK(got.accepted == want.accepted && got_errors == errors && got_value == value);       \
            else (void)m::parse_##rule##_tokens(a, ts PARSE_ARGS);                                                    \
            WITH_CHECKPOINTS(rule, ts, (End{got.accepted, got_errors, got_value}))                                    \
            shuffle(ts, r);                                                                                           \
        }                                                                                                             \
    }

#if CHECKPOINTS
#define WITH_CHECKPOINTS(rule, ts, want_end)                                                                          \
    {                                                                                                                 \
        using V = std::decay_t<decltype(*want.value)>;                                                                \
        std::vector<Saved> kept;                                                                                      \
        const End end = end_of<V>(finish(Saved{m::start_##rule(a CHECKPOINT_ARGS), 0}, ts, r, &kept));                \
        if (!REPAIRS) CHECK(end == want_end);                                                                         \
        if (!kept.empty()) CHECK(end_of<V>(finish(kept[rnd_below(&r, kept.size())], ts, r, nullptr)) == end);         \
    }
#else
#define WITH_CHECKPOINTS(rule, ts, want_end)
#endif

STARTS(START)

} // namespace

extern "C" void fuzz_one(const uint8_t* data, size_t size) {
    using Run = void (*)(m::Arena&, std::string_view, uint8_t, Rnd&);
#define ENTRY(rule, Rule) fuzz_##rule,
    static constexpr Run starts[] = {STARTS(ENTRY)};
    constexpr size_t N = sizeof starts / sizeof *starts;
    static m::Arena arena;
    static unsigned count;
    if (!size) return;
    Rnd r = rnd_of(data, size);
    // An arena that is reset between inputs, and a new one now and then
    if (count++ % 64 == 63) arena = m::Arena();
    else arena.reset();
    copies.check(count);
    starts[data[0] % N](arena, std::string_view(reinterpret_cast<const char*>(data) + 1, size - 1), static_cast<uint8_t>(data[0] / N), r);
}
