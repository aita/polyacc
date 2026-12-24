import Pact.RecursionSound
/-!
# Effects (docs/DESIGN.md §3.8)

Operations are allowed in actions and guards only. So a function depends on its arguments alone and leaves the handlers' states as they
are, an operation changes the state of its own handler and nothing else, and each operation acts on the states that the one before it left.
A failure undoes nothing by itself: it has no states, and the parser goes on with those from before the action.
-/
namespace Pact

mutual
/-- No operation is called -/
def Expr.noOps : Expr → Bool
  | .var _ | .float _ | .here => true
  | .con _ _ es | .prim _ es | .call _ es | .extern _ es => es.noOps
  | .op _ _ _ => false
  | .ite c a b => c.noOps && a.noOps && b.noOps
  | .mtch _ s arms => s.noOps && arms.noOps
  | .fail _ m l => m.noOps && l.noOps
  | .report _ d m l => d.noOps && m.noOps && l.noOps
def Exprs.noOps : Exprs → Bool
  | .nil => true
  | .cons e es => e.noOps && es.noOps
def Arms.noOps : Arms → Bool
  | .nil => true
  | .plain _ e rest => e.noOps && rest.noOps
  | .guarded _ g e rest => g.noOps && e.noOps && rest.noOps
end

/-- No function calls an operation, nor does a handler's clause. Elaboration demands it (`NO_OPS_IN_FUN` and the like in `effects.rs`) -/
def Program.PureFuns (P : Program) : Prop := ∀ F ∈ P.funs, F.body.noOps = true

/-- The result with other states -/
def Res.withStates (s : List Val) : Res (α × List Val) → Res (α × List Val)
  | .ok (a, _) => .ok (a, s)
  | .fail e l => .fail e l
  | .stuck => .stuck

/-- From whatever states it starts, it does the same and gives them back -/
def Stateless (m : M α) : Prop := ∀ s s', m s' = ⟨(m s).log, (m s).res.withStates s'⟩

theorem stateless_pure (a : α) : Stateless (M.pure a) := fun _ _ => rfl
theorem stateless_fail (e : Err) (l : Loc) : Stateless (M.fail e l : M α) := fun _ _ => rfl
theorem stateless_stuck : Stateless (M.stuck : M α) := fun _ _ => rfl
theorem stateless_emit (r : Report) : Stateless (M.emit r) := fun _ _ => rfl

theorem stateless_ofRes (r : Res α) : Stateless (M.ofRes r) := by
  cases r <;> intro s s' <;> rfl

theorem stateless_bind {m : M α} {f : α → M β} (hm : Stateless m) (hf : ∀ a, Stateless (f a)) : Stateless (M.bind m f) := by
  intro s s'
  have h1 := hm s s'
  have h2 := hm s s
  simp only [M.bind]
  rcases h : m s with ⟨w, ⟨a, t⟩ | _ | _⟩ <;> simp only [h, Res.withStates] at h1 h2 <;> simp only [h1]
  · obtain ⟨-, h2⟩ := Out.mk.inj h2
    obtain ⟨-, rfl⟩ := Prod.mk.inj (Res.ok.inj h2)
    simp only [hf a t s']
  · rfl
  · rfl

/-- The states after it are those before it -/
theorem Stateless.same {m : M α} (h : Stateless m) {s s' : List Val} {a : α} (hr : (m s).res = .ok (a, s')) : s' = s := by
  have := congrArg Out.res (h s s)
  rw [hr] at this
  simp only [Res.withStates, Res.ok.injEq, Prod.mk.injEq, true_and] at this
  exact this

theorem stateless_report {cx : Cx} {lv : Level} {d : Val} {rest : M (Val × Val)} (h : Stateless rest) : Stateless (report cx lv d rest) := by
  have : ∀ o, Stateless (reportOf cx lv o rest) := by
    intro o
    unfold reportOf
    split
    · exact stateless_pure _
    · refine stateless_bind h fun r => ?_
      split
      · exact stateless_bind (stateless_emit _) fun _ => stateless_pure _
      · exact stateless_stuck
  unfold report
  split
  · exact this _
  · exact this _
  · exact stateless_stuck

mutual
theorem eval_stateless {cx : Cx} {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) : (e : Expr) → {ρ : Scope Val} → e.noOps = true →
    Stateless (eval cx K ρ e)
  | .var x, ρ, _ => by
    simp only [eval]
    split
    · exact stateless_pure _
    · exact stateless_stuck
  | .float _, _, _ | .here, _, _ => by simp only [eval]; exact stateless_pure _
  | .con c t es, _, h => by
    simp only [eval]; exact stateless_bind (evals_stateless hK es (by simpa [Expr.noOps] using h)) fun _ => stateless_pure _
  | .prim o es, _, h => by
    simp only [eval]; exact stateless_bind (evals_stateless hK es (by simpa [Expr.noOps] using h)) fun _ => stateless_ofRes _
  | .call f es, _, h => by
    simp only [eval]; exact stateless_bind (evals_stateless hK es (by simpa [Expr.noOps] using h)) fun _ => hK _ _
  | .extern f es, _, h => by
    simp only [eval]
    refine stateless_bind (evals_stateless hK es (by simpa [Expr.noOps] using h)) fun vs => ?_
    split
    · exact stateless_pure _
    · exact stateless_fail _ _
  | .op _ _ _, _, h => by simp [Expr.noOps] at h
  | .ite c a b, _, h => by
    simp only [Expr.noOps, Bool.and_eq_true] at h
    simp only [eval]
    refine stateless_bind (eval_stateless hK c h.1.1) fun v => ?_
    split
    · exact eval_stateless hK a h.1.2
    · exact eval_stateless hK b h.2
    · exact stateless_stuck
  | .mtch t e arms, _, h => by
    simp only [Expr.noOps, Bool.and_eq_true] at h
    simp only [eval]
    exact stateless_bind (eval_stateless hK e h.1) fun v => evalArms_stateless hK arms h.2
  | .fail t m l, _, h => by
    simp only [Expr.noOps, Bool.and_eq_true] at h
    simp only [eval]
    refine stateless_bind (eval_stateless hK m h.1) fun v => stateless_bind (eval_stateless hK l h.2) fun w => ?_
    unfold failAt
    split
    · exact stateless_fail _ _
    · exact stateless_stuck
  | .report lv d m l, _, h => by
    simp only [Expr.noOps, Bool.and_eq_true] at h
    simp only [eval]
    refine stateless_bind (eval_stateless hK d h.1.1) fun v => stateless_report ?_
    exact stateless_bind (eval_stateless hK m h.1.2) fun _ => stateless_bind (eval_stateless hK l h.2) fun _ => stateless_pure _
theorem evals_stateless {cx : Cx} {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) : (es : Exprs) → {ρ : Scope Val} → es.noOps = true →
    Stateless (evals cx K ρ es)
  | .nil, _, _ => by simp only [evals]; exact stateless_pure _
  | .cons e es, _, h => by
    simp only [Exprs.noOps, Bool.and_eq_true] at h
    simp only [evals]
    exact stateless_bind (eval_stateless hK e h.1) fun _ => stateless_bind (evals_stateless hK es h.2) fun _ => stateless_pure _
theorem evalArms_stateless {cx : Cx} {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) : (arms : Arms) → {ρ : Scope Val} → {v : Val} →
    arms.noOps = true → Stateless (evalArms cx K ρ v arms)
  | .nil, _, _, _ => by simp only [evalArms]; exact stateless_stuck
  | .plain p e rest, _, _, h => by
    simp only [Arms.noOps, Bool.and_eq_true] at h
    simp only [evalArms]
    split
    · exact eval_stateless hK e h.1
    · exact evalArms_stateless hK rest h.2
  | .guarded p g e rest, _, _, h => by
    simp only [Arms.noOps, Bool.and_eq_true] at h
    simp only [evalArms]
    split
    · refine stateless_bind (eval_stateless hK g h.1.1) fun v => ?_
      split
      · exact eval_stateless hK e h.1.2
      · exact evalArms_stateless hK rest h.2
      · exact stateless_stuck
    · exact evalArms_stateless hK rest h.2
end

/-- **A function depends on its arguments alone**: from any states it comes to the same value or error with the same reports, and leaves the
states as they are -/
theorem run_stateless {P : Program} (hP : P.PureFuns) (cx : Cx) (f : Nat) (vs : List Val) : Stateless (P.run cx f vs) := by
  unfold Program.run
  generalize P.graph.order = O
  fun_induction call P cx O f vs with
  | case1 f vs F hF ih =>
    unfold Fun.run
    split
    · refine eval_stateless (fun g ws => ?_) F.body (hP F (List.mem_of_getElem? hF))
      split
      · exact ih g ws (by assumption)
      · exact stateless_stuck
    · exact stateless_stuck
  | case2 => exact stateless_stuck

/-- **What an operation does**: its clause sees the state of its handler and the arguments, no other state. The value and the new state are
the parts of the pair that it returns; the states of the other handlers stay -/
theorem perform_eq {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) {h f : Nat} {vs s : List Val} {st : Val} (hs : s[h]? = some st) :
    perform K h f vs s = match K f (st :: vs) [] with
      | ⟨w, .ok (.con (.tuple 2) _ [x, st'], _)⟩ => ⟨w, .ok (x, s.set h st')⟩
      | ⟨w, .ok _⟩ => ⟨w, .stuck⟩
      | ⟨w, .fail e l⟩ => ⟨w, .fail e l⟩
      | ⟨w, .stuck⟩ => ⟨w, .stuck⟩ := by
  have hk := hK f (st :: vs) [] s
  simp only [perform, M.bind_eq, M.bind, M.getState, hs, hk, List.nil_append]
  rcases K f (st :: vs) [] with ⟨w, ⟨a, t⟩ | _ | _⟩ <;> simp only [Res.withStates]
  split <;> rename_i heq
  · simp only [M.bind, M.setState, M.pure_eq, M.pure, List.append_nil]
  · split
    · rename_i h; simp only [Out.mk.injEq, Res.ok.injEq, Prod.mk.injEq] at h; exact absurd h.2.1 (heq _ _ _)
    · simp_all [M.stuck]
    · rename_i h; cases h
    · rename_i h; cases h

/-- What the parser has after an action: its value if it has one, and the states to go on with -/
def after (m : M α) (s : List Val) : Option α × List Val :=
  match (m s).res with
  | .ok (a, s') => (some a, s')
  | _ => (none, s)

/-- **A clause that fails leaves the states alone**, and its error and reports are those of the operation -/
theorem perform_fail {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) {h f : Nat} {vs s : List Val} {st : Val} (hs : s[h]? = some st)
    {w : List Report} {e : Err} {l : Loc} (hf : K f (st :: vs) [] = ⟨w, .fail e l⟩) :
    perform K h f vs s = ⟨w, .fail e l⟩ ∧ after (perform K h f vs) s = (none, s) := by
  have : perform K h f vs s = ⟨w, .fail e l⟩ := by rw [perform_eq hK hs, hf]
  exact ⟨this, by simp only [after, this]⟩

/-! ### The order of operations -/

/-- An operation that was performed: its handler and clause, the arguments, and its result -/
structure Done where
  handler : Nat
  clause : Nat
  args : List Val
  result : Val

/-- The operations take the states from `s` to `s'`, each starting from those that the one before it left -/
inductive Steps (K : Calls) : List Val → List Done → List Val → Prop where
  | nil (s : List Val) : Steps K s [] s
  | cons {s s₁ s' : List Val} {d : Done} {ds : List Done} (h : (perform K d.handler d.clause d.args s).res = .ok (d.result, s₁))
      (rest : Steps K s₁ ds s') : Steps K s (d :: ds) s'

theorem Steps.append {K : Calls} {s s₁ s' : List Val} {ds es : List Done} (h : Steps K s ds s₁) (h' : Steps K s₁ es s') : Steps K s (ds ++ es) s' := by
  induction h with
  | nil => exact h'
  | cons h _ ih => exact .cons h (ih h')

/-- Every success is a sequence of operations -/
def Ordered (K : Calls) (m : M α) : Prop := ∀ s a s', (m s).res = .ok (a, s') → ∃ ds, Steps K s ds s'

theorem Stateless.ordered {K : Calls} {m : M α} (h : Stateless m) : Ordered K m := fun s _ _ hr => ⟨[], by rw [h.same hr]; exact .nil s⟩

theorem ordered_bind {K : Calls} {m : M α} {f : α → M β} (hm : Ordered K m) (hf : ∀ a, Ordered K (f a)) : Ordered K (M.bind m f) := by
  intro s b s' h
  obtain ⟨a, s₁, h1, h2⟩ := bind_ok_inv h
  obtain ⟨ds, h1⟩ := hm _ _ _ h1
  obtain ⟨es, h2⟩ := hf a _ _ _ h2
  exact ⟨ds ++ es, h1.append h2⟩

theorem ordered_perform {K : Calls} (h f : Nat) (vs : List Val) : Ordered K (perform K h f vs) := fun _ v s' hr =>
  ⟨[⟨h, f, vs, v⟩], .cons hr (.nil s')⟩

theorem ordered_report {K : Calls} {cx : Cx} {lv : Level} {d : Val} {rest : M (Val × Val)} (h : Ordered K rest) : Ordered K (report cx lv d rest) := by
  have : ∀ o, Ordered K (reportOf cx lv o rest) := by
    intro o
    unfold reportOf
    split
    · exact (stateless_pure _).ordered
    · refine ordered_bind h fun r => ?_
      split
      · exact (stateless_bind (stateless_emit _) fun _ => stateless_pure _).ordered
      · exact stateless_stuck.ordered
  unfold report
  split
  · exact this _
  · exact this _
  · exact stateless_stuck.ordered

mutual
/-- **The states of an action change by operations only, one after the other** -/
theorem eval_ordered {cx : Cx} {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) : (e : Expr) → {ρ : Scope Val} → Ordered K (eval cx K ρ e)
  | .var x, ρ => by
    simp only [eval]
    split
    · exact (stateless_pure _).ordered
    · exact stateless_stuck.ordered
  | .float _, _ | .here, _ => by simp only [eval]; exact (stateless_pure _).ordered
  | .con c t es, _ => by simp only [eval]; exact ordered_bind (evals_ordered hK es) fun _ => (stateless_pure _).ordered
  | .prim o es, _ => by simp only [eval]; exact ordered_bind (evals_ordered hK es) fun _ => (stateless_ofRes _).ordered
  | .call f es, _ => by simp only [eval]; exact ordered_bind (evals_ordered hK es) fun _ => (hK _ _).ordered
  | .extern f es, _ => by
    simp only [eval]
    refine ordered_bind (evals_ordered hK es) fun vs => ?_
    split
    · exact (stateless_pure _).ordered
    · exact (stateless_fail _ _).ordered
  | .op h f es, _ => by simp only [eval]; exact ordered_bind (evals_ordered hK es) fun _ => ordered_perform _ _ _
  | .ite c a b, _ => by
    simp only [eval]
    refine ordered_bind (eval_ordered hK c) fun v => ?_
    split
    · exact eval_ordered hK a
    · exact eval_ordered hK b
    · exact stateless_stuck.ordered
  | .mtch t e arms, _ => by simp only [eval]; exact ordered_bind (eval_ordered hK e) fun v => evalArms_ordered hK arms
  | .fail t m l, _ => by
    simp only [eval]
    refine ordered_bind (eval_ordered hK m) fun v => ordered_bind (eval_ordered hK l) fun w => ?_
    unfold failAt
    split
    · exact (stateless_fail _ _).ordered
    · exact stateless_stuck.ordered
  | .report lv d m l, _ => by
    simp only [eval]
    refine ordered_bind (eval_ordered hK d) fun v => ordered_report ?_
    exact ordered_bind (eval_ordered hK m) fun _ => ordered_bind (eval_ordered hK l) fun _ => (stateless_pure _).ordered
theorem evals_ordered {cx : Cx} {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) : (es : Exprs) → {ρ : Scope Val} → Ordered K (evals cx K ρ es)
  | .nil, _ => by simp only [evals]; exact (stateless_pure _).ordered
  | .cons e es, _ => by
    simp only [evals]
    exact ordered_bind (eval_ordered hK e) fun _ => ordered_bind (evals_ordered hK es) fun _ => (stateless_pure _).ordered
theorem evalArms_ordered {cx : Cx} {K : Calls} (hK : ∀ f vs, Stateless (K f vs)) : (arms : Arms) → {ρ : Scope Val} → {v : Val} →
    Ordered K (evalArms cx K ρ v arms)
  | .nil, _, _ => by simp only [evalArms]; exact stateless_stuck.ordered
  | .plain p e rest, _, _ => by
    simp only [evalArms]
    split
    · exact eval_ordered hK e
    · exact evalArms_ordered hK rest
  | .guarded p g e rest, _, _ => by
    simp only [evalArms]
    split
    · refine ordered_bind (eval_ordered hK g) fun v => ?_
      split
      · exact eval_ordered hK e
      · exact evalArms_ordered hK rest
      · exact stateless_stuck.ordered
    · exact evalArms_ordered hK rest
end

def Exprs.append : Exprs → Exprs → Exprs
  | .nil, fs => fs
  | .cons e es, fs => .cons e (es.append fs)

/-- **From left to right**: all that the operands `es` do, operations, reports and errors, comes before what those after them do -/
theorem evals_append (cx : Cx) (K : Calls) (ρ : Scope Val) (es fs : Exprs) :
    evals cx K ρ (es.append fs) = (do
      let vs ← evals cx K ρ es
      let ws ← evals cx K ρ fs
      return vs ++ ws) := by
  match es with
  | .nil => simp only [Exprs.append, evals, M.bind_eq, M.pure_eq, M.pure_bind, List.nil_append, M.bind_pure]
  | .cons e es =>
    simp only [Exprs.append, evals, evals_append cx K ρ es fs, M.bind_eq, M.pure_eq, M.bind_assoc, M.pure_bind, List.cons_append]

end Pact
