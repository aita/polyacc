import Pact.Effects
import Link.Read
import Link.Text
/-!
# The model, run on what polypact gives

`pact spec.json` checks the IR of a spec (`polypact ir --json`): the types, the recursion, and the arms of every `match`.
Without arguments it answers requests, one JSON object per line, each with an IR and code to evaluate; `tests/lean.rs` makes them.
-/
open Lean (Json)
open Pact Link

/-! ### What the program around the spec provides -/

/-- The value of a text that is a decimal number, as `parse_float` takes them -/
def parseFloat (s : String) : Option Float := do
  let (neg, cs) := match s.toList with
    | '-' :: cs => (true, cs)
    | '+' :: cs => (false, cs)
    | cs => (false, cs)
  let (whole, cs) := cs.span Char.isDigit
  let (part, cs) := match cs with
    | '.' :: cs => cs.span Char.isDigit
    | cs => ([], cs)
  if whole.isEmpty && part.isEmpty then none
  let e ← match cs with
    | [] => some (0 : Int)
    | c :: cs => if c != 'e' && c != 'E' then none else
      let (neg, ds) := match cs with
        | '-' :: ds => (true, ds)
        | '+' :: ds => (false, ds)
        | ds => (false, ds)
      if isDigits ds then some (if neg then -(digitsToNat ds : Int) else digitsToNat ds) else none
  let m := digitsToNat (whole ++ part)
  let e := e - part.length
  -- Out of range whatever the digits are: the powers of ten would be too large to compute
  let size := e + (toString m).length
  let f := if m = 0 || size < -400 then 0.0 else if size > 400 then 1.0 / 0.0
    else if e < 0 then Float.ofScientific m true e.natAbs else Float.ofScientific m false e.natAbs
  return if neg then -f else f

/-- What an extern function does on some arguments -/
abbrev Outcome := Except String Val

/-- An extern function takes one of the outcomes that the request lists, by the text of its arguments -/
def hostExtern (D : Decls) (outcomes : Array (Array Outcome)) (i : Nat) (vs : List Val) : Outcome :=
  let sum := (vs.map (valText D)).foldl (fun n s => s.toUTF8.foldl (fun n b => n + b.toNat) n) 0
  match outcomes[i]? with
  | some os => os.getD (sum % os.size) (.error "no outcome")
  | none => .error "no outcome"

/-- The level of a report: that of its diagnostic if it is overridden, and with `werror` no warnings -/
def hostLevel (over : Array (Option Level)) (werror : Bool) (d : Option Val) (l : Level) : Level :=
  let l := match d with
    | some (.con (.variant _ k) _ _) => (over[k]?).join.getD l
    | _ => l
  if l = .warning && werror then .error else l

/-! ### Requests -/

/-- An expression's result, or a function's -/
def outText (D : Decls) (r : Out (Val × List Val)) : String :=
  let states (ss : List Val) := ",".intercalate (ss.map (valText D))
  let res := match r.res with
    | .ok (v, ss) => s!"ok {valText D v} states {states ss}"
    | .fail e l => s!"error {locText l} {quote e.message}"
    | .stuck => "stuck"
  let level : Level → String
    | .none => "none" | .warning => "warning" | .error => "error"
  let reports := r.log.map fun r => s!" report {level r.level} {tagged "o" ((r.diagnostic.map (valText D)).toList)} {quote r.message} {locText r.loc}"
  res ++ String.join reports

def evaluate (S : Spec) (O : Order) (j : Json) : Except String String := do
  let P := S.program
  let args ← (← arr j "args").toList.mapM val
  let locs ← (← arr j "locs").toList.mapM locOf
  let states ← (← arr j "states").toList.mapM val
  let over ← (← arr j "levels").mapM fun l => if l.isNull then pure none else do some <$> level (← l.getStr?)
  let externs ← (← arr j "externs").mapM fun x => do (← x.getArr?).mapM fun o => match o with
    | .arr #[v] => .ok <$> val v
    | o => .error <$> o.getStr?
  let cx : Cx :=
    { types := P.types
      host := { extern := hostExtern P.types externs, level := hostLevel over (← bool j "werror"), parseFloat }
      here := ← locOf (← field j "here") }
  -- `P.run cx`, with the order computed once
  let run := call P cx O
  let root (r : Option Root) : Except String (M Val) := do
    let some r := r | throw "no such code"
    let ρ := (args.mapIdx fun i v => (s!"#{i}", v)) ++ locs.mapIdx fun i l => (s!"@{i}", .loc l)
    return eval cx run ρ r.body
  let code ← field j "code"
  let m ← match ← kind code with
    | "Function" => pure (run (← nat code "id") args)
    | "Action" => root (S.actions[← nat code "rule"]? >>= (·[← nat code "alt"]?))
    | "Guard" => root S.guards[← nat code "id"]?
    | "Initial" => root S.initial[← nat code "id"]?
    | k => throw s!"unknown code {k}"
  return outText P.types (m states)

/-- What the checks of the model say, one line each: the ill-typed code, functions with operations, whether the recursion is structural,
and each `match` with a missing value or redundant arms -/
def checks (S : Spec) : List String :=
  let P := S.program
  let roots := S.actions.toList.flatMap Array.toList ++ S.guards.toList ++ S.initial.toList
  let bad := (P.funs.filter fun F => !F.check P).map (·.name) ++
    (roots.filter fun r => infer P r.slots r.body ≠ some r.ty).map (·.name)
  let sites := S.sites.toList.filterMap fun s =>
    let gone := (missing P.types s.ty ((s.arms.filter (!·.2)).map (·.1))).map (patText P.types)
    let dead := redundant P.types s.ty s.arms [] 0
    if gone.isNone && dead.isEmpty then none else some s!"match in {s.code}: missing {gone.getD "nothing"}, unreachable {dead}"
  (bad.map fun n => s!"ill-typed: {n}") ++ ((P.funs.filter (!·.body.noOps)).map fun F => s!"operations in {F.name}") ++
    [if P.structural then "structural" else "not structural", s!"{S.sites.size} matches"] ++ sites

/-- Whether polypact expanded the patterns of a `match` as the model does -/
def expansion (j : Json) : Except String String := do
  let want := (← list j "written" surface).flatMap SPat.expand
  let got ← list j "arms" pat
  let text (ps : List Pat) := (Repr.reprPrec ps 0).pretty (width := 1000000)
  return if text want = text got then s!"{got.length} arms" else s!"expected {text want}"

def answer (line : String) : Except String (List String) := do
  let j ← Json.parse line
  if let .ok es := arr j "expand" then return ← es.toList.mapM expansion
  let S ← spec (← field j "ir")
  let O := S.program.graph.order
  let runs ← (← arr j "runs").toList.mapM (evaluate S O)
  return checks S ++ runs

partial def serve (input output : IO.FS.Stream) : IO Unit := do
  let line ← input.getLine
  if line.isEmpty then return
  match answer line with
  | .ok ls => for l in ls do output.putStrLn l
  | .error e => output.putStrLn s!"cannot read the request: {e}"
  -- An empty line ends an answer
  output.putStrLn ""
  output.flush
  serve input output

def main : List String → IO UInt32
  | [] => do serve (← IO.getStdin) (← IO.getStdout); return 0
  | [file] => do
    match Json.parse (← IO.FS.readFile file) >>= spec with
    | .ok S => for l in checks S do IO.println l
               return 0
    | .error e => IO.eprintln s!"{file}: {e}"; return 1
  | _ => do IO.eprintln "usage: pact [spec.json]"; return 2
