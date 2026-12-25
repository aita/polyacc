(* With the host.ml of host.polypact and host.types, by tests/cross.rs (ocaml_host_types) *)
open Host_ast

let loc (l : loc) = Printf.sprintf "%d:%d-%d:%d" l.line l.col l.end_line l.end_col

let rec expr (e : expr) =
  let s =
    match e.desc with
    | Const (Int n) -> string_of_int n
    | Const (String s) -> Printf.sprintf "%S" s
    | Const Null -> "null"
    | Ident n -> n
    | Binary { op; lhs; rhs } -> Printf.sprintf "(%s %s %s)" (expr lhs) (match op with Stmts.Plus -> "+" | Minus -> "-") (expr rhs)
    | Call (f, args) -> Printf.sprintf "%s(%s)" (expr f) (String.concat ", " (List.map arg args))
  in
  s ^ "@" ^ loc e.loc

and arg (a : arg) = Printf.sprintf "%s=%s in %s" (Option.value a.name ~default:"_") (expr a.value) (loc a.where)

let rec stmt (s : Stmts.stmt) =
  let t = match s.desc with Let (n, e) -> "let " ^ n ^ " = " ^ expr e | Eval e -> expr e | Block ss -> "{" ^ String.concat "; " (List.map stmt ss) ^ "}" in
  t ^ "@" ^ loc s.loc

let externs = { Host.known = (fun n (e : expr) -> n = "old" || e.desc = Const Null) }

let () =
  List.iter
    (fun text ->
      match Host.parse_stmts ~externs text with
      | ss ->
          List.iter (fun s -> print_endline (stmt s)) ss;
          print_endline (Host.to_sexp_stmts ss)
      | exception Host.Parse_error e -> List.iter (fun e -> print_endline (Host.string_of_syntax_error e)) e.errors)
    [ "let x = 1 + 2 - y;\n{ f(1, a = \"s\")(null); }"; "let old =\n  0 + f(a = 1);"; "1 ! 2; a ! b = 3;"; "let x = null; 1 +;" ]
