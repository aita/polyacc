import Pact.LowerRun
/-!
# Arms that nobody needs

The lowering leaves out what comes after an arm that always matches, and the arms with a guard after the last one without: since the match is
exhaustive without them, they are never reached. That is so for values of the right type, so the proof goes along the types.
-/
namespace Pact

/-- The only constructor of its types -/
def onlyOne : Con → Bool
  | .unit | .tuple _ | .record _ => true
  | _ => false

/-- `is_irrefutable`: it matches every value of its type, without a look at the number of constructors -/
def irrefutable : Pat → Bool
  | .wild | .var _ => true
  | .as _ p => irrefutable p
  | .con c ps => onlyOne c && all ps
where
  all : List Pat → Bool
    | [] => true
    | p :: ps => irrefutable p && all ps

mutual
def Expr.trim : Expr → Expr
  | .var x => .var x
  | .con c t es => .con c t es.trim
  | .float f => .float f
  | .here => .here
  | .prim o es => .prim o es.trim
  | .call f es => .call f es.trim
  | .extern i es => .extern i es.trim
  | .op h f es => .op h f es.trim
  | .ite c a b => .ite c.trim a.trim b.trim
  | .mtch t s arms => .mtch t s.trim arms.trim
  | .fail t m l => .fail t m.trim l.trim
  | .report lv d m l => .report lv d.trim m.trim l.trim
def Exprs.trim : Exprs → Exprs
  | .nil => .nil
  | .cons e es => .cons e.trim es.trim
def Arms.trim : Arms → Arms
  | .nil => .nil
  | .plain p e rest => .plain p e.trim (if irrefutable p then .nil else rest.trim)
  | .guarded p g e rest => match rest.trim with
    | .nil => .nil
    | r => .guarded p g.trim e.trim r
end

def Program.trim (P : Program) : Program := { P with funs := P.funs.map fun F => { F with body := F.body.trim } }

/-! ### Patterns that always match -/

theorem only_con {D : Decls} {t : Ty} {c : Con} {ts : List Ty} (h : conTys D t c = some ts)
    (hc : onlyOne c = true) {v : Val} (hv : v.has D t = true) :
    ∃ l vs, v = .con c l vs ∧ Val.hasAll D vs ts = true := by
  have one : allCons D t = some [c] := by
    cases c <;> simp [onlyOne] at hc <;> cases t <;> simp only [conTys, reduceCtorEq] at h <;> try (first | rfl | simp [allCons]; done)
    · split at h <;> simp_all [allCons]
    · split at h <;> try simp at h
      split at h <;> simp_all [allCons]
  obtain ⟨d, l, vs, rfl⟩ := has_allCons one hv
  obtain ⟨us, hd, hvs⟩ := has_con hv
  have : d = c := by simpa using (allCons_mem one d).2 (by rw [hd]; rfl)
  subst this
  rw [h] at hd; cases hd
  exact ⟨l, vs, rfl, hvs⟩

mutual
theorem irrefutable_matches {D : Decls} : (p : Pat) → {t : Ty} → {v : Val} → irrefutable p = true → p.fits D t = true → v.has D t = true → p.matches v = true
  | .wild, _, _, _, _, _ | .var _, _, _, _, _, _ => by simp [Pat.matches]
  | .as _ p, _, _, h, hf, hv => by
    simp only [irrefutable] at h
    simp only [Pat.fits] at hf
    simpa only [Pat.matches] using irrefutable_matches p h hf hv
  | .con c ps, t, v, h, hf, hv => by
    simp only [irrefutable, Bool.and_eq_true] at h
    simp only [Pat.fits] at hf
    split at hf <;> try simp at hf
    rename_i ts hc
    obtain ⟨l, vs, rfl, hvs⟩ := only_con hc h.1 hv
    simpa [Pat.matches] using irrefutables_match ps h.2 hf hvs
theorem irrefutables_match {D : Decls} : (ps : List Pat) → {ts : List Ty} → {vs : List Val} → irrefutable.all ps = true → Pat.fitsAll D ps ts = true →
    Val.hasAll D vs ts = true → Pat.matchesAll ps vs = true
  | [], [], [], _, _, _ => by simp [Pat.matchesAll]
  | [], _ :: _, _, _, h, _ | _ :: _, [], _, _, h, _ => by simp [Pat.fitsAll] at h
  | [], [], _ :: _, _, _, h | _ :: _, _ :: _, [], _, _, h => by simp [Val.hasAll] at h
  | p :: ps, t :: ts, v :: vs, h, hf, hv => by
    simp only [irrefutable.all, Bool.and_eq_true] at h
    simp only [Pat.fitsAll, Bool.and_eq_true] at hf
    simp only [Val.hasAll, Bool.and_eq_true] at hv
    simp only [Pat.matchesAll, irrefutable_matches p h.1 hf.1 hv.1, irrefutables_match ps h.2 hf.2 hv.2, Bool.and_self]
end

/-! ### The same, along the types -/

/-- From states of their types: the first is stuck, or both do the same, and it comes to a value with property Q or to an error -/
def TSim (P : Program) (Q : α → Prop) (m m' : M α) : Prop :=
  ∀ s, StatesOk P s → (m s).res = .stuck ∨ m' s = m s ∧ (m s).res.Ok fun r => Q r.1 ∧ StatesOk P r.2

theorem TSim.of_safe {P : Program} {Q : α → Prop} {m : M α} (h : Safe P Q m) : TSim P Q m m := fun s hs => .inr ⟨rfl, h s hs⟩
theorem TSim.stuck {P : Program} {Q : α → Prop} {m : M α} : TSim P Q M.stuck m := fun _ _ => .inl rfl
theorem tsim_pure {P : Program} {Q : α → Prop} {a : α} (h : Q a) : TSim P Q (M.pure a) (M.pure a) := .of_safe (safe_pure h)
theorem tsim_fail {P : Program} {Q : α → Prop} (e : Err) (l : Loc) : TSim P Q (M.fail e l) (M.fail e l) := .of_safe (safe_fail e l)

theorem tsim_bind {P : Program} {Q : α → Prop} {R : β → Prop} {m m' : M α} {f f' : α → M β} (hm : TSim P Q m m')
    (hf : ∀ a, Q a → TSim P R (f a) (f' a)) : TSim P R (M.bind m f) (M.bind m' f') := by
  intro s hs
  rcases hm s hs with h | ⟨h, hq⟩
  · exact .inl (bind_stuck_res h)
  · simp only [M.bind, h]
    rcases h : m s with ⟨w, ⟨a, s'⟩ | _ | _⟩ <;> simp only [h, Res.Ok] at hq ⊢
    · rcases hf a hq.1 s' hq.2 with h | ⟨h, hr⟩
      · exact .inl h
      · exact .inr ⟨by simp only [h], hr⟩
    · exact .inr ⟨trivial, trivial⟩

def CallsTrim (P : Program) (K K' : Calls) : Prop :=
  ∀ f F vs, P.funs[f]? = some F → Val.hasAll P.types vs (F.params.map (·.2)) = true → TSim P (fun v => v.has P.types F.ret = true) (K f vs) (K' f vs)

theorem tsim_perform {P : Program} {K K' : Calls} (hK : CallsTrim P K K') {h f : Nat} {vs : List Val} {F : Fun} {st t : Ty} {ts : List Ty}
    (hf : P.funs[f]? = some F) (hst : P.states[h]? = some st) (hp : F.params.map (·.2) = st :: ts) (hr : F.ret = .tuple [t, st])
    (hv : Val.hasAll P.types vs ts = true) : TSim P (fun v => v.has P.types t = true) (perform K h f vs) (perform K' h f vs) := by
  unfold perform
  simp only [M.bind_eq, M.pure_eq]
  refine tsim_bind (Q := fun v => v.has P.types st = true) (.of_safe ?_) fun s hs => ?_
  · intro s hs
    obtain ⟨v, hv, ht⟩ := hasAll_get hs h hst
    simp only [M.getState, hv, Res.Ok]
    exact ⟨ht, hs⟩
  · refine tsim_bind (hK f F (s :: vs) hf (by simp [hp, Val.hasAll, hs, hv])) fun r hr' => ?_
    rw [hr] at hr'
    obtain ⟨l, x, s', rfl, hx, hs'⟩ := has_pair hr'
    refine tsim_bind (Q := fun _ => True) (.of_safe ?_) fun _ _ => tsim_pure hx
    intro σ hσ
    exact ⟨trivial, hasAll_set hσ h hst hs'⟩

theorem tsim_report {P : Program} {cx : Cx} {lv : Level} {d : Val} {a : Ty} (hd : d.has P.types (.option a) = true) {rest rest' : M (Val × Val)}
    (hr : TSim P (fun r => r.1.has P.types .string = true ∧ r.2.has P.types .loc = true) rest rest') :
    TSim P (fun v => v.has P.types .unit = true) (report cx lv d rest) (report cx lv d rest') := by
  have go : ∀ d', TSim P (fun v => v.has P.types .unit = true) (reportOf cx lv d' rest) (reportOf cx lv d' rest') := by
    intro d'
    unfold reportOf
    simp only [M.bind_eq, M.pure_eq]
    split
    · exact tsim_pure (ofUnit_has _)
    · refine tsim_bind hr fun r ⟨h1, h2⟩ => ?_
      obtain ⟨m, l⟩ := r
      obtain ⟨m, _, rfl⟩ := has_string h1
      obtain ⟨l, rfl⟩ := has_loc h2
      refine tsim_bind (Q := fun _ => True) (.of_safe fun s hs => ⟨trivial, hs⟩) fun _ _ => tsim_pure (ofUnit_has _)
  unfold report
  rcases has_option hd with ⟨l, rfl⟩ | ⟨l, x, rfl, _⟩ <;> exact go _

theorem trim_nil : (arms : Arms) → arms.trim = .nil → arms.unguarded = []
  | .nil, _ => rfl
  | .plain _ _ _, h => by simp [Arms.trim] at h
  | .guarded _ _ _ rest, h => by
    simp only [Arms.trim] at h
    split at h
    · rename_i hr; simpa only [Arms.unguarded] using trim_nil rest hr
    · cases h

mutual
theorem eval_trim {P : Program} {cx : Cx} {K K' : Calls} (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hK : CallsTrim P K K') :
    (e : Expr) → {Γ : Scope Ty} → {ρ : Scope Val} → {t : Ty} → infer P Γ e = some t → ScopeOk P.types ρ Γ →
    TSim P (fun v => v.has P.types t = true) (eval cx K ρ e) (eval cx K' ρ e.trim)
  | .var x, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    obtain ⟨v, hv, ht⟩ := hρ x t h
    simp only [Expr.trim, eval, hv]
    exact tsim_pure ht
  | .con c u es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i ts us hc hes
    obtain ⟨rfl, rfl⟩ := h
    simp only [Expr.trim, eval, M.bind_eq, M.pure_eq]
    exact tsim_bind (evals_trim hcx hH hK es hes hρ) fun vs hvs => tsim_pure (has_con_of hc hvs)
  | .float f, _, _, _, h, _ => by
    simp only [infer, Option.some.injEq] at h; subst h
    simp only [Expr.trim, eval]; exact tsim_pure (by simp [Val.has])
  | .here, _, _, _, h, _ => by
    simp only [infer, Option.some.injEq] at h; subst h
    simp only [Expr.trim, eval]; exact tsim_pure (by simp [Val.has])
  | .prim o es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i ts hes
    simp only [Expr.trim, eval, M.bind_eq]
    refine tsim_bind (evals_trim hcx hH hK es hes hρ) fun vs hvs => TSim.of_safe (safe_ofRes ?_)
    rw [← hcx] at h hvs ⊢
    exact prim_sound cx o vs ts t h hvs
  | .call f es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i F ts hF hes
    obtain ⟨rfl, rfl⟩ := h
    simp only [Expr.trim, eval, M.bind_eq]
    exact tsim_bind (evals_trim hcx hH hK es hes hρ) fun vs hvs => hK f F vs hF hvs
  | .extern i es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i X ts hX hes
    obtain ⟨rfl, rfl⟩ := h
    simp only [Expr.trim, eval, M.bind_eq, M.pure_eq]
    refine tsim_bind (evals_trim hcx hH hK es hes hρ) fun vs hvs => ?_
    split
    · rename_i v hv; exact tsim_pure (hH i X vs v hX hvs hv)
    · exact tsim_fail _ _
  | .op i f es, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i F st ts hF hst hes
    obtain ⟨hp, h⟩ := h
    split at h <;> simp at h
    rename_i t' st' hr
    obtain ⟨rfl, rfl⟩ := h
    simp only [Expr.trim, eval, M.bind_eq]
    exact tsim_bind (evals_trim hcx hH hK es hes hρ) fun vs hvs => tsim_perform hK hF hst hp hr hvs
  | .ite c a b, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i t' u hc ha hb
    obtain ⟨rfl, rfl⟩ := h
    simp only [Expr.trim, eval, M.bind_eq]
    refine tsim_bind (eval_trim hcx hH hK c hc hρ) fun v hv => ?_
    obtain ⟨n, l, rfl⟩ := has_bool hv
    cases n
    · exact eval_trim hcx hH hK b hb hρ
    · exact eval_trim hcx hH hK a ha hρ
  | .mtch u s arms, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> try simp at h
    rename_i w hs
    obtain ⟨⟨hex, harms⟩, rfl⟩ := h
    simp only [Expr.trim, eval, M.bind_eq]
    exact tsim_bind (eval_trim hcx hH hK s hs hρ) fun v hv =>
      evalArms_trim hcx hH hK arms harms hv hρ (exhaustive_sound (arms_fit arms harms) hex hv)
  | .fail u m lo, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> simp at h
    rename_i hm hl; subst h
    simp only [Expr.trim, eval, M.bind_eq]
    refine tsim_bind (eval_trim hcx hH hK m hm hρ) fun v hv => tsim_bind (eval_trim hcx hH hK lo hl hρ) fun w hw => ?_
    obtain ⟨n, l, rfl⟩ := has_string hv
    obtain ⟨k, rfl⟩ := has_loc hw
    exact tsim_fail _ _
  | .report lv d m l, Γ, ρ, t, h, hρ => by
    simp only [infer] at h
    split at h <;> simp at h
    rename_i hd hm hl; subst h
    simp only [Expr.trim, eval, M.bind_eq, M.pure_eq]
    refine tsim_bind (eval_trim hcx hH hK d hd hρ) fun v hv => tsim_report hv ?_
    exact tsim_bind (eval_trim hcx hH hK m hm hρ) fun m hm => tsim_bind (eval_trim hcx hH hK l hl hρ) fun l hl => tsim_pure ⟨hm, hl⟩
theorem evals_trim {P : Program} {cx : Cx} {K K' : Calls} (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hK : CallsTrim P K K') :
    (es : Exprs) → {Γ : Scope Ty} → {ρ : Scope Val} → {ts : List Ty} → inferAll P Γ es = some ts → ScopeOk P.types ρ Γ →
    TSim P (fun vs => Val.hasAll P.types vs ts = true) (evals cx K ρ es) (evals cx K' ρ es.trim)
  | .nil, _, _, _, h, _ => by
    simp only [inferAll, Option.some.injEq] at h; subst h
    simp only [Exprs.trim, evals]; exact tsim_pure (by simp [Val.hasAll])
  | .cons e es, _, _, _, h, hρ => by
    simp only [inferAll] at h
    split at h <;> simp at h
    rename_i h1 h2; subst h
    simp only [Exprs.trim, evals, M.bind_eq, M.pure_eq]
    exact tsim_bind (eval_trim hcx hH hK e h1 hρ) fun v hv => tsim_bind (evals_trim hcx hH hK es h2 hρ) fun vs hvs =>
      tsim_pure (by simp [Val.hasAll, hv, hvs])
theorem evalArms_trim {P : Program} {cx : Cx} {K K' : Calls} (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hK : CallsTrim P K K') :
    (arms : Arms) → {Γ : Scope Ty} → {ρ : Scope Val} → {u t : Ty} → {v : Val} → checkArms P Γ u t arms = true → v.has P.types u = true →
    ScopeOk P.types ρ Γ → (∃ p ∈ arms.unguarded, p.matches v = true) →
    TSim P (fun v => v.has P.types t = true) (evalArms cx K ρ v arms) (evalArms cx K' ρ v arms.trim)
  | .nil, _, _, _, _, _, _, _, _, ⟨_, h, _⟩ => by simp [Arms.unguarded] at h
  | .plain p e rest, Γ, ρ, u, t, v, h, hv, hρ, ⟨q, hq, hm⟩ => by
    simp only [checkArms, Bool.and_eq_true] at h
    obtain ⟨h, hrest⟩ := h
    split at h <;> simp at h
    rename_i Γ' hΓ
    simp only [Arms.trim, evalArms]
    split
    · rename_i ρ' hb
      exact eval_trim hcx hH hK e h (bind_ok p hΓ hv hb hρ)
    · rename_i hb
      split
      · rename_i hi
        have := irrefutable_matches p hi (by rw [← ctx_isSome P.types p u Γ, hΓ]; rfl) hv
        rw [← bind_isSome p v ρ, hb] at this; simp at this
      · refine evalArms_trim hcx hH hK rest hrest hv hρ ⟨q, ?_, hm⟩
        simp only [Arms.unguarded, List.mem_cons] at hq
        rcases hq with rfl | hq
        · rw [← bind_isSome q v ρ, hb] at hm; simp at hm
        · exact hq
  | .guarded p g e rest, Γ, ρ, u, t, v, h, hv, hρ, hq => by
    simp only [checkArms, Bool.and_eq_true] at h
    obtain ⟨h, hrest⟩ := h
    split at h <;> simp at h
    rename_i Γ' hΓ
    have hgo := evalArms_trim hcx hH hK rest hrest hv hρ hq
    simp only [Arms.trim]
    split
    · rename_i hr
      obtain ⟨q, hq, _⟩ := hq
      simp only [Arms.unguarded] at hq
      rw [trim_nil rest hr] at hq; simp at hq
    · simp only [evalArms, M.bind_eq]
      split
      · rename_i ρ' hb
        have hρ' := bind_ok p hΓ hv hb hρ
        refine tsim_bind (eval_trim hcx hH hK g h.1 hρ') fun w hw => ?_
        obtain ⟨n, l, rfl⟩ := has_bool hw
        cases n
        · exact hgo
        · exact eval_trim hcx hH hK e h.2 hρ'
      · exact hgo
end

theorem trim_get (P : Program) (f : Nat) : P.trim.funs[f]? = P.funs[f]?.map fun F => { F with body := F.body.trim } := by
  simp [Program.trim]

theorem calls_trim {P : Program} (h : P.typed = true) {cx : Cx} (hcx : cx.types = P.types) (hH : HostOk P cx.host) :
    (n : Nat) → CallsTrim P (callN P cx n) (callN P.trim cx n)
  | 0 => fun _ _ _ _ _ => .stuck
  | n + 1 => fun f F vs hF hv => by
    have hl := hasAll_length hv
    simp only [List.length_map] at hl
    have hc : F.check P = true := List.all_eq_true.1 h F (List.mem_of_getElem? hF)
    simp only [callN, trim_get, hF, Option.map_some, Fun.run, hl, ite_true]
    exact eval_trim hcx hH (calls_trim h hcx hH n) F.body (by simpa [Fun.check] using hc) (binds_ok _ hv (by intro x t h; simp [look] at h))

/-- **The lowering of functions**, with the arms left out that nobody needs: what `lower_run` says -/
theorem lower_trim_run {P : Program} (h : P.check = true) {host : Host} (hH : HostOk P host) (l : Loc) {f : Nat} {F : Fun} (hF : P.funs[f]? = some F)
    {vs : List Val} (hv : Val.hasAll P.types vs (F.params.map (·.2)) = true) {s : List Val} (hs : StatesOk P s) :
    ∃ n₀, ∀ n, n₀ ≤ n → runN (lowerFuns P.trim) P.types host n l f vs s = P.run ⟨P.types, host, l⟩ f vs s := by
  have h' := h
  simp only [Program.check, Bool.and_eq_true] at h'
  obtain ⟨n₀, hn⟩ := run_terminates h'.2 ⟨P.types, host, l⟩ f vs s
  refine ⟨n₀, fun n hle => ?_⟩
  have hsafe := run_safe h (cx := ⟨P.types, host, l⟩) rfl hH hF hv s hs
  rcases calls_trim h'.1 (cx := ⟨P.types, host, l⟩) rfl hH n f F vs hF hv s hs with hr | ⟨hr, _⟩
  · rw [hn n hle] at hr
    rw [hr] at hsafe
    exact hsafe.elim
  · rcases lowered P.trim host n l f vs s with hr' | hr'
    · have : (callN P ⟨P.types, host, l⟩ n f vs s).res = .stuck := hr ▸ hr'
      rw [hn n hle] at this
      rw [this] at hsafe
      exact hsafe.elim
    · exact hr'.trans (hr.trans (hn n hle))

end Pact
