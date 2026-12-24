(* ---------------- Functions on strings ---------------- *)
(* Only in parsers whose spec uses them. Positions count characters. *)

(* The place after the character at i (each byte that is in no character is one) *)
let ty_after (s : string) (i : int) : int =
  let d = String.get_utf_8_uchar s i in
  if Uchar.utf_decode_is_valid d then i + Uchar.utf_decode_length d else i + 1

let ty_count (s : string) : int =
  let rec go i n = if i >= String.length s then n else go (ty_after s i) (n + 1) in
  go 0 0

(* The characters from..to; negative positions count from the end, and those outside are the nearest
   ones inside *)
let ty_sub (s : string) (from : int) (upto : int) : string =
  let n = ty_count s in
  let place k = max 0 (min n (if k < 0 then k + n else k)) in
  let from = place from and upto = place upto in
  if from >= upto then ""
  else begin
    let rec skip i k = if k = 0 then i else skip (ty_after s i) (k - 1) in
    let i = skip 0 from in
    String.sub s i (skip i (upto - from) - i)
  end

(* Where t is in s, from i on, or -1 *)
let ty_find (s : string) (t : string) (i : int) : int =
  let n = String.length s and m = String.length t in
  let rec same i k = k = m || (String.unsafe_get s (i + k) = String.unsafe_get t k && same i (k + 1)) in
  let rec go i = if i + m > n then -1 else if same i 0 then i else go (i + 1) in
  go i

let ty_contains (s : string) (t : string) : bool = ty_find s t 0 >= 0

let ty_starts_with (s : string) (t : string) : bool = String.starts_with ~prefix:t s
let ty_ends_with (s : string) (t : string) : bool = String.ends_with ~suffix:t s

let ty_split (s : string) (sep : string) : string list =
  if sep = "" then [ s ]
  else
    let rec go i acc =
      match ty_find s sep i with
      | -1 -> List.rev (String.sub s i (String.length s - i) :: acc)
      | j -> go (j + String.length sep) (String.sub s i (j - i) :: acc)
    in
    go 0 []

let ty_join (xs : string list) (sep : string) : string = String.concat sep xs

let ty_replace (s : string) (from : string) (into : string) : string =
  if from = "" then s else String.concat into (ty_split s from)

let ty_is_space (c : char) : bool = c = ' ' || (c >= '\t' && c <= '\r')

let ty_trim_start (s : string) : string =
  let n = String.length s in
  let rec go i = if i < n && ty_is_space s.[i] then go (i + 1) else i in
  let i = go 0 in
  String.sub s i (n - i)

let ty_trim_end (s : string) : string =
  let rec go i = if i > 0 && ty_is_space s.[i - 1] then go (i - 1) else i in
  String.sub s 0 (go (String.length s))

let ty_trim (s : string) : string = ty_trim_end (ty_trim_start s)

(* The value of a letter or digit as a digit, or 99 *)
let ty_digit (c : char) : int =
  match c with
  | '0' .. '9' -> Char.code c - 48
  | 'a' .. 'z' -> Char.code c - 87
  | 'A' .. 'Z' -> Char.code c - 55
  | _ -> 99

(* As an Int64; [base] is an int *)
let ty_int64_of_base (s : string) (base : int) (loc : loc) : int64 =
  if base < 2 || base > 36 then raise (Ty_error (ty_msg "parse_int: the base {0} is not between 2 and 36" [ string_of_int base ], loc));
  let n = String.length s in
  let from = if n > 0 && s.[0] = '-' then 1 else 0 in
  let rec valid i = i >= n || (ty_digit s.[i] < base && valid (i + 1)) in
  if n = from || not (valid from) then raise (Ty_error (ty_msg "parse_int: invalid integer {0}" [ ty_py_repr s ], loc));
  let base = Int64.of_int base in
  let limit = Int64.div Int64.min_int base in
  (* Negative, as there is one more of these *)
  let rec go i v =
    if i >= n then v
    else begin
      let next = Int64.sub (Int64.mul v base) (Int64.of_int (ty_digit s.[i])) in
      if v < limit || next > 0L then raise (Ty_error (ty_msg "parse_int: integer out of range {0}" [ ty_py_repr s ], loc));
      go (i + 1) next
    end
  in
  let v = go from 0L in
  if from = 1 then v
  else if v = Int64.min_int then raise (Ty_error (ty_msg "parse_int: integer out of range {0}" [ ty_py_repr s ], loc))
  else Int64.neg v

(* The number nearest to m * 2^e (and a bit more if [more], with m >= 2^56), to even if there are two *)
let ty_scaled (m : int64) (e : int) (more : bool) : float =
  let rec length n m = if m = 0L then n else length (n + 1) (Int64.shift_right_logical m 1) in
  let bits = length 0 m in
  let top = e + bits - 1 in
  (* The bits that a number of this size has *)
  let keep = if top >= -1022 then 53 else top + 1075 in
  if bits = 0 || keep < 0 then 0.0
  else if top > 1023 then Float.infinity
  else begin
    let drop = bits - keep in
    let q =
      if drop <= 0 then Int64.shift_left m (-drop)
      else begin
        let q = Int64.shift_right_logical m drop in
        let rest = Int64.logand m (Int64.pred (Int64.shift_left 1L drop)) in
        let half = Int64.shift_left 1L (drop - 1) in
        if rest > half || (rest = half && (more || Int64.logand q 1L = 1L)) then Int64.succ q else q
      end
    in
    (* (A carry goes into the exponent) *)
    Int64.float_of_bits (Int64.add q (Int64.shift_left (Int64.of_int (max 0 (top + 1022))) 52))
  end

(* A sign, 0x, hexadecimal digits with a point, and p with a decimal exponent; only a digit has to be
   there. To the nearest number *)
let ty_hex_float (s : string) (loc : loc) : float =
  let n = String.length s in
  let bad () = raise (Ty_error (ty_msg "parse_float: invalid float {0}" [ ty_py_repr s ], loc)) in
  let is i c = i < n && s.[i] = c in
  let sign i = if is i '+' || is i '-' then i + 1 else i in
  let from = sign 0 in
  let from = if is from '0' && (is (from + 1) 'x' || is (from + 1) 'X') then from + 2 else from in
  (* The number is m * 2^e, and a bit more if [more] *)
  let m = ref 0L and e = ref 0 and more = ref false and some = ref false in
  let rec digits i point =
    if is i '.' && not point then digits (i + 1) true
    else if i < n && ty_digit s.[i] < 16 then begin
      let d = ty_digit s.[i] in
      some := true;
      if !m < 0x100000000000000L then begin
        m := Int64.add (Int64.shift_left !m 4) (Int64.of_int d);
        if point then e := !e - 4
      end
      else begin
        if d <> 0 then more := true;
        if not point then e := !e + 4
      end;
      digits (i + 1) point
    end
    else i
  in
  let i = digits from false in
  if not !some then bad ();
  if i < n then begin
    if not (is i 'p' || is i 'P') then bad ();
    let from = sign (i + 1) in
    if not (ty_is_digits s from) then bad ();
    let exp = ref 0 in
    for k = from to n - 1 do
      exp := min 0x4000000000000 ((!exp * 10) + ty_digit s.[k])
    done;
    e := if is (i + 1) '-' then !e - !exp else !e + !exp
  end;
  let f = ty_scaled !m !e !more in
  if is 0 '-' then -.f else f

let ty_unescape (s : string) (loc : loc) : string =
  let n = String.length s in
  let b = Buffer.create n in
  (* The number of the hexadecimal digits i..j, or -1 *)
  let hex i j =
    if i >= j || j > n then -1
    else begin
      let v = ref 0 in
      for k = i to j - 1 do
        let d = ty_digit s.[k] in
        v := if d < 16 && !v >= 0 then (!v * 16) + d else -1
      done;
      !v
    end
  in
  let rec go i =
    match String.index_from_opt s i '\\' with
    | None -> Buffer.add_substring b s i (n - i)
    | Some j ->
      Buffer.add_substring b s i (j - i);
      let i = j + 1 in
      let next = if i < n then ty_after s i else i in
      let c, next =
        match String.sub s i (next - i) with
        | "n" -> (10, next)
        | "t" -> (9, next)
        | "r" -> (13, next)
        | "0" -> (0, next)
        | "a" -> (7, next)
        | "b" -> (8, next)
        | "f" -> (12, next)
        | "v" -> (11, next)
        | "/" | "\\" | "\"" | "'" | "`" -> (Char.code s.[i], next)
        | "x" -> (hex next (next + 2), next + 2)
        | "u" when next < n && s.[next] = '{' -> begin
          match String.index_from_opt s next '}' with
          | Some k when k - next <= 7 -> (hex (next + 1) k, k + 1)
          | _ -> (-1, next)
        end
        | "u" ->
          let h = hex next (next + 4) in
          let after = next + 4 in
          let l = if after + 1 < n && s.[after] = '\\' && s.[after + 1] = 'u' then hex (after + 2) (after + 6) else -1 in
          if h asr 10 = 0x36 && l asr 10 = 0x37 then (0x10000 + ((h land 0x3FF) lsl 10) + (l land 0x3FF), after + 6) else (h, after)
        | _ -> (-1, next)
      in
      if not (Uchar.is_valid c) then raise (Ty_error (ty_msg "unescape: invalid escape {0}" [ ty_py_repr ("\\" ^ String.sub s i ((if i < n then ty_after s i else i) - i)) ], loc));
      Buffer.add_utf_8_uchar b (Uchar.of_int c);
      go next
  in
  go 0;
  Buffer.contents b
