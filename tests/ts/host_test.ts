// The parser of tests/ocaml/host.polypact with host.types: the output is that of host_test.ml
import { ParseError, parseStmts, toSexpStmts } from "./host.ts";
import type { Arg, Expr, Lit, Span } from "./host_ast.ts";
import type { Stmt } from "./host_stmts.ts";

declare const console: { log(s: string): void };

const loc = (s: Span): string => `${s.line}:${s.col}-${s.endLine}:${s.endCol}`;

function lit(l: Lit): string {
  switch (l.type) {
    case "int":
      return l.value.toString();
    case "str":
      return `"${l.value}"`;
    case "null":
      return "null";
  }
}

function bare(e: Expr): string {
  switch (e.type) {
    case "const":
      return lit(e.value);
    case "name-expr":
      return e.id;
    case "binary":
      return `(${expr(e.lhs)} ${e.op} ${expr(e.rhs)})`;
    case "call":
      return `${expr(e.callee)}(${e.args.map(arg).join(", ")})`;
  }
}

const expr = (e: Expr): string => `${bare(e)}@${loc(e.span)}`;

const arg = (a: Arg): string => `${a.name ?? "_"}=${expr(a.value)} in ${loc(a.where)}`;

function stmt(s: Stmt): string {
  const at = `@${loc(s.loc)}`;
  switch (s.kind) {
    case "Let":
      return `let ${s.name} = ${expr(s.value)}${at}`;
    case "Eval":
      return expr(s.value) + at;
    case "Block":
      return `{${s.body.map(stmt).join("; ")}}${at}`;
  }
}

const externs = { known: (name: string, e: Expr): boolean => name === "old" || (e.type === "const" && e.value.type === "null") };
for (const text of ['let x = 1 + 2 - y;\n{ f(1, a = "s")(null); }', "let old =\n  0 + f(a = 1);", "1 ! 2; a ! b = 3;", "let x = null; 1 +;"]) {
  try {
    const ss = parseStmts(text, externs);
    ss.forEach((s) => console.log(stmt(s)));
    console.log(toSexpStmts(ss));
  } catch (e) {
    if (!(e instanceof ParseError)) throw e;
    e.errors.forEach((x) => console.log(`${x.loc.start.line}:${x.loc.start.col}: ${x.message}`));
  }
}
