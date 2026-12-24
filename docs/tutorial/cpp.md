# The tutorial in C++

The programs of the [tutorial](../tutorial.md), step by step, in C++. You need a C++17 compiler,
here `g++`.

Work in the directory where your `calc.polypact` is. To start somewhere in the middle, take the spec
from this directory: [`step5.polypact`](step5.polypact), say, is `calc.polypact` after step 5. The API
is described in the [reference](../reference/cpp.md).

## Step 1

<!-- copy docs/tutorial/step1.polypact calc.polypact -->

The parser is `calc.hpp` and `calc.cpp`, in the namespace `calc`. What it makes lives in an `Arena`,
which belongs to the caller, and is gone with it.

```cpp file=tokens.cpp
#include <iostream>

#include "calc.hpp"

int main() {
    calc::Arena arena;
    for (const calc::Token& t : calc::tokenize(arena, "12 345")) {
        std::cout << t.loc << " " << t.kind << " \"" << t.text << "\"";
        if (const int64_t* n = calc::value_as<int64_t>(t.value)) std::cout << " " << *n;
        std::cout << "\n";
    }
}
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (4 states, 2 productions)
wrote ./calc.cpp (4 states, 2 productions)
$ g++ -std=c++17 -Wall -Wextra -o tokens tokens.cpp calc.cpp
$ ./tokens
1:1-1:3 2 "12" 12
1:4-1:7 2 "345" 345
1:7-1:7 0 ""
```

`kind` is a number. The namespace has a constant for each: `calc::TOK_NUM` is 2.

## Step 2

<!-- copy docs/tutorial/step2.polypact calc.polypact -->

`parse_program` returns a value, or errors. (Its method `value_or_throw()` throws the errors.)

```cpp file=calculate.cpp
#include <iostream>

#include "calc.hpp"

int main() {
    calc::Arena arena;
    auto value = calc::parse_program(arena, "1 + 2 * (3 - -4)").into_result();
    if (value) {
        std::cout << *value << "\n";
    } else {
        std::cout << value.error() << "\n";
    }
}
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (20 states, 11 productions)
wrote ./calc.cpp (20 states, 11 productions)
$ g++ -std=c++17 -Wall -Wextra -o calculate calculate.cpp calc.cpp
$ ./calculate
15
```

`int` is `int64_t` in C++.

## Step 3

<!-- copy docs/tutorial/step3.polypact calc.polypact -->

A variant type such as `Expr` is a class, with a struct in it for each constructor. Parts without a
name are called `f0`, `f1` and so on.

```cpp file=evaluate.cpp
#include <iostream>

#include "calc.hpp"

using calc::Expr, calc::Op;

int64_t evaluate(const Expr& e) {
    if (auto num = e.get_if<Expr::Num>()) return num->f0;
    if (auto neg = e.get_if<Expr::Neg>()) return -evaluate(neg->f0);
    const auto& [op, lhs, rhs] = e.as<Expr::Bin>();
    int64_t a = evaluate(lhs), b = evaluate(rhs);
    switch (op) {
    case Op::Add: return a + b;
    case Op::Sub: return a - b;
    case Op::Mul: return a * b;
    case Op::Div: return a / b;
    }
    return 0;
}

int main() {
    calc::Arena arena;
    auto tree = calc::parse_program(arena, "1 + 2 * 3").into_result();
    if (!tree) {
        std::cout << tree.error() << "\n";
        return 1;
    }
    std::cout << calc::to_sexp(*tree) << "\n";
    std::cout << evaluate(*tree) << "\n";
}
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (20 states, 11 productions)
wrote ./calc.cpp (20 states, 11 productions)
$ g++ -std=c++17 -Wall -Wextra -o evaluate evaluate.cpp calc.cpp
$ ./evaluate
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
7
```

## Step 4

The types have not changed, so the program of step 3 works with the new parser as it is.

## Step 5

<!-- copy docs/tutorial/step5.polypact calc.polypact -->

Every value of a variant type has a method `loc`.

```cpp file=interpret.cpp
#include <fstream>
#include <iostream>
#include <iterator>
#include <map>
#include <stdexcept>

#include "calc.hpp"

using calc::Expr, calc::Op, calc::Stmt;
using Names = std::map<std::string_view, int64_t>;

struct CalcError : std::runtime_error {
    CalcError(calc::Loc loc, const std::string& what) : std::runtime_error(calc::to_string(loc.start) + ": " + what) {}
};

int64_t evaluate(const Expr& e, const Names& names) {
    if (auto num = e.get_if<Expr::Num>()) return num->f0;
    if (auto neg = e.get_if<Expr::Neg>()) return -evaluate(neg->f0, names);
    if (auto var = e.get_if<Expr::Var>()) {
        auto found = names.find(var->f0);
        if (found == names.end()) throw CalcError(e.loc(), std::string(var->f0) + " is not defined");
        return found->second;
    }
    const auto& [op, lhs, rhs] = e.as<Expr::Bin>();
    int64_t a = evaluate(lhs, names), b = evaluate(rhs, names);
    switch (op) {
    case Op::Add: return a + b;
    case Op::Sub: return a - b;
    case Op::Mul: return a * b;
    case Op::Div:
        if (b == 0) throw CalcError(e.loc(), "division by zero");
        return a / b;
    }
    return 0;
}

int main(int, char** argv) {
    std::ifstream file(argv[1]);
    std::string text(std::istreambuf_iterator<char>(file), {});
    calc::Arena arena;
    auto program = calc::parse_program(arena, text).into_result();
    if (!program) {
        std::cout << program.error() << "\n";
        return 1;
    }
    Names names;
    try {
        for (const Stmt& s : *program) {
            if (auto let = s.get_if<Stmt::Let>()) names[let->f0] = evaluate(let->f1, names);
            if (auto print = s.get_if<Stmt::Print>()) std::cout << evaluate(print->f0, names) << "\n";
        }
    } catch (const CalcError& error) {
        std::cout << error.what() << "\n";
    }
}
```

With `area.calc` from the tutorial:

```calc file=area.calc
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
print height / (width - 4);
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (29 states, 15 productions)
wrote ./calc.cpp (29 states, 15 productions)
$ g++ -std=c++17 -Wall -Wextra -o interpret interpret.cpp calc.cpp
$ ./interpret area.calc
52
4:7: division by zero
```

## Step 6

<!-- copy docs/tutorial/step6.polypact calc.polypact -->

```cpp file=errors.cpp
#include <iostream>

#include "calc.hpp"

int main() {
    calc::Arena arena;
    auto program = calc::parse_program(arena, "let x = ;");
    if (!program.ok()) {
        const calc::SyntaxError& e = program.errors[0];
        std::cout << e << "\n";
        std::cout << e.loc.start.line << " " << e.loc.start.col << "\n";
        std::cout << e.message << "\n";
        std::cout << "found: " << e.found << "\n";
        std::cout << "expected:";
        for (const std::string& token : e.expected) std::cout << " " << token;
        std::cout << "\n";
    }
}
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (29 states, 15 productions)
wrote ./calc.cpp (29 states, 15 productions)
$ g++ -std=c++17 -Wall -Wextra -o errors errors.cpp calc.cpp
$ ./errors
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM NAME "-" "("
```

## Step 7

<!-- copy docs/tutorial/step7.polypact calc.polypact -->

```cpp file=recover.cpp
#include <fstream>
#include <iostream>
#include <iterator>

#include "calc.hpp"

int main(int, char** argv) {
    std::ifstream file(argv[1]);
    std::string text(std::istreambuf_iterator<char>(file), {});
    calc::Arena arena;
    auto result = calc::parse_program(arena, text);
    for (const calc::SyntaxError& e : result.errors) std::cout << argv[1] << ":" << e.loc.start << ": " << e.message << "\n";
    if (result.value) std::cout << result.value->size() << " statements\n";
}
```

With `wrong.calc` from the tutorial:

```calc file=wrong.calc
let a = 2
let b = a * ;
print (a + b;
print b;
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (31 states, 17 productions)
wrote ./calc.cpp (31 states, 17 productions)
$ g++ -std=c++17 -Wall -Wextra -o recover recover.cpp calc.cpp
$ ./recover wrong.calc
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

## Step 8

<!-- copy docs/tutorial/step8.polypact calc.polypact -->

In a spec with diagnostics, the options of a parse have the levels.

```cpp file=diagnose.cpp
#include <iostream>

#include "calc.hpp"

using calc::Diagnostic, calc::Level;

int main() {
    const char* source = "let a = 2; print a + b; print a / 0;";
    calc::Arena arena;
    auto result = calc::parse_program(arena, source);
    for (const auto& r : result.diagnostics) {
        std::cout << r.loc.start << ": " << r.level << ": " << r.message << "\n";
        if (!r.diagnostic) continue;
        if (auto d = r.diagnostic->get_if<Diagnostic::UndefinedName>()) std::cout << "  the name is " << d->f0 << "\n";
    }
    std::cout << std::boolalpha << result.ok() << "\n";

    calc::ParseOptions options;
    options.levels.undefined_name = Level::Warning;
    options.levels.division_by_zero = Level::None;
    result = calc::parse_program(arena, source, options);
    std::cout << result.diagnostics.size() << " " << result.ok() << "\n";
}
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (31 states, 17 productions)
wrote ./calc.cpp (31 states, 17 productions)
$ g++ -std=c++17 -Wall -Wextra -o diagnose diagnose.cpp calc.cpp
$ ./diagnose
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
false
1 true
```

## Step 9

<!-- copy docs/tutorial/step9.polypact calc.polypact -->

The options have the features too.

```cpp file=features.cpp
#include <iostream>

#include "calc.hpp"

int main() {
    calc::ParseOptions options;
    options.features = calc::Features().with_power().with_comments(calc::Comments::Slashes);
    calc::Arena arena;
    auto program = calc::parse_program(arena, "print 2 ** 10;  // 1024", options).into_result();
    if (program) {
        std::cout << calc::to_sexp(*program) << "\n";
    } else {
        std::cout << program.error() << "\n";
    }
}
```

```console
$ polypact build calc.polypact --target cpp
wrote ./calc.hpp (64 states in 2 tables, 18 productions)
wrote ./calc.cpp (64 states in 2 tables, 18 productions)
$ g++ -std=c++17 -Wall -Wextra -o features features.cpp calc.cpp
$ ./features
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```
