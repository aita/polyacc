// Types written by hand, for host.types.
#pragma once

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <variant>
#include <vector>

namespace syntax {

namespace stmts {
enum class Sign { Plus, Minus };
}

struct Span {
    int line, col, end_line, end_col;
};

// The constructors in another order than in the spec
struct NullLit {};
struct StrLit {
    std::string value;
};
struct IntLit {
    int64_t value;
};
struct Literal : std::variant<NullLit, StrLit, IntLit> {};

struct Arg;

struct Const {
    const Literal* value;
};
struct Variable {
    std::string_view id;
};
struct Expr;

// A list of the program's own, without a copy
template <class T>
struct Items {
    const T* items = nullptr;
    size_t n = 0;
    Items() = default;
    Items(const T* items, size_t n) : items(items), n(n) {}
    const T* begin() const { return items; }
    const T* end() const { return items + n; }
    size_t size() const { return n; }
};

struct Call {
    const Expr* callee;
    Items<Arg> args;
};

struct Expr {
    struct Binary {
        const Expr* lhs;
        stmts::Sign op;
        const Expr* rhs;
    };
    Span span;
    std::variant<Variable, Const, Binary, Call> desc;
};

struct Arg {
    const Expr* value;
    std::optional<std::string_view> name;
    Span where;
};

} // namespace syntax
