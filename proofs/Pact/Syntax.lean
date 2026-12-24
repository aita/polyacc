/-!
# Pact: types, values, patterns, expressions, programs

The typed AST of `src/elab/texpr.rs`, with fewer forms. What a value is made with, a literal or a
constructor, is one type `Con`; so a list pattern `[p, ..q]`, a tuple expression and a `bool` value
are all "a `Con` applied to arguments", as in `src/elab/exhaust.rs`. The README lists how each form of
the source is written here.
-/
namespace Pact

structure Pos where
  line : Nat
  col : Nat
  off : Nat
  deriving DecidableEq, Repr, Inhabited

/-- A source range, the values of type `loc` -/
structure Loc where
  start : Pos
  stop : Pos
  deriving DecidableEq, Repr, Inhabited

inductive Ty where
  | int | float | bool | string | loc | unit
  | named (id : Nat)
  | list (t : Ty)
  | option (t : Ty)
  | map (k v : Ty)
  | tuple (ts : List Ty)
  deriving Repr, Inhabited

mutual
def Ty.decEq : (a b : Ty) → Decidable (a = b)
  | .int, b => by cases b <;> first | exact isTrue rfl | exact isFalse nofun
  | .float, b => by cases b <;> first | exact isTrue rfl | exact isFalse nofun
  | .bool, b => by cases b <;> first | exact isTrue rfl | exact isFalse nofun
  | .string, b => by cases b <;> first | exact isTrue rfl | exact isFalse nofun
  | .loc, b => by cases b <;> first | exact isTrue rfl | exact isFalse nofun
  | .unit, b => by cases b <;> first | exact isTrue rfl | exact isFalse nofun
  | .named i, b => match b with
    | .named j => if h : i = j then isTrue (h ▸ rfl) else isFalse (fun e => h (Ty.named.inj e))
    | .int | .float | .bool | .string | .loc | .unit | .list _ | .option _ | .map _ _ | .tuple _ => isFalse nofun
  | .list s, b => match b with
    | .list t => match Ty.decEq s t with
      | isTrue h => isTrue (h ▸ rfl)
      | isFalse h => isFalse (fun e => h (Ty.list.inj e))
    | .int | .float | .bool | .string | .loc | .unit | .named _ | .option _ | .map _ _ | .tuple _ => isFalse nofun
  | .option s, b => match b with
    | .option t => match Ty.decEq s t with
      | isTrue h => isTrue (h ▸ rfl)
      | isFalse h => isFalse (fun e => h (Ty.option.inj e))
    | .int | .float | .bool | .string | .loc | .unit | .named _ | .list _ | .map _ _ | .tuple _ => isFalse nofun
  | .map k v, b => match b with
    | .map k' v' => match Ty.decEq k k', Ty.decEq v v' with
      | isTrue h, isTrue h' => isTrue (h ▸ h' ▸ rfl)
      | isFalse h, _ => isFalse (fun e => h (Ty.map.inj e).1)
      | _, isFalse h => isFalse (fun e => h (Ty.map.inj e).2)
    | .int | .float | .bool | .string | .loc | .unit | .named _ | .list _ | .option _ | .tuple _ => isFalse nofun
  | .tuple ss, b => match b with
    | .tuple ts => match Ty.decEqs ss ts with
      | isTrue h => isTrue (h ▸ rfl)
      | isFalse h => isFalse (fun e => h (Ty.tuple.inj e))
    | .int | .float | .bool | .string | .loc | .unit | .named _ | .list _ | .option _ | .map _ _ => isFalse nofun
def Ty.decEqs : (a b : List Ty) → Decidable (a = b)
  | [], [] => isTrue rfl
  | [], _ :: _ => isFalse nofun
  | _ :: _, [] => isFalse nofun
  | a :: as, b :: bs => match Ty.decEq a b, Ty.decEqs as bs with
    | isTrue h, isTrue h' => isTrue (h ▸ h' ▸ rfl)
    | isFalse h, _ => isFalse (fun e => h (List.cons.inj e).1)
    | _, isFalse h => isFalse (fun e => h (List.cons.inj e).2)
end

instance : DecidableEq Ty := Ty.decEq

/-- A constructor of a variant type -/
structure CtorDef where
  name : String
  args : List Ty
  /-- The names of the arguments of `C { a: A, ... }` -/
  labels : Option (List String) := none
  /-- The index of a field `loc: loc`: it is the constructor's location -/
  ownLoc : Option Nat := none

inductive TypeDef where
  | variant (name : String) (ctors : List CtorDef) (enum : Bool)
  | record (name : String) (fields : List (String × Ty))

/-- The `type` declarations. `Ty.named i` is the i-th -/
abbrev Decls := List TypeDef

/-- What a value or pattern is made with -/
inductive Con where
  | unit
  | bool (b : Bool)
  | int (n : Int64)
  | str (s : String)
  /-- A tuple of n parts -/
  | tuple (n : Nat)
  /-- Constructor `ctor` of type `ty` -/
  | variant (ty ctor : Nat)
  | record (ty : Nat)
  | nil | cons
  | none | some
  deriving DecidableEq, Repr, Inhabited

/-- A value. A `Map` is a chain of entries with distinct keys -/
inductive Val where
  /-- `l`: the location that values of variant types carry. In others it means nothing -/
  | con (c : Con) (l : Loc) (args : List Val)
  | float (f : Float)
  | loc (l : Loc)
  | mapNil
  | mapCons (k : Con) (v : Val) (rest : Val)
  deriving Repr, Inhabited

inductive Pat where
  | wild
  | var (x : String)
  /-- `x @ p` -/
  | as (x : String) (p : Pat)
  | con (c : Con) (args : List Pat)
  deriving Repr, Inhabited

/-- Built-in functions on strings, and conversions that `Prim` does not have -/
inductive StrPrim where
  | len | contains | startsWith | endsWith | slice | replace
  | trim | trimStart | trimEnd | lower | upper
  | split | join
  | unescape | parseBase | parseHex
  | intToFloat | floatToString
  deriving DecidableEq, Repr

/-- Built-in functions and operators that evaluate all their operands -/
inductive Prim where
  | add | sub | mul | neg | div | rem
  | band | bor | bxor | bnot | shl | shr
  | lt | le | gt | ge
  | eq | ne | not
  | append | concat | reverse | len
  | parseInt | parseFloat | intToString | chars | charCode | charOf
  | locOf | at_ | sameStart
  | trace
  | str (o : StrPrim)
  /-- Field k of record type `ty` -/
  | field (ty k : Nat)
  | mapEmpty (k v : Ty) | mapGet | mapSet | mapRemove
  deriving DecidableEq, Repr

inductive Level where
  | none | warning | error
  deriving DecidableEq, Repr

mutual
inductive Expr where
  /-- A local variable. An action's slot i is the variable `#i`, its location `$loc(x)` is `@i` -/
  | var (x : String)
  /-- A value of type `t` made with `c` -/
  | con (c : Con) (t : Ty) (args : Exprs)
  | float (f : Float)
  /-- `$loc` -/
  | here
  | prim (o : Prim) (args : Exprs)
  /-- A `fn` -/
  | call (f : Nat) (args : Exprs)
  | extern (i : Nat) (args : Exprs)
  /-- An operation of the effect of handler `h`, whose clause is the function `f` -/
  | op (h f : Nat) (args : Exprs)
  | ite (c a b : Expr)
  /-- `t` is the type of the result -/
  | mtch (t : Ty) (s : Expr) (arms : Arms)
  | fail (t : Ty) (m l : Expr)
  /-- `error(d, m, loc: l)` and the like; `d` is an `Option<Diagnostic>` -/
  | report (lv : Level) (d m l : Expr)
inductive Exprs where
  | nil
  | cons (e : Expr) (es : Exprs)
inductive Arms where
  | nil
  | plain (p : Pat) (body : Expr) (rest : Arms)
  | guarded (p : Pat) (guard body : Expr) (rest : Arms)
end

instance : Inhabited Expr := ⟨.here⟩

/-- `let p = a in b` -/
def Expr.let_ (t : Ty) (p : Pat) (a b : Expr) : Expr := .mtch t a (.plain p b .nil)

def Exprs.ofList : List Expr → Exprs
  | [] => .nil
  | e :: es => .cons e (.ofList es)

def Exprs.length : Exprs → Nat
  | .nil => 0
  | .cons _ es => es.length + 1

/-- The arms' patterns that count toward exhaustiveness -/
def Arms.unguarded : Arms → List Pat
  | .nil => []
  | .plain p _ rest => p :: rest.unguarded
  | .guarded _ _ _ rest => rest.unguarded

structure Fun where
  name : String
  params : List (String × Ty)
  ret : Ty
  body : Expr

structure Extern where
  params : List Ty
  ret : Ty

/-- What the bodies of a spec refer to. The clauses of handlers are functions whose first parameter
is the state and which return a pair: the operation's result and the new state -/
structure Program where
  types : Decls
  /-- The variant type `Diagnostic`, if the spec declares diagnostics -/
  diagnostic : Option Nat := none
  externs : List Extern := []
  /-- The types of the handlers' states -/
  states : List Ty := []
  funs : List Fun

end Pact
