import Pact.Exhaust
/-!
# Types of expressions

A checker, to be run on what polypact exports: elaboration has already inferred the types. A `match` has
to pass the exhaustiveness check.
-/
namespace Pact

mutual
/-- The type of an expression whose variables have the types `Γ`; none if it has none -/
def infer (P : Program) (Γ : Scope Ty) : Expr → Option Ty
  | .var x => look Γ x
  | .con c t es => match conTys P.types t c, inferAll P Γ es with
    | some ts, some us => if us = ts then some t else none
    | _, _ => none
  | .float _ => some .float
  | .here => some .loc
  | .prim o es => match inferAll P Γ es with
    | some ts => primTy P.types o ts
    | none => none
  | .call f es => match P.funs[f]?, inferAll P Γ es with
    | some F, some ts => if ts = F.params.map (·.2) then some F.ret else none
    | _, _ => none
  | .extern i es => match P.externs[i]?, inferAll P Γ es with
    | some X, some ts => if ts = X.params then some X.ret else none
    | _, _ => none
  | .op h f es => match P.funs[f]?, P.states[h]?, inferAll P Γ es with
    | some F, some st, some ts => if F.params.map (·.2) = st :: ts then
        match F.ret with
        | .tuple [t, st'] => if st' = st then some t else none
        | _ => none
      else none
    | _, _, _ => none
  | .ite c a b => match infer P Γ c, infer P Γ a, infer P Γ b with
    | some .bool, some t, some u => if u = t then some t else none
    | _, _, _ => none
  | .mtch t s arms => match infer P Γ s with
    | some u => if exhaustive P.types u arms.unguarded && checkArms P Γ u t arms then some t else none
    | none => none
  | .fail t m l => match infer P Γ m, infer P Γ l with
    | some .string, some .loc => some t
    | _, _ => none
  | .report _ d m l => match infer P Γ d, infer P Γ m, infer P Γ l with
    | some (.option _), some .string, some .loc => some .unit
    | _, _, _ => none
def inferAll (P : Program) (Γ : Scope Ty) : Exprs → Option (List Ty)
  | .nil => some []
  | .cons e es => match infer P Γ e, inferAll P Γ es with
    | some t, some ts => some (t :: ts)
    | _, _ => none
/-- The arms have patterns for values of type `u`, guards of type `bool`, and values of type `t` -/
def checkArms (P : Program) (Γ : Scope Ty) (u t : Ty) : Arms → Bool
  | .nil => true
  | .plain p e rest => (match p.ctx P.types u Γ with
    | some Γ' => decide (infer P Γ' e = some t)
    | none => false) && checkArms P Γ u t rest
  | .guarded p g e rest => (match p.ctx P.types u Γ with
    | some Γ' => decide (infer P Γ' g = some .bool) && decide (infer P Γ' e = some t)
    | none => false) && checkArms P Γ u t rest
end

/-- The body has the type of the result -/
def Fun.check (P : Program) (F : Fun) : Bool :=
  decide (infer P (binds (F.params.map (·.1)) (F.params.map (·.2)) []) F.body = some F.ret)

/-- Every function is well typed -/
def Program.typed (P : Program) : Bool := P.funs.all (·.check P)

end Pact
