# TypeScript

`polypact build notes.polypact --target ts` writes one module, `notes.ts`, without dependencies.
Node.js 22.18 or later runs it as it is. It passes `tsc --strict`, and uses only syntax that can be
erased, so other tools can strip the types too. Import it as `./notes.ts`, with the option
`allowImportingTsExtensions` of `tsc`, or compile it and import `./notes.js`.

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

For a start rule `notes`. `externs` is there only if the spec has [externs](#externs), and `options`
only if it has [features or diagnostics](api.md#features-and-levels).

| Function | Result |
|---|---|
| `parseNotes(text, externs, options?)` | The value. Throws `ParseError` |
| `tryParseNotes(text, externs, options?)` | A `ParseResult<T>` |
| `parseNotesTokens(tokens, ...)`, `tryParseNotesTokens(tokens, ...)` | The same from an iterable of `Token` |
| `checkNotes(value, externs, levels?)` | An array of `Report`. Only with `#[check]` |
| `startNotes(externs, options?)` | An `InputNeeded<T>` |
| `tokenize(text, externs, options?)` | An array of `Token` |
| `toSexp(value)`, `toSexpNotes(value)` | The [S-expression](cli.md#polypact-run) |

- `ParseError` is an `Error` whose message is `1:5: message`. Its `info` has `loc`, `message`,
  `expected` and `found`, like the elements of `errors` in a `ParseResult`.
- `ParseResult` has `value` (`null` if there is none), `errors`, `accepted`, `diagnostics` and `ok`.
- `Report` has `level` (`"warning"` or `"error"`), `diagnostic` (or `null`), `message` and `loc`.
- `options` is `{ features, levels }`, and both can be left out. `features` is an object such as
  `{ gnu: true, std: "c17" }`. `levels` is a `Levels`, which has a property for each diagnostic, and
  `set(nameOrCode, level)`. `DIAGNOSTICS` lists the diagnostics, and `diagnosticInfo(d)` gives the
  code and name of one.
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
| `loc` | `Loc`, with `start` and `end`, two `Pos` with `offset`, `line` and `col` |

- Fields without a name are `_0`, `_1` and so on.
- Every value of a variant type has a `loc`.
- To make a value yourself, call the function with the name of the constructor: `Text("a", loc)`.
- A name that is taken, such as a type and a constructor that are both called `Binop`, gets a `_` at
  the end.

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


