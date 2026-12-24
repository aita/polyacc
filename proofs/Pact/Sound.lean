import Pact.PrimSound
import Pact.ExhaustComplete
/-!
# Type soundness

`eval_sound`: a well-typed expression, evaluated where its variables have values of their types and
calls give values of the functions' types, comes to a value of its type or to an error of `Err`. It is
never `stuck`: in particular every `match` finds an arm.
-/
namespace Pact

/-- What the host provides has the types that the spec declares -/
def HostOk (P : Program) (host : Host) : Prop :=
  ∀ i X vs v, P.externs[i]? = some X → Val.hasAll P.types vs X.params = true → host.extern i vs = .ok v → v.has P.types X.ret = true

/-- The states of the handlers have their types -/
def StatesOk (P : Program) (s : List Val) : Prop := Val.hasAll P.types s P.states = true

/-- From states of their types, `m` comes to a value with property Q and to such states, or to an error; it is not stuck -/
def Safe (P : Program) (Q : α → Prop) (m : M α) : Prop :=
  ∀ s, StatesOk P s → (m s).res.Ok fun r => Q r.1 ∧ StatesOk P r.2

/-- The variables have values of their types -/
def ScopeOk (D : Decls) (ρ : Scope Val) (Γ : Scope Ty) : Prop :=
  ∀ x t, look Γ x = some t → ∃ v, look ρ x = some v ∧ v.has D t = true

/-- Calls on values of the parameters' types are safe -/
def CallsOk (P : Program) (K : Calls) : Prop :=
  ∀ f F vs, P.funs[f]? = some F → Val.hasAll P.types vs (F.params.map (·.2)) = true → Safe P (fun v => v.has P.types F.ret = true) (K f vs)

theorem safe_pure {P : Program} {Q : α → Prop} {a : α} (h : Q a) : Safe P Q (M.pure a) := fun _ hs => ⟨h, hs⟩

theorem safe_fail {P : Program} {Q : α → Prop} (e : Err) (l : Loc) : Safe P Q (M.fail e l) := fun _ _ => trivial

theorem safe_bind {P : Program} {Q : α → Prop} {R : β → Prop} {m : M α} {f : α → M β} (hm : Safe P Q m) (hf : ∀ a, Q a → Safe P R (f a)) :
    Safe P R (M.bind m f) := by
  intro s hs
  have := hm s hs
  simp only [M.bind]
  rcases h : m s with ⟨w, _ | _ | _⟩ <;> simp only [h, Res.Ok] at this ⊢
  exact hf _ this.1 _ this.2

theorem safe_ofRes {P : Program} {Q : α → Prop} {r : Res α} (h : r.Ok Q) : Safe P Q (M.ofRes r) := by
  cases r <;> simp only [Res.Ok, M.ofRes] at h ⊢
  · exact safe_pure h
  · exact safe_fail _ _

theorem scope_cons {D : Decls} {ρ : Scope Val} {Γ : Scope Ty} (h : ScopeOk D ρ Γ) {x : String} {v : Val} {t : Ty} (hv : v.has D t = true) :
    ScopeOk D ((x, v) :: ρ) ((x, t) :: Γ) := by
  intro y u hu
  simp only [look] at hu ⊢
  split <;> simp_all
  exact h y u hu

mutual
/-- The variables of a pattern that matches have values of their types -/
theorem bind_ok {D : Decls} : (p : Pat) → {v : Val} → {t : Ty} → {ρ ρ' : Scope Val} → {Γ Γ' : Scope Ty} → p.ctx D t Γ = some Γ' →
    v.has D t = true → p.bind v ρ = some ρ' → ScopeOk D ρ Γ → ScopeOk D ρ' Γ'
  | .wild, _, _, _, _, _, _, hc, _, hb, h => by
    simp only [Pat.ctx, Pat.bind, Option.some.injEq] at hc hb; subst hc; subst hb; exact h
  | .var x, _, _, _, _, _, _, hc, hv, hb, h => by
    simp only [Pat.ctx, Pat.bind, Option.some.injEq] at hc hb; subst hc; subst hb; exact scope_cons h hv
  | .as x p, _, _, _, _, _, _, hc, hv, hb, h => by
    simp only [Pat.ctx, Pat.bind] at hc hb; exact bind_ok p hc hv hb (scope_cons h hv)
  | .con c ps, .con d l vs, t, _, _, _, _, hc, hv, hb, h => by
    simp only [Pat.bind] at hb
    split at hb <;> try simp at hb
    rename_i e; subst e
    obtain ⟨ts, hts, hvs⟩ := has_con hv
    simp only [Pat.ctx, hts] at hc
    exact bindAll_ok ps hc hvs hb h
  | .con _ _, .float _, _, _, _, _, _, _, _, hb, _ | .con _ _, .loc _, _, _, _, _, _, _, _, hb, _
  | .con _ _, .mapNil, _, _, _, _, _, _, _, hb, _ | .con _ _, .mapCons _ _ _, _, _, _, _, _, _, _, hb, _ => by simp [Pat.bind] at hb
theorem bindAll_ok {D : Decls} : (ps : List Pat) → {vs : List Val} → {ts : List Ty} → {ρ ρ' : Scope Val} → {Γ Γ' : Scope Ty} →
    Pat.ctxAll D ps ts Γ = some Γ' → Val.hasAll D vs ts = true → Pat.bindAll ps vs ρ = some ρ' → ScopeOk D ρ Γ → ScopeOk D ρ' Γ'
  | [], [], [], _, _, _, _, hc, _, hb, h => by
    simp only [Pat.ctxAll, Pat.bindAll, Option.some.injEq] at hc hb; subst hc; subst hb; exact h
  | [], _ :: _, _, _, _, _, _, _, _, hb, _ => by simp [Pat.bindAll] at hb
  | [], [], _ :: _, _, _, _, _, hc, _, _, _ => by simp [Pat.ctxAll] at hc
  | _ :: _, [], _, _, _, _, _, _, _, hb, _ => by simp [Pat.bindAll] at hb
  | _ :: _, _ :: _, [], _, _, _, _, hc, _, _, _ => by simp [Pat.ctxAll] at hc
  | p :: ps, v :: vs, t :: ts, ρ, _, Γ, _, hc, hv, hb, h => by
    simp only [Pat.ctxAll, Pat.bindAll] at hc hb
    simp only [Val.hasAll, Bool.and_eq_true] at hv
    split at hc <;> try simp at hc
    split at hb <;> try simp at hb
    rename_i h1 _ _ h2
    exact bindAll_ok ps hc hv.2 hb (bind_ok p h1 hv.1 h2 h)
end

theorem binds_ok {D : Decls} : (xs : List String) → {vs : List Val} → {ts : List Ty} → {ρ : Scope Val} → {Γ : Scope Ty} →
    Val.hasAll D vs ts = true → ScopeOk D ρ Γ → ScopeOk D (binds xs vs ρ) (binds xs ts Γ)
  | [], _, _, _, _, _, h => by simpa [binds] using h
  | _ :: _, [], [], _, _, _, h => by simpa [binds] using h
  | _ :: _, [], _ :: _, _, _, hv, _ => by simp [Val.hasAll] at hv
  | _ :: _, _ :: _, [], _, _, hv, _ => by simp [Val.hasAll] at hv
  | x :: xs, v :: vs, t :: ts, _, _, hv, h => by
    simp only [Val.hasAll, Bool.and_eq_true] at hv
    simpa [binds] using binds_ok xs hv.2 (scope_cons h hv.1)

theorem safe_perform {P : Program} {K : Calls} (hK : CallsOk P K) {h f : Nat} {vs : List Val} {F : Fun} {st t : Ty} {ts : List Ty}
    (hf : P.funs[f]? = some F) (hst : P.states[h]? = some st) (hp : F.params.map (·.2) = st :: ts) (hr : F.ret = .tuple [t, st])
    (hv : Val.hasAll P.types vs ts = true) : Safe P (fun v => v.has P.types t = true) (perform K h f vs) := by
  unfold perform
  simp only [M.bind_eq, M.pure_eq]
  refine safe_bind (Q := fun v => v.has P.types st = true) ?_ fun s hs => ?_
  · intro s hs
    obtain ⟨v, hv, ht⟩ := hasAll_get hs h hst
    simp only [M.getState, hv, Res.Ok]
    exact ⟨ht, hs⟩
  · refine safe_bind (hK f F (s :: vs) hf (by simp [hp, Val.hasAll, hs, hv])) fun r hr' => ?_
    rw [hr] at hr'
    obtain ⟨l, x, s', rfl, hx, hs'⟩ := has_pair hr'
    refine safe_bind (Q := fun _ => True) ?_ fun _ _ => safe_pure hx
    intro σ hσ
    exact ⟨trivial, hasAll_set hσ h hst hs'⟩

theorem safe_report {P : Program} {cx : Cx} {lv : Level} {d : Val} {a : Ty} (hd : d.has P.types (.option a) = true) {rest : M (Val × Val)}
    (hr : Safe P (fun r => r.1.has P.types .string = true ∧ r.2.has P.types .loc = true) rest) :
    Safe P (fun v => v.has P.types .unit = true) (report cx lv d rest) := by
  have go : ∀ d', Safe P (fun v => v.has P.types .unit = true) (reportOf cx lv d' rest) := by
    intro d'
    unfold reportOf
    simp only [M.bind_eq, M.pure_eq]
    split
    · exact safe_pure (ofUnit_has _)
    · refine safe_bind hr fun r ⟨h1, h2⟩ => ?_
      obtain ⟨m, l⟩ := r
      obtain ⟨m, _, rfl⟩ := has_string h1
      obtain ⟨l, rfl⟩ := has_loc h2
      refine safe_bind (Q := fun _ => True) ?_ fun _ _ => safe_pure (ofUnit_has _)
      exact fun s hs => ⟨trivial, hs⟩
  unfold report
  rcases has_option hd with ⟨l, rfl⟩ | ⟨l, x, rfl, _⟩ <;> exact go _

mutual
theorem eval_sound {P : Program} {cx : Cx} {K : Calls} (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hK : CallsOk P K) :
    (e : Expr) → {Γ : Scope Ty} → {ρ : Scope Val} → {t : Ty} → infer P Γ e = some t → ScopeOk P.types ρ Γ →
    Safe P (fun v => v.has P.types t = true) (eval cx K ρ e)
  | .var x, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    obtain ⟨v, hv, ht⟩ := hρ x t h
    simp only [eval, hv]
    exact safe_pure ht
  | .con c u es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i ts us hc hes
    obtain ⟨rfl, rfl⟩ := h
    simp only [eval, M.bind_eq, M.pure_eq]
    exact safe_bind (evals_sound hcx hH hK es hes hρ) fun vs hvs => safe_pure (has_con_of hc hvs)
  | .float f, _, _, _, h, _ => by
    simp only [infer, Option.some.injEq] at h; subst h
    simp only [eval]; exact safe_pure (by simp [Val.has])
  | .here, _, _, _, h, _ => by
    simp only [infer, Option.some.injEq] at h; subst h
    simp only [eval]; exact safe_pure (by simp [Val.has])
  | .prim o es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i ts hes
    simp only [eval, M.bind_eq]
    refine safe_bind (evals_sound hcx hH hK es hes hρ) fun vs hvs => safe_ofRes ?_
    rw [← hcx] at h hvs ⊢
    exact prim_sound cx o vs ts t h hvs
  | .call f es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i F ts hF hes
    obtain ⟨rfl, rfl⟩ := h
    simp only [eval, M.bind_eq]
    exact safe_bind (evals_sound hcx hH hK es hes hρ) fun vs hvs => hK f F vs hF hvs
  | .extern i es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i X ts hX hes
    obtain ⟨rfl, rfl⟩ := h
    simp only [eval, M.bind_eq, M.pure_eq]
    refine safe_bind (evals_sound hcx hH hK es hes hρ) fun vs hvs => ?_
    split
    · rename_i v hv; exact safe_pure (hH i X vs v hX hvs hv)
    · exact safe_fail _ _
  | .op i f es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i F st ts hF hst hes
    obtain ⟨hp, h⟩ := h
    split at h <;> simp at h
    rename_i t' st' hr
    obtain ⟨rfl, rfl⟩ := h
    simp only [eval, M.bind_eq]
    exact safe_bind (evals_sound hcx hH hK es hes hρ) fun vs hvs => safe_perform hK hF hst hp hr hvs
  | .ite c a b, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i t' u hc ha hb
    obtain ⟨rfl, rfl⟩ := h
    simp only [eval, M.bind_eq]
    refine safe_bind (eval_sound hcx hH hK c hc hρ) fun v hv => ?_
    obtain ⟨n, l, rfl⟩ := has_bool hv
    cases n
    · exact eval_sound hcx hH hK b hb hρ
    · exact eval_sound hcx hH hK a ha hρ
  | .mtch u s arms, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i w hs
    obtain ⟨⟨hex, harms⟩, rfl⟩ := h
    simp only [eval, M.bind_eq]
    exact safe_bind (eval_sound hcx hH hK s hs hρ) fun v hv =>
      evalArms_sound hcx hH hK arms harms hv hρ (exhaustive_sound (arms_fit arms harms) hex hv)
  | .fail u m lo, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> simp at h
    rename_i hm hl; subst h
    simp only [eval, M.bind_eq]
    refine safe_bind (eval_sound hcx hH hK m hm hρ) fun v hv => safe_bind (eval_sound hcx hH hK lo hl hρ) fun w hw => ?_
    obtain ⟨n, l, rfl⟩ := has_string hv
    obtain ⟨k, rfl⟩ := has_loc hw
    exact safe_fail _ _
  | .report lv d m l, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> simp at h
    rename_i hd hm hl; subst h
    simp only [eval, M.bind_eq, M.pure_eq]
    refine safe_bind (eval_sound hcx hH hK d hd hρ) fun v hv => safe_report hv ?_
    exact safe_bind (eval_sound hcx hH hK m hm hρ) fun m hm => safe_bind (eval_sound hcx hH hK l hl hρ) fun l hl => safe_pure ⟨hm, hl⟩
theorem evals_sound {P : Program} {cx : Cx} {K : Calls} (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hK : CallsOk P K) :
    (es : Exprs) → {Γ : Scope Ty} → {ρ : Scope Val} → {ts : List Ty} → inferAll P Γ es = some ts → ScopeOk P.types ρ Γ →
    Safe P (fun vs => Val.hasAll P.types vs ts = true) (evals cx K ρ es)
  | .nil, _, _, _, h, _ => by
    simp only [inferAll, Option.some.injEq] at h; subst h
    simp only [evals]; exact safe_pure (by simp [Val.hasAll])
  | .cons e es, _, _, _, h, hρ => by
    simp only [inferAll] at h
    split at h <;> simp at h
    rename_i h1 h2; subst h
    simp only [evals, M.bind_eq, M.pure_eq]
    exact safe_bind (eval_sound hcx hH hK e h1 hρ) fun v hv => safe_bind (evals_sound hcx hH hK es h2 hρ) fun vs hvs =>
      safe_pure (by simp [Val.hasAll, hv, hvs])
theorem evalArms_sound {P : Program} {cx : Cx} {K : Calls} (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hK : CallsOk P K) :
    (arms : Arms) → {Γ : Scope Ty} → {ρ : Scope Val} → {u t : Ty} → {v : Val} → checkArms P Γ u t arms = true → v.has P.types u = true →
    ScopeOk P.types ρ Γ → (∃ p ∈ arms.unguarded, p.matches v = true) → Safe P (fun v => v.has P.types t = true) (evalArms cx K ρ v arms)
  | .nil, _, _, _, _, _, _, _, _, ⟨_, h, _⟩ => by simp [Arms.unguarded] at h
  | .plain p e rest, Γ, ρ, u, t, v, h, hv, hρ, ⟨q, hq, hm⟩ => by
    simp only [checkArms, Bool.and_eq_true] at h
    obtain ⟨h, hrest⟩ := h
    split at h <;> simp at h
    rename_i Γ' hΓ
    simp only [evalArms]
    split
    · rename_i ρ' hb
      exact eval_sound hcx hH hK e h (bind_ok p hΓ hv hb hρ)
    · rename_i hb
      refine evalArms_sound hcx hH hK rest hrest hv hρ ⟨q, ?_, hm⟩
      simp only [Arms.unguarded, List.mem_cons] at hq
      rcases hq with rfl | hq
      · rw [← bind_isSome q v ρ, hb] at hm; simp at hm
      · exact hq
  | .guarded p g e rest, Γ, ρ, u, t, v, h, hv, hρ, hq => by
    simp only [checkArms, Bool.and_eq_true] at h
    obtain ⟨h, hrest⟩ := h
    split at h <;> simp at h
    rename_i Γ' hΓ
    have hgo := evalArms_sound hcx hH hK rest hrest hv hρ hq
    simp only [evalArms, M.bind_eq]
    split
    · rename_i ρ' hb
      have hρ' := bind_ok p hΓ hv hb hρ
      refine safe_bind (eval_sound hcx hH hK g h.1 hρ') fun w hw => ?_
      obtain ⟨n, l, rfl⟩ := has_bool hw
      cases n
      · exact hgo
      · exact eval_sound hcx hH hK e h.2 hρ'
    · exact hgo
theorem arms_fit {P : Program} {Γ : Scope Ty} {u t : Ty} : (arms : Arms) → checkArms P Γ u t arms = true →
    ∀ p ∈ arms.unguarded, p.fits P.types u = true
  | .nil, _, _, h => by simp [Arms.unguarded] at h
  | .plain p e rest, h, q, hq => by
    simp only [checkArms, Bool.and_eq_true] at h
    simp only [Arms.unguarded, List.mem_cons] at hq
    rcases hq with rfl | hq
    · obtain ⟨h, _⟩ := h
      split at h <;> simp at h
      rename_i hΓ
      rw [← ctx_isSome P.types q u Γ, hΓ]; rfl
    · exact arms_fit rest h.2 q hq
  | .guarded p g e rest, h, q, hq => by
    simp only [checkArms, Bool.and_eq_true] at h
    exact arms_fit rest h.2 q hq
end

/-- A well-typed function gives values of its type, if what it calls does -/
theorem run_sound {P : Program} {cx : Cx} {K : Calls} (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hK : CallsOk P K)
    {F : Fun} (hF : F.check P = true) {vs : List Val} (hv : Val.hasAll P.types vs (F.params.map (·.2)) = true) :
    Safe P (fun v => v.has P.types F.ret = true) (F.run cx K vs) := by
  have hl := hasAll_length hv
  simp only [List.length_map] at hl
  simp only [Fun.run, hl, ite_true]
  exact eval_sound hcx hH hK F.body (by simpa [Fun.check] using hF) (binds_ok _ hv (by intro x t h; simp [look] at h))

end Pact
