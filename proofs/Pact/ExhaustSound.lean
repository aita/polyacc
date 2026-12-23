import Pact.Exhaust
/-!
# The exhaustiveness check is right

`missing_none`: if the check finds no missing value, every value of the type is matched.
`missing_some`: if it gives an example, there is a value that the example matches and no arm does.
`redundant_iff`: an arm is reported as unreachable exactly when every value of the type that it matches
is matched by an earlier arm without a guard.

The "exactly" half of the last two needs that every type has a value (`Decls.Inhabited`) and that there
are fewer than 2^64 arms (else they could list all integers).
-/
namespace Pact

mutual
/-- Whether the value matches -/
def Pat.matches : Pat → Val → Bool
  | .wild, _ => true
  | .var _, _ => true
  | .as _ p, v => p.matches v
  | .con c ps, .con d _ vs => decide (c = d) && Pat.matchesAll ps vs
  | .con _ _, _ => false
def Pat.matchesAll : List Pat → List Val → Bool
  | [], [] => true
  | p :: ps, v :: vs => p.matches v && Pat.matchesAll ps vs
  | _, _ => false
end

mutual
/-- Whether the pattern has the type, all the way down (`fits` in `exhaust.rs`) -/
def Pat.fits (D : Decls) : Pat → Ty → Bool
  | .wild, _ => true
  | .var _, _ => true
  | .as _ p, t => p.fits D t
  | .con c ps, t => match conTys D t c with
    | some ts => Pat.fitsAll D ps ts
    | none => false
def Pat.fitsAll (D : Decls) : List Pat → List Ty → Bool
  | [], [] => true
  | p :: ps, t :: ts => p.fits D t && Pat.fitsAll D ps ts
  | _, _ => false
end

/-! ### Lemmas about lists -/

mutual
theorem bind_isSome : (p : Pat) → (v : Val) → (ρ : Scope Val) → (p.bind v ρ).isSome = p.matches v
  | .wild, _, _ => by simp [Pat.bind, Pat.matches]
  | .var _, _, _ => by simp [Pat.bind, Pat.matches]
  | .as x p, v, ρ => by simp [Pat.bind, Pat.matches, bind_isSome p]
  | .con c ps, .con d l vs, ρ => by
    simp only [Pat.bind, Pat.matches]
    by_cases h : c = d <;> simp [h, bindAll_isSome ps vs]
  | .con _ _, .float _, _ | .con _ _, .loc _, _ | .con _ _, .mapNil, _ | .con _ _, .mapCons .., _ => by
    simp [Pat.bind, Pat.matches]
theorem bindAll_isSome : (ps : List Pat) → (vs : List Val) → (ρ : Scope Val) → (Pat.bindAll ps vs ρ).isSome = Pat.matchesAll ps vs
  | [], [], _ => by simp [Pat.bindAll, Pat.matchesAll]
  | [], _ :: _, _ => by simp [Pat.bindAll, Pat.matchesAll]
  | _ :: _, [], _ => by simp [Pat.bindAll, Pat.matchesAll]
  | p :: ps, v :: vs, ρ => by
    simp only [Pat.bindAll, Pat.matchesAll]
    have := bind_isSome p v ρ
    cases h : p.bind v ρ <;> simp_all [bindAll_isSome ps vs]
end

mutual
theorem ctx_isSome (D : Decls) : (p : Pat) → (t : Ty) → (Γ : Scope Ty) → (p.ctx D t Γ).isSome = p.fits D t
  | .wild, _, _ => by simp [Pat.ctx, Pat.fits]
  | .var _, _, _ => by simp [Pat.ctx, Pat.fits]
  | .as x p, t, Γ => by simp [Pat.ctx, Pat.fits, ctx_isSome D p]
  | .con c ps, t, Γ => by
    simp only [Pat.ctx, Pat.fits]
    cases conTys D t c <;> simp [ctxAll_isSome D ps]
theorem ctxAll_isSome (D : Decls) : (ps : List Pat) → (ts : List Ty) → (Γ : Scope Ty) → (Pat.ctxAll D ps ts Γ).isSome = Pat.fitsAll D ps ts
  | [], [], _ => by simp [Pat.ctxAll, Pat.fitsAll]
  | [], _ :: _, _ => by simp [Pat.ctxAll, Pat.fitsAll]
  | _ :: _, [], _ => by simp [Pat.ctxAll, Pat.fitsAll]
  | p :: ps, t :: ts, Γ => by
    simp only [Pat.ctxAll, Pat.fitsAll]
    have := ctx_isSome D p t Γ
    cases h : p.ctx D t Γ <;> simp_all [ctxAll_isSome D ps ts]
end

theorem matchesAll_length : {ps : List Pat} → {vs : List Val} → Pat.matchesAll ps vs = true → ps.length = vs.length
  | [], [], _ => rfl
  | [], _ :: _, h => by simp [Pat.matchesAll] at h
  | _ :: _, [], h => by simp [Pat.matchesAll] at h
  | _ :: ps, _ :: vs, h => by simp [Pat.matchesAll] at h; simp [matchesAll_length h.2]

theorem hasAll_length {D : Decls} : {vs : List Val} → {ts : List Ty} → Val.hasAll D vs ts = true → vs.length = ts.length
  | [], [], _ => rfl
  | [], _ :: _, h => by simp [Val.hasAll] at h
  | _ :: _, [], h => by simp [Val.hasAll] at h
  | _ :: vs, _ :: ts, h => by simp [Val.hasAll] at h; simp [hasAll_length h.2]

theorem fitsAll_length {D : Decls} : {ps : List Pat} → {ts : List Ty} → Pat.fitsAll D ps ts = true → ps.length = ts.length
  | [], [], _ => rfl
  | [], _ :: _, h => by simp [Pat.fitsAll] at h
  | _ :: _, [], h => by simp [Pat.fitsAll] at h
  | _ :: ps, _ :: ts, h => by simp [Pat.fitsAll] at h; simp [fitsAll_length h.2]

theorem matchesAll_append : {ps : List Pat} → {vs : List Val} → {qs : List Pat} → {ws : List Val} → ps.length = vs.length →
    Pat.matchesAll (ps ++ qs) (vs ++ ws) = (Pat.matchesAll ps vs && Pat.matchesAll qs ws)
  | [], [], _, _, _ => by simp [Pat.matchesAll]
  | [], _ :: _, _, _, h => by simp at h
  | _ :: _, [], _, _, h => by simp at h
  | p :: ps, v :: vs, qs, ws, h => by simp [Pat.matchesAll, matchesAll_append (Nat.succ.inj h), Bool.and_assoc]

theorem hasAll_append {D : Decls} : {vs : List Val} → {ts : List Ty} → {ws : List Val} → {us : List Ty} → vs.length = ts.length →
    Val.hasAll D (vs ++ ws) (ts ++ us) = (Val.hasAll D vs ts && Val.hasAll D ws us)
  | [], [], _, _, _ => by simp [Val.hasAll]
  | [], _ :: _, _, _, h => by simp at h
  | _ :: _, [], _, _, h => by simp at h
  | p :: ps, v :: vs, qs, ws, h => by simp [Val.hasAll, hasAll_append (Nat.succ.inj h), Bool.and_assoc]

theorem fitsAll_append {D : Decls} : {vs : List Pat} → {ts : List Ty} → {ws : List Pat} → {us : List Ty} → vs.length = ts.length →
    Pat.fitsAll D (vs ++ ws) (ts ++ us) = (Pat.fitsAll D vs ts && Pat.fitsAll D ws us)
  | [], [], _, _, _ => by simp [Pat.fitsAll]
  | [], _ :: _, _, _, h => by simp at h
  | _ :: _, [], _, _, h => by simp at h
  | p :: ps, v :: vs, qs, ws, h => by simp [Pat.fitsAll, fitsAll_append (Nat.succ.inj h), Bool.and_assoc]

theorem matchesAll_wild : (vs : List Val) → Pat.matchesAll (List.replicate vs.length .wild) vs = true
  | [] => by simp [Pat.matchesAll]
  | _ :: vs => by simp [List.replicate_succ, Pat.matchesAll, Pat.matches, matchesAll_wild vs]

theorem fitsAll_wild {D : Decls} : (ts : List Ty) → Pat.fitsAll D (List.replicate ts.length .wild) ts = true
  | [] => by simp [Pat.fitsAll]
  | _ :: vs => by simp [List.replicate_succ, Pat.fitsAll, Pat.fits, fitsAll_wild vs]

/-- Values of the types `ts ++ us` are values of `ts` and values of `us` -/
theorem hasAll_split {D : Decls} {vs : List Val} {ts us : List Ty} (h : Val.hasAll D vs (ts ++ us) = true) :
    ∃ as bs, vs = as ++ bs ∧ Val.hasAll D as ts = true ∧ Val.hasAll D bs us = true := by
  have hl := hasAll_length h
  have : (vs.take ts.length).length = ts.length := by simp at hl ⊢; omega
  rw [← List.take_append_drop ts.length vs, hasAll_append this] at h
  simp at h
  exact ⟨_, _, (List.take_append_drop ts.length vs).symm, h.1, h.2⟩

/-! ### Heads -/

theorem matches_head : (p : Pat) → (v : Val) → match p.head with
    | none => p.matches v = true
    | some (c, qs) => p.matches v = true ↔ ∃ l vs, v = .con c l vs ∧ Pat.matchesAll qs vs = true
  | .wild, _ => by simp [Pat.head, Pat.matches]
  | .var _, _ => by simp [Pat.head, Pat.matches]
  | .as _ p, v => by simpa [Pat.head, Pat.matches] using matches_head p v
  | .con c ps, v => by
    cases v <;> simp [Pat.head, Pat.matches]
    grind

theorem fits_head {D : Decls} {c : Con} {qs : List Pat} {t : Ty} : {p : Pat} → p.fits D t = true → p.head = some (c, qs) →
    ∃ ts, conTys D t c = some ts ∧ Pat.fitsAll D qs ts = true
  | .wild, _, h => by simp [Pat.head] at h
  | .var _, _, h => by simp [Pat.head] at h
  | .as _ p, hf, h => by
    simp only [Pat.head, Pat.fits] at h hf
    exact fits_head hf h
  | .con d ps, hf, h => by
    simp only [Pat.head, Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    simp only [Pat.fits] at hf
    split at hf <;> simp_all

/-- Some row matches the values -/
def Covers (rows : List (List Pat)) (vs : List Val) : Prop := ∃ r ∈ rows, Pat.matchesAll r vs = true

def FitRows (D : Decls) (rows : List (List Pat)) (tys : List Ty) : Prop := ∀ r ∈ rows, Pat.fitsAll D r tys = true

theorem matches_specRow {D : Decls} {t : Ty} {tys ts : List Ty} {c : Con} {r : List Pat} (hf : Pat.fitsAll D r (t :: tys) = true)
    (hc : conTys D t c = some ts) {as vs : List Val} {l : Loc} (ha : as.length = ts.length) :
    (∃ r', specRow c ts.length r = some r' ∧ Pat.matchesAll r' (as ++ vs) = true) ↔ Pat.matchesAll r (.con c l as :: vs) = true := by
  rcases r with _ | ⟨p, ps⟩
  · simp [Pat.fitsAll] at hf
  · simp only [Pat.fitsAll, Bool.and_eq_true] at hf
    have hm := matches_head p (.con c l as)
    simp only [specRow, Pat.matchesAll, Bool.and_eq_true]
    cases hh : p.head with
    | none =>
      simp only [hh] at hm
      simp [hm, ← ha, matchesAll_append, matchesAll_wild]
    | some x =>
      obtain ⟨d, qs⟩ := x
      simp only [hh] at hm
      obtain ⟨us, hu, hq⟩ := fits_head hf.1 hh
      rw [hm]
      by_cases hd : d = c
      · subst hd
        have : us = ts := by simp_all
        subst this
        have hl := fitsAll_length hq
        simp [matchesAll_append (ps := qs) (vs := as) (by omega)]
        intro _
        exact ⟨fun h => ⟨l, as, ⟨rfl, rfl⟩, h⟩, fun ⟨_, _, ⟨_, h⟩, h'⟩ => h ▸ h'⟩
      · simp only [hd, ite_false]
        constructor
        · simp
        · rintro ⟨⟨_, _, h, _⟩, _⟩; simp at h; exact absurd h.1.symm hd

theorem covers_specialize {D : Decls} {t : Ty} {tys ts : List Ty} {c : Con} {rows : List (List Pat)} (hf : FitRows D rows (t :: tys))
    (hc : conTys D t c = some ts) {as vs : List Val} {l : Loc} (ha : as.length = ts.length) :
    Covers (specialize rows c ts.length) (as ++ vs) ↔ Covers rows (.con c l as :: vs) := by
  unfold Covers specialize
  constructor
  · rintro ⟨r', h, hm⟩
    obtain ⟨r, hr, hs⟩ := List.mem_filterMap.1 h
    exact ⟨r, hr, (matches_specRow (hf r hr) hc ha).1 ⟨r', hs, hm⟩⟩
  · rintro ⟨r, hr, hm⟩
    obtain ⟨r', hs, hm'⟩ := (matches_specRow (hf r hr) hc ha).2 hm
    exact ⟨r', List.mem_filterMap.2 ⟨r, hr, hs⟩, hm'⟩

theorem fits_specialize {D : Decls} {t : Ty} {tys ts : List Ty} {c : Con} {rows : List (List Pat)} (hf : FitRows D rows (t :: tys))
    (hc : conTys D t c = some ts) : FitRows D (specialize rows c ts.length) (ts ++ tys) := by
  intro r' h
  obtain ⟨r, hr, hs⟩ := List.mem_filterMap.1 h
  have := hf r hr
  rcases r with _ | ⟨p, ps⟩
  · simp [Pat.fitsAll] at this
  · simp only [Pat.fitsAll, Bool.and_eq_true] at this
    simp only [specRow] at hs
    split at hs
    · simp at hs; subst hs; simp [fitsAll_append, fitsAll_wild, this.2]
    · rename_i d qs hh
      split at hs <;> simp at hs
      rename_i hd; subst hd; subst hs
      obtain ⟨us, hu, hq⟩ := fits_head this.1 hh
      have : us = ts := by simp_all
      subst this
      simp [fitsAll_append (fitsAll_length hq), hq, this.2]

theorem fits_default {D : Decls} {t : Ty} {tys : List Ty} {rows : List (List Pat)} (hf : FitRows D rows (t :: tys)) :
    FitRows D (defaultRows rows) tys := by
  intro r' h
  obtain ⟨r, hr, hs⟩ := List.mem_filterMap.1 h
  have := hf r hr
  rcases r with _ | ⟨p, ps⟩
  · simp [Pat.fitsAll] at this
  · simp only [Pat.fitsAll, Bool.and_eq_true] at this
    simp only [defaultRow] at hs
    split at hs <;> simp at hs
    subst hs; exact this.2

theorem covers_of_default {rows : List (List Pat)} {v : Val} {vs : List Val} (h : Covers (defaultRows rows) vs) : Covers rows (v :: vs) := by
  obtain ⟨r', h, hm⟩ := h
  obtain ⟨r, hr, hs⟩ := List.mem_filterMap.1 h
  refine ⟨r, hr, ?_⟩
  rcases r with _ | ⟨p, ps⟩ <;> simp only [defaultRow] at hs
  · simp at hs
  · have hp := matches_head p v
    split at hs <;> simp at hs
    rename_i hh
    subst hs
    simp only [hh] at hp
    simp [Pat.matchesAll, hp, hm]

/-- What `v` is made with is not what the first column tests -/
def Fresh (rows : List (List Pat)) (v : Val) : Prop := ∀ c l vs, v = .con c l vs → c ∉ heads rows

theorem default_of_covers {rows : List (List Pat)} {v : Val} {vs : List Val} (hv : Fresh rows v) (h : Covers rows (v :: vs)) :
    Covers (defaultRows rows) vs := by
  obtain ⟨r, hr, hm⟩ := h
  rcases r with _ | ⟨p, ps⟩
  · simp [Pat.matchesAll] at hm
  · simp only [Pat.matchesAll, Bool.and_eq_true] at hm
    have hp := matches_head p v
    cases hh : p.head with
    | none => exact ⟨ps, List.mem_filterMap.2 ⟨_, hr, by simp [defaultRow, hh]⟩, hm.2⟩
    | some x =>
      obtain ⟨c, qs⟩ := x
      simp only [hh] at hp
      obtain ⟨l, us, h, _⟩ := hp.1 hm.1
      exact absurd (List.mem_filterMap.2 ⟨_, hr, by simp [rowHead, hh]⟩) (hv c l us h)

/-! ### Constructors of a type -/

theorem has_con {D : Decls} {c : Con} {l : Loc} {vs : List Val} {t : Ty} (h : (Val.con c l vs).has D t = true) :
    ∃ ts, conTys D t c = some ts ∧ Val.hasAll D vs ts = true := by
  simp only [Val.has] at h
  split at h <;> simp_all

theorem has_con_of {D : Decls} {c : Con} {l : Loc} {vs : List Val} {t : Ty} {ts : List Ty} (hc : conTys D t c = some ts)
    (h : Val.hasAll D vs ts = true) : (Val.con c l vs).has D t = true := by simp [Val.has, hc, h]

theorem allCons_mem {D : Decls} {t : Ty} {cs : List Con} (h : allCons D t = some cs) (c : Con) : c ∈ cs ↔ (conTys D t c).isSome = true := by
  cases t <;> simp only [allCons] at h <;> try simp at h
  · subst h; cases c <;> simp [conTys]
  · subst h; cases c <;> simp [conTys]
  · rename_i i
    split at h <;> simp at h <;> subst h
    · rename_i ds _ hd
      cases c <;> simp [conTys]
      · rename_i j k
        by_cases hij : i = j
        · subst hij; simp [hd]
        · simp [hij]
      · grind
    · cases c <;> simp [conTys]
      · grind
      · grind
  · subst h; cases c <;> simp [conTys]
  · subst h; cases c <;> simp [conTys]
  · subst h; cases c <;> simp [conTys]

theorem has_allCons {D : Decls} {t : Ty} {cs : List Con} (h : allCons D t = some cs) {v : Val} (hv : v.has D t = true) :
    ∃ c l vs, v = .con c l vs := by
  cases v with
  | con c l vs => exact ⟨c, l, vs, rfl⟩
  | _ => cases t <;> simp [allCons, Val.has] at h hv

theorem complete_eq {D : Decls} {rows : List (List Pat)} {t : Ty} {cs : List Con} (h : complete D rows t = some cs) : allCons D t = some cs := by
  unfold complete at h
  split at h
  · split at h <;> simp_all
  · simp at h

/-! ### Soundness: nothing is overlooked -/

theorem useful_sound (D : Decls) (rows : List (List Pat)) (q : List Pat) (tys : List Ty) (hr : FitRows D rows tys) (hq : Pat.fitsAll D q tys = true)
    (h : useful D rows q tys = false) (vs : List Val) (hv : Val.hasAll D vs tys = true) (hm : Pat.matchesAll q vs = true) : Covers rows vs := by
  match q, tys with
  | [], tys =>
    unfold useful at h
    rcases vs with _ | _
    · rcases tys with _ | _
      · rcases rows with _ | ⟨r, rows⟩
        · simp at h
        · have := hr r (by simp)
          rcases r with _ | _
          · exact ⟨[], by simp, by simp [Pat.matchesAll]⟩
          · simp [Pat.fitsAll] at this
      · simp [Val.hasAll] at hv
    · simp [Pat.matchesAll] at hm
  | _ :: _, [] => simp [Pat.fitsAll] at hq
  | p :: q, t :: tys =>
    rcases vs with _ | ⟨v, vs⟩
    · simp [Val.hasAll] at hv
    simp only [Pat.fitsAll, Val.hasAll, Pat.matchesAll, Bool.and_eq_true] at hq hv hm
    have hp := matches_head p v
    unfold useful at h
    split at h
    · rename_i c args hh
      simp only [hh] at hp
      obtain ⟨l, as, rfl, ha⟩ := hp.1 hm.1
      obtain ⟨ts, hc, hf⟩ := fits_head hq.1 hh
      obtain ⟨ts', hc', hasA⟩ := has_con hv.1
      obtain rfl : ts' = ts := by simp_all
      have hl := fitsAll_length hf
      have hl' := hasAll_length hasA
      rw [hl] at h
      simp only [subTys, hc, Option.getD_some] at h
      rw [← covers_specialize hr hc hl']
      exact useful_sound D _ _ _ (fits_specialize hr hc) (by simp [fitsAll_append hl, hf, hq.2]) h _
        (by simp [hasAll_append hl', hasA, hv.2]) (by simp [matchesAll_append (matchesAll_length ha), ha, hm.2])
    · split at h
      · rename_i cs hcs
        obtain ⟨c, l, as, rfl⟩ := has_allCons (complete_eq hcs) hv.1
        obtain ⟨ts, hc, hasA⟩ := has_con hv.1
        have hmem : c ∈ cs := (allCons_mem (complete_eq hcs) c).2 (by simp [hc])
        have h := List.any_eq_false.1 h ⟨c, hmem⟩ (List.mem_attach _ _)
        simp only [subTys, hc, Option.getD_some] at h
        have hl' := hasAll_length hasA
        rw [← covers_specialize hr hc hl']
        exact useful_sound D _ _ _ (fits_specialize hr hc) (by simp [fitsAll_append, fitsAll_wild, hq.2]) (Bool.eq_false_iff.2 h) _
          (by simp [hasAll_append hl', hasA, hv.2])
          (by rw [← hl', matchesAll_append (by simp)]; simp [matchesAll_wild, hm.2])
      · exact covers_of_default (useful_sound D _ _ _ (fits_default hr) hq.2 h _ hv.2 hm.2)
termination_by (rowsNodes rows + Pat.nodesAll q, q.length)
decreasing_by
  · exact lt_con (by assumption) _ _ _ _ _
  · exact lt_complete (complete_sub (by assumption) _ (by assumption)) _ _ _ _ _ _
  · exact lt_default _ _ _

theorem witness_none (D : Decls) (rows : List (List Pat)) (tys : List Ty) (hr : FitRows D rows tys) (h : witness D rows tys = none)
    (vs : List Val) (hv : Val.hasAll D vs tys = true) : Covers rows vs := by
  match tys with
  | [] =>
    unfold witness at h
    rcases vs with _ | _
    · rcases rows with _ | ⟨r, rows⟩
      · simp at h
      · have := hr r (by simp)
        rcases r with _ | _
        · exact ⟨[], by simp, by simp [Pat.matchesAll]⟩
        · simp [Pat.fitsAll] at this
    · simp [Val.hasAll] at hv
  | t :: tys =>
    rcases vs with _ | ⟨v, vs⟩
    · simp [Val.hasAll] at hv
    simp only [Val.hasAll, Bool.and_eq_true] at hv
    unfold witness at h
    split at h
    · rename_i cs hcs
      obtain ⟨c, l, as, rfl⟩ := has_allCons (complete_eq hcs) hv.1
      obtain ⟨ts, hc, hasA⟩ := has_con hv.1
      have hmem : c ∈ cs := (allCons_mem (complete_eq hcs) c).2 (by simp [hc])
      have h := List.findSome?_eq_none_iff.1 h ⟨c, hmem⟩ (List.mem_attach _ _)
      simp only [subTys, hc, Option.getD_some] at h
      have hl' := hasAll_length hasA
      rw [← covers_specialize hr hc hl']
      refine witness_none D _ _ (fits_specialize hr hc) ?_ _ (by simp [hasAll_append hl', hasA, hv.2])
      split at h
      · simp at h
      · assumption
    · split at h
      · rename_i hw
        exact covers_of_default (witness_none D _ _ (fits_default hr) hw _ hv.2)
      · simp at h
termination_by (rowsNodes rows, tys.length)
decreasing_by
  · exact lt_complete' (complete_sub (by assumption) _ (by assumption)) _ _ _
  · exact lt_default' _ _ _

end Pact
