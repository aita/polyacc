import Pact.RecursionSound
import Pact.OrPat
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
