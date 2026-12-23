import Pact.ExhaustSound
/-!
# ... and complete: what it finds missing is missing
-/
namespace Pact

/-! ### Types that have values -/

mutual
/-- The type mentions declared types only -/
def Ty.wf (D : Decls) : Ty → Bool
  | .named i => decide (i < D.length)
  | .list t | .option t => t.wf D
  | .map k v => k.wf D && v.wf D
  | .tuple ts => Ty.wfAll D ts
  | .int | .float | .bool | .string | .loc | .unit => true
def Ty.wfAll (D : Decls) : List Ty → Bool
  | [] => true
  | t :: ts => t.wf D && Ty.wfAll D ts
end

/-- The types of the arguments of each constructor of the declaration -/
def TypeDef.products : TypeDef → List (List Ty)
  | .variant _ cs _ => cs.map (·.args)
  | .record _ fs => [fs.map (·.2)]

/-- The declarations mention declared types only -/
def Decls.wf (D : Decls) : Bool := D.all fun d => d.products.all (Ty.wfAll D)

/-- Every declared type has a value -/
def Decls.Inhabited (D : Decls) : Prop := ∀ i, i < D.length → ∃ v, Val.has D v (.named i) = true

theorem conTys_wf {D : Decls} (hD : D.wf = true) {t : Ty} {c : Con} {ts : List Ty} (ht : t.wf D = true) (h : conTys D t c = some ts) :
    Ty.wfAll D ts = true := by
  have named : ∀ (i : Nat) (ts : List Ty), (∃ d : TypeDef, D[i]? = some d ∧ ts ∈ d.products) → Ty.wfAll D ts = true := by
    rintro i ts ⟨d, hd, hts⟩
    have := List.all_eq_true.1 hD d (List.mem_of_getElem? hd)
    exact List.all_eq_true.1 this ts hts
  cases t <;> cases c <;> simp only [conTys] at h <;>
    try first | (simp at h; done) | (simp at h; subst h; simp_all [Ty.wf, Ty.wfAll]; done)
  · split at h <;> try simp at h
    rename_i e; subst e
    split at h <;> simp at h
    rename_i i _ _ cs _ hd
    obtain ⟨c, hc, rfl⟩ := h
    exact named _ _ ⟨_, hd, by simp only [TypeDef.products]; exact List.mem_map.2 ⟨c, List.mem_of_getElem? hc, rfl⟩⟩
  · split at h <;> try simp at h
    rename_i e; subst e
    split at h <;> simp at h
    rename_i i _ _ fs hd
    exact named _ _ ⟨_, hd, by simp [TypeDef.products, h]⟩
  · simp at h; rw [← h.2]; simpa [Ty.wf] using ht

mutual
theorem inh_of_wf {D : Decls} (hD : D.Inhabited) : (t : Ty) → t.wf D = true → ∃ v, Val.has D v t = true
  | .int, _ => ⟨.con (.int 0) default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .bool, _ => ⟨.con (.bool true) default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .string, _ => ⟨.con (.str "") default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .unit, _ => ⟨.con .unit default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .float, _ => ⟨.float 0, by simp [Val.has]⟩
  | .loc, _ => ⟨.loc default, by simp [Val.has]⟩
  | .list t, _ => ⟨.con .nil default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .option t, _ => ⟨.con .none default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .map k v, _ => ⟨.mapNil, by simp [Val.has]⟩
  | .named i, h => hD i (by simpa [Ty.wf] using h)
  | .tuple ts, h => by
    obtain ⟨vs, hv⟩ := inhAll_of_wf hD ts (by simpa [Ty.wf] using h)
    exact ⟨.con (.tuple ts.length) default vs, by simp [Val.has, conTys, hv]⟩
theorem inhAll_of_wf {D : Decls} (hD : D.Inhabited) : (ts : List Ty) → Ty.wfAll D ts = true → ∃ vs, Val.hasAll D vs ts = true
  | [], _ => ⟨[], by simp [Val.hasAll]⟩
  | t :: ts, h => by
    simp only [Ty.wfAll, Bool.and_eq_true] at h
    obtain ⟨v, hv⟩ := inh_of_wf hD t h.1
    obtain ⟨vs, hvs⟩ := inhAll_of_wf hD ts h.2
    exact ⟨v :: vs, by simp [Val.hasAll, hv, hvs]⟩
end

theorem wfAll_append {D : Decls} (ts us : List Ty) : Ty.wfAll D (ts ++ us) = (Ty.wfAll D ts && Ty.wfAll D us) := by
  induction ts with
  | nil => simp [Ty.wfAll]
  | cons t ts ih => simp [Ty.wfAll, ih, Bool.and_assoc]

/-! Which declared types have values, as a check -/

mutual
def Ty.inh (S : List Nat) : Ty → Bool
  | .named i => decide (i ∈ S)
  | .tuple ts => Ty.inhAll S ts
  | .list _ | .option _ | .map _ _ | .int | .float | .bool | .string | .loc | .unit => true
def Ty.inhAll (S : List Nat) : List Ty → Bool
  | [] => true
  | t :: ts => t.inh S && Ty.inhAll S ts
end

/-- The types that have a value made of values of the types in `S` -/
def inhStep (D : Decls) (S : List Nat) : List Nat :=
  (List.range D.length).filter fun i => match D[i]? with
    | some d => d.products.any (Ty.inhAll S)
    | none => false

def inhIter (D : Decls) : Nat → List Nat
  | 0 => []
  | n + 1 => inhStep D (inhIter D n)

/-- Whether every declared type has a value (`type T = | C(T)` has none) -/
def Decls.inhabited (D : Decls) : Bool := (List.range D.length).all (· ∈ inhIter D D.length)

mutual
theorem inh_sound {D : Decls} {S : List Nat} (hS : ∀ i ∈ S, ∃ v, Val.has D v (.named i) = true) : (t : Ty) → t.inh S = true → ∃ v, Val.has D v t = true
  | .int, _ => ⟨.con (.int 0) default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .bool, _ => ⟨.con (.bool true) default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .string, _ => ⟨.con (.str "") default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .unit, _ => ⟨.con .unit default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .float, _ => ⟨.float 0, by simp [Val.has]⟩
  | .loc, _ => ⟨.loc default, by simp [Val.has]⟩
  | .list t, _ => ⟨.con .nil default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .option t, _ => ⟨.con .none default [], by simp [Val.has, conTys, Val.hasAll]⟩
  | .map k v, _ => ⟨.mapNil, by simp [Val.has]⟩
  | .named i, h => hS i (by simpa [Ty.inh] using h)
  | .tuple ts, h => by
    obtain ⟨vs, hv⟩ := inhAll_sound hS ts (by simpa [Ty.inh] using h)
    exact ⟨.con (.tuple ts.length) default vs, by simp [Val.has, conTys, hv]⟩
theorem inhAll_sound {D : Decls} {S : List Nat} (hS : ∀ i ∈ S, ∃ v, Val.has D v (.named i) = true) : (ts : List Ty) → Ty.inhAll S ts = true → ∃ vs, Val.hasAll D vs ts = true
  | [], _ => ⟨[], by simp [Val.hasAll]⟩
  | t :: ts, h => by
    simp only [Ty.inhAll, Bool.and_eq_true] at h
    obtain ⟨v, hv⟩ := inh_sound hS t h.1
    obtain ⟨vs, hvs⟩ := inhAll_sound hS ts h.2
    exact ⟨v :: vs, by simp [Val.hasAll, hv, hvs]⟩
end

theorem inhIter_sound (D : Decls) : (n : Nat) → ∀ i ∈ inhIter D n, ∃ v, Val.has D v (.named i) = true
  | 0 => by simp [inhIter]
  | n + 1 => by
    intro i hi
    simp only [inhIter, inhStep, List.mem_filter] at hi
    obtain ⟨_, hi⟩ := hi
    split at hi
    · rename_i d hd
      obtain ⟨ts, hts, h⟩ := List.any_eq_true.1 hi
      obtain ⟨vs, hvs⟩ := inhAll_sound (inhIter_sound D n) ts h
      cases d with
      | variant name cs e =>
        simp only [TypeDef.products, List.mem_map] at hts
        obtain ⟨c, hc, rfl⟩ := hts
        obtain ⟨k, hk⟩ := List.getElem?_of_mem hc
        exact ⟨.con (.variant i k) default vs, by simp [Val.has, conTys, hd, hk, hvs]⟩
      | record name fs =>
        simp only [TypeDef.products, List.mem_singleton] at hts
        subst hts
        exact ⟨.con (.record i) default vs, by simp [Val.has, conTys, hd, hvs]⟩
    · simp at hi

theorem inhabited_sound {D : Decls} (h : D.inhabited = true) : D.Inhabited := fun i hi =>
  inhIter_sound D _ i (by simpa using List.all_eq_true.1 h i (List.mem_range.2 hi))

/-! ### Literals that no pattern tests for -/

theorem pigeonhole [DecidableEq α] (f : Nat → α) : (N : Nat) → (l : List α) → (∀ i j, i < N → j < N → f i = f j → i = j) →
    (∀ i, i < N → f i ∈ l) → N ≤ l.length
  | 0, _, _, _ => Nat.zero_le _
  | N + 1, l, inj, h => by
    have hN := h N (Nat.lt_succ_self N)
    have := pigeonhole f N (l.erase (f N)) (fun i j hi hj => inj i j (by omega) (by omega)) (fun i hi =>
      (List.mem_erase_of_ne (fun e => by have := inj i N (by omega) (by omega) e; omega)).2 (h i (by omega)))
    rw [List.length_erase_of_mem hN] at this
    have := List.length_pos_of_mem hN
    omega

theorem fresh_int (l : List Int64) (h : l.length < 2 ^ 64) : ∃ n, n ∉ l := by
  refine Classical.byContradiction fun hn => ?_
  have hn : ∀ n, n ∈ l := by simpa using hn
  have := pigeonhole Int64.ofNat (2 ^ 64) l (fun i j hi hj e => by
    have := congrArg Int64.toBitVec e
    simp only [Int64.toBitVec_ofNat'] at this
    have := congrArg BitVec.toNat this
    simpa [BitVec.toNat_ofNat, Nat.mod_eq_of_lt hi, Nat.mod_eq_of_lt hj] using this) (fun i _ => hn _)
  omega

theorem fresh_str (l : List String) : ∃ s, s ∉ l := by
  refine ⟨String.ofList (List.replicate ((l.map String.length).sum + 1) 'a'), fun h => ?_⟩
  have : ∀ s ∈ l, s.length ≤ (l.map String.length).sum := by
    clear h
    induction l with
    | nil => simp
    | cons x l ih =>
      intro s hs
      rcases List.mem_cons.1 hs with rfl | hs
      · simp
      · have := ih s hs; simp; omega
  have := this _ h
  simp at this
  omega

theorem heads_length (rows : List (List Pat)) : (heads rows).length ≤ rows.length := List.length_filterMap_le _ _

/-- A value that the first column does not test for, when it does not test for all -/
theorem exists_fresh {D : Decls} (hD : D.wf = true) (hI : D.Inhabited) {rows : List (List Pat)} {t : Ty} (ht : t.wf D = true)
    (hl : rows.length < 2 ^ 64) (h : complete D rows t = none) :
    ∃ v, Val.has D v t = true ∧ Fresh rows v ∧ (missingHead D rows t).matches v = true := by
  have hh := heads_length rows
  cases hc : allCons D t with
  | some cs =>
    simp only [complete, hc] at h
    by_cases he : heads rows = []
    · obtain ⟨v, hv⟩ := inh_of_wf hI t ht
      exact ⟨v, hv, by simp [Fresh, he], by simp [missingHead, hc, he, Pat.matches]⟩
    · simp only [he, ne_eq, not_false_eq_true, true_and] at h
      have hex : ∃ c ∈ cs, c ∉ heads rows := by
        refine Classical.byContradiction fun hn => ?_
        rw [ite_eq_left (fun c hc => Classical.byContradiction fun h' => hn ⟨c, hc, h'⟩)] at h
        simp at h
      cases hf : cs.find? (· ∉ heads rows) with
      | none =>
        obtain ⟨c, h1, h2⟩ := hex
        have := List.find?_eq_none.1 hf c h1
        simp at this; exact absurd this h2
      | some c =>
        have h1 := List.mem_of_find?_eq_some hf
        have h2 := List.find?_some hf
        obtain ⟨ts, hts⟩ := Option.isSome_iff_exists.1 ((allCons_mem hc c).1 h1)
        obtain ⟨vs, hvs⟩ := inhAll_of_wf hI ts (conTys_wf hD ht hts)
        refine ⟨.con c default vs, has_con_of hts hvs, ?_, ?_⟩
        · intro d l us e; cases e; simpa using h2
        · simp only [missingHead, hc, he, ite_false, hf, Pat.matches, decide_true, Bool.true_and, subTys, hts, Option.getD_some]
          rw [← hasAll_length hvs]; exact matchesAll_wild vs
  | none =>
    have hw : missingHead D rows t = .wild := by simp [missingHead, hc]
    simp only [hw, Pat.matches, and_true]
    cases t <;> simp [allCons] at hc
    · obtain ⟨n, hn⟩ := fresh_int ((heads rows).filterMap fun | .int n => some n | _ => none)
        (Nat.lt_of_le_of_lt (Nat.le_trans (List.length_filterMap_le _ _) hh) hl)
      refine ⟨.con (.int n) default [], by simp [Val.has, conTys, Val.hasAll], ?_⟩
      intro c l vs e hm; cases e
      exact hn (List.mem_filterMap.2 ⟨_, hm, rfl⟩)
    · exact ⟨.float 0, by simp [Val.has], by intro _ _ _ h; cases h⟩
    · obtain ⟨n, hn⟩ := fresh_str ((heads rows).filterMap fun | .str n => some n | _ => none)
      refine ⟨.con (.str n) default [], by simp [Val.has, conTys, Val.hasAll], ?_⟩
      intro c l vs e hm; cases e
      exact hn (List.mem_filterMap.2 ⟨_, hm, rfl⟩)
    · exact ⟨.loc default, by simp [Val.has], by intro _ _ _ h; cases h⟩
    · rename_i i
      simp only [Ty.wf, decide_eq_true_eq] at ht
      have := List.getElem?_eq_getElem ht
      split at hc <;> simp_all
    · exact ⟨.mapNil, by simp [Val.has], by intro _ _ _ h; cases h⟩

/-! ### Completeness -/

theorem useful_complete (D : Decls) (hD : D.wf = true) (hI : D.Inhabited) (rows : List (List Pat)) (q : List Pat) (tys : List Ty)
    (ht : Ty.wfAll D tys = true) (hn : rows.length < 2 ^ 64) (hr : FitRows D rows tys) (hq : Pat.fitsAll D q tys = true)
    (h : useful D rows q tys = true) : ∃ vs, Val.hasAll D vs tys = true ∧ Pat.matchesAll q vs = true ∧ ¬ Covers rows vs := by
  match q, tys with
  | [], tys =>
    unfold useful at h
    rcases tys with _ | _
    · simp at h; subst h
      exact ⟨[], by simp [Val.hasAll], by simp [Pat.matchesAll], by simp [Covers]⟩
    · simp [Pat.fitsAll] at hq
  | _ :: _, [] => simp [Pat.fitsAll] at hq
  | p :: q, t :: tys =>
    simp only [Pat.fitsAll, Ty.wfAll, Bool.and_eq_true] at hq ht
    unfold useful at h
    split at h
    · rename_i c args hh
      obtain ⟨ts, hc, hf⟩ := fits_head hq.1 hh
      have hl := fitsAll_length hf
      rw [hl] at h
      simp only [subTys, hc, Option.getD_some] at h
      obtain ⟨ws, h1, h2, h3⟩ := useful_complete D hD hI _ _ _ (by simp [wfAll_append, conTys_wf hD ht.1 hc, ht.2])
        (Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) hn) (fits_specialize hr hc) (by simp [fitsAll_append hl, hf, hq.2]) h
      obtain ⟨as, vs, rfl, ha, hv⟩ := hasAll_split h1
      have hl' := hasAll_length ha
      rw [matchesAll_append (by omega), Bool.and_eq_true] at h2
      refine ⟨.con c default as :: vs, by simp [Val.hasAll, has_con_of hc ha, hv], ?_, ?_⟩
      · have hp := matches_head p (.con c default as)
        simp only [hh] at hp
        simp [Pat.matchesAll, hp.2 ⟨_, _, rfl, h2.1⟩, h2.2]
      · rwa [← covers_specialize hr hc hl']
    · rename_i hh
      have hp := fun v => matches_head p v
      simp only [hh] at hp
      split at h
      · rename_i cs hcs
        obtain ⟨⟨c, hmem⟩, _, h⟩ := List.any_eq_true.1 h
        obtain ⟨ts, hc⟩ := Option.isSome_iff_exists.1 ((allCons_mem (complete_eq hcs) c).1 hmem)
        simp only [subTys, hc, Option.getD_some] at h
        obtain ⟨ws, h1, h2, h3⟩ := useful_complete D hD hI _ _ _ (by simp [wfAll_append, conTys_wf hD ht.1 hc, ht.2])
          (Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) hn) (fits_specialize hr hc) (by simp [fitsAll_append, fitsAll_wild, hq.2]) h
        obtain ⟨as, vs, rfl, ha, hv⟩ := hasAll_split h1
        have hl' := hasAll_length ha
        rw [matchesAll_append (by simp [hl']), Bool.and_eq_true] at h2
        exact ⟨.con c default as :: vs, by simp [Val.hasAll, has_con_of hc ha, hv], by simp [Pat.matchesAll, hp, h2.2],
          by rwa [← covers_specialize hr hc hl']⟩
      · rename_i hcs
        obtain ⟨vs, h1, h2, h3⟩ := useful_complete D hD hI _ _ _ ht.2 (Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) hn) (fits_default hr) hq.2 h
        obtain ⟨v, hv, hfr, _⟩ := exists_fresh hD hI ht.1 hn hcs
        exact ⟨v :: vs, by simp [Val.hasAll, hv, h1], by simp [Pat.matchesAll, hp, h2], fun hcov => h3 (default_of_covers hfr hcov)⟩
termination_by (rowsNodes rows + Pat.nodesAll q, q.length)
decreasing_by
  · exact lt_con (by assumption) _ _ _ _ _
  · exact lt_complete (complete_sub (by assumption) _ (by assumption)) _ _ _ _ _ _
  · exact lt_default _ _ _

theorem witness_some (D : Decls) (hD : D.wf = true) (hI : D.Inhabited) (rows : List (List Pat)) (tys : List Ty)
    (ht : Ty.wfAll D tys = true) (hn : rows.length < 2 ^ 64) (hr : FitRows D rows tys) (w : List Pat)
    (h : witness D rows tys = some w) : ∃ vs, Val.hasAll D vs tys = true ∧ Pat.matchesAll w vs = true ∧ ¬ Covers rows vs := by
  match tys with
  | [] =>
    unfold witness at h
    split at h <;> simp at h
    rename_i he
    simp at he; subst he; subst h
    exact ⟨[], by simp [Val.hasAll], by simp [Pat.matchesAll], by simp [Covers]⟩
  | t :: tys =>
    simp only [Ty.wfAll, Bool.and_eq_true] at ht
    unfold witness at h
    split at h
    · rename_i cs hcs
      obtain ⟨⟨c, hmem⟩, _, h⟩ := List.exists_of_findSome?_eq_some h
      obtain ⟨ts, hc⟩ := Option.isSome_iff_exists.1 ((allCons_mem (complete_eq hcs) c).1 hmem)
      simp only [subTys, hc, Option.getD_some] at h
      split at h <;> simp at h
      rename_i w' hw
      obtain ⟨ws, h1, h2, h3⟩ := witness_some D hD hI _ _ (by simp [wfAll_append, conTys_wf hD ht.1 hc, ht.2])
        (Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) hn) (fits_specialize hr hc) w' hw
      obtain ⟨as, vs, rfl, ha, hv⟩ := hasAll_split h1
      have hl' := hasAll_length ha
      have hlen := matchesAll_length h2
      have : (w'.take ts.length).length = as.length := by simp at hlen ⊢; omega
      rw [← List.take_append_drop ts.length w', matchesAll_append this, Bool.and_eq_true] at h2
      subst h
      exact ⟨.con c default as :: vs, by simp [Val.hasAll, has_con_of hc ha, hv], by simp [Pat.matchesAll, Pat.matches, h2],
        by rwa [← covers_specialize hr hc hl']⟩
    · rename_i hcs
      split at h <;> simp at h
      rename_i w' hw
      obtain ⟨vs, h1, h2, h3⟩ := witness_some D hD hI _ _ ht.2 (Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) hn) (fits_default hr) w' hw
      obtain ⟨v, hv, hfr, hmv⟩ := exists_fresh hD hI ht.1 hn hcs
      subst h
      exact ⟨v :: vs, by simp [Val.hasAll, hv, h1], by simp [Pat.matchesAll, hmv, h2], fun hcov => h3 (default_of_covers hfr hcov)⟩
termination_by (rowsNodes rows, tys.length)
decreasing_by
  · exact lt_complete' (complete_sub (by assumption) _ (by assumption)) _ _ _
  · exact lt_default' _ _ _

/-! ### The checks of a `match` -/

theorem fitRows_single {D : Decls} {t : Ty} {ps : List Pat} (h : ∀ p ∈ ps, p.fits D t = true) : FitRows D (ps.map fun p => [p]) [t] := by
  intro r hr
  obtain ⟨p, hp, rfl⟩ := List.mem_map.1 hr
  simp [Pat.fitsAll, h p hp]

theorem covers_single {ps : List Pat} {v : Val} : Covers (ps.map fun p => [p]) [v] ↔ ∃ p ∈ ps, p.matches v = true := by
  unfold Covers
  constructor
  · rintro ⟨r, hr, hm⟩
    obtain ⟨p, hp, rfl⟩ := List.mem_map.1 hr
    exact ⟨p, hp, by simpa [Pat.matchesAll] using hm⟩
  · rintro ⟨p, hp, hm⟩
    exact ⟨[p], List.mem_map.2 ⟨p, hp, rfl⟩, by simpa [Pat.matchesAll] using hm⟩

/-- **A match that passes the check matches every value of the type** -/
theorem exhaustive_sound {D : Decls} {t : Ty} {ps : List Pat} (hp : ∀ p ∈ ps, p.fits D t = true) (h : exhaustive D t ps = true)
    {v : Val} (hv : v.has D t = true) : ∃ p ∈ ps, p.matches v = true := by
  rw [← covers_single]
  exact witness_none D _ _ (fitRows_single hp) (by simpa [exhaustive] using h) [v] (by simp [Val.hasAll, hv])

/-- **A match that does not pass has a missing value**, which the example given in the message matches -/
theorem missing_some {D : Decls} (hD : D.wf = true) (hI : D.Inhabited) {t : Ty} (ht : t.wf D = true) {ps : List Pat}
    (hn : ps.length < 2 ^ 64) (hp : ∀ p ∈ ps, p.fits D t = true) {w : Pat} (h : missing D t ps = some w) :
    ∃ v, v.has D t = true ∧ w.matches v = true ∧ ∀ p ∈ ps, p.matches v = false := by
  unfold missing at h
  split at h <;> simp at h
  rename_i ws hw
  subst h
  obtain ⟨vs, h1, h2, h3⟩ := witness_some D hD hI _ _ (by simp [Ty.wfAll, ht]) (by simpa using hn) (fitRows_single hp) _ hw
  rcases vs with _ | ⟨v, _ | _⟩ <;> simp [Val.hasAll] at h1
  simp only [Pat.matchesAll, Bool.and_eq_true] at h2
  refine ⟨v, h1, h2.1, fun p hp => ?_⟩
  rw [covers_single] at h3
  exact Bool.eq_false_iff.2 fun h => h3 ⟨p, hp, h⟩

theorem missing_none {D : Decls} {t : Ty} {ps : List Pat} : missing D t ps = none ↔ exhaustive D t ps = true := by
  unfold missing exhaustive
  cases h : witness D (ps.map fun p => [p]) [t] with
  | none => simp
  | some w =>
    rcases w with _ | ⟨p, w⟩
    · exfalso
      unfold witness at h
      split at h
      · obtain ⟨⟨c, _⟩, _, h⟩ := List.exists_of_findSome?_eq_some h
        dsimp only at h
        split at h <;> simp at h
      · split at h <;> simp at h
    · simp

/-- Exactly: some value is missing iff the check says so -/
theorem exhaustive_iff {D : Decls} (hD : D.wf = true) (hI : D.Inhabited) {t : Ty} (ht : t.wf D = true) {ps : List Pat}
    (hn : ps.length < 2 ^ 64) (hp : ∀ p ∈ ps, p.fits D t = true) :
    exhaustive D t ps = true ↔ ∀ v, v.has D t = true → ∃ p ∈ ps, p.matches v = true := by
  refine ⟨fun h v hv => exhaustive_sound hp h hv, fun h => ?_⟩
  rw [← missing_none]
  cases hm : missing D t ps with
  | none => rfl
  | some w =>
    obtain ⟨v, hv, _, hno⟩ := missing_some hD hI ht hn hp hm
    obtain ⟨p, hp, hpv⟩ := h v hv
    simp [hno p hp] at hpv

/-- The patterns among `arms` that count: those without a guard -/
def unguardedPats (arms : List (Pat × Bool)) : List Pat := (arms.filter (!·.2)).map (·.1)

theorem redundant_go (D : Decls) (t : Ty) (arms before : List (Pat × Bool)) (i : Nat) :
    i ∈ redundant D t arms ((unguardedPats before).map fun p => [p]) before.length ↔
      ∃ p g, (before ++ arms)[i]? = some (p, g) ∧ before.length ≤ i ∧
        useful D ((unguardedPats ((before ++ arms).take i)).map fun p => [p]) [p] [t] = false := by
  induction arms generalizing before with
  | nil => 
    simp only [redundant, List.append_nil, List.not_mem_nil, false_iff]
    rintro ⟨p, g, h, hle, _⟩
    have := (List.getElem?_eq_some_iff.1 h).1; omega
  | cons a arms ih =>
    obtain ⟨p, g⟩ := a
    have hrows : (if g then (unguardedPats before).map (fun p => [p]) else (unguardedPats before).map (fun p => [p]) ++ [[p]]) =
        (unguardedPats (before ++ [(p, g)])).map fun p => [p] := by cases g <;> simp [unguardedPats]
    have ih := ih (before ++ [(p, g)])
    simp only [List.length_append, List.length_singleton, List.append_assoc, List.singleton_append] at ih
    have hat : (before ++ (p, g) :: arms)[before.length]? = some (p, g) := by simp
    have htk : (before ++ (p, g) :: arms).take before.length = before := by simp
    have key : (∃ p' g', (before ++ (p, g) :: arms)[i]? = some (p', g') ∧ before.length ≤ i ∧
        useful D ((unguardedPats ((before ++ (p, g) :: arms).take i)).map fun p => [p]) [p'] [t] = false) ↔
        (i = before.length ∧ useful D ((unguardedPats before).map fun p => [p]) [p] [t] = false) ∨
        (∃ p' g', (before ++ (p, g) :: arms)[i]? = some (p', g') ∧ before.length + 1 ≤ i ∧
        useful D ((unguardedPats ((before ++ (p, g) :: arms).take i)).map fun p => [p]) [p'] [t] = false) := by
      constructor
      · rintro ⟨p', g', h1, h2, h3⟩
        rcases Nat.eq_or_lt_of_le h2 with h | h
        · subst h; rw [hat] at h1; rw [htk] at h3; cases h1; exact .inl ⟨rfl, h3⟩
        · exact .inr ⟨p', g', h1, h, h3⟩
      · rintro (⟨rfl, h⟩ | ⟨p', g', h1, h2, h3⟩)
        · exact ⟨p, g, hat, Nat.le_refl _, by rwa [htk]⟩
        · exact ⟨p', g', h1, by omega, h3⟩
    rw [key, ← ih]
    simp only [redundant, hrows]
    split
    · rename_i hu; simp [hu]
    · rename_i hu; simp [hu]

/-- **An arm is reported as unreachable exactly when it is**: when every value of the type that it matches is matched by an earlier
arm without a guard -/
theorem redundant_iff {D : Decls} (hD : D.wf = true) (hI : D.Inhabited) {t : Ty} (ht : t.wf D = true) {arms : List (Pat × Bool)}
    (hn : arms.length < 2 ^ 64) (hp : ∀ a ∈ arms, a.1.fits D t = true) {i : Nat} (hi : i < arms.length) :
    i ∈ redundant D t arms [] 0 ↔
      ∀ v, v.has D t = true → arms[i].1.matches v = true → ∃ p ∈ unguardedPats (arms.take i), p.matches v = true := by
  have hsub : ∀ p ∈ unguardedPats (arms.take i), p.fits D t = true := by
    intro p h
    obtain ⟨a, ha, rfl⟩ := List.mem_map.1 h
    exact hp a (List.mem_of_mem_take (List.mem_filter.1 ha).1)
  have hfit := hp arms[i] (List.getElem_mem hi)
  have := redundant_go D t arms [] i
  simp only [unguardedPats, List.filter_nil, List.map_nil, List.length_nil, List.nil_append] at this
  rw [this]
  have hget : arms[i]? = some arms[i] := List.getElem?_eq_getElem hi
  constructor
  · rintro ⟨p, g, h, _, hu⟩ v hv hm
    rw [hget] at h
    have e : arms[i].1 = p := by have := Option.some.inj h; rw [this]
    rw [← covers_single]
    exact useful_sound D _ _ _ (fitRows_single hsub) (by simp [Pat.fitsAll, ← e, hfit]) hu [v] (by simp [Val.hasAll, hv])
      (by simp [Pat.matchesAll, ← e, hm])
  · intro h
    refine ⟨arms[i].1, arms[i].2, hget, Nat.zero_le _, Bool.eq_false_iff.2 fun hu => ?_⟩
    obtain ⟨vs, h1, h2, h3⟩ := useful_complete D hD hI _ _ _ (by simp [Ty.wfAll, ht])
      (by have := List.length_filter_le (fun a : Pat × Bool => !a.2) (arms.take i); simp only [unguardedPats, List.length_map, List.length_take] at this ⊢; omega)
      (fitRows_single hsub) (by simp [Pat.fitsAll, hfit]) hu
    rcases vs with _ | ⟨v, _ | _⟩ <;> simp [Val.hasAll] at h1
    simp only [Pat.matchesAll, Bool.and_eq_true] at h2
    exact h3 (covers_single.2 (h v h1 h2.1))

end Pact
