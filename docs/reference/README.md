# polypact reference

How things are written, and what they do. If you are new to polypact, start with the
[tutorial](../tutorial.md).

**Pact, the language of specs**

- [Declarations](spec.md): the structure of a spec, types, tokens, regular expressions, features,
  tests, attributes
- [Rules](rules.md): alternatives, lists, parameterized rules, locations, precedence and conflicts,
  GLR, error messages, recovery and repair
- [Expressions](expressions.md), for actions and functions: patterns, functions, built-in functions, checks
  and diagnostics
- [Effects](effects.md): parsing that depends on what was read before, such as C's `typedef` names

**The tools**

- [The command line](cli.md)

**The generated parsers**

- [What all targets have in common](api.md): the parse functions, results, errors, locations, the
  checkpoint API
- The API of each target: [C](c.md), [C++](cpp.md), [Go](go.md), [Java](java.md), [OCaml](ocaml.md),
  [Python](python.md), [Rust](rust.md), [TypeScript](typescript.md)

Pact and the generated APIs may still change between 0.x versions.
