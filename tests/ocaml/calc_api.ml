(* OCaml API tests against the generated calc module (built with ocamlopt by tests/cross.rs). *)
open Calc

let typed_result () =
  let p = parse_program "def f(x) = x * 2; f(1 + 2)" in
  let d = List.hd p.defs in
  assert (List.length p.defs = 1 && d.name = "f" && d.params = [ "x" ]);
  assert (string_of_loc d.loc = "1:1-1:18");
  match p.main.kind with
  | Call { fn; args = [ a ] } -> (
      assert (fn = "f");
      assert (string_of_loc a.loc = "1:21-1:26");
      match a.kind with Binop { op = Add; _ } -> () | _ -> assert false)
  | _ -> assert false

let errors () =
  (match parse_program "1 + * 2" with
   | _ -> assert false
   | exception Parse_error e ->
       assert (e.found = "\"*\"");
       assert (string_of_syntax_error e = "1:5: expected an expression after `+`, found \"*\""));
  let r = try_parse_program "1 + * 2" in
  assert ((not r.accepted) && (not (ok r)) && r.value = None && List.length r.errors = 1);
  let r = try_parse_program "1 + 2" in
  assert (ok r);
  assert (to_sexp_program (Option.get r.value) = "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
  (* OCaml's 63-bit int (the default): out of range beyond it *)
  assert (to_sexp_program (parse_program "4611686018427387903") = "{Program :defs [] :main (Num 4611686018427387903)}");
  match parse_program "4611686018427387904" with
  | _ -> assert false
  | exception Parse_error e -> assert (e.message = "parse_int: integer out of range '4611686018427387904'")

let drive cp src =
  let toks = ref (tokenize src) in
  let rec go cp =
    match cp with
    | InputNeeded _ ->
        let t = List.hd !toks in
        toks := List.tl !toks;
        go (offer cp t)
    | Accepted _ | Rejected _ -> cp
    | _ -> go (resume cp)
  in
  go cp

let checkpoints_are_persistent () =
  let cp = ref (start_program ()) in
  List.iter
    (fun (t : token) ->
      if t.kind <> tok_eof then begin
        cp := offer !cp t;
        while (match !cp with Shifting _ | AboutToReduce _ -> true | _ -> false) do
          cp := resume !cp
        done
      end)
    (tokenize "1");
  let saved = !cp in
  (match drive saved "* 3" with
   | Accepted (p, []) -> assert (to_sexp_program p = "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}")
   | _ -> assert false);
  (match drive saved "- 4" with
   | Accepted (p, _) -> assert (to_sexp_program p = "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}")
   | _ -> assert false);
  (match drive saved ")" with Rejected (e, _) -> assert (e.found = "\")\"") | _ -> assert false);
  match saved with
  | InputNeeded env -> (
      assert (List.hd (env_expected_tokens env) = "end of input");
      assert (env_acceptable env tok_plus && not (env_acceptable env tok_num));
      (* The action that makes an expr of the number has run: it needs no next token *)
      (match env_top env with
       | Some top -> assert (top.symbol = "expr" && (Obj.obj top.value : expr).kind = Num 1)
       | None -> assert false);
      assert (List.length (env_items env) = 5 && string_of_item (List.hd (env_items env)) = "program -> list(def) expr .");
      (match env_pop env with
       | Some e -> (match env_top e with Some t -> assert (t.symbol = "list(def)") | None -> assert false)
       | None -> assert false);
      match start_program () with InputNeeded e0 -> assert (env_top e0 = None) | _ -> assert false)
  | _ -> assert false

let tokens_api () =
  let toks = tokenize "1 + 2" in
  let p = parse_program_tokens toks in
  assert (to_sexp_program p = "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
  let z = { start = start_pos; end_ = start_pos } in
  let p = parse_program_tokens [ make_token tok_num 7 z "7"; make_token tok_eof () z "" ] in
  assert (to_sexp_program p = "{Program :defs [] :main (Num 7)}");
  let refused message f = match f () with _ -> assert false | exception Invalid_argument m -> assert (m = message) in
  let end_ = "polypact: token sequence must end with EOF" in
  refused end_ (fun () -> parse_program_tokens []);
  refused end_ (fun () -> try_parse_program_tokens [ make_token tok_num 7 z "7" ]);
  (* The tables are indexed by the kinds, which must not go beyond them *)
  List.iter
    (fun kind ->
      let bad = make_token kind () z "?" in
      refused "polypact: unknown token kind" (fun () -> parse_program_tokens [ bad; make_token tok_eof () z "" ]);
      refused "polypact: unknown token kind" (fun () -> try_parse_program_tokens [ bad; make_token tok_eof () z "" ]);
      refused "offer: unknown token kind" (fun () -> offer (start_program ()) bad);
      match start_program () with InputNeeded env -> assert (not (env_acceptable env kind)) | _ -> assert false)
    [ -1; min_int; 1000; 100_000_000_000; max_int ]

(* An error deep in the input: the parser goes on from the stack that it has there *)
let deep () =
  let n = 100_000 in
  let nested = String.make n '(' ^ "1" ^ String.make n ')' in
  ignore (parse_program nested);
  let env = ref 0 in
  let r = try_parse_program (String.make n '(' ^ "1 +") in
  List.iter (fun (e : syntax_error) -> env := e.loc.start.offset) r.errors;
  assert (!env = n + 3 && not r.accepted)

let () =
  typed_result ();
  errors ();
  checkpoints_are_persistent ();
  tokens_api ();
  deep ();
  print_endline "ok"
