let text f n =
  let b = Buffer.create 4096 in
  for k = 0 to 4 do
    for i = 0 to (if k mod 2 = 1 then n else 1) - 1 do
      String.iter
        (function '@' -> Buffer.add_string b (string_of_int i) | '~' -> Buffer.add_char b '\n' | c -> Buffer.add_char b c)
        f.(4 + k)
    done
  done;
  Buffer.contents b

let cost f n =
  let s = text f n in
  let t = Sys.time () in
  (match f.(1) with
  | "items" ->
      let r = Growth.try_parse_items s in
      if f.(2) = "1" then begin
        List.iter (fun e -> ignore (Growth.string_of_syntax_error e)) r.errors;
        match r.value with Some v -> ignore (Growth.to_sexp_items v) | None -> ()
      end
  | "names" -> ignore (Growth.try_parse_names s)
  | "ints" -> ignore (Growth.try_parse_ints s)
  | "turned" -> ignore (Growth.try_parse_turned s)
  | _ -> ignore (Growth.try_parse_letters s));
  Sys.time () -. t

let () =
  let ic = open_in_bin Sys.argv.(1) in
  try
    while true do
      let f = Array.of_list (String.split_on_char '\t' (input_line ic)) in
      let n = ref (int_of_string f.(9)) in
      let one = ref (cost f !n) in
      while !one < 0.005 && !n < int_of_string f.(3) do
        n := 2 * !n;
        one := cost f !n
      done;
      Printf.printf "%s\t%d\t%f\t%f\n%!" f.(0) !n !one (cost f (8 * !n))
    done
  with End_of_file -> ()
