import Pact.RecursionSound
import Pact.OrPat
import Pact.Ints
import Pact.Trim
import Pact.Moves
/-! The axioms that the main theorems use. Lean's own `propext`, `Classical.choice` and `Quot.sound` are the only ones to expect -/
#print axioms Pact.exhaustive_iff
#print axioms Pact.exhaustive_sound
#print axioms Pact.redundant_iff
#print axioms Pact.missing_some
#print axioms Pact.eval_sound
#print axioms Pact.structural_iff
#print axioms Pact.order_for
#print axioms Pact.run_safe
#print axioms Pact.action_safe
#print axioms Pact.run_eq
#print axioms Pact.run_terminates
#print axioms Pact.call_unique
#print axioms Pact.or_patterns
#print axioms Pact.or_typed
#print axioms Pact.run_stateless
#print axioms Pact.perform_eq
#print axioms Pact.perform_fail
#print axioms Pact.eval_ordered
#print axioms Pact.evals_append
#print axioms Pact.wraps
#print axioms Pact.div_rem
#print axioms Pact.div_error
#print axioms Pact.rem_error
#print axioms Pact.shifts
#print axioms Pact.shift_error
#print axioms Pact.get_set
#print axioms Pact.get_remove
#print axioms Pact.expr_low
#print axioms Pact.lower_run
#print axioms Pact.lower_action
#print axioms Pact.lower_trim_run
#print axioms Pact.merge_plain
#print axioms Pact.merge_guarded
#print axioms Pact.disjoint_sound
#print axioms Pact.block_agree
#print axioms Pact.drop_unused
#print axioms Pact.swap
#print axioms Pact.sink
#print axioms Pact.state_swap
#print axioms Pact.nest
#print axioms Pact.prim_total
