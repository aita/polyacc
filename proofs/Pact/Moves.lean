import Pact.LowerRun
import Pact.Effects
/-!
# Changes to the IR that nobody sees

- Alternatives of one arm instead of arms of their own (`match_` in `src/lower/mod.rs`)
- A statement without an effect whose variable nobody reads goes (`clean.rs`)
- An operation back in place of the one use of its value (`src/emit/nest.rs`), and when two statements may change places

Of two things that are evaluated in the other order, one has to be *total* where it is: it gives a value, with no report, error or change of a state.
`prim_total` says which built-in operations are.
-/
namespace Pact

/-! ### Alternatives -/

theorem firstAlt_append (as bs : List (List IPat)) (vs : List Val) (ρ : Vars) :
    firstAlt (as ++ bs) vs ρ = (firstAlt as vs ρ).or (firstAlt bs vs ρ) := by
  simp only [firstAlt, List.findSome?_append]

/-- Two arms with the same body are one with the alternatives of both -/
theorem merge_plain (F : Frame) (K : CallsAt) (ρ : Vars) (vs : List Val) (as bs : List (List IPat)) (b : Block) (rest : IArms) :
    (IArms.plain as b (.plain bs b rest)).run F K ρ vs = (IArms.plain (as ++ bs) b rest).run F K ρ vs := by
  simp only [IArms.run, firstAlt_append]
  cases firstAlt as vs ρ <;> simp

/-- With a guard only if no value matches alternatives of both: else the guard is to be asked again -/
theorem merge_guarded (F : Frame) (K : CallsAt) (ρ : Vars) (vs : List Val) (as bs : List (List IPat)) (g b : Block) (rest : IArms)
    (hd : (firstAlt as vs ρ).isSome = true → firstAlt bs vs ρ = none) :
    (IArms.guarded as g b (.guarded bs g b rest)).run F K ρ vs = (IArms.guarded (as ++ bs) g b rest).run F K ρ vs := by
  simp only [IArms.run, firstAlt_append]
  cases h : firstAlt as vs ρ with
  | none => simp
  | some ρ' => simp [hd (by rw [h]; rfl)]

mutual
/-- `disjoint`: a constructor or literal shows that no value matches both -/
def IPat.disjoint : IPat → IPat → Bool
  | .bind _ p, q => p.disjoint q
  | .con c ps, q => q.apartFrom c ps
  | .any, _ => false
def IPat.apartFrom (c : Con) (ps : List IPat) : IPat → Bool
  | .any => false
  | .bind _ q => q.apartFrom c ps
  | .con d qs => c ≠ d || IPat.disjoints ps qs
def IPat.disjoints : List IPat → List IPat → Bool
  | p :: ps, q :: qs => p.disjoint q || IPat.disjoints ps qs
  | _, _ => false
end

mutual
theorem disjoint_sound : (p q : IPat) → p.disjoint q = true → {v : Val} → {ρ : Vars} → (p.bindVal v ρ).isSome = true → ∀ ρ', q.bindVal v ρ' = none
  | .any, _, h, _, _, _, _ => by simp [IPat.disjoint] at h
  | .bind x p, q, h, v, ρ, hp, ρ' => by
    simp only [IPat.disjoint] at h
    simp only [IPat.bindVal] at hp
    exact disjoint_sound p q h hp ρ'
  | .con c ps, q, h, v, ρ, hp, ρ' => by
    simp only [IPat.disjoint] at h
    exact apart_sound c ps q h hp ρ'
theorem apart_sound (c : Con) (ps : List IPat) : (q : IPat) → q.apartFrom c ps = true → {v : Val} → {ρ : Vars} → ((IPat.con c ps).bindVal v ρ).isSome = true →
    ∀ ρ', q.bindVal v ρ' = none
  | .any, h, _, _, _, _ => by simp [IPat.apartFrom] at h
  | .bind x q, h, v, ρ, hp, ρ' => by
    simp only [IPat.apartFrom] at h
    simp only [IPat.bindVal]
    exact apart_sound c ps q h hp _
  | .con d qs, h, v, ρ, hp, ρ' => by
    cases v <;> simp only [IPat.bindVal] at hp ⊢ <;> try rfl
    split at hp <;> try simp at hp
    rename_i hc; subst hc
    split
    · rename_i hc; subst hc
      simp only [IPat.apartFrom, ne_eq, not_true_eq_false, decide_false, Bool.false_or] at h
      exact disjoints_sound ps qs h hp ρ'
    · rfl
theorem disjoints_sound : (ps qs : List IPat) → IPat.disjoints ps qs = true → {vs : List Val} → {ρ : Vars} → (IPat.bindVals ps vs ρ).isSome = true →
    ∀ ρ', IPat.bindVals qs vs ρ' = none
  | [], _, h, _, _, _, _ => by simp [IPat.disjoints] at h
  | _ :: _, [], h, _, _, _, _ => by simp [IPat.disjoints] at h
  | p :: ps, q :: qs, h, [], _, hp, _ => by simp [IPat.bindVals] at hp
  | p :: ps, q :: qs, h, v :: vs, ρ, hp, ρ' => by
    simp only [IPat.disjoints, Bool.or_eq_true] at h
    simp only [IPat.bindVals] at hp ⊢
    split at hp <;> try simp at hp
    rename_i h1
    rcases h with h | h
    · rw [disjoint_sound p q h (by rw [h1]; rfl)]
    · split
      · exact disjoints_sound ps qs h hp _
      · rfl
end

/-! ### Which variables code reads -/

def Atom.reads (x : Nat) : Atom → Bool
  | .var y => y = x
  | _ => false

def Head.reads (x : Nat) : Head → Bool
  | .prim _ a | .con _ a | .call _ a | .extern _ a => a.reads x
  | .state _ => false

def Op.reads (x : Nat) (op : Op) : Bool := op.head.reads x || op.args.any (·.reads x)

mutual
/-- Whether x is an operand somewhere in it -/
def Block.reads (x : Nat) : Block → Bool
  | .done e => e.reads x
  | .step s b => s.reads x || b.reads x
def Stmt.reads (x : Nat) : Stmt → Bool
  | .let_ _ op => op.reads x
  | .unpack _ a | .setState _ a => a.reads x
  | .join _ e => e.reads x
  | .report _ d b => d.reads x || b.reads x
def End.reads (x : Nat) : End → Bool
  | .yield as => as.any (·.reads x)
  | .again as => (as.map (·.2)).any (·.reads x)
  | .fail m a => m.reads x || a.reads x
  | .ite c a b => c.reads x || a.reads x || b.reads x
  | .mtch on arms => on.any (·.reads x) || arms.reads x
def IArms.reads (x : Nat) : IArms → Bool
  | .nil => false
  | .plain _ b rest => b.reads x || rest.reads x
  | .guarded _ g b rest => g.reads x || b.reads x || rest.reads x
end

/-- The variables that `r` is true of have the same values -/
def AgreeOn (r : Nat → Prop) (ρ ρ' : Vars) : Prop := ∀ x, r x → get ρ x = get ρ' x

theorem AgreeOn.mono {r r' : Nat → Prop} {ρ ρ' : Vars} (h : AgreeOn r ρ ρ') (hr : ∀ x, r' x → r x) : AgreeOn r' ρ ρ' := fun x hx => h x (hr x hx)

theorem AgreeOn.cons {r : Nat → Prop} {ρ ρ' : Vars} (h : AgreeOn r ρ ρ') (x : Nat) (v : Val) : AgreeOn r ((x, v) :: ρ) ((x, v) :: ρ') := by
  intro y hy
  simp only [get]
  split
  · rfl
  · exact h y hy

theorem agree_cons {r : Nat → Prop} {x : Nat} (h : ¬ r x) (v : Val) (ρ : Vars) : AgreeOn r ((x, v) :: ρ) ρ := by
  intro y hy
  simp only [get]
  split
  · rename_i e; subst e; exact absurd hy h
  · rfl

section
variable {F : Frame} {K : CallsAt} {ρ ρ' : Vars}

theorem atom_agree {a : Atom} (h : AgreeOn (a.reads · = true) ρ ρ') : a.val F ρ = a.val F ρ' := by
  cases a <;> simp only [Atom.val]
  exact h _ (by simp [Atom.reads])

theorem atoms_agree : {as : List Atom} → AgreeOn (fun x => as.any (·.reads x) = true) ρ ρ' → atomVals F ρ as = atomVals F ρ' as
  | [], _ => rfl
  | a :: as, h => by
    simp only [atomVals]
    rw [atom_agree (h.mono fun x hx => by simp [hx]), atoms_agree (as := as) (h.mono fun x hx => by simp only [List.any_cons, hx, Bool.or_true])]

theorem head_agree {hd : Head} (h : AgreeOn (hd.reads · = true) ρ ρ') (vs : List Val) : hd.run F K ρ vs = hd.run F K ρ' vs := by
  cases hd <;> simp only [Head.run, needLoc] <;> rw [atom_agree h]

theorem op_agree {op : Op} (h : AgreeOn (op.reads · = true) ρ ρ') : op.run F K ρ = op.run F K ρ' := by
  simp only [Op.run]
  rw [atoms_agree (h.mono fun x hx => by simp only [Op.reads, hx, Bool.or_true])]
  congr; funext vs
  exact head_agree (h.mono fun x hx => by simp [Op.reads, hx]) vs

mutual
theorem bind_agree {r : Nat → Prop} : (p : IPat) → {v : Val} → {ρ ρ' : Vars} → AgreeOn r ρ ρ' →
    (∃ δ δ', p.bindVal v ρ = some δ ∧ p.bindVal v ρ' = some δ' ∧ AgreeOn r δ δ') ∨ (p.bindVal v ρ = none ∧ p.bindVal v ρ' = none)
  | .any, _, ρ, ρ', h => .inl ⟨ρ, ρ', by simp [IPat.bindVal], by simp [IPat.bindVal], h⟩
  | .bind x p, v, _, _, h => by simp only [IPat.bindVal]; exact bind_agree p (h.cons x v)
  | .con c ps, .con d _ vs, _, _, h => by
    simp only [IPat.bindVal]
    split
    · exact binds_agree ps h
    · exact .inr ⟨rfl, rfl⟩
  | .con _ _, .float _, _, _, _ | .con _ _, .loc _, _, _, _ | .con _ _, .mapNil, _, _, _ | .con _ _, .mapCons _ _ _, _, _, _ => by
    simp [IPat.bindVal]
theorem binds_agree {r : Nat → Prop} : (ps : List IPat) → {vs : List Val} → {ρ ρ' : Vars} → AgreeOn r ρ ρ' →
    (∃ δ δ', IPat.bindVals ps vs ρ = some δ ∧ IPat.bindVals ps vs ρ' = some δ' ∧ AgreeOn r δ δ') ∨ (IPat.bindVals ps vs ρ = none ∧ IPat.bindVals ps vs ρ' = none)
  | [], [], ρ, ρ', h => .inl ⟨ρ, ρ', by simp [IPat.bindVals], by simp [IPat.bindVals], h⟩
  | [], _ :: _, _, _, _ | _ :: _, [], _, _, _ => by simp [IPat.bindVals]
  | p :: ps, v :: vs, _, _, h => by
    simp only [IPat.bindVals]
    rcases bind_agree p (v := v) h with ⟨δ, δ', h1, h2, h3⟩ | ⟨h1, h2⟩
    · simp only [h1, h2]; exact binds_agree ps h3
    · simp [h1, h2]
end

theorem alts_agree {r : Nat → Prop} (vs : List Val) (h : AgreeOn r ρ ρ') : (alts : List (List IPat)) →
    (∃ δ δ', firstAlt alts vs ρ = some δ ∧ firstAlt alts vs ρ' = some δ' ∧ AgreeOn r δ δ') ∨ (firstAlt alts vs ρ = none ∧ firstAlt alts vs ρ' = none)
  | [] => .inr ⟨rfl, rfl⟩
  | ps :: alts => by
    simp only [firstAlt, List.findSome?_cons]
    rcases binds_agree ps (vs := vs) h with ⟨δ, δ', h1, h2, h3⟩ | ⟨h1, h2⟩
    · simp only [h1, h2]; exact .inl ⟨δ, δ', rfl, rfl, h3⟩
    · simp only [h1, h2]; exact alts_agree vs h alts

mutual
/-- **Code depends on the variables that it reads** -/
theorem block_agree : (b : Block) → {ρ ρ' : Vars} → AgreeOn (b.reads · = true) ρ ρ' → b.run F K ρ = b.run F K ρ'
  | .done e, _, _, h => by simp only [Block.run]; exact end_agree e (by simpa only [Block.reads] using h)
  | .step s b, _, _, h => by
    simp only [Block.run]
    exact stmt_agree s (r := (b.reads · = true)) (h.mono fun x hx => by simpa [Block.reads] using hx) fun _ _ h' => block_agree b h'
theorem stmt_agree {r : Nat → Prop} : (s : Stmt) → {ρ ρ' : Vars} → AgreeOn (fun x => s.reads x = true ∨ r x) ρ ρ' → {k k' : Vars → M β} →
    (∀ δ δ', AgreeOn r δ δ' → k δ = k' δ') → M.bind (s.run F K ρ) k = M.bind (s.run F K ρ') k'
  | .let_ x op, _, _, h, k, k', hk => by
    simp only [Stmt.run, M.bind_assoc, M.pure_bind]
    rw [op_agree (h.mono fun x hx => .inl (by simpa only [Stmt.reads] using hx))]
    congr; funext v
    exact hk _ _ ((h.mono fun x hx => .inr hx).cons x v)
  | .unpack p a, ρ, ρ', h, k, k', hk => by
    simp only [Stmt.run]
    rw [atom_agree (h.mono fun x hx => .inl (by simpa only [Stmt.reads] using hx))]
    cases a.val F ρ' with
    | none => rfl
    | some v =>
      simp only [need]
      rcases bind_agree p (v := v) (h.mono fun x hx => .inr hx) with ⟨δ, δ', h1, h2, h3⟩ | ⟨h1, h2⟩
      · simp only [h1, h2, M.pure_bind]; exact hk _ _ h3
      · simp only [h1, h2, M.stuck_bind]
  | .join x e, _, _, h, k, k', hk => by
    simp only [Stmt.run, M.bind_assoc]
    rw [end_agree e (h.mono fun x hx => .inl (by simpa only [Stmt.reads] using hx))]
    congr; funext r
    split
    · simp only [M.pure_bind]; exact hk _ _ ((h.mono fun x hx => .inr hx).cons x _)
    · rfl
  | .report lv d b, ρ, ρ', h, k, k', hk => by
    simp only [Stmt.run]
    rw [atom_agree (h.mono fun x hx => .inl (by simp only [Stmt.reads, hx, Bool.true_or]))]
    rw [block_agree b (h.mono fun x hx => .inl (by simp only [Stmt.reads, hx, Bool.or_true]))]
    cases d.val F ρ' with
    | none => rfl
    | some v =>
      simp only [need, M.bind_assoc, M.pure_bind]
      congr; funext _
      exact hk _ _ (h.mono fun x hx => .inr hx)
  | .setState i a, ρ, ρ', h, k, k', hk => by
    simp only [Stmt.run]
    rw [atom_agree (h.mono fun x hx => .inl (by simpa only [Stmt.reads] using hx))]
    cases a.val F ρ' with
    | none => rfl
    | some v =>
      simp only [need, M.bind_assoc, M.pure_bind]
      congr; funext _
      exact hk _ _ (h.mono fun x hx => .inr hx)
theorem end_agree : (e : End) → {ρ ρ' : Vars} → AgreeOn (e.reads · = true) ρ ρ' → e.run F K ρ = e.run F K ρ'
  | .yield as, _, _, h => by simp only [End.run]; rw [atoms_agree (by simpa only [End.reads] using h)]
  | .again as, _, _, h => by simp only [End.run]; rw [atoms_agree (by simpa only [End.reads] using h)]
  | .fail m a, _, _, h => by
    simp only [End.run, needLoc]
    rw [atom_agree (a := m) (h.mono fun x hx => by simp only [End.reads, hx, Bool.true_or]),
      atom_agree (a := a) (h.mono fun x hx => by simp only [End.reads, hx, Bool.or_true])]
  | .ite c a b, _, _, h => by
    simp only [End.run]
    rw [atom_agree (a := c) (h.mono fun x hx => by simp only [End.reads, hx, Bool.true_or]),
      block_agree a (h.mono fun x hx => by simp only [End.reads, hx, Bool.or_true, Bool.true_or]),
      block_agree b (h.mono fun x hx => by simp only [End.reads, hx, Bool.or_true])]
  | .mtch on arms, _, _, h => by
    simp only [End.run]
    rw [atoms_agree (as := on) (h.mono fun x hx => by simp only [End.reads, hx, Bool.true_or])]
    congr; funext vs
    exact arms_agree arms vs (h.mono fun x hx => by simp only [End.reads, hx, Bool.or_true])
theorem arms_agree : (arms : IArms) → (vs : List Val) → {ρ ρ' : Vars} → AgreeOn (arms.reads · = true) ρ ρ' → arms.run F K ρ vs = arms.run F K ρ' vs
  | .nil, _, _, _, _ => by simp only [IArms.run]
  | .plain alts b rest, vs, _, _, h => by
    simp only [IArms.run]
    rcases alts_agree vs h alts with ⟨δ, δ', h1, h2, h3⟩ | ⟨h1, h2⟩
    · simp only [h1, h2]; exact block_agree b (h3.mono fun x hx => by simp only [IArms.reads, hx, Bool.true_or])
    · simp only [h1, h2]; exact arms_agree rest vs (h.mono fun x hx => by simp only [IArms.reads, hx, Bool.or_true])
  | .guarded alts g b rest, vs, _, _, h => by
    have hr := arms_agree rest vs (h.mono fun x hx => by simp only [IArms.reads, hx, Bool.or_true])
    simp only [IArms.run]
    rcases alts_agree vs h alts with ⟨δ, δ', h1, h2, h3⟩ | ⟨h1, h2⟩
    · simp only [h1, h2, hr]
      rw [block_agree g (h3.mono fun x hx => by simp only [IArms.reads, hx, Bool.true_or]),
        block_agree b (h3.mono fun x hx => by simp only [IArms.reads, hx, Bool.or_true, Bool.true_or])]
    · simp only [h1, h2]; exact hr
end

/-! ### Statements that go or change places -/

/-- It gives a value, and does nothing else -/
def Total (F : Frame) (K : CallsAt) (ρ : Vars) (op : Op) : Prop := ∃ v, op.run F K ρ = M.pure v

/-- **A total operation whose value nobody reads can go** -/
theorem drop_unused {x : Nat} {op : Op} {b : Block} (ht : Total F K ρ op) (h : b.reads x = false) : (Block.step (.let_ x op) b).run F K ρ = b.run F K ρ := by
  obtain ⟨v, hv⟩ := ht
  simp only [Block.run, Stmt.run, hv, M.pure_bind]
  exact block_agree b (agree_cons (by simp [h]) v ρ)

theorem op_cons {op : Op} {x : Nat} (h : op.reads x = false) (v : Val) (ρ : Vars) : op.run F K ((x, v) :: ρ) = op.run F K ρ :=
  op_agree (agree_cons (by simp [h]) v ρ)

/-- **Two operations may change places** if one of them is total and neither reads the other's value -/
theorem swap {x y : Nat} {o o' : Op} {b : Block} (ht : Total F K ρ o ∨ Total F K ρ o') (hxy : x ≠ y) (h : o.reads y = false) (h' : o'.reads x = false) :
    (Block.step (.let_ x o) (.step (.let_ y o') b)).run F K ρ = (Block.step (.let_ y o') (.step (.let_ x o) b)).run F K ρ := by
  have hb : ∀ v w, b.run F K ((y, w) :: (x, v) :: ρ) = b.run F K ((x, v) :: (y, w) :: ρ) := fun v w => by
    refine block_agree b fun z _ => ?_
    simp only [get]
    split <;> split <;> simp_all
  simp only [Block.run, Stmt.run, M.bind_assoc, M.pure_bind, op_cons h, op_cons h', hb]
  rcases ht with ⟨v, hv⟩ | ⟨v, hv⟩ <;> simp only [hv, M.pure_bind]

/-- A total operation can go into the branches -/
theorem sink {x : Nat} {o : Op} {c : Atom} {a b : Block} (ht : Total F K ρ o) (h : c.reads x = false) :
    (Block.step (.let_ x o) (.done (.ite c a b))).run F K ρ = (Block.done (.ite c (.step (.let_ x o) a) (.step (.let_ x o) b))).run F K ρ := by
  obtain ⟨v, hv⟩ := ht
  have hc : c.val F ((x, v) :: ρ) = c.val F ρ := atom_agree (agree_cons (by simp [h]) v ρ)
  simp only [Block.run, Stmt.run, End.run, hv, M.pure_bind, hc]

/-- Reading the state of a handler may change places with what leaves the states as they are -/
theorem state_swap {h : Nat} {m : M α} (hm : Stateless m) {f : Val → α → M β} {s : List Val} {st : Val} (hs : s[h]? = some st) :
    M.bind (M.getState h) (fun st => M.bind m (f st)) s = M.bind m (fun a => M.bind (M.getState h) fun st => f st a) s := by
  have hg : M.getState h s = ⟨[], .ok (st, s)⟩ := by simp only [M.getState, hs]
  simp only [M.bind, hg, List.nil_append]
  rcases hr : m s with ⟨w, ⟨a, s'⟩ | _ | _⟩ <;> simp only
  have := hm.same (by rw [hr])
  subst this
  simp only [hg, List.nil_append]

/-! ### Operations inside each other -/

mutual
/-- An expression of a target that evaluates its operands from left to right -/
inductive Tree where
  | atom (a : Atom)
  | op (h : Head) (ts : Trees)
inductive Trees where
  | nil
  | cons (t : Tree) (ts : Trees)
end

mutual
def Tree.run (F : Frame) (K : CallsAt) (ρ : Vars) : Tree → M Val
  | .atom a => need (a.val F ρ) M.pure
  | .op h ts => M.bind (ts.run F K ρ) fun vs => h.run F K ρ vs
def Trees.run (F : Frame) (K : CallsAt) (ρ : Vars) : Trees → M (List Val)
  | .nil => M.pure []
  | .cons t ts => M.bind (t.run F K ρ) fun v => M.bind (ts.run F K ρ) fun vs => M.pure (v :: vs)
end

mutual
def Tree.reads (x : Nat) : Tree → Bool
  | .atom a => a.reads x
  | .op h ts => h.reads x || ts.reads x
def Trees.reads (x : Nat) : Trees → Bool
  | .nil => false
  | .cons t ts => t.reads x || ts.reads x
end

mutual
/-- With `t` in place of x -/
def Tree.put (x : Nat) (t : Tree) : Tree → Tree
  | .atom a => if a.reads x then t else .atom a
  | .op h ts => .op h (Trees.put x t ts)
def Trees.put (x : Nat) (t : Tree) : Trees → Trees
  | .nil => .nil
  | .cons u ts => .cons (Tree.put x t u) (Trees.put x t ts)
end

mutual
/-- **The condition of `nest`**: x is read once, as an operand, and all that is evaluated before it is total -/
inductive Ready (F : Frame) (K : CallsAt) (ρ : Vars) (x : Nat) : Tree → Prop where
  | here : Ready F K ρ x (.atom (.var x))
  | op {h : Head} {ts : Trees} : h.reads x = false → Readys F K ρ x ts → Ready F K ρ x (.op h ts)
inductive Readys (F : Frame) (K : CallsAt) (ρ : Vars) (x : Nat) : Trees → Prop where
  | first {t : Tree} {ts : Trees} : Ready F K ρ x t → ts.reads x = false → Readys F K ρ x (.cons t ts)
  | later {t : Tree} {ts : Trees} : t.reads x = false → (∃ v, t.run F K ρ = M.pure v) → Readys F K ρ x ts → Readys F K ρ x (.cons t ts)
end

mutual
theorem tree_cons {x : Nat} (v : Val) (t : Tree) : (u : Tree) → u.reads x = false → u.run F K ((x, v) :: ρ) = u.run F K ρ ∧ Tree.put x t u = u
  | .atom a, h => by
    simp only [Tree.reads] at h
    refine ⟨?_, by simp only [Tree.put, h]; rfl⟩
    simp only [Tree.run]
    rw [atom_agree (agree_cons (by simp [h]) v ρ)]
  | .op hd ts, h => by
    simp only [Tree.reads, Bool.or_eq_false_iff] at h
    obtain ⟨h1, h2⟩ := trees_cons v t ts h.2
    refine ⟨?_, by simp only [Tree.put, h2]⟩
    simp only [Tree.run, h1]
    congr; funext vs
    exact head_agree (agree_cons (by simp [h.1]) v ρ) vs
theorem trees_cons {x : Nat} (v : Val) (t : Tree) : (us : Trees) → us.reads x = false → us.run F K ((x, v) :: ρ) = us.run F K ρ ∧ Trees.put x t us = us
  | .nil, _ => by simp only [Trees.run, Trees.put, and_self]
  | .cons u us, h => by
    simp only [Trees.reads, Bool.or_eq_false_iff] at h
    obtain ⟨h1, h2⟩ := tree_cons v t u h.1
    obtain ⟨h3, h4⟩ := trees_cons v t us h.2
    simp only [Trees.run, Trees.put, h1, h2, h3, h4, and_self]
end

mutual
/-- **An operation back in place of its use**: what `let x = t` and then `u` does, `u` does with t in place of x, if `Ready` -/
theorem nest {x : Nat} (t : Tree) : (u : Tree) → Ready F K ρ x u → M.bind (t.run F K ρ) (fun v => u.run F K ((x, v) :: ρ)) = (Tree.put x t u).run F K ρ
  | .atom a, h => by
    cases h
    simp only [Tree.run, Tree.put, Atom.val, Atom.reads, get, ite_true, need, decide_true]
    exact M.bind_pure _
  | .op hd ts, h => by
    cases h with
    | op h1 h2 =>
      simp only [Tree.run, Tree.put, ← nests t ts h2, M.bind_assoc]
      congr; funext v; congr; funext vs
      exact head_agree (agree_cons (by simp [h1]) v ρ) vs
theorem nests {x : Nat} (t : Tree) : (us : Trees) → Readys F K ρ x us → M.bind (t.run F K ρ) (fun v => us.run F K ((x, v) :: ρ)) = (Trees.put x t us).run F K ρ
  | .nil, h => nomatch h
  | .cons u us, h => by
    cases h with
    | first h1 h2 =>
      have hp := (trees_cons (F := F) (K := K) (ρ := ρ) default t us h2).2
      simp only [Trees.run, Trees.put, ← nest t u h1, M.bind_assoc, hp]
      congr; funext v; congr; funext w
      rw [(trees_cons v t us h2).1]
    | later h1 h2 h3 =>
      obtain ⟨w, hw⟩ := h2
      have hp := (tree_cons (F := F) (K := K) (ρ := ρ) default t u h1).2
      simp only [Trees.run, Trees.put, hp, ← nests t us h3, hw, M.pure_bind, M.bind_assoc]
      congr; funext v
      rw [(tree_cons v t u h1).1, hw, M.pure_bind]
end
end

/-! ### What is total -/

/-- The built-in operations that cannot fail: all but `Checked` -/
def Prim.total : Prim → Bool
  | .div | .rem | .shl | .shr | .parseInt | .parseFloat => false
  | .str .unescape | .str .parseBase | .str .parseHex => false
  | _ => true

theorem str_total {host : Host} {o : StrPrim} (ho : (Prim.str o).total = true) {vs : List Val} {e : Err} : strEval host o vs ≠ some (.error e) := by
  intro h
  cases o <;> simp [Prim.total] at ho <;> (unfold strEval at h; dsimp only at h; split at h <;> simp_all [Option.bind_eq_some_iff, Option.map_eq_some_iff])

/-- An operation that cannot fail is total on operands of its types -/
theorem prim_total (cx : Cx) {o : Prim} (ho : o.total = true) {vs : List Val} {ts : List Ty} {t : Ty} (ht : primTy cx.types o ts = some t)
    (hv : Val.hasAll cx.types vs ts = true) : ∃ v, primEval cx o vs = .ok v := by
  have h := prim_sound cx o vs ts t ht hv
  have hf : ∀ e l, primEval cx o vs ≠ .fail e l := by
    intro e l
    fun_cases primEval cx o vs <;> simp_all [Prim.total]
    case case27 o e' he => exact absurd he (str_total (by simpa [Prim.total] using ho))
    cases o <;> simp_all [intChecked]
  cases hr : primEval cx o vs with
  | ok v => exact ⟨v, rfl⟩
  | fail e l => exact absurd hr (hf e l)
  | stuck => rw [hr] at h; exact h.elim

end Pact
