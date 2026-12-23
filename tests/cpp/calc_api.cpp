// C++-specific API tests against the generated calc parser (built with -std=c++17 -Werror and the
// sanitizers).
#include "calc.hpp"

#include <cstdio>
#include <stdexcept>
#include <string>

static int failures = 0;

#define CHECK(cond)                                                                    \
    do {                                                                               \
        if (!(cond)) {                                                                 \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond); \
            failures++;                                                                \
        }                                                                              \
    } while (0)

static void test_typed_result() {
    calc::Arena arena;
    auto r = calc::parse_program(arena, "def f(x) = x * 2; f(1 + 2)");
    CHECK(r.ok());
    const calc::Program& p = *r;
    CHECK(p.defs.size() == 1 && p.defs[0].name == "f");
    CHECK(p.defs[0].params.size() == 1 && p.defs[0].params[0] == "x");
    CHECK(calc::to_string(p.defs[0].loc) == "1:1-1:18");
    const calc::Expr& call = p.main_;
    CHECK(call.is<calc::Expr::Call>());
    const auto& c = call.as<calc::Expr::Call>();
    CHECK(c.fn == "f" && c.args.size() == 1);
    const calc::Expr& b = c.args[0];
    const auto* bin = b.get_if<calc::Expr::Binop>();
    CHECK(bin && bin->op == calc::Binop::Add);
    CHECK(calc::to_string(b.loc()) == "1:21-1:26");
    CHECK(bin->lhs.is<calc::Expr::Num>() && bin->lhs.as<calc::Expr::Num>().f0 == 1);
    CHECK(!b.get_if<calc::Expr::Num>());
    // std::visit over the constructors
    int64_t sum = 0;
    for (const calc::Expr& e : {bin->lhs, bin->rhs}) {
        std::visit(
            [&](const auto& k) {
                if constexpr (std::is_same_v<std::decay_t<decltype(k)>, calc::Expr::Num>) sum += k.f0;
            },
            e.kind());
    }
    CHECK(sum == 3);
}

static void test_errors() {
    calc::Arena arena;
    auto r = calc::parse_program(arena, "1 + * 2");
    CHECK(!r.ok());
    CHECK(r.error().found == "\"*\"");
    CHECK(r.error().to_string() == "1:5: expected an expression after `+`, found \"*\"");
    auto t = calc::try_parse_program(arena, "1 + * 2");
    CHECK(!t.accepted && t.errors.size() == 1 && !t.value && !t.ok());
    t = calc::try_parse_program(arena, "1 + 2");
    CHECK(t.accepted && t.errors.empty() && t.ok());
    CHECK(calc::to_sexp(*t.value) == "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
#if defined(__cpp_exceptions) || defined(__EXCEPTIONS)
    bool thrown = false;
    try {
        calc::parse_program_or_throw(arena, "1 +");
    } catch (const calc::ParseError& e) {
        thrown = true;
        CHECK(std::string(e.what()) == e.error().to_string());
    }
    CHECK(thrown);
    CHECK(calc::to_sexp(calc::parse_program_or_throw(arena, "7").main_) == "(Num 7)");
#endif
    // A lexical error
    auto lx = calc::tokenize(arena, "1 & 2");
    CHECK(lx.size() == 4 && lx[1].kind == calc::TOK_ERROR && lx[3].kind == calc::TOK_EOF);
    CHECK(calc::value_as<calc::SyntaxError>(lx[1].value)->message == "unexpected character '&'");
}

static void test_constructors() {
    using calc::Expr;
    calc::Arena a;
    Expr e(a, Expr::Binop{calc::Binop::Mul, Expr(a, Expr::Num{6}), Expr(a, Expr::Neg{Expr(a, Expr::Var{"x"})})});
    CHECK(calc::to_sexp(e) == "(Binop :op Mul :lhs (Num 6) :rhs (Neg (Var \"x\")))");
    Expr i(a, Expr::If{Expr(a, Expr::Num{1}), Expr(a, Expr::Num{2}), std::nullopt});
    CHECK(calc::to_sexp(i) == "(If (Num 1) (Num 2) None)");
    calc::Loc l{{3, 1, 4}, {5, 1, 6}};
    Expr j = i.with_loc(a, l);
    CHECK(j.loc() == l && i.loc() == calc::NO_LOC && calc::to_sexp(j) == calc::to_sexp(i));
    auto xs = calc::List<std::string_view>::of(a, {"a", "b", "c"});
    CHECK(xs.tail().size() == 2 && xs.tail()[0] == "b" && xs.tail(3).empty() && calc::to_sexp(xs) == "[\"a\" \"b\" \"c\"]");
    CHECK(!Expr());
    CHECK(calc::to_sexp(std::optional<calc::Binop>()) == "None" && calc::to_sexp(std::make_tuple(int64_t(1), 2.5)) == "#(1 2.5)");
}

/// Run the checkpoint loop to the end.
static calc::Checkpoint drive(calc::Arena& arena, calc::Checkpoint cp, const std::string& src) {
    std::vector<calc::Token> toks = calc::tokenize(arena, src);
    size_t i = 0;
    for (;;) {
        if (cp.is<calc::InputNeeded>()) {
            cp = cp.offer(toks[i++]);
        } else if (cp.is<calc::Accepted>() || cp.is<calc::Rejected>()) {
            return cp;
        } else {
            cp = cp.resume();
        }
    }
}

static void test_checkpoints_are_persistent() {
    // Feed "1" and stop before EOF
    calc::Arena arena;
    calc::Checkpoint cp = calc::start_program(arena);
    for (const calc::Token& t : calc::tokenize(arena, "1")) {
        if (t.kind == calc::TOK_EOF) break;
        cp = cp.offer(t);
        while (cp.is<calc::Shifting>() || cp.is<calc::AboutToReduce>()) cp = cp.resume();
    }
    CHECK(cp.is<calc::InputNeeded>());
    calc::Checkpoint saved = cp;
    calc::Checkpoint r1 = drive(arena, saved, "* 3");
    calc::Checkpoint r2 = drive(arena, saved, "- 4");
    CHECK(r1.is<calc::Accepted>() && r2.is<calc::Accepted>());
    CHECK(calc::to_sexp(*calc::value_as<calc::Program>(r1.get_if<calc::Accepted>()->value)) ==
          "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}");
    CHECK(calc::to_sexp(*calc::value_as<calc::Program>(r2.get_if<calc::Accepted>()->value)) ==
          "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}");
    calc::Checkpoint r3 = drive(arena, saved, ")");
    CHECK(r3.is<calc::Rejected>() && r3.get_if<calc::Rejected>()->error.found == "\")\"");

    const calc::Env& env = saved.get_if<calc::InputNeeded>()->env;
    std::vector<std::string> exp = env.expected_tokens();
    CHECK(!exp.empty() && exp[0] == "end of input");
    CHECK(env.acceptable(calc::TOK_PLUS) && !env.acceptable(calc::TOK_NUM));
    auto top = env.top();
    CHECK(top && std::string(top->symbol) == "NUM" && *calc::value_as<int64_t>(top->value) == 1);
    std::vector<calc::Item> items = env.items();
    CHECK(items.size() == 1 && items[0].to_string() == "expr -> NUM .");
    auto popped = env.pop();
    CHECK(popped && std::string(popped->top()->symbol) == "list(def)");
    CHECK(env.stack().size() == 2);
    calc::Checkpoint c0 = calc::start_program(arena);
    const calc::Env& e0 = c0.get_if<calc::InputNeeded>()->env;
    CHECK(!e0.top() && !e0.pop());
}

static void test_arena() {
    // One arena holds several parses; values stay valid until it is reset or destroyed
    calc::Arena arena;
    auto a = calc::parse_program(arena, "1 + 2");
    auto b = calc::parse_program(arena, "def g(y) = y; g(3)");
    CHECK(a.ok() && b.ok());
    CHECK(calc::to_sexp(a->main_) == "(Binop :op Add :lhs (Num 1) :rhs (Num 2))");
    CHECK(b->defs[0].name == "g");
    // The source text is copied into the arena: the input may go away
    calc::Program p;
    {
        std::string src = "def hello(x) = x; hello(1)";
        p = *calc::parse_program(arena, src);
        src.assign(src.size(), '#');
    }
    CHECK(p.defs[0].name == "hello");
    // Moving the arena keeps the values valid
    calc::Arena moved = std::move(arena);
    CHECK(p.defs[0].name == "hello" && calc::to_sexp(a->main_) == "(Binop :op Add :lhs (Num 1) :rhs (Num 2))");
    // reset keeps the memory for the next parses
    size_t cap = moved.capacity();
    CHECK(cap > 0);
    moved.reset();
    CHECK(moved.capacity() > 0 && moved.capacity() <= cap);
    for (int k = 0; k < 100; k++) {
        moved.reset();
        CHECK(calc::parse_program(moved, "1 * (2 + 3)").ok());
    }
    CHECK(moved.capacity() <= cap);
}

static calc::List<int> push(calc::Arena& a, int x, const calc::List<int>& xs) {
    int* p = static_cast<int*>(a.prepend(xs.begin(), xs.size(), sizeof(int), alignof(int)));
    *p = x;
    if (p + 1 != xs.begin())
        for (size_t i = 0; i < xs.size(); i++) p[i + 1] = xs[i];
    return calc::List<int>(p, xs.size() + 1);
}

// `[x, ..xs]` in the arena: the lists share memory, also in an arena that was moved or reset
static void test_prepend() {
    calc::Arena arena;
    for (int round = 0; round < 3; round++) {
        calc::List<int> xs;
        for (int i = 0; i < 100000; i++) xs = push(arena, i, xs);
        CHECK(arena.capacity() < 100000 * sizeof(int) * 16);
        calc::List<int> a = push(arena, -1, xs), b = push(arena, -2, xs), c = push(arena, -3, a);
        calc::List<int> d = push(arena, -4, xs.tail(50000));
        if (round == 0) {
            calc::Arena moved = std::move(arena);
            c = push(moved, -5, c);
            // Nothing of the old arena is known to the new one
            arena = calc::Arena();
            CHECK(push(arena, 7, c)[1] == -5 && push(moved, 8, c)[1] == -5);
            arena = std::move(moved);
        }
        CHECK(a[0] == -1 && b[0] == -2 && c[c.size() - xs.size() - 1] == -1 && d[0] == -4 && d[1] == 49999);
        bool same = true;
        for (int i = 0; i < 100000; i++) same = same && xs[i] == 99999 - i && a[i + 1] == xs[i] && b[i + 1] == xs[i];
        CHECK(same);
        arena.reset();
    }
}

static void test_owned() {
    // to_owned: a copy with its own memory (reference-counted), valid after the arena is gone
    calc::Owned<calc::Program> keep;
    calc::Owned<calc::Expr> sub;
    std::string expect;
    {
        calc::Arena arena;
        auto r = calc::parse_program(arena, "def f(x) = x * 2; f(1 + 2)");
        expect = calc::to_sexp(*r);
        keep = calc::to_owned(*r);
        // The copy is equal (locations included) but separate
        CHECK(calc::to_sexp(*keep) == calc::to_sexp(*r));
        CHECK(keep->defs[0].loc == r->defs[0].loc && keep->main_.loc() == r->main_.loc());
        CHECK(keep->defs[0].name.data() != r->defs[0].name.data());
        sub = keep.sub(keep->main_);
    }
    CHECK(calc::to_sexp(*keep) == expect);
    calc::Owned<calc::Program> copy = keep;  // shares the memory
    keep = calc::Owned<calc::Program>();
    CHECK(copy->defs[0].name == "f" && sub->is<calc::Expr::Call>());
}

int main() {
    test_typed_result();
    test_arena();
    test_prepend();
    test_owned();
    test_errors();
    test_constructors();
    test_checkpoints_are_persistent();
    if (failures) {
        std::fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    std::printf("ok\n");
    return 0;
}
