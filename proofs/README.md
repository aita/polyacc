# Pact in Lean

A model of the expressions of Pact, the language of polypact's specs ([`docs/DESIGN.md`](../docs/DESIGN.md) §3.2, §3.5, §3.8), and proofs about it.
Lean 4.37.1, core only: `lake build` in this directory checks everything and prints the axioms of the main theorems (`Pact/Axioms.lean`),
which are only `propext`, `Classical.choice` and `Quot.sound`.

**The model was written from the Rust sources by hand, so the theorems hold for the model**, and for polypact as far as the two agree.
That is tested, not proved: `tests/lean.rs` runs both on the same programs ("The link" below).

| Claim | Theorem | What it leaves out |
|---|---|---|
| A match that passes the exhaustiveness check has an arm for every value (§3.5) | `exhaustive_sound` | |
| The check accepts every match that has one | `exhaustive_iff` | Assumes that every declared type has a value, and fewer than 2^64 arms |
| The example in the message is a missing value | `missing_some` | The same |
| An arm is reported redundant exactly if unguarded arms before it match all that it matches | `redundant_iff` | The same |
| The check of recursion accepts exactly the structural recursion of §3.5 | `structural_iff` | `funs.rs` gives up after 100,000 steps of its search, the model does not |
| Every program that passes it terminates | `run_eq`, `run_terminates` | |
| A well-typed expression comes to a value of its type or an error, never stuck | `run_safe` (functions), `action_safe` (actions, guards, checks) | Assumes that extern functions return values of their declared types (`HostOk`) |
| A `match` with or-patterns does what it does on the arms they are expanded into: the alternatives in order, the guard for each | `or_patterns` | The fields of a record pattern count as written in the order of their declaration |
| Checking the body of such an arm once, with the variables of the first alternative, is enough | `or_typed` | |
| A function depends on its arguments alone, and leaves the handlers' states as they are (§3.8) | `run_stateless` | Assumes that functions and clauses call no operations (`PureFuns`), which the link checks |
| An operation sees and changes the state of its own handler only; if its clause fails, no state changes | `perform_eq`, `perform_fail` | That the parser goes on with the states from before a failed action is the definition of `after`, not a theorem about the parser |
| The states after an action are those that its operations left, one after the other; operands take effect from left to right | `eval_ordered`, `evals_append` | |
| `+ - *` wrap; `a == a / b * b + a % b`, `/` truncates and `%` has the sign of the dividend; `<<` multiplies and `>>` rounds down; when `/`, `%` and the shifts are errors | `wraps`, `div_ok`, `rem_ok`, `div_rem`, `shifts`, `div_error`, `rem_error`, `shift_error` | Not OCaml's 63-bit `int` |
| `map_get` after `map_set` and `map_remove` | `get_set`, `get_remove` | The targets' maps, which are hash tables and trees |
| The lowered function comes to the same value or first error as the function, with the same reports in the same order and the same states; self tail calls become loops | `lower_run`; `lower_trim_run` with the unreachable arms left out | 64-bit integers. It is about the model of the lowering (below), which leaves out some of what `src/lower` does |
| The same for the code of an action, a guard, or the action of an inlined rule | `lower_action`, `expr_low` | The same. That slots, locations and `$loc` have the operands they should (`Env`) is assumed |
| Arms with the same body may be one arm with alternatives; with a guard only if no value matches two of them, which `disjoint` shows | `merge_plain`, `merge_guarded`, `disjoint_sound` | That all bind the same variables is part of the statement |
| An operation that is total may go if its value is not read, go into the branches of an `If`, and change places with another one | `drop_unused`, `sink`, `swap`, `prim_total` | Total: it gives a value and does nothing else. The flags of `flags.rs`, which say so of calls, are not modeled |
| An operation may be put in place of the one use of its value if everything evaluated before that place is total (`emit::nest`) | `nest` | Operands from left to right. It is the condition, not the algorithm of `nest.rs`; the arms of a match and a target without an order of operands are not covered |

`run` is a total function without fuel. `run_eq` says that it is the evaluator, and `run_terminates` that the evaluator with fuel (`callN`)
comes to the same with enough of it.

## Files

In `Pact/`:

- `Strings`: the built-in functions on strings
- `Syntax`, `Eval`, `Typing`: types, values, patterns, expressions; the semantics; the types of values and primitives
- `Exhaust`, `ExhaustSound`, `ExhaustComplete`: the algorithm of `src/elab/exhaust.rs`, and both directions of its correctness
- `OrPat`: patterns with alternatives, and their expansion
- `Infer`, `PrimSound`, `Sound`: the type checker of the model, and type soundness given that calls are safe
- `Recursion`, `Total`, `RecursionSound`: the check of `src/elab/funs.rs`, the total evaluator, and the theorems on whole programs
- `Effects`, `Ints`: operations and the handlers' states; integers and maps
- `Code`: the action IR of `src/ir/code.rs` and what it does; `Lower`: the lowering of `src/lower/mod.rs`
- `LowerSound`, `LowerRun`, `Trim`: that the lowering keeps what code does: for expressions, for whole programs, and without unreachable arms
- `Moves`: changes to the IR that nobody sees

## The model

- `let` is a match with one arm, `&&` and `||` are conditionals. Programs have no or-patterns: those are expanded into arms before (`OrPat`), as elaboration does.
- Handler clauses are functions that take the state first and return a pair of the result and the new state, which is what elaboration makes of a clause with `x := e`. A failure carries no state.
- Reports are a list that evaluation adds to; it is kept when evaluation fails.
- The functions on strings are defined on lists of characters (`Strings`). List comprehensions, and `first`, `last` and `contains` on lists, are functions of the program already, as elaboration makes them.
- Floats are opaque: they can be compared with `==`, and the host gives the value of a decimal or hexadecimal number and the text of a float, so rounding is not modeled.
  (The host of the link rounds with Lean's `Float.ofScientific`, which agrees with Rust on numbers next to the middle between two floats.)

### The lowering

The proof is by simulation: `Ref m m'` says that m' does what m does wherever m is not stuck, and well-typed programs are never stuck.
The IR has fewer forms than in Rust; `Code.lean` lists the differences. As in `src/lower`: an expression becomes statements and an operand; a branch in the
middle a `Join`, at the end of a function branches that return; nothing follows a `Fail`; conditions, `!` and `-` of literals are computed;
a written tuple is matched part by part; a match with one arm becomes an `Unpack`; a self tail call assigns the parameters that change.
Not in the model, so not proved of `src/lower`:

- the special case of values of type `()`, which have no variables there;
- a clause that returns only the result or only the new state (`Gives`): here it returns the pair;
- strings that are concatenated at once, `at` with a constructor, lists made in one operation;
- a written tuple is taken apart there also if an arm names the whole and does not use the name;
- the order of `clean.rs`, the numbering of variables, and functions that productions share.

The transformations of `Moves` are proved one at a time, on the IR. That `clean` and `nest` apply them only where they may is not.

## The link

`lake build` also makes the program `pact` (`Main.lean`, `Link/`). `pact spec.json` reads the IR that `polypact ir --json` writes and prints what
the checks of the model say of it. Without arguments it answers requests to evaluate code, which `cargo test --test lean` sends it.
The test takes every spec of the repository that polypact accepts, and random programs (`tests/lean/random.rs`: 300, or 300 for each of
`POLYPACT_SEEDS`), and compares

- whether the program is accepted: the types, the recursion, and for each `match` the missing value as the message shows it and the unreachable arms;
- the arms that or-patterns are expanded into (in the functions of the random programs);
- what each function, action, guard and initial state comes to on random arguments, in the model (`Program.run`) and in polypact's interpreter, which runs the code that `src/lower` makes:
  the value with the locations in it and the bits of its floats, or the message and location of the error, the reports in their order, the handlers' states.

It also fails if the build has a warning (such as a `sorry`), or a theorem uses another axiom.

What it does not compare: programs that polypact rejects for their types (they have no IR, so whether the model would reject them too is not
known), the output of `trace`, the states after an error, floats that are not numbers, and the generated parsers, which the
conformance tests compare with the interpreter.

`Link/Read.lean` is the only file that knows the form of the IR (version 10, the typed expressions; the action IR is not read).

## Not proved

- That polypact does what the model does: only tested, as above. The reader of the IR and the program are not proved either.
- The type inference of polypact: the model checks typed programs.
- That `src/lower` is the lowering of the model: the test compares what the lowered code does, not the code.
- What the verifier of the IR (`src/ir/verify.rs`) accepts.
- Anything about the generated code, or about the use of memory and stack.
