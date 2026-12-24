# The tutorial in OCaml

The programs of the [tutorial](../tutorial.md), step by step, in OCaml. You need OCaml 4.14 or
later, and no other package.

Work in the directory where your `calc.polypact` is. To start somewhere in the middle, take the spec
from this directory: [`step5.polypact`](step5.polypact), say, is `calc.polypact` after step 5. The API
is described in the [reference](../reference/ocaml.md).

## Step 1

<!-- copy docs/tutorial/step1.polypact calc.polypact -->

```ocaml file=tokens.ml
let () =
  List.iter
    (fun (t : Calc.token) -> Printf.printf "%s %d %S\n" (Calc.string_of_loc t.loc) t.kind t.text)
    (Calc.tokenize "12 345")
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (4 states, 2 productions)
$ ocamlopt calc.ml tokens.ml -o tokens
$ ./tokens
1:1-1:3 2 "12"
1:4-1:7 2 "345"
1:7-1:7 0 ""
```

`kind` is a number. The module has a constant for each: `Calc.tok_num` is 2.

## Step 2

<!-- copy docs/tutorial/step2.polypact calc.polypact -->

`parse_program` raises `Parse_error` for an error in the input.

```ocaml file=calculate.ml
let () =
  match Calc.parse_program "1 + 2 * (3 - -4)" with
  | value -> Printf.printf "%d\n" value
  | exception Calc.Parse_error e -> print_endline (Calc.string_of_parse_error e)
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (20 states, 11 productions)
$ ocamlopt calc.ml calculate.ml -o calculate
$ ./calculate
15
```

`int` is `int` in OCaml, which has 63 bits. (With `--opt int=int64` it is `int64`.)

## Step 3

<!-- copy docs/tutorial/step3.polypact calc.polypact -->

A variant type such as `Expr` is a record of the location and the `kind`, which is an ordinary
variant.

```ocaml file=evaluate.ml
open Calc

let rec evaluate (e : expr) =
  match e.kind with
  | Num n -> n
  | Neg a -> -evaluate a
  | Bin { op; lhs; rhs } -> (
      let a = evaluate lhs and b = evaluate rhs in
      match op with Add -> a + b | Sub -> a - b | Mul -> a * b | Div -> a / b)

let () =
  let tree = parse_program "1 + 2 * 3" in
  print_endline (to_sexp_program tree);
  Printf.printf "%d\n" (evaluate tree)
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (20 states, 11 productions)
$ ocamlopt calc.ml evaluate.ml -o evaluate
$ ./evaluate
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
7
```

## Step 4

The types have not changed, so the program of step 3 works with the new parser as it is.

## Step 5

<!-- copy docs/tutorial/step5.polypact calc.polypact -->

The location is the field `loc`, next to `kind`.

```ocaml file=interpret.ml
open Calc

exception Calc_error of loc * string

let rec evaluate names (e : expr) =
  match e.kind with
  | Num n -> n
  | Var x -> (
      match List.assoc_opt x names with
      | Some value -> value
      | None -> raise (Calc_error (e.loc, x ^ " is not defined")))
  | Neg a -> -evaluate names a
  | Bin { op; lhs; rhs } -> (
      let a = evaluate names lhs in
      let b = evaluate names rhs in
      match op with
      | Add -> a + b
      | Sub -> a - b
      | Mul -> a * b
      | Div -> if b = 0 then raise (Calc_error (e.loc, "division by zero")) else a / b)

let run names (s : stmt) =
  match s.kind with
  | Let (x, e) -> (x, evaluate names e) :: names
  | Print e ->
      Printf.printf "%d\n" (evaluate names e);
      names

let () =
  let text = In_channel.with_open_bin Sys.argv.(1) In_channel.input_all in
  match List.fold_left run [] (parse_program text) with
  | _ -> ()
  | exception Calc_error (loc, message) -> Printf.printf "%s: %s\n" (string_of_pos loc.start) message
```

With `area.calc` from the tutorial:

```calc file=area.calc
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
print height / (width - 4);
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (29 states, 15 productions)
$ ocamlopt calc.ml interpret.ml -o interpret
$ ./interpret area.calc
52
4:7: division by zero
```

## Step 6

<!-- copy docs/tutorial/step6.polypact calc.polypact -->

```ocaml file=errors.ml
let () =
  match Calc.parse_program "let x = ;" with
  | _ -> ()
  | exception Calc.Parse_error error ->
      print_endline (Calc.string_of_parse_error error);
      let e = List.hd error.errors in
      Printf.printf "%d %d\n" e.loc.start.line e.loc.start.col;
      print_endline e.message;
      print_endline ("found: " ^ e.found);
      print_endline ("expected: " ^ String.concat ", " e.expected)
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (29 states, 15 productions)
$ ocamlopt calc.ml errors.ml -o errors
$ ./errors
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM, NAME, "-", "("
```

## Step 7

<!-- copy docs/tutorial/step7.polypact calc.polypact -->

```ocaml file=recover.ml
let () =
  let name = Sys.argv.(1) in
  let text = In_channel.with_open_bin name In_channel.input_all in
  let program =
    match Calc.parse_program text with
    | program -> Some program
    | exception Calc.Parse_error e ->
        List.iter (fun e -> Printf.printf "%s:%s\n" name (Calc.string_of_syntax_error e)) e.errors;
        Option.map (fun (`Program program) -> program) e.value
  in
  Option.iter (fun program -> Printf.printf "%d statements\n" (List.length program)) program
```

The `value` of a `Parse_error` is the value beside the errors, if there is one. Its tag is the name of
the start rule.

With `wrong.calc` from the tutorial:

```calc file=wrong.calc
let a = 2
let b = a * ;
print (a + b;
print b;
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (31 states, 17 productions)
$ ocamlopt calc.ml recover.ml -o recover
$ ./recover wrong.calc
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

## Step 8

<!-- copy docs/tutorial/step8.polypact calc.polypact -->

In a spec with diagnostics, the parse functions have an optional argument for the levels. All reports
are added to the list `~reports`, those of a program without errors too.

```ocaml file=diagnose.ml
open Calc

let source = "let a = 2; print a + b; print a / 0;"

let () =
  let reports = ref [] in
  (match parse_program ~reports source with
  | _ -> ()
  | exception Parse_error e -> print_endline (string_of_parse_error e));
  List.iter
    (fun (r : diagnostic report) ->
      Printf.printf "%s: %s: %s\n" (string_of_pos r.loc.start) (Level.name r.level) r.message;
      match r.diagnostic with
      | Some { kind = UndefinedName name; _ } -> print_endline ("  the name is " ^ name)
      | _ -> ())
    !reports;
  let levels = { undefined_name = Some Level.Warning; division_by_zero = Some Level.None } in
  let reports = ref [] in
  let program = parse_program ~levels ~reports source in
  Printf.printf "%d statements, %d report\n" (List.length program) (List.length !reports)
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (31 states, 17 productions)
$ ocamlopt calc.ml diagnose.ml -o diagnose
$ ./diagnose
1:22: `b` is not defined
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
3 statements, 1 report
```

## Step 9

<!-- copy docs/tutorial/step9.polypact calc.polypact -->

```ocaml file=features.ml
let () =
  let features = { Calc.power = true; comments = `Slashes } in
  let program = Calc.parse_program ~features "print 2 ** 10;  // 1024" in
  print_endline (Calc.to_sexp_program program)
```

```console
$ polypact build calc.polypact --target ocaml
wrote ./calc.ml (64 states in 2 tables, 18 productions)
$ ocamlopt calc.ml features.ml -o features
$ ./features
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```
