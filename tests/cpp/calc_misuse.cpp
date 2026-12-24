// A lifetime misuse that AddressSanitizer must catch: reading a parse result after its arena was
// reset (argv[1] == "reset") or destroyed ("destroy"). Expected to abort with an ASan report.
#include "calc.hpp"

#include <cstdio>
#include <cstring>
#include <optional>

int main(int argc, char** argv) {
    (void)argc;
    std::optional<calc::Arena> arena(std::in_place);
    calc::Program p = *calc::parse_program(*arena, "def name(x) = x; name(1)").value;
    if (std::strcmp(argv[1], "reset") == 0) {
        arena->reset();
    } else {
        arena.reset();  // destroys the arena
    }
    // Use after reset / destroy: the name's bytes were in the arena
    std::printf("%d\n", (int)p.defs[0].name[0]);
    return 0;
}
