# The tutorial in TypeScript

The programs of the [tutorial](../tutorial.md), step by step, in TypeScript. You need Node.js 22.18
or later, which runs TypeScript as it is.

Work in the directory where your `calc.polypact` is. To start somewhere in the middle, take the spec
from this directory: [`step5.polypact`](step5.polypact), say, is `calc.polypact` after step 5. The API
is described in the [reference](../reference/typescript.md).

## Step 1

<!-- copy docs/tutorial/step1.polypact calc.polypact -->

```ts file=tokens.ts
import { tokenize } from "./calc.ts";

for (const t of tokenize("12 345")) {
  console.log(`${t.loc} ${t.kind} ${JSON.stringify(t.text)} ${t.value}`);
}
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (4 states, 2 productions)
$ node tokens.ts
1:1-1:3 2 "12" 12
1:4-1:7 2 "345" 345
1:7-1:7 0 "" null
```

`kind` is a number. The module has a constant for each: `TokenKind.NUM` is 2.

## Step 2

<!-- copy docs/tutorial/step2.polypact calc.polypact -->

`parseProgram` throws a `ParseError` for an error in the input.

```ts file=calculate.ts
import { parseProgram } from "./calc.ts";

const value: bigint = parseProgram("1 + 2 * (3 - -4)");
console.log(value);
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (20 states, 11 productions)
$ node calculate.ts
15n
```

`int` is `bigint` in TypeScript, so it has all 64 bits.

## Step 3

<!-- copy docs/tutorial/step3.polypact calc.polypact -->

A variant type such as `Expr` is a union of object types with a `tag`. Parts without a name are
called `_0`, `_1` and so on.

```ts file=evaluate.ts
import { type Expr, parseProgram, toSexp } from "./calc.ts";

function evaluate(e: Expr): bigint {
  switch (e.tag) {
    case "Num":
      return e._0;
    case "Neg":
      return -evaluate(e._0);
    case "Bin": {
      const a = evaluate(e.lhs);
      const b = evaluate(e.rhs);
      switch (e.op) {
        case "Add":
          return a + b;
        case "Sub":
          return a - b;
        case "Mul":
          return a * b;
        case "Div":
          return a / b;
      }
    }
  }
}

const tree = parseProgram("1 + 2 * 3");
console.log(toSexp(tree));
console.log(evaluate(tree));
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (20 states, 11 productions)
$ node evaluate.ts
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
7n
```

## Step 4

The types have not changed, so the program of step 3 works with the new parser as it is.

## Step 5

<!-- copy docs/tutorial/step5.polypact calc.polypact -->

Every value of a variant type has a property `loc`.

```ts file=interpret.ts
import { readFileSync } from "node:fs";
import { type Expr, type Loc, parseProgram } from "./calc.ts";

class CalcError extends Error {
  constructor(loc: Loc, message: string) {
    super(`${loc.start}: ${message}`);
  }
}

const names = new Map<string, bigint>();

function evaluate(e: Expr): bigint {
  switch (e.tag) {
    case "Num":
      return e._0;
    case "Var": {
      const value = names.get(e._0);
      if (value === undefined) throw new CalcError(e.loc, `${e._0} is not defined`);
      return value;
    }
    case "Neg":
      return -evaluate(e._0);
    case "Bin": {
      const a = evaluate(e.lhs);
      const b = evaluate(e.rhs);
      switch (e.op) {
        case "Add":
          return a + b;
        case "Sub":
          return a - b;
        case "Mul":
          return a * b;
        case "Div":
          if (b === 0n) throw new CalcError(e.loc, "division by zero");
          return a / b;
      }
    }
  }
}

try {
  for (const s of parseProgram(readFileSync(process.argv[2]!, "utf8"))) {
    if (s.tag === "Let") names.set(s._0, evaluate(s._1));
    else console.log(evaluate(s._0));
  }
} catch (error) {
  if (!(error instanceof CalcError)) throw error;
  console.log(error.message);
}
```

With `area.calc` from the tutorial:

```calc file=area.calc
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
print height / (width - 4);
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (29 states, 15 productions)
$ node interpret.ts area.calc
52n
4:7: division by zero
```

## Step 6

<!-- copy docs/tutorial/step6.polypact calc.polypact -->

```ts file=errors.ts
import { ParseError, parseProgram } from "./calc.ts";

try {
  parseProgram("let x = ;");
} catch (error) {
  if (!(error instanceof ParseError)) throw error;
  const e = error.errors[0]!;
  console.log(error.message);
  console.log(e.loc.start.line, e.loc.start.col);
  console.log(e.message);
  console.log("found:", e.found);
  console.log("expected:", e.expected.join(", "));
}
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (29 states, 15 productions)
$ node errors.ts
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM, NAME, "-", "("
```

## Step 7

<!-- copy docs/tutorial/step7.polypact calc.polypact -->

```ts file=recover.ts
import { readFileSync } from "node:fs";
import { ParseError, parseProgram } from "./calc.ts";

const name = process.argv[2]!;
let program: ReturnType<typeof parseProgram> | undefined;
try {
  program = parseProgram(readFileSync(name, "utf8"));
} catch (error) {
  if (!(error instanceof ParseError)) throw error;
  for (const e of error.errors) console.log(`${name}:${e.loc.start}: ${e.message}`);
  program = error.value as typeof program;
}
if (program !== undefined) console.log(program.length, "statements");
```

The `value` of a `ParseError` is the value beside the errors, or `undefined`. Its type is `unknown`, as
the class is the same for all start rules.

With `wrong.calc` from the tutorial:

```calc file=wrong.calc
let a = 2
let b = a * ;
print (a + b;
print b;
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (31 states, 17 productions)
$ node recover.ts wrong.calc
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

## Step 8

<!-- copy docs/tutorial/step8.polypact calc.polypact -->

In a spec with diagnostics, the parse functions take the levels as an option. The option `reports` is
an array to which all reports are added, those of a program without errors too.

```ts file=diagnose.ts
import { type Diagnostic, Levels, ParseError, parseProgram, type Report } from "./calc.ts";

const source = "let a = 2; print a + b; print a / 0;";

let reports: Report<Diagnostic>[] = [];
try {
  parseProgram(source, { reports });
} catch (error) {
  if (!(error instanceof ParseError)) throw error;
  console.log(error.message);
}
for (const r of reports) {
  console.log(`${r.loc.start}: ${r.level}: ${r.message}`);
  if (r.diagnostic?.tag === "UndefinedName") console.log("  the name is", r.diagnostic._0);
}

const levels = new Levels();
levels.undefinedName = "warning";
levels.divisionByZero = "none";
reports = [];
const program = parseProgram(source, { levels, reports });
console.log(program.length, "statements,", reports.length, "report");
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (31 states, 17 productions)
$ node diagnose.ts
1:22: `b` is not defined
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
3 statements, 1 report
```

## Step 9

<!-- copy docs/tutorial/step9.polypact calc.polypact -->

```ts file=features.ts
import { parseProgram, toSexp } from "./calc.ts";

const program = parseProgram("print 2 ** 10;  // 1024", { features: { power: true, comments: "slashes" } });
console.log(toSexp(program));
```

```console
$ polypact build calc.polypact --target ts
wrote ./calc.ts (64 states in 2 tables, 18 productions)
$ node features.ts
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```
