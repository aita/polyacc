import Pact.Eval
/-!
# The action IR: `src/ir/code.rs`

Code in A-normal form (docs/DESIGN.md §5.1), with fewer forms, and what it does. An operand is a variable, a literal or a location; an
operation takes operands and gives its value a name. What differs from the Rust types:

- An operation is a head and its operands. `Prim`, `Arith` and `Checked` are one form with the location of the error, which means nothing
  for those that cannot fail. `List`, `Prepend` and `Some` are constructors like others, a list being made cell by cell.
- The list of statements of a block and its end are one chain. `Do` is a `Let` whose variable is not used.
- Several `SetState`, `Unpack` and patterns are as in Rust, but no variable is left out for being `()` or unused.
- A report takes its diagnostic as a value of an option type.
-/
namespace Pact

inductive Atom where
  /-- A variable, by its number -/
  | var (x : Nat)
  | lit (v : Val)
  /-- `$loc`, in a function the location it was called with -/
  | here
  /-- The location of a right-hand-side symbol -/
  | rhsLoc (i : Nat)
  deriving Inhabited

/-- What an operation does with its operands. The locations: of the error, or of the value made -/
inductive Head where
  | prim (o : Prim) (at_ : Atom)
  | con (c : Con) (loc : Atom)
  | call (f : Nat) (at_ : Atom)
  | extern (i : Nat) (at_ : Atom)
  /-- The state of handler h -/
  | state (h : Nat)

structure Op where
  head : Head
  args : List Atom

inductive IPat where
  | any
  | bind (x : Nat) (p : IPat)
  | con (c : Con) (ps : List IPat)
  deriving Inhabited

mutual
inductive Block where
  | done (e : End)
  | step (s : Stmt) (b : Block)
inductive Stmt where
  | let_ (x : Nat) (op : Op)
  | unpack (p : IPat) (a : Atom)
  /-- Run `e`; what it yields is the value of the variable -/
  | join (x : Nat) (e : End)
  | report (lv : Level) (d : Atom) (detail : Block)
  | setState (h : Nat) (a : Atom)
inductive End where
  | yield (as : List Atom)
  /-- Assign parameters, and start the function again -/
  | again (as : List (Nat × Atom))
  | fail (m at_ : Atom)
  | ite (c : Atom) (a b : Block)
  | mtch (on : List Atom) (arms : IArms)
inductive IArms where
  | nil
  /-- Each of the alternatives has a pattern for each value matched on -/
  | plain (alts : List (List IPat)) (body : Block) (rest : IArms)
  | guarded (alts : List (List IPat)) (guard body : Block) (rest : IArms)
end

instance : Inhabited End := ⟨.yield []⟩

/-! ### What it does -/

/-- The values of the variables, the innermost first -/
abbrev Vars := List (Nat × Val)

def get : Vars → Nat → Option Val
  | [], _ => none
  | (y, v) :: ρ, x => if x = y then some v else get ρ x

/-- Where the code of a function runs -/
structure Frame where
  types : Decls
  host : Host
  here : Loc
  /-- The locations of the right-hand side, in an action -/
  rhs : List Loc := []

/-- What a call with `$loc` = l does -/
abbrev CallsAt := Loc → Calls

def Atom.val (F : Frame) (ρ : Vars) : Atom → Option Val
  | .var x => get ρ x
  | .lit v => some v
  | .here => some (.loc F.here)
  | .rhsLoc i => F.rhs[i]?.map .loc

def atomVals (F : Frame) (ρ : Vars) : List Atom → Option (List Val)
  | [] => some []
  | a :: as => match a.val F ρ, atomVals F ρ as with
    | some v, some vs => some (v :: vs)
    | _, _ => none

/-- Go on with a value that is there -/
def need (v : Option α) (k : α → M β) : M β :=
  match v with
  | some v => k v
  | none => M.stuck

/-- Go on with a location -/
def needLoc (F : Frame) (ρ : Vars) (a : Atom) (k : Loc → M β) : M β :=
  match a.val F ρ with
  | some (.loc l) => k l
  | _ => M.stuck

def Frame.cx (F : Frame) (l : Loc) : Cx := ⟨F.types, F.host, l⟩

/-- An operation on the values of its operands -/
def Head.run (F : Frame) (K : CallsAt) (ρ : Vars) (vs : List Val) : Head → M Val
  | .prim o a => needLoc F ρ a fun l => M.ofRes (primEval (F.cx l) o vs)
  | .con c a => needLoc F ρ a fun l => M.pure (.con c (conLoc F.types c l vs) vs)
  | .call f a => needLoc F ρ a fun l => K l f vs
  | .extern i a => needLoc F ρ a fun l => match F.host.extern i vs with
    | .ok v => M.pure v
    | .error m => M.fail (.host m) l
  | .state h => M.getState h

def Op.run (F : Frame) (K : CallsAt) (ρ : Vars) (op : Op) : M Val := need (atomVals F ρ op.args) fun vs => op.head.run F K ρ vs

mutual
def IPat.bindVal : IPat → Val → Vars → Option Vars
  | .any, _, ρ => some ρ
  | .bind x p, v, ρ => p.bindVal v ((x, v) :: ρ)
  | .con c ps, .con d _ vs, ρ => if c = d then IPat.bindVals ps vs ρ else none
  | .con _ _, _, _ => none
def IPat.bindVals : List IPat → List Val → Vars → Option Vars
  | [], [], ρ => some ρ
  | p :: ps, v :: vs, ρ => match p.bindVal v ρ with
    | some ρ' => IPat.bindVals ps vs ρ'
    | none => none
  | _, _, _ => none
end

/-- How a block ends when nothing fails -/
inductive Exit where
  | yield (vs : List Val)
  | again (as : List (Nat × Val))

/-- The first alternative that matches -/
def firstAlt (alts : List (List IPat)) (vs : List Val) (ρ : Vars) : Option Vars := alts.findSome? fun ps => IPat.bindVals ps vs ρ

mutual
def Block.run (F : Frame) (K : CallsAt) (ρ : Vars) : Block → M Exit
  | .done e => e.run F K ρ
  | .step s b => M.bind (s.run F K ρ) fun ρ' => b.run F K ρ'
/-- The variables after the statement -/
def Stmt.run (F : Frame) (K : CallsAt) (ρ : Vars) : Stmt → M Vars
  | .let_ x op => M.bind (op.run F K ρ) fun v => M.pure ((x, v) :: ρ)
  | .unpack p a => need (a.val F ρ) fun v => need (p.bindVal v ρ) M.pure
  | .join x e => M.bind (e.run F K ρ) fun r => match r with
    | .yield [v] => M.pure ((x, v) :: ρ)
    | _ => M.stuck
  | .report lv d detail => need (d.val F ρ) fun d => M.bind
      (report (F.cx F.here) lv d (M.bind (detail.run F K ρ) fun r => match r with
        | .yield [m, l] => M.pure (m, l)
        | _ => M.stuck))
      fun _ => M.pure ρ
  | .setState h a => need (a.val F ρ) fun v => M.bind (M.setState h v) fun _ => M.pure ρ
def End.run (F : Frame) (K : CallsAt) (ρ : Vars) : End → M Exit
  | .yield as => need (atomVals F ρ as) fun vs => M.pure (.yield vs)
  | .again as => need (atomVals F ρ (as.map (·.2))) fun vs => M.pure (.again ((as.map (·.1)).zip vs))
  | .fail m a => needLoc F ρ a fun l => match m.val F ρ with
    | some (.con (.str s) _ _) => M.fail (.user s) l
    | _ => M.stuck
  | .ite c a b => match c.val F ρ with
    | some (.con (.bool true) _ _) => a.run F K ρ
    | some (.con (.bool false) _ _) => b.run F K ρ
    | _ => M.stuck
  | .mtch on arms => need (atomVals F ρ on) fun vs => arms.run F K ρ vs
/-- The first arm with an alternative that matches and a guard that holds -/
def IArms.run (F : Frame) (K : CallsAt) (ρ : Vars) (vs : List Val) : IArms → M Exit
  | .nil => M.stuck
  | .plain alts b rest => match firstAlt alts vs ρ with
    | some ρ' => b.run F K ρ'
    | none => rest.run F K ρ vs
  | .guarded alts g b rest => match firstAlt alts vs ρ with
    | some ρ' => M.bind (g.run F K ρ') fun r => match r with
      | .yield [.con (.bool true) _ _] => b.run F K ρ'
      | .yield [.con (.bool false) _ _] => rest.run F K ρ vs
      | _ => M.stuck
    | none => rest.run F K ρ vs
end

/-! ### Functions -/

/-- Its parameters are the variables 0 to `arity` - 1 -/
structure IFun where
  arity : Nat
  body : Block

/-- The variables at the start, the first parameter being the outermost -/
def params : Nat → List Val → Vars → Vars
  | i, v :: vs, ρ => params (i + 1) vs ((i, v) :: ρ)
  | _, [], ρ => ρ

/-- The arguments after an `Again` -/
def assign (vs : List Val) (as : List (Nat × Val)) : List Val := as.foldl (fun vs a => vs.set a.1 a.2) vs

/-- What a function does with its exit: return, or start again with other arguments -/
def finish (again : List Val → M Val) (vs : List Val) : Exit → M Val
  | .yield [v] => M.pure v
  | .yield _ => M.stuck
  | .again as => again (assign vs as)

/-- Run function f, with at most n calls inside each other or rounds of a loop -/
def runN (fs : List IFun) (types : Decls) (host : Host) : Nat → CallsAt
  | 0 => fun _ _ _ => M.stuck
  | n + 1 => fun l f vs => match fs[f]? with
    | some G => if vs.length = G.arity then
        M.bind (G.body.run ⟨types, host, l, []⟩ (runN fs types host n) (params 0 vs [])) (finish (fun ws => runN fs types host n l f ws) vs)
      else M.stuck
    | none => M.stuck

end Pact
