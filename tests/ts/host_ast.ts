// Types written by hand, for host.types
import type { Sign } from "./host_stmts.ts";

export interface Span {
  line: number;
  col: number;
  endLine: number;
  endCol: number;
}

export type Lit = { type: "int"; value: bigint } | { type: "str"; value: string } | { type: "null" };

interface Base {
  readonly span: Span;
}

export interface NameExpr extends Base {
  readonly type: "name-expr";
  readonly id: string;
}

export type Expr =
  | (Base & { type: "const"; value: Lit })
  | NameExpr
  | (Base & { type: "binary"; op: Sign; lhs: Expr; rhs: Expr })
  | (Base & { type: "call"; callee: Expr; args: Arg[] });

export interface Arg {
  name: string | null;
  value: Expr;
  where: Span;
}
