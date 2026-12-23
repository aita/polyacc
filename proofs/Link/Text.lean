import Lean.Data.Json
import Pact.Exhaust
/-!
# Values as text

One text for each value, the same as `tests/lean.rs` writes, so that results can be compared as strings.
Every form is JSON, by which values are read too:

`null`, `true`, `12`, `"s"`; `["f",bits]` a float; `["@",l,c,o,l,c,o]` a location; `["t",v,...]` a tuple;
`["l",v,...]` a list; `["o"]` and `["o",v]` options; `["m",k,v,...]` a map, in key order; `["r",type,v,...]` a record;
`["c",type,ctor,loc,v,...]` a constructor, with `null` for the location in an enum.
-/
namespace Link
open Lean (Json)
open Pact

def quote (s : String) : String :=
  let hex (n : Nat) := String.ofList [Nat.digitChar (n / 16), Nat.digitChar (n % 16)]
  let esc (c : Char) : String :=
    if c == '"' then "\\\"" else if c == '\\' then "\\\\" else if c == '\n' then "\\n" else if c == '\r' then "\\r"
    else if c == '\t' then "\\t" else if c.toNat < 32 then "\\u00" ++ hex c.toNat else c.toString
  "\"" ++ String.join (s.toList.map esc) ++ "\""

def tagged (tag : String) (parts : List String) : String := "[" ++ ",".intercalate (quote tag :: parts) ++ "]"

def locText (l : Loc) : String :=
  tagged "@" ([l.start.line, l.start.col, l.start.off, l.stop.line, l.stop.col, l.stop.off].map toString)

def isEnum (D : Decls) (i : Nat) : Bool :=
  match D[i]? with
  | some (.variant _ _ enum) => enum
  | _ => false

/-- The order of keys: integers by value, strings by code point, `false` first, enums as declared -/
def keyLe : Con → Con → Bool
  | .int a, .int b => a ≤ b
  | .str a, .str b => !(b < a)
  | .bool a, .bool b => !a || b
  | .variant _ a, .variant _ b => a ≤ b
  | _, _ => true

partial def entries : Val → List (Con × Val)
  | .mapCons k v r => (k, v) :: entries r
  | _ => []

partial def valText (D : Decls) : Val → String
  | .float f => tagged "f" [toString f.toBits]
  | .loc l => locText l
  | .mapNil => tagged "m" []
  | m@(.mapCons ..) =>
    tagged "m" (((entries m).mergeSort fun a b => keyLe a.1 b.1).flatMap fun (k, v) => [valText D (.con k default []), valText D v])
  | v@(.con c l vs) =>
    let args := vs.map (valText D)
    match c with
    | .unit => "null"
    | .bool b => toString b
    | .int n => toString n
    | .str s => quote s
    | .tuple _ => tagged "t" args
    | .variant t k => tagged "c" (toString t :: toString k :: (if isEnum D t then "null" else locText l) :: args)
    | .record t => tagged "r" (toString t :: args)
    | .nil | .cons => match v.toList with
      | some xs => tagged "l" (xs.map (valText D))
      | none => "?"
    | .none | .some => tagged "o" args

def locOf (j : Json) : Except String Loc := do
  match (← j.getArr?).toList with
  | .str "@" :: ns => match ← ns.mapM Json.getNat? with
    | [a, b, c, d, e, f] => return ⟨⟨a, b, c⟩, ⟨d, e, f⟩⟩
    | _ => throw "not a location"
  | _ => throw "not a location"

partial def val (j : Json) : Except String Val := do
  match j with
  | .null => return .ofUnit
  | .bool b => return .ofBool b
  | .str s => return .ofStr s
  | .num _ => return .ofInt (Int64.ofInt (← j.getInt?))
  | .arr a => match a.toList with
    | [.str "f", n] => return .float (Float.ofBits (UInt64.ofNat (← n.getNat?)))
    | .str "@" :: _ => return .loc (← locOf j)
    | .str "t" :: vs => let vs ← vs.mapM val; return .con (.tuple vs.length) default vs
    | .str "l" :: vs => return .ofList (← vs.mapM val)
    | [.str "o"] => return .ofOption none
    | [.str "o", v] => return .ofOption (some (← val v))
    | .str "m" :: kvs => map kvs
    | .str "r" :: t :: vs => return .con (.record (← t.getNat?)) default (← vs.mapM val)
    | .str "c" :: t :: k :: l :: vs =>
      return .con (.variant (← t.getNat?) (← k.getNat?)) (← if l.isNull then pure default else locOf l) (← vs.mapM val)
    | _ => throw s!"not a value: {j.compress}"
  | _ => throw s!"not a value: {j.compress}"
where
  map : List Json → Except String Val
    | [] => return .mapNil
    | k :: v :: rest => do
      match ← val k with
      | .con c _ [] => return .mapCons c (← val v) (← map rest)
      | _ => throw "not a key"
    | _ => throw "a key without a value"

/-- A missing value, as the message of `exhaust.rs` shows it -/
partial def patText (D : Decls) : Pat → String
  | .wild | .var _ => "_"
  | .as _ p => patText D p
  | .con c ps =>
    let args := ps.map (patText D)
    match c with
    | .unit => "()"
    | .bool b => toString b
    | .int n => toString n
    | .str s => quote s
    | .tuple _ => "(" ++ ", ".intercalate args ++ ")"
    | .none => "None"
    | .some => s!"Some({", ".intercalate args})"
    | .nil => "[]"
    | .cons => "[" ++ ", ".intercalate (items ps) ++ "]"
    | .record t => match D[t]? with
      | some (.record name fs) => name ++ " " ++ fields (fs.map (·.1)) ps
      | _ => "?"
    | .variant t k => match D[t]? with
      | some (.variant _ cs _) => match cs[k]? with
        | some ⟨name, _, some ls, _⟩ => name ++ " " ++ fields ls ps
        | some ⟨name, _, none, _⟩ =>
          if ps.isEmpty then name else if ps.all isWild then name ++ "(..)" else name ++ "(" ++ ", ".intercalate args ++ ")"
        | none => "?"
      | _ => "?"
where
  isWild : Pat → Bool
    | .wild => true
    | _ => false
  /-- The elements of a cell, and the rest unless it is `[]` -/
  items : List Pat → List String
    | [h, .con .nil _] => [patText D h]
    | [h, .con .cons ps] => patText D h :: items ps
    | [h, t] => let r := patText D t; [patText D h, if r == "_" then ".." else ".." ++ r]
    | _ => ["?"]
  fields (ls : List String) (ps : List Pat) : String :=
    let given := (ls.zip ps).filterMap fun (l, p) => if isWild p then none else some s!"{l}: {patText D p}"
    if given.length = ps.length then "{ " ++ ", ".intercalate given ++ " }"
    else if given.isEmpty then "{ .. }" else "{ " ++ ", ".intercalate given ++ ", .. }"

end Link
