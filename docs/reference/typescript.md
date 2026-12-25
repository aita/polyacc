# TypeScript

`polypact build notes.polypact --target ts` writes one module, `notes.ts`, without dependencies.
Node.js 22.18 or later runs it as it is. It passes `tsc --strict`, and uses only syntax that can be
erased, so other tools can strip the types too. Import it as `./notes.ts`, with the option
`allowImportingTsExtensions` of `tsc`, or compile it and import `./notes.js`.
`--opt module=<name>` gives the module another name ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in TypeScript. The
[tutorial](../tutorial/typescript.md) has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```ts file=main.ts
import { ActionError, type Externs, ParseError, parseNotes } from "./notes.ts";

const externs: Externs = {
  unquote(text) {
    if (text === '""') throw new ActionError("empty text");
    return text.slice(1, -1);
  },
};

const input = `note "milk" ! due 12/24 "whole" link "https://example.org" as "shop";
note "rest" line;`;

for (const note of parseNotes(input, externs)) {
  console.log(`${note.loc.start} ${note.title}${note.priority === "High" ? " (high)" : ""}`);
  if (note.due !== null) {
    const [month, day] = note.due;
    console.log(`  due ${month}/${day}`);
  }
  for (const part of note.body) {
    switch (part.tag) {
      case "Text":
        console.log("  text:", part._0);
        break;
      case "Link":
        console.log("  link:", part.url, part.label);
        break;
      case "Line":
        console.log("  line");
        break;
    }
  }
}

try {
  parseNotes('note "";', externs);
} catch (error) {
  if (!(error instanceof ParseError)) throw error;
  console.log(error.message);
}
```

```console
$ polypact build notes.polypact --target ts
wrote ./notes.ts (28 states, 20 productions)
$ node main.ts
1:1 milk (high)
  due 12/24
  text: whole
  link: https://example.org shop
2:1 rest
  line
1:6: empty text
```

## Functions

For a start rule `notes`. `externs` is there only if the spec has [externs](#externs).

| Function | Result |
|---|---|
| `parseNotes(text, externs, options?)` | The value. Throws `ParseError` |
| `parseNotesTokens(tokens, externs, options?)` | The same from an iterable of `Token` |
| `checkNotes(value, externs, levels?)` | An array of `Report`. Only with `#[check]` |
| `startNotes(externs, options?)` | An `InputNeeded<T>` |
| `tokenize(text, externs, options?)` | An array of `Token` |
| `toSexp(value)`, `toSexpNotes(value)` | The [S-expression](cli.md#polypact-run) |

- `ParseError` is an `Error` whose message is `1:5: message`, for the first error, and then
  ` (and 2 more errors)` if there are more. `errors` has the syntax errors, each with `loc`,
  `message`, `expected` and `found`. `diagnostics` has the reports of the `#[check]` function, warnings
  too. `value` is the value beside the errors, or `undefined` if there is none. Its type is `unknown`.
  `hasValue` tells whether there is one, for rules whose value is `()`, which is `undefined` too.
- `Report` has `level` (`"warning"` or `"error"`), `diagnostic` (or `null`), `message` and `loc`.
- Errors and reports are plain objects. As strings they are `1:5: message` and `1:5: warning: message`:
  `` `${error}` ``.
- `options` is a `ParseOptions`, an object whose properties can all be left out:
  - `maxErrors`: stop at this many syntax errors. The default is 100. With 1, the parser does nothing to
    go on after an error.
  - `maxDepth`: how deep values may be [nested](api.md#the-limit-of-nesting). The default is 1000, and `Infinity` is no limit.
  - `features`, only if the spec has [features](api.md#features-and-levels): an object such as
    `{ gnu: true, std: "c17" }`.
  - `levels`, only if it has diagnostics: a `Levels`, which has a property for each diagnostic, and
    `set(nameOrCode, level)`. `DIAGNOSTICS` lists the diagnostics, and `diagnosticInfo(d)` gives the
    code and name of one.
  - `states`, only if it has [handlers](effects.md): the states to start with, an object of the type
    `States`, which has a property for each handler, such as `scopes` for `Scopes`. Those that are left
    out are the initial ones of the spec.
  - `glrLimit`, only with `#[glr]`: how much work the parse of an ambiguous input may take, in
    reductions for each token. The default is 200.
  - `reports`: an array of `Report` to which the reports are added, also if there is no error. In a spec
    with diagnostics it is a `Report<Diagnostic>[]`.
- `Token` has `kind`, `value`, `loc` and `text`. `TokenKind` has the kinds. A token of another
  kind is an error in the input.

## Types

| Pact | TypeScript |
|---|---|
| `int` | `bigint`, as a `number` does not have 64 bits |
| `float`, `bool`, `string` | `number`, `boolean`, `string` |
| `List<T>` | `readonly T[]` |
| `Option<T>` | `T \| null`. An option of an option is `{ some: ... }` or `null` |
| `(A, B)`, `()` | `readonly [A, B]`, `undefined` |
| `Map<K, V>` | `PersistentMap<K, V>`, with `get`, `has`, `set`, `remove`, `size` and `entries`. `set` and `remove` give a new map |
| an enumeration | a union of strings: `"Low" \| "High"` |
| a variant type | a union of interfaces with a `tag`: `part.tag === "Text"` |
| a record | an interface, with a `tag` too |
| `loc` | `Loc`, with `start` and `end`, two `Pos` with `offset`, `line` and `col`. `text.slice(loc.start.offset, loc.end.offset)` is the text |

- Fields without a name are `_0`, `_1` and so on.
- Every value of a variant type has a `loc`.
- To make a value yourself, call the function with the name of the constructor: `Text("a", loc)`.
- A name that is taken, such as a type and a constructor that are both called `Binop`, gets a `_` at
  the end.

## Types that you have already

If your program has types for the tree, the parser can make values of those, and nothing has to be converted. The spec still
says what the tree looks like, as for any target. A table says which types your modules have, and what is
called otherwise there. With this spec

```pact file=arith.polypact
grammar Arith

type Expr =
  | Num(int)
  | Bin { left: Expr, op: Op, right: Expr }

type Op = Add | Sub

token NUM(int) = /[0-9]+/ -> parse_int($text)
token "+" "-"
skip /[ \n]+/

start expr

rule expr =
  | n=NUM             -> Num(n)
  | a=expr o=op n=NUM -> Bin { left: a, op: o, right: Num(n) }

rule op =
  | "+" -> Add
  | "-" -> Sub
```

and these types

```ts file=ast.ts
export interface Location {
  line: number;
  column: number;
  end_line: number;
  end_column: number;
}

export type Op = "+" | "-";

export type Expr =
  | { type: "number"; value: bigint; loc: Location }
  | { type: "binary"; left: Expr; op: Op; right: Expr; loc: Location };
```

begin with the table that `polypact types` makes from the spec, which says that the module has all types, with the names of
the parser's own types:

```console
$ polypact types arith.polypact --target ts --module ./ast.ts -o arith.types
```

Then give the names of your module with `as`, where they are others, and take out the types that it does not have:

```text file=arith.types
extern ts "./ast.ts"

type loc as Location
type Expr { kind as type, loc } = Num(value) as number | Bin as binary
type Op = Add as "+" | Sub as "-"
```

- `extern ts "./ast.ts"` names the module of the types after it, up to the next `extern`. The parser imports this path, and
  only types.
- What has the same name in your module can be left out, as the fields of `Bin` here. The names are those of the
  spec, and `as` gives yours: `Bin { left as lhs } as binary`. A type without other names is just `type Op`.
- `type loc` is the type of locations. It has the properties `line`, `column`, `end_line` and `end_column`, which count from 1.
  Other names go as in a record: `type loc = { column as col }`. It is needed if some type has a location.
- `{ kind as type, loc }` after the name of a variant type: the property whose string says which constructor it is, and that
  with the location, which all its constructors have. With `{ kind as type }`, they have none.
- The name of a constructor is this string: `Num as number` is `{ type: "number", .. }`. That of a constant of an enumeration is
  the string that it is.
- `Num(value)` names fields that have no names in the spec, in their order.
- Your types need every field of the spec, with the same type. If one is missing or of another type, or if there is one that the
  spec does not have, `tsc` says so in the generated module. Node.js does not check it.
- A type that is not in the table is generated as before. A type in the table can only contain others that are in it.

With the table, `parseExpr` returns an `Expr` of `ast.ts`:

```ts file=evaluate.ts
import { parseExpr } from "./arith.ts";
import type { Expr } from "./ast.ts";

function evaluate(e: Expr): bigint {
  switch (e.type) {
    case "number":
      return e.value;
    case "binary":
      return e.op === "+" ? evaluate(e.left) + evaluate(e.right) : evaluate(e.left) - evaluate(e.right);
  }
}

const e = parseExpr("10 - 4 + 1");
console.log(`${evaluate(e)}, up to column ${e.loc.end_column}`);
```

```console
$ polypact build arith.polypact --target ts --types arith.types
wrote ./arith.ts (8 states, 5 productions)
$ node evaluate.ts
7, up to column 11
```

The values are plain objects, with these properties and no others, so a class cannot be one of the types. A record has no
property with its name. The types of the properties are those of the [table above](#types): `bigint` for `int`. `readonly` makes
no difference.
The generic `toSexp` does not know your types, but `toSexpExpr` does.

A location cannot be inside a list, an option, a map or a tuple of such a type, nor in a field `loc: loc` of one of its
constructors.

## Externs

`Externs` is an interface with a method for each `extern`. A method throws `ActionError(message)` to
report an error of the input.

## Checkpoints

`Checkpoint<T>` is a union of classes, which `kind` tells apart: `"InputNeeded"`, `"Shifting"`,
`"AboutToReduce"`, `"HandlingError"`, `"Accepted"` and `"Rejected"`. The first four have the methods
`offer` or `resume`. The members of `env` are `state`, `lookahead`, `errors`, `expectedTokens()`,
`acceptable(kind)`, `stack()`, `top()`, `pop()`, `items()` and `production(p)`.

```ts file=complete.ts
import { type Checkpoint, type Note, startNotes, tokenize, TokenKind } from "./notes.ts";

const externs = { unquote: (text: string) => text.slice(1, -1) };

function expected(text: string): string[] {
  let cp: Checkpoint<readonly Note[]> = startNotes(externs);
  for (const token of tokenize(text, externs)) {
    if (token.kind === TokenKind.EOF || cp.kind !== "InputNeeded") break;
    cp = cp.offer(token);
    while (cp.kind === "Shifting" || cp.kind === "AboutToReduce") cp = cp.resume();
  }
  return cp.kind === "InputNeeded" ? [...cp.env.expectedTokens()] : [];
}

console.log(expected('note "milk" due 12'));
console.log(expected('note "milk" link "url"'));
```

```console
$ node complete.ts
[ '"/"' ]
[ 'STRING', '"link"', '"as"', '"line"', '";"' ]
```

In a spec with [handlers](effects.md), `env.states` and the `states` of `Accepted` are their states at that
point, and `statesToSexp(states)` has the [S-expression](cli.md#polypact-run) of each. If an initial state can
raise an error, `startNotes` returns a `Checkpoint`, which is then `Rejected`.
