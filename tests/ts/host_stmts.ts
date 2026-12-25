// The other module of host.types
import type { Expr, Span } from "./host_ast.ts";

export type Sign = "+" | "-";

export type Stmt =
  | { readonly kind: "Let"; readonly name: string; readonly value: Expr; readonly loc: Span }
  | { readonly kind: "Eval"; readonly value: Expr; readonly loc: Span }
  | { readonly kind: "Block"; readonly body: readonly Stmt[]; readonly loc: Span };
