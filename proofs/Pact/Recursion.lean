import Pact.Eval
/-!
# Structural recursion: `check_termination` in `src/elab/funs.rs`

What each call passes: which of its arguments are strict parts of which parameters of the function it
is in. Then the check: in each cycle of calls every function has a parameter that every call within
the cycle makes smaller.
-/
namespace Pact

/-- What a value is known to be, relative to the parameters of the function -/
inductive Size where
  /-- Parameter i -/
  | param (i : Nat)
  /-- A strict part of parameter i -/
  | smaller (i : Nat)
  deriving DecidableEq, Repr

/-- The size of a part of it -/
def Size.part : Size → Size
  | .param i => .smaller i
  | .smaller i => .smaller i

/-- What is known of an expression's value (`size_of`): `trace(e)` is `e` -/
def sizeIn (σ : Scope (Option Size)) : Expr → Option Size
  | .var x => (look σ x).join
  | .prim .trace (.cons e .nil) => sizeIn σ e
  | _ => none

mutual
/-- `σ` with the variables of a pattern that matches a value of size `s` (`bind_pat`) -/
def Pat.sizes (s : Option Size) : Pat → Scope (Option Size) → Scope (Option Size)
  | .wild, σ => σ
  | .var x, σ => (x, s) :: σ
  | .as x p, σ => p.sizes s ((x, s) :: σ)
  | .con _ ps, σ => Pat.sizesAll (s.map Size.part) ps σ
def Pat.sizesAll (s : Option Size) : List Pat → Scope (Option Size) → Scope (Option Size)
  | [], σ => σ
  | p :: ps, σ => Pat.sizesAll s ps (p.sizes s σ)
end

mutual
/-- `σ` with the variables of a pattern that matches the value of `e` (`bind_scrut`). A tuple pattern on
a tuple matches part by part. `σ₀`: the variables that `e` sees -/
def scrut (σ₀ : Scope (Option Size)) : Expr → Pat → Scope (Option Size) → Scope (Option Size)
  | .prim .trace (.cons e .nil), p, σ => scrut σ₀ e p σ
  | .con (.tuple n) t es, .con (.tuple m) ps, σ =>
    if ps.length = es.length then scrutAll σ₀ es ps σ else (Pat.con (.tuple m) ps).sizes (sizeIn σ₀ (.con (.tuple n) t es)) σ
  | e, p, σ => p.sizes (sizeIn σ₀ e) σ
def scrutAll (σ₀ : Scope (Option Size)) : Exprs → List Pat → Scope (Option Size) → Scope (Option Size)
  | .cons e es, p :: ps, σ => scrutAll σ₀ es ps (scrut σ₀ e p σ)
  | _, _, σ => σ
end

structure Call where
  callee : Nat
  /-- (i, j): argument j is a strict part of the caller's parameter i -/
  smaller : List (Nat × Nat)

def smallerArgs (σ : Scope (Option Size)) : Nat → Exprs → List (Nat × Nat)
  | _, .nil => []
  | j, .cons e es => match sizeIn σ e with
    | some (.smaller i) => (i, j) :: smallerArgs σ (j + 1) es
    | _ => smallerArgs σ (j + 1) es

mutual
/-- The calls in an expression (`collect_calls`). An operation is a call of its clause, whose parameter 0 is the state -/
def callsIn (σ : Scope (Option Size)) : Expr → List Call
  | .var _ | .float _ | .here => []
  | .con _ _ es => callsInAll σ es
  | .prim _ es => callsInAll σ es
  | .extern _ es => callsInAll σ es
  | .call f es => ⟨f, smallerArgs σ 0 es⟩ :: callsInAll σ es
  | .op _ f es => ⟨f, smallerArgs σ 1 es⟩ :: callsInAll σ es
  | .ite c a b => callsIn σ c ++ callsIn σ a ++ callsIn σ b
  | .mtch _ s arms => callsIn σ s ++ callsInArms σ s arms
  | .fail _ m l => callsIn σ m ++ callsIn σ l
  | .report _ d m l => callsIn σ d ++ callsIn σ m ++ callsIn σ l
def callsInAll (σ : Scope (Option Size)) : Exprs → List Call
  | .nil => []
  | .cons e es => callsIn σ e ++ callsInAll σ es
def callsInArms (σ : Scope (Option Size)) (s : Expr) : Arms → List Call
  | .nil => []
  | .plain p e rest => callsIn (scrut σ s p σ) e ++ callsInArms σ s rest
  | .guarded p g e rest => callsIn (scrut σ s p σ) g ++ callsIn (scrut σ s p σ) e ++ callsInArms σ s rest
end

/-- The calls of a function -/
def Fun.calls (F : Fun) : List Call :=
  callsIn (binds (F.params.map (·.1)) ((List.range F.params.length).map fun i => some (.param i)) []) F.body

/-! ### The check -/

/-- A table of n × n truth values -/
structure Mat where
  rows : Array (Array Bool)

def Mat.get (m : Mat) (i j : Nat) : Bool := (m.rows.getD i #[]).getD j false

def Mat.of (n : Nat) (f : Nat → Nat → Bool) : Mat := ⟨(Array.range n).map fun i => (Array.range n).map (f i)⟩

/-- Which functions a function calls, directly or through those before k -/
def reachUpTo (n : Nat) (direct : Nat → Nat → Bool) : Nat → Mat
  | 0 => Mat.of n direct
  | k + 1 =>
    let r := reachUpTo n direct k
    Mat.of n fun i j => r.get i j || (r.get i k && r.get k j)

/-- The choices of a parameter for each function of a cycle that agree with `ok`, by backtracking. (`assign` in `funs.rs`) -/
def search (ok : List (Nat × Nat) → Bool) : List (Nat × List Nat) → List (Nat × Nat) → Option (List (Nat × Nat))
  | [], d => some d
  | (f, is) :: rest, d => is.findSome? fun i => if ok ((f, i) :: d) then search ok rest ((f, i) :: d) else none

namespace Program

def callsOf (P : Program) (f : Nat) : List Call :=
  match P.funs[f]? with
  | some F => F.calls
  | none => []

def arity (P : Program) (f : Nat) : Nat :=
  match P.funs[f]? with
  | some F => F.params.length
  | none => 0

end Program

/-- The calls of a program, computed once -/
structure Graph where
  size : Nat
  calls : Array (List Call)
  arity : Array Nat
  reach : Mat

def Program.graph (P : Program) : Graph :=
  let calls := (Array.range P.funs.length).map P.callsOf
  { size := P.funs.length
    calls := calls
    arity := (Array.range P.funs.length).map P.arity
    reach := reachUpTo P.funs.length (fun i j => (calls.getD i []).any (·.callee == j)) P.funs.length }

namespace Graph

/-- The functions of the cycles through f -/
def cycle (G : Graph) (f : Nat) : List Nat := (List.range G.size).filter fun g => G.reach.get f g && G.reach.get g f

/-- The calls within them, with their callers -/
def recs (G : Graph) (fs : List Nat) : List (Nat × Call) :=
  fs.flatMap fun g => ((G.calls.getD g []).filter (fun c => decide (c.callee ∈ fs))).map fun c => (g, c)

/-- The parameters of f that every recursive call from f and to f can use -/
def candidates (G : Graph) (rs : List (Nat × Call)) (f : Nat) : List Nat :=
  (List.range (G.arity.getD f 0)).filter fun i =>
    rs.all fun (g, c) => (g != f || c.smaller.any (·.1 == i)) && (c.callee != f || c.smaller.any (·.2 == i))

/-- The calls between functions that have a parameter in `d` make it smaller -/
def agrees (rs : List (Nat × Call)) (d : List (Nat × Nat)) : Bool :=
  rs.all fun (g, c) => match d.lookup g, d.lookup c.callee with
    | some i, some j => decide ((i, j) ∈ c.smaller)
    | _, _ => true

/-- A decreasing parameter for each function of the cycles through f, if there is one -/
def solve (G : Graph) (f : Nat) : Option (List (Nat × Nat)) :=
  let fs := G.cycle f
  let rs := G.recs fs
  search (agrees rs) (fs.map fun g => (g, G.candidates rs g)) []

/-- Whether all recursion is structural -/
def accepted (G : Graph) : Bool :=
  (List.range G.size).all fun f => (G.calls.getD f []).all (fun c => decide (c.callee < G.size)) && (!G.reach.get f f || (G.solve f).isSome)

end Graph

/-- The check of `funs.rs` -/
def Program.structural (P : Program) : Bool := P.graph.accepted

end Pact
