// TypeScript API tests against the generated calc module (type-checked with tsc, run with Node).
import * as m from "./calc.ts";

function check(cond: boolean, what: string): void {
  if (!cond) throw new Error("failed: " + what);
}

function eq<T>(got: T, want: T, what: string): void {
  if (got !== want) throw new Error(`${what}: got ${String(got)}, want ${String(want)}`);
}

// Typed results: discriminated unions and readonly records
{
  const p = m.parseProgram("def f(x) = x * 2; f(1 + 2)");
  eq(p.defs.length, 1, "defs");
  const d = p.defs[0]!;
  eq(d.name, "f", "name");
  eq(d.params.join(","), "x", "params");
  eq(d.loc.toString(), "1:1-1:18", "def loc");
  const main: m.Expr = p.main;
  if (main.tag !== "Call") throw new Error("not a call: " + m.toSexp(main));
  eq(main.fn, "f", "fn");
  const arg = main.args[0]!;
  if (arg.tag !== "Binop") throw new Error("not a binop");
  eq<m.Binop>(arg.op, "Add", "op");
  eq(arg.loc.toString(), "1:21-1:26", "arg loc");
  // Constructors build values; toSexp leaves locations out
  eq(m.toSexp(m.Binop_("Add", m.Num(1n), m.Num(2n))), m.toSexp(m.parseProgram(" 1 + 2").main), "constructors");
  eq(m.toSexpProgram(p), m.toSexp(p), "toSexp");
}

// Errors
{
  try {
    m.parseProgram("1 + * 2");
    throw new Error("no error");
  } catch (e) {
    if (!(e instanceof m.ParseError)) throw e;
    const [first] = e.errors;
    eq(first!.found, '"*"', "found");
    check(e.errors.length === 1 && e.diagnostics.length === 0 && e.value === undefined, "one error, no value");
    eq(e.message, '1:5: expected an expression after `+`, found "*"', "message");
    eq(first!.loc.start.offset, 4, "offset");
    // As a string, and else a plain object
    eq(`${first}`, e.message, "an error as a string");
    eq(String({ ...first }), "[object Object]", "a copy is plain");
    eq(Object.keys(first!).join(), "tag,loc,message,expected,found", "fields of an error");
    check(!JSON.stringify(first).includes("toString") && !e.hasValue, "JSON, no value");
    check(new m.ParseError([first!], [], 1n).hasValue && !new m.ParseError([first!]).hasValue, "hasValue");
  }
  // A parser goes on to find more errors, unless it is told not to
  const errorOf = (options?: m.ParseOptions): m.ParseError => {
    try {
      m.parseProgram("def f(= 1; 2 + $ )", options);
    } catch (e) {
      if (e instanceof m.ParseError) return e;
    }
    throw new Error("no ParseError");
  };
  const all = errorOf();
  const one = errorOf({ maxErrors: 1 });
  check(all.errors.length === 2 && one.errors.length === 1, "maxErrors");
  eq(errorOf({ maxErrors: 0 }).errors.length, 2, "maxErrors: the default");
  eq(all.message, one.message + " (and 1 more error)", "how many more");
  eq(new m.ParseError([...all.errors, ...all.errors]).message, one.message + " (and 3 more errors)", "how many more");
  const reports: m.Report[] = [];
  eq(m.toSexpProgram(m.parseProgram("1 + 2", { reports })), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}", "sexp");
  eq(reports.length, 0, "no reports");
  // int is a bigint: exact 64-bit values
  eq(m.toSexp(m.parseProgram("9223372036854775807").main), "(Num 9223372036854775807)", "int64");
}

// Tokens from another lexer
{
  const toks = m.tokenize("1 + 2");
  eq(toks.map((t) => t.kind).join(","), [m.TokenKind.NUM, m.TokenKind.PLUS, m.TokenKind.NUM, m.TokenKind.EOF].join(","), "kinds");
  eq(toks[0]!.value, 1n, "token value");
  eq(m.toSexpProgram(m.parseProgramTokens(toks, { maxErrors: 1 })), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}", "tokens");
  // Without EOF
  const sexp = (tokens: Iterable<m.Token>): string => {
    try {
      return m.toSexpProgram(m.parseProgramTokens(tokens));
    } catch (e) {
      return `${e instanceof m.ParseError} ${(e as Error).message}`;
    }
  };
  const whole = "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}";
  const cut = (text: string): m.Token[] => m.tokenize(text).slice(0, -1);
  eq(sexp(cut("1 + 2")), whole, "no EOF");
  eq(sexp(new Set(cut("1 + 2"))), whole, "no EOF in an iterator");
  eq(sexp(cut("+ 2")), 'true 1:1: expected a program, found "+"', "no EOF after an error");
  eq(sexp(cut("1 +")), "true 1:4: expected an expression after `+`, found end of input", "EOF where the tokens end");
  eq(sexp([]), "true 1:1: expected a program, found end of input", "no tokens");
  // An iterator is consumed lazily
  function* gen(): Generator<m.Token> {
    yield* m.tokenize("3 * 4");
  }
  eq(m.toSexp(m.parseProgramTokens(gen()).main), "(Binop :op Mul :lhs (Num 3) :rhs (Num 4))", "generator");
}

// Checkpoints are persistent
function drive(cp: m.Checkpoint<m.Program>, src: string): m.Checkpoint<m.Program> {
  const toks = m.tokenize(src)[Symbol.iterator]();
  for (;;) {
    switch (cp.kind) {
      case "InputNeeded":
        cp = cp.offer(toks.next().value!);
        break;
      case "Accepted":
      case "Rejected":
        return cp;
      default:
        cp = cp.resume();
    }
  }
}

{
  let cp: m.Checkpoint<m.Program> = m.startProgram();
  for (const tok of m.tokenize("1")) {
    if (tok.kind === m.TokenKind.EOF) break;
    if (cp.kind !== "InputNeeded") throw new Error("not InputNeeded");
    cp = cp.offer(tok);
    while (cp.kind === "Shifting" || cp.kind === "AboutToReduce") cp = cp.resume();
  }
  const saved = cp;
  const a = drive(saved, "* 3");
  if (a.kind !== "Accepted") throw new Error(a.kind);
  eq(m.toSexpProgram(a.value), "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}", "branch 1");
  const b = drive(saved, "- 4");
  if (b.kind !== "Accepted") throw new Error(b.kind);
  eq(m.toSexpProgram(b.value), "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}", "branch 2");
  const c = drive(saved, ")");
  if (c.kind !== "Rejected") throw new Error(c.kind);
  eq(c.error.errors[0]!.found, '")"', "rejected");
  if (saved.kind !== "InputNeeded") throw new Error(saved.kind);
  const env = saved.env;
  eq(env.expectedTokens()[0], "end of input", "expected");
  check(env.acceptable(m.TokenKind.PLUS) && !env.acceptable(m.TokenKind.NUM), "acceptable");
  const top = env.top()!;
  // The action that makes an expr of the number has run: it needs no next token
  eq(top.symbol, "expr", "top symbol");
  eq(m.toSexp(top.value), "(Num 1)", "top value");
  eq(env.items().length, 5, "items");
  eq(String(env.items()[0]), "program -> list(def) expr .", "item");
  eq(env.pop()!.top()!.symbol, "list(def)", "pop");
  eq(m.startProgram().env.top(), null, "empty stack");
}

process.stdout.write("ok\n");
