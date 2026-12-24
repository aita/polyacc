(* Built with the ints.ml generated from tests/ocaml/ints.polypact; tests/cross.rs (ocaml_ints) compares
   the output with ints.int.expected (default) or ints.int64.expected (--opt int=int64) *)
open Ints


let run src =
  match parse_main src with
  | v -> Printf.printf "%s -> %s\n" src (to_sexp_main v)
  | exception Parse_error e -> Printf.printf "%s -> error %s\n" src (List.hd e.errors).message

let () =
  List.iter run
    [
      (* parse_int at the edges of 63 bits *)
      "4611686018427387903 + 0";
      "4611686018427387904 + 0";
      "9223372036854775807 + 0";
      (* + - * << neg / at the edges *)
      "4611686018427387903 + 1";
      "2305843009213693952 + 2305843009213693951";
      "4611686018427387903 - 1";
      "4611686018427387903 - 0";
      "2147483648 * 2147483648";
      "3037000499 * 3037000499";
      "2147483648 * 1073741824";
      "- 2147483648 * 2147483648";
      "- 4611686018427387903 * 1";
      "1 << 62";
      "1 << 61";
      "- 1 << 62";
      "- 1 << 63";
      "0 << 63";
      "3 << 61";
      "4611686018427387903 / 1";
      "4611686018427387903 / - 1";
      "9223372036854775807 / - 1";
      "1 >> 63";
      "5 & 255";
      "neg 4611686018427387903";
      "neg 4611686018427387902";
      "big";
      "len 7";
      "len 8";
      "1 / 0";
      "1 << 64";
      "unused 4611686018427387903";
    ]
