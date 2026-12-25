(* ---------------- The parsing loop without checkpoints ----------------

   It comes after the actions, which it calls itself. The top of the stack is in the arguments: its state,
   value, location and depth, and what is below. So a production of one symbol that passes its value on, the
   most frequent kind in expressions, makes no new block. `tok` is the next token, or `ty_no_token`; after it
   come `toks` and those of the source. *)

(* (The function of Stdlib compares anything) *)
let[@inline] ty_max (a : int) (b : int) : int = if a > b then a else b

type ty_fast = { ft : ty_tables; fsrc : ty_source; fx : ty_cx }

//@fx
(* `read` is the terminal as which the token is read, or -1 if that is not decided *)
let rec ty_loop (c : ty_fast) (toks : token list) (tok : token) (read : int) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) : ty_fast_end =
  if state >= c.ft.reducing then ty_reduce c toks tok read state v l d below (ty_act_default c.ft.act_default state)
  else if tok.kind < 0 then begin
    match toks with
    | next :: toks -> ty_next c toks (ty_known c.ft next) state v l d below
    | [] -> ty_next c toks (c.fsrc ()) state v l d below
  end
  else ty_act c toks tok read state v l d below

and ty_next (c : ty_fast) (toks : token list) (next : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) =
  if next.kind = 1 then Fast_stopped else ty_act c toks next (-1) state v l d below

(* What the state does at the token *)
and ty_act (c : ty_fast) (toks : token list) (tok : token) (read : int) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) =
  let t = c.ft in
  if read < 0 then begin
    let at = ty_first_step t state tok.kind in
    if at = 0 then ty_act c toks tok tok.kind state v l d below
    else
      let n = ty_read_step t.steps at in
      if n = 0 then ty_reduce c toks tok read state v l d below (ty_read_step t.steps (at + 1))
      else
        match ty_pick t c.fx tok at n (ty_shiftable t { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below }) with
        | read -> ty_act c toks tok read state v l d below
        | exception Ty_error _ -> Fast_stopped
  end
  else
    let code = ty_folded_action t state read in
    if code >= 0 then ty_loop c toks ty_no_token (-1) code tok.value tok.loc 0 { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below }
    else if code = -1 then Fast_accepted v
    else if code = ty_none then Fast_stopped
    else ty_reduce c toks tok read state v l d below (-code - 2)

and ty_reduce (c : ty_fast) (toks : token list) (tok : token) (read : int) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) (prod : int) =
//@plain
//- (* An action raised an error *)
//- let ty_failed (c : ty_fast) (toks : token list) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) (prod : int) (m : string) (at : loc) : 'a ty_fast_end =
//-   let info = ty_error_of m at in
//-   let la = if tok.kind < 0 then None else Some tok in
//-   let env = ty_env_of c.ft { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } la c.fx in
//-   Fast_stopped (HandlingError { env; error = Some info; info; failed = c.ft.prod_of.(prod); consume = false }, None, { ty_list = toks; ty_more = c.fsrc })
//-
//- let ty_too_deep (c : ty_fast) (toks : token list) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) (prod : int) (loc : loc) =
//-   match ty_nested_too_deep c.ft.max_depth loc with _ -> assert false | exception Ty_error (m, at) -> ty_failed c toks tok state v l d below prod m at
//-
//- (* What happens rarely is in functions of its own, so that the others need no stack *)
//- let ty_lex_error (c : ty_fast) (toks : token list) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) : 'a ty_fast_end =
//-   Fast_stopped (InputNeeded (ty_env_of c.ft { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } None c.fx), Some tok, { ty_list = toks; ty_more = c.fsrc })
//-
//- let ty_no_action (c : ty_fast) (toks : token list) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) : 'a ty_fast_end =
//-   Fast_stopped (ty_decide (ty_env_of c.ft { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } (Some tok) c.fx), None, { ty_list = toks; ty_more = c.fsrc })
//-
//- let rec ty_loop (c : ty_fast) (toks : token list) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) : 'a ty_fast_end =
//-   if state >= c.ft.reducing && state < c.ft.states then ty_reduce c toks tok state v l d below (ty_act_default c.ft.act_default state)
//-   else if tok.kind >= 0 then ty_act c toks tok state v l d below
//-   else
//-     match toks with
//-     | next :: toks -> if next.kind <> 1 && ty_is_terminal c.ft next.kind then ty_act c toks next state v l d below else ty_read c toks (ty_known c.ft next) state v l d below
//-     | [] -> ty_more_input c state v l d below
//-
//- and ty_more_input (c : ty_fast) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) = ty_read c [] (c.fsrc ()) state v l d below
//-
//- and ty_read (c : ty_fast) (toks : token list) (next : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) = if next.kind = 1 then ty_lex_error c toks next state v l d below else ty_act c toks next state v l d below
//-
//- (* What the state does at the token *)
//- and ty_act (c : ty_fast) (toks : token list) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) =
//-   let code = ty_folded_action c.ft state tok.kind in
//-   if code >= 0 then ty_loop c toks ty_no_token code tok.value tok.loc 0 { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below }
//-   else if code = -1 then Fast_accepted v
//-   else if code = ty_none then ty_no_action c toks tok state v l d below
//-   else if -code - 2 >= ty_passing then ty_loop c toks tok (ty_goto_known c.ft below.ty_s (Array.unsafe_get c.ft.prod_lhs (-code - 2))) v l d below
//-   else ty_reduce c toks tok state v l d below (-code - 2)
//-
//- and ty_reduce (c : ty_fast) (toks : token list) (tok : token) (state : int) (v : Obj.t) (l : loc) (d : int) (below : ty_stack) (prod : int) =
//@end
  match prod with
(*@@ARMS@@*)
  | _ -> assert false

//@fx
(* Parse, and go on after errors, up to [max] of them (0: the default). [input] gives the tokens from the
   start.

   In the fast loop there is one version of the states of the handlers, the current one. To go on after an
   error takes those there were at every frame of the stack, so the parse starts again, with the loop that
   keeps them. (Actions and conversions are pure.) *)
let ty_run (t : ty_tables) (state : int) (input : unit -> ty_input) (max : int) (max_depth : int) (x : externs) (states : ty_states) : Obj.t option * syntax_error list =
  let t = ty_with_max_depth t max_depth in
  let toks = input () in
  match ty_loop { ft = t; fsrc = toks.ty_more; fx = { cx_externs = x; cx_states = states } } toks.ty_list ty_no_token (-1) state ty_unit no_loc 0 ty_no_stack with
  | Fast_accepted v -> (Some v, [])
  | Fast_stopped -> ty_go_on t (ty_start t state x states) (ty_source t (input ())) (if max > 0 then max else ty_max_errors)
//@plain
//- (* Parse, and go on after errors, up to [max] of them (0: the default) *)
//- let ty_run (t : ty_tables) (state : int) (input : ty_input) (max : int) (max_depth : int) (x : externs) : Obj.t option * syntax_error list =
//-   let t = ty_with_max_depth t max_depth in
//-   match ty_loop { ft = t; fsrc = input.ty_more; fx = x } input.ty_list ty_no_token state ty_unit no_loc 0 ty_no_stack with
//-   | Fast_accepted v -> (Some v, [])
//-   | Fast_stopped (cp, tok, rest) -> ty_go_on t (match tok with Some tok -> offer cp tok | None -> cp) (ty_source t rest) (if max > 0 then max else ty_max_errors)
//@end
