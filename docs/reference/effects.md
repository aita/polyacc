# Effects

Some languages cannot be parsed without knowing what came before. In C, `a * b;` declares `b` if `a`
is the name of a type, and multiplies otherwise. An action cannot just write names into a global
table, since Pact is pure. Instead, a spec declares an *effect*, a set of operations that actions
may call, and a *handler*, which says what they do.

```pact file=typedefs.polypact
grammar Typedefs

type Stmt =
  | Typedef(string)
  | Declare(string, string)
  | Multiply(string, string)

token NAME(string) = /[a-z]+/
token "typedef" "*" ";"
skip /[ \n]+/

effect Types =
  | declare_type(string) -> ()
  | is_type(string) -> bool

handler Known(known: Map<string, bool> = map_empty()) : Types =
  | declare_type(n) -> known := map_set(known, n, true)
  | is_type(n)      -> match map_get(known, n) with Some(_) -> true | None -> false

start program

rule program = | ss=stmt* -> ss

rule stmt =
  | "typedef" n=NAME ";"       -> declare_type(n); Typedef(n)
  | t=type_name "*" x=NAME ";" -> Declare(t, x)
  | a=NAME "*" b=NAME ";"      -> Multiply(a, b)

#[name = "a type"]
rule type_name = | n=NAME if is_type(n) -> n
```

```console
$ polypact run typedefs.polypact -e 'a * b; typedef a; a * b;'
[(Multiply "a" "b") (Typedef "a") (Declare "a" "b")]
```

The same text `a * b;` is read in two ways.

## Effects and handlers

`effect E = | op(A, ...) -> B | ...` declares operations with their types. A spec can have several
effects.

`handler H(x: T = e) : E = ...` says what the operations of `E` do. (`E` is the effect it implements, not
the type of a result, as in `module M : S` of OCaml.) It has a **state**, a value with
a type and an initial value, and a clause for each operation. A clause gets the arguments and the
state, and its value is the result of the operation. It may call functions but no operations.

`x := e` in a clause changes the state `x`. It is a [step](spec.md#layout) before the result, and can
be in a branch of `if` or `match`. The steps after it see the new state:

<!-- context
grammar T
token "x"
start s
rule s = | "x" -> next() + next_even()
-->
```pact
effect Count = | next() -> int | next_even() -> int | reset() -> ()

handler Counter(n: int = 0) : Count =
  | next()      -> n := n + 1; n
  | next_even() ->
      if n % 2 == 0 then () else n := n + 1
      n
  | reset()     -> n := 0
```

An operation without a result, like `reset`, needs nothing after the `:=`. Only the clauses of the
handler itself can change its state.

- Operations are called like functions, in actions and [guards](#guards) only. Functions cannot call
  them. Pass a function the result instead.
- An operation without a result has the type `()`. `declare_type(n); Typedef(n)` calls it, and then
  gives the value.
- Each effect whose operations are called needs exactly one handler.
- The state is a value like any other. Scopes, say, are a list of maps.

Operations happen in the order in which the parser completes the rules, from left to right. If
something has to happen in the middle of an alternative, put an empty rule there:

```pact file=scopes.polypact
grammar Scopes

type Item = Var(string) | Block(List<Item>) | Use(string, int)

token NAME(string) = /[a-z]+/
token "var" "{" "}" ";"
skip /[ \n]+/

effect Scope =
  | enter() -> ()
  | leave() -> ()
  | declare(string) -> ()
  | depth_of(string) -> int

handler Stack(scopes: List<Map<string, bool>> = [map_empty()]) : Scope =
  | enter()     -> scopes := [map_empty(), ..scopes]
  | leave()     -> scopes := match scopes with [_, ..outer] -> outer | [] -> []
  | declare(x) ->
      scopes := match scopes with [s, ..outer] -> [map_set(s, x, true), ..outer] | [] -> []
  | depth_of(x) -> find(scopes, x)

fn find(scopes: List<Map<string, bool>>, x: string) -> int =
  match scopes with
  | [] -> 0
  | [s, ..outer] -> match map_get(s, x) with Some(_) -> 1 + len(outer) | None -> find(outer, x)

start items

rule items = | xs=item* -> xs

rule item =
  | "var" x=NAME ";"      -> declare(x); Var(x)
  | x=NAME ";"            -> Use(x, depth_of(x))
  | "{" open xs=items "}" -> leave(); Block(xs)

rule open = | -> enter()
```

`Use` gets the depth of the scope that declares the name, 0 if there is none:

```console
$ polypact run scopes.polypact -e 'var a; { var b; a; b; } b;'
[(Var "a") (Block [(Var "b") (Use "a" 1) (Use "b" 2)]) (Use "b" 0)]
```

## Guards

A **guard** is a condition after a token, `n=NAME if is_type(n)`. The alternative takes the token
only if it holds.

- The guard sees the name of its token and `$loc`, and may call functions and operations. It extends
  to the next symbol or to the action.
- Guards go on tokens only, not on rules, lists or `error`.
- When the parser could take a token with a guard, it evaluates the guard. If there are several, it
  tries them in the order in which they appear in the spec, and the first that holds decides. If
  none holds, the token is taken as it is without a guard, if the grammar allows that, and is a
  syntax error otherwise.
- The parser evaluates a guard when it sees the token, after the rules that the token completes in
  any case. So a guard sees the effects of what came before.
- A guard cannot look at the token after its own. Let the grammar have both readings, and the parser
  decides.

## Errors and backtracking

The states of the handlers belong to the state of the parser. When the parser
[recovers](rules.md#recovery) from an error, the effects of what it drops are undone. A
[repair](rules.md#repair) is chosen without looking at the guards.

An error in a clause (`fail`) is an error of the action or guard that called the operation.

[GLR parsers](rules.md#glr-parsers) cannot have effects or guards.

## On the command line

`--init` starts with another state, a Pact expression:

```console
$ polypact run typedefs.polypact -e 'a * b;' --init 'Known=map_set(map_empty(), "a", true)'
[(Declare "a" "b")]
```

`--trace` shows each guard and each change of a state:

```console
$ polypact run typedefs.polypact -e 'typedef a; a * b;' --trace
  state 0
read    "typedef" "typedef" at 1:1-1:8
reduce  list_rev(stmt) ->   => []
  state 2
shift   "typedef"
  state 5
read    NAME "a" at 1:9-1:10
shift   NAME
  state 8
read    ";" ";" at 1:10-1:11
shift   ";"
  state 15
reduce  stmt -> "typedef" NAME ";"  => (Typedef "a")
  state 14
effect  Known = (Map ("a" true))
reduce  list_rev(stmt) -> list_rev(stmt) stmt  => [(Typedef "a")]
  state 2
read    NAME "a" at 1:12-1:13
guard   NAME (type_name) => true
shift   NAME (type_name)
  state 13
reduce  type_name -> NAME (type_name)  => "a"
  state 6
read    "*" "*" at 1:14-1:15
shift   "*"
  state 9
read    NAME "b" at 1:16-1:17
shift   NAME
  state 11
read    ";" ";" at 1:17-1:18
shift   ";"
  state 17
reduce  stmt -> type_name "*" NAME ";"  => (Declare "a" "b")
  state 14
reduce  list_rev(stmt) -> list_rev(stmt) stmt  => [(Typedef "a") (Declare "a" "b")]
  state 2
read    end of input "" at 1:18-1:18
reduce  list(stmt) -> list_rev(stmt)  => [(Typedef "a") (Declare "a" "b")]
  state 12
reduce  program -> list(stmt)
accept  [(Typedef "a") (Declare "a" "b")]
```

In a program, a parse starts with the initial states of the spec or with others that you give it, and the
checkpoint API shows the current ones. The type `States` has them all; see the page of the
[target](README.md). For a state that is a `Map`, begin with an empty one:

| Target | A map with one entry |
|---|---|
| Python | `Map().set("x", True)` |
| TypeScript | `new PersistentMap<string, boolean>().set("x", true)` |
| Go | `(*Map[string, bool])(nil).Set("x", true)` |
| Java | `Map.<String, Boolean>empty().set("x", true)` |
| OCaml | `Pmap.add "x" true Pmap.empty` |
| Rust | `Map::new().set(&arena, "x", true)` |
| C++ | `Map<std::string_view, bool>().set(arena, "x", true)` |
| C | `x_map_str_bool_set(arena, NULL, x_str_of("x"), true)` |

[`examples/c/c.polypact`](../../examples/c/c.polypact) is a grammar of C that keeps track
of `typedef` names in this way.
