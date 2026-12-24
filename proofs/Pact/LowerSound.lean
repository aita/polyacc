import Pact.Lower
import Pact.Total
/-!
# The lowering keeps what code does
-/
namespace Pact

/-! ### Refinement: whatever the first does, but for being stuck, the second does too -/

/-- From any states: the first is stuck, or both do the same -/
def Ref (m m' : M α) : Prop := ∀ s, (m s).res = .stuck ∨ m' s = m s

theorem Ref.rfl {m : M α} : Ref m m := fun _ => .inr (Eq.refl _)
theorem Ref.of_eq {m m' : M α} (h : m = m') : Ref m m' := h ▸ Ref.rfl

theorem Ref.trans {a b c : M α} (h : Ref a b) (h' : Ref b c) : Ref a c := fun s => by
  rcases h s with h | h
  · exact .inl h
  · rcases h' s with h' | h'
    · exact .inl (h ▸ h')
    · exact .inr (h'.trans h)

theorem Ref.stuck {m : M α} : Ref M.stuck m := fun _ => .inl (Eq.refl _)

theorem bind_stuck_res {m : M α} {f : α → M β} {s : List Val} (h : (m s).res = .stuck) : (M.bind m f s).res = .stuck := by
  simp only [M.bind]
  rcases hm : m s with ⟨w, _ | _ | _⟩ <;> simp_all

theorem Ref.bind {m m' : M α} {f f' : α → M β} (h : Ref m m') (hf : ∀ a, Ref (f a) (f' a)) : Ref (M.bind m f) (M.bind m' f') := by
  intro s
  rcases h s with h | h
  · exact .inl (bind_stuck_res h)
  · simp only [M.bind, h]
    rcases m s with ⟨w, ⟨a, s'⟩ | _ | _⟩
    · rcases hf a s' with h | h
      · exact .inl h
      · exact .inr (by simp only [h])
    · exact .inr (Eq.refl _)
    · exact .inl (Eq.refl _)

/-! ### Variables -/

/-- Every variable of the first has the same value in the second -/
def Ext (ρ ρ' : Vars) : Prop := ∀ x v, get ρ x = some v → get ρ' x = some v
/-- The numbers from n on are free -/
def Lev (n : Nat) (ρ : Vars) : Prop := ∀ x v, get ρ x = some v → x < n

theorem Ext.rfl {ρ : Vars} : Ext ρ ρ := fun _ _ h => h
theorem Ext.trans {a b c : Vars} (h : Ext a b) (h' : Ext b c) : Ext a c := fun x v hx => h' x v (h x v hx)

theorem ext_cons {n : Nat} {ρ : Vars} (h : Lev n ρ) (v : Val) : Ext ρ ((n, v) :: ρ) := by
  intro x w hx
  have := h x w hx
  simp only [get, hx]
  split
  · omega
  · rfl

theorem lev_cons {n m : Nat} {ρ : Vars} (h : Lev n ρ) (hm : n ≤ m) (v : Val) : Lev (m + 1) ((m, v) :: ρ) := by
  intro x w hx
  simp only [get] at hx
  split at hx
  · omega
  · have := h x w hx; omega

theorem Lev.mono {n m : Nat} {ρ : Vars} (h : Lev n ρ) (hm : n ≤ m) : Lev m ρ := fun x v hx => Nat.lt_of_lt_of_le (h x v hx) hm

theorem val_ext {F : Frame} {ρ ρ' : Vars} (h : Ext ρ ρ') {a : Atom} {v : Val} (ha : a.val F ρ = some v) : a.val F ρ' = some v := by
  cases a <;> simp only [Atom.val] at ha ⊢
  · exact h _ _ ha
  · exact ha
  · exact ha
  · exact ha

theorem vals_ext {F : Frame} {ρ ρ' : Vars} (h : Ext ρ ρ') : {as : List Atom} → {vs : List Val} → atomVals F ρ as = some vs → atomVals F ρ' as = some vs
  | [], _, ha => ha
  | a :: as, vs, ha => by
    simp only [atomVals] at ha ⊢
    split at ha
    · rename_i h1 h2; rw [val_ext h h1, vals_ext h h2]; exact ha
    · cases ha

/-- Each name stands for an operand with its value -/
def Env (F : Frame) (σ : Scope Atom) (ρs : Scope Val) (ρ : Vars) : Prop :=
  ∀ x v, look ρs x = some v → ∃ a, look σ x = some a ∧ a.val F ρ = some v

theorem Env.ext {F : Frame} {σ : Scope Atom} {ρs : Scope Val} {ρ ρ' : Vars} (h : Env F σ ρs ρ) (he : Ext ρ ρ') : Env F σ ρs ρ' := fun x v hx =>
  let ⟨a, h1, h2⟩ := h x v hx
  ⟨a, h1, val_ext he h2⟩

theorem Env.cons {F : Frame} {σ : Scope Atom} {ρs : Scope Val} {ρ : Vars} (h : Env F σ ρs ρ) {a : Atom} {v : Val} (ha : a.val F ρ = some v)
    (x : String) : Env F ((x, a) :: σ) ((x, v) :: ρs) ρ := by
  intro y w hy
  simp only [look] at hy ⊢
  split at hy
  · cases hy; exact ⟨a, by simp [*], ha⟩
  · simpa [*] using h y w hy

/-! ### Patterns -/

mutual
/-- A pattern with new variables matches what the pattern matches, and gives the names the same values -/
theorem pat_low {F : Frame} : (p : Pat) → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → {n : Nat} → (v : Val) → Env F σ ρs ρ → Lev n ρ →
    match p.bind v ρs with
    | some ρs' => ∃ ρ', (p.low σ n).1.bindVal v ρ = some ρ' ∧ Ext ρ ρ' ∧ Lev (p.low σ n).2.2 ρ' ∧ Env F (p.low σ n).2.1 ρs' ρ'
    | none => (p.low σ n).1.bindVal v ρ = none
  | .wild, _, _, ρ, _, _, he, hl => ⟨ρ, by simp [Pat.low, IPat.bindVal], .rfl, hl, he⟩
  | .var x, _, _, ρ, n, v, he, hl => by
    simp only [Pat.bind, Pat.low, IPat.bindVal]
    exact ⟨_, rfl, ext_cons hl v, lev_cons hl (Nat.le_refl _) v, (he.ext (ext_cons hl v)).cons (by simp [Atom.val, get]) x⟩
  | .as x p, σ, ρs, ρ, n, v, he, hl => by
    simp only [Pat.bind, Pat.low, IPat.bindVal]
    have := pat_low p v ((he.ext (ext_cons hl v)).cons (a := .var n) (v := v) (by simp [Atom.val, get]) x) (lev_cons hl (Nat.le_refl _) v)
    cases h : p.bind v ((x, v) :: ρs) with
    | some ρs' =>
      simp only [h] at this ⊢
      obtain ⟨ρ', h1, h2, h3⟩ := this
      exact ⟨ρ', h1, (ext_cons hl v).trans h2, h3⟩
    | none => simpa only [h] using this
  | .con c ps, σ, ρs, ρ, n, .con d l vs, he, hl => by
    simp only [Pat.bind, Pat.low, IPat.bindVal]
    by_cases hc : c = d
    · simpa only [hc, ite_true] using pats_low ps vs he hl
    · simp only [hc, ite_false]
  | .con c ps, σ, _, _, n, .float _, _, _ | .con c ps, σ, _, _, n, .loc _, _, _
  | .con c ps, σ, _, _, n, .mapNil, _, _ | .con c ps, σ, _, _, n, .mapCons _ _ _, _, _ => by simp only [Pat.bind, Pat.low, IPat.bindVal]
theorem pats_low {F : Frame} : (ps : List Pat) → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → {n : Nat} → (vs : List Val) → Env F σ ρs ρ → Lev n ρ →
    match Pat.bindAll ps vs ρs with
    | some ρs' => ∃ ρ', IPat.bindVals (Pat.lowAll ps σ n).1 vs ρ = some ρ' ∧ Ext ρ ρ' ∧ Lev (Pat.lowAll ps σ n).2.2 ρ' ∧ Env F (Pat.lowAll ps σ n).2.1 ρs' ρ'
    | none => IPat.bindVals (Pat.lowAll ps σ n).1 vs ρ = none
  | [], _, _, ρ, _, [], he, hl => ⟨ρ, by simp [Pat.lowAll, IPat.bindVals], .rfl, hl, he⟩
  | [], _, _, _, _, _ :: _, _, _ => by simp only [Pat.bindAll, Pat.lowAll, IPat.bindVals]
  | _ :: _, _, _, _, _, [], _, _ => by simp only [Pat.bindAll, Pat.lowAll, IPat.bindVals]
  | p :: ps, σ, ρs, ρ, n, v :: vs, he, hl => by
    simp only [Pat.bindAll, Pat.lowAll, IPat.bindVals]
    have h1 := pat_low p v he hl
    cases h : p.bind v ρs with
    | none => simp only [h] at h1; simp only [h1]
    | some ρ₁ =>
      simp only [h] at h1
      obtain ⟨ρ', e1, x1, l1, n1⟩ := h1
      simp only [e1]
      have h2 := pats_low ps vs n1 l1
      cases h' : Pat.bindAll ps vs ρ₁ with
      | some ρs' =>
        simp only [h'] at h2 ⊢
        obtain ⟨ρ'', e2, x2, r⟩ := h2
        exact ⟨ρ'', e2, x1.trans x2, r⟩
      | none => simpa only [h'] using h2
end

/-- For an operand with the value v -/
theorem on_low {F : Frame} {a : Atom} : (p : Pat) → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → {n : Nat} → (v : Val) → a.val F ρ = some v →
    Env F σ ρs ρ → Lev n ρ →
    match p.bind v ρs with
    | some ρs' => ∃ ρ', (p.lowOn a σ n).1.bindVal v ρ = some ρ' ∧ Ext ρ ρ' ∧ Lev (p.lowOn a σ n).2.2 ρ' ∧ Env F (p.lowOn a σ n).2.1 ρs' ρ'
    | none => (p.lowOn a σ n).1.bindVal v ρ = none
  | .wild, _, _, _, _, v, _, he, hl => pat_low .wild v he hl
  | .con c ps, _, _, _, _, v, _, he, hl => by simpa only [Pat.lowOn] using pat_low (.con c ps) v he hl
  | .var x, _, _, ρ, _, v, ha, he, hl => by
    simp only [Pat.bind, Pat.lowOn, IPat.bindVal]
    exact ⟨ρ, rfl, .rfl, hl, he.cons ha x⟩
  | .as x p, _, _, _, _, v, ha, he, hl => by simpa only [Pat.bind, Pat.lowOn] using on_low p v ha (he.cons ha x) hl

/-! ### Statements -/

def runs (F : Frame) (K : CallsAt) : List Stmt → Vars → M Vars
  | [], ρ => M.pure ρ
  | s :: ss, ρ => M.bind (s.run F K ρ) (runs F K ss)

theorem runs_append (F : Frame) (K : CallsAt) (ss ts : List Stmt) (ρ : Vars) : runs F K (ss ++ ts) ρ = M.bind (runs F K ss ρ) (runs F K ts) := by
  induction ss generalizing ρ with
  | nil => simp only [List.nil_append, runs, M.pure_bind]
  | cons s ss ih => simp only [List.cons_append, runs, M.bind_assoc]; congr; funext ρ'; exact ih ρ'

theorem pre_run (F : Frame) (K : CallsAt) (ss : List Stmt) (b : Block) (ρ : Vars) : (pre ss b).run F K ρ = M.bind (runs F K ss ρ) fun ρ' => b.run F K ρ' := by
  induction ss generalizing ρ with
  | nil => simp only [pre, runs, M.pure_bind]
  | cons s ss ih => simp only [pre, Block.run, runs, M.bind_assoc]; congr; funext ρ'; exact ih ρ'

theorem row_low {F : Frame} {K : CallsAt} : (ps : List Pat) → {as : List Atom} → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → {n : Nat} →
    {vs : List Val} → atomVals F ρ as = some vs → Env F σ ρs ρ → Lev n ρ →
    match Pat.bindAll ps vs ρs with
    | some ρs' => ∃ ρ', IPat.bindVals (rowLow ps as σ n).1 vs ρ = some ρ' ∧ Ext ρ ρ' ∧ Lev (rowLow ps as σ n).2.2 ρ' ∧
        Env F (rowLow ps as σ n).2.1 ρs' ρ' ∧ runs F K (unpacks (rowLow ps as σ n).1 as) ρ = M.pure ρ'
    | none => IPat.bindVals (rowLow ps as σ n).1 vs ρ = none
  | [], [], _, _, ρ, _, vs, ha, he, hl => by
    cases ha
    exact ⟨ρ, by simp [rowLow, IPat.bindVals], .rfl, hl, he, rfl⟩
  | [], a :: as, _, _, _, _, vs, ha, _, _ => by
    simp only [atomVals] at ha
    split at ha <;> cases ha
    simp only [Pat.bindAll, rowLow, IPat.bindVals]
  | p :: ps, [], _, _, _, _, vs, ha, _, _ => by
    cases ha
    simp only [Pat.bindAll, rowLow, IPat.bindVals]
  | p :: ps, a :: as, σ, ρs, ρ, n, vs, ha, he, hl => by
    simp only [atomVals] at ha
    split at ha <;> cases ha
    rename_i v vs hv hvs
    simp only [Pat.bindAll, rowLow, IPat.bindVals]
    have h1 := on_low p v hv he hl
    cases h : p.bind v ρs with
    | none => simp only [h] at h1; simp only [h1]
    | some ρ₁ =>
      simp only [h] at h1
      obtain ⟨ρ', e1, x1, l1, n1⟩ := h1
      simp only [e1]
      have h2 := row_low (K := K) ps (vals_ext x1 hvs) n1 l1
      cases h' : Pat.bindAll ps vs ρ₁ with
      | some ρs' =>
        simp only [h'] at h2 ⊢
        obtain ⟨ρ'', e2, x2, l2, n2, r⟩ := h2
        refine ⟨ρ'', e2, x1.trans x2, l2, n2, ?_⟩
        generalize (p.lowOn a σ n).1 = q at e1 ⊢
        cases q with
        | any => cases e1; simpa only [unpacks] using r
        | bind x q => simp only [unpacks, runs, Stmt.run, need, hv, e1, M.pure_bind, r]
        | con c qs => simp only [unpacks, runs, Stmt.run, need, hv, e1, M.pure_bind, r]
      | none => simpa only [h'] using h2

/-! ### What code is to do -/

/-- The code computes what the source S does: with `R`, the operands stand for the value -/
def Sim (F : Frame) (K : CallsAt) (R : Vars → α → β → Prop) (ρ : Vars) (out : Made α) (S : M β) : Prop :=
  match out.res with
  | .go a => ∀ (γ : Type) (k : β → M γ) (κ : Vars → M γ), (∀ ρ' b, Ext ρ ρ' → Lev out.next ρ' → R ρ' a b → Ref (k b) (κ ρ')) →
      Ref (M.bind S k) (M.bind (runs F K out.stmts ρ) κ)
  | .stop e => ∀ (γ : Type) (k : β → M γ) (κ : Exit → M γ), Ref (M.bind S k) (M.bind (M.bind (runs F K out.stmts ρ) fun ρ' => e.run F K ρ') κ)

/-- The same for code with an end, whose exit `res` makes a value of: after the statements, the end does what is left (T) of the source -/
def Fin (F : Frame) (K : CallsAt) (res : Exit → M β) (ρ : Vars) (out : Made End) (S : M β) : Prop :=
  match out.res with
  | .go e => ∀ (γ : Type) (k : β → M γ) (κ : Vars → M γ),
      (∀ ρ' T, Ext ρ ρ' → Lev out.next ρ' → Ref T (M.bind (e.run F K ρ') res) → Ref (M.bind T k) (κ ρ')) →
      Ref (M.bind S k) (M.bind (runs F K out.stmts ρ) κ)
  | .stop e => ∀ (γ : Type) (k : β → M γ) (κ : Exit → M γ), Ref (M.bind S k) (M.bind (M.bind (runs F K out.stmts ρ) fun ρ' => e.run F K ρ') κ)

def RA (F : Frame) (ρ : Vars) (a : Atom) (v : Val) : Prop := a.val F ρ = some v
def RAs (F : Frame) (ρ : Vars) (as : List Atom) (vs : List Val) : Prop := atomVals F ρ as = some vs

section
variable {F : Frame} {K : CallsAt} {ρ : Vars}

theorem sim_fin {R : Vars → α → β → Prop} {res : Exit → M δ} {m : Low α} {f : α → Low End} {n : Nat} {S : M β} {T : β → M δ}
    (hm : Sim F K R ρ (m n) S)
    (hf : ∀ a ρ' b, (m n).res = .go a → Ext ρ ρ' → Lev (m n).next ρ' → R ρ' a b → Fin F K res ρ' (f a (m n).next) (T b)) :
    Fin F K res ρ (m.bind f n) (M.bind S T) := by
  unfold Sim at hm
  unfold Low.bind
  cases hr : (m n).res with
  | stop e =>
    simp only [hr] at hm ⊢
    intro γ k κ
    rw [M.bind_assoc]
    exact hm _ _ κ
  | go a =>
    simp only [hr] at hm ⊢
    unfold Fin at hf ⊢
    split <;> rename_i he <;> intro γ k κ
    · intro hκ
      rw [M.bind_assoc, runs_append, M.bind_assoc]
      refine hm _ _ _ fun ρ' b x l r => ?_
      have := hf a ρ' b hr x l r
      simp only at he
      rw [he] at this
      exact this _ k κ fun ρ'' T' x' => hκ ρ'' T' (x.trans x')
    · rw [M.bind_assoc, runs_append, M.bind_assoc, M.bind_assoc]
      refine hm _ _ _ fun ρ' b x l r => ?_
      have := hf a ρ' b hr x l r
      simp only at he
      rw [he] at this
      have := this _ k κ
      rwa [M.bind_assoc] at this

theorem sim_sim {R : Vars → α → β → Prop} {R' : Vars → α' → δ → Prop} {m : Low α} {f : α → Low α'} {n : Nat} {S : M β} {T : β → M δ}
    (hm : Sim F K R ρ (m n) S)
    (hf : ∀ a ρ' b, (m n).res = .go a → Ext ρ ρ' → Lev (m n).next ρ' → R ρ' a b → Sim F K R' ρ' (f a (m n).next) (T b)) :
    Sim F K R' ρ (m.bind f n) (M.bind S T) := by
  unfold Sim at hm
  unfold Low.bind
  cases hr : (m n).res with
  | stop e =>
    simp only [hr] at hm ⊢
    intro γ k κ
    rw [M.bind_assoc]
    exact hm _ _ κ
  | go a =>
    simp only [hr] at hm ⊢
    unfold Sim at hf ⊢
    split <;> rename_i he <;> intro γ k κ
    · intro hκ
      rw [M.bind_assoc, runs_append, M.bind_assoc]
      refine hm _ _ _ fun ρ' b x l r => ?_
      have := hf a ρ' b hr x l r
      simp only at he
      rw [he] at this
      exact this _ k κ fun ρ'' b' x' => hκ ρ'' b' (x.trans x')
    · rw [M.bind_assoc, runs_append, M.bind_assoc, M.bind_assoc]
      refine hm _ _ _ fun ρ' b x l r => ?_
      have := hf a ρ' b hr x l r
      simp only at he
      rw [he] at this
      have := this _ k κ
      rwa [M.bind_assoc] at this

theorem sim_pure {R : Vars → α → β → Prop} {n : Nat} {a : α} {b : β} (hl : Lev n ρ) (h : R ρ a b) : Sim F K R ρ (Low.pure a n) (M.pure b) := by
  intro γ k κ hκ
  simp only [Low.pure, runs, M.pure_bind]
  exact hκ ρ b .rfl hl h

/-- An end that does it all -/
theorem fin_end {res : Exit → M β} {n : Nat} {e : End} {S : M β} (hl : Lev n ρ) (h : Ref S (M.bind (e.run F K ρ) res)) :
    Fin F K res ρ (Low.pure e n) S := by
  intro γ k κ hκ
  simp only [Low.pure, runs, M.pure_bind]
  exact hκ ρ S .rfl hl h

theorem fin_ret {res : Exit → M β} {n : Nat} {a : Atom} {v : Val} {b : β} (hl : Lev n ρ) (ha : a.val F ρ = some v) (hr : res (.yield [v]) = M.pure b) :
    Fin F K res ρ (ret a n) (M.pure b) :=
  fin_end hl (.of_eq (by simp only [End.run, atomVals, ha, need, M.pure_bind, hr]))

theorem sim_ref {R : Vars → α → β → Prop} {out : Made α} {S S' : M β} (hr : Ref S S') (h : Sim F K R ρ out S') : Sim F K R ρ out S := by
  unfold Sim at h ⊢
  split <;> rename_i he <;> simp only [he] at h <;> intro γ k κ
  · exact fun hκ => (hr.bind fun _ => .rfl).trans (h _ k κ hκ)
  · exact (hr.bind fun _ => .rfl).trans (h _ k κ)

theorem fin_ref {res : Exit → M β} {out : Made End} {S S' : M β} (hr : Ref S S') (h : Fin F K res ρ out S') : Fin F K res ρ out S := by
  unfold Fin at h ⊢
  split <;> rename_i he <;> simp only [he] at h <;> intro γ k κ
  · exact fun hκ => (hr.bind fun _ => .rfl).trans (h _ k κ hκ)
  · exact (hr.bind fun _ => .rfl).trans (h _ k κ)

theorem fin_stuck {res : Exit → M β} {out : Made End} : Fin F K res ρ out M.stuck := by
  unfold Fin
  split <;> intro γ k κ
  · exact fun _ => by rw [M.stuck_bind]; exact .stuck
  · rw [M.stuck_bind]; exact .stuck

theorem sim_emit {n : Nat} {op : Op} {S : M Val} (hl : Lev n ρ) (h : Ref S (op.run F K ρ)) : Sim F K (RA F) ρ (emit op n) S := by
  intro γ k κ hκ
  simp only [emit, runs, Stmt.run, M.bind_assoc, M.pure_bind]
  exact h.bind fun v => hκ _ v (ext_cons hl v) (lev_cons hl (Nat.le_refl _) v) (by simp [RA, Atom.val, get])

/-- The block does what the source does -/
theorem fin_block {res : Exit → M β} {out : Made End} {S : M β} (h : Fin F K res ρ out S) : Ref S (M.bind (out.block.run F K ρ) res) := by
  unfold Fin at h
  unfold Made.block
  rw [pre_run, ← M.bind_pure S]
  split at h <;> rename_i he <;> simp only [he, Block.run]
  · rw [M.bind_assoc]
    exact h _ M.pure _ fun ρ' T _ _ hT => by rwa [M.bind_pure]
  · exact h _ M.pure res

/-! ### The value of code: `inner` -/

/-- What an inner block yields is the value; it does not jump -/
def value : Exit → M Val := finish (fun _ => M.stuck) []

theorem value_yield (v : Val) : value (.yield [v]) = M.pure v := rfl

def NoYield (m : M Exit) : Prop := ∀ s vs s', (m s).res ≠ .ok (.yield vs, s')

theorem ny_stuck : NoYield M.stuck := fun _ _ _ => by simp [M.stuck]
theorem ny_fail (e : Err) (l : Loc) : NoYield (M.fail e l) := fun _ _ _ => by simp [M.fail]
theorem ny_bind {m : M α} {f : α → M Exit} (h : ∀ a, NoYield (f a)) : NoYield (M.bind m f) := fun _ vs s' hr =>
  let ⟨a, s₁, _, h2⟩ := bind_ok_inv hr
  h a s₁ vs s' h2

mutual
theorem no_yield_block : (b : Block) → b.yields = false → ∀ ρ, NoYield (b.run F K ρ)
  | .done e, h, ρ => by simp only [Block.run]; exact no_yield e (by simpa [Block.yields] using h) ρ
  | .step t b, h, ρ => by simp only [Block.run]; exact ny_bind fun ρ' => no_yield_block b (by simpa [Block.yields] using h) ρ'
theorem no_yield : (e : End) → e.yields = false → ∀ ρ, NoYield (e.run F K ρ)
  | .yield _, h, _ => by simp [End.yields] at h
  | .again as, _, ρ => by
    simp only [End.run, need]
    split
    · intro s vs s'; simp [M.pure]
    · exact ny_stuck
  | .fail m a, _, ρ => by
    simp only [End.run, needLoc]
    split
    · split
      · exact ny_fail _ _
      · exact ny_stuck
    · exact ny_stuck
  | .ite c a b, h, ρ => by
    simp only [End.yields, Bool.or_eq_false_iff] at h
    simp only [End.run]
    split
    · exact no_yield_block a h.1 ρ
    · exact no_yield_block b h.2 ρ
    · exact ny_stuck
  | .mtch on arms, h, ρ => by
    simp only [End.run, need]
    split
    · exact no_yield_arms arms (by simpa [End.yields] using h) ρ _
    · exact ny_stuck
theorem no_yield_arms : (arms : IArms) → arms.yields = false → ∀ ρ us, NoYield (arms.run F K ρ us)
  | .nil, _, _, _ => by simp only [IArms.run]; exact ny_stuck
  | .plain alts b rest, h, ρ, us => by
    simp only [IArms.yields, Bool.or_eq_false_iff] at h
    simp only [IArms.run]
    split
    · exact no_yield_block b h.1 _
    · exact no_yield_arms rest h.2 ρ us
  | .guarded alts g b rest, h, ρ, us => by
    simp only [IArms.yields, Bool.or_eq_false_iff] at h
    simp only [IArms.run]
    split
    · refine ny_bind fun r => ?_
      split
      · exact no_yield_block b h.1 _
      · exact no_yield_arms rest h.2 ρ us
      · exact ny_stuck
    · exact no_yield_arms rest h.2 ρ us
end

/-- What does not yield never comes to a value -/
theorem never {e : End} (h : e.yields = false) {T : M Val} (hT : Ref T (M.bind (e.run F K ρ) value)) {γ : Type} (k : Val → M γ) (κ : Exit → M γ) :
    Ref (M.bind T k) (M.bind (e.run F K ρ) κ) := by
  intro s
  rcases hT s with hT | hT
  · exact .inl (bind_stuck_res hT)
  · simp only [M.bind] at hT ⊢
    have hn := no_yield (F := F) (K := K) e h ρ s
    rcases hr : e.run F K ρ s with ⟨w, ⟨r, s'⟩ | _ | _⟩ <;> simp only [hr] at hT hn ⊢
    · cases r with
      | yield vs => exact absurd rfl (hn vs s')
      | again as => simp only [value, finish, M.stuck] at hT; simp [← hT]
    · simp [← hT]
    · simp [← hT]

theorem inner_ok {m : Low End} {n : Nat} {S : M Val} (h : Fin F K value ρ (m n) S) : Sim F K (RA F) ρ (inner m n) S := by
  unfold Fin at h
  unfold inner
  -- The end is a branch
  have branch : ∀ e, (m n).res = .go e → Sim F K (RA F) ρ (if e.yields then ⟨(m n).stmts ++ [.join (m n).next e], .go (.var (m n).next), (m n).next + 1⟩
      else ⟨(m n).stmts, .stop e, (m n).next⟩ : Made Atom) S := by
    intro e hr
    simp only [hr] at h
    cases hy : e.yields with
    | true =>
      simp only [ite_true]
      intro γ k κ hκ
      simp only [runs_append, M.bind_assoc]
      refine h _ k _ fun ρ' T x l hT => ?_
      have : ∀ g : Vars → M γ, M.bind (runs F K [.join (m n).next e] ρ') g =
          M.bind (M.bind (e.run F K ρ') value) fun v => g (((m n).next, v) :: ρ') := by
        intro g
        simp only [runs, Stmt.run, M.bind_assoc]
        congr; funext r
        rcases r with (_ | ⟨v, _ | ⟨_, _⟩⟩) | as <;> simp only [value, finish, M.stuck_bind, M.pure_bind]
      rw [this]
      exact hT.bind fun v => hκ _ v (x.trans (ext_cons l v)) (lev_cons l (Nat.le_refl _) v) (by simp [RA, Atom.val, get])
    | false =>
      simp only [Bool.false_eq_true, ite_false]
      intro γ k κ
      rw [M.bind_assoc]
      exact h _ k _ fun ρ' T _ _ hT => never hy hT k κ
  split
  · rename_i e hr; simp only [hr] at h; intro γ k κ; exact h _ k κ
  · rename_i a hr
    simp only [hr] at h
    intro γ k κ hκ
    refine h _ k κ fun ρ' T x l hT => ?_
    simp only [End.run, atomVals] at hT
    cases ha : a.val F ρ' with
    | none => simp only [ha, need, M.stuck_bind] at hT
              intro s; rcases hT s with hT | hT
              · exact .inl (bind_stuck_res hT)
              · exact .inl (bind_stuck_res (by rw [← hT]; rfl))
    | some v =>
      simp only [ha, need, M.pure_bind, value_yield] at hT
      have : Ref (M.bind T k) (M.bind (M.pure v) k) := hT.bind fun _ => .rfl
      rw [M.pure_bind] at this
      exact this.trans (hκ ρ' v x l ha)
  · rename_i e _ hr; exact branch e hr
end

/-! ### Operations -/

theorem ref_ret {S : M Val} : S = M.bind S M.pure := (M.bind_pure S).symm

section
variable {F : Frame} {K : CallsAt} {ρ : Vars}

theorem fin_of_sim {res : Exit → M Val} (hr : ∀ v, res (.yield [v]) = M.pure v) {m : Low Atom} {n : Nat} {S : M Val} (h : Sim F K (RA F) ρ (m n) S) :
    Fin F K res ρ (m.bind ret n) S := by
  rw [ref_ret (S := S)]
  exact sim_fin h fun a ρ' v _ _ l ha => fin_ret l ha (hr v)

theorem fin_prefix {res : Exit → M β} {ss : List Stmt} {ρ' : Vars} (hs : runs F K ss ρ = M.pure ρ') (x : Ext ρ ρ') {b : Made End} {S : M β}
    (h : Fin F K res ρ' b S) : Fin F K res ρ ⟨ss ++ b.stmts, b.res, b.next⟩ S := by
  unfold Fin at h ⊢
  split <;> rename_i he <;> simp only at he <;> simp only [he] at h <;> intro γ k κ
  · intro hκ
    simp only [runs_append, hs, M.pure_bind]
    exact h _ k κ fun ρ'' T x' => hκ ρ'' T (x.trans x')
  · simp only [runs_append, hs, M.pure_bind]
    exact h _ k κ

theorem prim_low {at_ : Atom} {l : Loc} (hl : at_.val F ρ = some (.loc l)) {n : Nat} (hn : Lev n ρ) (o : Prim) {as : List Atom} {vs : List Val}
    (ha : atomVals F ρ as = some vs) : Sim F K (RA F) ρ (primLow at_ o as n) (M.ofRes (primEval (F.cx l) o vs)) := by
  unfold primLow
  split
  · rename_i a
    simp only [atomVals] at ha
    split at ha <;> cases ha
    rename_i h1 h2; cases h2
    exact sim_pure hn h1
  · cases ha; exact sim_pure hn rfl
  · cases ha; exact sim_pure hn rfl
  · cases ha; exact sim_pure hn rfl
  · exact sim_emit hn (.of_eq (by simp only [Op.run, ha, need, Head.run, needLoc, hl]))

theorem perform_low {at_ : Atom} {l : Loc} (hl : at_.val F ρ = some (.loc l)) {n : Nat} (hn : Lev n ρ) {Ks : Calls} (hK : ∀ f vs, Ref (Ks f vs) (K l f vs))
    {h f : Nat} {as : List Atom} {vs : List Val} (ha : atomVals F ρ as = some vs) :
    Sim F K (RA F) ρ (performLow at_ h f as n) (perform Ks h f vs) := by
  unfold performLow perform
  refine sim_sim (sim_emit hn (.of_eq (by simp only [Op.run, atomVals, need, Head.run]))) fun s ρ₁ st _ x₁ l₁ hs => ?_
  refine sim_sim (sim_emit l₁ (S := Ks f (st :: vs)) ?_) fun r ρ₂ rv _ x₂ l₂ hr => ?_
  · have hs : s.val F ρ₁ = some st := hs
    simp only [Op.run, atomVals, hs, vals_ext x₁ ha, need, Head.run, needLoc, val_ext x₁ hl]
    exact hK _ _
  · have hr : r.val F ρ₂ = some rv := hr
    simp only [M.bind_eq, M.pure_eq]
    split
    · rename_i x s' _
      intro γ k κ hκ
      simp only [emit] at l₂
      simp only [runs, Stmt.run, hr, need, IPat.bindVal, IPat.bindVals, ite_true, M.pure_bind, M.bind_assoc, emit]
      simp only [Atom.val, get, ite_true, M.bind_assoc, M.pure_bind]
      refine Ref.rfl.bind fun _ => ?_
      have e₁ := ext_cons l₂ x
      have l' := lev_cons l₂ (Nat.le_refl _) x
      exact hκ _ x (e₁.trans (ext_cons l' s')) (lev_cons l' (Nat.le_refl _) s') (by simp [RA, Atom.val, get, emit])
    · unfold Sim
      intro γ k κ _
      rw [M.stuck_bind]; exact .stuck

theorem report_unit (cx : Cx) (lv : Level) (d : Val) (r : M (Val × Val)) : report cx lv d r = M.bind (report cx lv d r) fun _ => M.pure .ofUnit := by
  have : ∀ o, reportOf cx lv o r = M.bind (reportOf cx lv o r) fun _ => M.pure .ofUnit := by
    intro o
    unfold reportOf
    split
    · rfl
    · simp only [M.bind_eq, M.bind_assoc]
      congr; funext x
      split
      · simp only [M.bind_assoc, M.pure_eq, M.pure_bind]
      · rfl
  unfold report
  split
  · exact this _
  · exact this _
  · rfl

theorem report_ref {cx : Cx} {lv : Level} {d : Val} {r r' : M (Val × Val)} (h : Ref r r') : Ref (report cx lv d r) (report cx lv d r') := by
  have : ∀ o, Ref (reportOf cx lv o r) (reportOf cx lv o r') := by
    intro o
    unfold reportOf
    split
    · exact .rfl
    · exact h.bind fun _ => .rfl
  unfold report
  split
  · exact this _
  · exact this _
  · exact .rfl
end

/-! ### Calling oneself -/

theorem changed_ok {F : Frame} {ρ : Vars} : (as : List Atom) → {ws pre old : List Val} → atomVals F ρ as = some ws → old.length = ws.length →
    (∀ i v, old[i]? = some v → get ρ (pre.length + i) = some v) →
    ∃ us, atomVals F ρ ((changed pre.length as).map (·.2)) = some us ∧ assign (pre ++ old) (((changed pre.length as).map (·.1)).zip us) = pre ++ ws
  | [], ws, pre, old, ha, hl, _ => by
    cases ha
    cases old
    · exact ⟨[], rfl, rfl⟩
    · simp at hl
  | a :: as, ws, pre, old, ha, hl, hg => by
    simp only [atomVals] at ha
    split at ha <;> cases ha
    rename_i w ws hw hws
    cases old with
    | nil => simp at hl
    | cons o old =>
      have ih := fun (p : Val) => changed_ok (F := F) as (pre := pre ++ [p]) (old := old) hws (by simpa using hl) fun i v hi => by
        have := hg (i + 1) v (by simpa using hi)
        simpa [Nat.add_assoc, Nat.add_comm 1] using this
      simp only [List.length_append, List.length_singleton, List.append_assoc, List.singleton_append] at ih
      -- The argument is given
      have given : ∃ us, atomVals F ρ (((pre.length, a) :: changed (pre.length + 1) as).map (·.2)) = some us ∧
          assign (pre ++ o :: old) ((((pre.length, a) :: changed (pre.length + 1) as).map (·.1)).zip us) = pre ++ w :: ws := by
        obtain ⟨us, h1, h2⟩ := ih w
        refine ⟨w :: us, by simp only [List.map_cons, atomVals, hw, h1], ?_⟩
        simp only [List.map_cons, List.zip_cons_cons, assign, List.foldl_cons]
        rw [List.set_append_right _ _ (Nat.le_refl _), Nat.sub_self, List.set_cons_zero]
        exact h2
      unfold changed
      split
      · rename_i x
        split
        · rename_i hx; subst hx
          have : get ρ pre.length = some o := by simpa using hg 0 o rfl
          simp only [Atom.val, this, Option.some.injEq] at hw
          subst hw
          exact ih o
        · exact given
      · exact given

/-- What the exits of code mean whose value is that of the function `me`, if it is given, or goes elsewhere -/
structure Dest (Ks : Calls) (me : Option Nat) (res : Exit → M Val) (ρ : Vars) : Prop where
  ret : ∀ v, res (.yield [v]) = M.pure v
  jump : ∀ f, me = some f → ∃ (g : List Val → M Val) (old : List Val), (∀ as, res (.again as) = g (assign old as)) ∧
    (∀ i v, old[i]? = some v → get ρ i = some v) ∧ (∀ ws, ws.length = old.length → Ref (Ks f ws) (g ws)) ∧
    ∀ ws, ws.length ≠ old.length → ∀ s, (Ks f ws s).res = .stuck

theorem Dest.ext {Ks : Calls} {self : Option Nat} {res : Exit → M Val} {ρ ρ' : Vars} (h : Dest Ks self res ρ) (x : Ext ρ ρ') : Dest Ks self res ρ' where
  ret := h.ret
  jump f hf := let ⟨g, old, h1, h2, h3⟩ := h.jump f hf; ⟨g, old, h1, fun i v hi => x _ _ (h2 i v hi), h3⟩

theorem Dest.value {Ks : Calls} {ρ : Vars} : Dest Ks none value ρ := ⟨value_yield, fun _ h => nomatch h⟩

theorem again_low {F : Frame} {K : CallsAt} {Ks : Calls} {f : Nat} {res : Exit → M Val} {ρ : Vars} (hd : Dest Ks (some f) res ρ) {as : List Atom} {vs : List Val}
    (ha : atomVals F ρ as = some vs) : Ref (Ks f vs) (M.bind ((End.again (changed 0 as)).run F K ρ) res) := by
  obtain ⟨g, old, h1, h2, h3, h4⟩ := hd.jump f rfl
  by_cases hl : vs.length = old.length
  · obtain ⟨us, e1, e2⟩ := changed_ok (F := F) (ρ := ρ) as (pre := []) (old := old) ha hl.symm (by simpa using h2)
    simp only [List.length_nil, List.nil_append] at e1 e2
    simp only [End.run, e1, need, M.pure_bind, h1, e2]
    exact h3 vs hl
  · exact fun s => .inl (h4 vs hl s)

/-! ### Matches -/

def Arms.pats : Arms → List Pat
  | .nil => []
  | .plain p _ rest | .guarded p _ _ rest => p :: rest.pats

/-- A pattern for v does the same as its row for the parts vs -/
def RowOk (k : Option Nat) (v : Val) (vs : List Val) (p : Pat) : Prop := ∀ ρs, p.bind v ρs = Pat.bindAll (rowOf k p) vs ρs

theorem row_whole (v : Val) (p : Pat) : RowOk none v [v] p := by
  intro ρs
  simp only [rowOf, Pat.bindAll]
  split <;> rename_i h <;> simp [h]

theorem bindAll_wild : (vs : List Val) → (ρs : Scope Val) → Pat.bindAll (List.replicate vs.length .wild) vs ρs = some ρs
  | [], _ => rfl
  | _ :: vs, ρs => by simp only [List.length_cons, List.replicate_succ, Pat.bindAll, Pat.bind, bindAll_wild vs]

theorem rows_apart {k : Nat} {l : Loc} {vs : List Val} (hk : vs.length = k) : (arms : Arms) → arms.apart k = true →
    ∀ p ∈ arms.pats, RowOk (some k) (.con (.tuple k) l vs) vs p
  | .nil, _, _, hp => by simp [Arms.pats] at hp
  | .plain p _ rest, h, q, hq | .guarded p _ _ rest, h, q, hq => by
    simp only [Arms.apart, Bool.and_eq_true] at h
    simp only [Arms.pats, List.mem_cons] at hq
    rcases hq with rfl | hq
    · intro ρs
      have h1 := h.1
      split at h1
      · subst hk; simp only [Pat.bind, rowOf, bindAll_wild]
      · simp only [decide_eq_true_eq] at h1
        obtain ⟨rfl, h1⟩ := h1
        simp only [Pat.bind, rowOf, h1, ite_true]
      · cases h1
    · exact rows_apart hk rest h.2 q hq

theorem vals_length {F : Frame} {ρ : Vars} : {as : List Atom} → {vs : List Val} → atomVals F ρ as = some vs → as.length = vs.length
  | [], _, h => by cases h; rfl
  | a :: as, _, h => by
    simp only [atomVals] at h
    split at h <;> cases h
    rename_i h2; simp only [List.length_cons, vals_length h2]

theorem exprs_length {D : Decls} {at_ : Atom} {σ : Scope Atom} : (es : Exprs) → {n : Nat} → {as : List Atom} → (es.low D at_ σ n).res = .go as →
    as.length = es.length
  | .nil, _, _, h => by simp only [Exprs.low, Low.pure, Reach.go.injEq] at h; subst h; rfl
  | .cons e es, n, as, h => by
    simp only [Exprs.low, Low.bind] at h
    split at h <;> simp only [reduceCtorEq] at h
    split at h <;> simp only [reduceCtorEq, Low.pure, Reach.go.injEq] at h
    rename_i h2; subst h
    simp only [List.length_cons, Exprs.length, exprs_length es h2]

section
variable {F : Frame} {K : CallsAt} {l : Loc} {Ks : Calls}

theorem guard_ref {S : M Val} {m : M Exit} (h : Ref S (M.bind m value)) {f : Val → M β} {g : Exit → M β} (hf : ∀ v, Ref (f v) (g (.yield [v]))) :
    Ref (M.bind S f) (M.bind m g) := by
  intro s
  rcases h s with h | h
  · exact .inl (bind_stuck_res h)
  · simp only [M.bind] at h ⊢
    rcases hm : m s with ⟨w, ⟨r, s'⟩ | _ | _⟩ <;> simp only [hm] at h ⊢ <;> try (simp [← h]; done)
    have bad : ({ log := w ++ (M.stuck s' : Out (Val × List Val)).log, res := .stuck } : Out (Val × List Val)) = S s → (S s).res = .stuck := fun h => by rw [← h]
    match r with
    | .yield [v] =>
      simp only [value, finish, M.pure, List.append_nil] at h
      simp only [← h]
      rcases hf v s' with h | h
      · exact .inl h
      · exact .inr (by simp only [h])
    | .yield [] => left; have := bad h; simp only [← h] at this ⊢; rfl
    | .yield (_ :: _ :: _) => left; have := bad h; simp only [← h] at this ⊢; rfl
    | .again _ => left; have := bad h; simp only [← h] at this ⊢; rfl

variable (hK : ∀ f vs, Ref (Ks f vs) (K l f vs))
include hK

set_option linter.unusedSectionVars false

mutual
/-- **The code of an expression does what the expression does** -/
theorem expr_low : (e : Expr) → {at_ : Atom} → {self : Option Nat} → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → {n : Nat} → {res : Exit → M Val} →
    at_.val F ρ = some (.loc l) → Env F σ ρs ρ → Lev n ρ → Dest Ks self res ρ → Fin F K res ρ (e.low F.types at_ self σ n) (eval (F.cx l) Ks ρs e)
  | .var x, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    split
    · rename_i v hv
      obtain ⟨a, h1, h2⟩ := he x v hv
      exact fin_ret hn (by simpa [h1] using h2) (hd.ret v)
    · exact fin_stuck
  | .con c t .nil, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, evals, Expr.low, M.bind_eq, M.pure_eq, M.pure_bind]
    split
    · exact fin_of_sim hd.ret (sim_emit hn (.of_eq (by simp only [Op.run, atomVals, need, Head.run, needLoc, ha]; rfl)))
    · rename_i hc
      exact fin_ret hn (by simp only [Atom.val, conLoc, Frame.cx, hc]; rfl) (hd.ret _)
  | .con c t (.cons e es), at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    refine sim_fin (exprs_low (.cons e es) ha he hn) fun as ρ' vs _ x hn' hs => ?_
    exact fin_of_sim hd.ret (sim_emit hn' (.of_eq (by
      have hs : atomVals F ρ' as = some vs := hs
      simp only [Op.run, hs, need, Head.run, needLoc, val_ext x ha]; rfl)))
  | .float f, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]; exact fin_ret hn rfl (hd.ret _)
  | .here, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]; exact fin_ret hn ha (hd.ret _)
  | .prim o es, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    refine sim_fin (exprs_low es ha he hn) fun as ρ' vs _ x hn' hs => ?_
    exact fin_of_sim hd.ret (prim_low (val_ext x ha) hn' o hs)
  | .call f es, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    refine sim_fin (exprs_low es ha he hn) fun as ρ' vs _ x hn' hs => ?_
    split
    · rename_i hf; subst hf
      exact fin_end hn' (again_low (hd.ext x) hs)
    · refine fin_of_sim hd.ret (sim_emit hn' ?_)
      have hs : atomVals F ρ' as = some vs := hs
      simp only [Op.run, hs, need, Head.run, needLoc, val_ext x ha]
      exact hK f vs
  | .extern i es, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    refine sim_fin (exprs_low es ha he hn) fun as ρ' vs _ x hn' hs => ?_
    exact fin_of_sim hd.ret (sim_emit hn' (.of_eq (by
      have hs : atomVals F ρ' as = some vs := hs
      simp only [Op.run, hs, need, Head.run, needLoc, val_ext x ha]; rfl)))
  | .op h f es, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    refine sim_fin (exprs_low es ha he hn) fun as ρ' vs _ x hn' hs => ?_
    exact fin_of_sim hd.ret (perform_low (val_ext x ha) hn' hK hs)
  | .ite c a b, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    refine sim_fin (inner_ok (expr_low c ha he hn .value)) fun c' ρ' v _ x hn' hv => ?_
    have hv : c'.val F ρ' = some v := hv
    have ha' := expr_low a (self := self) (res := res) (val_ext x ha) (he.ext x) hn' (hd.ext x)
    have hb' := expr_low b (self := self) (res := res) (val_ext x ha) (he.ext x) hn' (hd.ext x)
    unfold iteLow
    split
    · cases hv; exact ha'
    · cases hv; exact hb'
    · refine fin_end hn' ?_
      simp only [End.run, hv]
      split
      · exact fin_block ha'
      · exact fin_block hb'
      · exact .stuck
  | .mtch t s arms, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    -- The value matched on is one operand
    have whole : ∀ {n : Nat} {ρ : Vars}, at_.val F ρ = some (.loc l) → Env F σ ρs ρ → Lev n ρ → Dest Ks self res ρ →
        ∀ {m : Low Atom} {S : M Val}, Sim F K (RA F) ρ (m n) S →
        Fin F K res ρ (m.bind (fun a => fun n => matchLow [a] (arms.low F.types at_ self σ [a] none n) n) n) (M.bind S fun v => evalArms (F.cx l) Ks ρs v arms) := by
      intro n ρ ha he hn hd m S hm
      refine sim_fin hm fun a ρ' v _ x hn' hv => ?_
      have hv : a.val F ρ' = some v := hv
      exact (arms_low arms (v := v) (val_ext x ha) (he.ext x) hn' (hd.ext x) (on := [a]) (vs := [v]) (by simp only [atomVals, hv]) fun p _ => row_whole v p).2
    simp only [eval, M.bind_eq]
    unfold Expr.low
    split
    · rename_i k t' es
      split
      · rename_i hk
        simp only [eval, M.bind_eq, M.pure_eq, M.bind_assoc, M.pure_bind]
        refine sim_fin (exprs_low es ha he hn) fun as ρ' vs has x hn' hs => ?_
        have hs : atomVals F ρ' as = some vs := hs
        have hl : vs.length = k := by rw [← vals_length hs, exprs_length es has, hk.1]
        exact (arms_low arms (val_ext x ha) (he.ext x) hn' (hd.ext x) hs (rows_apart hl arms hk.2)).2
      · exact whole ha he hn hd (inner_ok (expr_low (.con (.tuple k) t' es) ha he hn .value))
    · exact whole ha he hn hd (inner_ok (expr_low s ha he hn .value))
  | .fail t m lo, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low, M.bind_eq]
    refine sim_fin (inner_ok (expr_low m ha he hn .value)) fun a ρ₁ v _ x hn₁ hv => ?_
    refine sim_fin (inner_ok (expr_low lo (val_ext x ha) (he.ext x) hn₁ .value)) fun b ρ₂ w _ x₂ hn₂ hw => ?_
    have hv : a.val F ρ₂ = some v := val_ext x₂ hv
    have hw : b.val F ρ₂ = some w := hw
    intro γ k κ
    simp only [Low.stop, runs, M.pure_bind, End.run, needLoc, hv, hw]
    unfold failAt
    split
    · simp only [M.fail_bind]; exact .rfl
    · rw [M.stuck_bind]; exact .stuck
  | .report lv d m lo, at_, self, σ, ρs, ρ, n, res, ha, he, hn, hd => by
    simp only [eval, Expr.low]
    refine sim_fin (inner_ok (expr_low d ha he hn .value)) fun a ρ' v _ x hn' hv => ?_
    have hv : a.val F ρ' = some v := hv
    refine fin_of_sim hd.ret ?_
    intro γ k κ hκ
    rw [report_unit, M.bind_assoc]
    simp only [runs, Stmt.run, need, hv, M.bind_assoc, M.pure_bind]
    refine Ref.bind ?_ fun _ => hκ ρ' _ .rfl hn' rfl
    refine report_ref (cx := F.cx l) ?_
    refine fin_block (res := fun r => match r with
      | .yield [m, l] => M.pure (m, l)
      | _ => M.stuck) ?_
    simp only [M.bind_eq, M.pure_eq]
    refine sim_fin (inner_ok (expr_low m (val_ext x ha) (he.ext x) hn' .value)) fun b ρ₁ v₁ _ x₁ hn₁ hv₁ => ?_
    refine sim_fin (inner_ok (expr_low lo (val_ext x₁ (val_ext x ha)) ((he.ext x).ext x₁) hn₁ .value)) fun c ρ₂ v₂ _ x₂ hn₂ hv₂ => ?_
    have hv₁ : b.val F ρ₂ = some v₁ := val_ext x₂ hv₁
    have hv₂ : c.val F ρ₂ = some v₂ := hv₂
    exact fin_end hn₂ (.of_eq (by simp only [End.run, atomVals, hv₁, hv₂, need, M.pure_bind]))
theorem exprs_low : (es : Exprs) → {at_ : Atom} → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → {n : Nat} →
    at_.val F ρ = some (.loc l) → Env F σ ρs ρ → Lev n ρ → Sim F K (RAs F) ρ (es.low F.types at_ σ n) (evals (F.cx l) Ks ρs es)
  | .nil, at_, σ, ρs, ρ, n, ha, he, hn => by simp only [evals, Exprs.low]; exact sim_pure hn rfl
  | .cons e es, at_, σ, ρs, ρ, n, ha, he, hn => by
    simp only [evals, Exprs.low]
    refine sim_sim (inner_ok (expr_low e ha he hn .value)) fun a ρ₁ v _ x₁ hn₁ hv => ?_
    refine sim_sim (exprs_low es (val_ext x₁ ha) (he.ext x₁) hn₁) fun as ρ₂ vs _ x₂ hn₂ hs => ?_
    have hv : a.val F ρ₂ = some v := val_ext x₂ hv
    have hs : atomVals F ρ₂ as = some vs := hs
    exact sim_pure hn₂ (by simp only [RAs, atomVals, hv, hs])
theorem arms_low : (arms : Arms) → {at_ : Atom} → {self : Option Nat} → {σ : Scope Atom} → {ρs : Scope Val} → {ρ : Vars} → {n : Nat} → {res : Exit → M Val} →
    {on : List Atom} → {k : Option Nat} → {v : Val} → {vs : List Val} →
    at_.val F ρ = some (.loc l) → Env F σ ρs ρ → Lev n ρ → Dest Ks self res ρ → atomVals F ρ on = some vs → (∀ p ∈ arms.pats, RowOk k v vs p) →
    Ref (evalArms (F.cx l) Ks ρs v arms) (M.bind ((closeArms (arms.low F.types at_ self σ on k n)).run F K ρ vs) res) ∧
    Fin F K res ρ (matchLow on (arms.low F.types at_ self σ on k n) n) (evalArms (F.cx l) Ks ρs v arms)
  | .nil, at_, self, σ, ρs, ρ, n, res, on, k, v, vs, ha, he, hn, hd, hs, hp => by
    simp only [evalArms]; exact ⟨.stuck, fin_stuck⟩
  | .plain p e rest, at_, self, σ, ρs, ρ, n, res, on, k, v, vs, ha, he, hn, hd, hs, hp => by
    simp only [Arms.pats, List.mem_cons, forall_eq_or_imp] at hp
    have ih := arms_low rest (at_ := at_) (self := self) (n := n) (res := res) ha he hn hd hs hp.2
    have hr := row_low (K := K) (rowOf k p) hs he hn
    rw [← hp.1 ρs] at hr
    have first : Ref (evalArms (F.cx l) Ks ρs v (.plain p e rest))
        (M.bind ((closeArms ((Arms.plain p e rest).low F.types at_ self σ on k n)).run F K ρ vs) res) := by
      simp only [evalArms, Arms.low, closeArms, IArms.run, firstAlt, List.findSome?_cons, List.findSome?_nil]
      cases hb : p.bind v ρs with
      | none => simp only [hb] at hr ⊢; simp only [hr]; exact ih.1
      | some ρs' =>
        simp only [hb] at hr ⊢
        obtain ⟨ρ', h1, x, hn', he', _⟩ := hr
        simp only [h1]
        exact fin_block (expr_low e (val_ext x ha) he' hn' (hd.ext x))
    refine ⟨first, ?_⟩
    have branch : Fin F K res ρ ⟨[], .go (.mtch on (closeArms ((Arms.plain p e rest).low F.types at_ self σ on k n))), n⟩ (evalArms (F.cx l) Ks ρs v (.plain p e rest)) :=
      fin_end hn (by simpa only [End.run, hs, need] using first)
    cases rest with
    | nil =>
      simp only [evalArms, Arms.low, matchLow]
      cases hb : p.bind v ρs with
      | none => exact fin_stuck
      | some ρs' =>
        simp only [hb] at hr ⊢
        obtain ⟨ρ', h1, x, hn', he', hu⟩ := hr
        exact fin_prefix hu x (expr_low e (val_ext x ha) he' hn' (hd.ext x))
    | plain => simpa only [Arms.low, matchLow] using branch
    | guarded => simpa only [Arms.low, matchLow] using branch
  | .guarded p g e rest, at_, self, σ, ρs, ρ, n, res, on, k, v, vs, ha, he, hn, hd, hs, hp => by
    simp only [Arms.pats, List.mem_cons, forall_eq_or_imp] at hp
    have ih := arms_low rest (at_ := at_) (self := self) (n := n) (res := res) ha he hn hd hs hp.2
    have hr := row_low (K := K) (rowOf k p) hs he hn
    rw [← hp.1 ρs] at hr
    have first : Ref (evalArms (F.cx l) Ks ρs v (.guarded p g e rest))
        (M.bind ((closeArms ((Arms.guarded p g e rest).low F.types at_ self σ on k n)).run F K ρ vs) res) := by
      simp only [evalArms, Arms.low, closeArms, IArms.run, firstAlt, List.findSome?_cons, List.findSome?_nil]
      cases hb : p.bind v ρs with
      | none => simp only [hb] at hr ⊢; simp only [hr]; exact ih.1
      | some ρs' =>
        simp only [hb] at hr ⊢
        obtain ⟨ρ', h1, x, hn', he', _⟩ := hr
        simp only [h1, M.bind_eq, M.bind_assoc]
        refine guard_ref (fin_block (expr_low g (val_ext x ha) he' hn' .value)) fun b => ?_
        split
        · exact fin_block (expr_low e (val_ext x ha) he' hn' (hd.ext x))
        · exact ih.1
        · exact .stuck
    refine ⟨first, ?_⟩
    simp only [Arms.low, matchLow] at first ⊢
    exact fin_end hn (by simpa only [End.run, hs, need] using first)
end
end

end Pact
