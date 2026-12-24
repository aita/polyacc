import Pact.ExhaustSound
import Pact.Infer
/-!
# Built-in functions give values of their types, or documented errors
-/
namespace Pact

/-! ### The values of each type -/

theorem hasAll_one {D : Decls} {vs : List Val} {a : Ty} (h : Val.hasAll D vs [a] = true) : ∃ v, vs = [v] ∧ v.has D a = true := by
  rcases vs with _ | ⟨v, _ | _⟩ <;> simp [Val.hasAll] at h
  exact ⟨v, rfl, h⟩

theorem hasAll_two {D : Decls} {vs : List Val} {a b : Ty} (h : Val.hasAll D vs [a, b] = true) :
    ∃ v w, vs = [v, w] ∧ v.has D a = true ∧ w.has D b = true := by
  rcases vs with _ | ⟨v, _ | ⟨w, _ | _⟩⟩ <;> simp [Val.hasAll] at h
  exact ⟨v, w, rfl, h.1, h.2⟩

theorem hasAll_three {D : Decls} {vs : List Val} {a b c : Ty} (h : Val.hasAll D vs [a, b, c] = true) :
    ∃ v w x, vs = [v, w, x] ∧ v.has D a = true ∧ w.has D b = true ∧ x.has D c = true := by
  rcases vs with _ | ⟨v, _ | ⟨w, _ | ⟨x, _ | _⟩⟩⟩ <;> simp [Val.hasAll] at h
  exact ⟨v, w, x, rfl, h.1, h.2.1, h.2.2⟩

theorem hasAll_nil {D : Decls} {vs : List Val} (h : Val.hasAll D vs [] = true) : vs = [] := by
  rcases vs with _ | _ <;> simp [Val.hasAll] at h
  rfl

theorem has_int {D : Decls} {v : Val} (h : v.has D .int = true) : ∃ n l, v = .con (.int n) l [] := by
  cases v <;> simp [Val.has] at h
  rename_i c l vs
  cases c <;> simp [conTys] at h
  exact ⟨_, _, by rw [hasAll_nil h]⟩

theorem has_bool {D : Decls} {v : Val} (h : v.has D .bool = true) : ∃ n l, v = .con (.bool n) l [] := by
  cases v <;> simp [Val.has] at h
  rename_i c l vs
  cases c <;> simp [conTys] at h
  exact ⟨_, _, by rw [hasAll_nil h]⟩

theorem has_string {D : Decls} {v : Val} (h : v.has D .string = true) : ∃ n l, v = .con (.str n) l [] := by
  cases v <;> simp [Val.has] at h
  rename_i c l vs
  cases c <;> simp [conTys] at h
  exact ⟨_, _, by rw [hasAll_nil h]⟩

theorem has_loc {D : Decls} {v : Val} (h : v.has D .loc = true) : ∃ l, v = .loc l := by
  cases v <;> simp [Val.has] at h
  · rename_i c l vs; cases c <;> simp [conTys] at h
  · exact ⟨_, rfl⟩

theorem has_option {D : Decls} {v : Val} {a : Ty} (h : v.has D (.option a) = true) :
    (∃ l, v = .con .none l []) ∨ ∃ l x, v = .con .some l [x] ∧ x.has D a = true := by
  cases v <;> simp [Val.has] at h
  rename_i c l vs
  cases c <;> simp [conTys] at h
  · exact .inl ⟨_, by rw [hasAll_nil h]⟩
  · obtain ⟨x, rfl, hx⟩ := hasAll_one h; exact .inr ⟨_, _, rfl, hx⟩

theorem has_pair {D : Decls} {v : Val} {a b : Ty} (h : v.has D (.tuple [a, b]) = true) :
    ∃ l x y, v = .con (.tuple 2) l [x, y] ∧ x.has D a = true ∧ y.has D b = true := by
  cases v <;> try (simp [Val.has] at h; done)
  rename_i c l vs
  obtain ⟨ts, hc, hv⟩ := has_con h
  cases c <;> simp [conTys] at hc
  rw [← hc.2] at hv
  obtain ⟨rfl, -⟩ := hc
  obtain ⟨x, y, rfl, hx, hy⟩ := hasAll_two hv
  exact ⟨_, _, _, rfl, hx, hy⟩

theorem has_named {D : Decls} {v : Val} {i : Nat} (h : v.has D (.named i) = true) : ∃ c l vs, v = .con c l vs := by
  cases v <;> simp [Val.has] at h
  exact ⟨_, _, _, rfl⟩

theorem has_list {D : Decls} {a : Ty} : {v : Val} → v.has D (.list a) = true → ∃ xs, v.toList = some xs ∧ ∀ x ∈ xs, x.has D a = true
  | .con c l vs, h => by
    simp only [Val.has] at h
    cases c <;> simp [conTys] at h
    · have := hasAll_nil h; subst this; exact ⟨[], by simp [Val.toList], by simp⟩
    · match vs, h with
      | [x, xs], h =>
        simp [Val.hasAll] at h
        obtain ⟨ys, h1, h2⟩ := has_list h.2
        exact ⟨x :: ys, by simp [Val.toList, h1], by simpa using ⟨h.1, h2⟩⟩
      | [], h => simp [Val.hasAll] at h
      | [_], h => simp [Val.hasAll] at h
      | _ :: _ :: _ :: _, h => simp [Val.hasAll] at h
  | .float _, h | .loc _, h | .mapNil, h | .mapCons _ _ _, h => by simp [Val.has] at h

theorem ofList_has {D : Decls} {a : Ty} : {xs : List Val} → (∀ x ∈ xs, x.has D a = true) → (Val.ofList xs).has D (.list a) = true
  | [], _ => by simp [Val.ofList, Val.has, conTys, Val.hasAll]
  | x :: xs, h => by
    simp only [List.mem_cons, forall_eq_or_imp] at h
    simp [Val.ofList, Val.has, conTys, Val.hasAll, h.1, ofList_has h.2]

theorem ofInt_has (D : Decls) (n : Int64) : (Val.ofInt n).has D .int = true := by simp [Val.ofInt, Val.has, conTys, Val.hasAll]
theorem ofBool_has (D : Decls) (n : Bool) : (Val.ofBool n).has D .bool = true := by simp [Val.ofBool, Val.has, conTys, Val.hasAll]
theorem ofStr_has (D : Decls) (n : String) : (Val.ofStr n).has D .string = true := by simp [Val.ofStr, Val.has, conTys, Val.hasAll]
theorem ofUnit_has (D : Decls) : Val.ofUnit.has D .unit = true := by simp [Val.ofUnit, Val.has, conTys, Val.hasAll]

theorem toStr_some {D : Decls} : {xs : List Val} → (∀ x ∈ xs, x.has D .string = true) → ∃ ss, xs.mapM Val.toStr = some ss
  | [], _ => ⟨[], by simp⟩
  | x :: xs, h => by
    simp only [List.mem_cons, forall_eq_or_imp] at h
    obtain ⟨s, l, rfl⟩ := has_string h.1
    obtain ⟨ss, hs⟩ := toStr_some h.2
    exact ⟨s :: ss, by simp [List.mapM_cons, Val.toStr, hs]⟩

theorem hasAll_get {D : Decls} : {vs : List Val} → {ts : List Ty} → Val.hasAll D vs ts = true → (k : Nat) → {t : Ty} → ts[k]? = some t →
    ∃ v, vs[k]? = some v ∧ v.has D t = true
  | [], [], _, k, _, h => by simp at h
  | [], _ :: _, h, _, _, _ => by simp [Val.hasAll] at h
  | _ :: _, [], h, _, _, _ => by simp [Val.hasAll] at h
  | v :: vs, t :: ts, h, 0, u, hu => by simp [Val.hasAll] at h hu; subst hu; exact ⟨v, by simp, h.1⟩
  | v :: vs, t :: ts, h, k + 1, u, hu => by
    simp [Val.hasAll] at h hu
    simpa using hasAll_get h.2 k hu

theorem hasAll_set {D : Decls} : {vs : List Val} → {ts : List Ty} → Val.hasAll D vs ts = true → (k : Nat) → {t : Ty} → ts[k]? = some t →
    {v : Val} → v.has D t = true → Val.hasAll D (vs.set k v) ts = true
  | [], [], _, k, _, h, _, _ => by simp at h
  | [], _ :: _, h, _, _, _, _, _ => by simp [Val.hasAll] at h
  | _ :: _, [], h, _, _, _, _, _ => by simp [Val.hasAll] at h
  | v :: vs, t :: ts, h, 0, u, hu, w, hw => by simp [Val.hasAll] at h hu ⊢; subst hu; exact ⟨hw, h.2⟩
  | v :: vs, t :: ts, h, k + 1, u, hu, w, hw => by
    simp [Val.hasAll] at h hu ⊢
    exact ⟨h.1, hasAll_set h.2 k hu hw⟩

theorem ownLoc_ty {D : Decls} {c : Con} {j : Nat} (h : ownLoc D c = some j) {t : Ty} {ts : List Ty} (hc : conTys D t c = some ts) :
    ts[j]? = some .loc := by
  cases c <;> simp only [ownLoc] at h <;> try simp at h
  cases t <;> simp only [conTys] at hc <;> try simp at hc
  obtain ⟨rfl, hc⟩ := hc
  split at h <;> try simp at h
  rename_i hd
  simp only [hd] at hc
  split at h <;> try simp at h
  rename_i hk
  simp [hk] at hc
  subst hc
  split at h <;> simp at h
  exact h.2 ▸ h.1

theorem relocate_has {D : Decls} {l l' : Loc} {c : Con} {vs : List Val} {t : Ty} (h : (Val.con c l vs).has D t = true) :
    (relocate D l' c vs).has D t = true := by
  obtain ⟨ts, hc, hv⟩ := has_con h
  unfold relocate
  split
  · rename_i j hj
    exact has_con_of hc (hasAll_set hv j (ownLoc_ty hj hc) (by simp [Val.has]))
  · exact has_con_of hc hv

/-! Maps -/

theorem key_con {D : Decls} {k : Ty} (hk : isKey D k = true) {v : Val} (hv : v.has D k = true) :
    ∃ c l, v = .con c l [] ∧ conTys D k c = some [] := by
  cases k <;> simp [isKey] at hk
  · obtain ⟨n, l, rfl⟩ := has_int hv; exact ⟨_, _, rfl, by simp [conTys]⟩
  · obtain ⟨n, l, rfl⟩ := has_bool hv; exact ⟨_, _, rfl, by simp [conTys]⟩
  · obtain ⟨n, l, rfl⟩ := has_string hv; exact ⟨_, _, rfl, by simp [conTys]⟩
  · rename_i i
    obtain ⟨c, l, vs, rfl⟩ := has_named hv
    obtain ⟨ts, hc, hv⟩ := has_con hv
    split at hk <;> simp at hk
    rename_i cs _ hd
    cases c <;> simp [conTys] at hc
    · obtain ⟨rfl, hc⟩ := hc
      simp only [hd] at hc
      simp at hc
      obtain ⟨x, hx, rfl⟩ := hc
      have := hk x (List.mem_of_getElem? hx)
      rw [this] at hv
      have := hasAll_nil hv; subst this
      exact ⟨_, _, rfl, by simp [conTys, *]⟩
    · obtain ⟨rfl, hc⟩ := hc; simp [hd] at hc

theorem mapGet_has {D : Decls} {k t : Ty} (c : Con) : {m : Val} → m.has D (.map k t) = true → (Val.ofOption (m.mapGet c)).has D (.option t) = true
  | .mapCons c' v r, h => by
    simp only [Val.has, Bool.and_eq_true] at h
    simp only [Val.mapGet]
    split
    · simp [Val.ofOption, Val.has, conTys, Val.hasAll, h.1.2]
    · exact mapGet_has c h.2
  | .con _ _ _, _ | .float _, _ | .loc _, _ | .mapNil, _ => by simp [Val.mapGet, Val.ofOption, Val.has, conTys, Val.hasAll]

theorem mapRemove_has {D : Decls} {k t : Ty} (c : Con) : {m : Val} → m.has D (.map k t) = true → (m.mapRemove c).has D (.map k t) = true
  | .mapCons c' v r, h => by
    simp only [Val.has, Bool.and_eq_true] at h
    simp only [Val.mapRemove]
    split
    · exact mapRemove_has c h.2
    · simp only [Val.has, Bool.and_eq_true]; exact ⟨h.1, mapRemove_has c h.2⟩
  | .con _ _ _, h | .float _, h | .loc _, h | .mapNil, h => by simpa [Val.mapRemove] using h

/-- The laws of `map_get` -/
theorem mapGet_remove (c c' : Con) : (m : Val) → (m.mapRemove c).mapGet c' = if c' = c then none else m.mapGet c'
  | .mapCons k v r => by
    simp only [Val.mapRemove]
    split
    · rename_i h; subst h; rw [mapGet_remove]; simp only [Val.mapGet]; split <;> simp_all
    · simp only [Val.mapGet, mapGet_remove c c' r]; grind
  | .con _ _ _ | .float _ | .loc _ | .mapNil => by simp [Val.mapRemove, Val.mapGet]

theorem mapGet_set (c c' : Con) (v m : Val) : (m.mapSet c v).mapGet c' = if c' = c then some v else m.mapGet c' := by
  simp only [Val.mapSet, Val.mapGet, mapGet_remove]; split <;> simp [*]

/-! ### Built-in functions -/

def Res.Ok (Q : α → Prop) : Res α → Prop
  | .ok a => Q a
  | .fail _ _ => True
  | .stuck => False

theorem ofInt_ok (D : Decls) (l : Loc) (r : Except Err Int64) : (Res.ofInt l r).Ok (fun v => v.has D .int = true) := by
  cases r <;> simp [Res.ofInt, Res.Ok, ofInt_has]

theorem has_float {D : Decls} {v : Val} (h : v.has D .float = true) : ∃ f, v = .float f := by
  cases v <;> simp [Val.has] at h
  · rename_i c l vs; cases c <;> simp [conTys] at h
  · exact ⟨_, rfl⟩

/-- What a function on strings gives -/
def StrOk (D : Decls) (t : Ty) : Option (Except Err Val) → Prop
  | some (.ok v) => v.has D t = true
  | some (.error _) => True
  | none => False

theorem str_sound (D : Decls) (host : Host) (o : StrPrim) (vs : List Val) (hv : Val.hasAll D vs (strTy o).1 = true) :
    StrOk D (strTy o).2 (strEval host o vs) := by
  cases o <;> simp only [strTy] at hv ⊢
  case len | trim | trimStart | trimEnd | lower | upper | unescape | parseHex =>
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    simp only [strEval]
    first
      | (split <;> simp [StrOk, ofStr_has, Val.has]; done)
      | simp [StrOk, ofStr_has, ofInt_has]
  case contains | startsWith | endsWith =>
    obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    obtain ⟨b, l', rfl⟩ := has_string h2
    simp [strEval, StrOk, ofBool_has]
  case slice =>
    obtain ⟨v, w, x, rfl, h1, h2, h3⟩ := hasAll_three hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    obtain ⟨b, l', rfl⟩ := has_int h2
    obtain ⟨c, l'', rfl⟩ := has_int h3
    simp [strEval, StrOk, ofStr_has]
  case replace =>
    obtain ⟨v, w, x, rfl, h1, h2, h3⟩ := hasAll_three hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    obtain ⟨b, l', rfl⟩ := has_string h2
    obtain ⟨c, l'', rfl⟩ := has_string h3
    simp [strEval, StrOk, ofStr_has]
  case split =>
    obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    obtain ⟨b, l', rfl⟩ := has_string h2
    simp only [strEval, StrOk]
    refine ofList_has fun x hx => ?_
    obtain ⟨c, _, rfl⟩ := List.mem_map.1 hx
    exact ofStr_has _ _
  case join =>
    obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨xs, hx, hxs⟩ := has_list h1
    obtain ⟨b, l', rfl⟩ := has_string h2
    obtain ⟨ss, hs⟩ := toStr_some hxs
    simp [strEval, hx, hs, StrOk, ofStr_has]
  case parseBase =>
    obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    obtain ⟨b, l', rfl⟩ := has_int h2
    simp only [strEval]
    cases parseBase a b <;> simp [Except.map, StrOk, ofInt_has]
  case intToFloat =>
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_int h1
    simp [strEval, StrOk, Val.has]
  case floatToString =>
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, rfl⟩ := has_float h1
    simp [strEval, StrOk, ofStr_has]

theorem prim_sound (cx : Cx) (o : Prim) (vs : List Val) (ts : List Ty) (t : Ty) (h : primTy cx.types o ts = some t)
    (hv : Val.hasAll cx.types vs ts = true) : (primEval cx o vs).Ok (fun v => v.has cx.types t = true) := by
  unfold primTy at h
  split at h
  -- The operators on two integers
  iterate 14
    · simp at h; subst h
      obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
      obtain ⟨a, l, rfl⟩ := has_int h1
      obtain ⟨b, l', rfl⟩ := has_int h2
      simp only [primEval, intPure, intChecked]
      first
        | exact ofInt_ok _ _ _
        | simp [Res.Ok, Val.has, conTys, Val.hasAll]
  -- neg, bnot, not
  iterate 2
    · simp at h; subst h
      obtain ⟨v, rfl, h1⟩ := hasAll_one hv
      obtain ⟨a, l, rfl⟩ := has_int h1
      simp [primEval, Res.Ok, ofInt_has]
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_bool h1
    simp [primEval, Res.Ok, ofBool_has]
  -- eq, ne
  iterate 2
    · split at h <;> simp at h
      subst h
      obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
      simp [primEval, Res.Ok, ofBool_has]
  · split at h <;> simp at h
    rename_i a b e; subst e; subst h
    obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨xs, hx, hxs⟩ := has_list h1
    obtain ⟨ys, hy, hys⟩ := has_list h2
    simp only [primEval, hx, hy, Res.Ok]
    exact ofList_has fun x hx => (List.mem_append.1 hx).elim (hxs x) (hys x)
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨xs, hx, hxs⟩ := has_list h1
    simp only [primEval, hx, Res.Ok]
    exact ofList_has fun x hx => hxs x (List.mem_reverse.1 hx)
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨xs, hx, hxs⟩ := has_list h1
    simp only [primEval, hx, Res.Ok, ofInt_has]
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨xs, hx, hxs⟩ := has_list h1
    obtain ⟨ss, hs⟩ := toStr_some hxs
    simp only [primEval, hx, hs, Res.Ok, ofStr_has]
  -- Conversions
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    simp only [primEval]; exact ofInt_ok _ _ _
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    simp only [primEval]; split <;> simp [Res.Ok, Val.has]
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_int h1
    simp only [primEval, Res.Ok, ofStr_has]
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    simp only [primEval, Res.Ok]
    refine ofList_has fun x hx => ?_
    obtain ⟨c, _, rfl⟩ := List.mem_map.1 hx
    exact ofStr_has _ _
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_string h1
    simp only [primEval, Res.Ok, ofInt_has]
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨a, l, rfl⟩ := has_int h1
    simp only [primEval, Res.Ok, ofStr_has]
  -- Locations
  · split at h <;> simp at h
    subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨c, l, vs, rfl⟩ := has_named h1
    simp [primEval, Res.Ok, Val.has]
  · split at h <;> simp at h
    subst h
    obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨l, rfl⟩ := has_loc h1
    obtain ⟨c, l', vs, rfl⟩ := has_named h2
    simp only [primEval, Res.Ok]
    exact relocate_has h2
  · simp at h; subst h
    obtain ⟨v, w, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨l, rfl⟩ := has_loc h1
    obtain ⟨m, rfl⟩ := has_loc h2
    simp only [primEval, Res.Ok, ofBool_has]
  · simp at h; subst h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    simpa only [primEval, Res.Ok] using h1
  -- The functions on strings
  · split at h <;> simp at h
    rename_i ts o e
    subst e; subst h
    have hs := str_sound cx.types cx.host o vs hv
    simp only [primEval]
    revert hs
    split <;> simp_all [StrOk, Res.Ok]
  -- A field
  · split at h <;> try simp at h
    rename_i e; subst e
    split at h <;> simp at h
    rename_i i k _ _ fs hd
    obtain ⟨a, hk⟩ := h
    obtain ⟨v, rfl, h1⟩ := hasAll_one hv
    obtain ⟨c, l, vs, rfl⟩ := has_named h1
    obtain ⟨us, hc, hvs⟩ := has_con h1
    have : us = fs.map (·.2) := by
      cases c <;> simp [conTys, hd] at hc
      exact hc.2.symm
    subst this
    obtain ⟨w, hw, hwt⟩ := hasAll_get hvs k (t := t) (by simp [hk])
    simp only [primEval, hw, Res.Ok, hwt]
  -- Maps
  · split at h <;> simp at h
    subst h
    have := hasAll_nil hv; subst this
    simp [primEval, Res.Ok, Val.has]
  · split at h <;> simp at h
    rename_i e; obtain ⟨rfl, hk⟩ := e; subst h
    obtain ⟨m, k, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨c, l, rfl, hc⟩ := key_con hk h2
    simp only [primEval, Res.Ok]
    exact mapGet_has c h1
  · split at h <;> simp at h
    rename_i e; obtain ⟨rfl, rfl, hk⟩ := e; subst h
    obtain ⟨m, k, x, rfl, h1, h2, h3⟩ := hasAll_three hv
    obtain ⟨c, l, rfl, hc⟩ := key_con hk h2
    simp only [primEval, Res.Ok, Val.mapSet, Val.has, Bool.and_eq_true, decide_eq_true_eq]
    exact ⟨⟨hc, h3⟩, mapRemove_has c h1⟩
  · split at h <;> simp at h
    rename_i e; obtain ⟨rfl, hk⟩ := e; subst h
    obtain ⟨m, k, rfl, h1, h2⟩ := hasAll_two hv
    obtain ⟨c, l, rfl, hc⟩ := key_con hk h2
    simp only [primEval, Res.Ok]
    exact mapRemove_has c h1
  · simp at h

end Pact
