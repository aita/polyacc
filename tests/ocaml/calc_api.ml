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
       assert (e.value = None && e.diagnostics = [] && List.length e.errors = 1);
       assert ((List.hd e.errors).found = "\"*\"");
       assert (string_of_parse_error e = "1:5: expected an expression after `+`, found \"*\""));
  (* A parser goes on to find more errors, unless it is told not to *)
  let errors_of ?max_errors () = match parse_program ?max_errors "def f(= 1; 2 + $ )" with _ -> assert false | exception Parse_error e -> e in
  let all = errors_of () and one = errors_of ~max_errors:1 () in
  assert (List.length all.errors = 2 && List.length one.errors = 1 && List.length (errors_of ~max_errors:0 ()).errors = 2);
  assert (string_of_parse_error all = string_of_parse_error one ^ " (and 1 more error)");
  assert (string_of_parse_error { all with errors = all.errors @ all.errors } = string_of_parse_error one ^ " (and 3 more errors)");
  assert (Printexc.to_string (Parse_error one) = "Parse_error(" ^ string_of_parse_error one ^ ")");
  let reports = ref [] in
  assert (to_sexp_program (parse_program ~reports "1 + 2") = "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
  assert (!reports = []);
  (* OCaml's 63-bit int (the default): out of range beyond it *)
  assert (to_sexp_program (parse_program "4611686018427387903") = "{Program :defs [] :main (Num 4611686018427387903)}");
  match parse_program "4611686018427387904" with
  | _ -> assert false
  | exception Parse_error e -> assert ((List.hd e.errors).message = "parse_int: integer out of range '4611686018427387904'")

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
  (* EOF may be left out *)
  assert (to_sexp_program (parse_program_tokens [ make_token tok_num 7 z "7" ]) = "{Program :defs [] :main (Num 7)}");
  (match parse_program_tokens [] with
   | _ -> assert false
   | exception Parse_error e -> assert (string_of_parse_error e = "1:1: expected a program, found end of input"));
  (match parse_program_tokens [ make_token tok_plus () z "+"; make_token tok_num 7 z "7" ] with
   | _ -> assert false
   | exception Parse_error e -> assert (string_of_parse_error e = "1:1: expected a program, found \"+\""));
  (* A list of tokens, with EOF or without, gives the errors of the text, wherever the parser stops in it *)
  List.iter
    (fun text ->
      let errors f = match f () with _ -> [] | exception Parse_error e -> List.map string_of_syntax_error e.errors in
      let toks = tokenize text in
      let want = errors (fun () -> parse_program text) in
      assert (want <> []);
      assert (errors (fun () -> parse_program_tokens toks) = want);
      assert (errors (fun () -> parse_program_tokens (List.filter (fun (t : token) -> t.kind <> tok_eof) toks)) = want))
    [ "1 +"; "1 + $ 2 * ) 3"; "f(1, 99999999999999999999, 2"; "1 2\n3 4"; "(1 + 2" ];
  (* A token of an unknown kind is found when the parser comes to it *)
  refused "polypact: unknown token kind" (fun () -> parse_program_tokens (tokenize "1 +" |> List.map (fun (t : token) -> if t.kind = 0 then { t with kind = 1000 } else t)));
  (* The tables are indexed by the kinds, which must not go beyond them *)
  List.iter
    (fun kind ->
      let bad = make_token kind () z "?" in
      refused "polypact: unknown token kind" (fun () -> parse_program_tokens [ bad; make_token tok_eof () z "" ]);
      refused "offer: unknown token kind" (fun () -> offer (start_program ()) bad);
      match start_program () with InputNeeded env -> assert (not (env_acceptable env kind)) | _ -> assert false)
    [ -1; min_int; 1000; 100_000_000_000; max_int ]

(* An error deep in the input: the parser goes on from the stack that it has there *)
let deep () =
  let n = 100_000 in
  let nested = String.make n '(' ^ "1" ^ String.make n ')' in
  ignore (parse_program nested);
  match parse_program (String.make n '(' ^ "1 +") with
  | _ -> assert false
  | exception Parse_error e -> assert ((List.hd e.errors).loc.start.offset = n + 3 && e.value = None)

let () =
  typed_result ();
  errors ();
  checkpoints_are_persistent ();
  tokens_api ();
  deep ();
  print_endline "ok"
