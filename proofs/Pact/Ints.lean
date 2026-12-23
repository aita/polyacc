import Pact.Effects
/-!
# Integers and maps (docs/DESIGN.md §3.5)

What the document says of the operators, about the model's `intPure`, `intChecked` and `primEval`. An integer x stands for `x.toInt`, and
`n.bmod (2 ^ 64)` is n wrapped around: the number of 64 bits, with its sign, that differs from n by a multiple of 2 ^ 64.
-/
namespace Pact

/-- `+`, `-`, `*` and prefix `-` wrap around -/
theorem wraps (a b : Int64) :
    (a + b).toInt = (a.toInt + b.toInt).bmod (2 ^ 64) ∧ (a - b).toInt = (a.toInt - b.toInt).bmod (2 ^ 64) ∧
    (a * b).toInt = (a.toInt * b.toInt).bmod (2 ^ 64) ∧ (-a).toInt = (-a.toInt).bmod (2 ^ 64) :=
  ⟨Int64.toInt_add a b, Int64.toInt_sub a b, Int64.toInt_mul a b, Int64.toInt_neg a⟩

/-- `/` truncates toward zero, where it is not an error -/
theorem div_ok {a b q : Int64} (h : intChecked a b .div = some (.ok q)) : b ≠ 0 ∧ q.toInt = a.toInt.tdiv b.toInt := by
  simp only [intChecked, Option.some.injEq] at h
  split at h
  · cases h
  split at h
  · cases h
  rename_i h0 h1
  cases h
  refine ⟨h0, ?_⟩
  by_cases ha : a = Int64.minValue
  · exact Int64.toInt_div_of_ne_right a b fun hb => h1 ⟨ha, hb⟩
  · exact Int64.toInt_div_of_ne_left a b ha

/-- `%` has the sign of the dividend: it is the remainder of that division. The smallest integer `% -1` is 0 -/
theorem rem_ok {a b r : Int64} (h : intChecked a b .rem = some (.ok r)) : b ≠ 0 ∧ r.toInt = a.toInt.tmod b.toInt := by
  simp only [intChecked, Option.some.injEq] at h
  split at h
  · cases h
  rename_i h0
  cases h
  exact ⟨h0, Int64.toInt_mod a b⟩

/-- `/` fails only for a zero divisor, and where the quotient is no 64-bit integer -/
theorem div_error {a b : Int64} {e : Err} : intChecked a b .div = some (.error e) ↔
    b = 0 ∧ e = .divZero ∨ b ≠ 0 ∧ ¬ a.toInt.tdiv b.toInt < 2 ^ 63 ∧ e = .divOverflow := by
  simp only [intChecked, Option.some.injEq]
  split
  · simp_all [eq_comm]
  rename_i h0
  split
  · rename_i h; obtain ⟨rfl, rfl⟩ := h
    simp [eq_comm]
  · rename_i h
    have hq := (div_ok (a := a) (b := b) (q := a / b) (by simp only [intChecked, ite_eq_right h0, ite_eq_right h])).2
    have := Int64.toInt_lt (a / b)
    simp only [reduceCtorEq, false_iff]
    rintro (h' | h')
    · exact h0 h'.1
    · exact h'.2.1 (hq ▸ this)

/-- `%` fails only for a zero divisor -/
theorem rem_error {a b : Int64} {e : Err} : intChecked a b .rem = some (.error e) ↔ b = 0 ∧ e = .divZero := by
  simp only [intChecked, Option.some.injEq]
  split <;> simp_all [eq_comm]

/-- **`a == a / b * b + a % b`**, wherever `a / b` is not an error, without wrapping -/
theorem div_rem {a b q r : Int64} (hq : intChecked a b .div = some (.ok q)) (hr : intChecked a b .rem = some (.ok r)) :
    q * b + r = a ∧ q.toInt * b.toInt + r.toInt = a.toInt := by
  have h : q.toInt * b.toInt + r.toInt = a.toInt := by
    rw [(div_ok hq).2, (rem_ok hr).2, Int.mul_comm]
    exact Int.mul_tdiv_add_tmod a.toInt b.toInt
  refine ⟨?_, h⟩
  rw [← Int64.toInt_inj, Int64.toInt_add, Int64.toInt_mul, Int.bmod_add_bmod, h]
  exact Int64.toInt_bmod a

theorem shift_mod {b : Int64} (h : 0 ≤ b ∧ b < 64) : (b.toBitVec.smod 64).toNat = b.toInt.toNat ∧ b.toInt.toNat < 64 := by
  obtain ⟨h0, h1⟩ := h
  rw [Int64.le_iff_toInt_le] at h0
  rw [Int64.lt_iff_toInt_lt] at h1
  have e0 : (0 : Int64).toInt = 0 := by decide
  have e1 : (64 : Int64).toInt = 64 := by decide
  rw [e0] at h0
  rw [e1] at h1
  show (b.toBitVec.smod 64#64).toNat = _ ∧ _
  refine ⟨?_, by omega⟩
  have hs : (b.toBitVec.smod 64#64).toInt = b.toInt := by
    rw [BitVec.toInt_smod]
    have : (64#64).toInt = 64 := by decide
    rw [this]
    show b.toInt.fmod 64 = b.toInt
    rw [Int.fmod_eq_emod_of_nonneg _ (by omega)]
    exact Int.emod_eq_of_lt h0 h1
  have : 0 ≤ (b.toBitVec.smod 64#64).toInt := by rw [hs]; exact h0
  rw [← hs]
  have hn := BitVec.toInt_eq_toNat_cond (b.toBitVec.smod 64#64)
  have hl := (b.toBitVec.smod 64#64).isLt
  split at hn <;> omega

/-- `<<` multiplies by a power of two and wraps around; `>>` divides by one and rounds down: it keeps the sign -/
theorem shifts {a b : Int64} (h : 0 ≤ b ∧ b < 64) :
    intChecked a b .shl = some (.ok (a <<< b)) ∧ (a <<< b).toInt = (a.toInt * 2 ^ b.toInt.toNat).bmod (2 ^ 64) ∧
    intChecked a b .shr = some (.ok (a >>> b)) ∧ (a >>> b).toInt = a.toInt / 2 ^ b.toInt.toNat := by
  obtain ⟨hm, _⟩ := shift_mod h
  refine ⟨by simp only [intChecked, ite_eq_left h], ?_, by simp only [intChecked, ite_eq_left h], ?_⟩
  · rw [← Int64.toInt_toBitVec, Int64.toBitVec_shiftLeft, BitVec.shiftLeft_eq', hm, BitVec.toInt_shiftLeft_eq_toInt_shiftLeft_bmod, Int.shiftLeft_eq]
    simp
  · rw [← Int64.toInt_toBitVec, Int64.toBitVec_shiftRight, BitVec.toInt_sshiftRight', hm, Int.shiftRight_eq_div_pow]
    simp

/-- Any other count is an error, with the count in it -/
theorem shift_error {a b : Int64} (h : ¬(0 ≤ b ∧ b < 64)) :
    intChecked a b .shl = some (.error (.shiftCount b)) ∧ intChecked a b .shr = some (.error (.shiftCount b)) := by
  simp only [intChecked, ite_eq_right h, and_self]

/-- The comparisons are those of the integers -/
theorem compares (a b : Int64) : (a < b ↔ a.toInt < b.toInt) ∧ (a ≤ b ↔ a.toInt ≤ b.toInt) := ⟨Int64.lt_iff_toInt_lt, Int64.le_iff_toInt_le⟩

/-! ### Maps: `map_get` after `map_set` and `map_remove` -/

theorem get_remove (m : Val) (k k' : Con) : (m.mapRemove k).mapGet k' = if k' = k then none else m.mapGet k' := by
  fun_induction Val.mapRemove k m with
  | case1 v r ih => simp only [ih, Val.mapGet]; split <;> rfl
  | case2 k₁ v r h ih => simp only [Val.mapGet, ih]; split <;> split <;> simp_all
  | case3 m h =>
    have : m.mapGet k' = none := by
      unfold Val.mapGet
      split
      · rename_i k₁ v r; exact absurd rfl (h k₁ v r)
      · rfl
    simp [this]

theorem get_set (m : Val) (k k' : Con) (v : Val) : (m.mapSet k v).mapGet k' = if k' = k then some v else m.mapGet k' := by
  simp only [Val.mapSet, Val.mapGet, get_remove]; split <;> rfl

/-! ### Locations -/

/-- `loc_of(at(l, v))` is l -/
theorem at_loc (cx : Cx) (l : Loc) (c : Con) (l' : Loc) (vs : List Val) :
    ∃ v, primEval cx .at_ [.loc l, .con c l' vs] = .ok v ∧ primEval cx .locOf [v] = .ok (.loc l) := by
  refine ⟨_, rfl, ?_⟩
  unfold relocate
  split <;> rfl

end Pact
