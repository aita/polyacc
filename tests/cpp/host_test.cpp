// The parser of tests/ocaml/host.polypact with host.types: the output is that of host_test.ml.
#include "host.hpp"

#include <iostream>

using namespace syntax;

static std::string loc(const Span& s) {
    return std::to_string(s.line) + ":" + std::to_string(s.col) + "-" + std::to_string(s.end_line) + ":" + std::to_string(s.end_col);
}

template <class L, class F>
static std::string all(const L& list, const char* between, F f) {
    std::string s;
    for (const auto& x : list) s += (s.empty() ? "" : between) + f(x);
    return s;
}

static std::string expr(const Expr* e);

static std::string arg(const Arg& a) {
    return std::string(a.name.value_or("_")) + "=" + expr(a.value) + " in " + loc(a.where);
}

static std::string expr(const Expr* e) {
    std::string s;
    if (auto* c = std::get_if<Const>(&e->desc)) {
        if (auto* n = std::get_if<IntLit>(c->value)) s = std::to_string(n->value);
        else if (auto* t = std::get_if<StrLit>(c->value)) s = "\"" + t->value + "\"";
        else s = "null";
    } else if (auto* v = std::get_if<Variable>(&e->desc)) {
        s = v->id;
    } else if (auto* b = std::get_if<Expr::Binary>(&e->desc)) {
        s = "(" + expr(b->lhs) + (b->op == stmts::Sign::Plus ? " + " : " - ") + expr(b->rhs) + ")";
    } else {
        auto& f = std::get<Call>(e->desc);
        s = expr(f.callee) + "(" + all(f.args, ", ", arg) + ")";
    }
    return s + "@" + loc(e->span);
}

static std::string stmt(const stmts::Stmt* s) {
    std::string t;
    if (auto* l = std::get_if<stmts::Let>(&s->kind)) t = "let " + l->name + " = " + expr(l->value);
    else if (auto* e = std::get_if<stmts::Eval>(&s->kind)) t = expr(e->value);
    else t = "{" + all(std::get<stmts::Block>(s->kind).body, "; ", stmt) + "}";
    return t + "@" + loc(s->loc);
}

struct Known : host::Externs {
    host::Result<bool, std::string> known(host::Arena&, std::string_view a0, const Expr* a1) const override {
        auto* c = std::get_if<Const>(&a1->desc);
        return a0 == "old" || (c && std::holds_alternative<NullLit>(*c->value));
    }
};

int main() {
    for (const char* text : {"let x = 1 + 2 - y;\n{ f(1, a = \"s\")(null); }", "let old =\n  0 + f(a = 1);", "1 ! 2; a ! b = 3;", "let x = null; 1 +;"}) {
        // The copy lives longer than the arena of the parser
        host::Owned<host::List<const stmts::Stmt*>> ss;
        std::string sexp;
        try {
            host::Arena a;
            auto v = host::parse_stmts(a, text, Known{}).value_or_throw();
            sexp = host::to_sexp(v);
            ss = host::to_owned(v);
        } catch (const host::ParseError& e) {
            for (const auto& x : e.errors) std::cout << x.to_string() << "\n";
            continue;
        }
        for (const stmts::Stmt* s : *ss) std::cout << stmt(s) << "\n";
        std::cout << host::to_sexp(*ss) << "\n";
        if (host::to_sexp(*ss) != sexp) return 1;
    }
    return host::to_sexp(stmts::Sign::Plus) == "Add" ? 0 : 1;
}
