# Pact in Lean

A model of Pact, the action and check language of polyacc ([`docs/DESIGN.md`](../docs/DESIGN.md) §3.2, §3.5, §3.8), and proofs about it.
Lean 4.37.1, core only: `lake build` in this directory checks everything and prints the axioms of the main theorems (`Pact/Axioms.lean`),
which are only `propext`, `Classical.choice` and `Quot.sound`.

**The model was written from the Rust sources by hand, so the theorems hold for the model**, and for polyacc as far as the two agree.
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

`run` is a total function without fuel. `run_eq` says that it is the evaluator, and `run_terminates` that the evaluator with fuel (`callN`)
comes to the same with enough of it.

## Files

In `Pact/`:

- `Syntax`, `Eval`, `Typing`: types, values, patterns, expressions; the semantics; the types of values and primitives
- `Exhaust`, `ExhaustSound`, `ExhaustComplete`: the algorithm of `src/elab/exhaust.rs`, and both directions of its correctness
- `OrPat`: patterns with alternatives, and their expansion
- `Infer`, `PrimSound`, `Sound`: the type checker of the model, and type soundness given that calls are safe
- `Recursion`, `Total`, `RecursionSound`: the check of `src/elab/funs.rs`, the total evaluator, and the theorems on whole programs
- `Effects`, `Ints`: operations and the handlers' states; integers and maps

## The model

- `let` is a match with one arm, `&&` and `||` are conditionals. Programs have no or-patterns: those are expanded into arms before (`OrPat`), as elaboration does.
- Handler clauses are functions that take the state first and return a pair of the result and the new state. A failure carries no state.
- Reports are a list that evaluation adds to; it is kept when evaluation fails.
- Floats are opaque: they can be compared with `==`, and the host gives the value of a decimal number, so rounding is not modeled.
  (The host of the link rounds with Lean's `Float.ofScientific`, which agrees with Rust on numbers next to the middle between two floats.)

## The link

`lake build` also makes the program `pact` (`Main.lean`, `Link/`). `pact spec.json` reads the IR that `polyacc ir --json` writes and prints what
the checks of the model say of it. Without arguments it answers requests to evaluate code, which `cargo test --test lean` sends it.
The test takes every spec of the repository that polyacc accepts, and random programs (`tests/lean/random.rs`: 300, or 300 for each of
`POLYACC_SEEDS`), and compares

- whether the program is accepted: the types, the recursion, and for each `match` the missing value as the message shows it and the unreachable arms;
- the arms that or-patterns are expanded into (in the functions of the random programs);
- what each function, action, guard and initial state comes to on random arguments, in the model (`Program.run`) and in polyacc's interpreter:
  the value with the locations in it and the bits of its floats, or the message and location of the error, the reports in their order, the handlers' states.

It also fails if the build has a warning (such as a `sorry`), or a theorem uses another axiom.

What it does not compare: programs that polyacc rejects for their types (they have no IR, so whether the model would reject them too is not
known), the output of `trace`, the states after an error, floats that are not numbers, and the generated parsers, which the
conformance tests compare with the interpreter.

`Link/Read.lean` is the only file that knows the form of the IR (version 4).

## Not proved

- That polyacc does what the model does: only tested, as above. The reader of the IR and the program are not proved either.
- The type inference of polyacc: the model checks typed programs.
- The lowering of actions to the IR.
- Anything about the generated code, or about the use of memory and stack.
