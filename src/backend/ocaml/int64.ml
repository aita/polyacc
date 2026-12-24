(* ---------------- Integers: int64 (--opt int=int64) ---------------- *)
(* Pact's int is int64: bit-identical with the other targets. + - * and unary - wrap (inline
   Int64 operations in the generated code). *)

type ty_int = int64

(* The integer operators that can fail (DESIGN §3.5): `/` truncates toward zero, `%` has the sign
   of a, `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count
   outside 0..63 are errors. *)
let ty_int_div (a : int64) (b : int64) (loc : loc) : int64 =
  if b = 0L then raise (Ty_error (ty_text "division by zero", loc))
  else if b = -1L && a = Int64.min_int then raise (Ty_error (ty_text "integer overflow in division", loc))
  else Int64.div a b

let ty_int_rem (a : int64) (b : int64) (loc : loc) : int64 =
  if b = 0L then raise (Ty_error (ty_text "division by zero", loc)) else Int64.rem a b

let ty_shift_count (b : int64) (loc : loc) : int =
  if b >= 0L && b < 64L then Int64.to_int b
  else raise (Ty_error (ty_msg "shift count out of range: {0}" [ Int64.to_string b ], loc))

let ty_int_shl (a : int64) (b : int64) (loc : loc) : int64 = Int64.shift_left a (ty_shift_count b loc)
let ty_int_shr (a : int64) (b : int64) (loc : loc) : int64 = Int64.shift_right a (ty_shift_count b loc)

let ty_int_of_string (s : string) (loc : loc) : int64 =
  let from = if String.length s > 0 && s.[0] = '-' then 1 else 0 in
  if not (ty_is_digits s from) then raise (Ty_error (ty_msg "parse_int: invalid integer {0}" [ ty_py_repr s ], loc));
  match Int64.of_string_opt s with
  | Some n -> n
  | None -> raise (Ty_error (ty_msg "parse_int: integer out of range {0}" [ ty_py_repr s ], loc))

let ty_char_code (s : string) : int64 = Int64.of_int (ty_char_code_int s)

let ty_char_of (n : int64) : string =
  ty_char_of_int (if n >= 0L && n <= 0x10FFFFL then Int64.to_int n else -1)

let ty_sexp_int (b : Buffer.t) (n : int64) = Buffer.add_string b (Int64.to_string n)

(*@@STRINGS@@*)
let ty_str_len (s : string) : int64 = Int64.of_int (ty_count s)

(* (An int, for the positions: no string is that long) *)
let ty_position (n : int64) : int = Int64.to_int (max (-0x3FFFFFFFFFFFFFFFL) (min 0x3FFFFFFFFFFFFFFFL n))
let ty_slice (s : string) (from : int64) (upto : int64) : string = ty_sub s (ty_position from) (ty_position upto)
let ty_int_of_base (s : string) (base : int64) (loc : loc) : int64 =
  if base < 2L || base > 36L then raise (Ty_error (ty_msg "parse_int: the base {0} is not between 2 and 36" [ Int64.to_string base ], loc));
  ty_int64_of_base s (Int64.to_int base) loc
