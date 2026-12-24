(* ---------------- Integers: OCaml's int (the default) ---------------- *)
(* Pact's int is OCaml's 63-bit int. No result is ever wrapped: an operation whose exact result
   does not fit in 63 bits raises the action error "integer overflow" (the other targets compute
   in 64 bits, so within 63 bits the results are the same). The checks are sign tests. *)

type ty_int = int

let ty_overflow (loc : loc) = raise (Ty_error (ty_text "integer overflow", loc))

(* Overflow iff a and b have the same sign and the sum has the other one *)
let[@inline] ty_int_add (a : int) (b : int) (loc : loc) : int =
  let s = a + b in
  if (a lxor s) land (b lxor s) < 0 then ty_overflow loc else s

(* Overflow iff a and b have different signs and the difference has b's *)
let[@inline] ty_int_sub (a : int) (b : int) (loc : loc) : int =
  let s = a - b in
  if (a lxor b) land (a lxor s) < 0 then ty_overflow loc else s

let[@inline] ty_int_neg (a : int) (loc : loc) : int = if a = min_int then ty_overflow loc else -a

let ty_int_mul_slow (a : int) (b : int) (loc : loc) : int =
  if a = 0 || b = 0 then 0
  else
    let p = a * b in
    if (a = -1 && b = min_int) || (b = -1 && a = min_int) || p / a <> b then ty_overflow loc else p

(* Both operands in [-2^30, 2^30): the product fits; otherwise check by dividing back *)
let[@inline] ty_int_mul (a : int) (b : int) (loc : loc) : int =
  if ((a + 0x40000000) lor (b + 0x40000000)) land (-0x80000000) = 0 then a * b else ty_int_mul_slow a b loc

(* `/` truncates toward zero, `%` has the sign of a (as OCaml's own); a zero divisor is an error,
   and so is the smallest int divided by -1 (2^62 does not fit) *)
let ty_int_div (a : int) (b : int) (loc : loc) : int =
  if b = 0 then raise (Ty_error (ty_text "division by zero", loc))
  else if b = -1 && a = min_int then raise (Ty_error (ty_text "integer overflow in division", loc))
  else a / b

let ty_int_rem (a : int) (b : int) (loc : loc) : int =
  if b = 0 then raise (Ty_error (ty_text "division by zero", loc)) else a mod b

(* Shift counts are 0..63 as in the other targets *)
let ty_shift_count (b : int) (loc : loc) : int =
  if b >= 0 && b < 64 then b else raise (Ty_error (ty_msg "shift count out of range: {0}" [ string_of_int b ], loc))

(* Exact: overflow iff shifting back does not give a *)
let ty_int_shl (a : int) (b : int) (loc : loc) : int =
  let n = ty_shift_count b loc in
  if n >= 63 then (if a = 0 then 0 else ty_overflow loc)
  else
    let r = a lsl n in
    if r asr n <> a then ty_overflow loc else r

let ty_int_shr (a : int) (b : int) (loc : loc) : int =
  let n = ty_shift_count b loc in
  if n >= 63 then (if a < 0 then -1 else 0) else a asr n

let ty_int_of_string (s : string) (loc : loc) : int =
  let from = if String.length s > 0 && s.[0] = '-' then 1 else 0 in
  if not (ty_is_digits s from) then raise (Ty_error (ty_msg "parse_int: invalid integer {0}" [ ty_py_repr s ], loc));
  match int_of_string_opt s with
  | Some n -> n
  | None -> raise (Ty_error (ty_msg "parse_int: integer out of range {0}" [ ty_py_repr s ], loc))

let ty_char_code (s : string) : int = ty_char_code_int s
let ty_char_of (n : int) : string = ty_char_of_int (if n <= 0x10FFFF then n else -1)
let ty_sexp_int (b : Buffer.t) (n : int) = Buffer.add_string b (string_of_int n)

(*@@STRINGS@@*)
let ty_str_len (s : string) : int = ty_count s
let ty_slice : string -> int -> int -> string = ty_sub

let ty_int_of_base (s : string) (base : int) (loc : loc) : int =
  let v = ty_int64_of_base s base loc in
  if Int64.of_int (Int64.to_int v) <> v then raise (Ty_error (ty_msg "parse_int: integer out of range {0}" [ ty_py_repr s ], loc));
  Int64.to_int v
