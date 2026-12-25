(* Types written by hand, for host.types *)
type loc = { line : int; col : int; end_line : int; end_col : int }

module rec Stmts : sig
  type sign = Plus | Minus
  type stmt = { desc : desc; loc : loc }
  and desc = Let of string * Exprs.expr | Eval of Exprs.expr | Block of stmt list
end = Stmts

and Exprs : sig
  type constant = Int of int | String of string | Null
  type expr = { desc : desc; loc : loc }

  (* In another order than in the spec *)
  and desc =
    | Ident of string
    | Call of expr * arg list
    | Binary of { lhs : expr; op : Stmts.sign; rhs : expr }
    | Const of constant

  and arg = { value : expr; name : string option; where : loc }
end = Exprs

include Exprs
