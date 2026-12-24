import Pact.Recursion
/-!
# A total evaluator

`call P cx O f vs` runs function f. It has no fuel: Lean accepts its definition because each call has a
smaller measure, which the evaluator checks; `call_eq` says that the check never fails in a program whose
recursion is structural, so that `call` is the evaluator that satisfies the equation one expects.
-/
namespace Pact

/-- For each function its place in the order of the cycles, and the parameter that its recursion makes smaller -/
structure Order where
  level : Array Nat
  dec : Array Nat

def Order.measure (O : Order) (f : Nat) (vs : List Val) : Nat × Nat :=
  (O.level.getD f 0, match vs[O.dec.getD f 0]? with
    | some v => v.size
    | none => 0)

/-- First the cycle, then the size of the argument -/
def Order.lt (O : Order) (g : Nat) (ws : List Val) (f : Nat) (vs : List Val) : Prop :=
  Prod.Lex (· < ·) (· < ·) (O.measure g ws) (O.measure f vs)

instance (O : Order) (g : Nat) (ws : List Val) (f : Nat) (vs : List Val) : Decidable (O.lt g ws f vs) :=
  decidable_of_iff ((O.measure g ws).1 < (O.measure f vs).1 ∨ (O.measure g ws).1 = (O.measure f vs).1 ∧ (O.measure g ws).2 < (O.measure f vs).2)
    (Prod.lex_def ..).symm

/-- Run function f -/
def call (P : Program) (cx : Cx) (O : Order) (f : Nat) (vs : List Val) : M Val :=
  match P.funs[f]? with
  | some F => F.run cx (fun g ws => if O.lt g ws f vs then call P cx O g ws else M.stuck) vs
  | none => M.stuck
termination_by O.measure f vs
decreasing_by assumption

/-- Every call goes to an earlier cycle, or makes the parameter of its cycle smaller -/
def Order.For (O : Order) (P : Program) : Prop :=
  ∀ f F, P.funs[f]? = some F → ∀ c ∈ F.calls,
    O.level.getD c.callee 0 < O.level.getD f 0 ∨
    O.level.getD c.callee 0 = O.level.getD f 0 ∧ (O.dec.getD f 0, O.dec.getD c.callee 0) ∈ c.smaller

/-! ### What sizes say of values -/

def SizeOk (as : List Val) (v : Val) : Option Size → Prop
  | none => True
  | some (.param i) => as[i]? = some v
  | some (.smaller i) => ∃ w, as[i]? = some w ∧ v.size < w.size

def SizesOk (as : List Val) (ρ : Scope Val) (σ : Scope (Option Size)) : Prop :=
  ∀ x s, look σ x = some s → ∃ v, look ρ x = some v ∧ SizeOk as v s

theorem size_part {as vs : List Val} {c : Con} {l : Loc} {s : Option Size} (h : SizeOk as (.con c l vs) s) {v : Val} (hv : v ∈ vs) :
    SizeOk as v (s.map Size.part) := by
  have : v.size < (Val.con c l vs).size := by
    have : v.size ≤ Val.sizes vs := by
      clear h
      induction vs with
      | nil => simp at hv
      | cons w vs ih =>
        rcases List.mem_cons.1 hv with rfl | hv
        · simp [Val.sizes]
        · have := ih hv; simp [Val.sizes]; omega
    simp [Val.size]; omega
  match s, h with
  | none, _ => trivial
  | some (.param i), h => exact ⟨_, h, this⟩
  | some (.smaller i), ⟨w, hw, h⟩ => exact ⟨w, hw, Nat.lt_trans this h⟩

theorem sizes_cons {as : List Val} {ρ : Scope Val} {σ : Scope (Option Size)} (h : SizesOk as ρ σ) {x : String} {v : Val} {s : Option Size}
    (hv : SizeOk as v s) : SizesOk as ((x, v) :: ρ) ((x, s) :: σ) := by
  intro y u hu
  simp only [look] at hu ⊢
  split <;> simp_all
  exact h y u hu

mutual
theorem pat_sizes {as : List Val} : (p : Pat) → {v : Val} → {s : Option Size} → {ρ ρ' : Scope Val} → {σ : Scope (Option Size)} →
    p.bind v ρ = some ρ' → SizeOk as v s → SizesOk as ρ σ → SizesOk as ρ' (p.sizes s σ)
  | .wild, _, _, _, _, _, hb, _, h => by simp only [Pat.bind, Option.some.injEq] at hb; subst hb; simpa [Pat.sizes] using h
  | .var x, _, _, _, _, _, hb, hv, h => by
    simp only [Pat.bind, Option.some.injEq] at hb; subst hb; simpa [Pat.sizes] using sizes_cons h hv
  | .as x p, _, _, _, _, _, hb, hv, h => by
    simp only [Pat.bind] at hb; simpa [Pat.sizes] using pat_sizes p hb hv (sizes_cons h hv)
  | .con c ps, .con d l vs, _, _, _, _, hb, hv, h => by
    simp only [Pat.bind] at hb
    split at hb <;> try simp at hb
    simpa [Pat.sizes] using pats_sizes ps hb (fun v hv' => size_part hv hv') h
  | .con _ _, .float _, _, _, _, _, hb, _, _ | .con _ _, .loc _, _, _, _, _, hb, _, _
  | .con _ _, .mapNil, _, _, _, _, hb, _, _ | .con _ _, .mapCons _ _ _, _, _, _, _, hb, _, _ => by simp [Pat.bind] at hb
theorem pats_sizes {as : List Val} : (ps : List Pat) → {vs : List Val} → {s : Option Size} → {ρ ρ' : Scope Val} → {σ : Scope (Option Size)} →
    Pat.bindAll ps vs ρ = some ρ' → (∀ v ∈ vs, SizeOk as v s) → SizesOk as ρ σ → SizesOk as ρ' (Pat.sizesAll s ps σ)
  | [], [], _, _, _, _, hb, _, h => by simp only [Pat.bindAll, Option.some.injEq] at hb; subst hb; simpa [Pat.sizesAll] using h
  | [], _ :: _, _, _, _, _, hb, _, _ => by simp [Pat.bindAll] at hb
  | _ :: _, [], _, _, _, _, hb, _, _ => by simp [Pat.bindAll] at hb
  | p :: ps, v :: vs, _, _, _, _, hb, hv, h => by
    simp only [Pat.bindAll] at hb
    split at hb <;> try simp at hb
    rename_i h1
    simp only [List.mem_cons, forall_eq_or_imp] at hv
    simpa [Pat.sizesAll] using pats_sizes ps hb hv.2 (pat_sizes p h1 hv.1 h)
end

theorem bind_ok_inv {m : M α} {f : α → M β} {s : List Val} {r : β × List Val} (h : (M.bind m f s).res = .ok r) :
    ∃ a s', (m s).res = .ok (a, s') ∧ (f a s').res = .ok r := by
  simp only [M.bind] at h
  rcases hm : m s with ⟨w, _ | _ | _⟩ <;> simp only [hm] at h
  · rename_i a; exact ⟨a.1, a.2, rfl, h⟩
  · cases h
  · cases h

theorem bind_congr {m : M α} {f g : α → M β} (h : ∀ s a s', (m s).res = .ok (a, s') → f a s' = g a s') : M.bind m f = M.bind m g := by
  funext s
  simp only [M.bind]
  rcases hm : m s with ⟨w, _ | _ | _⟩ <;> simp only
  rename_i a
  rw [h s a.1 a.2 (by rw [hm])]

theorem pure_res {a b : α} {s s' : List Val} (h : (M.pure a s).res = .ok (b, s')) : a = b ∧ s = s' := by
  simp only [M.pure, Res.ok.injEq, Prod.mk.injEq] at h; exact h

theorem trace_inv {cx : Cx} {K : Calls} {ρ : Scope Val} {e : Expr} {s s' : List Val} {v : Val}
    (h : (eval cx K ρ (.prim .trace (.cons e .nil)) s).res = .ok (v, s')) : (eval cx K ρ e s).res = .ok (v, s') := by
  simp only [eval, evals, M.bind_eq, M.pure_eq] at h
  obtain ⟨vs, s1, h1, h2⟩ := bind_ok_inv h
  obtain ⟨w, s2, h3, h4⟩ := bind_ok_inv h1
  obtain ⟨ws, s3, h5, h6⟩ := bind_ok_inv h4
  obtain ⟨rfl, rfl⟩ := pure_res h5
  obtain ⟨rfl, rfl⟩ := pure_res h6
  simp only [primEval, M.ofRes] at h2
  obtain ⟨rfl, rfl⟩ := pure_res h2
  exact h3

theorem sizeIn_ok {as : List Val} {cx : Cx} {K : Calls} {ρ : Scope Val} {σ : Scope (Option Size)} (h : SizesOk as ρ σ) (e : Expr)
    {s s' : List Val} {v : Val} (he : (eval cx K ρ e s).res = .ok (v, s')) : SizeOk as v (sizeIn σ e) := by
  fun_induction sizeIn σ e with
  | case1 x =>
    cases hx : look σ x with
    | none => trivial
    | some t =>
      obtain ⟨w, hw, hs⟩ := h x t hx
      simp only [eval, hw, M.pure_eq] at he
      obtain ⟨rfl, _⟩ := pure_res he
      simpa [Option.join] using hs
  | case2 e ih => exact ih (trace_inv he)
  | case3 => trivial

mutual
theorem scrut_ok {as : List Val} {cx : Cx} {K : Calls} {ρ : Scope Val} {σ₀ : Scope (Option Size)} (h₀ : SizesOk as ρ σ₀) :
    (e : Expr) → {p : Pat} → {s s' : List Val} → {v : Val} → {ρ₁ ρ₂ : Scope Val} → {σ : Scope (Option Size)} →
    (eval cx K ρ e s).res = .ok (v, s') → p.bind v ρ₁ = some ρ₂ → SizesOk as ρ₁ σ → SizesOk as ρ₂ (scrut σ₀ e p σ) := by
  intro e p s s' v ρ₁ ρ₂ σ he hb h
  unfold scrut
  split
  · exact scrut_ok h₀ _ (trace_inv he) hb h
  · split
    · rename_i n es m ps _ hl
      simp only [eval, M.bind_eq, M.pure_eq] at he
      obtain ⟨vs, s1, h1, h2⟩ := bind_ok_inv he
      obtain ⟨rfl, _⟩ := pure_res h2
      simp only [Pat.bind] at hb
      split at hb <;> try simp at hb
      exact scrutAll_ok h₀ _ h1 hb h
    · exact pat_sizes _ hb (sizeIn_ok h₀ _ he) h
  · exact pat_sizes _ hb (sizeIn_ok h₀ _ he) h
theorem scrutAll_ok {as : List Val} {cx : Cx} {K : Calls} {ρ : Scope Val} {σ₀ : Scope (Option Size)} (h₀ : SizesOk as ρ σ₀) :
    (es : Exprs) → {ps : List Pat} → {s s' : List Val} → {vs : List Val} → {ρ₁ ρ₂ : Scope Val} → {σ : Scope (Option Size)} →
    (evals cx K ρ es s).res = .ok (vs, s') → Pat.bindAll ps vs ρ₁ = some ρ₂ → SizesOk as ρ₁ σ → SizesOk as ρ₂ (scrutAll σ₀ es ps σ)
  | .nil, ps, _, _, vs, _, _, _, he, hb, h => by
    simp only [evals, M.pure_eq] at he
    obtain ⟨rfl, _⟩ := pure_res he
    cases ps <;> simp only [Pat.bindAll, Option.some.injEq] at hb
    · subst hb; simpa [scrutAll] using h
    · cases hb
  | .cons e es, ps, _, _, vs, _, _, _, he, hb, h => by
    simp only [evals, M.bind_eq, M.pure_eq] at he
    obtain ⟨w, s2, h3, h4⟩ := bind_ok_inv he
    obtain ⟨ws, s3, h5, h6⟩ := bind_ok_inv h4
    obtain ⟨rfl, _⟩ := pure_res h6
    cases ps <;> simp only [Pat.bindAll] at hb
    · cases hb
    · split at hb <;> try simp at hb
      rename_i h1
      simpa [scrutAll] using scrutAll_ok h₀ es h5 hb (scrut_ok h₀ e h3 h1 h)
end

theorem smallerArgs_ok {as : List Val} {cx : Cx} {K : Calls} {ρ : Scope Val} {σ : Scope (Option Size)} (h : SizesOk as ρ σ) :
    (es : Exprs) → (pre : List Val) → {s s' : List Val} → {vs : List Val} → (evals cx K ρ es s).res = .ok (vs, s') →
    ∀ ij ∈ smallerArgs σ pre.length es, ∃ a b, as[ij.1]? = some a ∧ (pre ++ vs)[ij.2]? = some b ∧ b.size < a.size
  | .nil, _, _, _, _, _ => by simp [smallerArgs]
  | .cons e es, pre, _, _, vs, he => by
    simp only [evals, M.bind_eq, M.pure_eq] at he
    obtain ⟨w, s2, h3, h4⟩ := bind_ok_inv he
    obtain ⟨ws, s3, h5, h6⟩ := bind_ok_inv h4
    obtain ⟨rfl, _⟩ := pure_res h6
    have ih := smallerArgs_ok h es (pre ++ [w]) h5
    simp only [List.length_append, List.length_singleton, List.append_assoc, List.singleton_append] at ih
    have hw := sizeIn_ok h e h3
    intro ij hij
    simp only [smallerArgs] at hij
    split at hij
    · rename_i i hi
      rw [hi] at hw
      rcases List.mem_cons.1 hij with rfl | hij
      · obtain ⟨a, ha, hlt⟩ := hw
        exact ⟨a, w, ha, by simp, hlt⟩
      · exact ih ij hij
    · exact ih ij hij

/-- A call that the program makes, by one of `cs`: the arguments that are said to be smaller are -/
def Allowed (as : List Val) (cs : List Call) (g : Nat) (ws : List Val) : Prop :=
  ∃ c ∈ cs, c.callee = g ∧ ∀ ij ∈ c.smaller, ∃ a b, as[ij.1]? = some a ∧ ws[ij.2]? = some b ∧ b.size < a.size

theorem Allowed.mono {as : List Val} {cs ds : List Call} {g : Nat} {ws : List Val} (h : ∀ c ∈ cs, c ∈ ds) : Allowed as cs g ws → Allowed as ds g ws :=
  fun ⟨c, hc, h'⟩ => ⟨c, h c hc, h'⟩

/-- They do the same on the calls `cs` -/
def Agree (as : List Val) (cs : List Call) (K K' : Calls) : Prop := ∀ g ws, Allowed as cs g ws → K g ws = K' g ws

theorem Agree.mono {as : List Val} {cs ds : List Call} {K K' : Calls} (h : Agree as ds K K') (hs : ∀ c ∈ cs, c ∈ ds) : Agree as cs K K' :=
  fun g ws ha => h g ws (ha.mono hs)

/-! ### Evaluation depends on the calls in the expression only -/

mutual
theorem eval_congr {as : List Val} {cx : Cx} {K K' : Calls} : (e : Expr) → {ρ : Scope Val} → {σ : Scope (Option Size)} → SizesOk as ρ σ →
    Agree as (callsIn σ e) K K' → eval cx K ρ e = eval cx K' ρ e
  | .var _, _, _, _, _ | .float _, _, _, _, _ | .here, _, _, _, _ => by simp only [eval]
  | .con c t es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, evals_congr es hs hK]
  | .prim o es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, evals_congr es hs hK]
  | .extern o es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, evals_congr es hs hK]
  | .call f es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq, evals_congr es hs (hK.mono fun c h => List.mem_cons_of_mem _ h)]
    refine bind_congr fun s vs s' hv => ?_
    rw [hK f vs ⟨_, List.mem_cons_self, rfl, ?_⟩]
    simpa using smallerArgs_ok hs es [] hv
  | .op h f es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq, evals_congr es hs (hK.mono fun c h => List.mem_cons_of_mem _ h)]
    refine bind_congr fun s vs s' hv => ?_
    have : ∀ st, K f (st :: vs) = K' f (st :: vs) := fun st =>
      hK f (st :: vs) ⟨_, List.mem_cons_self, rfl, by simpa using smallerArgs_ok hs es [st] hv⟩
    simp only [perform, this]
  | .ite c a b, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    have h1 := eval_congr (cx := cx) c hs (hK.mono (by simp +contextual))
    have h2 := eval_congr (cx := cx) a hs (hK.mono (by simp +contextual))
    have h3 := eval_congr (cx := cx) b hs (hK.mono (by simp +contextual))
    simp only [eval, h1, h2, h3]
  | .mtch t e arms, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq, eval_congr e hs (hK.mono (by simp +contextual))]
    refine bind_congr fun s v s' hv => ?_
    rw [evalArms_congr arms hs hv (hK.mono (by simp +contextual))]
  | .fail t m l, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    have h1 := eval_congr (cx := cx) m hs (hK.mono (by simp +contextual))
    have h2 := eval_congr (cx := cx) l hs (hK.mono (by simp +contextual))
    simp only [eval, h1, h2]
  | .report lv d m l, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    have h1 := eval_congr (cx := cx) d hs (hK.mono (by simp +contextual))
    have h2 := eval_congr (cx := cx) m hs (hK.mono (by simp +contextual))
    have h3 := eval_congr (cx := cx) l hs (hK.mono (by simp +contextual))
    simp only [eval, h1, h2, h3]
theorem evals_congr {as : List Val} {cx : Cx} {K K' : Calls} : (es : Exprs) → {ρ : Scope Val} → {σ : Scope (Option Size)} → SizesOk as ρ σ →
    Agree as (callsInAll σ es) K K' → evals cx K ρ es = evals cx K' ρ es
  | .nil, _, _, _, _ => by simp only [evals]
  | .cons e es, ρ, σ, hs, hK => by
    simp only [callsInAll] at hK
    simp only [evals, eval_congr e hs (hK.mono (by simp +contextual)), evals_congr es hs (hK.mono (by simp +contextual))]
theorem evalArms_congr {as : List Val} {cx : Cx} {K K' : Calls} : (arms : Arms) → {ρ : Scope Val} → {σ : Scope (Option Size)} → SizesOk as ρ σ →
    {e : Expr} → {s s' : List Val} → {v : Val} → (eval cx K' ρ e s).res = .ok (v, s') →
    Agree as (callsInArms σ e arms) K K' → evalArms cx K ρ v arms = evalArms cx K' ρ v arms
  | .nil, _, _, _, _, _, _, _, _, _ => by simp only [evalArms]
  | .plain p b rest, ρ, σ, hs, e, _, _, v, hv, hK => by
    simp only [callsInArms] at hK
    simp only [evalArms, evalArms_congr rest hs hv (hK.mono (by simp +contextual))]
    split
    · rename_i hb
      exact eval_congr b (scrut_ok hs e hv hb hs) (hK.mono (by simp +contextual))
    · rfl
  | .guarded p g b rest, ρ, σ, hs, e, _, _, v, hv, hK => by
    simp only [callsInArms] at hK
    simp only [evalArms, evalArms_congr rest hs hv (hK.mono (by simp +contextual))]
    split
    · rename_i hb
      have hs' := scrut_ok hs e hv hb hs
      simp only [eval_congr g hs' (hK.mono (by simp +contextual)), eval_congr b hs' (hK.mono (by simp +contextual))]
    · rfl
end

theorem binds_sizes : (xs : List String) → (vs : List Val) → (pre : List Val) → {ρ : Scope Val} → {σ : Scope (Option Size)} → vs.length = xs.length →
    SizesOk (pre ++ vs) ρ σ → SizesOk (pre ++ vs) (binds xs vs ρ) (binds xs ((List.range' pre.length xs.length).map fun i => some (.param i)) σ)
  | [], [], _, _, _, _, h => by simpa [binds] using h
  | [], _ :: _, _, _, _, hl, _ => by simp at hl
  | _ :: _, [], _, _, _, hl, _ => by simp at hl
  | x :: xs, v :: vs, pre, _, _, hl, h => by
    have := binds_sizes xs vs (pre ++ [v]) (Nat.succ.inj hl) (by
      simpa using sizes_cons (x := x) (v := v) (s := some (.param pre.length)) h (by simp [SizeOk]))
    simpa [binds, List.range'_succ] using this

theorem run_congr {cx : Cx} {F : Fun} {vs : List Val} {K K' : Calls} (h : Agree vs F.calls K K') : F.run cx K vs = F.run cx K' vs := by
  unfold Fun.run
  split
  · rename_i hl
    refine eval_congr F.body ?_ h
    have := binds_sizes (F.params.map (·.1)) vs [] (ρ := []) (σ := []) (by simpa using hl) (by intro x s hx; simp [look] at hx)
    simpa [List.range_eq_range'] using this
  · rfl

theorem allowed_lt {P : Program} {O : Order} (hO : O.For P) {f : Nat} {F : Fun} (hF : P.funs[f]? = some F) {g : Nat} {vs ws : List Val}
    (h : Allowed vs F.calls g ws) : O.lt g ws f vs := by
  obtain ⟨c, hc, rfl, hs⟩ := h
  unfold Order.lt Order.measure
  rcases hO f F hF c hc with h | ⟨h, hd⟩
  · exact Prod.Lex.left _ _ h
  · obtain ⟨a, b, ha, hb, hlt⟩ := hs _ hd
    simp only at ha hb
    rw [h, ha, hb]
    exact Prod.Lex.right _ hlt

/-! ### The equation -/

/-- **`call` runs the function's body, in which calls are `call`** -/
theorem call_eq {P : Program} {cx : Cx} {O : Order} (hO : O.For P) (f : Nat) (vs : List Val) :
    call P cx O f vs = match P.funs[f]? with
      | some F => F.run cx (call P cx O) vs
      | none => M.stuck := by
  rw [call]
  cases hF : P.funs[f]? with
  | none => rfl
  | some F => exact run_congr fun g ws h => by simp [allowed_lt hO hF h]

/-- Nothing else satisfies the equation -/
theorem call_unique {P : Program} {cx : Cx} {O : Order} (hO : O.For P) (K : Calls)
    (hK : ∀ f vs, K f vs = match P.funs[f]? with
      | some F => F.run cx K vs
      | none => M.stuck) (f : Nat) (vs : List Val) : K f vs = call P cx O f vs := by
  rw [hK, call_eq hO]
  cases hF : P.funs[f]? with
  | none => rfl
  | some F =>
    refine run_congr fun g ws h => ?_
    have := allowed_lt hO hF h
    exact call_unique hO K hK g ws
termination_by O.measure f vs
decreasing_by assumption

/-! ### With fuel -/

/-- Run function f with calls nested at most n deep. It needs no proof that the program terminates -/
def callN (P : Program) (cx : Cx) : Nat → Calls
  | 0, _, _ => M.stuck
  | n + 1, f, vs => match P.funs[f]? with
    | some F => F.run cx (callN P cx n) vs
    | none => M.stuck

/-- The two do the same on `m`'s states: from each state, with enough fuel -/
def Eventually (m : Nat → M α) (m' : M α) : Prop := ∀ s, ∃ n₀, ∀ n, n₀ ≤ n → m n s = m' s

theorem ev_const (m : M α) : Eventually (fun _ => m) m := fun _ => ⟨0, fun _ _ => rfl⟩

theorem ev_bind {m : Nat → M α} {m' : M α} {f : Nat → α → M β} {f' : α → M β} (hm : Eventually m m')
    (hf : ∀ s a s', (m' s).res = .ok (a, s') → Eventually (fun n => f n a) (f' a)) :
    Eventually (fun n => M.bind (m n) (f n)) (M.bind m' f') := by
  intro s
  obtain ⟨n1, h1⟩ := hm s
  rcases hr : m' s with ⟨w, r | _ | _⟩
  · obtain ⟨n2, h2⟩ := hf s r.1 r.2 (by rw [hr]) r.2
    refine ⟨max n1 n2, fun n hn => ?_⟩
    simp only [M.bind, h1 n (by omega), hr, h2 n (by omega)]
  · exact ⟨n1, fun n hn => by simp only [M.bind, h1 n hn, hr]⟩
  · exact ⟨n1, fun n hn => by simp only [M.bind, h1 n hn, hr]⟩

/-- On the calls `cs` -/
def EvAgree (as : List Val) (cs : List Call) (K : Nat → Calls) (K' : Calls) : Prop :=
  ∀ g ws, Allowed as cs g ws → Eventually (fun n => K n g ws) (K' g ws)

theorem EvAgree.mono {as : List Val} {cs ds : List Call} {K : Nat → Calls} {K' : Calls} (h : EvAgree as ds K K') (hs : ∀ c ∈ cs, c ∈ ds) :
    EvAgree as cs K K' := fun g ws ha => h g ws (ha.mono hs)

mutual
theorem eval_ev {as : List Val} {cx : Cx} {K : Nat → Calls} {K' : Calls} : (e : Expr) → {ρ : Scope Val} → {σ : Scope (Option Size)} →
    SizesOk as ρ σ → EvAgree as (callsIn σ e) K K' → Eventually (fun n => eval cx (K n) ρ e) (eval cx K' ρ e)
  | .var _, _, _, _, _ | .float _, _, _, _, _ | .here, _, _, _, _ => by simp only [eval]; exact ev_const _
  | .con c t es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    exact ev_bind (evals_ev es hs hK) fun _ _ _ _ => ev_const _
  | .prim o es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    exact ev_bind (evals_ev es hs hK) fun _ _ _ _ => ev_const _
  | .extern o es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    exact ev_bind (evals_ev es hs hK) fun _ _ _ _ => ev_const _
  | .call f es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    refine ev_bind (evals_ev es hs (hK.mono fun c h => List.mem_cons_of_mem _ h)) fun s vs s' hv => ?_
    exact hK f vs ⟨_, List.mem_cons_self, rfl, by simpa using smallerArgs_ok hs es [] hv⟩
  | .op h f es, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    refine ev_bind (evals_ev es hs (hK.mono fun c h => List.mem_cons_of_mem _ h)) fun s vs s' hv => ?_
    simp only [perform, M.bind_eq]
    refine ev_bind (ev_const _) fun _ st _ _ => ev_bind ?_ fun _ _ _ _ => ev_const _
    exact hK f (st :: vs) ⟨_, List.mem_cons_self, rfl, by simpa using smallerArgs_ok hs es [st] hv⟩
  | .ite c a b, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    refine ev_bind (eval_ev c hs (hK.mono (by simp +contextual))) fun _ v _ _ => ?_
    split
    · exact eval_ev a hs (hK.mono (by simp +contextual))
    · exact eval_ev b hs (hK.mono (by simp +contextual))
    · exact ev_const _
  | .mtch t e arms, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    exact ev_bind (eval_ev e hs (hK.mono (by simp +contextual))) fun _ v _ hv => evalArms_ev arms hs hv (hK.mono (by simp +contextual))
  | .fail t m l, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    exact ev_bind (eval_ev m hs (hK.mono (by simp +contextual))) fun _ _ _ _ =>
      ev_bind (eval_ev l hs (hK.mono (by simp +contextual))) fun _ _ _ _ => ev_const _
  | .report lv d m l, ρ, σ, hs, hK => by
    simp only [callsIn] at hK
    simp only [eval, M.bind_eq]
    refine ev_bind (eval_ev d hs (hK.mono (by simp +contextual))) fun _ v _ _ => ?_
    have hrest : Eventually (fun n => M.bind (eval cx (K n) ρ m) fun m => M.bind (eval cx (K n) ρ l) fun l => pure (m, l))
        (M.bind (eval cx K' ρ m) fun m => M.bind (eval cx K' ρ l) fun l => pure (m, l)) :=
      ev_bind (eval_ev m hs (hK.mono (by simp +contextual))) fun _ _ _ _ =>
        ev_bind (eval_ev l hs (hK.mono (by simp +contextual))) fun _ _ _ _ => ev_const _
    have go : ∀ d, Eventually (fun n => reportOf cx lv d (M.bind (eval cx (K n) ρ m) fun m => M.bind (eval cx (K n) ρ l) fun l => pure (m, l)))
        (reportOf cx lv d (M.bind (eval cx K' ρ m) fun m => M.bind (eval cx K' ρ l) fun l => pure (m, l))) := by
      intro d
      simp only [reportOf]
      split
      · exact ev_const _
      · exact ev_bind hrest fun _ _ _ _ => ev_const _
    unfold report
    split
    · exact go _
    · exact go _
    · exact ev_const _
theorem evals_ev {as : List Val} {cx : Cx} {K : Nat → Calls} {K' : Calls} : (es : Exprs) → {ρ : Scope Val} → {σ : Scope (Option Size)} →
    SizesOk as ρ σ → EvAgree as (callsInAll σ es) K K' → Eventually (fun n => evals cx (K n) ρ es) (evals cx K' ρ es)
  | .nil, _, _, _, _ => by simp only [evals]; exact ev_const _
  | .cons e es, ρ, σ, hs, hK => by
    simp only [callsInAll] at hK
    simp only [evals, M.bind_eq]
    exact ev_bind (eval_ev e hs (hK.mono (by simp +contextual))) fun _ _ _ _ =>
      ev_bind (evals_ev es hs (hK.mono (by simp +contextual))) fun _ _ _ _ => ev_const _
theorem evalArms_ev {as : List Val} {cx : Cx} {K : Nat → Calls} {K' : Calls} : (arms : Arms) → {ρ : Scope Val} → {σ : Scope (Option Size)} →
    SizesOk as ρ σ → {e : Expr} → {s s' : List Val} → {v : Val} → (eval cx K' ρ e s).res = .ok (v, s') →
    EvAgree as (callsInArms σ e arms) K K' → Eventually (fun n => evalArms cx (K n) ρ v arms) (evalArms cx K' ρ v arms)
  | .nil, _, _, _, _, _, _, _, _, _ => by simp only [evalArms]; exact ev_const _
  | .plain p b rest, ρ, σ, hs, e, _, _, v, hv, hK => by
    simp only [callsInArms] at hK
    simp only [evalArms]
    split
    · rename_i hb
      exact eval_ev b (scrut_ok hs e hv hb hs) (hK.mono (by simp +contextual))
    · exact evalArms_ev rest hs hv (hK.mono (by simp +contextual))
  | .guarded p g b rest, ρ, σ, hs, e, _, _, v, hv, hK => by
    simp only [callsInArms] at hK
    have hrest := evalArms_ev rest hs hv (hK.mono (by simp +contextual))
    simp only [evalArms, M.bind_eq]
    split
    · rename_i hb
      have hs' := scrut_ok hs e hv hb hs
      refine ev_bind (eval_ev g hs' (hK.mono (by simp +contextual))) fun _ w _ _ => ?_
      split
      · exact eval_ev b hs' (hK.mono (by simp +contextual))
      · exact hrest
      · exact ev_const _
    · exact hrest
end

/-- **With enough fuel the evaluator with fuel does what `call` does**, on every function, arguments and states -/
theorem callN_eventually {P : Program} {cx : Cx} {O : Order} (hO : O.For P) (f : Nat) (vs : List Val) :
    Eventually (fun n => callN P cx n f vs) (call P cx O f vs) := by
  intro s
  have : ∃ n₀, ∀ n, n₀ ≤ n → callN P cx (n + 1) f vs s = call P cx O f vs s := by
    rw [call_eq hO]
    simp only [callN]
    cases hF : P.funs[f]? with
    | none => exact ⟨0, fun _ _ => rfl⟩
    | some F =>
      simp only [Fun.run]
      by_cases hl : vs.length = F.params.length
      · simp only [hl, ite_true]
        refine eval_ev (K := fun n => callN P cx n) (as := vs) F.body
          (σ := binds (F.params.map (·.1)) ((List.range F.params.length).map fun i => some (.param i)) []) ?_ ?_ s
        · have := binds_sizes (F.params.map (·.1)) vs [] (ρ := []) (σ := []) (by simpa using hl) (by intro x s hx; simp [look] at hx)
          simpa [List.range_eq_range'] using this
        · intro g ws h
          have := allowed_lt hO hF h
          exact callN_eventually hO g ws
      · simp only [hl, ite_false]; exact ⟨0, fun _ _ => by trivial⟩
  obtain ⟨n₀, h⟩ := this
  exact ⟨n₀ + 1, fun n hn => by
    obtain ⟨m, rfl⟩ : ∃ m, n = m + 1 := ⟨n - 1, by omega⟩
    exact h m (by omega)⟩
termination_by O.measure f vs
decreasing_by assumption

end Pact
