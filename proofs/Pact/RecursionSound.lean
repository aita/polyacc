import Pact.Total
import Pact.Sound
/-!
# The recursion check is right

`structural_iff`: the check accepts exactly the programs whose recursion is structural as DESIGN.md
§3.5 says it. `order_for`: in those every call makes the measure of `Pact/Total.lean` smaller. So
they terminate (`run_eq`, `run_terminates`), and with types they are never stuck (`run_safe`).
-/
namespace Pact

/-- f calls g, directly or through others -/
inductive Reaches (P : Program) : Nat → Nat → Prop
  | call {f F c} : P.funs[f]? = some F → c ∈ F.calls → Reaches P f c.callee
  | trans {f g h} : Reaches P f g → Reaches P g h → Reaches P f h

/-- **DESIGN.md §3.5**: in each cycle of calls, every function f has a fixed parameter d(f) such that every call from f to a function
g of the cycle passes, as g's parameter d(g), a strict part of f's parameter d(f) -/
def Structural (P : Program) : Prop :=
  ∃ d : Nat → Nat, ∀ (f : Nat) (F : Fun), P.funs[f]? = some F →
    (Reaches P f f → d f < F.params.length) ∧
    ∀ c ∈ F.calls, Reaches P c.callee f → (d f, d c.callee) ∈ c.smaller

/-- Every function that is called is declared -/
def Closed (P : Program) : Prop := ∀ (f : Nat) (F : Fun), P.funs[f]? = some F → ∀ c : Call, c ∈ F.calls → c.callee < P.funs.length

/-! ### Reachability -/

theorem get_of (n : Nat) (f : Nat → Nat → Bool) (i j : Nat) : (Mat.of n f).get i j = (decide (i < n) && decide (j < n) && f i j) := by
  by_cases hi : i < n <;> by_cases hj : j < n <;> simp [Mat.of, Mat.get, hi, hj, Array.getD_eq_getD_getElem?]

theorem reach_through {n : Nat} {d : Nat → Nat → Bool} : (k : Nat) → ∀ {i m j}, m < k →
    (reachUpTo n d k).get i m = true → (reachUpTo n d k).get m j = true → (reachUpTo n d k).get i j = true
  | 0, _, _, _, h, _, _ => by omega
  | k + 1, i, m, j, h, h1, h2 => by
    have ih := @reach_through n d k
    simp only [reachUpTo, get_of, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at h1 h2 ⊢
    refine ⟨⟨h1.1.1, h2.1.2⟩, ?_⟩
    have h1 := h1.2
    have h2 := h2.2
    rcases Nat.lt_succ_iff_lt_or_eq.1 h with h | rfl
    · rcases h1 with h1 | ⟨h1, h1'⟩ <;> rcases h2 with h2 | ⟨h2, h2'⟩
      · exact .inl (ih h h1 h2)
      · exact .inr ⟨ih h h1 h2, h2'⟩
      · exact .inr ⟨h1, ih h h1' h2⟩
      · exact .inr ⟨h1, h2'⟩
    · have h1 := h1.elim id (·.1)
      have h2 := h2.elim id (·.2)
      exact .inr ⟨h1, h2⟩

theorem reach_mono {n : Nat} {d : Nat → Nat → Bool} {i j : Nat} (hi : i < n) (hj : j < n) (h : d i j = true) : (k : Nat) → (reachUpTo n d k).get i j = true
  | 0 => by simp [reachUpTo, get_of, hi, hj, h]
  | k + 1 => by simp [reachUpTo, get_of, hi, hj, reach_mono hi hj h k]

theorem reach_lt {n : Nat} {d : Nat → Nat → Bool} {i j : Nat} : {k : Nat} → (reachUpTo n d k).get i j = true → i < n ∧ j < n
  | 0, h => by simp [reachUpTo, get_of] at h; exact h.1
  | k + 1, h => by simp only [reachUpTo, get_of, Bool.and_eq_true, decide_eq_true_eq] at h; exact h.1

theorem calls_get (P : Program) (f : Nat) : P.graph.calls.getD f [] = P.callsOf f := by
  unfold Program.graph
  by_cases h : f < P.funs.length
  · simp [Array.getD_eq_getD_getElem?, h]
  · simp [Array.getD_eq_getD_getElem?, h, Program.callsOf]

theorem arity_get (P : Program) (f : Nat) : P.graph.arity.getD f 0 = P.arity f := by
  unfold Program.graph
  by_cases h : f < P.funs.length
  · simp [Array.getD_eq_getD_getElem?, h]
  · simp [Array.getD_eq_getD_getElem?, h, Program.arity]

theorem callsOf_mem {P : Program} {f : Nat} {c : Call} : c ∈ P.callsOf f ↔ ∃ F, P.funs[f]? = some F ∧ c ∈ F.calls := by
  unfold Program.callsOf; cases P.funs[f]? <;> simp

/-- The table says who reaches whom -/
theorem reach_iff {P : Program} (hP : Closed P) (f g : Nat) : P.graph.reach.get f g = true ↔ Reaches P f g := by
  have hd : ∀ i j, (((Array.range P.funs.length).map P.callsOf).getD i []).any (·.callee == j) = true ↔ ∃ c ∈ P.callsOf i, c.callee = j := by
    intro i j
    have := calls_get P i
    simp only [Program.graph] at this
    rw [this]; simp
  constructor
  · suffices ∀ k f g, (reachUpTo P.funs.length (fun i j => (((Array.range P.funs.length).map P.callsOf).getD i []).any (·.callee == j)) k).get f g = true →
        Reaches P f g from this _ f g
    intro k
    induction k with
    | zero =>
      intro f g h
      simp only [reachUpTo, get_of, Bool.and_eq_true] at h
      obtain ⟨c, hc, rfl⟩ := (hd _ _).1 h.2
      obtain ⟨F, hF, hc⟩ := callsOf_mem.1 hc
      exact .call hF hc
    | succ k ih =>
      intro f g h
      simp only [reachUpTo, get_of, Bool.and_eq_true, Bool.or_eq_true] at h
      rcases h.2 with h | ⟨h, h'⟩
      · exact ih _ _ h
      · exact .trans (ih _ _ h) (ih _ _ h')
  · intro h
    induction h with
    | @call f F c hF hc =>
      exact reach_mono (List.getElem?_eq_some_iff.1 hF).1 (hP f F hF c hc) ((hd _ _).2 ⟨c, callsOf_mem.2 ⟨F, hF, hc⟩, rfl⟩) _
    | trans _ _ h1 h2 => exact reach_through _ (reach_lt h1).2 h1 h2

/-! ### The search -/

theorem lookup_cons_isSome {l : List (Nat × Nat)} {f : Nat} {p : Nat × Nat} (h : (l.lookup f).isSome = true) : ((p :: l).lookup f).isSome = true := by
  obtain ⟨a, b⟩ := p
  simp only [List.lookup]
  split <;> simp_all

theorem search_sound {ok : List (Nat × Nat) → Bool} : (l : List (Nat × List Nat)) → {d r : List (Nat × Nat)} → ok d = true → search ok l d = some r →
    ok r = true ∧ (∀ f, (d.lookup f).isSome = true → (r.lookup f).isSome = true) ∧ ∀ x ∈ l, (r.lookup x.1).isSome = true
  | [], d, r, h, hs => by simp only [search, Option.some.injEq] at hs; subst hs; exact ⟨h, fun _ h => h, by simp⟩
  | (f, is) :: rest, d, r, h, hs => by
    simp only [search] at hs
    obtain ⟨i, _, hs⟩ := List.exists_of_findSome?_eq_some hs
    split at hs <;> try simp at hs
    rename_i hok
    obtain ⟨h1, h2, h3⟩ := search_sound rest hok hs
    refine ⟨h1, fun g hg => h2 g (lookup_cons_isSome hg), ?_⟩
    intro x hx
    rcases List.mem_cons.1 hx with rfl | hx
    · exact h2 _ (by simp [List.lookup])
    · exact h3 x hx

theorem lookup_mem {l : List (Nat × Nat)} {f i : Nat} (h : l.lookup f = some i) : (f, i) ∈ l := by
  induction l with
  | nil => simp at h
  | cons p l ih =>
    obtain ⟨a, b⟩ := p
    simp only [List.lookup] at h
    split at h
    · rename_i e; simp at h e; subst h; subst e; simp
    · exact List.mem_cons_of_mem _ (ih h)

theorem search_complete {rs : List (Nat × Call)} {a : Nat → Nat} (ha : ∀ x ∈ rs, (a x.1, a x.2.callee) ∈ x.2.smaller) :
    (l : List (Nat × List Nat)) → (d : List (Nat × Nat)) → (∀ x ∈ l, a x.1 ∈ x.2) → (∀ x ∈ d, x.2 = a x.1) →
    (search (Graph.agrees rs) l d).isSome = true
  | [], _, _, _ => by simp [search]
  | (f, is) :: rest, d, hl, hd => by
    have hd' : ∀ x ∈ (f, a f) :: d, x.2 = a x.1 := by
      intro x hx
      rcases List.mem_cons.1 hx with rfl | hx
      · rfl
      · exact hd x hx
    have hok : Graph.agrees rs ((f, a f) :: d) = true := by
      refine List.all_eq_true.2 fun x hx => ?_
      show (match List.lookup x.1 ((f, a f) :: d), List.lookup x.2.callee ((f, a f) :: d) with
        | some i, some j => decide ((i, j) ∈ x.2.smaller)
        | _, _ => true) = true
      cases hi : List.lookup x.1 ((f, a f) :: d) with
      | none => rfl
      | some i =>
        cases hj : List.lookup x.2.callee ((f, a f) :: d) with
        | none => rfl
        | some j =>
          have h1 := hd' _ (lookup_mem hi)
          have h2 := hd' _ (lookup_mem hj)
          simp only at h1 h2
          subst h1; subst h2
          exact decide_eq_true (ha x hx)
    simp only [search, List.isSome_findSome?]
    refine List.any_eq_true.2 ⟨a f, hl (f, is) (by simp), ?_⟩
    simp only [hok, ite_true]
    exact search_complete ha rest _ (fun x hx => hl x (List.mem_cons_of_mem _ hx)) hd'

/-- The search takes what it is given to choose from -/
theorem search_mem {ok : List (Nat × Nat) → Bool} : (l : List (Nat × List Nat)) → {d r : List (Nat × Nat)} → search ok l d = some r →
    ∀ x ∈ r, x ∈ d ∨ ∃ is, (x.1, is) ∈ l ∧ x.2 ∈ is
  | [], _, _, h, x, hx => by simp only [search, Option.some.injEq] at h; subst h; exact .inl hx
  | (g, is) :: l, d, r, h, x, hx => by
    simp only [search] at h
    obtain ⟨i, hi, h⟩ := List.exists_of_findSome?_eq_some h
    split at h <;> try simp at h
    rcases search_mem l h x hx with hx | ⟨js, h1, h2⟩
    · rcases List.mem_cons.1 hx with rfl | hx
      · exact .inr ⟨is, by simp, hi⟩
      · exact .inl hx
    · exact .inr ⟨js, List.mem_cons_of_mem _ h1, h2⟩

/-! ### Cycles -/

theorem mem_cycle {P : Program} (hP : Closed P) {f g : Nat} : g ∈ P.graph.cycle f ↔ Reaches P f g ∧ Reaches P g f := by
  simp only [Graph.cycle, List.mem_filter, Bool.and_eq_true, reach_iff hP, List.mem_range]
  refine ⟨fun h => h.2, fun h => ⟨?_, h⟩⟩
  exact (reach_lt ((reach_iff hP f g).2 h.1)).2

theorem mem_recs {P : Program} {fs : List Nat} {g : Nat} {c : Call} : (g, c) ∈ P.graph.recs fs ↔ g ∈ fs ∧ c ∈ P.callsOf g ∧ c.callee ∈ fs := by
  simp only [Graph.recs, List.mem_flatMap, List.mem_map, List.mem_filter, calls_get, decide_eq_true_eq]
  constructor
  · rintro ⟨g', hg, c', ⟨hc, hd⟩, e⟩; cases e; exact ⟨hg, hc, hd⟩
  · rintro ⟨h1, h2, h3⟩; exact ⟨g, h1, c, ⟨h2, h3⟩, rfl⟩

theorem cycle_eq {P : Program} (hP : Closed P) {f g : Nat} (h1 : Reaches P f g) (h2 : Reaches P g f) : P.graph.cycle f = P.graph.cycle g := by
  unfold Graph.cycle
  refine List.filter_congr fun x _ => ?_
  rw [Bool.eq_iff_iff]
  simp only [Bool.and_eq_true, reach_iff hP]
  exact ⟨fun ⟨a, b⟩ => ⟨.trans h2 a, .trans b h1⟩, fun ⟨a, b⟩ => ⟨.trans h1 a, .trans b h2⟩⟩

/-- What the solution for the cycles through f gives for a call within them -/
theorem solve_sound {P : Program} {f : Nat} {r : List (Nat × Nat)} (h : P.graph.solve f = some r) {g : Nat} {c : Call}
    (hc : (g, c) ∈ P.graph.recs (P.graph.cycle f)) : ∃ i j, r.lookup g = some i ∧ r.lookup c.callee = some j ∧ (i, j) ∈ c.smaller := by
  unfold Graph.solve at h
  obtain ⟨h1, _, h3⟩ := search_sound _ (by simp [Graph.agrees]) h
  obtain ⟨hg, _, hd⟩ := mem_recs.1 hc
  have look : ∀ x ∈ P.graph.cycle f, ∃ i, r.lookup x = some i := fun x hx =>
    Option.isSome_iff_exists.1 (h3 (x, _) (List.mem_map.2 ⟨x, hx, rfl⟩))
  obtain ⟨i, hi⟩ := look g hg
  obtain ⟨j, hj⟩ := look _ hd
  have := List.all_eq_true.1 h1 _ hc
  simp only [hi, hj, decide_eq_true_eq] at this
  exact ⟨i, j, hi, hj, this⟩

/-! ### The order -/

/-- The parameter that the check finds for f -/
def Graph.decreasing (G : Graph) (f : Nat) : Nat := ((G.solve f).bind (·.lookup f)).getD 0

/-- The order that the check finds: a function comes after those that it reaches and that do not reach it -/
def Graph.order (G : Graph) : Order where
  level := (Array.range G.size).map fun f => ((List.range G.size).filter fun g => g == f || G.reach.get f g).length
  dec := (Array.range G.size).map G.decreasing

theorem order_level (G : Graph) {f : Nat} (h : f < G.size) :
    G.order.level.getD f 0 = ((List.range G.size).filter fun g => g == f || G.reach.get f g).length := by
  simp [Graph.order, Array.getD_eq_getD_getElem?, h]

theorem order_dec (G : Graph) {f : Nat} (h : f < G.size) : G.order.dec.getD f 0 = G.decreasing f := by
  simp [Graph.order, Array.getD_eq_getD_getElem?, h]

theorem filter_le {p q : Nat → Bool} (h : ∀ x, p x = true → q x = true) (l : List Nat) : (l.filter p).length ≤ (l.filter q).length := by
  induction l with
  | nil => simp
  | cons x l ih =>
    have := h x
    simp only [List.filter_cons]
    cases hpx : p x <;> cases hqx : q x <;> simp_all
    omega

theorem filter_lt {l : List Nat} {p q : Nat → Bool} (h : ∀ x, p x = true → q x = true) {a : Nat} (ha : a ∈ l) (hp : p a = false) (hq : q a = true) :
    (l.filter p).length < (l.filter q).length := by
  induction l with
  | nil => simp at ha
  | cons x l ih =>
    have hx := h x
    have := filter_le h l
    simp only [List.filter_cons]
    rcases List.mem_cons.1 ha with rfl | ha
    · simp [hp, hq]; omega
    · have := ih ha
      cases hpx : p x <;> cases hqx : q x <;> simp_all
      omega

theorem accepted_iff {P : Program} : P.structural = true ↔ Closed P ∧ ∀ f, f < P.funs.length → P.graph.reach.get f f = true → (P.graph.solve f).isSome = true := by
  have hs : P.graph.size = P.funs.length := rfl
  simp only [Program.structural, Graph.accepted, List.all_eq_true, List.mem_range, Bool.and_eq_true, Bool.or_eq_true, calls_get, hs,
    decide_eq_true_eq, Bool.not_eq_true']
  constructor
  · refine fun h => ⟨fun f F hF c hc => (h f (List.getElem?_eq_some_iff.1 hF).1).1 c (callsOf_mem.2 ⟨F, hF, hc⟩), fun f hf hr => ?_⟩
    rcases (h f hf).2 with h | h
    · simp [hr] at h
    · exact h
  · rintro ⟨h1, h2⟩ f hf
    refine ⟨fun c hc => ?_, ?_⟩
    · obtain ⟨F, hF, hc⟩ := callsOf_mem.1 hc; exact h1 f F hF c hc
    · cases hr : P.graph.reach.get f f
      · exact .inl rfl
      · exact .inr (h2 f hf hr)

/-- The parameters that the check finds decrease in every call within a cycle -/
theorem decreasing_ok {P : Program} (h : P.structural = true) {f : Nat} {F : Fun} (hF : P.funs[f]? = some F) {c : Call} (hc : c ∈ F.calls)
    (hgf : Reaches P c.callee f) : (P.graph.decreasing f, P.graph.decreasing c.callee) ∈ c.smaller := by
  obtain ⟨hP, hsolve⟩ := accepted_iff.1 h
  have hf := (List.getElem?_eq_some_iff.1 hF).1
  have hfg : Reaches P f c.callee := .call hF hc
  have hff := Reaches.trans hfg hgf
  obtain ⟨r, hr⟩ := Option.isSome_iff_exists.1 (hsolve f hf ((reach_iff hP _ _).2 hff))
  have hr' : P.graph.solve c.callee = some r := by
    unfold Graph.solve at hr ⊢
    rw [← cycle_eq hP hfg hgf]; exact hr
  obtain ⟨i, j, hi, hj, hij⟩ := solve_sound hr
    (mem_recs.2 ⟨(mem_cycle hP).2 ⟨hff, hff⟩, callsOf_mem.2 ⟨F, hF, hc⟩, (mem_cycle hP).2 ⟨hfg, hgf⟩⟩)
  simpa [Graph.decreasing, hr, hr', hi, hj] using hij

/-- **In a program that passes the check, every call makes the measure smaller** -/
theorem order_for {P : Program} (h : P.structural = true) : P.graph.order.For P := by
  have hP := (accepted_iff.1 h).1
  intro f F hF c hc
  have hf : f < P.graph.size := (List.getElem?_eq_some_iff.1 hF).1
  have hg : c.callee < P.graph.size := hP f F hF c hc
  have hfg : Reaches P f c.callee := .call hF hc
  rw [order_level _ hf, order_level _ hg, order_dec _ hf, order_dec _ hg]
  by_cases hgf : Reaches P c.callee f
  · refine .inr ⟨?_, decreasing_ok h hF hc hgf⟩
    congr 1
    refine List.filter_congr fun x _ => ?_
    rw [Bool.eq_iff_iff]
    simp only [Bool.or_eq_true, beq_iff_eq, reach_iff hP]
    constructor
    · rintro (rfl | h)
      · exact .inr hfg
      · exact .inr (.trans hfg h)
    · rintro (rfl | h)
      · exact .inr hgf
      · exact .inr (.trans hgf h)
  · left
    refine filter_lt (a := f) ?_ (List.mem_range.2 hf) ?_ (by simp)
    · intro x hx
      simp only [Bool.or_eq_true, beq_iff_eq, reach_iff hP] at hx ⊢
      rcases hx with rfl | hx
      · exact .inr hfg
      · exact .inr (.trans hfg hx)
    · rw [Bool.eq_false_iff]
      simp only [ne_eq, Bool.or_eq_true, beq_iff_eq, reach_iff hP, not_or]
      exact ⟨fun e => hgf (e ▸ hfg), hgf⟩

/-- **The check accepts exactly the programs whose recursion is structural** -/
theorem structural_iff {P : Program} (hP : Closed P) : P.structural = true ↔ Structural P := by
  constructor
  · intro h
    refine ⟨P.graph.decreasing, fun f F hF => ⟨fun hff => ?_, fun c hc hgf => decreasing_ok h hF hc hgf⟩⟩
    have hf := (List.getElem?_eq_some_iff.1 hF).1
    obtain ⟨r, hr⟩ := Option.isSome_iff_exists.1 ((accepted_iff.1 h).2 f hf ((reach_iff hP _ _).2 hff))
    have hr0 := hr
    unfold Graph.solve at hr0
    obtain ⟨_, _, h3⟩ := search_sound _ (by simp [Graph.agrees]) hr0
    obtain ⟨i, hi⟩ := Option.isSome_iff_exists.1 (h3 (f, _) (List.mem_map.2 ⟨f, (mem_cycle hP).2 ⟨hff, hff⟩, rfl⟩))
    rcases search_mem _ hr0 _ (lookup_mem hi) with h | ⟨is, h1, h2⟩
    · simp at h
    · obtain ⟨g, _, e⟩ := List.mem_map.1 h1
      simp only [Prod.mk.injEq] at e
      obtain ⟨rfl, rfl⟩ := e
      simp only [Graph.candidates, List.mem_filter, List.mem_range, arity_get, Program.arity, hF] at h2
      simpa [Graph.decreasing, hr, hi] using h2.1
  · rintro ⟨d, hd⟩
    refine accepted_iff.2 ⟨hP, fun f hf hff => ?_⟩
    unfold Graph.solve
    have hrec : ∀ x ∈ P.graph.recs (P.graph.cycle f), (d x.1, d x.2.callee) ∈ x.2.smaller := by
      rintro ⟨g, c⟩ hx
      obtain ⟨hg, hc, hg'⟩ := mem_recs.1 hx
      obtain ⟨F, hF, hc⟩ := callsOf_mem.1 hc
      exact (hd g F hF).2 c hc (.trans ((mem_cycle hP).1 hg').2 ((mem_cycle hP).1 hg).1)
    refine search_complete hrec _ _ ?_ (by simp)
    intro x hx
    obtain ⟨g, hg, rfl⟩ := List.mem_map.1 hx
    have hgg := (mem_cycle hP).1 hg
    have hgn : g < P.funs.length := (reach_lt ((reach_iff hP f g).2 hgg.1)).2
    have hF : P.funs[g]? = some P.funs[g] := List.getElem?_eq_getElem hgn
    simp only [Graph.candidates, List.mem_filter, List.mem_range, arity_get, Program.arity, hF, List.all_eq_true, Bool.and_eq_true, Bool.or_eq_true]
    refine ⟨(hd g _ hF).1 (.trans hgg.2 hgg.1), ?_⟩
    rintro ⟨g', c⟩ hc
    have := hrec _ hc
    simp only at this ⊢
    constructor
    · by_cases e : g' = g
      · subst e; exact .inr (List.any_eq_true.2 ⟨_, this, by simp⟩)
      · exact .inl (by simpa using e)
    · by_cases e : c.callee = g
      · subst e; exact .inr (List.any_eq_true.2 ⟨_, this, by simp⟩)
      · exact .inl (by simpa using e)

/-! ### Programs that pass the checks -/

/-- Elaboration's checks: types (exhaustiveness included), and structural recursion -/
def Program.check (P : Program) : Bool := P.typed && P.structural

/-- Run function f of a program -/
def Program.run (P : Program) (cx : Cx) (f : Nat) (vs : List Val) : M Val := call P cx P.graph.order f vs

theorem call_sound {P : Program} {cx : Cx} {O : Order} (hO : O.For P) (hcx : cx.types = P.types) (hH : HostOk P cx.host) (hT : P.typed = true)
    (f : Nat) (F : Fun) (vs : List Val) (hF : P.funs[f]? = some F) (hv : Val.hasAll P.types vs (F.params.map (·.2)) = true) :
    Safe P (fun v => v.has P.types F.ret = true) (call P cx O f vs) := by
  -- Other calls than those that the function makes do not matter: let them fail
  have h1 : call P cx O f vs = F.run cx (fun g ws => if O.lt g ws f vs then call P cx O g ws else M.fail .divZero cx.here) vs := by
    rw [call_eq hO, hF]
    exact run_congr fun g ws h => by simp [allowed_lt hO hF h]
  rw [h1]
  refine run_sound hcx hH ?_ (List.all_eq_true.1 hT F (List.mem_of_getElem? hF)) hv
  intro g G ws hG hw
  by_cases hlt : O.lt g ws f vs
  · simp only [hlt, ite_true]; exact call_sound hO hcx hH hT g G ws hG hw
  · simp only [hlt, ite_false]; exact safe_fail _ _
termination_by O.measure f vs
decreasing_by assumption

/-- **Type soundness.** A function of a program that passes the checks, on values of its parameters' types and states of theirs, comes to
a value of its type and states of theirs, or to an error. It never gets stuck -/
theorem run_safe {P : Program} (h : P.check = true) {cx : Cx} (hcx : cx.types = P.types) (hH : HostOk P cx.host) {f : Nat} {F : Fun} {vs : List Val}
    (hF : P.funs[f]? = some F) (hv : Val.hasAll P.types vs (F.params.map (·.2)) = true) :
    Safe P (fun v => v.has P.types F.ret = true) (P.run cx f vs) := by
  simp only [Program.check, Bool.and_eq_true] at h
  exact call_sound (order_for h.2) hcx hH h.1 f F vs hF hv

/-- **Termination.** `run` is total by its definition, and it is the evaluator: it runs the body, in which calls are `run`. Types do not matter -/
theorem run_eq {P : Program} (h : P.structural = true) (cx : Cx) (f : Nat) (vs : List Val) :
    P.run cx f vs = match P.funs[f]? with
      | some F => F.run cx (P.run cx) vs
      | none => M.stuck := call_eq (order_for h) f vs

/-- **Termination**, without `run`: with a finite depth of calls the plain evaluator comes to the same, for all greater depths -/
theorem run_terminates {P : Program} (h : P.structural = true) (cx : Cx) (f : Nat) (vs s : List Val) :
    ∃ n₀, ∀ n, n₀ ≤ n → callN P cx n f vs s = P.run cx f vs s := callN_eventually (order_for h) f vs s

/-- An action, a guard or a check of a parser: an expression whose variables are the values and locations of symbols -/
theorem action_safe {P : Program} (h : P.check = true) {cx : Cx} (hcx : cx.types = P.types) (hH : HostOk P cx.host) {e : Expr} {Γ : Scope Ty}
    {ρ : Scope Val} {t : Ty} (ht : infer P Γ e = some t) (hρ : ScopeOk P.types ρ Γ) :
    Safe P (fun v => v.has P.types t = true) (eval cx (P.run cx) ρ e) :=
  eval_sound hcx hH (fun _ _ _ hF hv => run_safe h hcx hH hF hv) e ht hρ

end Pact
