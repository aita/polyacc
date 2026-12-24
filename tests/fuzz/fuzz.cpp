// The harness for a generated C++ parser: fuzz.c in C++, and copies of the values. tests/fuzz.rs writes
// config.hpp, which includes the parser, names its namespace m, and defines what config.h does but the names.
#include "engine.h"

#include <algorithm>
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
    for (const m::LrItem& i : env.items(rnd_below(&r, 2) ? std::optional<size_t>(env.state()) : std::nullopt)) {
        CHECK(!i.to_string().empty() && !env.production(i.production).to_string().empty());
    }
    std::vector<m::StackElement> stack = env.stack();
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
    std::vector<m::SyntaxError> errors;
    std::string value;
    bool operator==(const End& o) const { return accepted == o.accepted && errors_string(errors) == errors_string(o.errors) && value == o.value; }
};

template <class T>
End end_of(const m::Checkpoint& cp) {
    End e;
    if (const auto* a = cp.get_if<m::Accepted>()) {
        const T* v = m::value_as<T>(a->value);
        CHECK(v);
        e = {true, a->errors, m::to_sexp(*v)};
    } else {
        e.errors = cp.get_if<m::Rejected>()->errors;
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

#define START(rule, Rule)                                                                                                            \
    void fuzz_##rule(m::Arena& a, std::string_view text, uint8_t selector, Rnd& r) {                                                 \
        m::ParseOptions options;                                                                                                     \
        CONFIG                                                                                                                       \
        const size_t max_depth = options.max_depth = rnd_depth(&r);                                                                  \
        const auto want = m::parse_##rule(a, text PARSE_ARGS, options);                                                              \
        const std::string errors = errors_string(want.errors), value = want.value ? m::to_sexp(*want.value) : "";                    \
        if (want.value) copies.add(rnd_below(&r, 4), *want.value, value);                                                            \
        const auto result = want.into_result();                                                                                      \
        CHECK(result.ok() == want.ok());                                                                                             \
        if (want.ok()) CHECK(want.value && m::to_sexp(*result) == value);                                                            \
        else CHECK(!result.error().to_string().empty() && (!want.errors.empty() || CHECKED));                                        \
        /* What a text of another dialect requires is told only of a text, and with what the actions said until the parse stopped */ \
        const bool told = errors.find("requires ") != std::string::npos;                                                             \
        /* A parse that stops sooner finds the first of the same errors */                                                           \
        const size_t max = 1 + rnd_below(&r, 5);                                                                                     \
        options.max_errors = max;                                                                                                    \
        const auto some = m::parse_##rule(a, text PARSE_ARGS, options);                                                              \
        CHECK(some.ok() == want.ok());                                                                                               \
        CHECK(told ? !some.errors.empty() && some.errors.size() <= max : some.errors.size() == std::min(max, want.errors.size()));   \
        CHECK(told || bool(some.value) == (want.value && want.errors.size() < max));                                                 \
        if (some.value) CHECK(m::to_sexp(*some.value) == value);                                                                     \
        /* (A repair is told in the message, but not if the parse stops there) */                                                    \
        for (size_t i = 0; !told && i + REPAIRS < some.errors.size(); i++) CHECK(some.errors[i] == want.errors[i]);                  \
        std::vector<m::Token> ts = m::tokenize(a, text TOKEN_ARGS);                                                                  \
        check_tokens(ts, text.size());                                                                                               \
        for (int round = 0; round < 2; round++) {                                                                                    \
            options.max_errors = 0;                                                                                                  \
            const auto got = m::parse_##rule##_tokens(a, ts PARSE_ARGS, options);                                                    \
            const std::string got_value = got.value ? m::to_sexp(*got.value) : "";                                                   \
            /* (The second round has other tokens) */                                                                                \
            if (round == 0) CHECK(bool(got.value) == bool(want.value) && (told || errors_string(got.errors) == errors) && got_value == value);\
            WITH_CHECKPOINTS(rule, ts, got, got_value)                                                                               \
            /* Without EOF at the end, a parse with errors goes on as if it were there */                                            \
            if (ts.size() > 1) {                                                                                                     \
                std::vector<m::Token> open(ts.begin(), ts.end() - 1);                                                                \
                open[0].kind = 1;                                                                                                    \
                open[0].value = m::StackValue();                                                                                          \
                options.max_errors = 1 + rnd_below(&r, 100);                                                                         \
                const size_t n = m::parse_##rule##_tokens(a, open PARSE_ARGS, options).errors.size();                                \
                CHECK(n > 0 && n <= options.max_errors);                                                                             \
            }                                                                                                                        \
            shuffle(ts, r);                                                                                                          \
        }                                                                                                                            \
    }

#if CHECKPOINTS
/* The same with checkpoints, which end at the first error that no `error` rule takes, and again from one that
 * was kept: a checkpoint does not change. (More than 100 errors end the parse alone) */
#define WITH_CHECKPOINTS(rule, ts, got, got_value)                                                                                                             \
    {                                                                                                                                                          \
        using V = std::decay_t<decltype(*want.value)>;                                                                                                         \
        std::vector<Saved> kept;                                                                                                                               \
        const End end = end_of<V>(finish(Saved{m::start_##rule(a CHECKPOINT_ARGS).with_max_depth(max_depth), 0}, ts, r, &kept));                               \
        if (!REPAIRS) {                                                                                                                                        \
            if (end.accepted && end.errors.size() < 100) CHECK(got.value && errors_string(got.errors) == errors_string(end.errors) && got_value == end.value); \
            else CHECK(!got.value && !got.errors.empty() && got.errors[0] == end.errors[0]);                                                                   \
        }                                                                                                                                                      \
        if (!kept.empty()) CHECK(end_of<V>(finish(kept[rnd_below(&r, kept.size())], ts, r, nullptr)) == end);                                                  \
    }
#else
#define WITH_CHECKPOINTS(rule, ts, got, got_value) (void)max_depth;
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
