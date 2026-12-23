# Pact in Lean

A model of Pact, the action and check language of polyacc ([`docs/DESIGN.md`](../docs/DESIGN.md) §3.2, §3.5, §3.8), and proofs about it.
Lean 4.37.1, core only: `lake build` in this directory checks everything and prints the axioms of the main theorems (`Pact/Axioms.lean`),
which are only `propext`, `Classical.choice` and `Quot.sound`.

**The model was written from the Rust sources by hand. Nothing yet compares the two by running them**, so the theorems hold for the model,
and for polyacc as far as the model agrees with it.

| Claim | Theorem | What it leaves out |
|---|---|---|
| A match that passes the exhaustiveness check has an arm for every value (§3.5) | `exhaustive_sound` | |
| The check accepts every match that has one | `exhaustive_iff` | Assumes that every declared type has a value, and fewer than 2^64 arms |
| The example in the message is a missing value | `missing_some` | The same |
| An arm is reported redundant exactly if unguarded arms before it match all that it matches | `redundant_iff` | The same |
| The check of recursion accepts exactly the structural recursion of §3.5 | `structural_iff` | `funs.rs` gives up after 100,000 steps of its search, the model does not |
| Every program that passes it terminates | `run_eq`, `run_terminates` | |
| A well-typed expression comes to a value of its type or an error, never stuck | `run_safe` (functions), `action_safe` (actions, guards, checks) | Assumes that extern functions return values of their declared types (`HostOk`) |

`run` is a total function without fuel. `run_eq` says that it is the evaluator, and `run_terminates` that the evaluator with fuel (`callN`)
comes to the same with enough of it.

## Files

- `Syntax`, `Eval`, `Typing`: types, values, patterns, expressions; the semantics; the types of values and primitives
- `Exhaust`, `ExhaustSound`, `ExhaustComplete`: the algorithm of `src/elab/exhaust.rs`, and both directions of its correctness
- `Infer`, `PrimSound`, `Sound`: the type checker of the model, and type soundness given that calls are safe
- `Recursion`, `Total`, `RecursionSound`: the check of `src/elab/funs.rs`, the total evaluator, and the theorems on whole programs

## The model

- `let` is a match with one arm, `&&` and `||` are conditionals, and or-patterns are taken as expanded into arms, as elaboration does.
- Handler clauses are functions that take the state first and return a pair of the result and the new state. A failure carries no state.
- Reports are a list that evaluation adds to; it is kept when evaluation fails.
- Floats are opaque: they can be compared with `==`, and the host gives the value of a decimal number, so rounding is not modeled.

## Not proved

- That polyacc does what the model does.
- The type inference of polyacc: the model checks typed programs.
- The expansion of or-patterns, and the lowering of actions to the IR.
- Anything about the generated code, or about the use of memory and stack.
