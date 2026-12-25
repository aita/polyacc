# OCaml

`polypact build notes.polypact --target ocaml` writes one module, `notes.ml`. It needs OCaml 4.14 or
later and only the standard library.
`--opt module=<name>` gives the module another name ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in OCaml. The
[tutorial](../tutorial/ocaml.md) has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```ocaml file=main.ml
open Notes

let unquote text =
  match String.sub text 1 (String.length text - 2) with
  | "" -> raise (Action_error "empty text")
  | inner -> inner

let externs = { unquote }

let input =
  {|note "milk" ! due 12/24 "whole" link "https://example.org" as "shop";
note "rest" line;|}

let print_part (p : part) =
  match p.kind with
  | Text s -> Printf.printf "  text: %s\n" s
  | Link { url; label } -> Printf.printf "  link: %s %s\n" url (Option.value label ~default:"")
  | Line -> print_endline "  line"

let print_note (n : note) =
  Printf.printf "%s %s%s\n" (string_of_pos n.loc.start) n.title (if n.priority = High then " (high)" else "");
  Option.iter (fun (month, day) -> Printf.printf "  due %d/%d\n" month day) n.due;
  List.iter print_part n.body

let () =
  List.iter print_note (parse_notes ~externs input);
  match parse_notes ~externs {|note "";|} with
  | _ -> ()
  | exception Parse_error e -> print_endline (string_of_parse_error e)
```

```console
$ polypact build notes.polypact --target ocaml
wrote ./notes.ml (28 states, 20 productions)
$ ocamlopt notes.ml main.ml -o main
$ ./main
1:1 milk (high)
  due 12/24
  text: whole
  link: https://example.org shop
2:1 rest
  line
1:6: empty text
```

## Functions

For a start rule `notes`. `~externs` is there only if the spec has [externs](#externs).

| Function | Result |
|---|---|
| `parse_notes ?max_errors ?max_depth ?features ?levels ?glr_limit ?states ?reports ~externs text` | The value. Raises `Parse_error e` |
| `parse_notes_tokens ... tokens` | The same from a `token list`, which may leave out EOF at the end; an unknown `kind` is an `Invalid_argument` |
| `check_notes ?levels ~externs value` | A `report list`. Only with `#[check]` |
| `start_notes ?features ?states ~externs ()` | A `checkpoint` |
| `tokenize ?features ?skipped ~externs text` | A `token list` |
| `to_sexp_notes value`, `sexp_part value`, ... | The [S-expression](cli.md#polypact-run), for each start rule and each type |
| `initial_states ~externs ()`, `to_sexp_state_scopes value`, ... | The states of the [handlers](effects.md) at the start, and the S-expression of each. Only if the spec has some |

The optional arguments of the parse functions are

- `max_errors`: stop at this many syntax errors. The default is 100. With 1, the parser does nothing to
  go on after an error,
- `max_depth`: how deep values may be [nested](api.md#the-limit-of-nesting). The default is 1000,
- `features` and `levels`, only if the spec has [features or diagnostics](api.md#features-and-levels),
- `glr_limit`, only with `#[glr]`: how much work the parse of an ambiguous input may take, in reductions
  for each token. The default is 200,
- `states`, only if the spec has [handlers](effects.md): their states at the start,
- `reports`: a `report list ref` to which the reports of the `#[check]` function are added, also if
  there is no error.

The types:

- The argument of `Parse_error` is a `parse_error`, a record. `errors` is the list of the syntax errors
  and `diagnostics` the list of the reports. `value` is the value beside the errors, an `option`. Its
  tag tells the start rule: `` Some (`Notes notes) ``. `string_of_parse_error e` gives `1:5: message` for
  the first error, and then ` (and 2 more errors)` if there are more.
- A syntax error is a record with the fields `loc`, `message`, `expected` and `found`.
  `string_of_syntax_error e` gives `1:5: message`.
- `report` has the fields `level` (`Level.Warning` or `Level.Error`), `diagnostic` (an `option`),
  `message` and `loc`.
- `features` is a record with a `bool` or a polymorphic variant for each feature:
  `` { default_features with std = `C17 } ``. `levels` has a `Level.t option` for each diagnostic:
  `{ default_levels with unknown_name = Some Level.None }`.
  `levels_set "unknown-name" Level.None levels` takes a name or code, and gives an `option`.
  `diagnostics` lists the diagnostics, and `diagnostic_info d` gives the code and name of one.
- `states` is a record with the state of each handler: `{ (initial_states ()) with scopes }`. In the
  [checkpoint API](api.md#the-checkpoint-api), `env_states env` gives those at a step, and `Accepted`
  has those at the end as its third argument. If an initial state can raise an error, `initial_states`
  gives a `result`.
- `token` has the fields `kind`, `value`, `loc` and `text`. `make_token kind value loc text` makes
  one. The kinds are `tok_eof`, `tok_string` and so on.

## Types

| Pact | OCaml |
|---|---|
| `int` | `int`, or `int64` ([see below](#integers)) |
| `float`, `bool`, `string` | `float`, `bool`, `string` (UTF-8) |
| `List<T>`, `Option<T>` | `t list`, `t option` |
| `(A, B)`, `()` | `a * b`, `unit` |
| `Map<K, V>` | `(k, v) Pmap.t`, with `Pmap.find_opt k m`, `Pmap.add k v m`, `Pmap.remove k m` and `Pmap.bindings m` |
| an enumeration | a variant: `High` |
| a variant type | a record `part` with the fields `kind`, a variant `part_kind`, and `loc` |
| a record | a record |
| `loc` | `{ start; end_ }`, of two `{ offset; line; col }` |

- Names of types are in small letters. Constructors keep theirs, and named fields become inline
  records: `Link { url; label }`.
- To make a value yourself: `{ kind = Text "a"; loc = no_loc }`.
- OCaml's `=` compares the locations too.
- A name that is a keyword or taken gets a `_` at the end.

## Externs

`externs` is a record with a function for each `extern`. A function raises `Action_error message` to
report an error of the input.

## Checkpoints

`checkpoint` is a variant: `InputNeeded env`, `Shifting (before, after)`,
`AboutToReduce (env, production)`, `HandlingError h`, `Accepted (value, errors)` and
`Rejected (error, errors)`. `offer cp token` and `resume cp` give the next one. The functions for
`env` are `env_state`, `env_lookahead`, `env_errors`, `env_expected_tokens`, `env_acceptable`,
`env_stack`, `env_top`, `env_pop`, `env_items` and `env_production`.

```ocaml file=complete.ml
open Notes

let externs = { unquote = (fun text -> String.sub text 1 (String.length text - 2)) }

let rec settle = function (Shifting _ | AboutToReduce _) as cp -> settle (resume cp) | cp -> cp

let expected text =
  let step cp (t : token) =
    match cp with InputNeeded _ when t.kind <> tok_eof -> settle (offer cp t) | _ -> cp
  in
  match List.fold_left step (start_notes ~externs ()) (tokenize ~externs text) with
  | InputNeeded env -> env_expected_tokens env
  | _ -> []

let () =
  print_endline (String.concat " " (expected {|note "milk" due 12|}));
  print_endline (String.concat " " (expected {|note "milk" link "url"|}))
```

```console
$ ocamlopt notes.ml complete.ml -o complete
$ ./complete
"/"
STRING "link" "as" "line" ";"
```

## Integers

OCaml's `int` has 63 bits, one less than Pact's. The parser never gives a wrong number for that
reason: where a result does not fit, there is an error (`integer overflow`, or
`parse_int: integer out of range`). If you need all 64 bits, `--opt int=int64` makes `int64` of
Pact's `int`:

```pact file=numbers.polypact
grammar Numbers

token NUM(int) = /[0-9]+/ -> parse_int($text)

start number

rule number = | n=NUM -> n
```

```ocaml file=big.ml
let () = Printf.printf "%Ld\n" (Numbers.parse_number "9223372036854775807")
```

```console
$ polypact build numbers.polypact --target ocaml --opt int=int64
wrote ./numbers.ml (4 states, 2 productions)
$ ocamlopt numbers.ml big.ml -o big
$ ./big
9223372036854775807
```
