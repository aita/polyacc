import Pact.Infer
/-!
# Or-patterns: `expand_or` in `src/elab/expr.rs`

Patterns as they are written, with alternatives `p | q` at any depth, and what they mean without
expanding them: the ways to match a value, one after the other. A guard is asked for each way, and the first
for which it holds is taken. Then the expansion into arms without alternatives, and that it is the same.

The bodies and guards are expressions whose own or-patterns are expanded already, as elaboration works from the inside out.
-/
namespace Pact

inductive SPat where
  | wild
  | var (x : String)
  | as (x : String) (p : SPat)
  | con (c : Con) (args : List SPat)
  /-- `p | q | ...` -/
  | or (alts : List SPat)
  deriving Repr, Inhabited

mutual
/-- The ways to match a value: for each, `ρ` with the variables of the pattern. An alternative that is further to the left comes
first, and the choice in an argument further to the left weighs more -/
def SPat.ways : SPat → Val → Scope Val → List (Scope Val)
  | .wild, _, ρ => [ρ]
  | .var x, v, ρ => [(x, v) :: ρ]
  | .as x p, v, ρ => p.ways v ((x, v) :: ρ)
  | .con c ps, .con d _ vs, ρ => if c = d then SPat.waysAll ps vs ρ else []
  | .con _ _, _, _ => []
  | .or ps, v, ρ => SPat.waysAny ps v ρ
/-- Of patterns side by side -/
def SPat.waysAll : List SPat → List Val → Scope Val → List (Scope Val)
  | [], [], ρ => [ρ]
  | p :: ps, v :: vs, ρ => (p.ways v ρ).flatMap (SPat.waysAll ps vs)
  | _, _, _ => []
/-- Of alternatives -/
def SPat.waysAny : List SPat → Val → Scope Val → List (Scope Val)
  | [], _, _ => []
  | p :: ps, v, ρ => p.ways v ρ ++ SPat.waysAny ps v ρ
end

/-- An arm as it is written -/
structure SArm where
  pat : SPat
  guard : Option Expr
  body : Expr

/-- Take the first way for which the guard holds, else go on with `rest` -/
def tryWays (cx : Cx) (K : Calls) (g : Option Expr) (b : Expr) (rest : M Val) : List (Scope Val) → M Val
  | [] => rest
  | ρ :: ρs => match g with
    | none => eval cx K ρ b
    | some g => do
      match ← eval cx K ρ g with
      | .con (.bool true) _ _ => eval cx K ρ b
      | .con (.bool false) _ _ => tryWays cx K (some g) b rest ρs
      | _ => M.stuck

/-- What a `match` does with the value `v` -/
def evalSArms (cx : Cx) (K : Calls) (ρ : Scope Val) (v : Val) : List SArm → M Val
  | [] => M.stuck
  | a :: arms => tryWays cx K a.guard a.body (evalSArms cx K ρ v arms) (a.pat.ways v ρ)

/-! ### The expansion -/

/-- Every choice of one element of each list, the first list varying slowest (`product`) -/
def product (parts : List (List α)) : List (List α) :=
  parts.foldl (fun out alts => out.flatMap fun pre => alts.map fun a => pre ++ [a]) [[]]

mutual
/-- The patterns without alternatives that a pattern stands for (`expand_or`) -/
def SPat.expand : SPat → List Pat
  | .wild => [.wild]
  | .var x => [.var x]
  | .as x p => p.expand.map (.as x)
  | .con c ps => (product (SPat.expandEach ps)).map (.con c)
  | .or ps => SPat.expandAny ps
def SPat.expandEach : List SPat → List (List Pat)
  | [] => []
  | p :: ps => p.expand :: SPat.expandEach ps
def SPat.expandAny : List SPat → List Pat
  | [] => []
  | p :: ps => p.expand ++ SPat.expandAny ps
end

/-- One arm for each pattern, with the same guard and body, before the arms `rest` -/
def armsOf (g : Option Expr) (b : Expr) (rest : Arms) : List Pat → Arms
  | [] => rest
  | p :: ps => match g with
    | none => .plain p b (armsOf g b rest ps)
    | some g => .guarded p g b (armsOf (some g) b rest ps)

def expandArms : List SArm → Arms
  | [] => .nil
  | a :: arms => armsOf a.guard a.body (expandArms arms) a.pat.expand

/-! ### They are the same -/

theorem foldl_product (parts : List (List α)) (out : List (List α)) :
    parts.foldl (fun out alts => out.flatMap fun pre => alts.map fun a => pre ++ [a]) out =
      out.flatMap fun pre => (product parts).map (pre ++ ·) := by
  induction parts generalizing out with
  | nil => simp [product]
  | cons alts parts ih =>
    unfold product
    simp only [List.foldl_cons]
    rw [ih, ih ([[]].flatMap _)]
    simp [List.flatMap_assoc, List.flatMap_map, List.map_flatMap, List.map_map, Function.comp_def]

theorem product_cons (alts : List α) (parts : List (List α)) :
    product (alts :: parts) = alts.flatMap fun a => (product parts).map (a :: ·) := by
  conv => lhs; unfold product
  simp only [List.foldl_cons]
  rw [foldl_product]
  simp [List.flatMap_map]

theorem filterMap_flatMap' {f : α → List β} {g : β → Option γ} (l : List α) : (l.flatMap f).filterMap g = l.flatMap fun a => (f a).filterMap g := by
  induction l with
  | nil => rfl
  | cons a l ih => simp [List.filterMap_append, ih]

/-- What a choice of the first pattern leaves for the others -/
theorem filterMap_cons (qs : List Pat) (rs : List (List Pat)) (v : Val) (vs : List Val) (ρ : Scope Val) :
    (qs.flatMap fun q => rs.map (q :: ·)).filterMap (Pat.bindAll · (v :: vs) ρ) =
      (qs.filterMap (·.bind v ρ)).flatMap fun ρ' => rs.filterMap (Pat.bindAll · vs ρ') := by
  induction qs with
  | nil => rfl
  | cons q qs ih =>
    simp only [List.flatMap_cons, List.filterMap_append, ih, List.filterMap_map, List.filterMap_cons]
    cases h : q.bind v ρ <;> simp [Function.comp_def, Pat.bindAll, h]

mutual
/-- **The expansion has the same ways to match, in the same order** -/
theorem expand_ways : (p : SPat) → (v : Val) → (ρ : Scope Val) → p.expand.filterMap (·.bind v ρ) = p.ways v ρ
  | .wild, _, _ => by simp [SPat.expand, SPat.ways, Pat.bind]
  | .var x, _, _ => by simp [SPat.expand, SPat.ways, Pat.bind]
  | .as x p, v, ρ => by
    simp only [SPat.expand, SPat.ways, List.filterMap_map, ← expand_ways p]
    rfl
  | .con c ps, .con d l vs, ρ => by
    simp only [SPat.expand, SPat.ways, List.filterMap_map, ← expandEach_ways ps]
    split <;> simp_all [Function.comp_def, Pat.bind]
  | .con c ps, .float _, ρ | .con c ps, .loc _, ρ | .con c ps, .mapNil, ρ | .con c ps, .mapCons _ _ _, ρ => by
    simp [SPat.expand, SPat.ways, List.filterMap_map, Function.comp_def, Pat.bind]
  | .or ps, v, ρ => by simpa only [SPat.expand, SPat.ways] using expandAny_ways ps v ρ
theorem expandEach_ways : (ps : List SPat) → (vs : List Val) → (ρ : Scope Val) →
    (product (SPat.expandEach ps)).filterMap (Pat.bindAll · vs ρ) = SPat.waysAll ps vs ρ
  | [], [], _ | [], _ :: _, _ => by simp [SPat.expandEach, product, SPat.waysAll, Pat.bindAll]
  | p :: ps, [], ρ => by
    simp only [SPat.expandEach, product_cons, SPat.waysAll, List.filterMap_eq_nil_iff, List.mem_flatMap, List.mem_map]
    rintro _ ⟨q, _, r, _, rfl⟩
    rfl
  | p :: ps, v :: vs, ρ => by
    simp only [SPat.expandEach, product_cons, SPat.waysAll, filterMap_cons, expand_ways p, expandEach_ways ps]
theorem expandAny_ways : (ps : List SPat) → (v : Val) → (ρ : Scope Val) →
    (SPat.expandAny ps).filterMap (·.bind v ρ) = SPat.waysAny ps v ρ
  | [], _, _ => by simp [SPat.expandAny, SPat.waysAny]
  | p :: ps, v, ρ => by simp only [SPat.expandAny, SPat.waysAny, List.filterMap_append, expand_ways p, expandAny_ways ps]
end

theorem evalArms_armsOf (cx : Cx) (K : Calls) (ρ : Scope Val) (v : Val) (g : Option Expr) (b : Expr) (rest : Arms) (ps : List Pat) :
    evalArms cx K ρ v (armsOf g b rest ps) = tryWays cx K g b (evalArms cx K ρ v rest) (ps.filterMap (·.bind v ρ)) := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    cases g <;> simp only [armsOf, evalArms, List.filterMap_cons] <;> cases h : p.bind v ρ <;> simp only [ih, tryWays]
    rfl

/-- **Or-patterns.** A `match` on its arms as written does what it does on the expanded ones: the same value or error, reports and states -/
theorem or_patterns (cx : Cx) (K : Calls) (ρ : Scope Val) (v : Val) (arms : List SArm) :
    evalSArms cx K ρ v arms = evalArms cx K ρ v (expandArms arms) := by
  induction arms with
  | nil => simp only [evalSArms, expandArms, evalArms]
  | cons a arms ih => rw [evalSArms, expandArms, evalArms_armsOf, expand_ways, ih]

/-! ### Types

Elaboration checks the guard and the body of an arm once, with the variables of the first alternative, and demands that the others bind
the same names with the same types (`same_binds`). That is enough for each expanded arm. -/

theorem look_append (bs Γ : Scope α) (x : String) : look (bs ++ Γ) x = (look bs x).or (look Γ x) := by
  induction bs with
  | nil => simp [look]
  | cons b bs ih => simp only [List.cons_append, look, ih]; split <;> rfl

theorem look_none {bs : Scope α} {x : String} : look bs x = none ↔ x ∉ bs.map (·.1) := by
  induction bs with
  | nil => simp [look]
  | cons b bs ih => simp only [look]; split <;> simp_all

theorem mem_of_look {bs : Scope α} {x : String} {a : α} (h : look bs x = some a) : (x, a) ∈ bs := by
  induction bs with
  | nil => simp [look] at h
  | cons b bs ih =>
    obtain ⟨y, c⟩ := b
    simp only [look] at h
    split at h
    · simp_all
    · exact List.mem_cons_of_mem _ (ih h)

theorem look_of_mem {bs : Scope α} {x : String} {a : α} (hd : (bs.map (·.1)).Nodup) (h : (x, a) ∈ bs) : look bs x = some a := by
  induction bs with
  | nil => simp at h
  | cons b bs ih =>
    simp only [List.map_cons, List.nodup_cons] at hd
    simp only [look]
    rcases List.mem_cons.1 h with h | h
    · subst h; simp
    · have : x ≠ b.1 := fun e => hd.1 (e ▸ List.mem_map.2 ⟨_, h, rfl⟩)
      simp [this, ih hd.2 h]

/-- `same_binds`: the same names, each with the same type, and no name twice -/
def SameBinds (as bs : Scope Ty) : Prop :=
  (as.map (·.1)).Nodup ∧ (∀ x, x ∈ as.map (·.1) ↔ x ∈ bs.map (·.1)) ∧ ∀ b ∈ bs, b ∈ as

theorem same_look {as bs : Scope Ty} (h : SameBinds as bs) (Γ : Scope Ty) (x : String) : look (as ++ Γ) x = look (bs ++ Γ) x := by
  simp only [look_append]
  cases hb : look bs x with
  | none => rw [look_none.2 fun hx => look_none.1 hb ((h.2.1 x).1 hx)]
  | some t => rw [look_of_mem h.1 (h.2.2 _ (mem_of_look hb))]

mutual
/-- What a pattern binds does not depend on the variables around it -/
theorem ctx_append {D : Decls} : (p : Pat) → {t : Ty} → {Γ Γ' : Scope Ty} → p.ctx D t Γ = some Γ' →
    ∃ bs, Γ' = bs ++ Γ ∧ ∀ Δ, p.ctx D t Δ = some (bs ++ Δ)
  | .wild, _, _, _, h => ⟨[], by simpa [Pat.ctx] using h.symm, by simp [Pat.ctx]⟩
  | .var x, t, _, _, h => ⟨[(x, t)], by simpa [Pat.ctx] using h.symm, by simp [Pat.ctx]⟩
  | .as x p, t, _, _, h => by
    simp only [Pat.ctx] at h ⊢
    obtain ⟨bs, rfl, h2⟩ := ctx_append p h
    exact ⟨bs ++ [(x, t)], by simp, fun Δ => by simp [h2]⟩
  | .con c ps, t, _, _, h => by
    simp only [Pat.ctx] at h ⊢
    split at h
    · exact ctxAll_append ps h
    · cases h
theorem ctxAll_append {D : Decls} : (ps : List Pat) → {ts : List Ty} → {Γ Γ' : Scope Ty} → Pat.ctxAll D ps ts Γ = some Γ' →
    ∃ bs, Γ' = bs ++ Γ ∧ ∀ Δ, Pat.ctxAll D ps ts Δ = some (bs ++ Δ)
  | [], [], _, _, h => ⟨[], by simpa [Pat.ctxAll] using h.symm, by simp [Pat.ctxAll]⟩
  | [], _ :: _, _, _, h | _ :: _, [], _, _, h => by simp [Pat.ctxAll] at h
  | p :: ps, t :: ts, _, _, h => by
    simp only [Pat.ctxAll] at h ⊢
    split at h
    · rename_i h1
      obtain ⟨as, rfl, ha⟩ := ctx_append p h1
      obtain ⟨bs, rfl, hb⟩ := ctxAll_append ps h
      exact ⟨bs ++ as, by simp, fun Δ => by simp [ha, hb]⟩
    · cases h
end

theorem ctx_look {D : Decls} (p : Pat) (t : Ty) {Γ Γ' : Scope Ty} (h : ∀ x, look Γ x = look Γ' x) :
    match p.ctx D t Γ, p.ctx D t Γ' with
    | some Δ, some Δ' => ∀ x, look Δ x = look Δ' x
    | none, none => True
    | _, _ => False := by
  cases h1 : p.ctx D t Γ with
  | some Δ =>
    obtain ⟨bs, rfl, h2⟩ := ctx_append p h1
    simp only [h2, look_append, h, implies_true]
  | none => cases h2 : p.ctx D t Γ' with
    | none => trivial
    | some Δ' => obtain ⟨bs, _, h3⟩ := ctx_append p h2; simp [h3] at h1

mutual
/-- The type of an expression depends on what the names mean, not on the order of the variables -/
theorem infer_look {P : Program} : (e : Expr) → {Γ Γ' : Scope Ty} → (∀ x, look Γ x = look Γ' x) → infer P Γ e = infer P Γ' e
  | .var x, _, _, h => by simp only [infer, h]
  | .float _, _, _, _ | .here, _, _, _ => by simp only [infer]
  | .con c t es, _, _, h => by simp only [infer, inferAll_look es h]
  | .prim o es, _, _, h => by simp only [infer, inferAll_look es h]
  | .call f es, _, _, h => by simp only [infer, inferAll_look es h]
  | .extern f es, _, _, h => by simp only [infer, inferAll_look es h]
  | .op _ f es, _, _, h => by simp only [infer, inferAll_look es h]
  | .ite c a b, _, _, h => by simp only [infer, infer_look c h, infer_look a h, infer_look b h]
  | .mtch t s arms, _, _, h => by simp only [infer, infer_look s h, checkArms_look arms h]
  | .fail t m l, _, _, h => by simp only [infer, infer_look m h, infer_look l h]
  | .report _ d m l, _, _, h => by simp only [infer, infer_look d h, infer_look m h, infer_look l h]
theorem inferAll_look {P : Program} : (es : Exprs) → {Γ Γ' : Scope Ty} → (∀ x, look Γ x = look Γ' x) → inferAll P Γ es = inferAll P Γ' es
  | .nil, _, _, _ => by simp only [inferAll]
  | .cons e es, _, _, h => by simp only [inferAll, infer_look e h, inferAll_look es h]
theorem checkArms_look {P : Program} : (arms : Arms) → {Γ Γ' : Scope Ty} → {u t : Ty} → (∀ x, look Γ x = look Γ' x) →
    checkArms P Γ u t arms = checkArms P Γ' u t arms
  | .nil, _, _, _, _, _ => by simp only [checkArms]
  | .plain p e rest, Γ, Γ', u, t, h => by
    have := ctx_look (D := P.types) p u h
    simp only [checkArms, checkArms_look rest h]
    split at this <;> simp_all
    rw [infer_look e this]
  | .guarded p g e rest, Γ, Γ', u, t, h => by
    have := ctx_look (D := P.types) p u h
    simp only [checkArms, checkArms_look rest h]
    split at this <;> simp_all
    rw [infer_look e this, infer_look g this]
end

/-- What elaboration demands of an arm for values of type `u`: the variables of the first alternative type the guard and the body,
and the other alternatives bind the same -/
def SArm.Typed (P : Program) (Γ : Scope Ty) (u t : Ty) (a : SArm) : Prop :=
  ∃ as, (∀ g, a.guard = some g → infer P (as ++ Γ) g = some .bool) ∧ infer P (as ++ Γ) a.body = some t ∧
    ∀ p ∈ a.pat.expand, ∃ bs, p.ctx P.types u [] = some bs ∧ SameBinds as bs

/-- **Checking the body once is enough**: all expanded arms are well typed -/
theorem or_typed {P : Program} {Γ : Scope Ty} {u t : Ty} {arms : List SArm} (h : ∀ a ∈ arms, a.Typed P Γ u t) :
    checkArms P Γ u t (expandArms arms) = true := by
  induction arms with
  | nil => simp only [expandArms, checkArms]
  | cons a arms ih =>
    have ih := ih fun b hb => h b (List.mem_cons_of_mem _ hb)
    obtain ⟨as, hg, hb, hp⟩ := h a List.mem_cons_self
    simp only [expandArms]
    generalize a.pat.expand = ps at hp
    induction ps with
    | nil => simpa only [armsOf] using ih
    | cons p ps ihp =>
      have ihp := ihp fun q hq => hp q (List.mem_cons_of_mem _ hq)
      obtain ⟨bs, hc, hs⟩ := hp p List.mem_cons_self
      obtain ⟨cs, h1, h2⟩ := ctx_append p hc
      simp only [List.append_nil] at h1
      subst h1
      cases hga : a.guard with
      | none =>
        simp only [hga] at ihp
        simp [armsOf, checkArms, h2, ← infer_look a.body (same_look hs Γ), hb, ihp]
      | some g =>
        simp only [hga] at ihp
        simp [armsOf, checkArms, h2, ← infer_look a.body (same_look hs Γ), ← infer_look g (same_look hs Γ), hb, hg g hga, ihp]

end Pact
