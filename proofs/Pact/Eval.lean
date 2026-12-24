import Pact.Syntax
import Pact.Strings
/-!
# Evaluation

`eval` is the tree evaluator of `src/interp`: an evaluator of expressions, given what a call of a
function does (`K`). `Pact/Total.lean` ties the knot. A result is a value, an error of the kinds that
DESIGN.md documents (`Err`), or `stuck`: where the interpreter has `unreachable!`. Soundness says that
`stuck` does not happen.
-/
namespace Pact

/-- The errors of DESIGN.md §3.5, reported at the rule being reduced -/
inductive Err where
  | divZero
  | divOverflow
  | shiftCount (n : Int64)
  | invalidInt (s : String)
  | intRange (s : String)
  | invalidFloat (s : String)
  | badBase (n : Int64)
  | invalidEscape (s : String)
  /-- `fail(m, loc: l)` -/
  | user (m : String)
  /-- An extern function raised an error -/
  | host (m : String)
  deriving DecidableEq, Repr

/-- As `ty_py_repr` of the runtimes -/
def pyRepr (s : String) : String :=
  let q := if s.contains '\'' && !s.contains '"' then '"' else '\''
  let hex (n : Nat) := String.ofList [Nat.digitChar (n / 16), Nat.digitChar (n % 16)]
  let esc (c : Char) : String :=
    if c == '\\' then "\\\\" else if c == '\n' then "\\n" else if c == '\t' then "\\t"
    else if c == '\r' then "\\r" else if c == q then "\\" ++ c.toString
    else if c.toNat < 32 || c.toNat == 127 then "\\x" ++ hex c.toNat else c.toString
  q.toString ++ String.join (s.toList.map esc) ++ q.toString

def Err.message : Err → String
  | .divZero => "division by zero"
  | .divOverflow => "integer overflow in division"
  | .shiftCount n => s!"shift count out of range: {n}"
  | .invalidInt s => "parse_int: invalid integer " ++ pyRepr s
  | .intRange s => "parse_int: integer out of range " ++ pyRepr s
  | .invalidFloat s => "parse_float: invalid float " ++ pyRepr s
  | .badBase n => s!"parse_int: the base {n} is not between 2 and 36"
  | .invalidEscape s => "unescape: invalid escape " ++ pyRepr s
  | .user m => m
  | .host m => m

/-- What `error(...)` and the like record -/
structure Report where
  level : Level
  diagnostic : Option Val
  message : String
  loc : Loc

inductive Res (α : Type) where
  | ok (a : α)
  | fail (e : Err) (at_ : Loc)
  | stuck

/-- What a computation gives: the reports in the order they are made, and a result -/
structure Out (α : Type) where
  log : List Report
  res : Res α

/-- A computation on the states of the handlers. One that fails has no new states: who runs it goes on
with those it had before -/
def M (α : Type) := List Val → Out (α × List Val)

namespace M

def pure (a : α) : M α := fun s => ⟨[], .ok (a, s)⟩

def bind (m : M α) (f : α → M β) : M β := fun s =>
  match m s with
  | ⟨w, .ok (a, s')⟩ =>
    let r := f a s'
    ⟨w ++ r.log, r.res⟩
  | ⟨w, .fail e l⟩ => ⟨w, .fail e l⟩
  | ⟨w, .stuck⟩ => ⟨w, .stuck⟩

instance : Monad M where
  pure := M.pure
  bind := M.bind

def fail (e : Err) (l : Loc) : M α := fun _ => ⟨[], .fail e l⟩
def stuck : M α := fun _ => ⟨[], .stuck⟩
def emit (r : Report) : M Unit := fun s => ⟨[r], .ok ((), s)⟩
def getState (h : Nat) : M Val := fun s =>
  match s[h]? with
  | some v => ⟨[], .ok (v, s)⟩
  | none => ⟨[], .stuck⟩
def setState (h : Nat) (v : Val) : M Unit := fun s => ⟨[], .ok ((), s.set h v)⟩

def ofRes : Res α → M α
  | .ok a => M.pure a
  | .fail e l => fail e l
  | .stuck => stuck

end M

/-! ### Values -/

namespace Val
def ofUnit : Val := .con .unit default []
def ofBool (b : Bool) : Val := .con (.bool b) default []
def ofInt (n : Int64) : Val := .con (.int n) default []
def ofStr (s : String) : Val := .con (.str s) default []
def ofOption : Option Val → Val
  | none => .con .none default []
  | some v => .con .some default [v]
def ofList : List Val → Val
  | [] => .con .nil default []
  | v :: vs => .con .cons default [v, ofList vs]

/-- The elements of a list value -/
def toList : Val → Option (List Val)
  | .con .nil _ [] => some []
  | .con .cons _ [x, xs] => xs.toList.map (x :: ·)
  | _ => none

def toStr : Val → Option String
  | .con (.str s) _ [] => some s
  | _ => none

mutual
/-- The number of constructors and other parts of the value -/
def size : Val → Nat
  | .con _ _ vs => sizes vs + 1
  | .mapCons _ v r => v.size + r.size + 1
  | .float _ | .loc _ | .mapNil => 1
def sizes : List Val → Nat
  | [] => 0
  | v :: vs => v.size + sizes vs
end

mutual
/-- `==`: structural, without the locations of constructors -/
def equals : Val → Val → Bool
  | .con c _ vs, .con d _ ws => decide (c = d) && equalsAll vs ws
  | .float a, .float b => a == b
  | .loc a, .loc b => decide (a = b)
  | _, _ => false
def equalsAll : List Val → List Val → Bool
  | [], [] => true
  | v :: vs, w :: ws => v.equals w && equalsAll vs ws
  | _, _ => false
end

/-! Persistent maps, as association lists: `set` puts a key in front and removes it behind -/

def mapGet (k : Con) : Val → Option Val
  | .mapCons k' v r => if k = k' then some v else r.mapGet k
  | _ => none
def mapRemove (k : Con) : Val → Val
  | .mapCons k' v r => if k = k' then r.mapRemove k else .mapCons k' v (r.mapRemove k)
  | m => m
def mapSet (m : Val) (k : Con) (v : Val) : Val := .mapCons k v (m.mapRemove k)
end Val

/-! ### Built-in functions -/

/-- The index of the constructor's own `loc: loc` field -/
def ownLoc (D : Decls) : Con → Option Nat
  | .variant ty k => match D[ty]? with
    | some (.variant _ cs _) => match cs[k]? with
      | some c => match c.ownLoc with
        | some j => if c.args[j]? = some .loc then some j else none
        | none => none
      | none => none
    | _ => none
  | _ => none

/-- Whether values made with `c` carry a location: those of variant types but enums -/
def carries (D : Decls) : Con → Bool
  | .variant ty _ => match D[ty]? with
    | some (.variant _ _ enum) => !enum
    | _ => false
  | _ => false

/-- The location of a value made at `here`; always the same one where it means nothing -/
def conLoc (D : Decls) (c : Con) (here : Loc) (args : List Val) : Loc :=
  if carries D c then
    match ownLoc D c with
    | some j => match args[j]? with
      | some (.loc l) => l
      | _ => here
    | none => here
  else default

/-- `at(l, v)` -/
def relocate (D : Decls) (l : Loc) (c : Con) (args : List Val) : Val :=
  match ownLoc D c with
  | some j => .con c l (args.set j (.loc l))
  | none => .con c l args

def isDigits (cs : List Char) : Bool := !cs.isEmpty && cs.all Char.isDigit

def digitsToNat (cs : List Char) : Nat := cs.foldl (fun n c => n * 10 + (c.toNat - 48)) 0

def parseInt (s : String) : Except Err Int64 :=
  let (neg, ds) := match s.toList with
    | '-' :: ds => (true, ds)
    | ds => (false, ds)
  if !isDigits ds then .error (.invalidInt s)
  else
    let n : Int := if neg then -(digitsToNat ds : Int) else digitsToNat ds
    if -2 ^ 63 ≤ n ∧ n < 2 ^ 63 then .ok (Int64.ofInt n) else .error (.intRange s)

def parseBase (s : String) (base : Int64) : Except Err Int64 :=
  if base < 2 ∨ 36 < base then .error (.badBase base)
  else
    let (neg, ds) := match s.toList with
      | '-' :: ds => (true, ds)
      | ds => (false, ds)
    match Strings.number base.toInt.toNat ds with
    | none => .error (.invalidInt s)
    | some n =>
      let n : Int := if neg then -(n : Int) else n
      if -2 ^ 63 ≤ n ∧ n < 2 ^ 63 then .ok (Int64.ofInt n) else .error (.intRange s)

def charOf (n : Int64) : String :=
  let k := n.toInt
  if 0 ≤ k ∧ k.toNat.isValidChar then (Char.ofNat k.toNat).toString else "\uFFFD"

/-- The operators on two integers that cannot fail -/
def intPure (a b : Int64) : Prim → Option Con
  | .add => some (.int (a + b))
  | .sub => some (.int (a - b))
  | .mul => some (.int (a * b))
  | .band => some (.int (a &&& b))
  | .bor => some (.int (a ||| b))
  | .bxor => some (.int (a ^^^ b))
  | .lt => some (.bool (a < b))
  | .le => some (.bool (a ≤ b))
  | .gt => some (.bool (b < a))
  | .ge => some (.bool (b ≤ a))
  | _ => none

/-- The operators on two integers that check their operands -/
def intChecked (a b : Int64) : Prim → Option (Except Err Int64)
  | .div => some (if b = 0 then .error .divZero else if a = Int64.minValue ∧ b = -1 then .error .divOverflow else .ok (a / b))
  | .rem => some (if b = 0 then .error .divZero else .ok (a % b))
  | .shl => some (if 0 ≤ b ∧ b < 64 then .ok (a <<< b) else .error (.shiftCount b))
  | .shr => some (if 0 ≤ b ∧ b < 64 then .ok (a >>> b) else .error (.shiftCount b))
  | _ => none

/-- What the program around the spec provides -/
structure Host where
  extern : Nat → List Val → Except String Val
  /-- The level of a report: of this diagnostic, at this default level (`Levels`, `-W`, `--werror`) -/
  level : Option Val → Level → Level
  /-- The value of a decimal number: how it is rounded is not modeled -/
  parseFloat : String → Option Float
  /-- The same of a hexadecimal one, and the shortest decimal number for a float -/
  parseHex : String → Option Float
  floatToString : Float → String

/-- Where an expression is evaluated -/
structure Cx where
  types : Decls
  host : Host
  /-- `$loc`, also in the functions that the action calls -/
  here : Loc

def Res.ofInt (at_ : Loc) : Except Err Int64 → Res Val
  | .ok n => .ok (.ofInt n)
  | .error e => .fail e at_

/-- The functions on strings; none if the operands are not of their types -/
def strEval (host : Host) (o : StrPrim) (vs : List Val) : Option (Except Err Val) :=
  let ofChars (cs : List Char) : Option (Except Err Val) := some (.ok (.ofStr (String.ofList cs)))
  match o, vs with
  | .len, [.con (.str s) _ _] => some (.ok (.ofInt (Int64.ofNat s.toList.length)))
  | .contains, [.con (.str s) _ _, .con (.str t) _ _] => some (.ok (.ofBool (Strings.contains t.toList s.toList)))
  | .startsWith, [.con (.str s) _ _, .con (.str t) _ _] => some (.ok (.ofBool (t.toList.isPrefixOf s.toList)))
  | .endsWith, [.con (.str s) _ _, .con (.str t) _ _] => some (.ok (.ofBool (t.toList.isSuffixOf s.toList)))
  | .slice, [.con (.str s) _ _, .con (.int i) _ _, .con (.int j) _ _] => ofChars (Strings.slice s.toList i j)
  | .replace, [.con (.str s) _ _, .con (.str a) _ _, .con (.str b) _ _] =>
    ofChars (if a.toList.isEmpty then s.toList else Strings.replace a.toList b.toList 0 s.toList)
  | .trim, [.con (.str s) _ _] => ofChars (Strings.trimEnd (Strings.trimStart s.toList))
  | .trimStart, [.con (.str s) _ _] => ofChars (Strings.trimStart s.toList)
  | .trimEnd, [.con (.str s) _ _] => ofChars (Strings.trimEnd s.toList)
  | .lower, [.con (.str s) _ _] => ofChars (s.toList.map Strings.lower)
  | .upper, [.con (.str s) _ _] => ofChars (s.toList.map Strings.upper)
  | .split, [.con (.str s) _ _, .con (.str t) _ _] =>
    let parts := if t.toList.isEmpty then [s.toList] else Strings.split t.toList 0 [] s.toList
    some (.ok (.ofList (parts.map fun cs => .ofStr (String.ofList cs))))
  | .join, [a, .con (.str t) _ _] => (a.toList.bind (·.mapM Val.toStr)).map fun ss => .ok (.ofStr (t.intercalate ss))
  | .unescape, [.con (.str s) _ _] => some (match Strings.unescape s.toList.length s.toList with
    | .ok cs => .ok (.ofStr (String.ofList cs))
    | .error cs => .error (.invalidEscape (String.ofList ('\\' :: cs))))
  | .parseBase, [.con (.str s) _ _, .con (.int b) _ _] => some ((parseBase s b).map .ofInt)
  | .parseHex, [.con (.str s) _ _] => some (match host.parseHex s with
    | some f => .ok (.float f)
    | none => .error (.invalidFloat s))
  | .intToFloat, [.con (.int n) _ _] => some (.ok (.float n.toFloat))
  | .floatToString, [.float f] => some (.ok (.ofStr (host.floatToString f)))
  | _, _ => none

def primEval (cx : Cx) (o : Prim) (vs : List Val) : Res Val :=
  match o, vs with
  | .neg, [.con (.int a) _ _] => .ok (.ofInt (-a))
  | .bnot, [.con (.int a) _ _] => .ok (.ofInt (~~~a))
  | .not, [.con (.bool b) _ _] => .ok (.ofBool (!b))
  | .eq, [a, b] => .ok (.ofBool (a.equals b))
  | .ne, [a, b] => .ok (.ofBool (!a.equals b))
  | .append, [a, b] => match a.toList, b.toList with
    | some xs, some ys => .ok (.ofList (xs ++ ys))
    | _, _ => .stuck
  | .reverse, [a] => match a.toList with
    | some xs => .ok (.ofList xs.reverse)
    | none => .stuck
  | .len, [a] => match a.toList with
    | some xs => .ok (.ofInt (Int64.ofNat xs.length))
    | none => .stuck
  | .concat, [a] => match a.toList with
    | some xs => match xs.mapM Val.toStr with
      | some ss => .ok (.ofStr (String.join ss))
      | none => .stuck
    | none => .stuck
  | .parseInt, [.con (.str s) _ _] => .ofInt cx.here (parseInt s)
  | .parseFloat, [.con (.str s) _ _] => match cx.host.parseFloat s with
    | some f => .ok (.float f)
    | none => .fail (.invalidFloat s) cx.here
  | .intToString, [.con (.int a) _ _] => .ok (.ofStr (toString a))
  | .chars, [.con (.str s) _ _] => .ok (.ofList (s.toList.map fun c => .ofStr c.toString))
  | .charCode, [.con (.str s) _ _] => .ok (.ofInt (match s.toList with
    | c :: _ => Int64.ofNat c.toNat
    | [] => -1))
  | .charOf, [.con (.int a) _ _] => .ok (.ofStr (charOf a))
  | .locOf, [.con _ l _] => .ok (.loc l)
  | .at_, [.loc l, .con c _ args] => .ok (relocate cx.types l c args)
  | .sameStart, [.loc l, .loc m] => .ok (.ofBool (l.start = m.start))
  | .trace, [v] => .ok v
  | .str o, vs => match strEval cx.host o vs with
    | some (.ok v) => .ok v
    | some (.error e) => .fail e cx.here
    | none => .stuck
  | .field _ k, [.con _ _ vs] => match vs[k]? with
    | some v => .ok v
    | none => .stuck
  | .mapEmpty _ _, [] => .ok .mapNil
  | .mapGet, [m, .con k _ _] => .ok (.ofOption (m.mapGet k))
  | .mapSet, [m, .con k _ _, v] => .ok (m.mapSet k v)
  | .mapRemove, [m, .con k _ _] => .ok (m.mapRemove k)
  | o, [.con (.int a) _ _, .con (.int b) _ _] => match intPure a b o with
    | some c => .ok (.con c default [])
    | none => match intChecked a b o with
      | some r => .ofInt cx.here r
      | none => .stuck
  | _, _ => .stuck

/-! ### Variables and patterns -/

/-- The variables in scope, innermost first -/
abbrev Scope (α : Type) := List (String × α)

def look : Scope α → String → Option α
  | [], _ => none
  | (y, a) :: σ, x => if x = y then some a else look σ x

/-- With the parameters `xs` bound to `as` -/
def binds : List String → List α → Scope α → Scope α
  | x :: xs, a :: as, σ => binds xs as ((x, a) :: σ)
  | _, _, σ => σ

mutual
/-- Match a value: `ρ` with the variables of the pattern, or none if it does not match -/
def Pat.bind : Pat → Val → Scope Val → Option (Scope Val)
  | .wild, _, ρ => some ρ
  | .var x, v, ρ => some ((x, v) :: ρ)
  | .as x p, v, ρ => p.bind v ((x, v) :: ρ)
  | .con c ps, .con d _ vs, ρ => if c = d then Pat.bindAll ps vs ρ else none
  | .con _ _, _, _ => none
def Pat.bindAll : List Pat → List Val → Scope Val → Option (Scope Val)
  | [], [], ρ => some ρ
  | p :: ps, v :: vs, ρ => match p.bind v ρ with
    | some ρ' => Pat.bindAll ps vs ρ'
    | none => none
  | _, _, _ => none
end

/-! ### Expressions -/

/-- What a call of function f does -/
abbrev Calls := Nat → List Val → M Val

/-- An operation: the clause `f` on the current state and the arguments, and its new state is kept -/
def perform (K : Calls) (h f : Nat) (vs : List Val) : M Val := do
  let r ← K f ((← M.getState h) :: vs)
  match r with
  | .con (.tuple 2) _ [x, s] => do
    M.setState h s
    return x
  | _ => M.stuck

/-- An error of the spec's own: a message and where it is -/
def failAt : Val → Val → M α
  | .con (.str s) _ _, .loc l => M.fail (.user s) l
  | _, _ => M.stuck

/-- A report of this diagnostic: the message and the location, evaluated by `rest`, only if it is kept -/
def reportOf (cx : Cx) (lv : Level) (d : Option Val) (rest : M (Val × Val)) : M Val :=
  if cx.host.level d lv = .none then pure .ofUnit else do
    match ← rest with
    | (.con (.str s) _ _, .loc l) => do
      M.emit ⟨cx.host.level d lv, d, s, l⟩
      return .ofUnit
    | _ => M.stuck

/-- The end of a report, after its diagnostic: `d` is an option -/
def report (cx : Cx) (lv : Level) (d : Val) (rest : M (Val × Val)) : M Val :=
  match d with
  | .con .none _ _ => reportOf cx lv none rest
  | .con .some _ [d] => reportOf cx lv (some d) rest
  | _ => M.stuck

mutual
def eval (cx : Cx) (K : Calls) (ρ : Scope Val) : Expr → M Val
  | .var x => match look ρ x with
    | some v => pure v
    | none => M.stuck
  | .con c _ es => do
    let vs ← evals cx K ρ es
    return .con c (conLoc cx.types c cx.here vs) vs
  | .float f => return .float f
  | .here => return .loc cx.here
  | .prim o es => do
    let vs ← evals cx K ρ es
    M.ofRes (primEval cx o vs)
  | .call f es => do
    let vs ← evals cx K ρ es
    K f vs
  | .extern i es => do
    let vs ← evals cx K ρ es
    match cx.host.extern i vs with
    | .ok v => return v
    | .error m => M.fail (.host m) cx.here
  | .op h f es => do
    let vs ← evals cx K ρ es
    perform K h f vs
  | .ite c a b => do
    match ← eval cx K ρ c with
    | .con (.bool true) _ _ => eval cx K ρ a
    | .con (.bool false) _ _ => eval cx K ρ b
    | _ => M.stuck
  | .mtch _ s arms => do
    let v ← eval cx K ρ s
    evalArms cx K ρ v arms
  | .fail _ m l => do
    let m ← eval cx K ρ m
    let l ← eval cx K ρ l
    failAt m l
  | .report lv d m l => do
    let d ← eval cx K ρ d
    report cx lv d (do
      let m ← eval cx K ρ m
      let l ← eval cx K ρ l
      return (m, l))
/-- From left to right -/
def evals (cx : Cx) (K : Calls) (ρ : Scope Val) : Exprs → M (List Val)
  | .nil => return []
  | .cons e es => do
    let v ← eval cx K ρ e
    let vs ← evals cx K ρ es
    return v :: vs
/-- The first arm whose pattern matches `v` and whose guard, if it has one, holds -/
def evalArms (cx : Cx) (K : Calls) (ρ : Scope Val) (v : Val) : Arms → M Val
  | .nil => M.stuck
  | .plain p e rest => match p.bind v ρ with
    | some ρ' => eval cx K ρ' e
    | none => evalArms cx K ρ v rest
  | .guarded p g e rest => match p.bind v ρ with
    | some ρ' => do
      match ← eval cx K ρ' g with
      | .con (.bool true) _ _ => eval cx K ρ' e
      | .con (.bool false) _ _ => evalArms cx K ρ v rest
      | _ => M.stuck
    | none => evalArms cx K ρ v rest
end

/-- The body of a function, on its arguments -/
def Fun.run (cx : Cx) (K : Calls) (F : Fun) (vs : List Val) : M Val :=
  if vs.length = F.params.length then eval cx K (binds (F.params.map (·.1)) vs []) F.body else M.stuck

/-! ### Laws of the monad -/

@[simp] theorem M.pure_eq (a : α) : (Pure.pure a : M α) = M.pure a := rfl
@[simp] theorem M.bind_eq (m : M α) (f : α → M β) : (m >>= f) = M.bind m f := rfl

theorem M.pure_bind (a : α) (f : α → M β) : M.bind (M.pure a) f = f a := by
  funext s; simp [M.bind, M.pure]

theorem M.bind_pure (m : M α) : M.bind m M.pure = m := by
  funext s
  simp only [M.bind, M.pure]
  split <;> simp_all

theorem M.bind_assoc (m : M α) (f : α → M β) (g : β → M γ) :
    M.bind (M.bind m f) g = M.bind m (fun a => M.bind (f a) g) := by
  funext s
  simp only [M.bind]
  rcases m s with ⟨w, _ | _ | _⟩ <;> simp only
  rename_i a
  rcases f a.1 a.2 with ⟨w', _ | _ | _⟩ <;> simp [List.append_assoc]

@[simp] theorem M.fail_bind (e : Err) (l : Loc) (f : α → M β) : M.bind (M.fail e l) f = M.fail e l := rfl
@[simp] theorem M.stuck_bind (f : α → M β) : M.bind M.stuck f = M.stuck := rfl

end Pact
