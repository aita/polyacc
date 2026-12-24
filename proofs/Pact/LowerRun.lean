import Pact.LowerSound
import Pact.RecursionSound
/-!
# Whole programs: calls, and loops for self tail calls
-/
namespace Pact

theorem lowerFuns_get (P : Program) (f : Nat) : (lowerFuns P)[f]? = P.funs[f]?.map fun F => F.low P.types f := by
  simp [lowerFuns, List.getElem?_mapIdx]

theorem get_params_lt : (vs : List Val) → (i : Nat) → (ρ : Vars) → {x : Nat} → x < i → get (params i vs ρ) x = get ρ x
  | [], _, _, _, _ => rfl
  | v :: vs, i, ρ, x, h => by
    simp only [params]
    rw [get_params_lt vs (i + 1) _ (by omega)]
    simp only [get]
    split
    · omega
    · rfl

theorem get_params : (vs : List Val) → (i : Nat) → (ρ : Vars) → {j : Nat} → {v : Val} → vs[j]? = some v → get (params i vs ρ) (i + j) = some v
  | [], _, _, _, _, h => by simp at h
  | w :: vs, i, ρ, 0, v, h => by
    simp only [List.getElem?_cons_zero, Option.some.injEq] at h
    simp only [params, Nat.add_zero]
    rw [get_params_lt vs (i + 1) _ (by omega)]
    simp [get, h]
  | w :: vs, i, ρ, j + 1, v, h => by
    simp only [List.getElem?_cons_succ] at h
    simp only [params]
    have := get_params vs (i + 1) ((i, w) :: ρ) h
    rwa [show i + (j + 1) = i + 1 + j by omega]

/-- The names of the parameters stand for the first variables -/
theorem params_env {F : Frame} : (xs : List String) → (vs : List Val) → (i : Nat) → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → vs.length = xs.length →
    Env F σ ρs ρ → Lev i ρ → Env F (binds xs ((List.range' i xs.length).map .var) σ) (binds xs vs ρs) (params i vs ρ) ∧ Lev (i + xs.length) (params i vs ρ)
  | [], [], i, _, _, _, _, he, hl => ⟨he, hl⟩
  | [], _ :: _, _, _, _, _, h, _, _ | _ :: _, [], _, _, _, _, h, _, _ => by simp at h
  | x :: xs, v :: vs, i, _, _, _, h, he, hl => by
    simp only [List.length_cons, List.range'_succ, List.map_cons, binds, params]
    have := params_env xs vs (i + 1) (by simpa using h) ((he.ext (ext_cons hl v)).cons (a := .var i) (v := v) (by simp [Atom.val, get]) x)
      (lev_cons hl (Nat.le_refl _) v)
    rwa [show i + (xs.length + 1) = i + 1 + xs.length by omega]

/-- With the same depth of calls the lowered function does what the function does. Where that runs out of depth or is stuck, nothing is said -/
theorem lowered (P : Program) (host : Host) : (n : Nat) → (l : Loc) → (f : Nat) → (vs : List Val) →
    Ref (callN P ⟨P.types, host, l⟩ n f vs) (runN (lowerFuns P) P.types host n l f vs)
  | 0, _, _, _ => .stuck
  | n + 1, l, f, vs => by
    simp only [callN, runN, lowerFuns_get]
    cases hF : P.funs[f]? with
    | none => exact .stuck
    | some F =>
      simp only [Option.map_some, Fun.run, Fun.low]
      by_cases hl : vs.length = F.params.length
      · simp only [hl, ite_true]
        have he := params_env (F := ⟨P.types, host, l, []⟩) (F.params.map (·.1)) vs 0 (σ := []) (ρs := []) (ρ := []) (by simpa using hl)
          (fun x v h => by simp [look] at h) (fun x v h => by simp [get] at h)
        simp only [List.length_map, Nat.zero_add, ← List.range_eq_range'] at he
        refine fin_block (expr_low (F := ⟨P.types, host, l, []⟩) (l := l) (fun g ws => lowered P host n l g ws) F.body rfl he.1 he.2 ⟨fun _ => rfl, ?_⟩)
        intro g hg
        cases hg
        refine ⟨_, vs, fun _ => rfl, fun i v hi => by simpa using get_params vs 0 [] hi, fun ws _ => lowered P host n l f ws, fun ws hws s => ?_⟩
        cases n with
        | zero => rfl
        | succ n =>
          simp only [callN, hF, Fun.run]
          rw [ite_eq_right (by omega)]; rfl
      · simp only [hl, ite_false]; exact .stuck

/-- **The lowering of functions.** A well-typed program with structural recursion: the lowered function comes to the same value or first error,
with the same reports in the same order and the same states, from some number of calls and rounds on -/
theorem lower_run {P : Program} (h : P.check = true) {host : Host} (hH : HostOk P host) (l : Loc) {f : Nat} {F : Fun} (hF : P.funs[f]? = some F)
    {vs : List Val} (hv : Val.hasAll P.types vs (F.params.map (·.2)) = true) {s : List Val} (hs : StatesOk P s) :
    ∃ n₀, ∀ n, n₀ ≤ n → runN (lowerFuns P) P.types host n l f vs s = P.run ⟨P.types, host, l⟩ f vs s := by
  have h' := h
  simp only [Program.check, Bool.and_eq_true] at h'
  obtain ⟨n₀, hn⟩ := run_terminates h'.2 ⟨P.types, host, l⟩ f vs s
  refine ⟨n₀, fun n hle => ?_⟩
  have hs := run_safe h (cx := ⟨P.types, host, l⟩) rfl hH hF hv s hs
  rcases lowered P host n l f vs s with hr | hr
  · rw [hn n hle] at hr
    rw [hr] at hs
    exact hs.elim
  · rw [hr, hn n hle]

/-- **The lowering of actions**, guards and the actions of inlined rules: `σ` says which operands the names of slots and locations stand for, and
`at_` what `$loc` is -/
theorem lower_action {P : Program} (h : P.check = true) {F : Frame} (hT : F.types = P.types) (hH : HostOk P F.host) {l : Loc} {e : Expr} {Γ : Scope Ty}
    {t : Ty} (ht : infer P Γ e = some t) {ρs : Scope Val} (hρ : ScopeOk P.types ρs Γ) {at_ : Atom} {σ : Scope Atom} {ρ : Vars} {n : Nat}
    (ha : at_.val F ρ = some (.loc l)) (he : Env F σ ρs ρ) (hl : Lev n ρ) {s : List Val} (hs : StatesOk P s) :
    ∃ m₀, ∀ m, m₀ ≤ m → M.bind ((e.low F.types at_ none σ n).block.run F (runN (lowerFuns P) P.types F.host m) ρ) value s =
      eval (F.cx l) (P.run (F.cx l)) ρs e s := by
  have h' := h
  simp only [Program.check, Bool.and_eq_true] at h'
  have hcx : F.cx l = ⟨P.types, F.host, l⟩ := by simp only [Frame.cx, hT]
  obtain ⟨m₀, hm⟩ := eval_ev (cx := F.cx l) (as := []) (K := fun n => callN P (F.cx l) n) (K' := P.run (F.cx l)) e (ρ := ρs) (σ := [])
    (fun x s hx => by simp [look] at hx) (fun g ws _ => callN_eventually (order_for h'.2) g ws) s
  refine ⟨m₀, fun m hle => ?_⟩
  have hm : eval (F.cx l) (callN P (F.cx l) m) ρs e s = eval (F.cx l) (P.run (F.cx l)) ρs e s := hm m hle
  have hsafe := action_safe h (cx := F.cx l) hT hH ht hρ s hs
  have := fin_block (expr_low (F := F) (l := l) (Ks := callN P (F.cx l) m) (K := runN (lowerFuns P) P.types F.host m)
    (fun g ws => hcx ▸ lowered P F.host m l g ws) e ha he hl .value)
  rcases this s with hr | hr
  · rw [hm] at hr
    rw [hr] at hsafe
    exact hsafe.elim
  · rw [hr, hm]

end Pact
