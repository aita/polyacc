/-!
# The functions on strings

What the built-in functions on strings do, on lists of characters: `src/backend/*/strings.*` say the same for the targets.
-/
namespace Pact.Strings

/-- The position that `i` means in a string of `n` characters: from the end if it is negative -/
def position (n : Nat) (i : Int64) : Nat :=
  if i < 0 then (i.toInt + n).toNat else min i.toInt.toNat n

def slice (cs : List Char) (i j : Int64) : List Char := (cs.take (position cs.length j)).drop (position cs.length i)

def contains (a : List Char) : List Char → Bool
  | [] => a.isEmpty
  | c :: cs => a.isPrefixOf (c :: cs) || contains a cs

/-- `replace` for `a` that is not empty. The first `skip` characters are part of an `a` that is replaced already -/
def replace (a b : List Char) : Nat → List Char → List Char
  | _, [] => []
  | skip + 1, _ :: cs => replace a b skip cs
  | 0, c :: cs => if a.isPrefixOf (c :: cs) then b ++ replace a b (a.length - 1) cs else c :: replace a b 0 cs

/-- `split` for a separator that is not empty; `part` is the part so far, backwards -/
def split (sep : List Char) : Nat → List Char → List Char → List (List Char)
  | _, part, [] => [part.reverse]
  | skip + 1, part, _ :: cs => split sep skip part cs
  | 0, part, c :: cs => if sep.isPrefixOf (c :: cs) then part.reverse :: split sep (sep.length - 1) [] cs else split sep 0 (c :: part) cs

def isSpace (c : Char) : Bool := c == ' ' || (9 ≤ c.toNat && c.toNat ≤ 13)
def trimStart (cs : List Char) : List Char := cs.dropWhile isSpace
def trimEnd (cs : List Char) : List Char := (cs.reverse.dropWhile isSpace).reverse

def lower (c : Char) : Char := if 'A' ≤ c && c ≤ 'Z' then Char.ofNat (c.toNat + 32) else c
def upper (c : Char) : Char := if 'a' ≤ c && c ≤ 'z' then Char.ofNat (c.toNat - 32) else c

/-- The value of a digit, of any base up to 36 -/
def digit (c : Char) : Option Nat :=
  if '0' ≤ c && c ≤ '9' then some (c.toNat - 48)
  else if 'a' ≤ c && c ≤ 'z' then some (c.toNat - 87)
  else if 'A' ≤ c && c ≤ 'Z' then some (c.toNat - 55)
  else none

/-- The number with these digits -/
def number (base : Nat) (cs : List Char) : Option Nat :=
  if cs.isEmpty then none
  else cs.foldlM (fun n c => (digit c).bind fun d => if d < base then some (n * base + d) else none) 0

def simpleEscape : Char → Option Char
  | 'n' => some '\n' | 't' => some '\t' | 'r' => some '\r'
  | '0' => some (Char.ofNat 0) | 'a' => some (Char.ofNat 7) | 'b' => some (Char.ofNat 8)
  | 'f' => some (Char.ofNat 12) | 'v' => some (Char.ofNat 11)
  | '/' => some '/' | '\\' => some '\\' | '"' => some '"' | '\'' => some '\'' | '`' => some '`'
  | _ => none

/-- A character of an escape: its code point in hexadecimal -/
def code (cs : List Char) : Option Char :=
  (number 16 cs).bind fun n => if n.isValidChar then some (Char.ofNat n) else none

/-- The escape after a backslash: its character and what follows it, or what is wrong -/
def escape : List Char → Except (List Char) (Char × List Char)
  | [] => .error []
  | 'x' :: cs => match cs with
    | a :: b :: r => match code [a, b] with
      | some c => .ok (c, r)
      | none => .error ['x']
    | _ => .error ['x']
  | 'u' :: '{' :: cs =>
    let ds := cs.takeWhile (· != '}')
    match cs.drop ds.length with
    | _ :: r => match (if ds.length ≤ 6 then code ds else none) with
      | some c => .ok (c, r)
      | none => .error ['u']
    | [] => .error ['u']
  | 'u' :: a :: b :: c :: d :: r =>
    match number 16 [a, b, c, d] with
    | none => .error ['u']
    | some h =>
      if h < 0xD800 || 0xE000 ≤ h then .ok (Char.ofNat h, r)
      else match r with
        | '\\' :: 'u' :: e :: f :: g :: i :: r' => match number 16 [e, f, g, i] with
          | some l =>
            if h < 0xDC00 && 0xDC00 ≤ l && l < 0xE000 then .ok (Char.ofNat (0x10000 + (h - 0xD800) * 0x400 + (l - 0xDC00)), r')
            else .error ['u']
          | none => .error ['u']
        | _ => .error ['u']
  | c :: cs => match simpleEscape c with
    | some d => .ok (d, cs)
    | none => .error [c]

/-- The escapes replaced, or the first wrong one. `n` is at least the number of characters -/
def unescape : Nat → List Char → Except (List Char) (List Char)
  | n + 1, '\\' :: cs => do
    let (c, r) ← escape cs
    return c :: (← unescape n r)
  | n + 1, c :: cs => do return c :: (← unescape n cs)
  | _, _ => .ok []

end Pact.Strings
