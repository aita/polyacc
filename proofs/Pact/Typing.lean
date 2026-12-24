import Pact.Eval
/-!
# Types of values and patterns
-/
namespace Pact

/-- The types of the arguments of `c` in values of type `t`; none if no value of `t` is made with `c`.
(`sub_tys` in `exhaust.rs`.) -/
def conTys (D : Decls) : Ty → Con → Option (List Ty)
  | .unit, .unit => some []
  | .bool, .bool _ => some []
  | .int, .int _ => some []
  | .string, .str _ => some []
  | .tuple ts, .tuple n => if n = ts.length then some ts else none
  | .list _, .nil => some []
  | .list t, .cons => some [t, .list t]
  | .option _, .none => some []
  | .option t, .some => some [t]
  | .named i, .variant j k => if i = j then
      match D[i]? with
      | some (.variant _ cs _) => cs[k]?.map (·.args)
      | _ => none
    else none
  | .named i, .record j => if i = j then
      match D[i]? with
      | some (.record _ fs) => some (fs.map (·.2))
      | _ => none
    else none
  | _, _ => none

/-- `int`, `string`, `bool` and enum types: the keys of a `Map` -/
def isKey (D : Decls) : Ty → Bool
  | .int | .string | .bool => true
  | .named i => match D[i]? with
    | some (.variant _ cs _) => cs.all (·.args.isEmpty)
    | _ => false
  | _ => false

mutual
/-- `v` is a value of type `t` -/
def Val.has (D : Decls) : Val → Ty → Bool
  | .con c _ vs, t => match conTys D t c with
    | some ts => Val.hasAll D vs ts
    | none => false
  | .float _, t => t = .float
  | .loc _, t => t = .loc
  | .mapNil, t => match t with
    | .map _ _ => true
    | _ => false
  | .mapCons k v r, t => match t with
    | .map kt vt => decide (conTys D kt k = some []) && v.has D vt && r.has D (.map kt vt)
    | _ => false
def Val.hasAll (D : Decls) : List Val → List Ty → Bool
  | [], [] => true
  | v :: vs, t :: ts => v.has D t && Val.hasAll D vs ts
  | _, _ => false
end

mutual
/-- `p` is a pattern for values of type `t`: `Γ` with its variables. (Whether it has the type: `fits` in `exhaust.rs`.) -/
def Pat.ctx (D : Decls) : Pat → Ty → Scope Ty → Option (Scope Ty)
  | .wild, _, Γ => some Γ
  | .var x, t, Γ => some ((x, t) :: Γ)
  | .as x p, t, Γ => p.ctx D t ((x, t) :: Γ)
  | .con c ps, t, Γ => match conTys D t c with
    | some ts => Pat.ctxAll D ps ts Γ
    | none => none
def Pat.ctxAll (D : Decls) : List Pat → List Ty → Scope Ty → Option (Scope Ty)
  | [], [], Γ => some Γ
  | p :: ps, t :: ts, Γ => match p.ctx D t Γ with
    | some Γ' => Pat.ctxAll D ps ts Γ'
    | none => none
  | _, _, _ => none
end

/-- A variant type whose values carry a location -/
def isNode (D : Decls) (i : Nat) : Bool :=
  match D[i]? with
  | some (.variant _ _ enum) => !enum
  | _ => false

/-- The types that `==` compares -/
def comparable (D : Decls) : Ty → Bool
  | .int | .float | .bool | .string | .unit => true
  | .named i => match D[i]? with
    | some (.variant _ _ enum) => enum
    | _ => false
  | _ => false

/-- The types of the operands of a function on strings, and of its result -/
def strTy : StrPrim → List Ty × Ty
  | .len => ([.string], .int)
  | .contains | .startsWith | .endsWith => ([.string, .string], .bool)
  | .slice => ([.string, .int, .int], .string)
  | .replace => ([.string, .string, .string], .string)
  | .trim | .trimStart | .trimEnd | .lower | .upper | .unescape => ([.string], .string)
  | .split => ([.string, .string], .list .string)
  | .join => ([.list .string, .string], .string)
  | .parseBase => ([.string, .int], .int)
  | .parseHex => ([.string], .float)
  | .intToFloat => ([.int], .float)
  | .floatToString => ([.float], .string)

/-- The type of the result of a built-in function -/
def primTy (D : Decls) (o : Prim) (ts : List Ty) : Option Ty :=
  match o, ts with
  | .add, [.int, .int] | .sub, [.int, .int] | .mul, [.int, .int] | .div, [.int, .int] | .rem, [.int, .int]
  | .band, [.int, .int] | .bor, [.int, .int] | .bxor, [.int, .int] | .shl, [.int, .int] | .shr, [.int, .int] => some .int
  | .lt, [.int, .int] | .le, [.int, .int] | .gt, [.int, .int] | .ge, [.int, .int] => some .bool
  | .neg, [.int] | .bnot, [.int] => some .int
  | .not, [.bool] => some .bool
  | .eq, [a, b] | .ne, [a, b] => if a = b ∧ comparable D a then some .bool else none
  | .append, [.list a, .list b] => if a = b then some (.list a) else none
  | .reverse, [.list a] => some (.list a)
  | .len, [.list _] => some .int
  | .concat, [.list .string] => some .string
  | .parseInt, [.string] => some .int
  | .parseFloat, [.string] => some .float
  | .intToString, [.int] => some .string
  | .chars, [.string] => some (.list .string)
  | .charCode, [.string] => some .int
  | .charOf, [.int] => some .string
  | .locOf, [.named i] => if isNode D i then some .loc else none
  | .at_, [.loc, .named i] => if isNode D i then some (.named i) else none
  | .sameStart, [.loc, .loc] => some .bool
  | .trace, [t] => some t
  | .str o, ts => if ts = (strTy o).1 then some (strTy o).2 else none
  | .field i k, [.named j] => if i = j then
      match D[i]? with
      | some (.record _ fs) => fs[k]?.map (·.2)
      | _ => none
    else none
  | .mapEmpty k v, [] => if isKey D k then some (.map k v) else none
  | .mapGet, [.map k v, k'] => if k = k' ∧ isKey D k then some (.option v) else none
  | .mapSet, [.map k v, k', v'] => if k = k' ∧ v = v' ∧ isKey D k then some (.map k v) else none
  | .mapRemove, [.map k v, k'] => if k = k' ∧ isKey D k then some (.map k v) else none
  | _, _ => none

end Pact
