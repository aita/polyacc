# Security

## Reporting a vulnerability

Report it privately with GitHub's
[private vulnerability reporting](https://github.com/aita/polyacc/security/advisories/new) ("Report a
vulnerability" on the Security tab of the repository), not in a public issue. Useful are the spec (or the
name of an example), the target, the input that shows the problem, and what happens.

Only the newest version gets fixes. A fix in a runtime reaches a parser when it is **generated again**: the
runtime is part of the generated file.

## Generated parsers with untrusted input

The input text is the only thing that a generated parser does not trust.

**Memory errors caused by input text are security bugs, in every target**: reads or writes out of bounds,
use after free, undefined behaviour in C, C++, in Rust's `unsafe` blocks and in the compiled extension of
Python (`--cython`). So are other crashes while parsing, exceptions that are not documented, and an input
that makes the parser hang. Any text is allowed, including bytes that are not valid UTF-8 where strings are
bytes (C, C++, Go, OCaml), and lone surrogates where strings have them (Python, TypeScript, Java). NUL
characters are characters like others, in C too, whose strings carry their length; printing one with `%s`
shows it up to the first NUL.

One exception of this kind is known: in Python, an integer literal of more than 4300 digits raises the
`ValueError` of `int()` (`sys.set_int_max_str_digits`) instead of a syntax error.

**Time and memory are not limited.** The time of a parse grows with the length of the input, and what it needs
of memory is a multiple of that, but nothing in the parser stops a long input. Exceptions to the first:

- A token that must be closed, such as a `/* ... */` comment, and is not: each place where one could begin
  may scan the input to its end, which takes quadratic time (`/*` repeated).
- `#[glr]`: where the grammar is ambiguous, the time is a polynomial in the length of the ambiguous part, of
  the third degree with `e = e "+" e` left ambiguous, and of a higher one with longer right-hand sides. So
  this work is limited: a parser gives up, with a syntax error, after 200 reductions for each token it has read
  and for 1000 more ([how to change that](docs/reference/api.md#the-limit-for-ambiguous-input)). A
  short input gets there in less than 0.1 s, or 1 s in Python. But a long one may take 200 reductions for each of
  its tokens, 20 times what C++ takes, and with them 20 KB of memory or more per token. So limit the length too,
  as below, and set a lower limit if the grammar allows it.
- The grammar's own code. Pact functions always end, but the work may be more than linear: a walk over
  a list in the action of each of its elements is quadratic. So is going back and forth between old versions of a
  `Map`, and in TypeScript prepending to a list that is part of a value (`docs/DESIGN.md` §6.2). Externs are the
  program's.
- `#[repair]` in OCaml: a repair copies the stack of the parser, so errors in deeply nested input take
  quadratic time.

**Deep nesting.** The parser itself does not recurse: input nested 100,000 deep parses in every target. What
walks the value afterwards does, one level or more of the thread's stack per level of the value: Pact functions
that follow the nesting, S-expressions, `to_owned` in C++ and Rust, comparison, printing and
hashing in most languages, and the program's own code. Where the stack ends, C, C++, Rust and Go stop the process;
Python, Java, TypeScript and OCaml normally raise an exception (`RecursionError`, `StackOverflowError`,
`RangeError`, `Stack_overflow`).

What a program that reads untrusted input should do:

- limit the **length** of the input before parsing it (this also bounds the nesting);
- limit time and memory from outside: a process or container with a limit, or a thread or worker that can be
  given up;
- walk values that may be nested deeply without recursion, or in a thread with a large stack;
- quote what it prints: messages quote the input and name its characters, but are plain text, not HTML or
  shell words.

**What the calling program passes is trusted**: tokens, their kinds and values, parser states, features and other options,
externs, and values made without the parser. In C, C++ and Rust, some mistakes with them are checked, others are
undefined behaviour or a panic: in C, `..._env_acceptable` reads its tables at the kind it is given. In
Python, mistakes give an exception or a wrong result, with the compiled extension too, but no
memory error.

**Not promised**:

- constant time: how long a parse takes, and the messages, tell about the input;
- safety after a failed allocation. In C the program is stopped (`abort`) when memory runs out; C++ throws
  `std::bad_alloc`, and Rust and Go stop the process;
- one arena, or in C++, Go, Java and TypeScript the versions of one `Map`, used by several threads at once
  (`docs/DESIGN.md` §6).

Hash tables whose keys come from the input use a random secret per process in C and C++. The other targets
use the maps of their language, with whatever protection against colliding keys those have.

## Untrusted grammars

polyacc runs no code from a grammar: checking, generating, `polyacc run` and `polyacc test` evaluate Pact
in an interpreter without access to files, processes or the network. An `import` reads files of the grammar's own
directory and those below it, and no others unless `--import-root` allows more. Strings, names and comments of a spec
stay strings, names and comments in what polyacc writes (generated code, Graphviz, JSON, S-expressions);
getting code out of them into a generated parser is a security bug.

But:

- **The generated parser contains the grammar's code**, the actions and functions. They cannot do more
  than compute, call the externs that the program passes, and use time and memory. Who does not trust a
  grammar should read what it does with the externs.
- **A grammar can take any amount of time and memory** in polyacc: tables may grow exponentially with the
  grammar, and so does the number of configurations with its features. What a small grammar could blow up most easily has limits (regular expressions, repetition,
nesting, expansion of inline rules), but they are no protection by themselves. Run it with limits from outside.
- **Plugins are programs.** A backend added from outside (`docs/IR.md`) is Rust code built into a polyacc
  binary of its own, and does what it likes; so may the drivers that `polyacc conformance` compiles and runs.

## Untrusted C source and polycparser

`python/polycparser` parses C and runs the preprocessor, with limits on what macros can expand to. Its
[README](python/polycparser/README.md#security) says what it reads, which limits there are, and what to set for
untrusted source.

## How this is tested

Fuzzing of the C and C++ parsers with sanitizers, mutated inputs in every language, growth of the time with
the input, the Rust parsers under Miri, and specs with hostile strings and names: see `docs/DESIGN.md` §10.
