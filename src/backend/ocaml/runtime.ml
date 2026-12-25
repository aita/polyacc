(* ---------------------------------------------------------------------------
   polypact runtime (OCaml). Generated code; do not edit.
   --------------------------------------------------------------------------- *)

(** A source position. [offset] is a UTF-8 byte offset; [line] and [col] are 1-based ([col]
    counts characters). *)
type pos = { offset : int; line : int; col : int }

(** Half-open range [\[start, end_)]. *)
type loc = { start : pos; end_ : pos }

let start_pos = { offset = 0; line = 1; col = 1 }
let no_loc = { start = start_pos; end_ = start_pos }

(** [line:col] *)
let string_of_pos (p : pos) = string_of_int p.line ^ ":" ^ string_of_int p.col

(** [line:col-line:col] *)
let string_of_loc (l : loc) = string_of_pos l.start ^ "-" ^ string_of_pos l.end_

(** A value of a variant type: the constructor ([kind]) and the source range it was built from
    ([loc], not part of [to_sexp]). *)
type 'k node = { kind : 'k; loc : loc }

(** One lexical, syntax, or semantic-action error. It is also the value of the [error] symbol in
    actions (the spec type [SyntaxError]). [found] is the display name of the offending token
    ("" for action errors). *)
type syntax_error = {
  loc : loc;
  message : string;
  expected : string list;
  found : string;
  (* #if locale *)
  source : string;  (** The message for [message_in]: its template and arguments. *)
  (* #end *)
}

(** [line:col: message] *)
let string_of_syntax_error (e : syntax_error) = string_of_pos e.loc.start ^ ": " ^ e.message

(* ---------------- Messages ---------------- *)

(* A template with its arguments in place of [{0}], [{1}], ...; [{{0}] stands for the text [{0}] *)
let ty_fill (template : string) (args : string list) : string =
  let b = Buffer.create 64 and n = String.length template in
  let at i c = i < n && template.[i] = c in
  let rec digits j k = if j < n && template.[j] >= '0' && template.[j] <= '9' then digits (j + 1) (min ((k * 10) + Char.code template.[j] - 48) 1000) else (j, k) in
  let rec go i =
    if i < n then begin
      let quoted = at (i + 1) '{' in
      let from = if quoted then i + 2 else i + 1 in
      let j, k = if at i '{' then digits from 0 else (from, 0) in
      if j > from && at j '}' then begin
        let arg = if quoted then None else List.nth_opt args k in
        Buffer.add_string b
          (match arg with
           | Some a -> a
           | None -> if quoted then String.sub template (i + 1) (j - i) else String.sub template i (j + 1 - i));
        go (j + 1)
      end
      else begin
        Buffer.add_char b template.[i];
        go (i + 1)
      end
    end
  in
  go 0;
  Buffer.contents b

(* #if locale *)
(* A message from its source, which keeps what [message_in] translates apart from the rest: \001 t \003 is
   the message t, \001 t \002 a \002 b \003 the template t with the arguments a and b, which are sources too.
   What is outside of them is the same in all languages. \001 to \004 themselves are written as \004 and A
   to D. *)
let ty_render (source : string) (translate : string -> string) : string =
  let n = String.length source in
  (* [parts]: those before the one in [b], the last first; [outer]: the same around the template *)
  let rec go i b parts outer =
    if i >= n then Buffer.contents b
    else
      match source.[i] with
      | '\001' -> go (i + 1) (Buffer.create 64) [] ((b, parts) :: outer)
      | '\002' -> go (i + 1) (Buffer.create 64) (Buffer.contents b :: parts) outer
      | '\003' -> (
          let text =
            match List.rev (Buffer.contents b :: parts) with
            | [ t ] -> translate t
            | t :: args -> ty_fill (translate t) args
            | [] -> ""
          in
          match outer with
          | (b, parts) :: outer ->
              Buffer.add_string b text;
              go (i + 1) b parts outer
          | [] -> text)
      | '\004' ->
          Buffer.add_char b (Char.chr (Char.code source.[i + 1] land 7));
          go (i + 2) b parts outer
      | c ->
          Buffer.add_char b c;
          go (i + 1) b parts outer
  in
  go 0 (Buffer.create 64) [] []

(* #end *)
(* Text that is not translated, as an argument of [ty_msg] *)
let ty_quote (s : string) : string =
  (* #if locale *)
  if String.exists (fun c -> c >= '\001' && c <= '\004') s then begin
    let b = Buffer.create (String.length s + 8) in
    String.iter
      (fun c ->
        if c >= '\001' && c <= '\004' then begin
          Buffer.add_char b '\004';
          Buffer.add_char b (Char.chr (Char.code c + 0x40))
        end
        else Buffer.add_char b c)
      s;
    Buffer.contents b
  end
  else
  (* #end *)
  s

(* A message or a name without arguments *)
let ty_text (s : string) : string =
  (* #if locale *)
  "\001" ^ ty_quote s ^ "\003"
  (* #end *)
  (* #if !locale *)
  s
  (* #end *)

(* A message: a template and its arguments, from [ty_msg], [ty_text] and [ty_quote] *)
let ty_msg (template : string) (args : string list) : string =
  (* #if locale *)
  "\001" ^ String.concat "\002" (template :: args) ^ "\003"
  (* #end *)
  (* #if !locale *)
  ty_fill template args
  (* #end *)

(* An error with a message that [ty_text] or [ty_msg] made *)
let ty_error (loc : loc) (message : string) (expected : string list) (found : string) : syntax_error =
  (* #if locale *)
  { loc; message = ty_render message Fun.id; expected; found; source = message }
  (* #end *)
  (* #if !locale *)
  { loc; message; expected; found }
  (* #end *)

(* The message of an error as an argument of another *)
let ty_said (e : syntax_error) : string =
  (* #if locale *)
  if e.source <> "" then e.source else
  (* #end *)
  ty_text e.message

(** Raised by extern implementations to report an error at the rule being reduced (or the token
    being converted). *)
exception Action_error of string

(* An error of an action, a conversion or a function, with its location. The message is one that [ty_text]
   or [ty_msg] made *)
exception Ty_error of string * loc

(** The level of a report of a [#\[check\]] function. *)
module Level = struct
  type t = None | Warning | Error

  (** [none], [warning] or [error] *)
  let name (l : t) = match l with None -> "none" | Warning -> "warning" | Error -> "error"
end

(** The level named [none], [warning] or [error]. *)
let level_of_name = function
  | "none" -> Some Level.None
  | "warning" -> Some Level.Warning
  | "error" -> Some Level.Error
  | _ -> None

(** A [diagnostic] declaration: its code ("" if it has none) and its name in kebab-case. *)
type diagnostic_info = { code : string; name : string }

(** What a [#\[check\]] function reported: the level (never [None]), the diagnostic if one was
    given, the message and where. *)
type 'd report = {
  level : Level.t;
  diagnostic : 'd option;
  message : string;
  loc : loc;
  (* #if locale *)
  source : string;  (** As in [syntax_error]. *)
  (* #end *)
}

(* The collector of the reports of a check function *)
type 'd ty_reporter = { level_of : 'd -> Level.t option; mutable out : 'd report list }

(* The level of a report of [d] at [level]: the override, if any (None: dropped) *)
let ty_report_level (r : 'd ty_reporter) (level : Level.t) (d : 'd option) : Level.t =
  match d with
  | Some d -> (match r.level_of d with Some l -> l | None -> level)
  | None -> level

(* Record a report at the level [ty_report_level] gave *)
let ty_report_add (r : 'd ty_reporter) (level : Level.t) (diagnostic : 'd option) (message : string) (loc : loc) : unit =
  (* #if locale *)
  r.out <- { level; diagnostic; message = ty_render message Fun.id; loc; source = message } :: r.out
  (* #end *)
  (* #if !locale *)
  r.out <- { level; diagnostic; message; loc } :: r.out
  (* #end *)

(* Run a check function: the reports in order, an error it raises last *)
let ty_run_check (level_of : 'd -> Level.t option) (f : 'd ty_reporter -> unit) : 'd report list =
  let r = { level_of; out = [] } in
  (match f r with
   | () -> ()
   | exception Ty_error (message, loc) -> ty_report_add r Level.Error None message loc);
  List.rev r.out

(** Why a parse failed: [errors] are the syntax errors, in input order, and [diagnostics] what the start
    rule's [#\[check\]] function reported, warnings too. One of these at least is an error. A parser goes
    on after an error to find the others. [value] is the value beside the errors, which is there only if
    the check alone found errors, or if the grammar says how to go on with a value ([error] rules,
    [#\[repair\]]). *)
type ('d, 'v) parse_error = {
  errors : syntax_error list;
  diagnostics : 'd report list;
  value : 'v option;
}

(** The first error as [line:col: message], and how many more there are. *)
let string_of_parse_error (e : (_, _) parse_error) : string =
  let reports = List.filter (fun (r : _ report) -> r.level = Level.Error) e.diagnostics in
  let more =
    match List.length e.errors + List.length reports - 1 with
    | n when n <= 0 -> ""
    | 1 -> " (and 1 more error)"
    | n -> Printf.sprintf " (and %d more errors)" n
  in
  match (e.errors, reports) with
  | first :: _, _ -> string_of_syntax_error first ^ more
  | [], first :: _ -> string_of_pos first.loc.start ^ ": " ^ first.message ^ more
  | [], [] -> ""

(* #if locale *)
(*@@LOCALES@@*)
(** The languages of [message_in] *)
let locales : string list = List.map fst ty_locales

let ty_translate (locale : string) : string -> string =
  match List.assoc_opt locale ty_locales with
  | Some table -> fun t -> Option.value (Hashtbl.find_opt (Lazy.force table) t) ~default:t
  | None -> Fun.id

(** The message of an error in a language of [locales]. What that does not translate stays English. *)
let message_in (locale : string) (e : syntax_error) : string = ty_render (ty_said e) (ty_translate locale)

(** [message_in] of a report *)
let report_message_in (locale : string) (r : _ report) : string = ty_render r.source (ty_translate locale)

(** [string_of_parse_error] in a language of [locales] *)
let parse_error_message_in (locale : string) (e : (_, _) parse_error) : string =
  let reports = List.filter (fun (r : _ report) -> r.level = Level.Error) e.diagnostics in
  let first = match (e.errors, reports) with e :: _, _ -> Some (e.loc, ty_said e) | [], r :: _ -> Some (r.loc, r.source) | [], [] -> None in
  match first with
  | None -> ""
  | Some (loc, m) ->
      let m =
        match List.length e.errors + List.length reports - 1 with
        | 0 -> m
        | 1 -> ty_msg "{0} (and 1 more error)" [ m ]
        | n -> ty_msg "{0} (and {1} more errors)" [ m; string_of_int n ]
      in
      string_of_pos loc.start ^ ": " ^ ty_render m (ty_translate locale)

(* #end *)
(* Whether a parse has neither syntax errors nor error-level reports *)
let ty_fine (errors : syntax_error list) (reports : 'd report list) : bool =
  errors = [] && List.for_all (fun (r : 'd report) -> r.level <> Level.Error) reports

(** One token. [kind] is a [tok_*] constant; kind 1 (ERROR) carries a [syntax_error]. [value] is
    untyped (the token's value type, [()] for tokens without one). *)
type token = { kind : int; value : Obj.t; loc : loc; text : string }

(** A token with a value of the token's type (use [()] for tokens without a value). *)
let make_token kind v loc text : token = { kind; value = Obj.repr v; loc; text }

let ty_unit : Obj.t = Obj.repr ()

(* In place of a value that is not there: the phrase has a token made up to find more errors, or its
   action failed. (A block of its own, so no value is the same) *)
let ty_void : Obj.t = Obj.repr (ref 0)

let ty_error_of (message : string) (loc : loc) : syntax_error = ty_error loc message [] ""

(* ---------------- Built-ins ---------------- *)

let ty_append a b = List.rev_append (List.rev a) b

let ty_chars (s : string) : string list =
  let n = String.length s in
  let rec go i acc =
    if i >= n then List.rev acc
    else
      let d = String.get_utf_8_uchar s i in
      (* Each byte that is in no character is U+FFFD (its [utf_decode_length] would take those of an
         incomplete character together) *)
      if Uchar.utf_decode_is_valid d then
        let len = Uchar.utf_decode_length d in
        go (i + len) (String.sub s i len :: acc)
      else go (i + 1) ("\xEF\xBF\xBD" :: acc)
  in
  go 0 []

let ty_char_code_int (s : string) : int =
  if s = "" then -1 else Uchar.to_int (Uchar.utf_decode_uchar (String.get_utf_8_uchar s 0))

(* [n] is in range for an int: the caller has checked it fits *)
let ty_char_of_int (n : int) : string =
  let u = if n >= 0 && n <= 0x10FFFF && Uchar.is_valid n then Uchar.of_int n else Uchar.rep in
  let b = Buffer.create 4 in
  Buffer.add_utf_8_uchar b u;
  Buffer.contents b

(* Quote a string the way Python's repr does (for messages identical across languages) *)
let ty_py_repr (s : string) : string =
  let q = if String.contains s '\'' && not (String.contains s '"') then '"' else '\'' in
  let b = Buffer.create (String.length s + 2) in
  Buffer.add_char b q;
  String.iter
    (fun c ->
      match c with
      | '\\' -> Buffer.add_string b "\\\\"
      | '\n' -> Buffer.add_string b "\\n"
      | '\t' -> Buffer.add_string b "\\t"
      | '\r' -> Buffer.add_string b "\\r"
      | c when c = q -> Buffer.add_char b '\\'; Buffer.add_char b c
      | c when Char.code c < 0x20 || Char.code c = 0x7f -> Buffer.add_string b (Printf.sprintf "\\x%02x" (Char.code c))
      | c -> Buffer.add_char b c)
    s;
  Buffer.add_char b q;
  Buffer.contents b

let ty_is_digits s from =
  let n = String.length s in
  let rec go i = i >= n || (s.[i] >= '0' && s.[i] <= '9' && go (i + 1)) in
  from < n && go from

(*@@INT@@*)

(* Digits with an optional fraction, or a fraction, then an optional exponent *)
let ty_is_float_syntax (s : string) (i : int) : bool =
  let n = String.length s in
  let i = ref i in
  let digits () =
    let j = !i in
    while !i < n && s.[!i] >= '0' && s.[!i] <= '9' do incr i done;
    !i - j
  in
  let m = ref (digits ()) in
  if !i < n && s.[!i] = '.' then begin incr i; m := !m + digits () end;
  if !m = 0 then false
  else begin
    let ok = ref true in
    if !i < n && (s.[!i] = 'e' || s.[!i] = 'E') then begin
      incr i;
      if !i < n && (s.[!i] = '+' || s.[!i] = '-') then incr i;
      if digits () = 0 then ok := false
    end;
    !ok && !i = n
  end

let ty_float_of_string (s : string) (loc : loc) : float =
  let from = if String.length s > 0 && (s.[0] = '+' || s.[0] = '-') then 1 else 0 in
  if not (ty_is_float_syntax s from) then raise (Ty_error (ty_msg "parse_float: invalid float {0}" [ ty_py_repr s ], loc));
  match float_of_string_opt s with
  | Some f -> f
  | None -> raise (Ty_error (ty_msg "parse_float: invalid float {0}" [ ty_py_repr s ], loc))

(* The location from the start of one to the end of another, and the empty one at a position *)
let ty_range_loc (a : loc) (b : loc) : loc = { start = a.start; end_ = b.end_ }
let ty_empty_loc (p : pos) : loc = { start = p; end_ = p }

(* ---------------- S-expressions (canonical form for cross-language tests) ---------------- *)

(* The functions below write a value to a buffer *)
let ty_sexp (f : Buffer.t -> 'a -> unit) (v : 'a) : string =
  let b = Buffer.create 256 in
  f b v;
  Buffer.contents b

let ty_sexp_str (b : Buffer.t) (s : string) : unit =
  Buffer.add_char b '"';
  String.iter
    (fun c ->
      match c with
      | '"' -> Buffer.add_string b "\\\""
      | '\\' -> Buffer.add_string b "\\\\"
      | '\n' -> Buffer.add_string b "\\n"
      | '\t' -> Buffer.add_string b "\\t"
      | '\r' -> Buffer.add_string b "\\r"
      | c when Char.code c < 0x20 || Char.code c = 0x7f -> Buffer.add_string b (Printf.sprintf "\\u{%x}" (Char.code c))
      | c -> Buffer.add_char b c)
    s;
  Buffer.add_char b '"'

(* Format a float like Python's repr: the shortest digits that read back as the same float *)
let ty_float_repr (f : float) : string =
  if Float.is_nan f then "nan"
  else if f = Float.infinity then "inf"
  else if f = Float.neg_infinity then "-inf"
  else begin
    let rec shortest p =
      let s = Printf.sprintf "%.*e" p f in
      if p >= 17 || float_of_string s = f then s else shortest (p + 1)
    in
    let s = shortest 0 in
    let e = String.index s 'e' in
    let mant = String.sub s 0 e in
    let exp = int_of_string (String.sub s (e + 1) (String.length s - e - 1)) in
    let neg = mant.[0] = '-' in
    let digits = String.concat "" (String.split_on_char '.' (if neg then String.sub mant 1 (String.length mant - 1) else mant)) in
    let nd = String.length digits in
    let out =
      if exp < -4 || exp >= 16 then
        let m = if nd > 1 then String.sub digits 0 1 ^ "." ^ String.sub digits 1 (nd - 1) else digits in
        Printf.sprintf "%se%c%02d" m (if exp < 0 then '-' else '+') (abs exp)
      else if exp < 0 then "0." ^ String.make (-exp - 1) '0' ^ digits
      else if nd <= exp + 1 then digits ^ String.make (exp + 1 - nd) '0' ^ ".0"
      else String.sub digits 0 (exp + 1) ^ "." ^ String.sub digits (exp + 1) (nd - exp - 1)
    in
    if neg then "-" ^ out else out
  end

let ty_sexp_float (b : Buffer.t) (f : float) = Buffer.add_string b (ty_float_repr f)
let ty_sexp_bool (b : Buffer.t) (v : bool) = Buffer.add_string b (if v then "true" else "false")
let ty_sexp_unit (b : Buffer.t) () = Buffer.add_string b "()"

let ty_sexp_loc (b : Buffer.t) (l : loc) =
  Printf.bprintf b "@%d:%d-%d:%d" l.start.line l.start.col l.end_.line l.end_.col

(* Pact's Map<K, V> (DESIGN §3.5): a persistent AVL tree, as in the standard library's Map but
   polymorphic, ordered by Stdlib.compare. For the key types Pact allows this is the order of
   to_sexp in every target: int64 by value, strings by bytes (code points of UTF-8), false before
   true, enum constructors in declaration order. *)
module Pmap = struct
  type ('k, 'v) t = Empty | Node of { l : ('k, 'v) t; k : 'k; v : 'v; r : ('k, 'v) t; h : int }

  let empty : ('k, 'v) t = Empty
  let height = function Empty -> 0 | Node { h; _ } -> h

  let create l k v r = Node { l; k; v; r; h = 1 + max (height l) (height r) }

  let bal l k v r =
    let hl = height l and hr = height r in
    if hl > hr + 2 then
      match l with
      | Node { l = ll; k = lk; v = lv; r = lr; _ } ->
          if height ll >= height lr then create ll lk lv (create lr k v r)
          else (
            match lr with
            | Node { l = lrl; k = lrk; v = lrv; r = lrr; _ } -> create (create ll lk lv lrl) lrk lrv (create lrr k v r)
            | Empty -> assert false)
      | Empty -> assert false
    else if hr > hl + 2 then
      match r with
      | Node { l = rl; k = rk; v = rv; r = rr; _ } ->
          if height rr >= height rl then create (create l k v rl) rk rv rr
          else (
            match rl with
            | Node { l = rll; k = rlk; v = rlv; r = rlr; _ } -> create (create l k v rll) rlk rlv (create rlr rk rv rr)
            | Empty -> assert false)
      | Empty -> assert false
    else create l k v r

  let rec add (key : 'k) (value : 'v) (m : ('k, 'v) t) : ('k, 'v) t =
    match m with
    | Empty -> Node { l = Empty; k = key; v = value; r = Empty; h = 1 }
    | Node { l; k; v; r; h } ->
        let c = compare key k in
        if c = 0 then Node { l; k; v = value; r; h }
        else if c < 0 then bal (add key value l) k v r
        else bal l k v (add key value r)

  let rec find_opt (key : 'k) (m : ('k, 'v) t) : 'v option =
    match m with
    | Empty -> None
    | Node { l; k; v; r; _ } ->
        let c = compare key k in
        if c = 0 then Some v else find_opt key (if c < 0 then l else r)

  let rec remove_min = function
    | Empty -> assert false
    | Node { l = Empty; r; _ } -> r
    | Node { l; k; v; r; _ } -> bal (remove_min l) k v r

  let rec min_binding = function
    | Empty -> assert false
    | Node { l = Empty; k; v; _ } -> (k, v)
    | Node { l; _ } -> min_binding l

  let merge t1 t2 =
    match (t1, t2) with
    | Empty, t | t, Empty -> t
    | _ ->
        let k, v = min_binding t2 in
        bal t1 k v (remove_min t2)

  let rec remove (key : 'k) (m : ('k, 'v) t) : ('k, 'v) t =
    match m with
    | Empty -> Empty
    | Node { l; k; v; r; _ } ->
        let c = compare key k in
        if c = 0 then merge l r else if c < 0 then bal (remove key l) k v r else bal l k v (remove key r)

  (* The bindings in key order *)
  let bindings (m : ('k, 'v) t) : ('k * 'v) list =
    let rec go acc = function Empty -> acc | Node { l; k; v; r; _ } -> go ((k, v) :: go acc r) l in
    go [] m

  let rec cardinal = function Empty -> 0 | Node { l; r; _ } -> cardinal l + 1 + cardinal r
end

let ty_sexp_map (fk : Buffer.t -> 'k -> unit) (fv : Buffer.t -> 'v -> unit) (b : Buffer.t) (m : ('k, 'v) Pmap.t) : unit =
  Buffer.add_string b "(Map";
  List.iter
    (fun (k, v) ->
      Buffer.add_string b " (";
      fk b k;
      Buffer.add_char b ' ';
      fv b v;
      Buffer.add_char b ')')
    (Pmap.bindings m);
  Buffer.add_char b ')'

let ty_sexp_list (f : Buffer.t -> 'a -> unit) (b : Buffer.t) (l : 'a list) : unit =
  Buffer.add_char b '[';
  List.iteri (fun i x -> if i > 0 then Buffer.add_char b ' '; f b x) l;
  Buffer.add_char b ']'

let ty_sexp_option (f : Buffer.t -> 'a -> unit) (b : Buffer.t) (o : 'a option) : unit =
  match o with
  | None -> Buffer.add_string b "None"
  | Some x ->
      Buffer.add_string b "(Some ";
      f b x;
      Buffer.add_char b ')'

(* The form used at the top level: an option is shown as its value *)
let ty_sexp_option_top (f : Buffer.t -> 'a -> unit) (b : Buffer.t) (o : 'a option) : unit =
  match o with None -> Buffer.add_string b "None" | Some x -> f b x

let ty_sx_syntax_error (b : Buffer.t) (e : syntax_error) : unit =
  Buffer.add_string b "{SyntaxError :loc ";
  ty_sexp_loc b e.loc;
  Buffer.add_string b " :message ";
  ty_sexp_str b e.message;
  Buffer.add_string b " :expected ";
  ty_sexp_list ty_sexp_str b e.expected;
  Buffer.add_string b " :found ";
  ty_sexp_str b e.found;
  Buffer.add_char b '}'

(** The canonical S-expression of a syntax error. *)
let sexp_syntax_error (e : syntax_error) : string = ty_sexp ty_sx_syntax_error e

(* ---------------- Packed tables ---------------- *)

(* Integers packed in a string: 5 bits per character, low first; a character in '#'..'B' ends a
   number, one in ']'..'|' continues it; zigzag for the sign *)
let ty_unpack (s : string) : int array =
  let n = String.length s in
  let count = ref 0 in
  for i = 0 to n - 1 do
    if Char.code (String.unsafe_get s i) <= 0x42 then incr count
  done;
  let out = Array.make !count 0 in
  let k = ref 0 and acc = ref 0 and shift = ref 0 in
  for i = 0 to n - 1 do
    let c = Char.code (String.unsafe_get s i) in
    if c <= 0x42 then begin
      let v = !acc lor ((c - 0x23) lsl !shift) in
      out.(!k) <- (if v land 1 = 0 then v lsr 1 else -((v + 1) lsr 1));
      incr k;
      acc := 0;
      shift := 0
    end
    else begin
      acc := !acc lor ((c - 0x5d) lsl !shift);
      shift := !shift + 5
    end
  done;
  out

(* Numbers in a string, read in place: the [i]th of 8, 16 or 32 bits, little-endian. [ty_at*] do not
   check [i]. *)
external ty_get16_ne : string -> int -> int = "%caml_string_get16"
external ty_at16_ne : string -> int -> int = "%caml_string_get16u"
external ty_swap16 : int -> int = "%bswap16"
let[@inline] ty_get8 (s : string) (i : int) : int = Char.code (String.get s i)
let[@inline] ty_at8 (s : string) (i : int) : int = Char.code (String.unsafe_get s i)
let[@inline] ty_get16 (s : string) (i : int) : int = if Sys.big_endian then ty_swap16 (ty_get16_ne s (2 * i)) else ty_get16_ne s (2 * i)
let[@inline] ty_at16 (s : string) (i : int) : int = if Sys.big_endian then ty_swap16 (ty_at16_ne s (2 * i)) else ty_at16_ne s (2 * i)
let[@inline] ty_get32 (s : string) (i : int) : int = ty_get16 s (2 * i) lor (ty_get16 s ((2 * i) + 1) lsl 16)
let[@inline] ty_at32 (s : string) (i : int) : int = ty_at16 s (2 * i) lor (ty_at16 s ((2 * i) + 1) lsl 16)
(*@@NUMBERS@@*)
(*@@ENGINE@@*)
(* ---------------- Lexing ---------------- *)

(* The lexers of all configurations are merged: they differ in the start state *)
type ty_lex_tables = {
  byte_class : string;
  num_classes : int;
  (* State 0 is dead *)
  trans : string;
  (* 0: not accepting, 1: skip, else the terminal *)
  accept : string;
  start_state : int;
  (*@if kept*)
  kinds : int;  (* the first kind of a kept skip *)
  (*@end*)
  (*@if contexts*)
  (* Of the codes in [accept] from [special_from] on: the kind, the code for the conversion, and what happens
     to the lexical context (0: nothing, 1: leave it, 2 + c: enter context c) *)
  special_from : int;
  special : (int * int * int) array;
  (* By context: where its tokens start, and what messages call it ("" for main) *)
  starts : int array;
  contexts : string array;
  (*@end*)
}
(*@if kept*)

(** A piece of the input that a [skip] with a name matched *)
type skipped_text = { skipped_kind : int; skipped_text : string; skipped_loc : loc }

(* With the end of the token before it and the start of the one after it *)
type ty_skipped = { what : skipped_text; after : int; mutable before : int }

(** What the skips with names matched. Make one with [skipped_list ()] and give it to a parse function or
    [tokenize]. *)
type skipped_list = {
  mutable ty_items : ty_skipped list;  (* the last one first *)
  mutable ty_array : ty_skipped array option;  (* the same in order, once looked up *)
  mutable ty_open : ty_skipped list;  (* those after which no token has come *)
  mutable ty_end : int;  (* the end of the last token *)
}

let skipped_list () : skipped_list = { ty_items = []; ty_array = None; ty_open = []; ty_end = 0 }

(** All of it, in input order *)
let skipped_items (l : skipped_list) : skipped_text list = List.rev_map (fun s -> s.what) l.ty_items

let ty_skipped_find (l : skipped_list) (side : ty_skipped -> int) (offset : int) : skipped_text list =
  let a =
    match l.ty_array with
    | Some a -> a
    | None ->
        let a = Array.of_list (List.rev l.ty_items) in
        l.ty_array <- Some a;
        a
  in
  let lo = ref 0 and hi = ref (Array.length a) in
  while !lo < !hi do
    let mid = (!lo + !hi) / 2 in
    if side a.(mid) <= offset then lo := mid + 1 else hi := mid
  done;
  let rec go i acc = if i >= 0 && side a.(i) = offset then go (i - 1) (a.(i).what :: acc) else acc in
  go (!lo - 1) []

(** What was skipped right before [loc], the location of a token or phrase: since the token before it *)
let skipped_before (l : skipped_list) (loc : loc) : skipped_text list = ty_skipped_find l (fun s -> s.before) loc.start.offset

(** What was skipped right after [loc], the location of a token or phrase: up to the next token *)
let skipped_after (l : skipped_list) (loc : loc) : skipped_text list = ty_skipped_find l (fun s -> s.after) loc.end_.offset

let ty_skipped_clear (l : skipped_list) : unit =
  l.ty_items <- [];
  l.ty_array <- None;
  l.ty_open <- [];
  l.ty_end <- 0

let ty_skipped_add (skipped : skipped_list option) (skipped_kind : int) (text : string) (start : pos) (end_ : pos) : unit =
  match skipped with
  | None -> ()
  | Some l ->
      let skipped_text = String.sub text start.offset (end_.offset - start.offset) in
      let s = { what = { skipped_kind; skipped_text; skipped_loc = { start; end_ } }; after = l.ty_end; before = max_int } in
      l.ty_items <- s :: l.ty_items;
      l.ty_array <- None;
      l.ty_open <- s :: l.ty_open

(* For each token *)
let ty_skipped_token (skipped : skipped_list option) (loc : loc) : unit =
  match skipped with
  | None -> ()
  | Some l ->
      List.iter (fun s -> s.before <- loc.start.offset) l.ty_open;
      l.ty_open <- [];
      l.ty_end <- loc.end_.offset
(*@end*)
(*@if contexts*)

(* Lexical contexts nested deeper than this are an error *)
let ty_max_contexts = 10_000

(* The error at the end of the input, if it is inside a context with a name: [stack] has the contexts that were
   entered, and where, the innermost first *)
let ty_unclosed (t : ty_lex_tables) (stack : (int * pos) list) (pos : pos) : token option =
  match List.find_opt (fun (c, _) -> c > 0) stack with
  | None -> None
  | Some (c, at) ->
      let loc = { start = pos; end_ = pos } in
      let message = ty_msg "end of input inside {0}, which begins at {1}" [ ty_text t.contexts.(c); string_of_pos at ] in
      let info = ty_error loc message [] "end of input" in
      Some { kind = 1; value = Obj.repr info; loc; text = "" }
(*@end*)

(* What lexing remembers. Matching the longest token may look far ahead for nothing: a comment that is
   never closed is known to be none only at the end of the input. So that the next one does not do the
   same again, what such a scan came through (every [ty_far_step] bytes, a position and state after which
   no token ended) is remembered, and a scan that comes there stops. So lexing is linear (Reps,
   Maximal-munch tokenization in linear time). *)
type ty_far = {
  mutable far_states : int list array;  (* at each multiple of [ty_far_step] (or empty: nothing yet) *)
  mutable far_end : int;  (* up to where *)
}

let ty_far_step = 32

(* The longest match from [start] on, as in [ty_lex]: its length (0: none) and accept code. Uses and
   extends what is remembered. *)
(*@if contexts*)
let ty_far_match (far : ty_far) (t : ty_lex_tables) (first : int) (text : string) (start : int) : int * int =
(*@else*)
(*@- let ty_far_match (far : ty_far) (t : ty_lex_tables) (text : string) (start : int) : int * int = *)
(*@end*)
  let n = String.length text in
  let step state i = ty_lex_trans t.trans ((state * t.num_classes) + ty_lex_class t.byte_class (Char.code text.[i])) in
  (*@if contexts*)
  let state = ref first and i = ref start in
  let last = ref start and last_state = ref first and acc = ref 0 in
  (*@else*)
  (*@- let state = ref t.start_state and i = ref start in *)
  (*@- let last = ref start and last_state = ref t.start_state and acc = ref 0 in *)
  (*@end*)
  let continue = ref true in
  while !continue && !i < n do
    let nxt = step !state !i in
    if nxt = 0 then continue := false
    else begin
      state := nxt;
      incr i;
      let a = ty_lex_accept t.accept nxt in
      if a <> 0 then begin last := !i; last_state := nxt; acc := a end
      else if !i mod ty_far_step = 0 && !i < far.far_end && List.mem nxt far.far_states.(!i / ty_far_step) then continue := false
    end
  done;
  if !i - !last > 2 * ty_far_step then begin
    if far.far_end = 0 then far.far_states <- Array.make ((n / ty_far_step) + 1) [];
    state := !last_state;
    for j = !last + 1 to !i - 1 do
      state := step !state (j - 1);
      if j mod ty_far_step = 0 then begin
        let k = j / ty_far_step in
        far.far_states.(k) <- !state :: far.far_states.(k)
      end
    done;
    far.far_end <- max far.far_end !i
  end;
  (!last - start, !acc)

let ty_advance (data : string) (pos : pos) (n : int) : pos =
  let line = ref pos.line and col = ref pos.col in
  let stop = pos.offset + n in
  for i = pos.offset to stop - 1 do
    let b = Char.code (String.unsafe_get data i) in
    if b = 10 then begin incr line; col := 1 end else if b land 0xC0 <> 0x80 then incr col
  done;
  { offset = stop; line = !line; col = !col }

(* Gives the next token at each call. EOF repeats *)
type ty_source = unit -> token


(*@if kept*)
let ty_lex (t : ty_lex_tables) (convert : int -> string -> loc -> externs -> Obj.t) (text : string) (x : externs) (skipped : skipped_list option) : ty_source =
  Option.iter ty_skipped_clear skipped;
(*@else*)
(*@- let ty_lex (t : ty_lex_tables) (convert : int -> string -> loc -> externs -> Obj.t) (text : string) (x : externs) : ty_source = *)
(*@end*)
  let n = String.length text in
  (*@if contexts*)
  (* The contexts that were entered, and where; how many; the start state of the innermost *)
  let stack = ref [] and depth = ref 0 and first = ref t.start_state in
  (*@end*)
  (*@if pieces*)
  (* Of the kept skip that is being read: its kind, where it starts, and how many contexts are around it *)
  let piece = ref None in
  (*@end*)
  let out = ref [] in
  let pos = ref start_pos in
  let byte_class = t.byte_class and trans = t.trans and accept = t.accept and nc = t.num_classes in
  let far = { far_states = [||]; far_end = 0 } in
  fun () ->
  while !out = [] && !pos.offset < n do
    let p = !pos in
    let start = p.offset in
    (*@if contexts*)
    let state = ref !first and i = ref (if start < far.far_end then n + (3 * ty_far_step) (* only [ty_far_match] scans *) else start) in
    (*@else*)
    (*@- let state = ref t.start_state and i = ref (if start < far.far_end then n + (3 * ty_far_step) (* only [ty_far_match] scans *) else start) in *)
    (*@end*)
    let last_len = ref 0 and last_acc = ref 0 in
    let continue = ref true in
    while !continue && !i < n do
      let nxt = ty_lex_trans trans ((!state * nc) + ty_lex_class byte_class (Char.code (String.unsafe_get text !i))) in
      if nxt = 0 then continue := false
      else begin
        state := nxt;
        incr i;
        let a = ty_lex_accept accept nxt in
        if a <> 0 then begin last_len := !i - start; last_acc := a end
      end
    done;
    if !i - start - !last_len > 2 * ty_far_step then begin
      (*@if contexts*)
      let len, acc = ty_far_match far t !first text start in
      (*@else*)
      (*@- let len, acc = ty_far_match far t text start in *)
      (*@end*)
      last_len := len;
      last_acc := acc
    end;
    if !last_len = 0 then begin
      (* Lexical error: skip one character and hand an error token to the parser *)
      let d = String.get_utf_8_uchar text start in
      (* An invalid byte is reported as U+FFFD (as the other targets do) *)
      let valid = Uchar.utf_decode_is_valid d in
      let len = if valid then Uchar.utf_decode_length d else 1 in
      let ch = String.sub text start len in
      let e = ty_advance text p len in
      let loc = { start = p; end_ = e } in
      let r = ty_py_repr (if valid then ch else "\xEF\xBF\xBD") in
      let info = ty_error loc (ty_msg "unexpected character {0}" [ r ]) [] r in
      out := ({ kind = 1; value = Obj.repr info; loc; text = ch } : token) :: !out;
      (*@if kept*)
      ty_skipped_token skipped loc;
      (*@end*)
      pos := e
    end
    else begin
      let e = ty_advance text p !last_len in
      (*@if contexts*)
      pos := e;
      let kind, code, step = if !last_acc >= t.special_from then t.special.(!last_acc - t.special_from) else (!last_acc, !last_acc, 0) in
      (* Whether nothing is left to do for this text *)
      let finished = ref (kind = 1) in
      if step > 1 && !depth = ty_max_contexts then begin
        (* The rest of the input is not read *)
        let lexeme = String.sub text start !last_len in
        let loc = { start = p; end_ = e } in
        let message = ty_msg "lexical contexts are nested too deeply (more than {0})" [ string_of_int ty_max_contexts ] in
        let info = ty_error loc message [] (ty_py_repr lexeme) in
        out := ({ kind = 1; value = Obj.repr info; loc; text = lexeme } : token) :: !out;
        (*@if kept*)
        ty_skipped_token skipped loc;
        (*@end*)
        stack := [];
        depth := 0;
        pos := ty_advance text e (n - e.offset);
        finished := true
      end
      else if step > 0 then begin
        (*@if pieces*)
        if kind >= t.kinds && step > 1 then piece := Some (kind, p, !depth);
        (*@end*)
        (if step > 1 then begin
           stack := (step - 2, p) :: !stack;
           incr depth
         end
         else
           match !stack with
           | _ :: rest ->
               stack := rest;
               decr depth
           | [] -> ());
        first := (match !stack with (c, _) :: _ -> t.starts.(c) | [] -> t.start_state)
        (*@if pieces*)
        ;
        match !piece with
        | Some (kind, from, around) ->
            finished := true;
            if around = !depth then begin
              ty_skipped_add skipped kind text from e;
              piece := None
            end
        | None -> ()
        (*@end*)
      end;
      (*@if kept*)
      if kind >= t.kinds && not !finished then begin
        ty_skipped_add skipped kind text p e;
        finished := true
      end;
      (*@end*)
      if not !finished then begin
      (*@else*)
      (*@if kept*)
      (*@- if !last_acc >= t.kinds then ty_skipped_add skipped !last_acc text p e *)
      (*@- else if !last_acc > 1 then begin *)
      (*@else*)
      (*@- if !last_acc > 1 then begin *)
      (*@end*)
      (*@end*)
        let lexeme = String.sub text start !last_len in
        let loc = { start = p; end_ = e } in
        (*@if kept*)
        ty_skipped_token skipped loc;
        (*@end*)
        (*@if contexts*)
        (*@else*)
        (*@- let kind = !last_acc in *)
        (*@end*)
        let tok : token =
          (*@if contexts*)
          match convert code lexeme loc x with
          (*@else*)
          (*@- match convert kind lexeme loc x with *)
          (*@end*)
          | v -> { kind; value = v; loc; text = lexeme }
          | exception Ty_error (m, l) ->
              let info = ty_error l m [] (ty_py_repr lexeme) in
              { kind = 1; value = Obj.repr info; loc; text = lexeme }
        in
        out := tok :: !out
      (*@if contexts*)
      end
      (*@else*)
      (*@- end; *)
      (*@- pos := e *)
      (*@end*)
    end
  done;
  (*@if contexts*)
  if !out = [] && !stack <> [] then begin
    out := Option.to_list (ty_unclosed t !stack !pos);
    stack := []
  end;
  (*@end*)
  match !out with
  | tok :: _ -> out := []; tok
  (*@if kept*)
  | [] -> ty_skipped_token skipped (ty_empty_loc !pos); { kind = 0; value = ty_unit; loc = ty_empty_loc !pos; text = "" }
  (*@else*)
  (*@- | [] -> { kind = 0; value = ty_unit; loc = ty_empty_loc !pos; text = "" } *)
  (*@end*)

(* All tokens, up to EOF *)
let ty_tokens (src : ty_source) : token list =
  let rec go acc = let tok = src () in if tok.kind = 0 then List.rev (tok :: acc) else go (tok :: acc) in
  go []

(* What a parser reads: the tokens of a list, then those of a function. The parsing loop has the rest of
   the list in an argument, since a variable that it changes for each token would cost more than the
   rest of the work on a token. *)
type ty_input = { ty_list : token list; ty_more : ty_source }

(* The tokens of a list, then EOF *)
let ty_listed (toks : token list) : ty_input =
  let rec eof : token list -> token = function
    | [ last ] -> if last.kind = 0 then last else { kind = 0; value = ty_unit; loc = ty_empty_loc last.loc.end_; text = "" }
    | _ :: rest -> eof rest
    | [] -> { kind = 0; value = ty_unit; loc = no_loc; text = "" }
  in
  let last = lazy (eof toks) in
  { ty_list = toks; ty_more = (fun () -> Lazy.force last) }

(* ---------------- Parsing (checkpoint style) ---------------- *)

(* The stack of a parser, from the top: the state, the value and the location of a symbol, how deep the value
   is nested, if that is known to matter, and what is
   below. It is made of new blocks and never changed: most of them die young, which costs nothing, while
   the elements of an array have to be marked as changed for the garbage collector. *)
type ty_stack = { ty_s : int; ty_v : Obj.t; ty_l : loc; ty_d : int; ty_b : ty_stack }

(* Below every stack *)
let rec ty_no_stack = { ty_s = 0; ty_v = ty_unit; ty_l = no_loc; ty_d = 0; ty_b = ty_no_stack }

//@fx
(* What actions and guards get: the externs, and the states of the handlers, which operations read and
   change *)
type ty_cx = { cx_externs : externs; mutable cx_states : ty_states }
//@plain
//- (* What actions get *)
//- type ty_cx = externs
//@end

(* A production's action: the stack with the symbols of the right-hand side, $loc, the externs *)
type ty_action = ty_stack -> loc -> ty_cx -> Obj.t

(* The stack without its first [n] symbols *)
let rec ty_nth (s : ty_stack) (n : int) : ty_stack = if n = 0 then s else ty_nth s.ty_b (n - 1)

(* Actions that several specs need. Symbols are given by their place in the stack: 0 is the last one of
   the right-hand side. A list under construction is an OCaml list in reverse order. *)
let ty_m_unit : ty_action = fun _ _ _ -> ty_unit
let ty_m_last : ty_action = fun s _ _ -> s.ty_v
let ty_m_pick i : ty_action = fun s _ _ -> (ty_nth s i).ty_v
let ty_m_none : ty_action = fun _ _ _ -> Obj.repr None
let ty_m_some : ty_action = fun s _ _ -> Obj.repr (Some s.ty_v)
let ty_m_empty : ty_action = fun _ _ _ -> Obj.repr []
let ty_m_single : ty_action = fun s _ _ -> Obj.repr [ s.ty_v ]
let ty_m_cons li ei : ty_action = fun s _ _ -> Obj.repr ((ty_nth s ei).ty_v :: (Obj.obj (ty_nth s li).ty_v : Obj.t list))
let ty_m_freeze : ty_action = fun s _ _ -> Obj.repr (List.rev (Obj.obj s.ty_v : Obj.t list))

type ty_tables = {
  (* All tables of numbers are strings, read in place by the functions of the same names (ty_act_base,
     ...). The rows of the action and goto tables are packed by row displacement: the entry of column c
     in the row at b is the code of cell b + c if the cell's column is c.
     Actions: >= 0 shift, -1 accept, <= -2 reduce (production = -code - 2) *)
  act_cells : string;
  goto_cells : string;
  (* The items of kernel k: (production, dot) pairs kernel_off k .. kernel_off (k + 1) - 1 *)
  kernel_off : string;
  kernel_items : string;
  (* Records for syntax error messages (see ty_syntax_error), and the strings they refer to: where the
     list of the categories that a state expects starts in cats, what was just read *)
  strings : string array;
  err_expects : int array;
  err_ctx : string;
  err_bracket : int array;
  (* for an opening bracket, the category in cats of what can come before the closing one *)
  err_inside : int array;
  (* Categories: the number of the name in cat_names, the number of terminals, the terminals. A list
     of them: its length, then where each starts in cats *)
  cats : string;
  cat_names : string;
  (* Of each state: where its rows are, its most frequent reduction, its kernel, its error record *)
  act_base : string;
  act_default : string;
  (* The states from this one on only reduce, by act_default, so the parser does it before it reads
     the next token *)
  reducing : int;
  goto_base : string;
  state_kernel : string;
  state_error : string;
  (* GLR: the actions besides the one in the table, by state * terminals + terminal *)
  extra : (int, int list) Hashtbl.t;
  (* Shared by all configurations *)
  prod_lhs : int array;
  prod_len : int array;
  prod_fn : ty_action array;
  term_names : string array;
  prefer : bool array;
  nt_names : string array;
  prod_lhs_names : string array;
  prod_rhs_names : string array array;
  (* Empty with #[glr]: for each terminal, -1 if a repair never inserts it, -2 if it has no value, -3 if
     it has one, which a repair with a value cannot make up, else the production computing its value
     (#[missing]); and the nonterminals a repair may insert, with the production computing their value *)
  repair_terms : int array;
  repair_nts : (int * int) array;
  (* #[repair]: whether to try a repair with a value *)
  repair : bool;
  (* Whether a rule has the error symbol *)
  recovers : bool;
  (* For each terminal: 1 an opening bracket, -1 a closing one, 0 none *)
  brackets : int array;
  (* For the limit of the depth of the values: 1 if the production adds a level, or 0, then the symbols of whose values it
     is the largest depth, by their distance from the top of the stack, nearest first. Empty: it is that of the
     symbol if there is only one, else it cannot grow with the input and counts as 0 *)
  prod_nesting : int array array;
  (* The limit: the user's, for a parse *)
  max_depth : int;
//@fx
  (* How a token is read (ty_first_step): for each terminal with guarded occurrences, its column in the
     rows, plus 1; the number of columns; for each state and column, where the step starts, or 0; and
     the steps *)
  bases : int array;
  width : int;
  reads : string;
  steps : string;
  (* Each hidden terminal, which stands for a guarded occurrence, and the terminal of its token *)
  hidden : (int * int) array;
  (* Whether the guard of a hidden terminal holds for the value and location of a token *)
  guard : int -> Obj.t -> loc -> ty_cx -> bool;
//@end
}

(* How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each level *)
let ty_max_depth = 1000

let ty_with_max_depth (t : ty_tables) (max_depth : int) : ty_tables =
  if max_depth = t.max_depth then t else { t with max_depth = (if max_depth > 0 then max_depth else ty_max_depth) }

let ty_nested_too_deep (max : int) (loc : loc) = raise (Ty_error (ty_msg "nested too deeply: more than {0} levels" [ string_of_int max ], loc))

(* The depth of the value that a production makes, of those of its symbols, which are on the stack [s] *)
let ty_depth (nesting : int array) (s : ty_stack) : int =
  let rec go i at s depth =
    if i = Array.length nesting then depth
    else
      let s = ty_down s (nesting.(i) - at) in
      go (i + 1) nesting.(i) s (if s.ty_d > depth then s.ty_d else depth)
  and ty_down s n = if n = 0 then s else ty_down s.ty_b (n - 1) in
  go 1 0 s 0 + nesting.(0)

let ty_none = min_int

(* The tables of actions and gotos are read without a check of the index. That is safe for the states
   and nonterminals of the tables themselves, and for all terminals: the cells go on for a whole row
   after the last base. So what comes from the user, the kind of a token, must be a terminal. *)
let ty_is_terminal (t : ty_tables) (kind : int) : bool = kind >= 0 && kind < Array.length t.term_names

(* The code ty_act_default_code stands for act_default of the state *)
let[@inline] ty_action (t : ty_tables) (state : int) (term : int) : int =
  let i = ty_act_base t.act_base state + term in
  if ty_act_col t.act_cells i <> term then ty_none
  else
    let code = ty_act_code t.act_cells i in
    if code = ty_act_default_code then -ty_act_default t.act_default state - 2 else code

let ty_goto_opt (t : ty_tables) (state : int) (nt : int) : int option =
  let i = ty_goto_base t.goto_base state + nt in
  if ty_goto_col t.goto_cells i = nt then Some (ty_goto_code t.goto_cells i) else None

let[@inline] ty_goto (t : ty_tables) (state : int) (nt : int) : int =
  let i = ty_goto_base t.goto_base state + nt in
  if ty_goto_col t.goto_cells i <> nt then failwith "polypact: missing goto";
  ty_goto_code t.goto_cells i

(* The terminals with an action in the state, in increasing order *)
let ty_terms (t : ty_tables) (state : int) : int list =
  let b = ty_act_base t.act_base state in
  List.filter (fun k -> ty_act_col t.act_cells (b + k) = k) (List.init (Array.length t.term_names) Fun.id)

let ty_items (t : ty_tables) (state : int) : (int * int) list =
  let k = ty_state_kernel t.state_kernel state in
  let off = ty_kernel_off t.kernel_off k in
  List.init (ty_kernel_off t.kernel_off (k + 1) - off) (fun i ->
      (ty_kernel_item t.kernel_items (2 * (off + i)), ty_kernel_item t.kernel_items ((2 * (off + i)) + 1)))

(* The symbol the state is entered on, "" for a start state *)
let ty_symbol (t : ty_tables) (state : int) : string =
  match List.find_opt (fun (_, dot) -> dot > 0) (ty_items t state) with Some (p, dot) -> t.prod_rhs_names.(p).(dot - 1) | None -> ""

//@fx
(* What comes first when a token of terminal [kind] is the lookahead in this state. 0: it is plain. Else a
   place in [steps]: a 0 and the production of a reduction, or the number of guards to try and for each
   twice its hidden terminal, plus 1 if it must be shown first that the stack can take it *)
let[@inline] ty_first_step (t : ty_tables) (state : int) (kind : int) : int =
  if kind >= Array.length t.bases then 0
  else
    let b = Array.get t.bases kind in
    if b = 0 then 0 else ty_read_row t.reads ((state * t.width) + b - 1)

(* The terminal as which the token is read, by the [n] guards at [at]: that of the first one that is true,
   or its own. [fits] tells whether the stack can take a terminal *)
let ty_pick (t : ty_tables) (x : ty_cx) (tok : token) (at : int) (n : int) (fits : int -> bool) : int =
  let rec go i =
    if i > n then tok.kind
    else
      let y = ty_read_step t.steps (at + i) in
      let k = y / 2 in
      if (y land 1 = 0 || fits k) && t.guard k tok.value tok.loc x then k else go (i + 1)
  in
  go 1

(* The terminal of the token that [kind] stands for *)
let ty_base (t : ty_tables) (kind : int) : int = Array.fold_left (fun b (h, base) -> if h = kind then base else b) kind t.hidden

(* The terminals that a token may be read as: its own, then the hidden ones *)
let ty_readings (t : ty_tables) (kind : int) : int list =
  kind :: List.filter_map (fun (h, base) -> if base = kind then Some h else None) (Array.to_list t.hidden)

(* The terminals of [kinds] that a message or a list of expected tokens names: a hidden one adds nothing
   where its token is expected too, and several may have the same name *)
let ty_named (t : ty_tables) (kinds : int list) : int list =
  let add named k =
    let b = ty_base t k in
    if (b <> k && List.mem b kinds) || List.exists (fun x -> t.term_names.(x) = t.term_names.(k)) named then named else k :: named
  in
  List.rev (List.fold_left add [] kinds)

//@end
(* [fvalue] is [ty_void] if there is no value *)
type ty_frame = {
  fstate : int;
  fvalue : Obj.t;
  floc : loc;
  (* How deep the value is nested, if that is known to matter *)
  fdepth : int;
  below : ty_frame option;
//@fx
  (* The states of the handlers after the step that made the frame *)
  fstates : ty_states;
//@end
}

(* Number of tokens that must be shifted after an error before a new error is reported *)
let ty_err_shifts = 3

(* How many errors a parse finds before it stops, unless the caller says so *)
let ty_max_errors = 100

(** Parser state. It is persistent: a saved [env] can be resumed at any time. *)
type env = {
  tables : ty_tables;
  top : ty_frame;
  lookahead : token option;
  externs : externs;
  err_shifts : int;
  (* The brackets opened in the tokens that recovery dropped since the error symbol was shifted *)
  nest : int;
  (* newest first *)
  errs : syntax_error list;
  err_count : int;
//@fx
  (* The states of the handlers *)
  states : ty_states;
  (* The terminal as which the lookahead is read, or -1 if that is not decided yet *)
  read : int;
  (* The parser before the first reduction that it made only because guarded readings of the lookahead
     make it: if the token turns out to be plain, the error is about this state *)
  before : env option;
//@end
}

(* The parser with one more frame on [below], a part of its stack *)
let ty_push ?(depth = 0) (e : env) (state : int) (value : Obj.t) (loc : loc) (below : ty_frame option) : env =
  let top = {
    fstate = state;
    fvalue = value;
    floc = loc;
    fdepth = depth;
    below;
//@fx
    fstates = e.states;
//@end
  } in
  { e with top }

(* The parser with [top] as its stack *)
let ty_unread (e : env) (top : ty_frame) : env =
//@fx
  (* It has the states of that frame, and nothing is decided about the lookahead: what has been dropped
     from the stack has no effects *)
  { e with top; states = top.fstates; read = -1; before = None }
//@plain
//-   { e with top }
//@end

(** One stack entry: the LR state, the grammar symbol it was entered on, its (untyped) value and
    location. *)
type stack_element = { state : int; symbol : string; value : Obj.t; loc : loc }

(** An LR(0) item: production number and dot position. *)
type lr_item = { production : int; dot : int; lhs : string; rhs : string array }

(** [lhs -> a . b] *)
let string_of_item (it : lr_item) =
  let parts = Array.to_list (Array.mapi (fun i s -> if i = it.dot then ". " ^ s else s) it.rhs) in
  let parts = if it.dot = Array.length it.rhs then parts @ [ "." ] else parts in
  it.lhs ^ " -> " ^ String.concat " " parts

let env_state (e : env) = e.top.fstate
let env_lookahead (e : env) = e.lookahead

(** Errors reported so far, in input order. *)
let env_errors (e : env) = List.rev e.errs

//@fx
(** The states of the handlers. *)
let env_states (e : env) : ty_states = e.states

//@end
let ty_add_err (e : env) (err : syntax_error) : env = { e with errs = err :: e.errs; err_count = e.err_count + 1 }

(* The reductions one terminal may cause when it is only tried. With more, it counts as taken: an
   error must not cost a walk down a stack as deep as the input is long for each terminal. *)
let ty_trial_steps = 1000

(* A frame of a trial, which goes on from the parser's stack and looks at nothing but the states *)
let ty_trial_frame (state : int) (below : ty_frame) : ty_frame = { below with fstate = state; fvalue = ty_unit; floc = no_loc; below = Some below }

(* Run the reductions terminal [kind] causes, at most [steps], and shift it, on states only. None if
   [kind] is an error there. Accepting returns the frame unchanged. *)
let rec ty_feed ?(steps = ty_trial_steps) (t : ty_tables) (top : ty_frame) (kind : int) : ty_frame option =
  let code = ty_action t top.fstate kind in
  if code = ty_none then None
  else if code = -1 then Some top
  else if code >= 0 then Some (ty_trial_frame code top)
  else if steps = 0 then Some top
  else begin
    let p = -code - 2 in
    let f = ref top in
    for _ = 1 to t.prod_len.(p) do
      match !f.below with Some b -> f := b | None -> assert false
    done;
    ty_feed ~steps:(steps - 1) t (ty_trial_frame (ty_goto t !f.fstate t.prod_lhs.(p)) !f) kind
  end

(* The terminals of the state's row that the parser would take with this stack, but for error: a
   lookahead of a reduction may be an error after it, since a state serves several contexts. *)
let ty_expected (e : env) : int list = List.filter (fun k -> k <> 1 && ty_feed e.tables e.top k <> None) (ty_terms e.tables e.top.fstate)

(** Names of the terminals that are acceptable now (excluding error). *)
let env_expected_tokens (e : env) : string list =
//@fx
  List.map (fun k -> e.tables.term_names.(k)) (ty_named e.tables (ty_expected e))
//@plain
//-   List.map (fun k -> e.tables.term_names.(k)) (ty_expected e)
//@end

(** Whether feeding terminal [kind] next leads to at least one shift (or accept). True also if that
    is not known after 1000 reductions.
//@fx
    Guards are not evaluated: it is true if some guarded or plain occurrence of the token fits.
//@end
    *)
let env_acceptable (e : env) (kind : int) =
//@fx
  ty_is_terminal e.tables kind && List.exists (fun k -> ty_feed e.tables e.top k <> None) (ty_readings e.tables kind)
//@plain
//-   ty_is_terminal e.tables kind && ty_feed e.tables e.top kind <> None
//@end

let ty_element (t : ty_tables) (f : ty_frame) : stack_element =
  { state = f.fstate; symbol = ty_symbol t f.fstate; value = f.fvalue; loc = f.floc }

(** Top of the stack, or [None] if the stack holds only the start state. *)
let env_top (e : env) : stack_element option =
  match e.top.below with None -> None | Some _ -> Some (ty_element e.tables e.top)

(** This state with the top stack entry removed, or [None] if the stack holds only the start
    state. *)
let env_pop (e : env) : env option = match e.top.below with None -> None | Some b -> Some (ty_unread e b)

(** Stack entries from bottom to top (the start state is not included). *)
let env_stack (e : env) : stack_element list =
  let rec go (f : ty_frame) acc = match f.below with None -> acc | Some b -> go b (ty_element e.tables f :: acc) in
  go e.top []

(** Kernel LR(0) items of a state (the current state by default). *)
let env_items ?state (e : env) : lr_item list =
  let t = e.tables in
  let s = match state with Some s -> s | None -> e.top.fstate in
  List.map (fun (p, dot) -> { production = p; dot; lhs = t.prod_lhs_names.(p); rhs = t.prod_rhs_names.(p) }) (ty_items t s)

(** A production as a completed item (the dot at the end), e.g. that of [AboutToReduce]. *)
let env_production (e : env) (p : int) : lr_item =
  let t = e.tables in
  { production = p; dot = Array.length t.prod_rhs_names.(p); lhs = t.prod_lhs_names.(p); rhs = t.prod_rhs_names.(p) }

(** An error was detected; [resume] performs yacc-style recovery. [error] is the error that this
    step reports, or [None] when the report is suppressed (fewer than 3 tokens shifted since the
    previous error) or was already made by the lexer. *)
type handling_error = {
  env : env;
  error : syntax_error option;
  (* value of the error symbol to shift *)
  info : syntax_error;
  (* the production whose action failed, or -1 *)
  failed : int;
  (* the lookahead is a lexer error token: consume it rather than keep it *)
  consume : bool;
}

(** One step of the parser; ['a] is the type of the start rule's value. *)
type 'a checkpoint =
  | InputNeeded of env  (** The parser needs the next token (see [offer]). *)
  | Shifting of env * env  (** A token (or the error symbol) is about to be shifted: before, after. *)
  | AboutToReduce of env * int  (** A production is about to be reduced. *)
  | HandlingError of handling_error  (** An error was detected. *)
//@fx
  | Accepted of 'a * syntax_error list * ty_states
      (** The input was accepted: the value, the errors and the states of the handlers. *)
//@plain
//-   | Accepted of 'a * syntax_error list  (** The input was accepted: the value and the errors. *)
//@end
  | Rejected of syntax_error * syntax_error list  (** Recovery failed: the first error and all. *)

//@fx
let ty_start (t : ty_tables) (state : int) (x : externs) (states : ty_states) : 'a checkpoint =
  let top = { fstate = state; fvalue = ty_unit; floc = no_loc; fdepth = 0; below = None; fstates = states } in
  InputNeeded
    { tables = t; top; lookahead = None; externs = x; err_shifts = 0; nest = 0; errs = []; err_count = 0; states; read = -1; before = None }
//@plain
//- let ty_start (t : ty_tables) (state : int) (x : externs) : 'a checkpoint =
//-   InputNeeded
//-     { tables = t; top = { fstate = state; fvalue = ty_unit; floc = no_loc; fdepth = 0; below = None }; lookahead = None; externs = x; err_shifts = 0; nest = 0; errs = []; err_count = 0 }
//@end

let ty_token_error (tok : token) : syntax_error =
  if tok.kind = 1 then (Obj.obj tok.value : syntax_error)
  else ty_error tok.loc (ty_text "invalid token") [] (ty_py_repr tok.text)

(* With more alternatives than this, a message does not name what is expected *)
let ty_max_alternatives = 8

(* What a message says that the states of the error records [rs] expect, whose terminals are [kinds]
   ("": nothing), and whether that is a single category. A category stands for its terminals only if all
   of them are in [kinds]; the others are named if they are in [named]. *)
let ty_describe (t : ty_tables) (rs : int list) (kinds : int list) (named : int list) : string * bool =
  let at = ty_cat t.cats in
  let categories r =
    let list = t.err_expects.(r) in
    List.init (at list) (fun i -> at (list + 1 + i))
  in
  let add (names, rest) c =
    let terms = List.init (at (c + 1)) (fun j -> at (c + 2 + j)) in
    if (not (List.for_all (fun k -> List.mem k kinds) terms)) || not (List.exists (fun k -> List.mem k rest) terms) then (names, rest)
    else
      let name = t.strings.(ty_err_string t.cat_names (at c)) in
      ((if List.mem name names then names else name :: names), List.filter (fun k -> not (List.mem k terms)) rest)
  in
  let names, rest = List.fold_left add ([], kinds) (List.concat_map categories rs) in
  let rest = if named == kinds then rest else List.filter (fun k -> List.mem k rest) named in
  let all = List.rev_append (List.map (fun k -> t.term_names.(k)) rest) names in
  let rec say = function
    | [] -> ""
    | [ x ] -> ty_text x
    | last :: init -> ty_msg "{0}, {1}" [ say init; ty_text last ]
  in
  match all with
  | [] -> ("", false)
  | [ x ] -> (ty_text x, rest = [])
  | last :: init -> if List.length all > ty_max_alternatives then ("", false) else (ty_msg "{0} or {1}" [ say init; ty_text last ], false)

(* Of an error record: what was just read *)
let ty_err_ctx (t : ty_tables) (r : int) : string = t.strings.(ty_err_string t.err_ctx r)

(* The message about a token where [desc] ("": too much to say) is expected after [ctx] *)
let ty_unexpected (desc : string) (ctx : string) (found : string) : string =
  match (desc, ty_quote ctx) with
  | "", "" -> ty_msg "unexpected {0}" [ found ]
  | "", ctx -> ty_msg "unexpected {0} after {1}" [ found; ctx ]
  | desc, "" -> ty_msg "expected {0}, found {1}" [ desc; found ]
  | desc, ctx -> ty_msg "expected {0} after {1}, found {2}" [ desc; ctx; found ]

let ty_syntax_error (env : env) : syntax_error =
//@fx
  let env = match env.before with Some e -> e | None -> env in
//@end
  let la = match env.lookahead with Some la -> la | None -> assert false in
  let t = env.tables in
  let s = env.top.fstate in
  let found = if la.kind = 0 then "end of input" else t.term_names.(la.kind) in
  let kinds = ty_expected env in
//@fx
  let named = ty_named t kinds in
//@plain
//-   let named = kinds in
//@end
  let r = ty_state_error t.state_error s in
  let desc, single = ty_describe t [ r ] kinds named in
  (* Tokens whose insertion would let the parser take the lookahead *)
  let fits = List.filter (fun k -> k > 1 && match ty_feed t env.top k with Some f -> ty_feed t f la.kind <> None | None -> false) kinds in
  let msg =
    match fits with
    | [ k ] when not single ->
        let missing = ty_text t.term_names.(k) in
        if la.kind = 0 then ty_msg "expected {0} at end of input" [ missing ] else ty_msg "expected {0} before {1}" [ missing; ty_text found ]
    | _ -> ty_unexpected desc (ty_err_ctx t r) (ty_text found)
  in
  (* The innermost unclosed bracket, if inserting its closing bracket would fix the error *)
  let msg = ref msg in
  let rec scan (fr : ty_frame) pending =
    match fr.below with
    | None -> ()
    | Some below ->
        let b = t.err_bracket.(ty_state_error t.state_error fr.fstate) in
        if b < 0 then scan below (-b :: pending)
        else if b > 0 then begin
          match pending with
          | c :: rest -> if c = b then scan below rest
          | [] ->
              if List.mem b fits then begin
                let args = [ !msg; ty_text (ty_symbol t fr.fstate); string_of_pos fr.floc.start; ty_text t.term_names.(b) ] in
                msg := ty_msg "{0}; {1} at {2} has no matching {3}" args
              end
        end
        else scan below pending
  in
  scan env.top [];
  ty_error la.loc !msg (List.map (fun k -> t.term_names.(k)) named) found

//@fx
(* What to do with the lookahead: it is read as this terminal, a reduction comes first, whichever way it is
   read, or a guard raised an error *)
type ty_reading = Read_as of env * int | Read_later of env * int | Read_failed of syntax_error

(* Decide how to read the lookahead: by the first guard that is true, or plainly *)
let ty_read (env : env) (la : token) : ty_reading =
  let t = env.tables and s = env.top.fstate in
  if env.read >= 0 then Read_as (env, env.read)
  else
    let at = ty_first_step t s la.kind in
    if at = 0 then Read_as ({ env with read = la.kind }, la.kind)
    else
      let n = ty_read_step t.steps at in
      if n = 0 then
        let before = if Option.is_none env.before && ty_action t s la.kind = ty_none then Some env else env.before in
        Read_later ({ env with before }, ty_read_step t.steps (at + 1))
      else
        let x = { cx_externs = env.externs; cx_states = env.states } in
        match ty_pick t x la at n (fun k -> ty_feed ~steps:max_int t env.top k <> None) with
        | read -> Read_as ({ env with read; states = x.cx_states }, read)
        | exception Ty_error (m, l) -> Read_failed (ty_error_of m l)

//@end
let ty_decide (env : env) : 'a checkpoint =
  let t = env.tables and s = env.top.fstate in
  match env.lookahead with
  (* Right after a recovery the token is read first: if the action fails, that token is discarded, so
     recovery comes to an end *)
  | la when s >= t.reducing && (Option.is_some la || env.err_shifts < ty_err_shifts) -> AboutToReduce (env, ty_act_default t.act_default s)
  | None -> InputNeeded env
  | Some la ->
//@fx
      match ty_read env la with
      | Read_later (env, p) -> AboutToReduce (env, p)
      | Read_failed info -> HandlingError { env; error = Some info; info; failed = -1; consume = false }
      | Read_as (env, kind) ->
//@plain
//-       let kind = la.kind in
//@end
      let code = ty_action t s kind in
      if code = ty_none then begin
        if la.kind = 1 then HandlingError { info = ty_token_error la; env; error = None; failed = -1; consume = true }
        else
          let info = ty_syntax_error env in
          if env.err_shifts = 0 then HandlingError { env; error = Some info; info; failed = -1; consume = false }
          else
            (* Suppressed: the error symbol keeps carrying the most recently reported error *)
            let last = match env.errs with e :: _ -> e | [] -> info in
            HandlingError { env; error = None; info = last; failed = -1; consume = false }
      end
      else if code >= 0 then begin
        let value, n =
          if la.kind = 1 then (Obj.repr (ty_token_error la), ty_err_shifts) else (la.value, max 0 (env.err_shifts - 1))
        in
        let after = ty_push env code value la.loc (Some env.top) in
        Shifting (env, { after with lookahead = None; err_shifts = n })
      end
//@fx
      else if code = -1 then Accepted (Obj.obj env.top.fvalue, env_errors env, env.states)
//@plain
//-       else if code = -1 then Accepted (Obj.obj env.top.fvalue, env_errors env)
//@end
      else AboutToReduce (env, -code - 2)

let ty_reduce (env : env) (prod : int) : env =
  let t = env.tables in
  let n = t.prod_len.(prod) in
  let void = ref false in
  (* The frame below the right-hand side, and the stack of its symbols *)
  let rec take (f : ty_frame) n =
    if n = 0 then (f, ty_no_stack)
    else
      let () = if f.fvalue == ty_void then void := true in
      let b, rest = take (match f.below with Some b -> b | None -> assert false) (n - 1) in
      (b, { ty_s = f.fstate; ty_v = f.fvalue; ty_l = f.floc; ty_d = f.fdepth; ty_b = rest })
  in
  let f, s = take env.top n in
  let loc = if n > 0 then ty_range_loc (ty_nth s (n - 1)).ty_l s.ty_l else ty_empty_loc f.floc.end_ in
  (* The action does not run without the values *)
  let nesting = t.prod_nesting.(prod) in
  let depth = if !void then 0 else if Array.length nesting = 0 then (if n = 1 then s.ty_d else 0) else ty_depth nesting s in
  if depth > t.max_depth then ty_nested_too_deep t.max_depth loc;
//@fx
  let x = { cx_externs = env.externs; cx_states = env.states } in
  let value = if !void then ty_void else t.prod_fn.(prod) s loc x in
  let env = { env with states = x.cx_states } in
//@plain
//-   let value = if !void then ty_void else t.prod_fn.(prod) s loc env.externs in
//@end
  ty_push ~depth env (ty_goto t f.fstate t.prod_lhs.(prod)) value loc (Some f)

(* The parser after a reduction whose action failed: it goes on without the value *)
let ty_reduce_void (h : handling_error) : env =
  let e = h.env in
  let t = e.tables in
  let end_ = e.top.floc.end_ in
  let rec below (f : ty_frame) start n =
    if n = 0 then (f, start) else below (match f.below with Some b -> b | None -> assert false) f.floc.start (n - 1)
  in
  let f, start = below e.top end_ t.prod_len.(h.failed) in
//@fx
  let e = { e with states = e.top.fstates } in
//@end
  let e = ty_push e (ty_goto t f.fstate t.prod_lhs.(h.failed)) ty_void { start; end_ } (Some f) in
  match h.error with Some err -> ty_add_err e err | None -> e

let ty_only_reduction (t : ty_tables) (s : int) : int option =
  let rec go prod = function
    | [] -> prod
    | k :: rest -> (
        let code = ty_action t s k in
        if code > -2 then None
        else
          let p = -code - 2 in
          match prod with Some q when q <> p -> None | _ -> go (Some p) rest)
  in
  go None (ty_terms t s)

(* Feed a terminal on states only: 0 after a shift, 1 on accept, 2 on an error or without a budget *)
let rec ty_trial_step (t : ty_tables) (top : ty_frame) (kind : int) (budget : int ref) : int * ty_frame =
  decr budget;
  let code = ty_action t top.fstate kind in
  if code = ty_none || !budget < 0 then (2, top)
  else if code = -1 then (1, top)
  else if code >= 0 then (0, ty_trial_frame code top)
  else begin
    let p = -code - 2 in
    let f = ref top in
    for _ = 1 to t.prod_len.(p) do
      match !f.below with Some b -> f := b | None -> assert false
    done;
    ty_trial_step t (ty_trial_frame (ty_goto t !f.fstate t.prod_lhs.(p)) !f) kind budget
  end

(* Whether terminal [kind] is in the category that starts at [at] in cats *)
let ty_in_category (t : ty_tables) (at : int) (kind : int) : bool =
  let cat = ty_cat t.cats in
  let rec find i = i > 0 && (cat (at + 1 + i) = kind || find (i - 1)) in
  find (cat (at + 1))

(* Recovery drops tokens until one fits, but not past the end of what has the error:
   - if the token closes the brackets around it, what has the error goes, and the parser continues inside
     the brackets without it;
   - if the token cannot be in these brackets, they were not closed, and the parser continues where it takes
     the token outside of them, after an error symbol in place of what has the brackets if it takes one there.
   None if this is not so. *)
let ty_leave (h : handling_error) : env option =
  let e = h.env in
  let t = e.tables in
  match e.lookahead with
  | Some { kind; _ }
    when (not h.consume) && h.error = None && e.err_shifts = ty_err_shifts && e.nest = 0 && (t.recovers || t.brackets.(kind) = -1) ->
      let closes = t.brackets.(kind) = -1 in
      let budget = ref ty_trial_steps in
      let takes f = fst (ty_trial_step t f kind budget) <> 2 in
      (* [closed]: the closing brackets of the pairs that are complete in what goes. [left]: whether the parser
         is outside of the brackets around the error. [l]: where what goes is *)
      let rec go (top : ty_frame option) closed left (l : loc) =
        match top with
        | Some f when !budget > 0 ->
            decr budget;
            if closes && takes f then Some (ty_unread e f)
            else
              let code = if closes || left then ty_action t f.fstate 1 else ty_none in
              if code <> ty_none && code >= 0 && takes (ty_trial_frame code f) then
                Some (ty_push (ty_unread e f) code (Obj.repr h.info) l (Some f))
              else
                let r = ty_state_error t.state_error f.fstate in
                let b = t.err_bracket.(r) in
                let l =
                  {
                    start = (if f.floc.start.offset < l.start.offset then f.floc.start else l.start);
                    end_ = (if f.floc.end_.offset > l.end_.offset then f.floc.end_ else l.end_);
                  }
                in
                if b < 0 then go f.below (-b :: closed) left l
                else if b = 0 then go f.below closed left l
                else (
                  match closed with
                  | c :: rest when c = b -> go f.below rest left l
                  | _ :: _ -> None
                  | [] -> if (not t.recovers) || b = kind || ty_in_category t t.err_inside.(r) kind then None else go f.below [] true l)
        | _ -> None
      in
      go e.top.below [] false e.top.floc
  | _ -> None

(* yacc-style recovery: pop to a state that can shift error, then shift it. See the Python runtime for the
   exact rules; all languages must behave identically. If there is no such state, the result is an env
   with the errors so far. *)
let ty_try_recover (h : handling_error) : ('a checkpoint, env) result =
  let e = h.env in
  let t = e.tables in
  (* What recovery reports is added here *)
  let errors = ref (match h.error with Some err -> ty_add_err e err | None -> e) in
  let span = ref None in
  let cover (l : loc) =
    span :=
      Some
        (match !span with
         | None -> (l.start, l.end_)
         | Some (lo, hi) -> ((if l.start.offset < lo.offset then l.start else lo), if l.end_.offset > hi.offset then l.end_ else hi))
  in
  let below (f : ty_frame) = match f.below with Some b -> b | None -> assert false in
  let top = ref e.top in
  let drop n =
    for _ = 1 to n do
      cover !top.floc;
      top := below !top
    done
  in
  if h.failed >= 0 then drop t.prod_len.(h.failed);
  let shift code la nest =
    let lo, hi = match !span with Some s -> s | None -> (!top.floc.end_, !top.floc.end_) in
    let after = ty_push (ty_unread !errors !top) code (Obj.repr h.info) { start = lo; end_ = hi } (Some !top) in
    Ok (Shifting (e, { after with lookahead = la; err_shifts = ty_err_shifts; nest }))
  in
  let rec go popped la nest =
    let c = ty_action t !top.fstate 1 in
    if c <> ty_none && c >= 0 then shift c la nest
    else
      match if popped then None else ty_only_reduction t !top.fstate with
      | Some red -> (
          (* Default reduction: the state can only reduce, so finish that phrase instead of discarding it *)
          match ty_reduce (ty_unread e !top) red with
          | next -> top := next.top; go false la nest
          | exception Ty_error (m, l) ->
              errors := ty_add_err !errors (ty_error_of m l);
              drop t.prod_len.(red);
              go true la nest)
      | None -> if Option.is_none !top.below then Error !errors else begin drop 1; go true la nest end
  in
  match e.lookahead with
  | None -> go false None 0
  | Some tok ->
      cover tok.loc;
      if h.consume then go false None 0
      else if e.err_shifts <> ty_err_shifts then go false e.lookahead 0
      (* Recovery just happened and this token still does not fit: discard it *)
      else if tok.kind = 0 then Error !errors
      else go false None (max 0 (e.nest + t.brackets.(tok.kind)))

let ty_recover (h : handling_error) : 'a checkpoint =
  match ty_try_recover h with
  | Ok cp -> cp
  | Error e ->
      let errs = env_errors e in
      Rejected ((match errs with x :: _ -> x | [] -> h.info), errs)

(** Feed the next token (only valid on [InputNeeded]). *)
let offer (cp : 'a checkpoint) (tok : token) : 'a checkpoint =
  match cp with
  | InputNeeded env ->
      if not (ty_is_terminal env.tables tok.kind) then invalid_arg "offer: unknown token kind";
      (* An error token from the lexer has already been diagnosed: record it as is *)
      let env = if tok.kind = 1 then ty_add_err env (ty_token_error tok) else env in
//@fx
      ty_decide { env with lookahead = Some tok; read = -1; before = None }
//@plain
//-       ty_decide { env with lookahead = Some tok }
//@end
  | _ -> invalid_arg "offer: the parser does not need input"

(** This parser (only valid on [InputNeeded]) with another limit of how deep values may be nested, as [~max_depth] of
    the parse functions. *)
let with_max_depth (max_depth : int) (cp : 'a checkpoint) : 'a checkpoint =
  match cp with
  | InputNeeded env -> InputNeeded { env with tables = ty_with_max_depth env.tables max_depth }
  | _ -> invalid_arg "with_max_depth: the parser does not need input"

(** Continue (only valid on [Shifting], [AboutToReduce] and [HandlingError]). *)
let resume (cp : 'a checkpoint) : 'a checkpoint =
  match cp with
  | Shifting (_, after) -> ty_decide after
  | AboutToReduce (env, p) -> (
      match ty_reduce env p with
      | e -> ty_decide e
      | exception Ty_error (m, l) ->
          let info = ty_error_of m l in
          HandlingError { env; error = Some info; info; failed = p; consume = false })
  | HandlingError h -> (match ty_leave h with Some env -> ty_decide env | None -> ty_recover h)
  | _ -> invalid_arg "resume: nothing to resume"

(* A token of a list, which the user's own lexer may have made *)
let[@inline] ty_known (t : ty_tables) (tok : token) : token =
  if ty_is_terminal t tok.kind then tok else invalid_arg "polypact: unknown token kind"

(* One token after the other *)
let ty_source (t : ty_tables) (input : ty_input) : ty_source =
  let next = ref input.ty_list in
  fun () -> match !next with tok :: rest -> next := rest; ty_known t tok | [] -> input.ty_more ()

(* No token: the next one has not been read *)
let ty_no_token : token = { kind = -1; value = ty_unit; loc = no_loc; text = "" }

//@fx
(* Where the fast loop stopped: accepted, or at the first error *)
type ty_fast_end = Fast_accepted of Obj.t | Fast_stopped

(* Whether the parser can shift a terminal after the reductions that it causes, on the states of the stack *)
let rec ty_shiftable (t : ty_tables) (s : ty_stack) (kind : int) : bool =
  let code = ty_action t s.ty_s kind in
  if code = ty_none then false
  else if code >= -1 then true
  else
    let p = -code - 2 in
    let ty_b = ty_nth s t.prod_len.(p) in
    ty_shiftable t { ty_s = ty_goto t ty_b.ty_s t.prod_lhs.(p); ty_v = ty_unit; ty_l = no_loc; ty_d = 0; ty_b } kind

(* The parsing loop without checkpoints. The top of the stack is in the arguments: its state, value and
   location, and what is below. So a production of one symbol that passes its value on, the most
   frequent kind in expressions, makes no new block. `tok` is the next token, or `ty_no_token`, and `read`
   the terminal as which it is read, or -1 if that is not decided. After it come `toks` and those of `src`. *)
let rec ty_loop (t : ty_tables) (src : ty_source) (toks : token list) (x : ty_cx) (tok : token) (read : int) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) : ty_fast_end =
  if state >= t.reducing then ty_reduce t src toks x tok read state v l d below (ty_act_default t.act_default state)
  else if tok.kind < 0 then begin
    match toks with
    | next :: toks -> ty_next t src toks x (ty_known t next) state v l d below
    | [] -> ty_next t src toks x (src ()) state v l d below
  end
  else ty_act t src toks x tok read state v l d below

and ty_next t src toks x next state v l d below =
  if next.kind = 1 then Fast_stopped else ty_act t src toks x next (-1) state v l d below

(* What the state does at the token *)
and ty_act t src toks x tok read state v l d below =
  if read < 0 then begin
    let at = ty_first_step t state tok.kind in
    if at = 0 then ty_act t src toks x tok tok.kind state v l d below
    else
      let n = ty_read_step t.steps at in
      if n = 0 then ty_reduce t src toks x tok read state v l d below (ty_read_step t.steps (at + 1))
      else
        match ty_pick t x tok at n (ty_shiftable t { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below }) with
        | read -> ty_act t src toks x tok read state v l d below
        | exception Ty_error _ -> Fast_stopped
  end
  else
    let code = ty_action t state read in
    if code >= 0 then ty_loop t src toks x ty_no_token (-1) code tok.value tok.loc 0 { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below }
    else if code = -1 then Fast_accepted v
    else if code = ty_none then Fast_stopped
    else ty_reduce t src toks x tok read state v l d below (-code - 2)

and ty_reduce t src toks x tok read state v l d below prod =
  (* A reduction in the tables is of a production, so the arrays have it *)
  let n = Array.unsafe_get t.prod_len prod and nt = Array.unsafe_get t.prod_lhs prod in
  let action = Array.unsafe_get t.prod_fn prod in
  if n = 1 && action == ty_m_last then ty_loop t src toks x tok read (ty_goto t below.ty_s nt) v l d below
  else begin
    let s = { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } in
    let first = if n < 2 then s else ty_nth below (n - 2) in
    let loc = if n = 1 then l else if n = 0 then ty_empty_loc l.end_ else ty_range_loc first.ty_l l in
    let nesting = Array.unsafe_get t.prod_nesting prod in
    let d = if Array.length nesting = 0 then (if n = 1 then d else 0) else ty_depth nesting s in
    match if d > t.max_depth then ty_nested_too_deep t.max_depth loc else action s loc x with
    | value ->
        let below = if n = 0 then s else first.ty_b in
        ty_loop t src toks x tok read (ty_goto t below.ty_s nt) value loc d below
    | exception Ty_error _ -> Fast_stopped
  end

let ty_fast (t : ty_tables) (state : int) (input : ty_input) (x : ty_cx) : ty_fast_end =
  ty_loop t input.ty_more input.ty_list x ty_no_token (-1) state ty_unit no_loc 0 ty_no_stack
//@plain
//- (* The persistent env of a stack *)
//- let ty_env_of (t : ty_tables) (s : ty_stack) (la : token option) (x : externs) : env =
//-   let rec up s acc = if s == ty_no_stack then acc else up s.ty_b (s :: acc) in
//-   let add below s = Some { fstate = s.ty_s; fvalue = s.ty_v; floc = s.ty_l; fdepth = s.ty_d; below } in
//-   match List.fold_left add None (up s []) with
//-   | Some top -> { tables = t; top; lookahead = la; externs = x; err_shifts = 0; nest = 0; errs = []; err_count = 0 }
//-   | None -> assert false
//-
//- (* Where the fast loop stopped: accepted, or at the first error with the checkpoint the
//-    checkpoint API would have reached there, a lexer error token still to be offered to it, and the
//-    rest of the input *)
//- type 'a ty_fast_end = Fast_accepted of Obj.t | Fast_stopped of 'a checkpoint * token option * ty_input
//-
//- (* No token: the next one has not been read *)
//- let ty_no_token : token = { kind = -1; value = ty_unit; loc = no_loc; text = "" }
//-
//- (* The parsing loop without checkpoints. The top of the stack is in the arguments: its state, value and
//-    location, and what is below. So a production of one symbol that passes its value on, the most
//-    frequent kind in expressions, makes no new block. `tok` is the next token, or `ty_no_token`; after it
//-    come `toks` and those of `src`. *)
//- let rec ty_loop (t : ty_tables) (src : ty_source) (toks : token list) (x : externs) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) : 'a ty_fast_end =
//-   if state >= t.reducing then ty_reduce t src toks x tok state v l d below (ty_act_default t.act_default state)
//-   else if tok.kind < 0 then begin
//-     match toks with
//-     | next :: toks -> ty_read t src toks x (ty_known t next) state v l d below
//-     | [] -> ty_read t src toks x (src ()) state v l d below
//-   end
//-   else ty_act t src toks x tok state v l d below
//-
//- and ty_read t src toks x next state v l d below =
//-   if next.kind = 1 then
//-     Fast_stopped (InputNeeded (ty_env_of t { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } None x), Some next, { ty_list = toks; ty_more = src })
//-   else ty_act t src toks x next state v l d below
//-
//- (* What the state does at the token *)
//- and ty_act t src toks x tok state v l d below =
//-   let code = ty_action t state tok.kind in
//-   if code >= 0 then ty_loop t src toks x ty_no_token code tok.value tok.loc 0 { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below }
//-   else if code = -1 then Fast_accepted v
//-   else if code = ty_none then
//-     Fast_stopped (ty_decide (ty_env_of t { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } (Some tok) x), None, { ty_list = toks; ty_more = src })
//-   else ty_reduce t src toks x tok state v l d below (-code - 2)
//-
//- and ty_reduce t src toks x tok state v l d below prod =
//-   (* A reduction in the tables is of a production, so the arrays have it *)
//-   let n = Array.unsafe_get t.prod_len prod and nt = Array.unsafe_get t.prod_lhs prod in
//-   let action = Array.unsafe_get t.prod_fn prod in
//-   if n = 1 && action == ty_m_last then ty_loop t src toks x tok (ty_goto t below.ty_s nt) v l d below
//-   else begin
//-     let s = { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } in
//-     let first = if n < 2 then s else ty_nth below (n - 2) in
//-     let loc = if n = 1 then l else if n = 0 then ty_empty_loc l.end_ else ty_range_loc first.ty_l l in
//-     let nesting = Array.unsafe_get t.prod_nesting prod in
//-     let d = if Array.length nesting = 0 then (if n = 1 then d else 0) else ty_depth nesting s in
//-     match if d > t.max_depth then ty_nested_too_deep t.max_depth loc else action s loc x with
//-     | value ->
//-         let below = if n = 0 then s else first.ty_b in
//-         ty_loop t src toks x tok (ty_goto t below.ty_s nt) value loc d below
//-     | exception Ty_error (m, l) ->
//-         let info = ty_error_of m l in
//-         let la = if tok.kind < 0 then None else Some tok in
//-         Fast_stopped (HandlingError { env = ty_env_of t s la x; error = Some info; info; failed = prod; consume = false }, None, { ty_list = toks; ty_more = src })
//-   end
//-
//- let ty_fast (t : ty_tables) (state : int) (input : ty_input) (x : externs) : 'a ty_fast_end =
//-   ty_loop t input.ty_more input.ty_list x ty_no_token state ty_unit no_loc 0 ty_no_stack
//@end

(* ---------------- Repairs ----------------

   The same search as the Python runtime: costs 1 to [ty_repair_cost], deletions from 0 up, insertions
   depth-first (nonterminals with #[missing] first, then terminals). A repair fits if the parser takes
   the next [ty_repair_check] tokens after it. Of those of the smallest cost, the one with which it gets
   furthest in the next [ty_repair_tokens] tokens is taken, or else the first. A repair whose value is
   kept (#[repair]) inserts only what has no value or a #[missing] one. The search stops after
   [ty_repair_budget] shifts and reductions, which are only simulated. *)

let ty_repair_cost = 3
let ty_repair_check = 3
let ty_repair_tokens = 12
let ty_repair_budget = 4000

(* A symbol a repair inserts: a terminal (nt = -1) or a nonterminal with its value (in tok) *)
type ty_insert = { nt : int; itok : token }

(* What a repair may insert: a terminal k as k, a nonterminal n as -n - 1. [keep]: its value is kept *)
let ty_repair_cands (t : ty_tables) (keep : bool) : int list =
  let fits k = t.repair_terms.(k) <> -1 && not (keep && t.repair_terms.(k) = -3) in
  let terms = List.filter fits (List.init (max 0 (Array.length t.repair_terms - 2)) (fun i -> i + 2)) in
  if keep then List.map (fun (n, _) -> -n - 1) (Array.to_list t.repair_nts) @ terms else terms

(* The stacks that a repair is tried on, of which an ['s] is one end: one stack, or with #[glr] all that
   are alive. Nothing but states *)
type 's ty_trial = {
  (* Feed a terminal: 0 after a shift, 1 on accept, 2 on an error or without a budget *)
  tstep : 's -> int -> int ref -> int * 's;
  (* Push a nonterminal *)
  tgoto : 's -> int -> 's option;
  (* What was made since a mark is no longer used *)
  tmark : unit -> int;
  tundo : int -> unit;
}

let ty_lr_trial (t : ty_tables) : ty_frame ty_trial =
  {
    tstep = ty_trial_step t;
    tgoto = (fun fr nt -> Option.map (fun s -> ty_trial_frame s fr) (ty_goto_opt t fr.fstate nt));
    tmark = (fun () -> 0);
    tundo = ignore;
  }

(* The number of tokens deleted and the symbols inserted, as in [ty_repair_cands] *)
let ty_repair_search (t : ty_tables) (keep : bool) (stacks : 's ty_trial) (top : 's) (toks : token array) : (int * int list) option =
  let cands = ty_repair_cands t keep in
  let budget = ref ty_repair_budget in
  let ntoks = Array.length toks in
  (* The best repair so far, and the token that it gets to *)
  let best = ref None and far = ref (-1) in
  (* Look at a repair, whose symbols are in reverse order. True if none can be better *)
  let check fr d seq =
    let rec go fr i =
      if i >= ntoks then ntoks
      else
//@fx
        (* The token may be taken in any reading *)
        let reach far k =
          if far = ntoks then far
          else match stacks.tstep fr k budget with 0, fr -> max far (go fr (i + 1)) | 1, _ -> ntoks | _ -> far
        in
        List.fold_left reach i (ty_readings t toks.(i).kind)
//@plain
//-         match stacks.tstep fr toks.(i).kind budget with 0, fr -> go fr (i + 1) | 1, _ -> ntoks | _ -> i
//@end
    in
    let i = go fr d in
    if i >= min ntoks (d + ty_repair_check) && i > !far then begin
      best := Some (d, List.rev seq);
      far := i
    end;
    i = ntoks
  in
  (* True if the search is over *)
  let rec dfs fr n seq d =
    let mark = stacks.tmark () in
    if n = 0 then begin
      let last = check fr d seq in
      stacks.tundo mark;
      last
    end
    else
      List.exists
        (fun c ->
          if !budget <= 0 then true
          else
            let next =
              if c >= 0 then match stacks.tstep fr c budget with 0, fr -> Some fr | _ -> None
              else begin
                decr budget;
                stacks.tgoto fr (-c - 1)
              end
            in
            let over = match next with Some fr -> dfs fr (n - 1) (c :: seq) d | None -> false in
            stacks.tundo mark;
            over)
        cands
  in
  let rec search cost d =
    if cost <= ty_repair_cost then
      if d > cost || (d > 0 && (d >= ntoks || toks.(d - 1).kind = 0)) then begin
        if !best = None then search (cost + 1) 0
      end
      else if not (dfs top (cost - d) [] d) then search cost (d + 1)
  in
  search 1 0;
  !best

(* Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
   input repairs. *)
let ty_unfit (env : env) : bool =
  match env.lookahead with
//@fx
  | Some _ -> env.top.fstate < env.tables.reducing && env.read >= 0 && ty_action env.tables env.top.fstate env.read = ty_none
//@plain
//-   | Some la -> env.top.fstate < env.tables.reducing && ty_action env.tables env.top.fstate la.kind = ty_none
//@end
  | None -> false

(* Look for a repair before the token [la]. If there is one, [pending] gets the symbols that it inserts, [buf]
   the tokens read ahead after it, and the result says what it does. [keep]: the value is kept; if not, the
   inserted symbols have none. *)
let ty_apply_repair (t : ty_tables) (keep : bool) (stacks : 's ty_trial) (top : 's) (la : token) (pending : ty_insert list ref) (buf : token list ref)
    (next : unit -> token) (x : ty_cx) : string option =
  (* Read ahead *)
  let rec fill k acc =
    if List.length acc >= ty_repair_tokens || (List.hd acc : token).kind = 0 then List.rev acc
    else begin
      if k = List.length !buf then buf := !buf @ [ next () ];
      let tk = List.nth !buf k in
      if tk.kind = 1 then List.rev acc else fill (k + 1) (tk :: acc)
    end
  in
  let toks = Array.of_list (fill 0 [ la ]) in
  match ty_repair_search t keep stacks top toks with
  | None -> None
  | Some (d, seq) -> (
      let at = toks.(d).loc.start in
      let loc = { start = at; end_ = at } in
      match
        List.map
          (fun c ->
            if c >= 0 then
              let code = t.repair_terms.(c) in
              let value = if code < 0 || not keep then ty_unit else t.prod_fn.(code) ty_no_stack loc x in
              { nt = -1; itok = { kind = c; value; loc; text = "" } }
            else
              let n = -c - 1 in
              let p = ref 0 in
              Array.iter (fun (m, q) -> if m = n then p := q) t.repair_nts;
              let value = t.prod_fn.(!p) ty_no_stack loc x in
              { nt = n; itok = { kind = 0; value; loc; text = "" } })
          seq
      with
      | exception Ty_error _ -> None
      | inserted ->
          let names = List.map (fun c -> ty_text (if c >= 0 then t.term_names.(c) else t.nt_names.(-c - 1))) seq in
          let deleted =
            Array.to_list (Array.map (fun (tk : token) -> ty_text (if tk.kind = 0 then "end of input" else t.term_names.(tk.kind))) (Array.sub toks 0 d))
          in
          if d > 0 then buf := List.filteri (fun i _ -> i >= d - 1) !buf else buf := la :: !buf;
          pending := !pending @ inserted;
          Some
            (if deleted = [] then ty_msg "inserting {0}" [ String.concat " " names ]
             else if names = [] then ty_msg "deleting {0}" [ String.concat " " deleted ]
             else ty_msg "replacing {0} with {1}" [ String.concat " " deleted; String.concat " " names ]))

let ty_repaired (keep : bool) (how : string) (err : syntax_error) : syntax_error =
  if keep then ty_error err.loc (ty_msg "{0} (repaired by {1})" [ ty_said err; how ]) err.expected err.found else err

(* Repair the error of h if possible (see _try_repair in the Python runtime). The parser then needs input. *)
let ty_try_repair (h : handling_error) (keep : bool) (pending : ty_insert list ref) (buf : token list ref) (next : unit -> token) : env option =
  let e = h.env in
  let la = match e.lookahead with Some la -> la | None -> assert false in
//@fx
  let x = { cx_externs = e.externs; cx_states = e.states } in
//@plain
//-   let x = e.externs in
//@end
  match ty_apply_repair e.tables keep (ty_lr_trial e.tables) e.top la pending buf next x with
  | None -> None
  | Some how ->
      let e = match h.error with Some err -> ty_add_err e (ty_repaired keep how err) | None -> e in
      Some { (ty_unread e e.top) with lookahead = None }

(* The errors, oldest first, if there are [max] of them *)
let ty_full (cp : 'a checkpoint) (max : int) : syntax_error list option =
  let full (env : env) last =
    let n = env.err_count + if last = None then 0 else 1 in
    if n < max then None
    else
      let errs = List.rev (Option.to_list last @ env.errs) in
      Some (if n = max then errs else List.filteri (fun i _ -> i < max) errs)
  in
  match cp with
  | InputNeeded env | AboutToReduce (env, _) | Shifting (_, env) -> full env None
  | HandlingError h -> full h.env h.error
  | Accepted _ | Rejected _ -> None

(* The rest of a parse, from the first error on: the value, if there is one, and the errors.

   With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is tried
   first. If neither helps, the parser still goes on to find more errors, but there is no value then: it
   leaves out a token of a lexical error, does without the value of an action that failed, and makes up
   tokens where one is missing. Actions run only where all their values are there. *)
let ty_go_on (t : ty_tables) (cp : Obj.t checkpoint) (next : ty_source) (max : int) : Obj.t option * syntax_error list =
  (* Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on *)
  let pending = ref [] and buf = ref [] in
  (* The token after a repair is not repaired again: an action may fail there, and the parser would
     find the same repair for ever. So this counts the tokens offered since the last repair. *)
  let since = ref 2 in
  (* The token being shifted is made up *)
  let made = ref false in
  (* There is no value at the end *)
  let lost = ref false in
  let first errs = List.filteri (fun i _ -> i < max) errs in
  let push (env : env) state value loc below = ty_decide (ty_push env state value loc below) in
  let handle (h : handling_error) : Obj.t checkpoint =
    let may = (not h.consume) && !since >= 2 && !pending = [] && ty_unfit h.env in
    let repair keep =
      match if may then ty_try_repair h keep pending buf next else None with
      | Some env -> since := 0; Some (InputNeeded env)
      | None -> None
    in
    let give_up () =
      lost := true;
      if h.consume then
        (* Without the token. What follows from that is not reported for some tokens *)
        InputNeeded { h.env with lookahead = None; err_shifts = ty_err_shifts }
      else if h.failed >= 0 then ty_decide (ty_reduce_void h)
      else match repair false with Some cp -> cp | None -> ty_recover h
    in
    match if t.repair then repair true else None with
    | Some cp -> cp
    | None -> (
        match ty_leave h with
        | Some env -> ty_decide env
        | None -> if t.recovers then (match ty_try_recover h with Ok cp -> cp | Error _ -> give_up ()) else give_up ())
  in
  let rec go (cp : Obj.t checkpoint) =
    match ty_full cp max with
    | Some errs -> (None, errs)
    | None -> (
        match cp with
        | InputNeeded env -> (
            match !pending with
            | { nt; itok } :: rest when nt >= 0 ->
                pending := rest;
                (* If an action failed since the repair, the stack may be another one, where the nonterminal has no place *)
                go (match ty_goto_opt t env.top.fstate nt with Some to_ -> push env to_ itok.value itok.loc (Some env.top) | None -> cp)
            | { itok; _ } :: rest ->
                pending := rest;
                made := !lost;
//@fx
                (* It is plain, whatever its guards say *)
                go (ty_decide { env with lookahead = Some itok; read = itok.kind; before = None })
//@plain
//-                 go (offer cp itok)
//@end
            | [] ->
                incr since;
                let tok = match !buf with tok :: rest -> buf := rest; tok | [] -> next () in
                go (offer cp tok))
        | Shifting (_, env) when !made ->
            made := false;
            go (push env env.top.fstate ty_void env.top.floc env.top.below)
        | HandlingError h -> go (handle h)
        | Shifting _ | AboutToReduce _ -> go (resume cp)
//@fx
        | Accepted (v, errs, _) -> ((if !lost then None else Some v), first errs)
//@plain
//-         | Accepted (v, errs) -> ((if !lost then None else Some v), first errs)
//@end
        | Rejected (_, errs) -> (None, first errs))
  in
  go cp

//@fx
(* Parse, and go on after errors, up to [max] of them (0: the default). [input] gives the tokens from the
   start.

   In the fast loop there is one version of the states of the handlers, the current one. To go on after an
   error takes those there were at every frame of the stack, so the parse starts again, with the loop that
   keeps them. (Actions and conversions are pure.) *)
let ty_run (t : ty_tables) (state : int) (input : unit -> ty_input) (max : int) (max_depth : int) (x : externs) (states : ty_states) : Obj.t option * syntax_error list =
  let t = ty_with_max_depth t max_depth in
  match ty_fast t state (input ()) { cx_externs = x; cx_states = states } with
  | Fast_accepted v -> (Some v, [])
  | Fast_stopped -> ty_go_on t (ty_start t state x states) (ty_source t (input ())) (if max > 0 then max else ty_max_errors)
//@plain
//- (* Parse, and go on after errors, up to [max] of them (0: the default) *)
//- let ty_run (t : ty_tables) (state : int) (input : ty_input) (max : int) (max_depth : int) (x : externs) : Obj.t option * syntax_error list =
//-   let t = ty_with_max_depth t max_depth in
//-   match ty_fast t state input x with
//-   | Fast_accepted v -> (Some v, [])
//-   | Fast_stopped (cp, tok, rest) -> ty_go_on t (match tok with Some tok -> offer cp tok | None -> cp) (ty_source t rest) (if max > 0 then max else ty_max_errors)
//@end

(* ---------------- GLR ----------------

   A graph-structured stack; reductions are recorded as derivations and evaluated after the
   parse, once ambiguities are resolved. See the Python runtime: every language runs the same
   algorithm. Nodes, edges and derivations live in growable arrays and refer to each other by
   index. *)

(* The work of the parser is limited: it makes at most [ty_glr_limit] reductions for each token it
   has read, and for [ty_glr_tokens] more. (C++ takes about 10 per token.) *)
let ty_glr_limit = 200
let ty_glr_tokens = 1000

type 'a ty_vec = { mutable items : 'a array; mutable len : int }

let ty_vec_push (v : 'a ty_vec) (x : 'a) =
  if v.len = Array.length v.items then begin
    let a = Array.make (max 16 (2 * v.len)) x in
    Array.blit v.items 0 a 0 v.len;
    v.items <- a
  end;
  v.items.(v.len) <- x;
  v.len <- v.len + 1

type ty_gnode = {
  gstate : int;
  gend : pos;
  (* the first [glen] of these, the oldest first *)
  mutable gedges : int array;
  mutable glen : int;
  (* the last edge that leads here (or -1) *)
  mutable gup : int;
}

type ty_gderiv = { dprod : int; dkids : int array; dend : pos }

type ty_gedge = {
  gfrom : int;
  gto : int;
  (* the edge made before this one that leads to the same node (or -1) *)
  eup : int;
  leaf : token option;
  (* the newest first *)
  mutable derivs : ty_gderiv list;
  (* number of #[prefer] productions in the best reading (-1: not computed yet) *)
  mutable score : int;
  (* the first of the best readings, and how many there are, if there are several readings *)
  mutable best : ty_gderiv option;
  mutable ties : int;
  (* With its location, and how deep it is nested *)
  mutable gvalue : (Obj.t * loc * int) option;
  (* There is no value: it has a token made up to find more errors, or its action failed *)
  mutable gvoid : bool;
}

type ty_gss = { nodes : ty_gnode ty_vec; edges : ty_gedge ty_vec }

let ty_node (g : ty_gss) i = g.nodes.items.(i)
let ty_edge (g : ty_gss) i = g.edges.items.(i)

let ty_glr_actions (t : ty_tables) (state : int) (kind : int) : int list =
  let code = ty_action t state kind in
  if code = ty_none then []
  else code :: (match Hashtbl.find_opt t.extra ((state * Array.length t.term_names) + kind) with Some l -> l | None -> [])

(* The search for the paths of a reduction. [gempty]: the edges made at this token that lead to a
   node of this token (readings of nothing), the oldest first *)
type ty_gwalk = { g : ty_gss; mutable gempty : int list; mutable work : int; mutable work_max : int }

(* Every path of [k] edges older than [bound] down from node [n], in edge order: the node it ends at
   and its edges left to right. With [via] >= 0, only the paths through that edge. So each path is
   found once, by its newest edge. *)
let ty_glr_paths (w : ty_gwalk) (n : int) (k : int) (via : int) (bound : int) : (int * int array) list =
  let g = w.g in
  if via < 0 && k = 0 then begin
    w.work <- w.work + 1;
    [ (n, [||]) ]
  end
  else
  let out = ref [] in
  let rec walk node k kids =
    if k = 0 then begin
      w.work <- w.work + 1;
      out := (node, Array.of_list kids) :: !out
    end
    else begin
      let nd = ty_node g node in
      let i = ref 0 in
      while !i < nd.glen && nd.gedges.(!i) < bound && w.work <= w.work_max do
        let e = nd.gedges.(!i) in
        walk (ty_edge g e).gto (k - 1) (e :: kids);
        incr i
      done
    end
  in
  (* Only an edge made at this token leads to a node that [via] may start from *)
  let rec find node k kids =
    if k > 0 then begin
      let rec through = function
        | e :: rest when e < via && w.work <= w.work_max ->
            let ed = ty_edge g e in
            if ed.gfrom = node then find ed.gto (k - 1) (e :: kids);
            through rest
        | _ -> ()
      in
      through w.gempty;
      let ed = ty_edge g via in
      if ed.gfrom = node then walk ed.gto (k - 1) (via :: kids)
    end
  in
  if via < 0 then walk n k [] else find n k [];
  List.rev !out

let ty_add_edge (g : ty_gss) (gfrom : int) (gto : int) (leaf : token option) (derivs : ty_gderiv list) : int =
  let e = g.edges.len and tn = ty_node g gto in
  ty_vec_push g.edges { gfrom; gto; eup = tn.gup; leaf; derivs; score = -1; best = None; ties = 0; gvalue = None; gvoid = false };
  tn.gup <- e;
  let fn = ty_node g gfrom in
  if fn.glen = 0 then fn.gedges <- [| e |]
  else if fn.glen < Array.length fn.gedges then fn.gedges.(fn.glen) <- e
  else begin
    let a = Array.make (2 * fn.glen) e in
    Array.blit fn.gedges 0 a 0 fn.glen;
    fn.gedges <- a
  end;
  fn.glen <- fn.glen + 1;
  e

let ty_add_node (g : ty_gss) (gstate : int) (gend : pos) : int =
  ty_vec_push g.nodes { gstate; gend; gedges = [||]; glen = 0; gup = -1 };
  g.nodes.len - 1

(* Take back the edges made since there were [n], and their nodes *)
let ty_glr_undo (g : ty_gss) (n : int) =
  while g.edges.len > n do
    let i = g.edges.len - 1 in
    let e = ty_edge g i in
    (ty_node g e.gto).gup <- e.eup;
    g.edges.len <- i;
    (* (A node is made with its first edge) *)
    if (ty_node g e.gfrom).gedges.(0) = i then g.nodes.len <- e.gfrom
  done

(* Make every reduction that terminal [kind] allows on the stacks that end in the nodes [live]. These and
   the nodes the reductions lead to, or None if there are too many. *)
let ty_glr_reduce (t : ty_tables) (w : ty_gwalk) (live : int list) (kind : int) : int list option =
  let g = w.g in
  (* What is older than this token *)
  let old_nodes = List.hd live and old_edges = g.edges.len in
  let gend = (ty_node g old_nodes).gend in
  w.gempty <- [];
  (* The nodes that the reductions lead to *)
  let made = ref [] in
  let queue = { items = [||]; len = 0 } in
  let enqueue n via bound code = if code <= -2 && (via < 0 || t.prod_len.(-code - 2) > 0) then ty_vec_push queue (n, -code - 2, via, bound) in
  let actions n = ty_glr_actions t (ty_node g n).gstate kind in
  List.iter (fun n -> List.iter (enqueue n (-1) old_edges) (actions n)) live;
  let add p (pred, kids) =
    let s2 = ty_goto t (ty_node g pred).gstate t.prod_lhs.(p) in
    let d = { dprod = p; dkids = kids; dend = (ty_node g pred).gend } in
    (* Not in [live]: if a repair inserted a nonterminal, that is a phrase of its own *)
    match List.find_opt (fun x -> (ty_node g x).gstate = s2) !made with
    | None ->
        let m = ty_add_node g s2 gend in
        let e = ty_add_edge g m pred None [ d ] in
        if pred >= old_nodes then w.gempty <- w.gempty @ [ e ];
        made := !made @ [ m ];
        List.iter (enqueue m (-1) (e + 1)) (actions m)
    | Some m ->
        let rec find e = if e >= old_edges && (ty_edge g e).gfrom <> m then find (ty_edge g e).eup else e in
        let old = find (ty_node g pred).gup in
        if old >= old_edges then begin
          (* Another reading of the same symbol over the same input *)
          let oe = ty_edge g old in
          oe.derivs <- d :: oe.derivs
        end
        else begin
          let e = ty_add_edge g m pred None [ d ] in
          (* Paths through the new edge may allow reductions already done elsewhere: from its
             node, and from those that readings of nothing lead there from *)
          List.iter (fun n -> List.iter (enqueue n e (e + 1)) (actions n)) (if w.gempty = [] then [ m ] else live @ !made);
          if pred >= old_nodes then w.gempty <- w.gempty @ [ e ]
        end
  in
  let rec go i =
    if i = queue.len then Some (live @ !made)
    else begin
      let n, p, via, bound = queue.items.(i) in
      let paths = ty_glr_paths w n t.prod_len.(p) via bound in
      if w.work > w.work_max then None
      else begin
        List.iter (add p) paths;
        go (i + 1)
      end
    end
  in
  go 0

(* Push a symbol on the stacks: [next] has the states that it leads to from a state. The nodes there, or
   none if no stack takes the symbol. *)
let ty_glr_push (g : ty_gss) (nodes : int list) (next : int -> int list) (leaf : token option) (gend : pos) : int list =
  let push n made s =
    match List.find_opt (fun x -> (ty_node g x).gstate = s) made with
    | Some m -> ignore (ty_add_edge g m n leaf []); made
    | None ->
        let m = ty_add_node g s gend in
        ignore (ty_add_edge g m n leaf []);
        made @ [ m ]
  in
  List.fold_left (fun made n -> List.fold_left (push n) made (next (ty_node g n).gstate)) [] nodes

let ty_glr_shifts (t : ty_tables) (kind : int) (s : int) : int list = List.filter (fun code -> code >= 0) (ty_glr_actions t s kind)
let ty_glr_gotos (t : ty_tables) (nt : int) (s : int) : int list = Option.to_list (ty_goto_opt t s nt)

let ty_glr_accepts (t : ty_tables) (g : ty_gss) (kind : int) (n : int) : bool = List.mem (-1) (ty_glr_actions t (ty_node g n).gstate kind)

(* The stacks for a repair, in the graph itself: what is tried is taken back. An end is the nodes that the
   stacks end in *)
let ty_glr_trial (t : ty_tables) (g : ty_gss) : int list ty_trial =
  {
    tstep =
      (fun live kind budget ->
        decr budget;
        if !budget < 0 then (2, [])
        else begin
          let w = { g; gempty = []; work = 0; work_max = !budget } in
          let nodes = ty_glr_reduce t w live kind in
          budget := !budget - w.work;
          match nodes with
          | None -> (2, [])
          | Some nodes when List.exists (ty_glr_accepts t g kind) nodes -> (1, nodes)
          | Some nodes -> (match ty_glr_push g nodes (ty_glr_shifts t kind) None no_loc.end_ with [] -> (2, []) | next -> (0, next))
        end);
    tgoto = (fun live nt -> match ty_glr_push g live (ty_glr_gotos t nt) None no_loc.end_ with [] -> None | next -> Some next);
    tmark = (fun () -> g.edges.len);
    tundo = ty_glr_undo g;
  }

(* Whether a stack that ends in one of the nodes [live] takes terminal [kind]. None if this takes more than
   [steps] reductions, which are taken from it. *)
let ty_glr_takes (t : ty_tables) (g : ty_gss) (live : int list) (kind : int) (steps : int ref) : bool option =
  let mark = g.edges.len in
  let w = { g; gempty = []; work = 0; work_max = !steps } in
  let nodes = ty_glr_reduce t w live kind in
  steps := !steps - w.work;
  let takes n = List.exists (fun code -> code >= -1) (ty_glr_actions t (ty_node g n).gstate kind) in
  let result = Option.map (List.exists takes) nodes in
  ty_glr_undo g mark;
  result

(* [live]: the nodes of the frontier before the reductions that the token caused. What they take is
   expected. What was just read is that of the first stack that died. *)
let ty_glr_syntax_error (t : ty_tables) (g : ty_gss) (frontier : int list) (live : int list) (tok : token) : syntax_error =
  let kind = tok.kind in
  let dead = List.filter (fun n -> ty_glr_actions t (ty_node g n).gstate kind = []) frontier in
  let dead = if dead = [] then frontier else dead in
  let r = ty_state_error t.state_error (ty_node g (List.hd dead)).gstate in
  let found = if kind = 0 then "end of input" else t.term_names.(kind) in
  let kinds = List.filter (fun k -> k <> 1 && ty_glr_takes t g live k (ref ty_trial_steps) <> Some false) (List.init (Array.length t.term_names) Fun.id) in
  let expected = List.map (fun k -> t.term_names.(k)) kinds in
  let desc, _ = ty_describe t (r :: List.map (fun n -> ty_state_error t.state_error (ty_node g n).gstate) frontier) kinds kinds in
  ty_error tok.loc (ty_unexpected desc (ty_err_ctx t r) (ty_text found)) expected found

let rec ty_glr_span_end (g : ty_gss) (e : int) (last : bool) : pos =
  let ed = ty_edge g e in
  match ed.leaf with
  | Some tok -> if last then tok.loc.end_ else tok.loc.start
  | None ->
      let d = List.nth ed.derivs (List.length ed.derivs - 1) in
      let nk = Array.length d.dkids in
      if nk = 0 then d.dend else ty_glr_span_end g (if last then d.dkids.(nk - 1) else d.dkids.(0)) last

(* Find the best readings of every edge below [root], and score it by them: the number of #[prefer]
   productions they contain. The highest score is the best. *)
let ty_glr_scores (t : ty_tables) (g : ty_gss) (root : int) =
  let stack = ref [ (root, false) ] in
  while !stack <> [] do
    let e, ready = List.hd !stack in
    stack := List.tl !stack;
    let ed = ty_edge g e in
    if ed.score >= 0 then ()
    else if ed.leaf <> None then ed.score <- 0
    else if not ready then begin
      stack := (e, true) :: !stack;
      List.iter (fun d -> Array.iter (fun k -> if (ty_edge g k).score < 0 then stack := (k, false) :: !stack) d.dkids) ed.derivs
    end
    else begin
      let score_of d = Array.fold_left (fun a k -> a + (ty_edge g k).score) (if t.prefer.(d.dprod) then 1 else 0) d.dkids in
      match ed.derivs with
      | [ d ] -> ed.score <- score_of d
      | ds ->
          let score = ref (-1) in
          List.iter
            (fun d ->
              let s = score_of d in
              if s > !score then begin
                score := s;
                ed.ties <- 0
              end;
              if s = !score then begin
                ed.best <- Some d;
                ed.ties <- ed.ties + 1
              end)
            ds;
          ed.score <- !score
    end
  done

(* The first of the best readings, and how many there are *)
let ty_glr_choose (ed : ty_gedge) : ty_gderiv * int = match ed.best with Some d -> (d, ed.ties) | None -> (List.hd ed.derivs, 1)

(* Run the actions of the chosen readings, children first and left to right. What has no value because of an
   error is void, and so is what it is a part of, whose action does not run. The value, if there is one, and
   the errors, the newest first, up to [max]; [errors] are those of the syntax. If only what the
   readings are made of is asked for, that an action fails is no error: [seen] gets the tokens (true) and productions
   (false). *)
let ty_glr_eval (t : ty_tables) (g : ty_gss) (root : int) (errors : syntax_error list) (max : int) (x : ty_cx) (seen : (bool -> int -> loc -> unit) option) : Obj.t option * syntax_error list =
  (* After a syntax error, only the input as repaired may be ambiguous: the first reading does *)
  let first = errors <> [] in
  let errors = ref errors and count = ref (List.length errors) in
  ty_glr_scores t g root;
  let finish (ed : ty_gedge) v loc depth = ed.gvalue <- Some (v, loc, depth) in
  let fail ed err loc =
    errors := err :: !errors;
    incr count;
    ed.gvoid <- true;
    finish ed ty_unit loc 0
  in
  let rec go = function
    | [] -> ()
    | _ when !count >= max -> ()
    | e :: rest as stack -> (
        let ed = ty_edge g e in
        match ed.leaf with
        | _ when ed.gvalue <> None -> go rest
        | Some tok -> Option.iter (fun f -> f true tok.kind tok.loc) seen; finish ed tok.value tok.loc 0; go rest
        | None -> (
            let d, ties = ty_glr_choose ed in
            if ties > 1 && not first then begin
              let loc = { start = ty_glr_span_end g e false; end_ = ty_glr_span_end g e true } in
              fail ed (ty_error_of (ty_msg "ambiguous input: {0} ways to read this as {1}" [ string_of_int ties; ty_text t.nt_names.(t.prod_lhs.(d.dprod)) ]) loc) loc;
              go rest
            end
            else
              match List.filter (fun k -> (ty_edge g k).gvalue = None) (Array.to_list d.dkids) with
              | _ :: _ as pending -> go (pending @ stack)
              | [] ->
                  let get k = match (ty_edge g k).gvalue with Some v -> v | None -> assert false in
                  let push below k = let v, l, d = get k in { ty_s = 0; ty_v = v; ty_l = l; ty_d = d; ty_b = below } in
                  let s = Array.fold_left push ty_no_stack d.dkids in
                  let loc = if d.dkids = [||] then ty_empty_loc d.dend else ty_range_loc (let _, l, _ = get d.dkids.(0) in l) s.ty_l in
                  Option.iter (fun f -> f false d.dprod loc) seen;
                  if Array.exists (fun k -> (ty_edge g k).gvoid) d.dkids then begin
                    ed.gvoid <- true;
                    finish ed ty_unit loc 0
                  end
                  else begin
                    let nesting = t.prod_nesting.(d.dprod) in
                    let depth = if Array.length nesting = 0 then (if Array.length d.dkids = 1 then s.ty_d else 0) else ty_depth nesting s in
                    match if depth > t.max_depth then ty_nested_too_deep t.max_depth loc else t.prod_fn.(d.dprod) s loc x with
                    | v -> finish ed v loc depth
                    | exception Ty_error _ when Option.is_some seen ->
                        ed.gvoid <- true;
                        finish ed ty_unit loc 0
                    | exception Ty_error (m, l) -> fail ed (ty_error_of m l) loc
                  end;
                  go rest))
  in
  go [ root ];
  let ed = ty_edge g root in
  match ed.gvalue with
  | Some (v, _, _) when (not ed.gvoid) && !count < max -> (Some v, !errors)
  | _ -> (None, !errors)

(* Parse with a graph-structured stack, and go on after errors as [ty_go_on], up to [max] of them.
   [limit]: reductions per token. (0: the default for both.) *)
let ty_glr_run ?(seen : (bool -> int -> loc -> unit) option) (t : ty_tables) (state : int) (input : ty_input) (max : int) (limit : int) (max_depth : int) (x : ty_cx) : Obj.t option * syntax_error list =
  let max = if max > 0 then max else ty_max_errors and limit = if limit > 0 then limit else ty_glr_limit in
  let t = ty_with_max_depth t max_depth in
  let src = ty_source t input in
  let g = { nodes = { items = [||]; len = 0 }; edges = { items = [||]; len = 0 } } in
  let w = { g; gempty = []; work = 0; work_max = 0 } in
  let count = ref ty_glr_tokens in
  (* The nodes that the stacks end in after each symbol that was pushed, the newest first. Nothing changes
     these nodes, so the parser can go back to any of them. *)
  let history = ref [ [ ty_add_node g state no_loc.end_ ] ] in
  let advance next = history := next :: !history in
  (* As in env *)
  let err_shifts = ref 0 and nest = ref 0 in
  (* Repairs, as in ty_go_on *)
  let pending = ref [] and buf = ref [] in
  (* There is no value at the end *)
  let lost = ref false in
  (* The errors, the newest first, and how many there are *)
  let errors = ref [] and nerrors = ref 0 in
  let report err =
    errors := err :: !errors;
    incr nerrors
  in
  (* 1 if an opening bracket was pushed last at a place, -1 for a closing one, else 0 *)
  let bracket live = compare t.err_bracket.(ty_state_error t.state_error (ty_node g (List.hd live)).gstate) 0 in
  (* For places, by the first node there, what [error_place] found from there. (Nodes are numbered in the
     order they are made, so what is known of a dropped one is not mistaken for that of another) *)
  let known : (int, int list list option) Hashtbl.t = Hashtbl.create 16 in
  (* The last place where a stack takes the error symbol, and which is not within brackets that were closed
     since: the history up to it. What is found is kept for the places that were looked at, so each is
     looked at once. *)
  let error_place () =
    let rec skip closed = function
      | live :: below when closed < 0 -> skip (closed + bracket live) below
      | here -> here
    in
    let rec find seen = function
      | [] -> (seen, None)
      | live :: below as here -> (
          match Hashtbl.find_opt known (List.hd live) with
          | Some found -> (seen, found)
          | None ->
              let seen = List.hd live :: seen in
              if ty_glr_takes t g live 1 (ref ty_trial_steps) = Some true then (seen, Some here)
              else (* Past the brackets that end here *) find seen (skip (min 0 (bracket live)) below))
    in
    let seen, found = find [] !history in
    List.iter (fun n -> Hashtbl.replace known n found) seen;
    found
  in
  (* Whether a stack of [live] takes the error symbol, and then terminal [kind], as ty_glr_takes *)
  let takes_after_error live kind steps =
    decr steps;
    if !steps < 0 then None
    else begin
      let mark = g.edges.len in
      let w = { g; gempty = []; work = 0; work_max = !steps } in
      let nodes = ty_glr_reduce t w live 1 in
      steps := !steps - w.work;
      let takes =
        match nodes with
        | None -> None
        | Some nodes -> (match ty_glr_push g nodes (ty_glr_shifts t 1) None no_loc.end_ with [] -> Some false | next -> ty_glr_takes t g next kind steps)
      in
      ty_glr_undo g mark;
      takes
    end
  in
  (* Where the parser goes on if the token ends what has the error, as ty_leave: the history up to the place,
     and whether the error symbol comes first there *)
  let leave_place kind =
    let closes = t.brackets.(kind) = -1 in
    let steps = ref ty_trial_steps in
    let rec find closed left = function
      | [] -> None
      | live :: below as here -> (
          match if closed = 0 && closes then ty_glr_takes t g live kind steps else Some false with
          | None -> None
          | Some true -> Some (here, false)
          | Some false -> (
              match if closed = 0 && (closes || left) && here != !history then takes_after_error live kind steps else Some false with
              | None -> None
              | Some true -> Some (here, true)
              | Some false ->
                  decr steps;
                  let closed = closed + bracket live in
                  if !steps < 0 then None
                  else if closed <= 0 then find closed left below
                  else
                    let r = ty_state_error t.state_error (ty_node g (List.hd live)).gstate in
                    if (not t.recovers) || t.err_bracket.(r) = kind || ty_in_category t t.err_inside.(r) kind then None else find 0 true below))
    in
    if closes || t.recovers then find 0 false !history else None
  in
  (* Go back to [here], and shift the error symbol instead of what was read since and what is at [last] *)
  let shift_error here (last : loc) info =
    let rec after = function dropped :: rest when rest == here -> Some dropped | _ :: rest -> after rest | [] -> None in
    let start =
      match if !history == here then None else after !history with
      | None -> last.start
      | Some dropped -> (match (ty_edge g (ty_node g (List.hd dropped)).gedges.(0)).leaf with Some leaf -> leaf.loc.start | None -> assert false)
    in
    let error = { kind = 1; value = Obj.repr info; loc = { start; end_ = last.end_ }; text = "" } in
    match ty_glr_reduce t { g; gempty = []; work = 0; work_max = max_int } (List.hd here) 1 with
    | Some nodes -> history := ty_glr_push g nodes (ty_glr_shifts t 1) (Some error) error.loc.end_ :: here
    | None -> assert false
  in
  (* Go back to the last place that takes the error symbol, and shift it instead of what was read since and,
     if it is discarded, the token. As ty_try_recover. *)
  let recover (tok : token) info =
    (* Recovery just happened and this token still does not fit: discard it *)
    let again = tok.kind <> 1 && !err_shifts = ty_err_shifts in
    if again && tok.kind = 0 then false
    else
      match error_place () with
      | None -> false
      | Some here ->
          nest := if again then Stdlib.max 0 (!nest + t.brackets.(tok.kind)) else 0;
          shift_error here tok.loc info;
          err_shifts := ty_err_shifts;
          if (not again) && tok.kind <> 1 then buf := tok :: !buf;
          true
  in
  let rec go () =
    let live = List.hd !history in
    match !pending with
    | { nt; itok } :: rest when nt >= 0 ->
        pending := rest;
        advance (ty_glr_push g live (ty_glr_gotos t nt) (Some itok) itok.loc.end_);
        go ()
    | { itok; _ } :: rest ->
        pending := rest;
        read live itok !lost
    | [] -> (
        match !buf with
        | tok :: rest ->
            buf := rest;
            read live tok false
        | [] -> read live (src ()) false)
  (* [made]: the token is made up *)
  and read live tok made =
    if tok.kind = 1 then begin
      (* An error token from the lexer has already been diagnosed *)
      let info = ty_token_error tok in
      report info;
      if !nerrors >= max then stop ()
      else begin
        if not (t.recovers && recover tok info) then begin
          (* Leave it out *)
          lost := true;
          err_shifts := ty_err_shifts
        end;
        go ()
      end
    end
    else begin
      incr count;
      w.work_max <- (if limit <= max_int / !count then limit * !count else max_int);
      let mark = g.edges.len in
      match ty_glr_reduce t w live tok.kind with
      | None ->
          report (ty_error_of (ty_msg "too ambiguous: gave up after {0} reductions" [ string_of_int w.work_max ]) tok.loc);
          stop ()
      | Some nodes -> (
          match if tok.kind = 0 then List.find_opt (ty_glr_accepts t g 0) nodes else None with
          | Some n ->
              let v, errs = ty_glr_eval t g (ty_node g n).gedges.(0) !errors max x seen in
              ((if !lost then None else v), List.rev errs)
          | None -> (
              let shifted = g.edges.len in
              match ty_glr_push g nodes (ty_glr_shifts t tok.kind) (Some tok) tok.loc.end_ with
              | [] -> handle live nodes tok mark
              | next ->
                  if made then
                    for e = shifted to g.edges.len - 1 do
                      (ty_edge g e).gvoid <- true
                    done;
                  advance next;
                  if !err_shifts > 0 then decr err_shifts;
                  go ()))
    end
  (* No stack takes the token. As in ty_go_on, right after an error this is not reported *)
  and handle live nodes tok mark =
    let error = if !err_shifts = 0 then Some (ty_glr_syntax_error t g nodes live tok) else None in
    ty_glr_undo g mark;
    let repair keep =
      let how = ty_apply_repair t keep (ty_glr_trial t g) live tok pending buf src x in
      ty_glr_undo g mark;
      how
    in
    if error <> None && !nerrors + 1 >= max then begin
      Option.iter report error;
      stop ()
    end
    else
      match if t.repair then repair true else None with
      | Some how ->
          Option.iter (fun err -> report (ty_repaired true how err)) error;
          go ()
      | None -> (
          Option.iter report error;
          match if !err_shifts = ty_err_shifts && !nest = 0 then leave_place tok.kind else None with
          | Some (here, is_error) ->
              (* What was dropped ends where the last symbol ends *)
              let end_ = (ty_node g (List.hd live)).gend in
              if is_error then shift_error here { start = end_; end_ } (List.hd !errors) else history := here;
              buf := tok :: !buf;
              go ()
          | None ->
              if t.recovers && recover tok (List.hd !errors) then go ()
              else begin
                lost := true;
                if repair false = None then stop () else go ()
              end)
  and stop () = (None, List.rev !errors) in
  go ()

(* #if dialects *)
(* ---------------- Other dialects ----------------

   After a syntax error the text is read with the tables of the other configurations of the features,
   the nearest first, until one takes all of it. What that one uses and the chosen one does not have is why
   the text is an error: see docs/DESIGN.md, 7.7. Reading runs no actions and makes no values but those of
   tokens. Every runtime does the same. *)

(* Conditions are numbers, 0 for what is in every dialect *)
type ty_dialects = {
  (* The tables of each configuration, and the number of their states *)
  d_tables : int -> ty_tables;
  d_states : int array;
  d_lexer : int -> ty_lex_tables;
  (* What needs the condition ("": nothing to call it), and its text ("": something else is to blame) *)
  d_whens : (string * string) array;
  (* At when * configurations + configuration: 1 if it holds *)
  d_holds : int array;
  (* The condition of each production, and where it is in the grammar with those of its symbols *)
  d_prods : int array;
  d_live : int array;
  d_terms : int array;
  (* States of the lexer that accept a skip with a condition, and the condition *)
  d_skips : (int * int) list;
  (* The configurations to try for each: as many for all *)
  d_tries : int array;
}

let ty_has (d : ty_dialects) (w : int) (config : int) : bool = w = 0 || d.d_holds.((w * Array.length d.d_states) + config) <> 0

(* What the lexer skips in the text, in pieces: one match, or all until the lexical context that it enters is left. Of
   each, where it starts and ends, and the skips in it that the chosen dialect does not have: places that need a
   condition, by its number, the last one first *)
let ty_skips (d : ty_dialects) (chosen : int) (l : ty_lex_tables) (text : string) : (int * int * (loc * int) list) list =
  let n = String.length text in
  let far = { far_states = [||]; far_end = 0 } in
  let out = ref [] and pos = ref start_pos in
  (* The piece that is being read: where it starts (-1: there is none), and what is in it *)
  let piece = ref (-1) and notes = ref [] in
  (*@if contexts*)
  (* The lexical contexts that were entered, and how many; how many there are around the piece, and around the last
     noted skip while its context lasts (-1: there is none) *)
  let stack = ref [] and depth = ref 0 and around = ref 0 and noted = ref (-1) in
  (*@end*)
  while !pos.offset < n do
    let start = !pos in
    (*@if contexts*)
    let first = match !stack with c :: _ -> l.starts.(c) | [] -> l.start_state in
    let len, code = ty_far_match far l first text start.offset in
    (*@else*)
    (*@- let first = l.start_state in *)
    (*@- let len, code = ty_far_match far l text start.offset in *)
    (*@end*)
    let state = ref first in
    for i = start.offset to start.offset + len - 1 do
      state := ty_lex_trans l.trans ((!state * l.num_classes) + ty_lex_class l.byte_class (Char.code text.[i]))
    done;
    pos := ty_advance text start (max len 1);
    (*@if contexts*)
    let before = !depth in
    let kind, _, step = if code >= l.special_from then l.special.(code - l.special_from) else (code, 0, 0) in
    if step > 1 then begin stack := (step - 2) :: !stack; incr depth end
    else if step = 1 && before > 0 then begin stack := List.tl !stack; decr depth end;
    (*@else*)
    (*@- let kind = code in *)
    (*@end*)
    (*@if kept*)
    let skip = kind = 1 || kind >= l.kinds in
    (*@else*)
    (*@- let skip = kind = 1 in *)
    (*@end*)
    if skip then begin
      if !piece < 0 then begin
        piece := start.offset;
        (*@if contexts*)
        around := before;
        (*@end*)
        notes := []
      end;
      let w = Option.value (List.assoc_opt !state d.d_skips) ~default:0 in
      (*@if contexts*)
      if !noted < 0 && not (ty_has d w chosen) then begin
        notes := ({ start; end_ = !pos }, w) :: !notes;
        noted := before
      end;
      if !depth <= !noted then noted := -1;
      if !depth <= !around then begin
        (*@else*)
        (*@- if not (ty_has d w chosen) then notes := ({ start; end_ = !pos }, w) :: !notes; *)
        (*@- begin *)
        (*@end*)
        out := (!piece, !pos.offset, !notes) :: !out;
        piece := -1
      end
    end
    else begin
      (*@if contexts*)
      noted := -1;
      (*@end*)
      piece := -1
    end
  done;
  List.rev !out

(* The skips of the text as another dialect that the chosen one does not have, unless it skips the same text *)
let ty_note_skips (d : ty_dialects) (chosen : int) (other : int) (text : string) : (loc * int) list =
  let mine = d.d_lexer chosen and theirs = d.d_lexer other in
  if d.d_skips = [] || mine == theirs then []
  else
    match List.filter (fun (_, _, notes) -> notes <> []) (ty_skips d chosen theirs text) with
    | [] -> []
    | theirs ->
        (* [start] to [stop]: what the chosen dialect skips without a token between *)
        let rec go start stop mine notes = function
          | [] -> List.rev notes
          | ((a, b, more) :: rest) as theirs -> (
              match mine with
              | (p, q, _) :: mine when stop < b -> go (if p = stop then start else p) q mine notes theirs
              | _ -> go start stop mine (if start > a || stop < b then List.rev_append (List.rev more) notes else notes) rest)
        in
        go 0 0 (ty_skips d chosen mine text) [] theirs

(* Whether the condition [a] is enough for [b] *)
let ty_implies (d : ty_dialects) (a : int) (b : int) : bool =
  let rec go k = k = Array.length d.d_states || (((not (ty_has d a k)) || ty_has d b k) && go (k + 1)) in
  go 0

(* Add a place that needs a condition, unless the chosen dialect has it. If something else that begins there needs one
   too, only the stronger one counts, by the better name. (The last note is the first one of the list) *)
let ty_note (d : ty_dialects) (chosen : int) (notes : (loc * int) list) ((at, w) : loc * int) : (loc * int) list =
  let rec go after = function
    | [] -> (at, w) :: notes
    | ((l : loc), u) :: before ->
        let enough = ty_implies d u w and needed = ty_implies d w u in
        if l.start.offset <> at.start.offset || not (enough || needed) then go ((l, u) :: after) before
        else if needed && ((not enough) || fst d.d_whens.(w) <> "") then List.rev_append after ((l, w) :: before)
        else notes
  in
  if ty_has d w chosen then notes else go [] notes

(* #end *)
(* #if lr-dialects *)
(* A symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1; the tokens from
   [first] to [last] (not in it) that it stands for; and how many phrases were found up to its end *)
type ty_span = { sym : int; first : int; last : int; upto : int }

(* A phrase of a production that the chosen dialect does not have. [from]: the first phrase in it *)
type ty_phrase = { prod : int; span : ty_span; parts : ty_span list; from : int }

(* The text read as another dialect, against the tables of the chosen one *)
type ty_text_read = {
  rd : ty_dialects;
  chosen : int;
  rt : ty_tables;
  toks : (int * loc) array;
  (* Inner ones and those further left first *)
  phrases : ty_phrase array;
  (* For each nonterminal, once it is known, a state that can go on after it and the one that this leads to. What a
     phrase can be does not depend on the state *)
  starts : (int, (int * int) option) Hashtbl.t;
  (* Of each phrase: 1 once it was explained, 2 with a token *)
  explained : Bytes.t;
  (* How many parts were read *)
  mutable reads : int;
}

(* The work that explaining takes: each phrase is explained once, and at most this many times part of the text is read *)
let ty_max_reads = 1000

(* The stack after a reduction: by the code, if it is one, else by the production that the state reduces by most often
   (what follows a phrase may not be possible where it is read here). None if there is none, or not on this stack. *)
let ty_reduced (t : ty_tables) (stack : int list) (code : int) : int list option =
  let state = List.hd stack in
  let reduces c = c <= -2 && c <> ty_none in
  let rec below n = function s when n = 0 -> Some s | _ :: (_ :: _ as s) -> below (n - 1) s | _ -> None in
  let prod =
    if reduces code then Some (-code - 2)
    else if List.exists (fun k -> reduces (ty_action t state k)) (ty_terms t state) then Some (ty_act_default t.act_default state)
    else None
  in
  match prod with
  | None -> None
  | Some p -> (
      match below t.prod_len.(p) stack with
      | None -> None
      | Some stack -> (match ty_goto_opt t (List.hd stack) t.prod_lhs.(p) with Some s -> Some (s :: stack) | None -> None))

(* The stack after the symbol, or None if it does not fit. [next]: the terminal that causes the reductions before a
   nonterminal *)
let rec ty_take ?(steps = ty_trial_steps) (t : ty_tables) (stack : int list) (sym : int) (next : int) : int list option =
  let state = List.hd stack in
  let code = ty_action t state next in
  if sym >= 0 && code = ty_none || steps = 0 then None
  else if sym >= 0 && code = -1 then Some stack
  else if sym >= 0 && code >= 0 then Some (code :: stack)
  else
    match if sym < 0 then ty_goto_opt t state (-sym - 1) else None with
    | Some s -> Some (s :: stack)
    | None -> (match ty_reduced t stack code with Some stack -> ty_take ~steps:(steps - 1) t stack sym next | None -> None)

(* Whether what is on the stack is a phrase that leads to the state [goal] *)
let rec ty_ends ?(steps = ty_trial_steps) (t : ty_tables) (stack : int list) (goal : int) (next : int) : bool =
  match stack with
  | [ s; _ ] when s = goal -> true
  | s :: _ when steps > 0 -> (match ty_reduced t stack (ty_action t s next) with Some stack -> ty_ends ~steps:(steps - 1) t stack goal next | None -> false)
  | _ -> false

let ty_span_loc (r : ty_text_read) (s : ty_span) : loc =
  let start = (snd r.toks.(s.first)).start in
  { start; end_ = (if s.last > s.first then (snd r.toks.(s.last - 1)).end_ else start) }

let ty_start_of (r : ty_text_read) (nt : int) : (int * int) option =
  match Hashtbl.find_opt r.starts nt with
  | Some found -> found
  | None ->
      let rec go s = if s = r.rd.d_states.(r.chosen) then None else match ty_goto_opt r.rt s nt with Some goal -> Some (s, goal) | None -> go (s + 1) in
      let found = go 0 in
      Hashtbl.add r.starts nt found;
      found

(* Read the tokens of the span as the chosen dialect does, from the state, up to [goal] (None: the whole text). Where that
   fails, a phrase of the other dialect is why, which counts as read then. Gives these, each with the token. [from]: the
   first phrase in the span. *)
let ty_read (r : ty_text_read) (state : int) (goal : int option) (span : ty_span) (from : int) : (int * int option) list =
  let t = r.rt in
  (* The stack before each token *)
  let before = Array.make (span.last - span.first + 1) [ state ] in
  let rec go i from found =
    let stack = before.(i - span.first) and kind = fst r.toks.(i) in
    match if i < span.last then ty_take t stack kind kind else None with
    | Some stack ->
        before.(i + 1 - span.first) <- stack;
        go (i + 1) from found
    | None when i = span.last && (match goal with Some goal -> ty_ends t stack goal kind | None -> ty_take t stack 0 0 <> None) -> List.rev found
    | None -> (
        (* The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token that it does
           not have must be in the phrase *)
        let unknown = i < span.last && not (ty_has r.rd r.rd.d_terms.(kind) r.chosen) in
        let rec why k =
          if k = span.upto then None
          else
            let p = r.phrases.(k).span in
            if p.first > i || p.last < i || (p.last = i && unknown) then why (k + 1)
            else
              match ty_take t before.(p.first - span.first) p.sym (fst r.toks.(p.first)) with
              | Some stack -> Some (k, p.last, stack)
              | None -> why (k + 1)
        in
        match why from with
        | Some (k, last, stack) when List.length found < ty_max_errors ->
            before.(last - span.first) <- stack;
            go last (k + 1) ((k, Some i) :: found)
        (* (None: only precedences differ) *)
        | _ -> List.rev found)
  in
  r.reads <- r.reads + 1;
  if r.reads > ty_max_reads then [] else go span.first from []

(* What the chosen dialect does not have, at most [ty_max_errors] *)
let ty_reasons (r : ty_text_read) (state : int) : (loc * int) list =
  let note notes loc w = ty_note r.rd r.chosen notes (loc, w) in
  (* Phrases that the chosen dialect does not have, each with the token where it fails (None: its condition says nothing) *)
  let rec go notes = function
    (* (One that contains it may have it too) *)
    | (k, at) :: todo when Char.code (Bytes.get r.explained k) >= (if at = None then 1 else 2) -> go notes todo
    | (k, at) :: todo when List.length notes < ty_max_errors ->
        Bytes.set r.explained k (if at = None then '\001' else '\002');
        let { prod; span; parts; from } = r.phrases.(k) in
        let notes =
          match at with
          | Some i -> note notes (if span.first <= i && i < span.last then snd r.toks.(i) else ty_span_loc r span) r.rd.d_prods.(prod)
          | None -> notes
        in
        let part (notes, inner, from) (p : ty_span) =
          if p.sym >= 0 then (note notes (ty_span_loc r p) r.rd.d_terms.(p.sym), inner, p.upto)
          else
            let found =
              match ty_start_of r (-p.sym - 1) with
              | Some (state, goal) -> ty_read r state (Some goal) p from
              | None ->
                  (* The chosen dialect does not have the nonterminal at all. So its productions are not what is missing, but
                     for the one with the token *)
                  [ (p.upto - 1, match at with Some i when p.first <= i && i < p.last -> at | _ -> None) ]
            in
            (notes, List.rev_append found inner, p.upto)
        in
        let notes, inner, _ = List.fold_left part (notes, [], from) parts in
        go notes (List.rev_append inner todo)
    | _ -> notes
  in
  go [] (ty_read r state None { sym = 0; first = 0; last = Array.length r.toks - 1; upto = Array.length r.phrases } 0)

(* What the other dialect reads. All lists have the last one first *)
type ty_seen = {
  xd : ty_dialects;
  xchosen : int;
  mutable toks_ : (int * loc) list;
  mutable ntoks : int;
  mutable phrases_ : ty_phrase list;
  mutable nphrases : int;
  (* The symbols on the stack *)
  mutable symbols : ty_span list;
}

let ty_seen_of (xd : ty_dialects) (xchosen : int) : ty_seen = { xd; xchosen; toks_ = []; ntoks = 0; phrases_ = []; nphrases = 0; symbols = [] }

(* The other dialect reads the last token, as this terminal *)
let ty_seen_shift (r : ty_seen) (kind : int) : unit =
  r.symbols <- { sym = kind; first = r.ntoks - 1; last = r.ntoks; upto = r.nphrases } :: r.symbols

(* The other dialect reads the last symbols by the production, before the token [at] *)
let ty_seen_reduce (r : ty_seen) (t : ty_tables) (prod : int) (at : int) : unit =
  let rec split n acc = function x :: rest when n > 0 -> split (n - 1) (x :: acc) rest | rest -> (acc, rest) in
  let parts, below = split t.prod_len.(prod) [] r.symbols in
  let unknown = not (ty_has r.xd r.xd.d_live.(prod) r.xchosen) in
  if unknown then r.nphrases <- r.nphrases + 1;
  let span = { sym = -t.prod_lhs.(prod) - 1; first = (match parts with p :: _ -> p.first | [] -> at); last = at; upto = r.nphrases } in
  if unknown then r.phrases_ <- { prod; span; parts; from = (match below with s :: _ -> s.upto | [] -> 0) } :: r.phrases_;
  r.symbols <- span :: below

let ty_seen_reasons (r : ty_seen) (state : int) : (loc * int) list =
  let array l = Array.of_list (List.rev l) in
  let rd = r.xd and chosen = r.xchosen in
  List.rev (ty_reasons { rd; chosen; rt = rd.d_tables chosen; toks = array r.toks_; phrases = array r.phrases_; starts = Hashtbl.create 16; explained = Bytes.make (r.nphrases + 1) '\000'; reads = 0 } state)

//@fx
(* Read the text, of which [src] gives the tokens, as the dialect [other] from the start state, and note what the
   chosen one does not have. None if it is an error there too. The actions run, since what a token is may depend on
   their effects, and an error of one is an error. *)
let ty_try (d : ty_dialects) (chosen : int) (other : int) (state : int) (text : string) (limits : int * int) (src : ty_source) (x : externs) (states : ty_states) : (loc * int) list option =
  let t = d.d_tables other in
  let r = ty_seen_of d chosen in
  let rec go : Obj.t checkpoint -> (loc * int) list option = function
    | InputNeeded _ as cp ->
        let tok = src () in
        if tok.kind = 1 then None
        else begin
          r.toks_ <- (tok.kind, tok.loc) :: r.toks_;
          r.ntoks <- r.ntoks + 1;
          go (offer cp tok)
        end
    | Shifting (before, _) as cp ->
        r.toks_ <- (before.read, snd (List.hd r.toks_)) :: List.tl r.toks_;
        ty_seen_shift r before.read;
        go (resume cp)
    | AboutToReduce (env, prod) as cp ->
        ty_seen_reduce r t prod (if env.lookahead = None then r.ntoks else r.ntoks - 1);
        go (resume cp)
    | Accepted _ -> Some (ty_seen_reasons r state @ ty_note_skips d chosen other text)
    | HandlingError _ | Rejected _ -> None
  in
  go (ty_start (ty_with_max_depth t (snd limits)) state x states)

//@plain
//- (* Read the text, of which [src] gives the tokens, as the dialect [other] from the start state, and note what the
//-    chosen one does not have. None if it is an error there too. *)
//- let ty_try (d : ty_dialects) (chosen : int) (other : int) (state : int) (text : string) (_ : int * int) (src : ty_source) (_ : externs) : (loc * int) list option =
//-   let t = d.d_tables other in
//-   let r = ty_seen_of d chosen in
//-   let rec drop n l = if n = 0 then l else drop (n - 1) (List.tl l) in
//-   let rec token stack =
//-     let tok = src () in
//-     if tok.kind = 1 then None
//-     else begin
//-       r.toks_ <- (tok.kind, tok.loc) :: r.toks_;
//-       r.ntoks <- r.ntoks + 1;
//-       step tok stack
//-     end
//-   and step tok stack =
//-     let code = ty_action t (List.hd stack) tok.kind in
//-     if code = ty_none then None
//-     else if code = -1 then Some (ty_seen_reasons r state @ ty_note_skips d chosen other text)
//-     else if code >= 0 then begin
//-       ty_seen_shift r tok.kind;
//-       token (code :: stack)
//-     end
//-     else begin
//-       let prod = -code - 2 in
//-       ty_seen_reduce r t prod (r.ntoks - 1);
//-       let stack = drop t.prod_len.(prod) stack in
//-       step tok (ty_goto t (List.hd stack) t.prod_lhs.(prod) :: stack)
//-     end
//-   in
//-   token [ state ]
//-
//@end
(* #end *)
(* #if glr-dialects *)
(* Read the text, of which [src] gives the tokens, as the dialect [other] from the start state, and note what the
   chosen one does not have. None if it is an error there too. The actions do run: which reading is the best is
   known only then. *)
let ty_try (d : ty_dialects) (chosen : int) (other : int) (state : int) (text : string) (limits : int * int) (src : ty_source) (x : externs) : (loc * int) list option =
  let notes = ref [] in
  let seen token i loc =
    if List.length !notes < ty_max_errors then notes := ty_note d chosen !notes (loc, if token then d.d_terms.(i) else d.d_prods.(i))
  in
  let limit, max_depth = limits in
  match ty_glr_run ~seen (d.d_tables other) state { ty_list = []; ty_more = src } 1 limit max_depth x with
  | _, _ :: _ -> None
  | _ -> Some (List.rev_append !notes (ty_note_skips d chosen other text))

(* #end *)
(* #if dialects *)
let ty_in_order (errors : syntax_error list) : syntax_error list =
  List.stable_sort (fun (a : syntax_error) (b : syntax_error) -> compare a.loc.start.offset b.loc.start.offset) errors

(* The nearest dialect that takes the text, and why the chosen one does not, in the order of the text (at
   most [ty_max_errors]): the first with reasons, else the first (only precedences may differ). [limits]: of a GLR parser
   and of the depth *)
//@fx
let ty_dialect (d : ty_dialects) (chosen : int) (state : int) (text : string) (limits : int * int) (source : bool -> int -> unit -> ty_input) (x : externs) (states : ty_states) : (int * syntax_error list) option =
//@plain
//- let ty_dialect (d : ty_dialects) (chosen : int) (state : int) (text : string) (limits : int * int) (source : bool -> int -> ty_input) (x : externs) : (int * syntax_error list) option =
//@end
  let say (loc, w) =
    let what, text = d.d_whens.(w) in
    ty_error_of (if what = "" then ty_msg "requires {0}" [ ty_text text ] else ty_msg "{0} requires {1}" [ ty_text what; ty_text text ]) loc
  in
  let n = Array.length d.d_tries / Array.length d.d_states in
  let rec go first i =
    if i = n then Option.map (fun other -> (other, [])) first
    else
      let other = d.d_tries.((chosen * n) + i) in
//@fx
      match ty_try d chosen other state text limits (ty_source (d.d_tables other) (source true other ())) x states with
//@plain
//-       match ty_try d chosen other state text limits (ty_source (d.d_tables other) (source true other)) x with
//@end
      | None -> go first (i + 1)
      | Some [] -> go (if first = None then Some other else first) (i + 1)
      | Some notes -> Some (other, List.filteri (fun i _ -> i < ty_max_errors) (ty_in_order (List.map say notes)))
  in
  go None 0

(* Parse the text as the chosen dialect, by [run]; [source] gives the tokens of a dialect (true: only to look at
   them). If it is of another one, the errors say so, or with a level it is parsed as that, and the reports of that level
   come with it. *)
//@fx
let ty_run_dialects (run : ty_tables -> (unit -> ty_input) -> Obj.t option * syntax_error list) (d : ty_dialects) (chosen : int) (state : int) (text : string) (source : bool -> int -> unit -> ty_input) (max : int) (limits : int * int) (x : externs) (states : ty_states) (lenient : Level.t option) : (Obj.t option * syntax_error list) * 'd report list =
//@plain
//- let ty_run_dialects (run : ty_tables -> ty_input -> Obj.t option * syntax_error list) (d : ty_dialects) (chosen : int) (state : int) (text : string) (source : bool -> int -> ty_input) (max : int) (limits : int * int) (x : externs) (lenient : Level.t option) : (Obj.t option * syntax_error list) * 'd report list =
//@end
  let parse config = run (d.d_tables config) (source false config) in
  let ((value, errors) as r) = parse chosen in
  (* (An error that an action made has no [found]) *)
  if List.for_all (fun (e : syntax_error) -> e.found = "") errors then (r, [])
  else
//@fx
    match (ty_dialect d chosen state text limits source x states, lenient) with
//@plain
//-     match (ty_dialect d chosen state text limits source x, lenient) with
//@end
    | None, _ -> (r, [])
    | Some (_, []), None -> (r, [])
    | Some (_, why), None ->
        let errors = ty_in_order (why @ List.filter (fun (e : syntax_error) -> e.found = "") errors) in
        let max = if max > 0 then max else ty_max_errors in
        ((value, List.filteri (fun i _ -> i < max) errors), [])
    | Some (other, _), Some Level.None -> (parse other, [])
    | Some (other, why), Some level ->
        (* (If it is not known why, the errors tell where) *)
        let why = if why = [] then List.filter (fun (e : syntax_error) -> e.found <> "") errors else why in
        let r = { level_of = (fun _ -> None); out = [] } in
        List.iter (fun (e : syntax_error) -> ty_report_add r level None (ty_said e) e.loc) why;
        (parse other, List.rev r.out)

(* #end *)
(* Tables: lists of strings by index into the string pool *)
let ty_strs (pool : string array) (s : string) = Array.map (fun i -> pool.(i)) (ty_unpack s)

(* Groups packed as [length; items...] one after the other *)
let ty_groups (s : string) : int array array =
  let a = ty_unpack s in
  let out = ref [] and i = ref 0 in
  while !i < Array.length a do
    let n = a.(!i) in
    out := Array.sub a (!i + 1) n :: !out;
    i := !i + 1 + n
  done;
  Array.of_list (List.rev !out)

(* GLR's extra actions, packed as groups [state; terminal; codes...] *)
let ty_extra (nterms : int) (s : string) : (int, int list) Hashtbl.t =
  let h = Hashtbl.create 64 in
  Array.iter (fun g -> Hashtbl.replace h ((g.(0) * nterms) + g.(1)) (Array.to_list (Array.sub g 2 (Array.length g - 2)))) (ty_groups s);
  h

(* ---------------------------------------------------------------------------
   end of polypact runtime
   --------------------------------------------------------------------------- *)
