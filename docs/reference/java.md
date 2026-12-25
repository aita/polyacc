# Java

`polypact build notes.polypact --target java -o src` writes one class, `src/notes/Notes.java`, in the
package `notes`. It needs Java 21 or later, and only `java.base`. All types are nested in the class:
import `notes.Notes` and `notes.Notes.*`.
`--opt package=com.example.notes` and `--opt class=<name>` give them other names ([more](cli.md#names-of-the-output)).

What the functions do, what an error consists of and what checkpoints are is on the page [The
generated parsers](api.md). This page is about how it looks in Java. The
[tutorial](../tutorial/java.md) has more programs.

## An example

With the spec [`notes.polypact`](notes.polypact):

<!-- copy docs/reference/notes.polypact notes.polypact -->

```java file=src/Main.java
import notes.Notes;
import notes.Notes.*;

public class Main {
    static final Externs EXTERNS = text -> {
        if (text.equals("\"\"")) throw new ActionError("empty text");
        return text.substring(1, text.length() - 1);
    };

    static final String INPUT = """
            note "milk" ! due 12/24 "whole" link "https://example.org" as "shop";
            note "rest" line;""";

    public static void main(String[] args) {
        for (Note note : Notes.parseNotes(INPUT, EXTERNS)) {
            System.out.println(note.loc().start() + " " + note.title() + (note.priority() == Priority.HIGH ? " (high)" : ""));
            note.due().ifPresent(due -> System.out.println("  due " + due.f0() + "/" + due.f1()));
            for (Part part : note.body()) {
                System.out.println(switch (part) {
                    case Part.Text text -> "  text: " + text.f0();
                    case Part.Link link -> "  link: " + link.url() + " " + link.label().orElse("");
                    case Part.Line line -> "  line";
                });
            }
        }

        try {
            Notes.parseNotes("note \"\";", EXTERNS);
        } catch (ParseError error) {
            System.out.println(error.getMessage());
        }
    }
}
```

```console
$ polypact build notes.polypact --target java -o src
wrote src/notes/Notes.java (28 states, 20 productions)
$ javac -d classes src/Main.java src/notes/Notes.java
$ java -cp classes Main
1:1 milk (high)
  due 12/24
  text: whole
  link: https://example.org shop
2:1 rest
  line
1:6: empty text
```

## Functions

For a start rule `notes`. The arguments in brackets are there only if the spec has
[externs](#externs) or [features or diagnostics](api.md#features-and-levels).

| Function | Result |
|---|---|
| `parseNotes(text[, externs])`, `parseNotes(text[, externs], options)` | The value. Throws `ParseError` |
| `parseNotesTokens(tokens[, externs])`, `parseNotesTokens(tokens[, externs], options)` | The same from a `List<Token>` |
| `checkNotes(value[, externs][, levels])` | A `List<Report>`. Only with `#[check]` |
| `startNotes([externs][, features])` | An `InputNeeded` |
| `tokenize(text[, externs][, features][, skipped])` | A `List<Token>` |
| `toSexp(value)` | The [S-expression](cli.md#polypact-run) |

- `ParseError` is unchecked. Its message is `1:5: message`, for the first error, and how many more
  there are. It has the methods `errors()` (the syntax errors), `diagnostics()` (the reports),
  `hasValue()` and `value()`: the value beside the errors, which is an `Object`, or `null` if there is
  none.
- `SyntaxError` is a record of `loc`, `message`, `expected` and `found`.
- `ParseOptions` is immutable: `new ParseOptions().maxErrors(1).reports(list)`. `maxErrors` is how many
  errors to find before the parser stops (100), and `maxDepth` how deep values may be
  [nested](api.md#the-limit-of-nesting) (1000). `features` and `levels` are there only if the spec has
  features or diagnostics, and `glrLimit` only with `#[glr]`. The reports are added to the list
  `reports`, also if the parse succeeds.
- `Report` is a record of `level` (`Level.WARNING` or `Level.ERROR`), `diagnostic` (an `Optional`),
  `message` and `loc`.
- `new Features().withGnu(true).withStd(Std.C17)` sets features, and `with("std", "c17")` does so by
  name. `Levels` has a field for each diagnostic, and `set(nameOrCode, level)`. `null` keeps the
  levels of the check. `DIAGNOSTICS` lists the diagnostics, and `diagnosticInfo(d)` gives the code
  and name of one.
- `Token` is a record of `kind`, `value`, `loc` and `text`. The kinds are `Notes.TOK_EOF`,
  `Notes.TOK_STRING` and so on. A token of another kind is an error in the input.

## Types

| Pact | Java |
|---|---|
| `int`, `float`, `bool`, `string` | `long`, `double`, `boolean`, `String` |
| `List<T>` | `List<T>`, which cannot be changed |
| `Option<T>` | `Optional<T>` |
| `(A, B)`, `()` | a record `Tuple2<A, B>` with `f0()` and `f1()`, `Unit.UNIT` |
| `Map<K, V>` | the class `Notes.Map<K, V>`, with `get`, `set`, `remove`, `containsKey`, `size` and `keys`. `set` and `remove` give a new map |
| an enumeration | an `enum`: `Priority.HIGH` |
| a variant type | a sealed interface `Part`, with a record in it for each constructor: `Part.Text`, `Part.Link`, `Part.Line` |
| a record | a record |
| `loc` | a record `Loc(start, end)`, of two `Pos(offset, line, col)`. `text.substring(loc.start().offset(), loc.end().offset())` is the text |

- Fields without a name are `f0`, `f1` and so on. Names like `short_name` become `shortName`.
- The last component of a constructor's record is its location, `loc`. `equals` leaves it out. If
  you make a value yourself, you can too: `new Part.Text("a")`.
- A name that is a keyword or taken gets a `_` at the end.

## Externs

`Externs` is an interface with a method for each `extern`. A method throws `ActionError(message)`,
which is unchecked, to report an error of the input. If there is only one, a lambda will do, as
above.

## Checkpoints

`Checkpoint` is a sealed interface of `InputNeeded(env)`, `Shifting(before, after)`,
`AboutToReduce(env, production)`, `HandlingError` (`env()`, `error()`), `Accepted(value, errors)`
and `Rejected(error, errors)`. The methods of `Env` are `state`, `lookahead`, `errors`,
`expectedTokens`, `acceptable`, `stack`, `top`, `pop`, `items` (`-1` for the current state) and
`production`.

```java file=src/Complete.java
import notes.Notes;
import notes.Notes.*;

import java.util.List;

public class Complete {
    static final Externs EXTERNS = text -> text.substring(1, text.length() - 1);

    static List<String> expected(String text) {
        Checkpoint cp = Notes.startNotes(EXTERNS);
        for (Token token : Notes.tokenize(text, EXTERNS)) {
            if (token.kind() == Notes.TOK_EOF || !(cp instanceof InputNeeded in)) break;
            cp = settle(in.offer(token));
        }
        return cp instanceof InputNeeded in ? in.env().expectedTokens() : List.of();
    }

    static Checkpoint settle(Checkpoint cp) {
        while (true) {
            switch (cp) {
                case Shifting s -> cp = s.resume();
                case AboutToReduce a -> cp = a.resume();
                default -> {
                    return cp;
                }
            }
        }
    }

    public static void main(String[] args) {
        System.out.println(expected("note \"milk\" due 12"));
        System.out.println(expected("note \"milk\" link \"url\""));
    }
}
```

```console
$ javac -d classes src/Complete.java src/notes/Notes.java
$ java -cp classes Complete
["/"]
[STRING, "link", "as", "line", ";"]
```

## States

A spec with [handlers](effects.md) also has a record `States` with a component for each, such as `scopes` for
the handler `Scopes`. `new States()` has the initial states of the spec (`new States(externs)` if it has
externs), and `withScopes(value)` gives a copy with another one:

- `new ParseOptions().states(new States().withScopes(value))` starts a parse with it, and
  `startNotes([externs][, features], states)` the checkpoint API. `null` stands for the initial states.
- `env.states()` and `accepted.states()` are the states at that point.

If an initial state can raise an error, `new States()` and the parse functions throw it as a `ParseError`, and
`startNotes` returns a `Checkpoint`, which is then `Rejected`.

## Threads and deep nesting

The trees never change, so threads can share them, except for maps: reading an older version of a
[`Map`](expressions.md#maps) changes how it is stored. Do not use versions of the same map in several
threads at once.

Parsing does not recurse, but [functions](expressions.md#functions) and [checks](expressions.md#checks) do, as
deep as the tree is. If they end in a `StackOverflowError`, use a thread with a larger stack, or the
option `-Xss` of `java`.
