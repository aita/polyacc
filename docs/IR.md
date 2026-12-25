# The backend IR and external backends

polypact can get code-generation backends from outside, without changes to polypact itself. A
backend is a Rust type that implements `polypact::plugin::Backend`. It reads the spec as a
`polypact::ir::Ir` value and returns the files to write. A binary that calls
`polypact::cli::main_with(vec![Box::new(MyBackend)])` is the whole polypact command line with one
more target. It supports `check`, `run`, `test`, `graph`, `fmt` and so on, plus
`build -t my-target` and `conformance --target my-target`. `examples/backend-plugin` is a
complete example: the `pyref` target.

This document describes:

- what the IR contains;
- the runtime semantics a backend has to implement, which are the same in every built-in target;
- the debugging dumps;
- the conformance kit.

The reference is the rustdoc of `polypact::ir`. The executable reference is two runtimes: the
built-in Python runtime (`src/backend/python/runtime.py`) and the pyref runtime
(`examples/backend-plugin/src/runtime.py`), which reads nothing but the IR.

## Writing a backend

```rust
use polypact::backend::OutputFile;
use polypact::ir::Ir;
use polypact::plugin::{Backend, Driver, Generated, NoDriver, Options, Problem};

struct MyBackend;

impl Backend for MyBackend {
    fn name(&self) -> &str { "my-target" }
    fn description(&self) -> &str { "My language" }
    fn generate(&self, ir: &Ir, opts: &Options) -> Result<Generated, Vec<Problem>> {
        let path = format!("{}.my", opts.module);
        Ok(Generated { files: vec![OutputFile { path, contents: String::new() }], warnings: vec![] })
    }
    // Optional, for `polypact conformance`
    fn driver(&self, ir: &Ir, opts: &Options, spec: &str) -> Result<Driver, NoDriver> { ... }
}

fn main() -> std::process::ExitCode {
    polypact::cli::main_with(vec![Box::new(MyBackend)])
}
```

- **`generate`.** `polypact build spec.polypact -t my-target -o dir` checks the spec, builds the `Ir` and calls `generate`. It then writes the files under `dir`.
  - Paths must be relative and must not contain `..`; every path is checked before anything is written.
  - `--opt key=value` (repeatable) is the same mechanism for built-in and added targets
    (`plugin::parse_opts`): each must have the form `key=value` and is checked by the target
    before anything else (`Backend::check_option`; the default accepts none, so an unknown key
    is the error `unknown option `k` for --target t`, exit code 2). The accepted options reach
    `generate` as `Options::options`; `Options::get` reads one. Of the built-in targets only
    OCaml has options (`int=int|int64`).
  - An `Err` prints the problems and writes nothing. Warnings are printed.
- **Checking the IR.** A backend should reject an IR it cannot handle instead of producing a
  wrong parser:
  - check `ir.version` against the `IR_VERSION` it was written for;
  - walk the expressions for built-ins and operators it does not know. pyref's `unknown()` does this.
  - specs with effects or guarded terminals need nothing: polypact refuses them with the error
    "effects and guarded terminals are not supported by the X backend yet", before calling
    `generate`, unless `Backend::supports_effects` returns true (the default is false).
    `polypact conformance` reports such specs as skipped. A backend that supports them overrides
    the method and implements "Effects and guarded terminals" below. `Ir::has_effects()` says
    whether a spec uses them.

  Operators and built-ins are named by strings (`ExprKind::Binary("add", ..)`,
  `Callee::Builtin("map_get")`), so new ones can be added without changing the shape of the IR.
- **Versioning.** The types follow the crate's semver. `IR_VERSION` changes when a field or
  variant is added or removed, or changes meaning. A new operator or built-in name does not
  change it. Version 2 added `CtorDef::own_loc`. Version 3 added effects and guarded terminals:
  `Ir::effects`, `Ir::handlers`, `Ir::guards`, `Terminal::guard`, `Alt::effects`,
  `Table::classify` and `Callee::Operation`. A spec without them gives the IR of version 2 with
  these fields empty. Version 4 removed `ErrorTable::message`, the hand-written messages of states.
  Version 5 replaced `ErrorTable::desc` and `ErrorTable::single` with `categories` and `expects`.
  Version 6 added the location of `ExprKind::Fail` and `Table::reducing`.
  Version 9 added `Ir::locales` and the built-in `quote`; `ctx` of `ErrorTable` has no " after " in front.
  Version 10 added lexical contexts and kept skips: `Ir::contexts`, `Ir::kept`, `Lexer::starts`, and `context`,
  `step` and `convert` of `Pattern`.
  Version 11 added `Production::nesting`.
  Version 12 added `Ir::dialects`.
  Version 13 added `inside` of `ErrorTable`.
- **Thread safety.** `Backend: Send + Sync`, because `main_with` runs the command line on a
  thread with a 1 GiB stack (values nest as deeply as the input).
- **The built-in targets** (Python, Go, Rust, C, C++, OCaml, TypeScript, Java) do not go through `Ir` yet. They read
  `Checked`, `Grammar` and `Variants` directly. `Ir` is computed from the same data, with the
  same shared functions (`backend::error_info`, `glr_extra`, `repair_tables`, ...). It contains
  everything they use, so they can be moved to it one at a time. They write the tables in a layout
  that shares rows between configurations (DESIGN.md §6.7), which decodes to the tables here.

## What the IR contains

`Ir` (see the rustdoc for every field):

- **Types.** `types` holds the user's variant and record types and the built-ins `SyntaxError`
  and `Diagnostic`; a `Type` names them by index. `Type` also covers `Int`, `Float`, `Bool`,
  `String`, `Loc`, `Unit`, `List`, `Option`, `Tuple` and `Map`.
  - Constructors and fields are numbered in declaration order.
  - Values of variant types (except enums) carry the location of the action that built them,
    which is what `loc_of` returns. It is ignored by `==`.
  - A constructor with a named field `loc` of type `Loc` (`CtorDef::own_loc`) takes that field
    as its location instead: `loc_of` returns the field, and `at(l, x)` replaces the field as
    well as the location.
- **Terminals.** 0 is the end of input; its runtime name is `end of input`. 1 is `error`, which
  is also the kind of the lexer's error tokens. The tokens follow, in declaration order.
  - `name` is the display name used in messages (`"+"`, `NUM`).
  - `convert` says how the lexer computes a token's value: the text itself, a built-in function on
    the text (`parse_int`, `parse_float`), an extern on it, or an expression (`Expr`) in which
    `Slot(0)` is the text and `$loc` the token's location.
  - After the tokens come the *hidden terminals* of guarded occurrences (`Terminal::guard`), in
    the order of `guards`. The tables and productions use them like any terminal, but no lexer
    produces them: they are not token kinds of the public API.
- **Nonterminals and productions.** These are shared by all configurations.
  - `display` is the name used in GLR ambiguity messages.
  - `ProdAction` says what a reduction computes. The list and option expansions are built in:
    lists are built as reversed linked lists (`Builder*`) and frozen in order (`ListFreeze`).
    `User` evaluates the action of a rule's alternative.
  - In a `User` action, each slot of the alternative is a right-hand-side position or the value
    of an `#[inline]` rule's action. The inline action is evaluated first, and its `$loc` covers
    its `range`.
  - `nesting` is for the limit of nesting (below): the symbols of the right-hand side whose values may be
    nested, and whether the production adds a level to them.
- **Rules and actions.** Rules hold the typed actions (`Expr`) of their alternatives and their
  `#[check]` function. Function bodies (`functions`) are `Expr` too.
  - `Slot(i)` is an action's slot; `Local(x)` is the innermost binding of `x`.
  - `Binary(op)` takes these operators:
    - `and`, `or`: short-circuit;
    - `eq`, `ne`: structural; constructor locations are ignored, and maps cannot be compared;
    - integer operators: `add`, `sub`, `mul`, `div`, `rem`, `bit_and`, `bit_or`, `bit_xor`,
      `shl`, `shr`;
    - integer comparisons: `lt`, `le`, `gt`, `ge`.
  - `Unary(op)` takes `neg` and `bit_not`.
  - Integer semantics are in DESIGN §3.5. Values are 64-bit and wrapping, and `/`, `%` and
    shifts can fail with the errors `division by zero`, `integer overflow in division` and
    `shift count out of range: N`.
  - `Fail(msg, loc)` is an action error at `loc`: evaluate `msg`, then `loc`. A spec's `fail(msg)` has
    the location `Loc(None)`. `Loc(None)` is `$loc`; `Loc(Some(i))` is `$loc(slot)`. A reduction's
    location is from the start of its first symbol whose location is not empty to the end of its last
    symbol; if there is none, it is empty, at the end of the symbol before.
- **Calls** (`Callee`):
  - `Builtin(name)`. Their semantics are in DESIGN §3.5 and their error messages in the runtimes.
    - `trace` (the identity), `loc_of`, `at`, `same_start` (whether two locations have equal starts),
      `map_empty`, `map_get`, `map_set`, `map_remove`;
    - `reverse`, `len` (of a list or a string: see the type of the argument), `concat`, `chars`,
      `char_code`, `char_of`, `int_to_string`, `parse_int`, `parse_float`, `quote` (see "Locales");
    - `int_to_float`, `float_to_string`, `parse_int_base` (`parse_int(s, base: n)`: the string and the
      base), `parse_hex_float` (`parse_float(s, base: 16)`), `unescape`, `contains`, `starts_with`,
      `ends_with`, `slice` (always three arguments), `replace`, `trim`, `trim_start`, `trim_end`,
      `to_lower`, `to_upper`, `split`, `join`. `contains` is the one on strings.
    - List comprehensions, and `first`, `last` and `contains` on lists, are not in the IR: they are
      calls of functions (`each_N`, ...) that `functions` has after those of the spec.
  - `Extern(i)`: a host function. An error it raises is an action error at `$loc`.
  - `Function(i)`: a Pact `fn`.
  - `Report(level)`: `error`, `warning` or `none`, with the arguments (`Option<Diagnostic>`,
    message, location).
    - The host can override the level of a diagnostic.
    - The message and the location are evaluated **only if** the report is kept, i.e. its
      level is not `none`.
  - `Operation { effect, op }`: operation `op` of the effect `effect`. Only `User` actions and guards call
    operations. `Alt::effects` lists the effects an action uses.
- **Effects and handlers.** `effects` holds the operations with their types and the index of the
  effect's handler (`None` only if none of its operations is called). A handler has the name and
  type of its state, its initial value, and one clause per operation, in the operations' order.
  A clause's body is an `Expr` over its parameters and the state (both `Local`) whose value is a
  pair: the result and the new state. `keeps_state` marks clauses that always return the state
  as it was, which need not store it.
- **Guards.** `guards` has the condition of each hidden terminal, a `Bool` expression in which
  `Slot(0)` is the token's value, and `Loc(None)` and `Loc(Some(0))` its location.
- **Features and configurations.** A configuration number is the sum of
  `value × strides[feature]`. Each configuration has its own `table` and `lexer` (indexes;
  configurations with the same productions share a table).
- **Lexers.** Each lexer is a DFA:
  - `byte_class`;
  - `trans[state][class]` (−1: no transition);
  - `accept[state]`: −1 not accepting, −2 skip, otherwise a terminal.

  The same transitions are also given as byte ranges.
  With lexical contexts (`contexts`, of which the first is `main`), the lexers of all of them are in this
  DFA. `starts[context]` is the start state of each; `main` starts in state 0. `patterns`, which
  `accept_pattern` refers to, says the rest of each state: the token or skip (`target`), the context,
  what happens to the stack of contexts (`step`), and the conversion of the token (`convert`), which is
  `Terminal::convert` unless the token is declared in several contexts.
- **Kept skips.** `kept` has the skips with names. Their kinds follow the terminals.
- **Tables.** For each table:
  - `action` rows, sorted by terminal. A code ≥ 0 shifts to that state, −1 accepts, ≤ −2
    reduces production −code−2.
  - `goto` rows.
  - `reducing`: the states from this one on only reduce, all by the production of their row.
  - The same data packed by row displacement (`action_comb`, `goto_comb`): row r, column c is
    `value[base[r]+c]` if `check[base[r]+c] == r`.
  - `glr_extra`: the further actions of GLR conflicts.
  - `state_symbol` and `state_items`: the inspection API and error messages.
  - `errors`: the data of the automatic syntax error messages: `categories`, each with a `name` and
    `terminals`, and per state `expects` (indices of categories), `ctx`, `bracket` and `inside`. For a state entered on
    an opening bracket, `inside` is the category (one without a name) of the tokens that can come before
    the closing one, outside of brackets within these. It is there if a rule has `error`.
  - `classify`: per state, the tokens whose reading matters there (see "Effects and guarded
    terminals"). A token without an entry is plain.
- **`repair_tables`.** What repairs and recovery need:
  - `terminals`: what a repair may insert: −2 for a terminal without a value, −3 for one with a value,
    which only a repair without a value can insert, else the `#[missing]` production that computes its
    value. EOF, `error` and hidden terminals are never inserted (−1).
  - `nonterminals`: those a repair may insert, with their production.
  - `brackets`: per terminal 1 if it opens a bracket, −1 if it closes one, else 0.

## Runtime semantics

A backend's parser must print exactly what the built-in ones print for the conformance cases.
The algorithms are in DESIGN §6.7, §6.8, §7 and §8. The points below are the ones that are easy
to get wrong; the two Python runtimes named at the top are the precise reference.

- **Lexing.**
  - Take the longest match from the current position; skips produce no token.
  - With no match, produce an ERROR token (kind 1) of one character. Its value is the error
    `unexpected character 'c'` (Python `repr` quoting); `found` is the quoted character.
  - A failing conversion (`parse_int: invalid integer '...'`, an extern error, `fail`) also produces an
    ERROR token, with that message. The location of its error is the one that `fail` gives, or else the token's.
  - Columns count characters and lines start at 1. Offsets are indexes into the text, in the units of
    the language's strings (bytes, UTF-16 units or characters).
  - The end-of-input token is empty and sits at the end.
  - Lexical contexts are a stack of contexts and of the positions where the texts that entered them start. It is
    empty at first, which stands for `main`. The pattern that matches decides on the next context: `Enter(c)`
    pushes c, `Leave` pops, and does nothing on an empty stack.
  - At the end of the input, the innermost context on the stack other than `main` gives one ERROR token before
    the end-of-input token, empty like it: `end of input inside <shown>, which begins at <l:c>`; `found` is
    `end of input`. (No syntax error follows, because one within three tokens of a lexical error is
    not reported.)
  - A pattern that would make the stack higher than 10000 gives the ERROR token `lexical contexts are nested too
    deeply (more than 10000)` at its text, with the text as `found`. The rest of the input is not read, and the
    stack is empty.
  - Kept skips go to a list for the caller. One that enters a context is one piece, from its start to the
    end of the text with which the stack is as high as before. Until then all other skips are part of it. A piece
    that does not end is not in the list. The caller can look up the pieces between a token and
    the one before or after it (ERROR tokens count).
- **LR driving.**
  - Checkpoints are InputNeeded, Shifting, AboutToReduce, HandlingError, Accepted and Rejected.
  - In a state from `reducing` on, reduce before reading the next token: no InputNeeded, and
    AboutToReduce without a lookahead. But right after a recovery, before a token has been shifted,
    read the token first (an action that always fails would otherwise never let it be discarded).
  - The location of a reduction runs from the first symbol's start to the last symbol's end.
    For an empty right-hand side it is the empty range at the end of the symbol below it.
  - An action error is a syntax error at the action's location, with that message.
- **The limit of nesting.** With each value the parser keeps its depth. That of a token, of `error`, of what a
  repair inserts, of a phrase without a value and of a production without `nesting` is 0. That of any other production
  is the largest depth of the symbols `nesting.of` (0 if there are none), and one more if it `adds` a level.
  If that is more than `max_depth`, 1000 if the caller does not say, the action does not run: it has failed with
  the error `nested too deeply: more than 1000 levels` at the location of the reduction. A GLR parser does the same
  when it runs the actions. The depth of a value with one symbol and no level of its own is that of the symbol, so a
  loop has nothing to do there.
- **Going on after an error.** The parser goes on until it has found `max_errors` errors, 100 if the
  caller does not say. With each error, the first of these that applies:
  1. With `#[repair]`, a repair that keeps the value.
  2. If recovery would discard a token that ends what has the error, the parser goes on after that. This is
     looked for right after `error` was shifted, with no brackets opened in the discarded tokens. Look at
     the entries of the stack below `error`, from the top, with 1000 steps in all (one for each entry, and
     those of the tries):
     - If the token is a closing bracket and the entry takes it, pop up to the entry and go on there.
     - If the token is a closing bracket, or an open bracket was passed: if the entry can shift `error` and
       takes the token after that, pop up to it and shift `error`, with the location of what was popped.
     - Passing an opening bracket whose closing one was not passed: stop if a rule has no `error`, if the
       token is its closing one, or if the token is in `inside` of the entry's state.
  3. If a rule has `error`: recovery.
  4. Otherwise the parser goes on only to find more errors, and there is no value at the end. A lexical
     error's token is left out. A failed action counts as done, without a value. For a syntax error
     there is a repair without a value, which can also insert the terminals of code −3.
  5. If there is none, the parse ends.

  A phrase with a part that has no value has none either, and its action does not run. The steps
  2 and 3 are also what `resume` of HandlingError does in the checkpoint API.
- **Recovery** (yacc style, §7.2):
  1. Pop the states that cannot shift `error`. While nothing has been popped yet, a state whose
     only action is one reduction reduces first (a default reduction).
  2. Shift `error`. Its value is the error, and its location covers what was popped and the
     lookahead.
  3. Three tokens must be shifted before a new error is reported. A token that still fails right
     after a recovery is discarded; at the end of input the parse is rejected.
- **Repairs** (§7.3):
  - Try candidate edits in order of cost, up to 3. A candidate deletes d of the next tokens and
    then inserts symbols: nonterminals first (only if the value is kept), then terminals, in number order.
  - A candidate fits if the parser takes the next 3 tokens after it. Of those of the smallest cost, the
    one with which the parser gets furthest in the next 12 tokens is taken; of equal ones, the first.
  - The search has a budget of 4000 simulated steps: each shift and each reduction is one.
  - Only syntax errors are repaired: not failed actions, and not lexical errors. An error at the first
    token after a repair is not repaired again; otherwise an action that fails there
    leads to the same repair for ever.
  - If the value is kept, the error message gets ` (repaired by inserting X)`, `deleting X` or `replacing X with Y`
    appended.
- **Syntax error messages** (§7.4). In order:
  1. Find the *expected* terminals: those with an action in the state, except `error`, that would be
     shifted (or accept) after their reductions, simulated on the states of the stack. After 1000
     reductions a terminal counts as expected. `acceptable` and `expected_tokens` do the same.
  2. Name them. Take the state's categories (`expects`) in order: if all terminals of one are
     expected, its name stands for them (once, if several have the same name). Then come the names of
     the terminals that no category covers, in number order. If there are 1 to 8 names, `<desc>` is
     `a, b or c`, else it is empty.
  3. If exactly one expected terminal, inserted, lets the parser take the lookahead, and the names are
     not a single category: `expected X before Y` (`at end of input` at the end).
  4. Otherwise `expected <desc> after <ctx>, found Y`, or `unexpected Y after <ctx>` when `<desc>` is empty; without
     ` after <ctx>` if `ctx` is empty.
  5. In every case, an unclosed bracket whose closing token fits adds
     `; X at l:c has no matching Y`.

  `expected` of the error lists the expected terminals in number order. For a GLR parser they are those
  that some stack takes, simulated from the nodes there were before the reductions of the wrong token.
  The categories are those of the first node without an action for the token (which also gives `ctx`),
  then of all others; one whose terminals are all covered already is left out.
- **GLR.**
  - Parse with a graph-structured stack; actions are evaluated after the parse.
  - Among several derivations, the one with the most `#[prefer]` productions wins.
  - A tie is the error `ambiguous input: N ways to read this as <display>`, located on the span
    of the ambiguous part.
  - The work is limited. A reduction is a production and the edges of the graph it takes, counted
    once. With more than 200 * (n + 1000) of them after the reductions at the nth token, the parse
    ends at that token with the error `too ambiguous: gave up after <that number> reductions`. A
    parser should have a way to set another limit than 200.
  - After an error the parser goes on by the rules of "Going on after an error", with all its stacks at
    once (DESIGN §6.8). They are those from before the reductions of the wrong token.
    - Repairs: a token fits if any stack takes it. A reduction costs a step for each path. An
      inserted nonterminal is pushed on the stacks whose state has a goto for it; the node it leads
      to is not merged with one that a reduction leads to.
    - `error`: remember the nodes that the stacks end in after each symbol that is pushed. Go back to the
      last such place where `error` can be shifted from those nodes, after reductions with it as the
      lookahead, and do so. Between a closing bracket and its opening one there is no such place.
      If this takes more than 1000 reductions at a place, it is none. Remember what was found from each
      place, or n errors that find none take the time of n². The location runs from the first token after the
      place to the end of the wrong one.
    - A token that ends what has the error: as for LR, with places instead of entries, the newest first.
      Between a closing bracket and its opening one there is no place. After reductions as above, `error` can be
      shifted only before the newest place. There are 1000 steps: one for each place, one for each try to
      shift `error`, and the reductions.
  - Actions run when the input is accepted, also after errors. What fails, or is ambiguous, is an error
    and has no value; the parts that need its value do not run, the others do. These errors follow the
    syntax errors. After a syntax error, a tie is no error: the derivation found first wins.
- **Checks.**
  - After a successful parse, the start rule's `#[check]` function runs on the value and
    collects reports.
  - It runs on every accepted value, including `None` from a start rule of an option type.
  - An action error inside it becomes a last `error` report at its location.
  - An `error`-level report makes the parse fail, as a syntax error does; the caller also gets the value.
- **Locales.** If `Ir::locales` is not empty, the messages that the spec makes (the first argument of `Fail`,
  the message of a report) are *sources*, in which a template and its arguments are apart:
  - `\1 t \3` is the message t, `\1 t \2 a \2 b \3` the template t with the arguments a and b, which are
    sources themselves. Outside of these is text that is not translated. In such text `quote` writes the
    characters `\1` to `\4` as `\4` and `A` to `D`, and there and in templates they have to be read so.
  - The message in English is that with every template filled in, from the inside out. In a template with
    arguments `{0}` is the first, and `{{0}` the text `{0}`. In that of a locale the template is replaced first by its
    translation in `messages`, if it has one.
  - The runtime makes its own messages in the same way, from the templates in "Syntax error messages" and
    of the other errors: names of terminals and categories, and `shown` of lexical contexts, are messages without
    arguments; the context of a syntax error, positions, numbers and quoted text of the input are text. The message of an extern is one without arguments.
- **Other dialects.** `Ir::dialects`, if there, has what the parser needs to tell which other configuration an input is
  of (DESIGN §7.7; `_try` in the runtimes is the reference). After a parse of a text with an error whose `found`
  is not empty:
  1. Read the text with each configuration of `tries`, without actions, until one accepts it with at least one
     note. A note is a location and a condition that does not hold in the chosen configuration (`holds`). If none has
     notes, the first one that accepts counts. Keep the tokens, and as *phrases*, in the order of the
     reductions, the productions where the second condition of `productions` does not hold in the chosen
     configuration, with their symbols and the tokens of each.
  2. Read the tokens with the chosen tables, from the start state. If a token does not fit, look for the first
     phrase that contains it, or ends just before it (not if the token itself has a condition that does not hold),
     and whose nonterminal fits where it begins, that is on the stack before its first token. The phrase is *found*
     with this token; go on after it, with later phrases only. Without one, stop.
     A symbol fits after the reductions that the token causes, or the first token of the phrase for a nonterminal. What
     follows may not be possible there: then reduce by the most frequent production of the state (of equal ones that
     with the smallest number).
  3. Explain the phrases found, in order, and what is found in one before the next: note the first condition of its
     production at the token that failed (at the phrase, if the token is not in it); note the conditions of its terminals; and read each nonterminal
     in it as in 2, from the first state with a goto on it until only this nonterminal is left. If no state has a goto
     on it, its own phrase is found, with the token if that is in it, otherwise without one: then its first condition is not noted.
     A note is left out if there is one at the same start whose condition implies its own (holds in no configuration where
     the other does not), and replaces one that its own implies; if both, the one with a `what` stays. Stop at 100 notes.
     Explain a phrase only once, or a second time if it was found without a token first, and stop reading after 1000 times.
  4. Then the skips (`skips`, by lexer and pattern). A *piece* is one match, or if it enters a context, all matches until
     there are as many contexts as before. (A token ends it: then it is none.) The matches in a piece whose condition does
     not hold in the chosen configuration are notes, but for those in a context that such a match entered. A piece has none
     if the chosen configuration, whose lexer reads the text too, skips the same text, in pieces of its own without
     anything between.
  5. Of all notes, in the order of the text, the first 100 count. The message is `{0} requires {1}` with `what` and `text`, or `requires {0}`. The errors are those of the notes in the order of the
     text and those with an empty `found`, at most `max_errors`.
  6. With `lenient`, parse with that configuration instead, and give the notes as reports of this level before those of the
     check. Without notes the errors stay, and with `lenient` those with a `found` are the reports.

  With effects or guarded terminals the actions run in step 1, an error of one counts as an error, and the tokens are those
  that the guards chose. In a GLR parser the actions run too, but one that fails is no error, and the notes are the tokens and the productions (by the first condition) of
  the reading chosen.
- **Effects and guarded terminals.** See the next section.
- **Canonical S-expressions**, which drivers print:
  - integers: decimal;
  - floats: Python `repr` (`1e+16`, `inf`, `nan`);
  - strings: quoted, escaping `\" \\ \n \t \r` and other control characters as `\u{x}`;
  - lists `[a b]`, tuples `#(a b)`, options `(Some x)` / `None`;
  - constructors `(C a)` or `(C :f a)`, enums `C`, records `{T :f a}`;
  - locations `@l:c-l:c`; maps `(Map (k v) ...)` in key order.

  At the top level `Some(x)` prints as `x`. `SyntaxError` records print their fields in the
  order loc, message, expected, found.

### Effects and guarded terminals

DESIGN §3.6 and §3.8 give the reasons. The reference implementation is the runtime of Rust,
`src/backend/rust/runtime.rs`, in the parts between `//@fx` and `//@plain` or `//@end`; the
interpreter includes it.

- **States.** The parser has one *current state* per handler, in the order of `handlers`: the
  initial one given by the caller, or the value of `init`. An operation evaluates its arguments
  from left to right, then the clause with the current state; the second part of the pair
  becomes the current state and the first part is the result. An error raised in a clause is an
  action error at the location of the calling action (`$loc`), and leaves the state unchanged.
- **Frames.** Every stack frame holds the states as they were right after the shift or reduction
  that made it. States are immutable, so this costs a pointer per handler, or one pointer to a
  tuple of them. The bottom frame holds the initial states.
- **Reading a token.** `offer(tok)` makes the token the lookahead with the reading *undecided*.
  Before each step with an undecided lookahead of terminal `t` in state `s`, look up
  `classify[s][t]`:
  - `Reduce(p)`: reduce by production `p` (an ordinary reduction, with its action, effects and
    checkpoint) and look up again, still undecided.
  - `Guards(tries)`: for each `Try` in order, skip it if `probe` is set and the hidden terminal
    cannot be shifted: simulate its reductions on the states of the stack (as `acceptable`
    does, but without its limit), running no actions. Otherwise evaluate the guard with the current states, which it
    may change. The first one that is true makes the lookahead that hidden terminal. If none is,
    the token is plain. Either way the reading is now decided: it stays through the reductions
    that follow, until the token is shifted.
  - No entry: the token is plain, and decided.

  Then continue as without guards, with the terminal of the reading. The token's `kind` in the
  public API stays the declared one.
- **A guard that raises an error** makes a syntax error at the location of the error, with its
  message and nothing expected. It enters recovery at once: such an error is not repaired.
- **Syntax errors.** A plain token without an action is an error as usual, and is named as the
  declared token. `expected` leaves out a hidden terminal where its token is expected too
   (`IDENT` covers `IDENT (type_name)`), and lists a name once. If the parser has done
  `Reduce` steps for a token that turned out to be plain, and the token had no plain action in
  the state before the first such step without one, the message is about that state, not
  about the one the reductions led to. Recovery starts from the current one all the same.
- **Recovery** makes the states of the frame it leaves on top the current ones, before it shifts
  `error`; the `error` frame gets the same states. The effects of what was discarded, and of an
  action that failed, are thereby undone. If the lookahead is kept, its reading becomes undecided
  again, starting from the declared token.
- **Repair** simulates on states alone. In the check of the following tokens, a token can be taken
  as itself or as any of its hidden terminals (tried in that order, depth first; each try
  costs one step of the budget). No guard is evaluated. Inserted terminals are taken plainly.
  The kept lookahead is then classified by its guards, like any token. If it is an error again,
  at the same offset, it is recovered from, not repaired a second time.
- **`acceptable(kind)`** is true if the token can be shifted in any reading, by the same
  simulation and without evaluating guards; `expected_tokens` is as in syntax errors.
- **Accepted** gives the current states at the end.

### Self tail calls

Pact has no loops: a function walks a list by calling itself on the rest of it. A backend for a language without tail calls should turn a function's calls to itself in tail position into jumps to its start, or a list as long as the input overflows the stack. The built-in targets do. The body of a function is in tail position, and so are, in an expression that is: the branches of an `if`, the arms of a `match`, the body of a `let`, the last expression of a sequence, and the right operand of `&&` and `||`. Arguments, operands, conditions, scrutinees and what `at` or `trace` wraps are not. Evaluate all the arguments, from left to right, before assigning any parameter (`f(b, a)`). The IR does not mark these calls.

## The dumps: `polypact ir`

`polypact ir spec.polypact` writes the `Ir` of a spec. It is meant for reading and debugging and
for tools written in other languages. **Neither format is a stable interface**: it follows the
Rust types and changes with them, and only `IR_VERSION` says which shape it has.

- **S-expression (default).** Records are `{TypeName :field value ...}`. Enum variants are
  `(Name :field value ...)`, or a bare `Name` without fields (`(None)` for a variant named
  `None`, which would otherwise read as the null value `None`). Lists are `[...]`, and strings
  are written as in `to_sexp`. `Option` fields are the value or `None`. Tables are lists of
  integers.
- **JSON (`--json`).** Records are objects. A variant is `{"k": "Name", field: value, ...}`, or
  the string `"Name"` without fields. `None` is `null`.

  The pyref backend embeds this JSON (compact) in the module it generates.
- **Layout.** `--width N` (default 100) and `--indent N` (default 2) apply to both formats.
  - A list, object or form stays on one line if it fits within the width from the column where
    it starts. Otherwise its elements go one per line, indented by `--indent` spaces.
  - In S-expressions the constructor name and each `:field value` pair stay together.
  - Lists of numbers and strings fill their lines.
  - `--compact` puts everything on one line, and `--indent 0` is the same as `--compact`.
  - The same writers lay out `polypact run`'s values and tokens (DESIGN §6.9).
- `tests/conformance.rs` checks that the two formats are the same tree: it parses the
  S-expression back at several layouts and compares it with the JSON.

### `polypact ir --code`

This prints the actions in the form that the interpreter runs, as text for reading: the *action
IR* (DESIGN §5.1). In it the order of evaluation is written out, matches are checked and self tail
calls are jumps. It is **in progress** and not part of `Ir` yet: a later version will have it in place of
the expressions, for all backends, and the helpers of `polypact::emit` to print it. Until then its
types may change with any version of the crate, and backends should use the expressions.

## The conformance kit: `polypact conformance`

`polypact conformance --target <name>` runs the cross-language test cases (tests/cross.rs)
through a backend and compares its output with the `.expected` files that every built-in target
reproduces. It is available in every `main_with` binary. `--target interp` checks the
interpreter itself.

- **The specs** are listed in `tests/cross/conformance.manifest`. There is one `[name]` section
  per spec, with:
  - `path`, `inputs`, `expected`;
  - `starts` and `vocab`, as JSON arrays;
  - `configs`: a JSON array of feature settings, as for `polypact run -F`;
  - `init`: a JSON array of initial states, `"Handler=<Pact expression>"`, as for
    `polypact run --init`. They apply to the cases whose start rule is written with a `!` in the
    inputs file (`prog!<TAB>text`); the others start with the declared states.

  Paths are relative to the top-level `root` setting, which is itself relative to the
  manifest's directory. The cases are generated as tests/cross.rs generates them:
  1. the lines of the inputs file;
  2. 400 random token sequences from a fixed seed;
  3. each of these in every configuration.

  `--spec <name or path>` picks specs; `--manifest` reads another manifest; `--jobs N` sets the
  number of parallel specs; `--keep <dir>` keeps the generated files.
- **Running.** For each spec, the kit:
  1. calls `generate` and `driver(ir, opts, spec_name)`;
  2. writes their files and `cases.jsonl` into a fresh directory;
  3. runs the driver's `build` commands there, then `run` with `cases.jsonl` as last argument;
  4. compares standard output with the expected file and reports the first differing case.

  `NoDriver::Skip` reports the spec as skipped, for example when a spec uses an extern the
  driver cannot provide.
- **The driver protocol.** `cases.jsonl` has one case per line:
  `{"start": "<start rule>", "config": <configuration number>, "input": "<text>"}`, with
  `"init": true` in the cases that start with the manifest's `init` states. A driver for such a
  spec sets these itself (they are Pact expressions, given in the manifest). For case `i`, the
  driver prints:

  ```
  # i
  accepted | rejected                  whether the parse gives a value
  value <sexp>                         if accepted: the value (canonical S-expression)
  state <handler> <sexp>               if accepted: the last state of each handler, in order
  error <SyntaxError sexp>             each syntax error, in order
  report <level> <l:c> <diag|-> <msg>  each report of #[check] (after an accepted parse)
  in <locale> <msg>                    after each error, report and `strict error`: its message in each locale
  strict ok <sexp> | strict error <l:c>: <message>
                                       the parse with max_errors 1: the value if there is no error, else
                                       the first syntax error, or else the first error-level report.
                                       With n > 1 of both, " (and <n - 1> more errors)" follows
                                       ("error" if n is 2)
  lenient ok <sexp> | lenient error <l:c>: <message>
                                       if there are syntax errors, and the parse with `lenient` at the level
                                       warning gives reports: that parse, and
  note <level> <l:c> <msg>             each of its reports
  tokens <kind>:<l:c-l:c> ...          the tokens of the input, end of input included
  skipped <kind>:<l:c-l:c> <sexp>      if the spec has skips with names: each piece, in order
  around <b>,<a> ...                   and how many are before and after each token,
  kept <n> | kept -                    and how many the parse gives, or `-` if it has errors
  ```

  `<diag>` is the diagnostic constructor's S-expression, or `-` for none. Lines end with `\n`;
  the output is UTF-8.
- **Externs.** Drivers implement the externs of the conformance specs:
  - `classify(String) -> String` (lexemes): `kind ` and the text; the error `a bad kind` for `bad`;
  - `unquote(String) -> String` (strs): strip the surrounding quotes and decode `\n \t \r \" \\`;
    any other escape is the error `invalid escape sequence`.
  - `hex(String) -> Int` (feat, contexts): parse the hexadecimal digits after `0x` or `\u`; more than 15 of them
    are the error `too many digits`.
  - `mk(String, Int) -> V` (feat): `P(S(a), I(b))` with no location.

### The reference backend: pyref

`examples/backend-plugin` is a separate crate with a path dependency on polypact. Its binary
`polypact-pyref` is polypact plus the `pyref` target.

- **The generated module** is `<module>.py`. It holds the IR as JSON and a generic table-driven
  runtime of about 2100 lines, which implements everything above by interpreting the IR. It
  exposes `parse`, `tokenize` and `to_sexp`.
- **Its driver** is a Python script that follows the driver protocol.
- **It passes conformance on every spec of the manifest**, those with effects and guarded terminals
  included.

```
cd examples/backend-plugin
cargo run --release -- conformance --target pyref --manifest ../../tests/cross/conformance.manifest
cargo run --release -- build ../../examples/calc/calc.polypact -t pyref -o out
```

`tests/conformance.rs` builds it with the `cargo` that runs the tests, into its own target
directory under `target/` (`CARGO_TARGET_TMPDIR/backend-plugin`). It then runs conformance when
`python3` is available. A separate crate rather than a workspace member keeps the example's
`Cargo.lock` and build independent; the cost is compiling polypact a second time (in debug)
during the tests.
