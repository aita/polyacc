import Lean.Data.Json
import Pact.RecursionSound
import Pact.OrPat
/-!
# Reading the IR of polypact

From the JSON of `polypact ir --json` (version 10, docs/IR.md) to a program of the model. This is the only
file that knows the form of the IR. Nothing here is proved: `tests/lean.rs` checks it, together with the
rest of the link, by comparing what programs evaluate to.
-/
namespace Link
open Lean (Json)
open Pact

/-- A `match` (or `let`): where it is, the type of the value matched, and the arms with whether each has a guard -/
structure Site where
  code : String
  ty : Ty
  arms : List (Pat × Bool)

/-- An expression outside of functions: an action, a guard or an initial state. `slots`: the types of its variables -/
structure Root where
  name : String
  slots : Scope Ty
  body : Expr
  ty : Ty

structure Spec where
  program : Program
  /-- By rule and alternative -/
  actions : Array (Array Root)
  guards : Array Root
  initial : Array Root
  sites : Array Site

/-- What is found on the way through an expression -/
structure Found where
  code : String := ""
  sites : Array Site := #[]
  slots : Scope Ty := []

abbrev Read := StateT Found (Except String)

/-- The function of each operation's clause: `clause e o` is that of operation o of effect e -/
structure Names where
  handler : Nat → Option Nat
  clause : Nat → Nat → Option Nat

def field (j : Json) (k : String) : Except String Json := j.getObjVal? k
def nat (j : Json) (k : String) : Except String Nat := do (← field j k).getNat?
def str (j : Json) (k : String) : Except String String := do (← field j k).getStr?
def arr (j : Json) (k : String) : Except String (Array Json) := do (← field j k).getArr?
def list (j : Json) (k : String) (f : Json → Except String α) : Except String (List α) := do (← arr j k).toList.mapM f
def bool (j : Json) (k : String) : Except String Bool := do (← field j k).getBool?

/-- The name of a variant: `"Name"`, or the `k` of an object -/
def kind (j : Json) : Except String String :=
  match j with
  | .str s => .ok s
  | _ => str j "k"

def int (j : Json) (k : String) : Except String Int64 := do
  let n ← (← field j k).getInt?
  if -2 ^ 63 ≤ n ∧ n < 2 ^ 63 then .ok (Int64.ofInt n) else .error s!"not a 64-bit integer: {n}"

/-- The float nearest to m * 10^(-e) -/
def decimal (m : Int) (e : Nat) : Float :=
  let f := Float.ofScientific m.natAbs true e
  if m < 0 then -f else f

def float (j : Json) : Except String Float :=
  match j with
  | .num n => .ok (decimal n.mantissa n.exponent)
  | .str "inf" => .ok (1.0 / 0.0)
  | _ => .error s!"not a float: {j.compress}"

partial def ty (j : Json) : Except String Ty := do
  match ← kind j with
  | "Int" => return .int
  | "Float" => return .float
  | "Bool" => return .bool
  | "String" => return .string
  | "Loc" => return .loc
  | "Unit" => return .unit
  | "Named" => return .named (← nat j "id")
  | "List" => return .list (← ty (← field j "elem"))
  | "Option" => return .option (← ty (← field j "elem"))
  | "Tuple" => return .tuple (← list j "elems" ty)
  | "Map" => return .map (← ty (← field j "key")) (← ty (← field j "value"))
  | k => throw s!"unknown type {k}"

partial def pat (j : Json) : Except String Pat := do
  let many (k : String) : Except String (List Pat) := do list j k pat
  match ← kind j with
  | "Wild" => return .wild
  | "Var" => return .var (← str j "name")
  | "As" => return .as (← str j "name") (← pat (← field j "pat"))
  | "Int" => return .con (.int (← int j "value")) []
  | "Str" => return .con (.str (← str j "value")) []
  | "Bool" => return .con (.bool (← bool j "value")) []
  | "Unit" => return .con .unit []
  | "Tuple" => let ps ← many "items"; return .con (.tuple ps.length) ps
  | "Ctor" => return .con (.variant (← nat j "type") (← nat j "ctor")) (← many "args")
  | "Record" => return .con (.record (← nat j "type")) (← many "fields")
  | "Nil" => return .con .nil []
  | "Cons" => return .con .cons [← pat (← field j "head"), ← pat (← field j "tail")]
  | "None" => return .con .none []
  | "Some" => return .con .some [← pat (← field j "value")]
  | k => throw s!"unknown pattern {k}"

/-- A pattern with alternatives: the forms of `pat`, and `Or` with the patterns `alts`. (The IR has none: `tests/lean.rs` makes them
from the source) -/
partial def surface (j : Json) : Except String SPat := do
  match ← kind j with
  | "Or" => return .or (← list j "alts" surface)
  | "As" => return .as (← str j "name") (← surface (← field j "pat"))
  | "Tuple" => let ps ← list j "items" surface; return .con (.tuple ps.length) ps
  | "Ctor" => return .con (.variant (← nat j "type") (← nat j "ctor")) (← list j "args" surface)
  | "Record" => return .con (.record (← nat j "type")) (← list j "fields" surface)
  | "Cons" => return .con .cons [← surface (← field j "head"), ← surface (← field j "tail")]
  | "Some" => return .con .some [← surface (← field j "value")]
  | _ => return plain (← pat j)
where
  plain : Pat → SPat
    | .var x => .var x
    | .con c _ => .con c []
    | _ => .wild

def level : String → Except String Level
  | "none" => .ok .none
  | "warning" => .ok .warning
  | "error" => .ok .error
  | l => .error s!"unknown level {l}"

/-- A built-in function; `t` is the type of the call, `args` of its arguments -/
def builtin (name : String) (t : Ty) (args : List Ty) : Except String Prim :=
  match name, t with
  | "parse_int", _ => .ok .parseInt
  | "parse_float", _ => .ok .parseFloat
  | "int_to_string", _ => .ok .intToString
  | "concat", _ => .ok .concat
  | "reverse", _ => .ok .reverse
  | "len", _ => .ok (if args = [.string] then .str .len else .len)
  | "contains", _ => .ok (.str .contains)
  | "starts_with", _ => .ok (.str .startsWith)
  | "ends_with", _ => .ok (.str .endsWith)
  | "slice", _ => .ok (.str .slice)
  | "replace", _ => .ok (.str .replace)
  | "trim", _ => .ok (.str .trim)
  | "trim_start", _ => .ok (.str .trimStart)
  | "trim_end", _ => .ok (.str .trimEnd)
  | "to_lower", _ => .ok (.str .lower)
  | "to_upper", _ => .ok (.str .upper)
  | "split", _ => .ok (.str .split)
  | "join", _ => .ok (.str .join)
  | "unescape", _ => .ok (.str .unescape)
  | "parse_int_base", _ => .ok (.str .parseBase)
  | "parse_hex_float", _ => .ok (.str .parseHex)
  | "int_to_float", _ => .ok (.str .intToFloat)
  | "float_to_string", _ => .ok (.str .floatToString)
  | "trace", _ => .ok .trace
  | "loc_of", _ => .ok .locOf
  | "same_start", _ => .ok .sameStart
  | "at", _ => .ok .at_
  | "chars", _ => .ok .chars
  | "char_code", _ => .ok .charCode
  | "char_of", _ => .ok .charOf
  | "map_empty", .map k v => .ok (.mapEmpty k v)
  | "map_get", _ => .ok .mapGet
  | "map_set", _ => .ok .mapSet
  | "map_remove", _ => .ok .mapRemove
  | _, _ => .error s!"unknown built-in function {name}"

def binary : String → Except String Prim
  | "eq" => .ok .eq | "ne" => .ok .ne
  | "add" => .ok .add | "sub" => .ok .sub | "mul" => .ok .mul | "div" => .ok .div | "rem" => .ok .rem
  | "bit_and" => .ok .band | "bit_or" => .ok .bor | "bit_xor" => .ok .bxor | "shl" => .ok .shl | "shr" => .ok .shr
  | "lt" => .ok .lt | "le" => .ok .le | "gt" => .ok .gt | "ge" => .ok .ge
  | op => .error s!"unknown operator {op}"

/-- The variable that stands for a slot, or for its location. The model has it in scope with this type -/
def slot (x : String) (t : Ty) : Read Expr := do
  let σ := (← get).slots
  match look σ x with
  | some u => if u = t then pure () else throw s!"{(← get).code}: two types for {x}"
  | none => modify fun s => { s with slots := (x, t) :: σ }
  return .var x

def prim (o : Prim) (es : List Expr) : Expr := .prim o (.ofList es)
def con (c : Con) (t : Ty) (es : List Expr) : Expr := .con c t (.ofList es)

partial def expr (N : Names) (j : Json) : Read Expr := do
  let t ← ty (← field j "ty")
  let sub (k : String) : Read Expr := do expr N (← field j k)
  let many (k : String) : Read (List Expr) := do (← arr j k).toList.mapM (expr N)
  match ← kind j with
  | "Slot" => slot s!"#{← nat j "slot"}" t
  | "Loc" => match ← field j "slot" with
    | .null => return .here
    | i => slot s!"@{← i.getNat?}" .loc
  | "Local" => return .var (← str j "name")
  | "Int" => return con (.int (← int j "value")) t []
  | "Float" => return .float (← float (← field j "value"))
  | "Str" => return con (.str (← str j "value")) t []
  | "Bool" => return con (.bool (← bool j "value")) t []
  | "Unit" => return con .unit t []
  | "Ctor" => return con (.variant (← nat j "type") (← nat j "ctor")) t (← many "args")
  | "Record" => return con (.record (← nat j "type")) t (← many "fields")
  | "Field" => return prim (.field (← nat j "type") (← nat j "field")) [← sub "expr"]
  | "Tuple" => let es ← many "items"; return con (.tuple es.length) t es
  | "List" => return (← many "items").foldr (fun e r => con .cons t [e, r]) (con .nil t [])
  | "Cons" => let h ← sub "head"; return con .cons t [h, ← sub "tail"]
  | "Append" => let a ← sub "left"; return prim .append [a, ← sub "right"]
  | "None" => return con .none t []
  | "Some" => return con .some t [← sub "value"]
  | "Not" => return prim .not [← sub "expr"]
  | "Unary" => match ← str j "op" with
    | "neg" => return prim .neg [← sub "expr"]
    | "bit_not" => return prim .bnot [← sub "expr"]
    | op => throw s!"unknown operator {op}"
  | "Binary" =>
    let a ← sub "left"
    let b ← sub "right"
    match ← str j "op" with
    | "and" => return .ite a b (con (.bool false) t [])
    | "or" => return .ite a (con (.bool true) t []) b
    | op => return prim (← binary op) [a, b]
  | "If" =>
    let c ← sub "cond"
    let a ← sub "then"
    return .ite c a (← sub "else")
  | "Fail" => let m ← sub "message"; return .fail t m (← sub "loc")
  | "Let" =>
    let p ← pat (← field j "pat")
    let v ← field j "value"
    site (← ty (← field v "ty")) [(p, false)]
    let a ← expr N v
    return .let_ t p a (← sub "body")
  | "Match" =>
    let s ← field j "scrutinee"
    let arms ← (← arr j "arms").toList.mapM fun a => do return (← pat (← field a "pat"), ← field a "guard", ← field a "body")
    site (← ty (← field s "ty")) (arms.map fun (p, g, _) => (p, !g.isNull))
    let s ← expr N s
    let arms ← arms.mapM fun (p, g, b) => do
      let g ← if g.isNull then pure none else some <$> expr N g
      return (p, g, ← expr N b)
    return .mtch t s (arms.foldr (fun (p, g, b) r => match g with
      | none => .plain p b r
      | some g => .guarded p g b r) .nil)
  | "Call" =>
    let c ← field j "callee"
    let es ← many "args"
    match ← kind c with
    | "Builtin" =>
      let ts ← (← arr j "args").toList.mapM fun a => do ty (← field a "ty")
      return prim (← builtin (← str c "name") t ts) es
    | "Extern" => return .extern (← nat c "id") (.ofList es)
    | "Function" => return .call (← nat c "id") (.ofList es)
    | "Operation" =>
      let e ← nat c "effect"
      match N.handler e, N.clause e (← nat c "op") with
      | some h, some f => return .op h f (.ofList es)
      | _, _ => throw "an operation without a handler"
    | "Report" => match es with
      | [d, m, l] => return .report (← level (← str c "level")) d m l
      | _ => throw "a report without its three arguments"
    | k => throw s!"unknown callee {k}"
  | k => throw s!"unknown expression {k}"
where
  site (t : Ty) (arms : List (Pat × Bool)) : Read Unit := modify fun s => { s with sites := s.sites.push ⟨s.code, t, arms⟩ }

def typeDef (j : Json) : Except String TypeDef := do
  let name ← str j "name"
  let fieldTy (f : Json) : Except String Ty := do ty (← field f "ty")
  let k ← field j "kind"
  match ← kind k with
  | "Record" => return .record name (← (← arr k "fields").toList.mapM fun f => do return (← str f "name", ← fieldTy f))
  | "Variant" =>
    let ctors ← (← arr k "ctors").toList.mapM fun c => do
      let fs := (← arr c "fields").toList
      let own ← field c "own_loc"
      let labels ← if ← bool c "labeled" then some <$> fs.mapM (str · "name") else pure none
      return { name := ← str c "name"
               args := ← fs.mapM fieldTy
               labels
               ownLoc := ← if own.isNull then pure none else some <$> own.getNat? : CtorDef }
    return .variant name ctors (← bool j "is_enum")
  | k => throw s!"unknown kind of type {k}"

def extern (j : Json) : Except String Extern := do return ⟨← list j "params" ty, ← ty (← field j "ret")⟩

/-- Read an expression that is in no function -/
def root (N : Names) (name : String) (t : Ty) (j : Json) : Read Root := do
  modify fun s => { s with code := name, slots := [] }
  let e ← expr N j
  return ⟨name, (← get).slots, e, t⟩

def spec' (j : Json) : Read Spec := do
  let version ← nat j "version"
  if version ≠ 10 then throw s!"IR version {version}, expected 10"
  let functions ← arr j "functions"
  let effects ← arr j "effects"
  let handlers ← arr j "handlers"
  -- The clauses come after the functions, in the order of the handlers
  let handlerOf ← effects.mapM fun e => do
    let h ← field e "handler"
    if h.isNull then return none else return some (← h.getNat?)
  let mut starts : Array Nat := #[]
  let mut next := functions.size
  for h in handlers do
    starts := starts.push next
    next := next + (← arr h "clauses").size
  let N : Names :=
    { handler := fun e => (handlerOf[e]?).join
      clause := fun e o => (handlerOf[e]?).join.bind fun h => starts[h]?.map (· + o) }
  let mut funs : Array Fun := #[]
  for f in functions do
    let name ← str f "name"
    modify fun s => { s with code := name }
    let params ← (← arr f "params").toList.mapM fun p => do
      match ← p.getArr? with
      | #[x, t] => return (← x.getStr?, ← ty t)
      | _ => throw "a parameter is not a pair"
    funs := funs.push { name, params, ret := ← ty (← field f "ret"), body := ← expr N (← field f "body") }
  let mut states : Array Ty := #[]
  for h in handlers do
    let st ← ty (← field h "ty")
    states := states.push st
    let some effect := effects[← nat h "effect"]? | throw "unknown effect"
    for (c, o) in (← arr h "clauses").zip (← arr effect "operations") do
      let name := s!"{← str h "name"}.{← str o "name"}"
      modify fun s => { s with code := name }
      let xs ← list c "params" Json.getStr?
      let ts ← list o "params" ty
      funs := funs.push { name, params := (← str h "state", st) :: xs.zip ts, ret := .tuple [← ty (← field o "ret"), st], body := ← expr N (← field c "body") }
  let actions ← (← arr j "rules").mapM fun r => do
    let name ← str r "name"
    let t ← ty (← field r "ty")
    (← arr r "alts").mapIdxM fun i a => do root N s!"{name}/{i}" t (← field a "action")
  let guards ← (← arr j "guards").mapIdxM fun i g => do root N s!"guard {i}" .bool (← field g "expr")
  let initial ← handlers.mapM fun h => do root N s!"{← str h "name"} init" (← ty (← field h "ty")) (← field h "init")
  let diagnostic ← field j "diagnostic_type"
  let program : Program :=
    { types := ← list j "types" typeDef
      diagnostic := ← if diagnostic.isNull then pure none else some <$> diagnostic.getNat?
      externs := ← list j "externs" extern
      states := states.toList
      funs := funs.toList }
  return { program, actions, guards, initial, sites := (← get).sites }

/-- The spec of an IR -/
def spec (j : Json) : Except String Spec := do return (← (spec' j).run {}).1

end Link
