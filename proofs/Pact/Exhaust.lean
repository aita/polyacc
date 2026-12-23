import Pact.Typing
/-!
# Exhaustiveness and redundancy: `src/elab/exhaust.rs`

Maranget's usefulness algorithm, function by function as in the Rust code. `rows` are the patterns seen
so far, one column per value; `tys` are the types of the columns.
-/
namespace Pact

mutual
/-- The number of constructors and literals in a pattern -/
def Pat.nodes : Pat → Nat
  | .wild | .var _ => 0
  | .as _ p => p.nodes
  | .con _ ps => Pat.nodesAll ps + 1
def Pat.nodesAll : List Pat → Nat
  | [] => 0
  | p :: ps => p.nodes + Pat.nodesAll ps
end

/-- What the pattern tests first; none if it matches everything -/
def Pat.head : Pat → Option (Con × List Pat)
  | .wild | .var _ => none
  | .as _ p => p.head
  | .con c ps => some (c, ps)

/-- All constructors of the type, when they are finitely many -/
def allCons (D : Decls) : Ty → Option (List Con)
  | .bool => some [.bool false, .bool true]
  | .unit => some [.unit]
  | .tuple ts => some [.tuple ts.length]
  | .list _ => some [.nil, .cons]
  | .option _ => some [.none, .some]
  | .named i => match D[i]? with
    | some (.variant _ cs _) => some ((List.range cs.length).map (.variant i))
    | some (.record _ _) => some [.record i]
    | none => none
  | _ => none

/-- A row, for a value made with `c`: with its `n` arguments as columns in place of the value -/
def specRow (c : Con) (n : Nat) : List Pat → Option (List Pat)
  | [] => none
  | p :: ps => match p.head with
    | none => some (List.replicate n .wild ++ ps)
    | some (d, qs) => if d = c then some (qs ++ ps) else none

/-- The rows that match a value made with `c` -/
def specialize (rows : List (List Pat)) (c : Con) (n : Nat) : List (List Pat) := rows.filterMap (specRow c n)

def defaultRow : List Pat → Option (List Pat)
  | [] => none
  | p :: ps => match p.head with
    | none => some ps
    | some _ => none

/-- The rows that match any first value -/
def defaultRows (rows : List (List Pat)) : List (List Pat) := rows.filterMap defaultRow

def rowHead : List Pat → Option Con
  | [] => none
  | p :: _ => p.head.map (·.1)

/-- The constructors that the first column tests -/
def heads (rows : List (List Pat)) : List Con := rows.filterMap rowHead

/-- All constructors of the type, if the first column tests all of them, and one at least -/
def complete (D : Decls) (rows : List (List Pat)) (t : Ty) : Option (List Con) :=
  match allCons D t with
  | some cs => if heads rows ≠ [] ∧ ∀ c ∈ cs, c ∈ heads rows then some cs else none
  | none => none

def rowsNodes (rows : List (List Pat)) : Nat := (rows.map Pat.nodesAll).sum

theorem nodesAll_append (ps qs : List Pat) : Pat.nodesAll (ps ++ qs) = Pat.nodesAll ps + Pat.nodesAll qs := by
  induction ps with
  | nil => simp [Pat.nodesAll]
  | cons p ps ih => simp [Pat.nodesAll, ih]; omega

theorem nodesAll_wild (n : Nat) : Pat.nodesAll (List.replicate n .wild) = 0 := by
  induction n with
  | zero => simp [Pat.nodesAll]
  | succ n ih => simp [List.replicate_succ, Pat.nodesAll, Pat.nodes, ih]

theorem nodes_head : (p : Pat) → match p.head with
    | none => p.nodes = 0
    | some (_, qs) => p.nodes = Pat.nodesAll qs + 1
  | .wild | .var _ => by simp [Pat.head, Pat.nodes]
  | .as _ p => by simpa [Pat.head, Pat.nodes] using nodes_head p
  | .con c ps => by simp [Pat.head, Pat.nodes]

theorem rowsNodes_filterMap {f : List Pat → Option (List Pat)} (hf : ∀ r r', f r = some r' → Pat.nodesAll r' ≤ Pat.nodesAll r)
    (rows : List (List Pat)) : rowsNodes (rows.filterMap f) ≤ rowsNodes rows := by
  induction rows with
  | nil => simp [rowsNodes]
  | cons r rows ih =>
    simp only [rowsNodes, List.filterMap_cons] at ih ⊢
    split
    · simp; omega
    · rename_i r' h; have := hf r r' h; simp; omega

theorem nodes_specRow {c : Con} {n : Nat} {r r' : List Pat} (h : specRow c n r = some r') :
    Pat.nodesAll r' ≤ Pat.nodesAll r ∧ (rowHead r = some c → Pat.nodesAll r' < Pat.nodesAll r) := by
  rcases r with _ | ⟨p, ps⟩
  · simp [specRow] at h
  · have hp := nodes_head p
    unfold specRow at h
    split at hp <;> rename_i hh <;> simp only [hh, Option.some.injEq] at h
    · subst h; simp [rowHead, hh, nodesAll_append, nodesAll_wild, Pat.nodesAll]
    · split at h
      · simp at h; subst h; simp [nodesAll_append, Pat.nodesAll]; omega
      · simp at h

theorem nodes_specialize_le (rows : List (List Pat)) (c : Con) (n : Nat) : rowsNodes (specialize rows c n) ≤ rowsNodes rows :=
  rowsNodes_filterMap (fun _ _ h => (nodes_specRow h).1) rows

theorem nodes_specialize_lt (rows : List (List Pat)) (c : Con) (n : Nat) (h : c ∈ heads rows) :
    rowsNodes (specialize rows c n) < rowsNodes rows := by
  induction rows with
  | nil => simp [heads] at h
  | cons r rows ih =>
    have hle := nodes_specialize_le rows c n
    unfold specialize heads rowsNodes at *
    rw [List.filterMap_cons] at h ⊢
    have hc : rowHead r = some c ∨ c ∈ rows.filterMap rowHead := by
      split at h
      · exact .inr h
      · rename_i d hd
        rcases List.mem_cons.1 h with h | h
        · exact .inl (h ▸ hd)
        · exact .inr h
    split
    · rename_i hr
      rcases hc with hc | hc
      · exfalso
        rcases r with _ | ⟨p, ps⟩ <;> simp only [rowHead, specRow] at hc hr
        · simp at hc
        · cases hh : p.head <;> simp [hh] at hc hr
          exact hr hc
      · have := ih hc; simp at this ⊢; omega
    · rename_i r' hr
      have ⟨h1, h2⟩ := nodes_specRow hr
      rcases hc with hc | hc
      · have := h2 hc; simp at hle ⊢; omega
      · have := ih hc; simp at this ⊢; omega

theorem nodes_default_le (rows : List (List Pat)) : rowsNodes (defaultRows rows) ≤ rowsNodes rows :=
  rowsNodes_filterMap (fun r r' h => by
    rcases r with _ | ⟨p, ps⟩ <;> simp only [defaultRow] at h
    · simp at h
    · split at h <;> simp at h
      subst h; simp [Pat.nodesAll]) rows

theorem complete_sub {D : Decls} {rows : List (List Pat)} {t : Ty} {cs : List Con} (h : complete D rows t = some cs) :
    ∀ c ∈ cs, c ∈ heads rows := by
  unfold complete at h
  split at h
  · split at h <;> simp_all
  · simp at h

/-- The types of the arguments of `c` -/
def subTys (D : Decls) (t : Ty) (c : Con) : List Ty := (conTys D t c).getD []

/-! Why the algorithm terminates: a column that tests a constructor loses it, and otherwise a column goes -/

abbrev Lex2 := Prod.Lex (fun a b : Nat => a < b) (fun a b : Nat => a < b)

theorem lt_con {p : Pat} {c : Con} {args : List Pat} (h : p.head = some (c, args)) (rows : List (List Pat)) (q : List Pat) (n a b : Nat) :
    Lex2 (rowsNodes (specialize rows c n) + Pat.nodesAll (args ++ q), a) (rowsNodes rows + Pat.nodesAll (p :: q), b) := by
  have h1 := nodes_head p
  have h2 := nodes_specialize_le rows c n
  simp only [h] at h1
  apply Prod.Lex.left
  simp only [Pat.nodesAll, nodesAll_append]; omega

theorem lt_complete {rows : List (List Pat)} {c : Con} (h : c ∈ heads rows) (p : Pat) (q : List Pat) (n m a b : Nat) :
    Lex2 (rowsNodes (specialize rows c n) + Pat.nodesAll (List.replicate m .wild ++ q), a) (rowsNodes rows + Pat.nodesAll (p :: q), b) := by
  have := nodes_specialize_lt rows c n h
  apply Prod.Lex.left
  simp only [Pat.nodesAll, nodesAll_append, nodesAll_wild]; omega

theorem lt_default (rows : List (List Pat)) (p : Pat) (q : List Pat) :
    Lex2 (rowsNodes (defaultRows rows) + Pat.nodesAll q, q.length) (rowsNodes rows + Pat.nodesAll (p :: q), (p :: q).length) := by
  have := nodes_default_le rows
  rcases Nat.lt_or_ge (rowsNodes (defaultRows rows) + Pat.nodesAll q) (rowsNodes rows + Pat.nodesAll (p :: q)) with h | h
  · exact Prod.Lex.left _ _ h
  · have : rowsNodes (defaultRows rows) + Pat.nodesAll q = rowsNodes rows + Pat.nodesAll (p :: q) := by
      simp only [Pat.nodesAll] at *; omega
    rw [this]; exact Prod.Lex.right _ (by simp)

theorem lt_complete' {rows : List (List Pat)} {c : Con} (h : c ∈ heads rows) (n a b : Nat) :
    Lex2 (rowsNodes (specialize rows c n), a) (rowsNodes rows, b) := Prod.Lex.left _ _ (nodes_specialize_lt rows c n h)

theorem lt_default' (rows : List (List Pat)) (t : Ty) (tys : List Ty) :
    Lex2 (rowsNodes (defaultRows rows), tys.length) (rowsNodes rows, (t :: tys).length) := by
  rcases Nat.lt_or_ge (rowsNodes (defaultRows rows)) (rowsNodes rows) with h | h
  · exact Prod.Lex.left _ _ h
  · have : rowsNodes (defaultRows rows) = rowsNodes rows := by have := nodes_default_le rows; omega
    rw [this]; exact Prod.Lex.right _ (by simp)

/-- Whether the patterns `q` match some values that none of `rows` matches -/
def useful (D : Decls) (rows : List (List Pat)) (q : List Pat) (tys : List Ty) : Bool :=
  match q, tys with
  | [], _ => rows.isEmpty
  | _ :: _, [] => false
  | p :: q, t :: tys =>
    match _hp : p.head with
    | some (c, args) => useful D (specialize rows c args.length) (args ++ q) (subTys D t c ++ tys)
    | none => match _hc : complete D rows t with
      | some cs => cs.attach.any fun ⟨c, _⟩ =>
        let sub := subTys D t c
        useful D (specialize rows c sub.length) (List.replicate sub.length .wild ++ q) (sub ++ tys)
      | none => useful D (defaultRows rows) q tys
termination_by (rowsNodes rows + Pat.nodesAll q, q.length)
decreasing_by
  · exact lt_con _hp _ _ _ _ _
  · exact lt_complete (complete_sub _hc c (by assumption)) _ _ _ _ _ _
  · exact lt_default _ _ _

/-- An example of a first value that no row tests for, when they do not test for all -/
def missingHead (D : Decls) (rows : List (List Pat)) (t : Ty) : Pat :=
  match allCons D t with
  | some cs => if heads rows = [] then .wild else
    match cs.find? (· ∉ heads rows) with
    | some c => .con c (List.replicate (subTys D t c).length .wild)
    | none => .wild
  | none => .wild

/-- An example of values that no row matches, as patterns -/
def witness (D : Decls) (rows : List (List Pat)) (tys : List Ty) : Option (List Pat) :=
  match tys with
  | [] => if rows.isEmpty then some [] else none
  | t :: tys => match _hc : complete D rows t with
    | some cs => cs.attach.findSome? fun ⟨c, _⟩ =>
      let sub := subTys D t c
      match witness D (specialize rows c sub.length) (sub ++ tys) with
      | some w => some (.con c (w.take sub.length) :: w.drop sub.length)
      | none => none
    | none => match witness D (defaultRows rows) tys with
      | none => none
      | some w => some (missingHead D rows t :: w)
termination_by (rowsNodes rows, tys.length)
decreasing_by
  · exact lt_complete' (complete_sub _hc c (by assumption)) _ _ _
  · exact lt_default' _ _ _

/-- The numbers of the arms that no value reaches: only the earlier arms without a guard count -/
def redundant (D : Decls) (t : Ty) : List (Pat × Bool) → List (List Pat) → Nat → List Nat
  | [], _, _ => []
  | (p, guarded) :: arms, rows, i =>
    let rest := redundant D t arms (if guarded then rows else rows ++ [[p]]) (i + 1)
    if useful D rows [p] [t] then rest else i :: rest

/-- An example of a value of type `t` that no pattern matches (arms with a guard are not given to it) -/
def missing (D : Decls) (t : Ty) (ps : List Pat) : Option Pat :=
  match witness D (ps.map fun p => [p]) [t] with
  | some (w :: _) => some w
  | _ => none

def exhaustive (D : Decls) (t : Ty) (ps : List Pat) : Bool := (witness D (ps.map fun p => [p]) [t]).isNone

end Pact
