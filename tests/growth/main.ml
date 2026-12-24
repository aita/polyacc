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
  (* All errors, however many *)
  let max_errors = max_int in
  (match f.(1) with
  | "items" ->
      let value, errors =
        match Growth.parse_items ~max_errors ~max_depth:max_int s with
        | v -> (Some v, [])
        | exception Growth.Parse_error e -> ((match e.value with Some (`Items v) -> Some v | _ -> None), e.errors)
      in
      if f.(2) = "1" then begin
        List.iter (fun e -> ignore (Growth.string_of_syntax_error e)) errors;
        match value with Some v -> ignore (Growth.to_sexp_items v) | None -> ()
      end
  | start -> (
      try
        match start with
        | "names" -> ignore (Growth.parse_names ~max_errors ~max_depth:max_int s)
        | "ints" -> ignore (Growth.parse_ints ~max_errors ~max_depth:max_int s)
        | "turned" -> ignore (Growth.parse_turned ~max_errors ~max_depth:max_int s)
        | _ -> ignore (Growth.parse_letters ~max_errors ~max_depth:max_int s)
      with Growth.Parse_error _ -> ()));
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
