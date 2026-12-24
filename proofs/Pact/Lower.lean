import Pact.Code
import Pact.Exhaust
/-!
# The lowering: `src/lower/mod.rs`

From expressions to the action IR. The code of an expression is added statement by statement. What is left is an end; `inner` makes an
operand of it: what it yields if it does not branch, else the variable of a `Join`.

Variables are numbered by how many are in scope where they are defined, so the same number comes again in branches beside each other. (Rust
numbers them in the order of their definitions, once the function is done.)
-/
namespace Pact

/-- What is known after some statements: how to go on, or that nothing after them runs, since the block ends so -/
inductive Reach (α : Type) where
  | go (a : α)
  | stop (e : End)

/-- Code that was made: `next` is the number of the next variable -/
structure Made (α : Type) where
  stmts : List Stmt
  res : Reach α
  next : Nat

abbrev Low (α : Type) := Nat → Made α

namespace Low
def pure (a : α) : Low α := fun n => ⟨[], .go a, n⟩
def stop (e : End) : Low α := fun n => ⟨[], .stop e, n⟩
def bind (m : Low α) (f : α → Low β) : Low β := fun n =>
  match (m n).res with
  | .go a => ⟨(m n).stmts ++ (f a (m n).next).stmts, (f a (m n).next).res, (f a (m n).next).next⟩
  | .stop e => ⟨(m n).stmts, .stop e, (m n).next⟩
end Low

/-- The value of an operation -/
def emit (op : Op) : Low Atom := fun n => ⟨[.let_ n op], .go (.var n), n + 1⟩

def ret (a : Atom) : Low End := .pure (.yield [a])

def pre : List Stmt → Block → Block
  | [], b => b
  | s :: ss, b => .step s (pre ss b)

def Made.block (m : Made End) : Block :=
  pre m.stmts (.done (match m.res with
    | .go e => e
    | .stop e => e))

/-! Whether some path through it ends in a `Yield` -/
mutual
def Block.yields : Block → Bool
  | .done e => e.yields
  | .step _ b => b.yields
def End.yields : End → Bool
  | .yield _ => true
  | .again _ | .fail _ _ => false
  | .ite _ a b => a.yields || b.yields
  | .mtch _ arms => arms.yields
def IArms.yields : IArms → Bool
  | .nil => false
  | .plain _ b rest => b.yields || rest.yields
  | .guarded _ _ b rest => b.yields || rest.yields
end

/-- The value of code whose ends are not those of the function -/
def inner (m : Low End) : Low Atom := fun n =>
  match (m n).res with
  | .stop e => ⟨(m n).stmts, .stop e, (m n).next⟩
  | .go (.yield [a]) => ⟨(m n).stmts, .go a, (m n).next⟩
  | .go e => if e.yields then ⟨(m n).stmts ++ [.join (m n).next e], .go (.var (m n).next), (m n).next + 1⟩ else ⟨(m n).stmts, .stop e, (m n).next⟩

/-! ### Patterns -/

mutual
/-- The pattern with new variables, and the operands that its names stand for -/
def Pat.low : Pat → Scope Atom → Nat → IPat × Scope Atom × Nat
  | .wild, σ, n => (.any, σ, n)
  | .var x, σ, n => (.bind n .any, (x, .var n) :: σ, n + 1)
  | .as x p, σ, n => let r := p.low ((x, .var n) :: σ) (n + 1); (.bind n r.1, r.2)
  | .con c ps, σ, n => let r := Pat.lowAll ps σ n; (.con c r.1, r.2)
def Pat.lowAll : List Pat → Scope Atom → Nat → List IPat × Scope Atom × Nat
  | [], σ, n => ([], σ, n)
  | p :: ps, σ, n =>
    let r := p.low σ n
    let r' := Pat.lowAll ps r.2.1 r.2.2
    (r.1 :: r'.1, r'.2)
end

/-- The same for the value of an operand: a name for the whole is that operand -/
def Pat.lowOn (a : Atom) : Pat → Scope Atom → Nat → IPat × Scope Atom × Nat
  | .var x, σ, n => (.any, (x, a) :: σ, n)
  | .as x p, σ, n => p.lowOn a ((x, a) :: σ) n
  | p, σ, n => p.low σ n

def rowLow : List Pat → List Atom → Scope Atom → Nat → List IPat × Scope Atom × Nat
  | [], _, σ, n => ([], σ, n)
  | _ :: _, [], σ, n => ([.any], σ, n)
  | p :: ps, a :: as, σ, n =>
    let r := p.lowOn a σ n
    let r' := rowLow ps as r.2.1 r.2.2
    (r.1 :: r'.1, r'.2)

/-- With `some k`, a tuple of k parts is matched part by part -/
def rowOf : Option Nat → Pat → List Pat
  | none, p => [p]
  | some k, .con _ ps => if ps.length = k then ps else List.replicate k .wild
  | some k, _ => List.replicate k .wild

/-- Whether no arm names the whole of a tuple of k parts. (Rust also takes it apart if an arm does not use the name) -/
def Arms.apart (k : Nat) : Arms → Bool
  | .nil => true
  | .plain p _ rest | .guarded p _ _ rest => (match p with
    | .wild => true
    | .con (.tuple n) ps => n = k ∧ ps.length = k
    | _ => false) && rest.apart k

/-- An arm of which the body is not closed yet -/
structure LArm where
  pats : List IPat
  guard : Option Block
  body : Made End

def closeArms : List LArm → IArms
  | [] => .nil
  | ⟨ps, none, b⟩ :: rest => .plain [ps] b.block (closeArms rest)
  | ⟨ps, some g, b⟩ :: rest => .guarded [ps] g b.block (closeArms rest)

def unpacks : List IPat → List Atom → List Stmt
  | p :: ps, a :: as => match p with
    | .any => unpacks ps as
    | p => .unpack p a :: unpacks ps as
  | _, _ => []

/-- A match. If one arm is left, without a guard, there is nothing to test -/
def matchLow (on : List Atom) (arms : List LArm) : Low End := fun n =>
  match arms with
  | [⟨ps, none, b⟩] => ⟨unpacks ps on ++ b.stmts, b.res, b.next⟩
  | arms => ⟨[], .go (.mtch on (closeArms arms)), n⟩

/-! ### Expressions -/

/-- The arguments of a function that calls itself, without those that stay -/
def changed : Nat → List Atom → List (Nat × Atom)
  | _, [] => []
  | i, a :: as => match a with
    | .var x => if x = i then changed (i + 1) as else (i, a) :: changed (i + 1) as
    | _ => (i, a) :: changed (i + 1) as

def primLow (at_ : Atom) (o : Prim) (as : List Atom) : Low Atom :=
  match o, as with
  | .trace, [a] => .pure a
  | .not, [.lit (.con (.bool b) _ _)] => .pure (.lit (.ofBool (!b)))
  | .neg, [.lit (.con (.int n) _ _)] => .pure (.lit (.ofInt (-n)))
  | .mapEmpty _ _, [] => .pure (.lit .mapNil)
  | o, as => emit ⟨.prim o at_, as⟩

def iteLow (c : Atom) (a b : Low End) : Low End :=
  match c with
  | .lit (.con (.bool true) _ _) => a
  | .lit (.con (.bool false) _ _) => b
  | c => fun n => ⟨[], .go (.ite c (a n).block (b n).block), n⟩

/-- The call of a clause, on the current state; and the new state is kept -/
def performLow (at_ : Atom) (h f : Nat) (as : List Atom) : Low Atom :=
  .bind (emit ⟨.state h, []⟩) fun s => .bind (emit ⟨.call f at_, s :: as⟩) fun r => fun n =>
    ⟨[.unpack (.con (.tuple 2) [.bind n .any, .bind (n + 1) .any]) r, .setState h (.var (n + 1))], .go (.var n), n + 2⟩

mutual
/-- `self`: the function whose result this is. `at_`: what `$loc` is. `σ`: the operands that the names stand for -/
def Expr.low (D : Decls) (at_ : Atom) (self : Option Nat) (σ : Scope Atom) : Expr → Low End
  | .var x => ret ((look σ x).getD default)
  | .con c _ es => match es with
    | .nil => if carries D c then .bind (emit ⟨.con c at_, []⟩) ret else ret (.lit (.con c default []))
    | es => .bind (es.low D at_ σ) fun as => .bind (emit ⟨.con c at_, as⟩) ret
  | .float f => ret (.lit (.float f))
  | .here => ret at_
  | .prim o es => .bind (es.low D at_ σ) fun as => .bind (primLow at_ o as) ret
  | .call f es => .bind (es.low D at_ σ) fun as =>
    if self = some f then .pure (.again (changed 0 as)) else .bind (emit ⟨.call f at_, as⟩) ret
  | .extern i es => .bind (es.low D at_ σ) fun as => .bind (emit ⟨.extern i at_, as⟩) ret
  | .op h f es => .bind (es.low D at_ σ) fun as => .bind (performLow at_ h f as) ret
  | .ite c a b => .bind (inner (c.low D at_ none σ)) fun c => iteLow c (a.low D at_ self σ) (b.low D at_ self σ)
  | .mtch _ s arms => match s with
    | .con (.tuple k) t es =>
      if es.length = k ∧ arms.apart k = true then
        .bind (es.low D at_ σ) fun as => fun n => matchLow as (arms.low D at_ self σ as (some k) n) n
      else .bind (inner ((Expr.con (.tuple k) t es).low D at_ none σ)) fun a => fun n => matchLow [a] (arms.low D at_ self σ [a] none n) n
    | s => .bind (inner (s.low D at_ none σ)) fun a => fun n => matchLow [a] (arms.low D at_ self σ [a] none n) n
  | .fail _ m l => .bind (inner (m.low D at_ none σ)) fun a => .bind (inner (l.low D at_ none σ)) fun b => .stop (.fail a b)
  | .report lv d m l => .bind (inner (d.low D at_ none σ)) fun d => .bind (fun n =>
      let detail := Low.bind (inner (m.low D at_ none σ)) fun a => .bind (inner (l.low D at_ none σ)) fun b => .pure (.yield [a, b])
      ⟨[.report lv d (detail n).block], .go (.lit .ofUnit), n⟩) ret
/-- The operands, evaluated in order -/
def Exprs.low (D : Decls) (at_ : Atom) (σ : Scope Atom) : Exprs → Low (List Atom)
  | .nil => .pure []
  | .cons e es => .bind (inner (e.low D at_ none σ)) fun a => .bind (es.low D at_ σ) fun as => .pure (a :: as)
/-- The arms of a match on `on`, each at the same number of variables -/
def Arms.low (D : Decls) (at_ : Atom) (self : Option Nat) (σ : Scope Atom) (on : List Atom) (k : Option Nat) (arms : Arms) (n : Nat) : List LArm :=
  match arms with
  | .nil => []
  | .plain p e rest =>
    let r := rowLow (rowOf k p) on σ n
    ⟨r.1, none, e.low D at_ self r.2.1 r.2.2⟩ :: rest.low D at_ self σ on k n
  | .guarded p g e rest =>
    let r := rowLow (rowOf k p) on σ n
    ⟨r.1, some (g.low D at_ none r.2.1 r.2.2).block, e.low D at_ self r.2.1 r.2.2⟩ :: rest.low D at_ self σ on k n
end

def Fun.low (D : Decls) (f : Nat) (F : Fun) : IFun where
  arity := F.params.length
  body := (F.body.low D .here (some f) (binds (F.params.map (·.1)) ((List.range F.params.length).map .var) []) F.params.length).block

def lowerFuns (P : Program) : List IFun := P.funs.mapIdx fun f F => F.low P.types f

end Pact
