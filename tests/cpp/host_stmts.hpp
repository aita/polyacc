#pragma once

#include "host_ast.hpp"

namespace syntax::stmts {

struct Stmt;

struct Let {
    std::string name;
    const Expr* value;
};
struct Eval {
    const Expr* value;
};
struct Block {
    std::vector<const Stmt*> body;
};

struct Stmt {
    std::variant<Let, Eval, Block> kind;
    Span loc;
};

} // namespace syntax::stmts
